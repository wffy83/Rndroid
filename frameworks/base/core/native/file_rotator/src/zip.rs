// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Only FileRotator.dumpAll's streaming ZIP path: fresh UTF-8 entries, default
//! raw deflate, unknown sizes, original timestamps, descriptors and ZIP64 CEN/END.
//! The same mature shared libz owns compression; this is format
//! adaptation, with no Java ZipOutputStream, monitor, filesystem or global state.
#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::{CallbackError, Error, InputFailure};
use std::ffi::{c_char, c_void, CStr};

/// Original dump output receiver. Borrowed synchronously through ZIP close.
/// The real NetworkStats consumer uses its owned ByteArrayOutputStream value.
pub trait DumpOutput<E: CallbackError> {
    fn write(&mut self, bytes: &[u8]) -> Result<(), Error<E>>;
    fn write_byte(&mut self, byte: u8) -> Result<(), Error<E>>;
    fn close(&mut self) -> Result<(), Error<E>>;
}
impl<E: CallbackError> DumpOutput<E> for Vec<u8> {
    fn write(&mut self, bytes: &[u8]) -> Result<(), Error<E>> {
        self.try_reserve(bytes.len())?;
        self.extend_from_slice(bytes);
        Ok(())
    }
    fn write_byte(&mut self, byte: u8) -> Result<(), Error<E>> {
        self.try_reserve(1)?; self.push(byte); Ok(())
    }
    fn close(&mut self) -> Result<(), Error<E>> { Ok(()) }
}
use libz_sys as z;
extern "C" {
    fn calloc(count: usize, size: usize) -> *mut c_void;
    fn free(address: *mut c_void);
}
// ABI-INTEROP: calloc
unsafe extern "C" fn allocate(_: *mut c_void, count: u32, size: u32) -> *mut c_void {
    calloc(count as usize, size as usize)
}
// ABI-INTEROP: free
unsafe extern "C" fn deallocate(_: *mut c_void, address: *mut c_void) { free(address); }
fn native_error<E>(code: i32, message: *const c_char) -> Error<E> {
    if code == 1 { return Error::Native(native_throwable_sdk::out_of_memory_failure()); }
    let message = if message.is_null() { None } else {
        Some(unsafe { CStr::from_ptr(message) }.to_string_lossy().encode_utf16().collect::<Vec<_>>())
    };
    Error::Compression(message)
}
fn malformed<E>() -> Error<E> {
    Error::Native(native_throwable_sdk::illegal_argument_message(Some(&"MALFORMED".encode_utf16().collect::<Vec<_>>())))
}
/// - 0 / member / one stable z_stream and its native engine / successful close or archive drop.
struct Deflate(Vec<z::z_stream>);
impl Deflate {
    fn new<E>() -> Result<Self, Error<E>> {
        let mut stream = Vec::new();
        stream.try_reserve_exact(1)?;
        stream.push(z::z_stream { next_in: std::ptr::null_mut(), avail_in: 0, total_in: 0,
            next_out: std::ptr::null_mut(), avail_out: 0, total_out: 0,
            msg: std::ptr::null_mut(), state: std::ptr::null_mut(),
            zalloc: allocate, zfree: deallocate, opaque: std::ptr::null_mut(),
            data_type: 0, adler: 0, reserved: 0 });
        let code = unsafe { z::deflateInit2_(stream.as_mut_ptr(), -1, z::Z_DEFLATED,
            -15, 8, z::Z_DEFAULT_STRATEGY, z::zlibVersion(), std::mem::size_of::<z::z_stream>() as i32) };
        if code == z::Z_MEM_ERROR { return Err(native_error(1, std::ptr::null())); }
        if code != z::Z_OK { return Err(native_error(3, stream[0].msg)); }
        Ok(Self(stream))
    }
    fn end<E>(&mut self) -> Result<(), Error<E>> {
        if self.0.is_empty() { return Ok(()); }
        let code = unsafe { z::deflateEnd(self.0.as_mut_ptr()) };
        self.0.clear();
        if code == z::Z_STREAM_ERROR { Err(native_error(3, std::ptr::null())) } else { Ok(()) }
    }
    fn reset<E>(&mut self) -> Result<(), Error<E>> {
        let code = unsafe { z::deflateReset(self.0.as_mut_ptr()) };
        if code == z::Z_OK { Ok(()) } else { Err(native_error(3, self.0[0].msg)) }
    }
}
impl Drop for Deflate {
    fn drop(&mut self) { let _ = self.end::<std::convert::Infallible>(); }
}
/// - name / owned UTF-8 encoding / local + central headers / archive drop.
struct Entry { name: String, time: u32, mtime: Option<i64>, offset: u64, size: u64, compressed: u64, crc: u32 }
/// - output / borrowed receiver / original synchronous ZIP write/close / dump return.
/// - entries / owned central records / preserves original entry order / archive drop.
/// - deflater / member / same shared libz engine / entry reset, successful close or drop.
/// - input / member / original reusable copy array retained through failed write / archive drop.
/// Native cleanup on a failed ZIP close happens at scope exit, replacing Java GC's
/// later Deflater cleanup. It does not close the caller's output after finish fails.
pub(crate) struct Archive<'a, E: CallbackError, O: DumpOutput<E>> {
    output: &'a mut O, entries: Vec<Entry>, deflater: Deflate,
    current: Option<usize>, written: u64, input: Vec<u8>, input_offset: usize, input_length: usize, _error: std::marker::PhantomData<E>,
}
impl<'a, E: CallbackError, O: DumpOutput<E>> Archive<'a, E, O> {
    pub(crate) fn new(output: &'a mut O) -> Result<Self, Error<E>> {
        Ok(Self { output, entries: Vec::new(), deflater: Deflate::new()?,
            current: None, written: 0, input: Vec::new(), input_offset: 0, input_length: 0, _error: std::marker::PhantomData })
    }
    fn bytes(&mut self, bytes: &[u8]) -> Result<(), Error<E>> {
        self.output.write(bytes)?;
        self.written += bytes.len() as u64;
        Ok(())
    }
    fn integer(&mut self, bytes: &[u8]) -> Result<(), Error<E>> {
        // ZipOutputStream.writeShort/Int/Long dispatch out.write(int) for each
        // byte and commit written only after the entire primitive succeeds.
        for byte in bytes { self.output.write_byte(*byte)?; }
        self.written += bytes.len() as u64;
        Ok(())
    }
    fn short(&mut self, value: u16) -> Result<(), Error<E>> { self.integer(&value.to_le_bytes()) }
    fn int(&mut self, value: u32) -> Result<(), Error<E>> { self.integer(&value.to_le_bytes()) }
    fn long(&mut self, value: u64) -> Result<(), Error<E>> { self.integer(&value.to_le_bytes()) }
    pub(crate) fn start(&mut self, units: &[u16]) -> Result<(), Error<E>> {
        self.close_entry()?;
        // ZipEntry checks UTF-8 byte length before ZipCoder reports malformed UTF-16.
        let replacement: String = char::decode_utf16(units.iter().copied()).map(|value| value.unwrap_or('?')).collect();
        if replacement.len() > 65535 {
            return Err(Error::Native(native_throwable_sdk::illegal_argument_message(Some(
                &format!("{} too long: {}", replacement, replacement.len()).encode_utf16().collect::<Vec<_>>()))));
        }
        let name = String::from_utf16(units).map_err(|_| malformed())?;
        // java.time's original ZoneId projection uses the same default TimeZone ID;
        // do not substitute libc TZ or ICU's global default.
        let now = native_system_time::current_time_millis();
        let [year, month, day, hour, minute, second] =
            native_core_oj::native_java_time::LocalDateTime::fields_at_epoch_millis(now)
                .map_err(Error::Native)?;
        let time = if year < 1980 { 0x0021_0000 } else {
            ((year - 1980) as u32) << 25 | ((month + 1) as u32) << 21 | (day as u32) << 16
                | (hour as u32) << 11 | (minute as u32) << 5 | (second as u32) >> 1
        };
        self.entries.try_reserve(1)?;
        let index = self.entries.len();
        let mtime = (year < 1980 || (time == 0x0021_0000 && now % 2000 == 0)
            || now > 128 * 365 * 24 * 60 * 60 * 1000).then_some(now / 1000);
        self.entries.push(Entry { name, time, mtime, offset: self.written, size: 0, compressed: 0, crc: 0 });
        self.current = Some(index);
        self.int(0x04034b50)?; self.short(20)?; self.short(0x0808)?; self.short(8)?;
        self.int(time)?; self.int(0)?; self.int(0)?; self.int(0)?;
        let name = self.entries[index].name.clone();
        self.short(name.len() as u16)?; self.short(if mtime.is_some() { 9 } else { 0 })?;
        self.bytes(name.as_bytes())?;
        self.extended_time(mtime)

    }
    fn extended_time(&mut self, time: Option<i64>) -> Result<(), Error<E>> {
        if let Some(time) = time {
            self.short(0x5455)?; self.short(5)?; self.integer(&[1])?; self.int(time as u32)?;
        }
        Ok(())
    }
    pub(crate) fn copy_from(&mut self, file: &super::streams::FileInputStream)
        -> Result<(), Error<E>> {
        // FileUtils.copy's one reusable 8192-byte array is also the Deflater's
        // retained input. It survives an output failure through ZIP finally.
        if self.input.is_empty() { self.input.try_reserve_exact(8192)?; self.input.resize(8192, 0); }
        loop {
            let count = super::streams::read_file(file, &mut self.input)
                .map_err(|error| Error::Input(InputFailure::File(error)))?;
            if count < 0 { return Ok(()); }
            self.input_offset = 0; self.input_length = count as usize;
            if count == 0 { continue; }
            self.deflate(false)?;
            let entry = &mut self.entries[self.current.expect("copy follows start")];
            entry.crc = unsafe { z::crc32(entry.crc as _, self.input.as_ptr(), count as u32) } as u32;
        }
    }
    fn deflate(&mut self, finish: bool) -> Result<(), Error<E>> {
        let index = self.current.expect("active entry owns deflater");
        loop {
            // Original DeflaterOutputStream's default compressed-output buffer is 512.
            let mut output = [0; 512];
            let input = &self.input[self.input_offset..self.input_length];
            let stream = &mut self.deflater.0[0];
            stream.next_in = input.as_ptr() as *mut u8; stream.avail_in = input.len() as u32;
            stream.next_out = output.as_mut_ptr(); stream.avail_out = output.len() as u32;
            let code = unsafe { z::deflate(stream, if finish { z::Z_FINISH } else { z::Z_NO_FLUSH }) };
            if !matches!(code, z::Z_OK | z::Z_STREAM_END | z::Z_BUF_ERROR) {
                return Err(native_error(3, stream.msg));
            }
            let consumed = input.len() - stream.avail_in as usize;
            let produced = output.len() - stream.avail_out as usize;
            // Do not keep borrowed IO pointers between operations or across callbacks.
            stream.next_in = std::ptr::null_mut(); stream.next_out = std::ptr::null_mut();
            self.entries[index].size += consumed as u64;
            self.entries[index].compressed += produced as u64;
            self.input_offset += consumed;
            // Compressed bytes do not increment ZipOutputStream.written until
            // closeEntry has successfully emitted the complete descriptor.
            if produced != 0 { self.output.write(&output[..produced])?; }
            // Android's original deflate() drains until it produces zero bytes.
            if code == z::Z_STREAM_END || (!finish && self.input_offset == self.input_length && produced == 0) { break; }
        }
        Ok(())
    }
    pub(crate) fn close_entry(&mut self) -> Result<(), Error<E>> {
        let Some(index) = self.current else { return Ok(()); };
        self.deflate(true)?;
        let entry = &self.entries[index];
        let (crc, compressed, size) = (entry.crc, entry.compressed, entry.size);
        self.int(0x08074b50)?; self.int(crc)?;
        if compressed >= 0xffff_ffff || size >= 0xffff_ffff {
            self.long(compressed)?; self.long(size)?;
        } else { self.int(compressed as u32)?; self.int(size as u32)?; }
        self.deflater.reset()?;
        self.written += compressed;
        self.current = None;
        Ok(())
    }
    fn finish(&mut self) -> Result<(), Error<E>> {
        self.close_entry()?;
        let offset = self.written;
        for index in 0..self.entries.len() {
            let e = &self.entries[index];
            let (size, compressed, offset, crc, time, mtime, name) =
                (e.size, e.compressed, e.offset, e.crc, e.time, e.mtime, e.name.clone());
            let extra_count = usize::from(size >= 0xffff_ffff) + usize::from(compressed >= 0xffff_ffff)
                + usize::from(offset >= 0xffff_ffff);
            let version = if extra_count != 0 { 45 } else { 20 };
            self.int(0x02014b50)?; self.short(version)?; self.short(version)?;
            self.short(0x0808)?; self.short(8)?; self.int(time)?; self.int(crc)?;
            self.int(compressed.min(0xffff_ffff) as u32)?; self.int(size.min(0xffff_ffff) as u32)?;
            self.short(name.len() as u16)?;
            self.short((if extra_count == 0 { 0 } else { 4 + 8 * extra_count }
                + if mtime.is_some() { 9 } else { 0 }) as u16)?;
            self.short(0)?; self.short(0)?; self.short(0)?; self.int(0)?;
            self.int(offset.min(0xffff_ffff) as u32)?; self.bytes(name.as_bytes())?;
            if extra_count != 0 {
                self.short(1)?; self.short((8 * extra_count) as u16)?;
                if size >= 0xffff_ffff { self.long(size)?; }
                if compressed >= 0xffff_ffff { self.long(compressed)?; }
                if offset >= 0xffff_ffff { self.long(offset)?; }
            }
            self.extended_time(mtime)?;
        }
        let length = self.written - offset;
        let count = self.entries.len() as u64;
        if count >= 65535 || length >= 0xffff_ffff || offset >= 0xffff_ffff {
            let off64 = self.written;
            self.int(0x06064b50)?; self.long(44)?; self.short(45)?; self.short(45)?;
            self.int(0)?; self.int(0)?; self.long(count)?; self.long(count)?;
            self.long(length)?; self.long(offset)?;
            self.int(0x07064b50)?; self.int(0)?; self.long(off64)?; self.int(1)?;
        }
        self.int(0x06054b50)?; self.short(0)?; self.short(0)?;
        self.short(count.min(65535) as u16)?; self.short(count.min(65535) as u16)?;
        self.int(length.min(0xffff_ffff) as u32)?; self.int(offset.min(0xffff_ffff) as u32)?;
        self.short(0)
    }
    pub(crate) fn close(&mut self) -> Result<(), Error<E>> {
        // Original DeflaterOutputStream.close does not close out if finish fails.
        self.finish()?;
        self.deflater.end()?;
        self.output.close()
    }
}

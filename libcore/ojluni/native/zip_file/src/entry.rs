/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 1995, 2015, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */
//! ZipFile.getZipEntry and ZipEntry.setExtra0(extra, false), selected read-only values.
use super::{ZipFile, coder, stream};
use crate::native_zip_file_abi::{EntryTime, EntryView, StreamResult as R};
use std::{ffi::c_void, ptr, sync::Arc};
#[repr(C)]
struct Details { dos_time: i64, crc: i64, extra: *const u8, extra_length: i32,
    comment: *const u8, comment_length: i32 }
extern "C" { fn native_zip_file_entry_details(entry: *mut c_void) -> Details; }
struct ZipEntry {
    name: Vec<u16>, flags: i32, method: i32, dos_time: i64, crc: i64,
    size: i64, compressed_size: i64, extra: Option<Vec<u8>>, comment: Option<Vec<u16>>,
    times: [EntryTime; 3],
}
fn allocation() -> R { R::error(5, ptr::null()) }
fn copy<T: Copy>(input: &[T]) -> Result<Vec<T>, R> {
    let mut output = Vec::new(); output.try_reserve_exact(input.len()).map_err(|_| allocation())?;
    output.extend_from_slice(input); Ok(output)
}
fn u16_at(bytes: &[u8], offset: usize) -> u16 { u16::from_le_bytes([bytes[offset], bytes[offset+1]]) }
fn u32_at(bytes: &[u8], offset: usize) -> u32 { u32::from_le_bytes(bytes[offset..offset+4].try_into().unwrap()) }
fn i64_at(bytes: &[u8], offset: usize) -> i64 { i64::from_le_bytes(bytes[offset..offset+8].try_into().unwrap()) }
fn extra_times(extra: &[u8]) -> [EntryTime; 3] {
    let mut times = [EntryTime::default(); 3];
    let mut offset = 0;
    // Original strict '<', not '<=': a final header with no payload is ignored.
    while offset + 4 < extra.len() {
        let tag = u16_at(extra, offset); let size = usize::from(u16_at(extra, offset+2));
        offset += 4;
        if offset + size > extra.len() { break; }
        match tag {
            0x000a if size >= 32 => {
                let pos = offset + 4;
                if u16_at(extra, pos) == 1 && u16_at(extra, pos+2) == 24 {
                    for (index, time) in times.iter_mut().enumerate() {
                        *time = EntryTime { unit: 2,
                            value: (i64_at(extra, pos+4+index*8) / 10).wrapping_add(-11644473600000000) };
                    }
                }
            },
            0x5455 => {
                // Even sz==0 reads the existing next byte, as the original backing array does.
                let flags = extra[offset]; let mut used = 1;
                for (index, time) in times.iter_mut().enumerate() {
                    if flags & (1 << index) != 0 && used+4 <= size {
                        *time = EntryTime { unit: 1, value: i64::from(u32_at(extra, offset+used)) };
                        used += 4;
                    }
                }
            },
            // ZipFile passes doZIP64=false; sizes already came from original C entry parsing.
            _ => (),
        }
        offset += size;
    }
    times
}
struct NativeEntry<'a> { zip: &'a ZipFile, entry: *mut c_void }
impl Drop for NativeEntry<'_> {
    fn drop(&mut self) { unsafe { stream::native_zip_file_entry_free(self.zip.jzfile.get(), self.entry); } }
}
unsafe fn build(zip: &ZipFile, native: stream::Entry, name: &[u16]) -> Result<ZipEntry, R> {
    // This private temporary is freed even when native conversion/allocation fails; no raw
    // pointer escapes into a detached ZipEntry or becomes a permanent C allocation leak.
    let _entry = NativeEntry { zip, entry: native.entry };
    let flags = native.flags;
    let name = copy(name)?;
    let details = native_zip_file_entry_details(native.entry);
    let mut entry = ZipEntry { name, flags, method: native.method, dos_time: details.dos_time,
        crc: details.crc, size: native.size, compressed_size: native.compressed_size,
        extra: None, comment: None, times: [EntryTime::default(); 3] };
    if !details.extra.is_null() {
        let extra = copy(std::slice::from_raw_parts(details.extra, details.extra_length as usize))?;
        entry.times = extra_times(&extra);
        entry.extra = Some(extra);
    }
    if !details.comment.is_null() {
        let decoded = coder::native_zip_coder_to_string(zip.coder, details.comment, details.comment_length as usize);
        let mut view = std::mem::MaybeUninit::uninit(); coder::native_zip_coder_result_view(decoded, view.as_mut_ptr());
        let view = view.assume_init();
        if view.code != 0 { return Err(R { code: 4, coder: decoded, ..R::value(0) }); }
        let comment = copy(std::slice::from_raw_parts(view.units, view.units_length));
        coder::native_zip_coder_result_destroy(decoded);
        entry.comment = Some(comment?);
    }
    Ok(entry)
}
/// # Safety
/// Live owner; name nullable or readable for length UTF-16 units. output exclusively writable.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_get_entry(owner: *const c_void, name: *const u16,
    length: usize, output: *mut *const c_void) -> R {
    *output = ptr::null();
    if name.is_null() { return R::error(16, b"name\0".as_ptr().cast()); }
    let zip = &*owner.cast::<ZipFile>(); let _lock = zip.monitor.enter();
    let native = match stream::lookup(zip, name, length) { Ok(entry) => entry, Err(error) => return error };
    if native.entry.is_null() { return R::value(0); }
    match build(zip, native, std::slice::from_raw_parts(name, length)) {
        Ok(entry) => { *output = Arc::into_raw(Arc::new(entry)).cast(); R::value(0) },
        Err(error) => error,
    }
}
/// # Safety
/// Live retained entry; view exclusively writable, returned spans borrow entry.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_entry_view(entry: *const c_void, view: *mut EntryView) {
    let entry = &*entry.cast::<ZipEntry>();
    *view = EntryView { name: entry.name.as_ptr(), name_length: entry.name.len(), flags: entry.flags,
        method: entry.method, dos_time: entry.dos_time, crc: entry.crc, size: entry.size,
        compressed_size: entry.compressed_size,
        extra: entry.extra.as_ref().map_or(ptr::null(), |e| e.as_ptr()),
        extra_length: entry.extra.as_ref().map_or(0, Vec::len),
        comment: entry.comment.as_ref().map_or(ptr::null(), |c| c.as_ptr()),
        comment_length: entry.comment.as_ref().map_or(0, Vec::len), times: entry.times };
}
/// # Safety
/// entry is a live detached ZipEntry value.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_entry_retain(entry: *const c_void) { Arc::increment_strong_count(entry.cast::<ZipEntry>()); }
/// # Safety
/// Consumes one retained entry reference; its data does not depend on a live ZipFile.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_entry_release(entry: *const c_void) { Arc::decrement_strong_count(entry.cast::<ZipEntry>()); }
/// # Safety
/// owner and nullable entry remain live throughout; output exclusively writable.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_get_input_stream(owner: *const c_void, entry: *const c_void,
    output: *mut *const c_void) -> R {
    if entry.is_null() { return stream::get_input_stream(owner, ptr::null(), 0, output); }
    let entry = &*entry.cast::<ZipEntry>();
    stream::get_input_stream(owner, entry.name.as_ptr(), entry.name.len(), output)
}

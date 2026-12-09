// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ByteArrayOutputStream default constructor, byte write and defensive array copy.
//! State stays in the original Core owner; no APP/Wallpaper byte-buffer algorithm.
#![deny(missing_docs)]

#[cfg(native_core_oj_image)]
use crate::native_core_oj as core_oj_root;
#[cfg(not(native_core_oj_image))]
use crate as core_oj_root;
#[cfg(not(native_core_oj_image))]
extern crate self as native_byte_array_output_stream;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::sync::Mutex;
use native_monitor_client::Monitor;
/// Same original object's API reference operations; no separate buffer owner.
pub mod sdk_owner;
struct Fields { buf: Vec<u8>, count: i32 }
/// One original ByteArrayOutputStream and its synchronized mutable buffer/count.
/// - fields.buf / owned original private array / same growth/copy state / replacement or owner drop.
/// - monitor / same original object monitor / all implemented synchronized operations / owner drop.
/// Short storage loans never cross original error construction; the monitor remains held.
pub struct ByteArrayOutputStream { monitor:Monitor, fields: Mutex<Fields> }
impl ByteArrayOutputStream {
    /// Original this(32), with the same zeroed byte array and count=0.
    pub fn new() -> Result<Self, CallbackFailure> {
        Self::with_capacity(32)
    }
    /// Original size constructor: reject negative size before array allocation.
    pub fn with_capacity(size:i32)->Result<Self,CallbackFailure>{
        if size<0{return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("Negative initial size: {size}").to_utf16_vec())));}
        let mut buf = Vec::new();
        buf.try_reserve_exact(size as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        buf.resize(size as usize, 0);
        Ok(Self { monitor:Monitor::new(), fields: Mutex::new(Fields { buf, count: 0 }) })
    }
    /// Original inherited OutputStream.flush has no effect on this buffer.
    pub fn flush(&self)->Result<(),CallbackFailure>{Ok(())}
    /// Original close() has no effect; the same buffer remains writable/readable.
    pub fn close(&self)->Result<(),CallbackFailure>{Ok(())}
    /// Original synchronized write(int): ensure capacity, low byte store, then count increment.
    pub fn write(&self, byte: i32) -> Result<(), CallbackFailure> {
        let _monitor=self.monitor.enter();
        let result = (|| {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let minimum = fields.count.wrapping_add(1);
            let capacity = fields.buf.len() as i32;
            if minimum.wrapping_sub(capacity) > 0 {
                let mut next = capacity.wrapping_shl(1);
                if next.wrapping_sub(minimum) < 0 { next = minimum; }
                if next.wrapping_sub(i32::MAX - 8) > 0 {
                    if minimum < 0 { return Err(()); }
                    next = if minimum > i32::MAX - 8 { i32::MAX } else { i32::MAX - 8 };
                }
                let mut buf = Vec::new();
                buf.try_reserve_exact(next as usize).map_err(|_| ())?;
                buf.extend_from_slice(&fields.buf);
                buf.resize(next as usize, 0);
                fields.buf = buf;
            }
            let index = fields.count as usize;
            fields.buf[index] = byte as u8;
            fields.count = minimum;
            Ok(())
        })();
        result.map_err(|()| native_throwable_sdk::out_of_memory_failure())
    }
    /// Original synchronized Arrays.copyOf(buf,count), not the backing allocation.
    pub fn to_byte_array(&self) -> Result<Vec<u8>, CallbackFailure> {
        let _monitor=self.monitor.enter();
        let result = (|| {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(fields.count as usize).map_err(|_| ())?;
            bytes.extend_from_slice(&fields.buf[..fields.count as usize]);
            Ok(bytes)
        })();
        result.map_err(|()| native_throwable_sdk::out_of_memory_failure())
    }
    /// Selected original write(byte[],0,length), called by FileUtils' actual
    /// userspace stream copy. No APP-owned grow/copy algorithm is introduced.
    pub fn write_bytes(&self, bytes: &[u8]) -> Result<(), CallbackFailure> {
        let _monitor=self.monitor.enter();
        self.write_primitive(bytes).map_err(|()|native_throwable_sdk::out_of_memory_failure())
    }
    fn write_primitive(&self,bytes:&[u8])->Result<(),()>{
        (|| {
            let length = i32::try_from(bytes.len()).map_err(|_| ())?;
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let minimum = fields.count.wrapping_add(length);
            let capacity = fields.buf.len() as i32;
            if minimum.wrapping_sub(capacity) > 0 {
                let mut next = capacity.wrapping_shl(1);
                if next.wrapping_sub(minimum) < 0 { next = minimum; }
                if next.wrapping_sub(i32::MAX - 8) > 0 {
                    if minimum < 0 { return Err(()); }
                    next = if minimum > i32::MAX - 8 { i32::MAX } else { i32::MAX - 8 };
                }
                let mut buf = Vec::new();
                buf.try_reserve_exact(next as usize).map_err(|_| ())?;
                buf.extend_from_slice(&fields.buf);
                buf.resize(next as usize, 0);
                fields.buf = buf;
            }
            let count = fields.count as usize;
            fields.buf[count..count + bytes.len()].copy_from_slice(bytes);
            fields.count = minimum;
            Ok(())
        })()

    }
    /// Original synchronized write(byte[],off,len), with the real fixed source.
    /// Bounds/error construction precedes the primitive array-copy loan.
    #[cfg(target_os="android")]
    pub fn write_array(&self,bytes:Option<&crate::native_byte_array_storage::ByteArray>,offset:i32,count:i32)
        ->Result<(),CallbackFailure>{
        let _monitor=self.monitor.enter();
        let bytes=bytes.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to get length of null array".to_utf16_vec())))?;
        if offset<0||count<0||offset>bytes.len()||count>bytes.len()-offset{
            use core_oj_root::native_formatter_string_argument::{format_default_values,Value};
            let text=format_default_values(&"Range [%s, %<s + %s) out of bounds for length %s".to_utf16_vec(),
                &[Value::Integer(Some(offset)),Value::Integer(Some(count)),Value::Integer(Some(bytes.len()))])?;
            return Err(native_throwable_sdk::index_out_of_bounds_message(Some(&text)));
        }
        let result=bytes.with_bytes(|bytes|self.write_primitive(&bytes[offset as usize..(offset+count)as usize]));
        result.map_err(|()|native_throwable_sdk::out_of_memory_failure())
    }

}

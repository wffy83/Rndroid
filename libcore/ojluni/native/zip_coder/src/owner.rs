/*
 * Copyright (c) 2009, 2011, Oracle and/or its affiliates. All rights reserved.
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
//! ZipCoder.java getBytes/toString, selected StandardCharsets.UTF_8 ICU paths.
//! Separate encoder/decoder instances per ZipCoder; no shared global codec or new lock.
#![allow(missing_docs)]
use crate::native_charset_encoder::{Encoder, CoderResult, Error};
use crate::native_charset_decoder::Decoder;
use crate::native_zip_coder_abi::View;
use std::ffi::c_void;
struct ZipCoder { encoder: Option<Encoder>, decoder: Option<Decoder> }
struct Encoded { code: i32, kind: i32, detail: i32, bytes: Vec<u8>, units: Vec<u16>,
    original: native_block_guard_abi::Failure }
impl Drop for Encoded {
    fn drop(&mut self) {
        if let Some(destroy) = self.original.destroy { unsafe { destroy(self.original.payload); } }
    }
}
impl Encoded {
    fn error(code: i32, kind: i32, detail: i32) -> Self {
        Self { code, kind, detail, bytes: Vec::new(), units: Vec::new(),
            original: native_block_guard_abi::Failure::success() }
    }
    fn coder_error(r: CoderResult) -> Self {
        Self::error(if r.kind >= 4 { 3 } else { 1 }, r.kind, r.detail)
    }
    fn thrown(error: Error) -> Self {
        let mut result = Self::error(3, 0, 0);
        result.original = error.into_original();
        result
    }
}
impl ZipCoder {
    unsafe fn decode_string(&mut self, input: *const u8, length: usize) -> Encoded {
        if self.decoder.is_none() {
            self.decoder = match Decoder::new_report(b"UTF-8\0".as_ptr().cast()) {
                Ok(d) => Some(d), Err(e) => return Encoded::error(3, 4, e),
            };
        }
        let decoder = self.decoder.as_mut().unwrap();
        decoder.reset();
        let capacity = (length as f32 * decoder.max_chars_per_byte()) as i32;
        let mut chars = Vec::new();
        if chars.try_reserve_exact(capacity as usize).is_err() { return Encoded::error(2, 0, 0); }
        chars.resize(capacity as usize, 0);
        if capacity == 0 { return Encoded::error(0, 0, 0); }
        // Original ByteBuffer.wrap happens only after allocating ca and the zero-length branch.
        if input.is_null() { return Encoded::error(4, 0, 0); }
        let r = decoder.decode(input, length as i32, 0, chars.as_mut_ptr(), capacity, 0, true);
        if r.kind != 0 { return Encoded::error(if r.kind >= 4 { 3 } else { 1 }, r.kind, r.detail); }
        let r = decoder.flush(chars.as_mut_ptr(), capacity, r.output);
        if r.kind != 0 { return Encoded::error(if r.kind >= 4 { 3 } else { 1 }, r.kind, r.detail); }
        // new String(ca, 0, cb.position()) owns only the used characters, not the temporary ca.
        let mut units = Vec::new();
        if units.try_reserve_exact(r.output as usize).is_err() { return Encoded::error(2, 0, 0); }
        units.extend_from_slice(&chars[..r.output as usize]);
        let mut result = Encoded::error(0, 0, 0);
        result.units = units;
        result
    }
    unsafe fn get_bytes(&mut self, input: *const u16, length: usize) -> Encoded {
        if self.encoder.is_none() {
            self.encoder = match Encoder::new_report(c"UTF-8") {
                Ok(e) => Some(e), Err(error) => return Encoded::thrown(error),
            };
        }
        let encoder = self.encoder.as_mut().unwrap();
        encoder.reset(); // before s.toCharArray(), including null input
        if input.is_null() { return Encoded::error(4, 0, 0); }
        let mut chars = Vec::new();
        if length > i32::MAX as usize || chars.try_reserve_exact(length).is_err() {
            return Encoded::error(2, 0, 0);
        }
        chars.extend_from_slice(std::slice::from_raw_parts(input, length));
        // Original float multiplication and saturating Java float->int conversion.
        let capacity = (length as f32 * encoder.max_bytes_per_char()) as i32;
        let mut bytes = Vec::new();
        if bytes.try_reserve_exact(capacity as usize).is_err() {
            return Encoded::error(2, 0, 0);
        }
        bytes.resize(capacity as usize, 0);
        if capacity == 0 { let mut result = Encoded::error(0, 0, 0); result.bytes = bytes; return result; }
        // Android CharsetEncoderICU is not ArrayEncoder: take original encode+flush branch.
        let encoded = match encoder.encode(chars.as_ptr(), length as i32, 0,
            bytes.as_mut_ptr(), capacity, 0, true) {
            Ok(result) => result, Err(error) => return Encoded::thrown(error.error),
        };
        if encoded.kind != 0 { return Encoded::coder_error(encoded); }
        let flushed = match encoder.flush(bytes.as_mut_ptr(), capacity, encoded.output) {
            Ok(result) => result, Err(error) => return Encoded::thrown(error.error),
        };
        if flushed.kind != 0 { return Encoded::coder_error(flushed); }
        if flushed.output as usize != bytes.len() {
            // Original Arrays.copyOf: release the max-sized temporary, and preserve the
            // allocation failure boundary rather than retaining unused capacity in the result.
            let mut copied = Vec::new();
            if copied.try_reserve_exact(flushed.output as usize).is_err() {
                return Encoded::error(2, 0, 0);
            }
            copied.extend_from_slice(&bytes[..flushed.output as usize]);
            bytes = copied;
        }
        let mut result = Encoded::error(0, 0, 0);
        result.bytes = bytes;
        result
    }
}
#[no_mangle]
pub extern "C" fn native_zip_coder_create_utf8() -> *mut c_void {
    Box::into_raw(Box::new(ZipCoder { encoder: None, decoder: None })).cast()
}
/// # Safety
/// coder is exclusively borrowed; input is null or readable for length UTF-16 units.
#[no_mangle]
pub unsafe extern "C" fn native_zip_coder_get_bytes(coder: *mut c_void,
    input: *const u16, length: usize) -> *mut c_void {
    Box::into_raw(Box::new((*coder.cast::<ZipCoder>()).get_bytes(input, length))).cast()
}
/// # Safety
/// Exclusive coder; length <= i32::MAX, input is null or readable for length bytes.
#[no_mangle]
pub unsafe extern "C" fn native_zip_coder_to_string(coder: *mut c_void,
    input: *const u8, length: usize) -> *mut c_void {
    Box::into_raw(Box::new((*coder.cast::<ZipCoder>()).decode_string(input, length))).cast()
}
/// # Safety
/// Result remains live; view is writable; returned bytes borrow the result.
#[no_mangle]
pub unsafe extern "C" fn native_zip_coder_result_view(result: *const c_void, view: *mut View) {
    let result = &*result.cast::<Encoded>();
    *view = View { code: result.code, coder_kind: result.kind, coder_detail: result.detail,
        bytes: result.bytes.as_ptr(), length: result.bytes.len(),
        units: result.units.as_ptr(), units_length: result.units.len(),
        original: &result.original };
}
/// # Safety
/// Consumes one unique encoded result.
#[no_mangle]
pub unsafe extern "C" fn native_zip_coder_result_destroy(result: *mut c_void) {
    drop(Box::from_raw(result.cast::<Encoded>()));
}
/// # Safety
/// Consumes the unique coder, with no operation in flight.
#[no_mangle]
pub unsafe extern "C" fn native_zip_coder_destroy(coder: *mut c_void) {
    drop(Box::from_raw(coder.cast::<ZipCoder>()));
}

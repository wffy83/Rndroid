// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CharsetDecoderICU's selected array-backed REPORT decode/flush boundary.
#![allow(missing_docs)]
use std::ffi::{c_char,c_void};
#[repr(C)]
#[derive(Clone,Copy)]
pub struct CoderResult {
    /// 0 underflow; 1 overflow; 2 malformed; 3 unmappable; 4 original ICU failure;
    /// 5 outer CharsetDecoder illegal state. Positions are absolute array positions.
    pub kind:i32, pub detail:i32, pub input:i32, pub output:i32,
}
extern "C" {
    pub fn native_icu_charset_decoder_create(name:*const c_char,report:bool,error:*mut i32)->*mut c_void;
    pub fn native_icu_charset_decoder_destroy(owner:*mut c_void);
    pub fn native_icu_charset_decoder_average_chars(owner:*mut c_void)->f32;
    /// Caller serializes the decoder, with valid disjoint arrays and positions.
    pub fn native_icu_charset_decoder_decode(owner:*mut c_void,input:*const u8,length:i32,
        position:i32,output:*mut u16,capacity:i32,offset:i32)->CoderResult;
    pub fn native_icu_charset_decoder_flush(owner:*mut c_void,output:*mut u16,
        capacity:i32,offset:i32)->CoderResult;
    pub fn native_icu_charset_decoder_reset(owner:*mut c_void);
}

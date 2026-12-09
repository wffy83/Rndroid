/* Copyright (C) 1996-2006, International Business Machines Corporation and others.
 * All Rights Reserved. See the original CharsetEncoderICU.java and ICU license. */
//! CharsetEncoderICU keeps its converter state here, not in StreamEncoder or PrintStream.
//! Selected REPLACE/REPLACE and REPORT/REPORT consumers; no Charset lookup facade.
#![allow(missing_docs)]
use native_icu_charset_encoder_abi::{CoderResult, EncoderResult, IcuFailure};
use std::{
    ffi::{c_char, c_void, CStr},
    ptr::NonNull,
};
extern "C" {
    fn native_charset_converter_encoder_open(
        name: *const c_char,
        error: *mut IcuFailure,
    ) -> *mut c_void;
    fn native_charset_converter_close(converter: *mut c_void);
    fn native_charset_converter_replacement(converter: *mut c_void, bytes: *mut u8) -> i32;
    fn native_charset_converter_configure_encode(
        converter: *mut c_void,
        bytes: *const u8,
        size: usize,
        report: bool,
        failure: *mut IcuFailure,
    ) -> i32;
    fn native_charset_converter_max_char_bytes(converter: *mut c_void) -> i32;
    fn native_charset_converter_average_char_bytes(converter: *mut c_void) -> f32;
    fn native_charset_converter_encode(
        converter: *mut c_void,
        input: *const u16,
        length: i32,
        output: *mut u8,
        capacity: i32,
        data: *mut i32,
        flush: bool,
        failure: *mut IcuFailure,
    ) -> i32;
    fn native_charset_converter_reset(converter: *mut c_void);
}
/// The original CharsetEncoderICU object owns its exclusive converter through final close.
pub struct Encoder {
    converter: NonNull<c_void>,
    replacement: [u8; 32],
    replacement_length: usize,
    average: f32,
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe { native_charset_converter_close(self.converter.as_ptr()) };
    }
}

impl Encoder {
    pub fn open(name: &CStr, report: bool) -> Result<Self, IcuFailure> {
        let mut failure = IcuFailure::success();
        let converter = NonNull::new(unsafe {
            native_charset_converter_encoder_open(name.as_ptr(), &mut failure)
        })
        .ok_or(failure)?;
        let average = unsafe { native_charset_converter_average_char_bytes(converter.as_ptr()) };
        let mut encoder = Self {
            converter,
            replacement: [0; 32],
            replacement_length: 0,
            average,
        };
        encoder.replacement_length =
            if [b"UTF-8".as_slice(), b"ISO-8859-1", b"US-ASCII"].contains(&name.to_bytes()) {
                encoder.replacement[0] = b'?';
                1
            } else {
                // NativeConverter.getSubstitutionBytes returns an empty array on ICU failure.
                let size = unsafe {
                    native_charset_converter_replacement(
                        converter.as_ptr(),
                        encoder.replacement.as_mut_ptr(),
                    )
                };
                size.max(0) as usize
            };
        let status = unsafe {
            native_charset_converter_configure_encode(
                converter.as_ptr(),
                encoder.replacement.as_ptr(),
                encoder.replacement_length,
                report,
                &mut failure,
            )
        };
        if status > 0 {
            return Err(failure);
        }
        Ok(encoder)
    }

    pub fn max_bytes_per_char(&self) -> i32 {
        unsafe { native_charset_converter_max_char_bytes(self.converter.as_ptr()) }
    }

    pub fn average_bytes_per_char(&self) -> f32 {
        self.average
    }

    pub fn replacement(&self) -> &[u8] {
        &self.replacement[..self.replacement_length]
    }

    /// # Safety
    /// Both spans and positions are valid and nonoverlapping through the conversion.
    pub unsafe fn encode(
        &mut self,
        input: *const u16,
        length: i32,
        position: i32,
        output: *mut u8,
        capacity: i32,
        offset: i32,
    ) -> EncoderResult {
        let mut r = CoderResult {
            kind: 0,
            detail: 0,
            input: position,
            output: offset,
        };
        let mut failure = IcuFailure::success();
        if position == length {
            return EncoderResult { coder: r, failure };
        }
        let mut data = [position, offset, 0];
        let error = unsafe {
            native_charset_converter_encode(
                self.converter.as_ptr(),
                input,
                length,
                output,
                capacity,
                data.as_mut_ptr(),
                false,
                &mut failure,
            )
        };
        r.input = (position + data[0] - data[2]).max(0);
        r.output = data[1];
        match error {
            15 => r.kind = 1,
            10 => {
                r.kind = 3;
                r.detail = data[2];
            }
            12 => {
                r.kind = 2;
                r.detail = data[2];
            }
            n if n > 0 => {
                r.kind = 4;
                r.detail = n;
            }
            _ => {}
        }
        EncoderResult { coder: r, failure }
    }
    /// # Safety
    /// Same exclusivity and output array contract as encode.
    pub unsafe fn flush(&mut self, output: *mut u8, capacity: i32, offset: i32) -> EncoderResult {
        let mut data = [0, offset, 0];
        let empty = [0u16; 0];
        let mut failure = IcuFailure::success();
        let error = unsafe {
            native_charset_converter_encode(
                self.converter.as_ptr(),
                empty.as_ptr(),
                0,
                output,
                capacity,
                data.as_mut_ptr(),
                true,
                &mut failure,
            )
        };
        let mut r = CoderResult {
            kind: 0,
            detail: 0,
            input: 0,
            output: data[1],
        };
        // Original implFlush finally resets ICU state even on overflow/error; the outer
        // CharsetEncoder state belongs to libcore and is deliberately not stored here.
        self.reset();
        match error {
            15 => r.kind = 1,
            11 if data[2] > 0 => {
                r.kind = 2;
                r.detail = data[2];
            }
            11 => {}
            n if n > 0 => {
                r.kind = 4;
                r.detail = n;
            }
            _ => {}
        }
        EncoderResult { coder: r, failure }
    }

    pub fn reset(&mut self) {
        unsafe { native_charset_converter_reset(self.converter.as_ptr()) };
    }
}

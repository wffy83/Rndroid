/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 2000, 2020, Oracle and/or its affiliates. All rights reserved.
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
//! Original java.nio.charset.CharsetEncoder selected REPLACE/REPLACE and REPORT/REPORT states.
//! ICU's conversion and converter state stay in CharsetEncoderICU's shared owner.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_charset_encoder;
#[cfg(not(native_framework_libcore))]
extern crate native_throwable_sdk_owner;

#[cfg(native_framework_libcore)]
use crate::native_icu_charset_encoder_owner::Encoder as IcuEncoder;
#[cfg(not(native_framework_libcore))]
use native_icu_charset_encoder::Encoder as IcuEncoder;
use native_icu_charset_encoder_abi as icu;
use std::ffi::CStr;
mod error;
pub use error::Error;
#[cfg(target_os="android")]
mod name;
#[cfg(target_os="android")]
pub use name::{NameError, input_charset_name};
pub use icu::CoderResult;
/// Original buffer positions committed by CharsetEncoderICU's finally, plus the
/// actual thrown Throwable. Callers publish positions before propagating error.
pub struct EncodingFailure { pub result: CoderResult, pub error: Error }
pub struct Encoder { owner: IcuEncoder, replacement: Vec<u8>, state: i32, report: bool }
pub enum ConversionError {
    Allocation(std::collections::TryReserveError),
    NegativeCapacity(i32),
    Coder(CoderResult),
    Throwable(Error),
}
// Completion facts only: no Throwable is built while an array/field loan is live.
enum EncodingFault { State(i32,i32), Native(icu::IcuFailure), NativeFlush(icu::IcuFailure) }
/// The original committed positions plus a primitive failure declaration.
/// Construct the thrown object only after all primitive and component field loans end.
pub struct EncodingDataFailure { pub result:CoderResult, fault:EncodingFault }
impl EncodingDataFailure {
    /// Same original constructor/catch sequence, executed outside array/field loans.
    pub fn finish(self)->EncodingFailure {
        let error=match self.fault {
            EncodingFault::State(from,to)=>Error::illegal_state(from,to),
            EncodingFault::Native(failure)=>unsafe{Error::icu(failure).malfunction()},
            EncodingFault::NativeFlush(failure)=>unsafe{Error::icu(failure)},
        };
        EncodingFailure{result:self.result,error}
    }
}
impl Encoder {
    pub fn average_bytes_per_char(&self) -> f32 {
        self.owner.average_bytes_per_char()
    }

    /// Original CharsetEncoder.encode(buffer), including the empty-input no-reset
    /// branch and allocation-before-reset ordering. The caller's position is updated even
    /// on coding failure; the returned vector retains the original output buffer capacity.
    /// # Safety
    /// input is non-null and readable through length; 0 <= *position <= length.
    pub unsafe fn encode_all(&mut self, input: *const u16, length: i32,
        position: &mut i32) -> Result<Vec<u8>, ConversionError> {
        let mut capacity = ((length - *position) as f32 * self.average_bytes_per_char()) as i32;
        let mut output = Vec::new();
        output.try_reserve_exact(capacity as usize).map_err(ConversionError::Allocation)?;
        output.resize(capacity as usize, 0);
        if capacity == 0 && *position == length { return Ok(output); }
        self.reset();
        let mut offset = 0;
        loop {
            let mut result = if *position < length {
                match self.encode(input, length, *position, output.as_mut_ptr(), capacity, offset, true) {
                    Ok(result) => result,
                    Err(error) => { *position = error.result.input; return Err(ConversionError::Throwable(error.error)); },
                }
            } else {
                CoderResult { kind: 0, detail: 0, input: *position, output: offset }
            };
            *position = result.input;
            if result.kind == 0 {
                result = self.flush(output.as_mut_ptr(), capacity, result.output)
                    .map_err(|error| ConversionError::Throwable(error.error))?;
            }
            offset = result.output;
            if result.kind == 0 {
                output.truncate(offset as usize);
                return Ok(output);
            }
            if result.kind != 1 { return Err(ConversionError::Coder(result)); }
            // Java int arithmetic wraps before ByteBuffer/CharBuffer.allocate checks n.
            capacity = capacity.wrapping_mul(2).wrapping_add(1);
            if capacity < 0 { return Err(ConversionError::NegativeCapacity(capacity)); }
            let mut grown = Vec::new();
            grown.try_reserve_exact(capacity as usize).map_err(ConversionError::Allocation)?;
            grown.resize(capacity as usize, 0);
            grown[..offset as usize].copy_from_slice(&output[..offset as usize]);
            output = grown;
        }
    }
    /// Constructs the original REPLACE encoder from its canonical ICU name.
    pub fn new(name: &CStr) -> Result<Self, Error> {
        Self::create(name, false)
    }
    /// Original ZipCoder encoder configured to REPORT malformed and unmappable input.
    pub fn new_report(name: &CStr) -> Result<Self, Error> {
        Self::create(name, true)
    }
    fn create(name: &CStr, report: bool) -> Result<Self, Error> {
        let owner = IcuEncoder::open(name, report).map_err(|failure| unsafe { Error::icu(failure) })?;
        let mut replacement = Vec::new();
        replacement.try_reserve_exact(owner.replacement().len()).map_err(|_| Error::allocation())?;
        replacement.extend_from_slice(owner.replacement());
        Ok(Self { owner, replacement, state: 0, report })
    }
    pub fn max_bytes_per_char(&self) -> f32 {
        self.owner.max_bytes_per_char() as f32
    }
    /// # Safety
    /// Arrays and positions are valid and nonoverlapping. No references into them are held
    /// across a sink callback; this method itself performs no user callback.
    #[allow(clippy::too_many_arguments)] // two original buffer spans plus end-of-input state
    pub unsafe fn encode(&mut self, input: *const u16, length: i32, position: i32,
        output: *mut u8, capacity: i32, offset: i32, end: bool) -> Result<CoderResult, EncodingFailure> {
        self.encode_data(input,length,position,output,capacity,offset,end)
            .map_err(EncodingDataFailure::finish)
    }
    /// Original encode state/primitive conversion without constructing a Throwable.
    /// # Safety
    /// Same validated, nonoverlapping primitive spans as encode. No pointer escapes;
    /// finish any returned failure after leaving primitive and component field loans.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn encode_data(&mut self,input:*const u16,length:i32,position:i32,
        output:*mut u8,capacity:i32,offset:i32,end:bool)->Result<CoderResult,EncodingDataFailure>{
        let mut r = CoderResult { kind: 0, detail: 0, input: position, output: offset };
        if self.state != 0 && self.state != 1 && !(end && self.state == 2) {
            return Err(EncodingDataFailure { result: r, fault: EncodingFault::State(self.state, if end { 2 } else { 1 }) });
        }
        self.state = if end { 2 } else { 1 };
        loop {
            let native = self.owner.encode(input, length, r.input, output, capacity, r.output);
            r = native.coder;
            if native.failure.kind != 0 {
                return Err(EncodingDataFailure { result: r, fault: EncodingFault::Native(native.failure) });
            }
            if r.kind == 1 { return Ok(r); }
            if r.kind == 0 {
                if !end || r.input == length { return Ok(r); }
                r.kind = 2;
                r.detail = length - r.input;
            }
            if self.report { return Ok(r); }
            if capacity - r.output < self.replacement.len() as i32 { r.kind = 1; return Ok(r); }
            std::ptr::copy_nonoverlapping(self.replacement.as_ptr(),
                output.add(r.output as usize), self.replacement.len());
            r.output += self.replacement.len() as i32;
            r.input += r.detail;
        }
    }
    /// # Safety
    /// output is writable through capacity, and offset is a valid buffer position.
    pub unsafe fn flush(&mut self, output: *mut u8, capacity: i32, offset: i32) -> Result<CoderResult, EncodingFailure> {
        self.flush_data(output, capacity, offset).map_err(EncodingDataFailure::finish)
    }
    /// Original flush conversion, deferring Throwable construction until the
    /// caller has ended its primitive output-array and encoder-field loans.
    /// # Safety
    /// Same validated primitive output span as flush; finish failures afterwards.
    pub unsafe fn flush_data(&mut self, output: *mut u8, capacity: i32, offset: i32) -> Result<CoderResult, EncodingDataFailure> {
        if self.state == 2 {
            let native = self.owner.flush(output, capacity, offset);
            let r = native.coder;
            if native.failure.kind != 0 { return Err(EncodingDataFailure { result: r, fault: EncodingFault::NativeFlush(native.failure) }); }
            if r.kind == 0 { self.state = 3; }
            return Ok(r);
        }
        let result = CoderResult { kind: 0, detail: 0, input: 0, output: offset };
        if self.state == 3 { Ok(result) } else {
            Err(EncodingDataFailure { result, fault: EncodingFault::State(self.state, 3) })
        }
    }
    pub fn reset(&mut self) {
        self.owner.reset();
        self.state = 0;
    }
}

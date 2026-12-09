// Copyright (C) 2010 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/util/Base64.java, all declared members.
//! Framework's independent Android codec; java.util.Base64 is a different original owner.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_android_util_base64;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
use native_framework::native_byte_array_storage;

#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
pub use native_core_oj::native_java_lang_string::value::SharedUtf16;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
/// Original Base64DataException constructor over the canonical Core Throwable.
pub mod data_exception;
/// Original input stream and its same Core InputStream capability.
pub mod input_stream;
/// Original output stream and its same Core OutputStream capability.
pub mod output_stream;
mod stream;
pub use data_exception::Base64DataException;
pub use input_stream::Base64InputStream;
pub use output_stream::Base64OutputStream;
mod bytes;
mod decoder;
mod encoder;
pub use bytes::ByteArray;
pub use decoder::Decoder;
pub use encoder::Encoder;
/// Original default encoding/decoding flags.
pub const DEFAULT: i32 = 0;
/// Omit trailing padding.
pub const NO_PADDING: i32 = 1;
/// Omit line terminators.
pub const NO_WRAP: i32 = 2;
/// Emit CRLF instead of LF, unless NO_WRAP is set.
pub const CRLF: i32 = 4;
/// Use the URL-safe alphabet.
pub const URL_SAFE: i32 = 8;
/// Original stream-only flag, ignored by these coders.
pub const NO_CLOSE: i32 = 16;
/// Original abstract Coder fields; output can escape and is captured once per process call.
/// - output / original member / same fixed mutable array / replacement or final coder/array drop.
pub struct CoderState {
    /// Caller-supplied output, including a null before the first allocation.
    pub output: Option<ByteArray>,
    /// Original committed output count, not reset on a thrown processing failure.
    pub op: i32,
}
/// Original package-private abstract Coder contract, with no default success body.
pub trait Coder {
    /// Original inherited output/count fields.
    fn fields(&self) -> &CoderState;
    /// Mutable original output/count fields for the actual stream caller.
    fn fields_mut(&mut self) -> &mut CoderState;
    /// Original process result; malformed encoding returns false, array faults throw.
    fn process(
        &mut self,
        input: Option<&ByteArray>,
        offset: i32,
        length: i32,
        finish: bool,
    ) -> Result<bool, CallbackFailure>;
    /// Original Java int arithmetic, including overflow.
    fn max_output_size(&self, length: i32) -> i32;
}
/// Original full-array decode; its input.length dereference precedes allocation.
pub fn decode(input: Option<&ByteArray>, flags: i32) -> Result<ByteArray, CallbackFailure> {
    let length = input
        .ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(&u(
                "Attempt to get length of null array",
            )))
        })?
        .len();
    decode_range(input, 0, length, flags)
}
/// Original ranged decode, without an added eager input/range check.
pub fn decode_range(
    input: Option<&ByteArray>,
    offset: i32,
    length: i32,
    flags: i32,
) -> Result<ByteArray, CallbackFailure> {
    let output = ByteArray::new(length.wrapping_mul(3) / 4)?;
    let mut coder = Decoder::new(flags, Some(output.clone()));
    if !coder.process(input, offset, length, true)? {
        return Err(native_throwable_sdk::illegal_argument_message(Some(&u(
            "bad base-64",
        ))));
    }
    if coder.coder.op == output.len() {
        return Ok(output);
    }
    let shortened = ByteArray::new(coder.coder.op)?;
    let copied = bytes::with_memory(Some(&output), Some(&shortened), |memory| {
            for index in 0..coder.coder.op {
                let value = memory.input(index)?;
                memory.output(index, value)?;
            }
            Ok::<_, bytes::Fault>(())
    });
    copied.map_err(bytes::Fault::original)?;
    Ok(shortened)
}
/// Original String.getBytes() uses Android's fixed UTF-8 default; reuse the one Core codec.
pub fn decode_string(
    input: Option<&SharedUtf16>,
    flags: i32,
) -> Result<ByteArray, CallbackFailure> {
    decode_utf16(input.map(|input| input.as_slice()), flags)
}
/// The same original String decoder over a synchronous UTF-16 loan. Native SDK
/// arguments need no new Java String identity/Arc solely to call String.getBytes.
pub fn decode_utf16(input: Option<&[u16]>, flags: i32) -> Result<ByteArray, CallbackFailure> {
    let input = input.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(&u(
        "Attempt to invoke virtual method 'byte[] java.lang.String.getBytes()' on a null object reference"))))?;
    let bytes = native_core_libart::native_charset_utils::to_utf8_bytes(input).map_err(
        |error| {
            let cause = error.into_cause();
            unsafe {
                CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                    error: native_thread_abi::Failure {
                        payload: cause.context,
                        destroy: cause.release,
                        describe: cause.describe,
                    },
                    thread_death: cause.readout.operations.thread_death,
                    print_stack: cause.print_stack,
                    readout: cause.readout,
                })
            }
        },
    )?;
    decode(Some(&ByteArray::from_vec(bytes)?), flags)
}
/// Original full-array encode, including its first input.length dereference.
pub fn encode(input: Option<&ByteArray>, flags: i32) -> Result<ByteArray, CallbackFailure> {
    let length = input
        .ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(&u(
                "Attempt to get length of null array",
            )))
        })?
        .len();
    encode_range(input, 0, length, flags)
}
/// Original exact output-size arithmetic precedes input access.
pub fn encode_range(
    input: Option<&ByteArray>,
    offset: i32,
    length: i32,
    flags: i32,
) -> Result<ByteArray, CallbackFailure> {
    let mut coder = Encoder::new(flags, None);
    let mut size = (length / 3).wrapping_mul(4);
    if coder.do_padding() {
        if length % 3 > 0 {
            size = size.wrapping_add(4);
        }
    } else {
        match length % 3 {
            1 => size = size.wrapping_add(2),
            2 => size = size.wrapping_add(3),
            _ => {}
        }
    }
    if coder.do_newline() && length > 0 {
        size = size.wrapping_add(
            ((length.wrapping_sub(1) / (3 * Encoder::LINE_GROUPS)).wrapping_add(1))
                .wrapping_mul(if coder.do_cr() { 2 } else { 1 }),
        );
    }
    let output = ByteArray::new(size)?;
    coder.coder.output = Some(output.clone());
    coder.process(input, offset, length, true)?;
    // Original Java asserts are disabled for the reference product.
    Ok(output)
}
/// Original full-array String result, with its guaranteed US-ASCII charset.
pub fn encode_to_string(
    input: Option<&ByteArray>,
    flags: i32,
) -> Result<SharedUtf16, CallbackFailure> {
    ascii_string(encode(input, flags)?)
}
/// Original ranged String result, with no preliminary argument validation.
pub fn encode_range_to_string(
    input: Option<&ByteArray>,
    offset: i32,
    length: i32,
    flags: i32,
) -> Result<SharedUtf16, CallbackFailure> {
    ascii_string(encode_range(input, offset, length, flags)?)
}
fn ascii_string(bytes: ByteArray) -> Result<SharedUtf16, CallbackFailure> {
    let text = bytes.ascii_units()?;
    Ok(Arc::new(text))
}
fn u(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

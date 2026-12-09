// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! com/android/modules/utils/FastDataInput.java and FastDataOutput.java.
//! VMRuntime/nonmoving-array addresses become the same canonical fixed byte[]
//! allocations used by Core IO. Primitive loans end before virtual IO calls. The existing Core modified UTF-8 codec stays in the Core artifact.
//! No implicit close/flush occurs on Drop. A caller supplying a stream alias
//! retains that same alias; release detaches it without closing it.

#[cfg(not(native_framework_libcore))]
extern crate self as native_fast_data;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
use native_framework::native_byte_array_storage;
#[cfg(all(not(target_os = "android"), not(native_framework_libcore)))]
extern crate native_byte_array_storage;
#[cfg(not(native_framework_libcore))]
extern crate native_modified_utf8;

use crate::native_modified_utf8 as modified_utf8;
use std::{
    collections::HashMap,
    io::{self, Read, Write},
    sync::Arc,
};

pub use crate::native_byte_array_storage::ByteArray;
pub mod stream;
#[cfg(target_os = "android")]
pub use stream::{CoreInput, CoreOutput};
pub use stream::{Input, Output};
pub mod input;
pub mod output;
pub use input::FastDataInput;
pub use output::{FastDataOutput, OutputBuffer};
/// Original per-instance default buffer capacity.
pub const DEFAULT_BUFFER_SIZE: usize = 32_768;
/// Largest unsigned-short value and the new-interned-string sentinel.
pub const MAX_UNSIGNED_SHORT: usize = 65_535;
/// Immutable UTF-16 data retaining the original interned-string alias.
pub type SharedString = Arc<Vec<u16>>;

/// Producer facts, independent of the native stream's own error payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Original EOFException at a required read.
    Eof,
    /// Original message-less IllegalArgumentException for a short buffer.
    IllegalArgument,
    /// Original IllegalStateException at a release/rebind precondition.
    IllegalState(&'static str),
    /// Original null stream, array, or string dereference.
    NullPointer,
    /// Original arraycopy or array-index bounds failure.
    Bounds,
    /// Original UnsupportedOperationException.
    Unsupported,
    /// Original allocation failure.
    OutOfMemory,
    /// Original ModifiedUtf8 malformed-input diagnostic.
    UtfDataFormat(String),
    /// Signed length from ArtFastDataOutput, unsigned length from FastDataOutput.
    EncodedStringTooLong(i64),
}
impl std::fmt::Display for Failure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Eof
            | Self::IllegalArgument
            | Self::NullPointer
            | Self::Bounds
            | Self::Unsupported
            | Self::OutOfMemory => Ok(()),
            Self::IllegalState(message) => output.write_str(message),
            Self::UtfDataFormat(message) => output.write_str(message),
            Self::EncodedStringTooLong(length) => {
                write!(output, "Modified UTF-8 length too large: {length}")
            }
        }
    }
}
impl std::error::Error for Failure {}
/// Reads this FastData producer's fact, without classifying upstream failures.
pub fn failure(error: &io::Error) -> Option<&Failure> {
    error
        .get_ref()
        .and_then(|error| error.downcast_ref::<Failure>())
}
pub(in crate::native_fast_data) fn error(failure: Failure) -> io::Error {
    let kind = match failure {
        Failure::Eof => io::ErrorKind::UnexpectedEof,
        Failure::UtfDataFormat(_) => io::ErrorKind::InvalidData,
        Failure::EncodedStringTooLong(_) | Failure::IllegalArgument | Failure::Bounds => {
            io::ErrorKind::InvalidInput
        }
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, failure)
}
/// The original overridable UTF behavior. This is specific to FastData's two
/// original codecs; it carries no stream, registry, cache, or Java class shape.
pub trait UtfCodec {
    /// Selects the original ART drain/encoding control flow.
    fn is_art(&self) -> bool;
    /// Counts payload bytes without a prefix or terminator.
    fn count_bytes(&self, value: &[u16]) -> usize;
    /// Positive length on success, negative required length if storage is short.
    /// ART also writes the original terminating NUL, excluded from the length.
    fn encode(&self, value: &[u16], output: &mut [u8], offset: usize) -> io::Result<i32>;
    /// Storage includes a spare byte at length for ART's temporary terminator.
    fn decode(&self, input: &mut [u8], length: usize) -> io::Result<SharedString>;
}

/// Original modules-utils.ModifiedUtf8 three-byte UTF-16-unit codec.
#[derive(Clone, Copy, Default)]
pub struct ModifiedUtf8;
impl UtfCodec for ModifiedUtf8 {
    fn is_art(&self) -> bool {
        false
    }
    fn count_bytes(&self, value: &[u16]) -> usize {
        modified_utf8::count_bytes(value)
    }
    fn encode(&self, value: &[u16], output: &mut [u8], offset: usize) -> io::Result<i32> {
        let length = self.count_bytes(value);
        if offset > output.len() || length > output.len() - offset {
            return Ok(-(length as i32));
        }
        modified_utf8::encode_into(value, &mut output[offset..offset + length]);
        Ok(length as i32)
    }
    fn decode(&self, input: &mut [u8], length: usize) -> io::Result<SharedString> {
        let mut units = Vec::new();
        units
            .try_reserve_exact(length)
            .map_err(|_| error(Failure::OutOfMemory))?;
        units.resize(length, 0);
        let count = modified_utf8::decode_into(&input[..length], &mut units)
            .map_err(|failure| error(Failure::UtfDataFormat(failure.modified_utf8_message())))?;
        units.truncate(count);
        Ok(Arc::new(units))
    }
}

/// Allocates an original fixed byte array, preserving its own allocation failure.
pub(in crate::native_fast_data) fn array(length: usize) -> io::Result<ByteArray> {
    ByteArray::new(i32::try_from(length).map_err(|_| error(Failure::OutOfMemory))?)
        .map_err(|_| error(Failure::OutOfMemory))
}
pub(in crate::native_fast_data) fn arraycopy(
    target: Option<&ByteArray>,
    at: i32,
    source: &ByteArray,
    from: i32,
    count: i32,
) -> io::Result<()> {
    let target = target.ok_or_else(|| error(Failure::NullPointer))?;
    target
        .copy_from(at, Some(source), from, count)
        .map_err(|_| error(Failure::Bounds))
}

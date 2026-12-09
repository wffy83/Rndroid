// Copyright (C) 2008 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/util/BackupUtils.java.
//!
//! The stateless utility class folds into functions over borrowed Native streams.
//! The original DataInputStream/DataOutputStream modified UTF-8 algorithm remains
//! in Core; these functions add only BackupUtils' nullable marker and retain the
//! original complete-payload decode and marker-before-writeUTF failure ordering.
//! No stream, callback, lock, process state or external resource is retained.

use crate::native_modified_utf8 as modified_utf8;
use native_handler_runtime::CallbackFailure;
use std::collections::TryReserveError;
use std::fmt;
use std::io::{self, Read, Write};

/// Original BackupUtils.NULL marker.
pub const NULL: i32 = 0;
/// Original BackupUtils.NOT_NULL marker.
pub const NOT_NULL: i32 = 1;

/// Original backup version mismatch, represented as owner error data rather than
/// a Java Exception subclass. Both constructors preserve nullable UTF-16 text.
///
/// Holding table:
/// - message / member / original nullable UTF-16 diagnostic / error Drop.
/// - cause / member / same supplied Native failure and its owned payload / error
///   Drop; independently cloned failures keep their own original lifetime.
///
/// The Java static nested exception has no outer BackupUtils reference. There
/// are no GC, callback, registration, thread or explicit-close obligations.
#[derive(Debug)]
pub struct BadVersion {
    message: Option<Vec<u16>>,
    cause: Option<CallbackFailure>,
}

impl BadVersion {
    /// Original BadVersionException(String), with no cause.
    pub fn new(message: Option<Vec<u16>>) -> Self {
        Self { message, cause: None }
    }

    /// Original BadVersionException(String, Throwable), retaining the same cause.
    pub fn with_cause(message: Option<Vec<u16>>, cause: Option<CallbackFailure>) -> Self {
        Self { message, cause }
    }

    /// Borrows the original nullable message, including unpaired UTF-16 units.
    pub fn message(&self) -> Option<&[u16]> {
        self.message.as_deref()
    }

    /// Borrows the same supplied cause without reconstructing an error.
    pub fn cause(&self) -> Option<&CallbackFailure> {
        self.cause.as_ref()
    }
}

impl fmt::Display for BadVersion {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Native diagnostic formatting does not change the stored UTF-16 message.
        output.write_str("android.util.BackupUtils$BadVersionException")?;
        if let Some(message) = &self.message {
            write!(output, ": {}", String::from_utf16_lossy(message))?;
        }
        Ok(())
    }
}

impl std::error::Error for BadVersion {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause.as_ref().map(|cause| cause as &dyn std::error::Error)
    }
}

/// Native failure facts for the original IOException, UTFDataFormatException
/// and OutOfMemoryError branches. A caller preserves these categories at its
/// existing catch/SDK boundary; allocation failure is never an IOException.
///
/// Holding table: each variant owns its diagnostic or original failure until
/// error Drop. None retains a borrowed stream or a partially decoded value.
#[derive(Debug)]
pub enum StreamError {
    /// Original input/output failure, including EOF before the complete packet.
    Io(io::Error),
    /// Original malformed/too-long modified UTF-8 diagnostic.
    UtfDataFormat(String),
    /// Failure allocating the original encoded/decoded value storage.
    Allocation(TryReserveError),
}

impl fmt::Display for StreamError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(output),
            Self::UtfDataFormat(message) => output.write_str(message),
            Self::Allocation(error) => error.fmt(output),
        }
    }
}

impl std::error::Error for StreamError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Allocation(error) => Some(error),
            Self::UtfDataFormat(_) => None,
        }
    }
}

impl From<io::Error> for StreamError {
    fn from(error: io::Error) -> Self { Self::Io(error) }
}

/// Original readString. Every marker other than NOT_NULL returns null without
/// consuming a UTF length or payload. A present value preserves every UTF-16
/// unit, including embedded NUL and unpaired surrogates.
///
/// The caller owns and closes the stream. Failure leaves its consumed prefix in
/// place, and malformed UTF is reported only after the full payload was read.
pub fn read_string(input: &mut dyn Read) -> Result<Option<Vec<u16>>, StreamError> {
    let mut marker = [0];
    input.read_exact(&mut marker)?;
    if i32::from(marker[0]) != NOT_NULL {
        return Ok(None);
    }

    let mut length = [0; 2];
    input.read_exact(&mut length)?;
    let length = usize::from(u16::from_be_bytes(length));
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(StreamError::Allocation)?;
    bytes.resize(length, 0);
    let mut units = Vec::new();
    units.try_reserve_exact(length).map_err(StreamError::Allocation)?;
    units.resize(length, 0);
    input.read_exact(&mut bytes)?;
    let count = modified_utf8::decode_into(&bytes, &mut units)
        .map_err(|error| StreamError::UtfDataFormat(error.data_input_message()))?;
    units.truncate(count);
    Ok(Some(units))
}

/// Original writeString. The nullable marker is written first; a present value
/// then writes the original unsigned 16-bit byte length and modified UTF-8.
///
/// An oversized value fails after its NOT_NULL marker and before any UTF packet
/// bytes. No flush/close, rewind or rollback is added on success or failure.
pub fn write_string(output: &mut dyn Write, value: Option<&[u16]>)
    -> Result<(), StreamError> {
    let Some(value) = value else {
        output.write_all(&[NULL as u8])?;
        return Ok(());
    };
    output.write_all(&[NOT_NULL as u8])?;
    let length = modified_utf8::count_bytes(value);
    if length > usize::from(u16::MAX) {
        return Err(StreamError::UtfDataFormat(format!(
            "encoded string too long: {length} bytes")));
    }
    let mut packet = Vec::new();
    packet.try_reserve_exact(length + 2).map_err(StreamError::Allocation)?;
    packet.resize(length + 2, 0);
    packet[..2].copy_from_slice(&(length as u16).to_be_bytes());
    modified_utf8::encode_into(value, &mut packet[2..]);
    output.write_all(&packet)?;
    Ok(())
}

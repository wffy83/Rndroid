// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/SystemProperties.java
// Copyright (C) 2006 The Android Open Source Project

//! Original SystemProperties write failure and its SDK projection.
use native_handler_runtime::CallbackFailure;
use native_throwable_print_abi::BorrowedException;
#[cfg(native_framework_libcore)]
use crate::native_throwable_sdk;
#[cfg(not(native_framework_libcore))]
use std::ffi::{c_void, CStr};
use std::fmt;
#[repr(u8)]
#[derive(Clone, Copy, Debug)]
/// Original catch categories. Other preserves Error or opaque failures instead of
/// treating an unknown failure as a RuntimeException.
pub enum Kind {
    /// Original IllegalArgumentException preflight failure.
    InvalidArgument = 1,
    /// Original RuntimeException family, excluding Error/opaque failures.
    Runtime = 2,
    /// Original Error or opaque failure whose category must not be guessed.
    Other = 3,
}
/// Producer exception returned by a public API, with its original readout and allocation.
#[derive(Clone, Debug)]
pub struct Error {
    failure: CallbackFailure,
    kind: Kind,
}
impl Error {
    /// Adopt the same owner's failure, without recapture or string reconstruction.
    pub fn from_failure(failure: CallbackFailure) -> Self {
        let kind = if native_throwable_sdk::has_catch_membership(
            &failure,
            native_throwable_sdk::CatchMembership::IllegalArgument,
        ) {
            Kind::InvalidArgument
        } else if native_throwable_sdk::borrowed_readout(&failure)
            .is_some_and(|r| r.operations.runtime_exception)
        {
            Kind::Runtime
        } else {
            Kind::Other
        };
        Self { failure, kind }
    }
    /// Actual producer classification, not a message heuristic.
    pub fn kind(&self) -> Kind {
        self.kind
    }
    /// Borrow the same Throwable while this error stays alive.
    pub fn exception_readout(&self) -> BorrowedException {
        native_throwable_sdk::borrowed_readout(&self.failure)
            .unwrap_or(BorrowedException::UNAVAILABLE)
    }
    /// Transfer the exact canonical failure back to the original caller.
    pub fn into_failure(self) -> CallbackFailure {
        self.failure
    }
    /// Transfer through existing cache API result layouts, now paired end-to-end with CF handles.
    #[cfg(not(native_framework_libcore))]
    pub fn into_wire(self) -> WriteResult {
        WriteResult {
            exception: self.failure.into_owned_handle(),
            kind: self.kind as u8,
        }
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.failure, f)
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.failure)
    }
}
/// Existing cache API result layout; the pointer owns one canonical failure handle.
#[cfg(not(native_framework_libcore))]
#[repr(C)]
pub struct WriteResult {
    /// One owned canonical failure handle; null for success.
    pub exception: *mut c_void,
    /// Producer diagnostic category; receivers retain the original failure facts.
    pub kind: u8,
}
#[cfg(not(native_framework_libcore))]
impl WriteResult {
    /// Original success carries no failure or exception category.
    pub const OK: Self = Self {
        exception: std::ptr::null_mut(),
        kind: 0,
    };
    /// Publishes one real result, never a formatted replacement.
    pub fn from_result(value: Result<(), Error>) -> Self {
        value.map_or_else(Error::into_wire, |()| Self::OK)
    }
    /// # Safety
    /// Transfers a live success or unconsumed result from this same compiled platform.
    pub unsafe fn into_result(self) -> Result<(), Error> {
        if self.exception.is_null() {
            Ok(())
        } else {
            // The kind byte is diagnostic; re-read the original Throwable facts, not a wire hint.
            Err(Error::from_failure(CallbackFailure::from_owned_handle(
                self.exception,
            )))
        }
    }
}
#[cfg(not(native_framework_libcore))]
extern "C" {
    fn native_system_properties_sdk_set(
        key: *const u16,
        key_length: usize,
        key_present: bool,
        value: *const u16,
        value_length: usize,
        value_present: bool,
    ) -> *mut c_void;
}
/// Full original nullable UTF-16 SystemProperties.set.
#[cfg(not(native_framework_libcore))]
pub fn set_utf16(key: Option<&[u16]>, value: Option<&[u16]>) -> Result<(), Error> {
    let failure = unsafe {
        native_system_properties_sdk_set(
            key.map_or(std::ptr::null(), |v| v.as_ptr()),
            key.map_or(0, |v| v.len()),
            key.is_some(),
            value.map_or(std::ptr::null(), |v| v.as_ptr()),
            value.map_or(0, |v| v.len()),
            value.is_some(),
        )
    };
    if failure.is_null() {
        Ok(())
    } else {
        Err(Error::from_failure(unsafe {
            CallbackFailure::from_owned_handle(failure)
        }))
    }
}
/// Existing UTF-8 SDK convenience. Owner code performs the original validation and native call.
#[cfg(not(native_framework_libcore))]
pub fn set(key: &str, value: &str) -> Result<(), Error> {
    let key: Vec<u16> = key.encode_utf16().collect();
    let value: Vec<u16> = value.encode_utf16().collect();
    set_utf16(Some(&key), Some(&value))
}
/// Legacy cache SDK convenience; in-product cache owner calls the Rust owner directly.
#[cfg(not(native_framework_libcore))]
pub fn set_nonce(key: &CStr, value: i64) -> Result<(), Error> {
    let key = key
        .to_str()
        .map_err(|error| Error::from_failure(CallbackFailure::new(error)))?;
    set(key, &value.to_string())
}

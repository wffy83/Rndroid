// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/ColorSpace.java
// Copyright (C) 2016 The Android Open Source Project

//! ColorSpace's original named-lookup/native-allocation failures. Stateless C-ABI references
//! to the shared Throwable owner; no client palette, exception registry or VM class state.
#![allow(missing_docs)]
use native_throwable_print_abi::{leaf, LocalExceptionReadout};
use std::{ffi::c_void, ptr::NonNull};

#[repr(u8)]
#[derive(Clone, Copy, Debug)]
pub enum Kind { InvalidOrdinal = 1, NativeAllocation = 2, InvalidTransfer = 3 }

/// Null is success. A returned wire transfers one leaf reference; a borrowed wire does not.
#[repr(C)]
pub struct ErrorWire { pub exception: *mut c_void, pub kind: u8 }
impl ErrorWire {
    pub const OK: Self = Self { exception: std::ptr::null_mut(), kind: 0 };
    /// # Safety
    /// Adopt an unconsumed result returned by the paired owner, including success.
    pub unsafe fn into_result(self) -> Result<(), Error> {
        let Some(exception) = NonNull::new(self.exception) else { return Ok(()); };
        let kind = match self.kind { 1 => Kind::InvalidOrdinal, 2 => Kind::NativeAllocation, 3 => Kind::InvalidTransfer,
            _ => unreachable!("paired ColorSpace exception kind") };
        Err(Error { exception, kind })
    }
    /// # Safety
    /// Borrows a live, non-success wire for this call; acquires an independent reference.
    pub unsafe fn copy_error(&self) -> Error {
        leaf::native_throwable_leaf_retain(self.exception);
        Self { exception: self.exception, kind: self.kind }.into_result()
            .expect_err("paired ColorSpace failure callback")
    }
}

#[derive(Debug)]
pub struct Error { exception: NonNull<c_void>, kind: Kind }
// Shared Throwable leaves and their retained Native captures are immutable/thread-safe.
unsafe impl Send for Error {}
unsafe impl Sync for Error {}
static READOUT: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
    describe: Some(leaf::native_throwable_leaf_describe_utf8),
    print_stack: Some(leaf::native_throwable_leaf_print),
    leaf_view: Some(leaf::native_throwable_leaf_view), java_error: false, thread_death: false, runtime_exception: true,
    root_view: None, get_cause: None, unknown_host: false, dead_system: false,
};
static INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout {
    describe: None, ..READOUT
};
impl Error {
    pub fn kind(&self) -> Kind { self.kind }
    pub fn readout(&self) -> &'static LocalExceptionReadout {
        if self.description().code() == 0 { &READOUT } else { &INCOMPLETE }
    }
    pub fn borrow_wire(&self) -> ErrorWire {
        ErrorWire { exception: self.exception.as_ptr(), kind: self.kind as u8 }
    }
    /// Transfers the same shared Throwable leaf across a local Framework callback.
    /// No text, class reconstruction or new exception capture replaces its owner.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        let operations = *self.readout();
        let wire = self.into_wire();
        unsafe { native_handler_runtime::CallbackFailure::from_uncaught(
            native_thread_abi::UncaughtFailure {
                error: native_thread_abi::Failure { payload: wire.exception,
                    destroy: Some(leaf::native_throwable_leaf_release),
                    describe: operations.describe },
                thread_death: operations.thread_death,
                print_stack: operations.print_stack,
                readout: native_throwable_print_abi::BorrowedException {
                    context: wire.exception, operations },
            }) }
    }
    pub fn into_wire(self) -> ErrorWire {
        let owned = std::mem::ManuallyDrop::new(self);
        owned.borrow_wire()
    }
    fn description(&self) -> &native_throwable_text_abi::Description {
        unsafe { &*leaf::native_throwable_leaf_view(self.exception.as_ptr()).description }
    }
}
impl Clone for Error {
    fn clone(&self) -> Self { unsafe { self.borrow_wire().copy_error() } }
}
impl Drop for Error {
    fn drop(&mut self) { unsafe { leaf::native_throwable_leaf_release(self.exception.as_ptr()); } }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let description = self.description();
        match description.class_name() {
            Some(class) => {
                f.write_str(class)?;
                if let Some(message) = description.message() {
                    write!(f, ": {}", String::from_utf16_lossy(message))?;
                }
                Ok(())
            }
            None => write!(f, "ColorSpace exception text unavailable ({})", description.code()),
        }
    }
}
impl std::error::Error for Error {}

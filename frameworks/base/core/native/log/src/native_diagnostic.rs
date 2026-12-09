// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Log's finite Native diagnostic cause for EventLog payload failures. No Throwable
//! root, Class/type lookup, exception constructor or second stack formatter is created.
use native_throwable_print_abi::CallResult;
use native_throwable_text_abi::Description;
use std::{error::Error, ffi::c_void, sync::Arc};

/// The exact existing Core native renderer, supplied by its real same-platform caller.
/// A typed function reference avoids copying the renderer or introducing a Core/Log metadata cycle.
pub use crate::native_log_output::NativePrinter;

/// A flat, actual Native diagnostic and its original captured stack.
/// Holding table:
/// - owner / owning / actual Native error and same immutable trace / last retained report.
/// - description / owned diagnostic data / printable Native label/message, no Class fact / report drop.
/// - trace, printer / loan bound to owner and resident platform code / same capture / report drop.
pub struct NativeDiagnosticCause {
    owner: Arc<dyn Error + Send + Sync>,
    description: Description,
    trace: *const c_void,
    printer: NativePrinter,
}
// The constructor admits only immutable, thread-safe Native captures and their actual owner.
unsafe impl Send for NativeDiagnosticCause {}
unsafe impl Sync for NativeDiagnosticCause {}
impl NativeDiagnosticCause {
    /// Binds the actual flat Native error to its own description, capture and mature renderer.
    /// # Safety
    /// owner keeps this exact nonnull immutable trace and all code valid through final release
    /// on any permitted thread. printer is the actual canonical Core renderer. This is a flat
    /// diagnostic with no hidden cause/suppressed graph, not a substitute for a canonical CF.
    pub unsafe fn new(owner: Arc<dyn Error + Send + Sync>, description: Description,
        trace: *const c_void, printer: NativePrinter) -> Result<Self, CallResult> {
        if description.code() != 0 || trace.is_null() {
            return Err(CallResult::FormatCode(native_throwable_print_abi::FormatCode::Allocation));
        }
        Ok(Self { owner, description, trace, printer })
    }
    /// The same original Native error; a handler may retain its enclosing report.
    pub fn error(&self) -> &(dyn Error + Send + Sync) { self.owner.as_ref() }
    /// Actual diagnostic text, independent of Java class/type membership.
    pub fn description(&self) -> &Description { &self.description }
    /// Borrows this same capture while this cause remains retained.
    pub fn trace(&self) -> *const c_void { self.trace }
    /// Borrows the canonical renderer, bound by the original constructor contract.
    pub fn printer(&self) -> NativePrinter { self.printer }
}

/// Log's own capture and message, retaining the same Native cause across handler escape.
/// Holding table: cause / owned / same original diagnostic error / final handler/report drop.
/// description,trace / owned / report-site message and capture / final report drop.
pub struct NativeWtf {
    description: Description,
    trace: *mut c_void,
    cause: NativeDiagnosticCause,
}
unsafe impl Send for NativeWtf {}
unsafe impl Sync for NativeWtf {}
impl NativeWtf {
    pub(super) fn new(message: Option<&[u16]>, cause: NativeDiagnosticCause)
        -> Result<Self, CallResult> {
        extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
        let trace = unsafe { native_stack_trace_capture() };
        if trace.is_null() {
            return Err(CallResult::FormatCode(native_throwable_print_abi::FormatCode::Allocation));
        }
        let description = Description::utf16("Log.WTF", message);
        let value = Self { description, trace, cause };
        if value.description.code() != 0 {
            return Err(CallResult::FormatCode(native_throwable_print_abi::FormatCode::Allocation));
        }
        Ok(value)
    }
    /// Same nullable WTF message and Native diagnostic label.
    pub fn description(&self) -> &Description { &self.description }
    /// Same Log-site capture, never a second capture at the reporting owner.
    pub fn trace(&self) -> *const c_void { self.trace }
    /// Same cause and owner, retained through every handler/read RETURN.
    pub fn cause(&self) -> &NativeDiagnosticCause { &self.cause }
}
impl Drop for NativeWtf {
    fn drop(&mut self) {
        extern "C" { fn native_stack_trace_release(trace: *mut c_void); }
        unsafe { native_stack_trace_release(self.trace); }
    }
}

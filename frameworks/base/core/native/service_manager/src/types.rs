// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/ServiceManager.java
// Copyright (C) 2007 The Android Open Source Project

//! ServiceManager's original dump flags and its checked lookup exception.
use native_binder_failure_sdk::BinderFailure;
use std::ffi::c_void;
use native_throwable_print_abi::{leaf, BorrowedException, Cause, LocalExceptionReadout};

static SERVICE_NOT_FOUND_READOUT: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
    describe: Some(leaf::native_throwable_leaf_describe_utf8),
    print_stack: Some(leaf::native_throwable_leaf_print),
    leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
    unknown_host: false, dead_system: false, java_error: false, thread_death: false, runtime_exception: false,
};
const SERVICE_NOT_FOUND_PREFIX: &str = "No service published for: ";

/// ServiceManager's original checked exception, retaining the shared Throwable owner and
/// the capture made by getServiceOrThrow, rather than a name inferred from a lookup status.
pub struct ServiceNotFoundException {
    original: binder::LocalException,
    message: String,
}
impl ServiceNotFoundException {
    pub(super) fn new(name: &str) -> Self {
        Self::construct(format!("{SERVICE_NOT_FOUND_PREFIX}{name}")).0
    }
    /// Original explicit ServiceNotFoundException(String) constructor completion for a new
    /// in-platform caller. Failed trace/message construction releases the partial original
    /// object before returning the actual OOME. Existing Fetcher signatures are unchanged.
    pub fn try_new(name: &str) -> Result<Self, super::CallbackFailure> {
        let mut message = String::new();
        let length = SERVICE_NOT_FOUND_PREFIX.len().checked_add(name.len())
            .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
        message.try_reserve_exact(length).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        message.push_str(SERVICE_NOT_FOUND_PREFIX);
        message.push_str(name);
        let (original, complete) = Self::construct(message);
        if complete { Ok(original) } else {
            drop(original);
            Err(native_throwable_sdk::out_of_memory_failure())
        }
    }
    fn construct(message: String) -> (Self, bool) {
        // The derived constructor evaluates the super message argument before Throwable's
        // fillInStackTrace. Its stored message is then allocated by the shared text owner.
        extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
        let (original, complete) = unsafe {
            let trace = native_stack_trace_capture();
            let description = native_throwable_text_abi::Description::utf8(
                "android.os.ServiceManager$ServiceNotFoundException", Some(&message))
                .with_catch_membership(native_throwable_text_abi::CatchMembership::Exception);
            let complete = !trace.is_null() && description.code() == 0;
            let original = binder::LocalException::from_owned(leaf::native_throwable_leaf_create(
                description, trace),
                (&SERVICE_NOT_FOUND_READOUT as *const LocalExceptionReadout).cast(),
                leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release);
            (original, complete)
        };
        (Self { original, message }, complete)
    }
    /// Original exception detail message, distinct from Throwable.toString.
    pub fn message(&self) -> &str { &self.message }
    /// Transfers this exception reference to Throwable(message,cause). The shared leaf
    /// remains retained until that root releases it; none of its fields are copied.
    pub fn into_cause(self) -> Cause {
        let (context, _, _, release) = self.original.into_raw_parts();
        Cause { context, release: Some(release),
            describe: SERVICE_NOT_FOUND_READOUT.describe,
            print_stack: SERVICE_NOT_FOUND_READOUT.print_stack,
            readout: BorrowedException { context, operations: SERVICE_NOT_FOUND_READOUT } }
    }
}
impl std::fmt::Display for ServiceNotFoundException {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "android.os.ServiceManager$ServiceNotFoundException: {}", self.message)
    }
}
impl std::fmt::Debug for ServiceNotFoundException {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}
impl std::error::Error for ServiceNotFoundException {}

/// The original getServiceOrThrow catch boundary; only NotFound is caught by a Fetcher.
#[derive(Debug)]
pub enum GetServiceError {
    /// Actual non-remote lookup failure from the single ServiceManager owner.
    Lookup(BinderFailure),
    /// getService returned null, followed by the original checked exception constructor.
    NotFound(ServiceNotFoundException),
}
impl std::fmt::Display for GetServiceError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Lookup(error) => std::fmt::Display::fmt(error, output),
            Self::NotFound(error) => std::fmt::Display::fmt(error, output),
        }
    }
}
impl std::error::Error for GetServiceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Lookup(error) => Some(error), Self::NotFound(error) => Some(error) }
    }
}


/// IServiceManager's critical-priority dump bit.
pub const DUMP_FLAG_PRIORITY_CRITICAL: i32 = 1 << 0;
/// IServiceManager's high-priority dump bit.
pub const DUMP_FLAG_PRIORITY_HIGH: i32 = 1 << 1;
/// IServiceManager's normal-priority dump bit.
pub const DUMP_FLAG_PRIORITY_NORMAL: i32 = 1 << 2;
/// IServiceManager's default (unclassified) dump bit.
pub const DUMP_FLAG_PRIORITY_DEFAULT: i32 = 1 << 3;
/// IServiceManager's protocol-buffer dump bit.
pub const DUMP_FLAG_PROTO: i32 = 1 << 4;

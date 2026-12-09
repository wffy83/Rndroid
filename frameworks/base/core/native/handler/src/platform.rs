// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Handler.java
// Copyright (C) 2006 The Android Open Source Project

//! Same-product Handler facade with the original internal thread implementation.
//!
//! Public Handler and queue values retain the SDK crate's canonical identity.

#[cfg(not(native_framework_libcore))]
extern crate self as native_handler_runtime_platform;
#[cfg(not(native_framework_libcore))]
extern crate native_handler_thread_internal;

pub use native_handler_runtime::*;
pub use crate::native_handler_thread_internal::HandlerThread;

/// Original HandlerExecutor(Handler), including Preconditions.checkNotNull's
/// no-argument NPE. Nullable platform construction stays at the same Frame
/// owner; the stateless public SDK's new(&Handler) cannot represent null.
/// The returned adapter retains that same Handler, with no Thread or queue.
pub fn new_handler_executor(handler: Option<&Handler>) -> Result<HandlerExecutor, CallbackFailure> {
    let handler = handler.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Ok(HandlerExecutor::new(handler))
}

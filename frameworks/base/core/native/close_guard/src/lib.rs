// Copyright (C) 2019, 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! core/java/android/util/CloseGuard.java, complete Framework public wrapper.
//! The original shared CoreLibart owner keeps every reporter/tracker and allocation state.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
pub use core::{Error, ReportFailure};
use native_core_libart::native_close_guard as core;
mod sdk;

/// Holding table: implementation / member / original Core CloseGuard diagnostic / last wrapper
/// hold. The wrapper never owns the protected resource and Drop neither warns nor closes it;
/// resource owners retain their original explicit warn/close/final-release order.
#[derive(Default)]
pub struct CloseGuard {
    implementation: core::CloseGuard,
}
impl CloseGuard {
    /// Constructs the original wrapper around a fresh Core diagnostic guard.
    pub fn new() -> Self {
        Self {
            implementation: core::CloseGuard::get(),
        }
    }
    /// Records acquisition and the non-null explicit termination method name.
    pub fn open(&self, close_method_name: Option<&[u16]>) -> Result<(), Error> {
        self.implementation.open(close_method_name)
    }
    /// Marks this guard closed without closing the resource owned by its caller.
    pub fn close(&self) {
        self.implementation.close();
    }
    /// Reports an unclosed acquisition through the current shared Core reporter.
    pub fn warn_if_open(&self) -> Result<(), ReportFailure> {
        self.implementation.warn_if_open()
    }
}

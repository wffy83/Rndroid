// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/os/RuntimeInit.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless same-platform calls into the original RuntimeInit WTF owner.
//! No C seam, callback registry or duplicate process state is retained here.

#[cfg(not(native_framework_libcore))]
extern crate self as native_runtimeinit_wtf_client;
#[cfg(not(native_framework_libcore))]
extern crate native_runtimeinit_wtf;

pub use crate::native_runtimeinit_wtf::{install_system_server, report, report_native_units, SystemServerWtf};
use native_throwable_print_abi::{BorrowedException, CallResult};
use native_utf16::EncodeUtf16 as _;
/// # Safety
/// The original immutable Throwable and all callbacks remain live through return.
pub unsafe fn report_exception(
    tag: &str,
    exception: BorrowedException,
    system: bool,
) -> CallResult {
    report_exception_units(Some(&tag.to_utf16_vec()), exception, system)
}
/// Nullable/raw UTF-16 counterpart of the same original RuntimeInit report.
/// # Safety
/// The same exception/cause leases and callbacks remain live through return.
pub unsafe fn report_exception_units(
    tag: Option<&[u16]>,
    exception: BorrowedException,
    system: bool,
) -> CallResult {
    crate::native_runtimeinit_wtf::report_exception_units(tag, exception, system)
}

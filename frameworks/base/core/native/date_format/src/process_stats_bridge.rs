// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/format/DateFormat.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ProcessStats consumer of the shared Framework DateFormat owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;

/// Formats the original period-start clock string, preserving exact UTF-16 and the
/// producer's owned Throwable/context/lease instead of a private C status/receiver bridge.
pub fn format_start_clock(millis: i64) -> Result<Vec<u16>, CallbackFailure> {
    let pattern: Vec<u16> = "yyyy-MM-dd-HH-mm-ss".to_utf16_vec();
    crate::native_date_format::format_millis(&pattern, millis).into_callback_result()
}

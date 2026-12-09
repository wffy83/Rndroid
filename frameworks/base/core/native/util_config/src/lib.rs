// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/UtilConfig.java
//   Copyright (C) 2019 The Android Open Source Project

//! frameworks/base/core/java/android/util/UtilConfig.java.
//! Original process state shared by the util array owners; no references or GC dependencies.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_util_config;

use std::sync::atomic::{AtomicBool, Ordering};

// UtilConfig.java's actual initializer is true, including before application bind
// and in system_server. ActivityThread changes the same field at the original
// bind position; an individual SparseArray never stores a target-SDK snapshot.
static THROW_EXCEPTION_FOR_UPPER_ARRAY_OUT_OF_BOUNDS: AtomicBool = AtomicBool::new(true);

/// Original UtilConfig.setThrowExceptionForUpperArrayOutOfBounds bind-time writer.
pub fn set_throw_exception_for_upper_array_out_of_bounds(check: bool) {
    THROW_EXCEPTION_FOR_UPPER_ARRAY_OUT_OF_BOUNDS.store(check, Ordering::Relaxed);
}

/// Reads the same original process field for the selected util-array operations.
pub fn throw_exception_for_upper_array_out_of_bounds() -> bool {
    THROW_EXCEPTION_FOR_UPPER_ARRAY_OUT_OF_BOUNDS.load(Ordering::Relaxed)
}

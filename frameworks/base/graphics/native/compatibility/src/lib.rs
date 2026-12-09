// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Compatibility.java
// Copyright 2020 The Android Open Source Project

//! android.graphics.Compatibility's original process-local state before application binding.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_compatibility;
#[cfg(not(native_framework_libcore))]
extern crate native_render_node;

use std::sync::atomic::{AtomicI32, Ordering};

// Original Java initializer is zero, independently of the platform's API level.
static TARGET_SDK_VERSION: AtomicI32 = AtomicI32::new(0);

/// Original bind-time writer commits this owner field before Canvas's own
/// compatibility field. Both remain shared once in the same Framework artifact.
pub fn set_target_sdk_version(version: i32) {
    TARGET_SDK_VERSION.store(version, Ordering::Relaxed);
    crate::native_render_node::canvas::set_compatibility_version(version);
}

/// Reads the same graphics owner state from every loaded Native consumer.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub extern "C" fn native_graphics_compatibility_target_sdk() -> i32 {
    TARGET_SDK_VERSION.load(Ordering::Relaxed)
}

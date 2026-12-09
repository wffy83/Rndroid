// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! View's original static fields written by ActivityThread.onCoreSettingsChange.
//! Kept in the View owner, not mirrored by ActivityThread or a Settings reader.
use std::sync::{atomic::Ordering, Mutex};

// Java's nullable static String starts null; handleSetCoreSettings subsequently
// assigns its actual getString(key, "") result before reading the Boolean key.
static DEBUG_VIEW_ATTRIBUTES_APPLICATION_PACKAGE: Mutex<Option<Vec<u16>>> = Mutex::new(None);

/// Reads the same View.sDebugViewAttributes used by its constructors.
pub fn debug_view_attributes() -> bool {
    super::DEBUG_VIEW_ATTRIBUTES.load(Ordering::Relaxed)
}
/// ActivityThread's original main-thread writer, not a per-Context override.
pub fn set_debug_view_attributes(value: bool) {
    super::DEBUG_VIEW_ATTRIBUTES.store(value, Ordering::Relaxed);
}
/// Preserve the package assignment even when the following Bundle.getInt fails.
pub fn set_debug_view_attributes_application_package(value: Vec<u16>) {
    let retired = DEBUG_VIEW_ATTRIBUTES_APPLICATION_PACKAGE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).replace(value);
    drop(retired);
}

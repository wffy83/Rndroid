// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/os/RuntimeInit.java
// Copyright (C) 2006 The Android Open Source Project

//! Original RuntimeInit fields only. No Java class layout or Rust/Binder ABI crosses DSOs.
use std::ffi::c_void;
extern "C" {
    pub fn native_runtimeinit_increment_system_crash_count() -> bool;
    /// Borrows a live AIBinder or null; the owner retains its own strong reference.
    pub fn native_runtimeinit_set_application_object(binder: *mut c_void);
    /// Returns one owned AIBinder strong reference, or null. Caller consumes/releases it.
    pub fn native_runtimeinit_application_object_acquire() -> *mut c_void;
    pub fn native_runtimeinit_is_crashing() -> bool;
    /// Original separate volatile check/store, not an exclusive CAS gate.
    pub fn native_runtimeinit_begin_uncaught_crash() -> bool;
}

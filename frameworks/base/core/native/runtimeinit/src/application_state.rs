// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/os/RuntimeInit.java
// Copyright (C) 2006 The Android Open Source Project

//! The target SDK statement in RuntimeInit.applicationInit, after nativeZygoteInit.
//! Other applicationInit statements remain separate obligations, not implied by this call.

#[cfg(native_core_libart_image)]
use crate::native_vm_runtime;
#[cfg(not(native_core_libart_image))]
use native_vm_runtime_compat_client as native_vm_runtime;

/// Updates the original process compatibility owner before dispatching the entry class.
pub fn set_target_sdk_version(value: i32) {
    native_vm_runtime::set_target_sdk_version(value);
}

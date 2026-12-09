// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/Intent.java
// Copyright (C) 2006 The Android Open Source Project

//! Intent.setFlags on a caller-owned Intent value at the NativeSDK boundary.
//!
//! This replaces, rather than merges, the original signed 32-bit flags field. It creates no
//! Intent, transport endpoint, owner state or extras container.

/// Original Intent.setFlags(int). The SDK client returns its same Intent reference for chaining.
///
/// # Safety
/// `current_flags` exclusively borrows the flags field of this live Intent for this call.
/// A null Intent reference must throw at the SDK client dereference before entering here.
// API: M:android.content.Intent#setFlags(int)
#[no_mangle]
pub unsafe extern "C" fn native_intent_set_flags(current_flags: *mut i32, flags: i32) {
    current_flags.write(flags);
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/animation/AnimationUtils.java
// Copyright (C) 2007 The Android Open Source Project

//! Stateless client to the one AnimationUtils ThreadLocal owner DSO.

extern crate self as native_animation_utils_client;

extern "C" {
    fn native_animation_utils_lock_animation_clock(vsync_millis: i64);
    fn native_animation_utils_unlock_animation_clock();
    fn native_animation_utils_current_animation_time_millis() -> i64;
}

/// Freezes the current thread's animation clock to this frame timestamp.
pub fn lock_animation_clock(vsync_millis: i64) {
    unsafe { native_animation_utils_lock_animation_clock(vsync_millis) }
}
/// Releases the current thread's non-reference-counted animation clock.
pub fn unlock_animation_clock() {
    unsafe { native_animation_utils_unlock_animation_clock() }
}
/// Returns the original non-rewinding animation time on this thread.
pub fn current_animation_time_millis() -> i64 {
    unsafe { native_animation_utils_current_animation_time_millis() }
}

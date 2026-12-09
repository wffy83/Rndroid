// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/HardwareRenderer.java
// Copyright (C) 2018 The Android Open Source Project

//! Pure HardwareRenderer static API transport; Properties stays in the original HWUI.
extern "C" { fn native_hardware_renderer_sdk_set_context_priority(priority: i32); }
/// Same inherited static API used through ThreadedRenderer in SystemUIApplication.
pub fn set_context_priority(priority: i32) {
    unsafe { native_hardware_renderer_sdk_set_context_priority(priority); }
}

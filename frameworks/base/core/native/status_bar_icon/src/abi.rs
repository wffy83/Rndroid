// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/statusbar/StatusBarIcon.java
// Copyright (C) 2010 The Android Open Source Project

//! Field loans for the original Android StatusBarIcon API, shared by its two ends.
use native_application_abi::Reference;

/// All pointer members borrow the owner's actual field snapshot during receive.
#[repr(C)]
pub struct FieldsView {
    pub user: *const Reference,
    pub package: *const u16,
    pub package_length: usize,
    pub package_present: bool,
    pub icon: *const Reference,
    pub icon_level: i32,
    pub visible: bool,
    pub number: i32,
    pub content_description: *const Reference,
}

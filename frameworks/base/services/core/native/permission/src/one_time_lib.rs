// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! Permission owner one-time grant lifecycle.

#[cfg(not(native_services_image))]
extern crate self as native_permission_one_time_runtime;
#[cfg(not(native_services_image))]
extern crate native_permission_thread;

pub mod one_time;
pub mod permission_thread;

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! Native authority state for Android's Package/Permission identity domain.
//!
//! This crate owns Permission definitions and per-user grant state. Package identity remains in
//! the Package owner and is supplied through explicit facts during reconciliation.

#[cfg(not(native_services_image))]
extern crate self as native_permission_state;
#[cfg(not(native_services_image))]
extern crate native_system_config;

pub mod state;

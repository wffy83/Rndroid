// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/SystemProperties.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless SystemProperties.set API projection; property state and validation live in Frame.
#[cfg(target_os="android")]
#[path="set_sdk.rs"]
mod set_sdk;
#[cfg(target_os="android")]
pub use set_sdk::*;
#[cfg(not(target_os="android"))]
#[path="set_host.rs"]
mod set_host;
#[cfg(not(target_os="android"))]
pub use set_host::*;

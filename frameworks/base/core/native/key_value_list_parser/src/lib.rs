// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/KeyValueListParser.java
// Copyright (C) 2015 The Android Open Source Project

//! Original android.util.KeyValueListParser and its four configuration values.
//! Android uses the original ArrayMap and shared UTF-16 values and native error owners.
//! The pre-existing Host value-only implementation is retained as a partial Host
//! supply; it does not implement the Android UTF-16 or dump contracts.

#[cfg(not(native_framework_libcore))]
extern crate self as native_key_value_list_parser;

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
mod duration;
#[cfg(target_os = "android")]
pub use android::*;
#[cfg(not(target_os = "android"))]
mod host;
#[cfg(not(target_os = "android"))]
pub use host::*;

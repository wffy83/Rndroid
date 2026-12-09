// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/PowerManager.java
// Copyright (C) 2007 The Android Open Source Project

//! Original immutable PowerManager Parcelable values inside Framework.
//! No policy, service cache or native authority is copied into this value owner.

#[cfg(not(native_framework_libcore))]
extern crate self as native_power_manager_values;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;

pub mod power_save_state;
pub use power_save_state::PowerSaveState;
/// Complete original BatterySaverPolicyConfig and its Builder/CREATOR.
pub mod battery_saver_policy_config;
pub use battery_saver_policy_config::BatterySaverPolicyConfig;

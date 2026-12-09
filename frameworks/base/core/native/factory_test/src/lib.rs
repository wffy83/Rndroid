// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/FactoryTest.java
//   Copyright (C) 2012 The Android Open Source Project

//! Complete android.os.FactoryTest.java. No instance/reference fields or mutable state.

#[cfg(not(native_framework_libcore))]
extern crate self as native_factory_test;

#[cfg(target_os = "android")]
use native_handler_runtime::CallbackFailure;
/// Original factory mode constants.
pub const FACTORY_TEST_OFF: i32 = 0;
/// Low-level factory activity mode.
pub const FACTORY_TEST_LOW_LEVEL: i32 = 1;
/// High-level test mode.
pub const FACTORY_TEST_HIGH_LEVEL: i32 = 2;
/// Original source-cached RoSystemProperties field.
#[cfg(target_os = "android")]
pub fn get_mode() -> Result<i32, CallbackFailure> {
    Ok(crate::native_ro_system_properties::fields()?.factorytest)
}
/// Original dynamic integer property, deliberately not cached with the read-only fields.
#[cfg(target_os = "android")]
pub fn is_long_press_on_power_off_enabled() -> Result<bool, CallbackFailure> {
    Ok(
        crate::native_system_properties_values_owner::SystemProperties::get_int(
            Some(
                &"factory.long_press_power_off"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            ),
            0,
        )? != 0,
    )
}

/// Host unit runners have no Android property area. This is the existing host-only
/// unsupported condition, never a Native product fallback or a successful factory mode.
#[cfg(not(target_os = "android"))]
pub fn get_mode() -> Result<i32, String> {
    Err("FactoryTest requires the Android read-only property owner".to_owned())
}

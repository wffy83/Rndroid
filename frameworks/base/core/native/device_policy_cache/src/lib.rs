// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/admin/DevicePolicyCache.java
// Copyright (C) 2018 The Android Open Source Project

//! Original Framework DevicePolicyCache read contract. DPMS owns the sole cache implementation.
//! This crate has no registry, cache state, C interface or independently installed artifact.

/// Selected original DevicePolicyCache getters; implementations remain DPMS-owned.
pub trait DevicePolicyCacheReader: Send + Sync {
    /// Same concrete allocation, for PolicyEnforcerCallbacks' original instance-of test.
    fn original_instance(&self) -> &dyn std::any::Any;
    /// Original isScreenCaptureAllowed, retaining the actual flag-query failure.
    fn is_screen_capture_allowed(&self, user: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure>;
    /// Original getPasswordQuality, including its missing-user zero default.
    fn password_quality(&self, user: i32) -> i32;
    /// Original getPermissionPolicy, including its missing-user zero default.
    fn permission_policy(&self, user: i32) -> i32;
    /// Original canAdminGrantSensorsPermissions from the same cache instance.
    fn can_admin_grant_sensors_permissions(&self) -> bool;
}

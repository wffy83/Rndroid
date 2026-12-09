// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/biometrics/sensors/LockoutCache.java
// Copyright (C) 2020 The Android Open Source Project

//! Original per-Sensor LockoutCache. A missing user is LOCKOUT_NONE, not a
//! synthesized sensor/service result. Logging remains before the original lock.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::{native_handler_runtime::CallbackFailure, native_log_output as log};
use std::{collections::BTreeMap, sync::Mutex};
/// Same original SparseIntArray and synchronized methods.
#[derive(Default)]
pub struct LockoutCache(Mutex<BTreeMap<i32, i32>>);
impl LockoutCache {
    /// Original setLockoutModeForUser log and subsequent field write.
    pub fn set_lockout_mode(&self, user: i32, mode: i32) -> Result<(), CallbackFailure> {
        log::debug_nullable(log::SYSTEM, Some(&units("LockoutCache")),
            Some(&units(&format!("Lockout for user: {user} is {mode}"))))?;
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(user, mode);
        Ok(())
    }
    /// Original synchronized get with SparseIntArray's explicit LOCKOUT_NONE default.
    pub fn lockout_mode(&self, user: i32) -> i32 {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&user).copied().unwrap_or(0)
    }
}
fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }

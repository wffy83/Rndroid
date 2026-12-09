// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityTaskManager.java
// Copyright (C) 2018 The Android Open Source Project

//! ActivityTaskManager.sMaxRecentTasks, defined once per process, not in each parser/client.
use std::sync::atomic::{AtomicI32, Ordering};

// Java's field is neither volatile nor synchronized. Relaxed atomic access avoids a Native
// data race without adding an initialization lock or suppressing simultaneous first queries.
static MAX_RECENT_TASKS: AtomicI32 = AtomicI32::new(-1);

extern "C" {
    fn native_activity_manager_framework_is_low_ram_device_static() -> i32;
}

/// Original getMaxRecentTasksStatic. Negative retains the existing AM Build-failure signal;
/// failed initialization leaves the field at -1, allowing the original subsequent retry.
fn max_recent_tasks() -> Result<i32, String> {
    if MAX_RECENT_TASKS.load(Ordering::Relaxed) < 0 {
        let value = match unsafe { native_activity_manager_framework_is_low_ram_device_static() } {
            0 => 48,
            1 => 36,
            _ => return Err("ActivityManager low-RAM query: Build initialization failed".to_owned()),
        };
        MAX_RECENT_TASKS.store(value, Ordering::Relaxed);
        return Ok(value);
    }
    Ok(MAX_RECENT_TASKS.load(Ordering::Relaxed))
}

/// Original getDefaultAppRecentsLimitStatic, preserving initialization failure before division.
pub fn get_default_app_recents_limit_static() -> Result<i32, String> {
    max_recent_tasks().map(|maximum| maximum / 6)
}

/// Original getMaxAppRecentsLimitStatic, using the same process-local Framework field.
pub fn get_max_app_recents_limit_static() -> Result<i32, String> {
    max_recent_tasks().map(|maximum| maximum / 2)
}

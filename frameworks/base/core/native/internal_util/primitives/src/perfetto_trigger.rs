// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/util/PerfettoTrigger.java
// Copyright (C) 2020 The Android Open Source Project

//! Original PerfettoTrigger's shared process-local throttle and child execution.
#[cfg(native_framework_libcore)]
use crate::native_system_clock_client;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use native_core_oj::native_unix_process;
use std::{collections::BTreeMap, sync::{LazyLock, Mutex}};

const TAG: &str = "PerfettoTrigger";
const COMMAND: &str = "/system/bin/trigger_perfetto";
const THROTTLE_MILLIS: i64 = 300_000;
static LAST_INVOCATION: LazyLock<Mutex<BTreeMap<i32, i64>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));

/// Starts the original Perfetto trigger command when its throttle has elapsed.
pub fn trigger(name: &str) {
    let hash = name.encode_utf16().fold(0i32, |hash, value| {
        hash.wrapping_mul(31).wrapping_add(i32::from(value))
    });
    {
        let mut times = LAST_INVOCATION.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let elapsed = native_system_clock_client::elapsed_realtime();
        let previous = times.get(&hash).copied().unwrap_or(0);
        if elapsed.wrapping_sub(previous) < THROTTLE_MILLIS {
            return;
        }
        times.insert(hash, elapsed);
    }
    // Original ProcessBuilder starts and returns. The same CoreOj reaper
    // takes the child independently of either monitor's task lifetime.
    if let Err(error) = native_unix_process::spawn_merged(COMMAND, &[name]) {
        crate::native_log_output::warning(crate::native_log_output::MAIN, TAG,
            &format!("Failed to trigger {name}: {error:?}"));
    }
}

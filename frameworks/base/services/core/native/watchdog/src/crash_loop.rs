// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/Watchdog.java
// Copyright (C) 2008 The Android Open Source Project

//! Watchdog's API-34 non-user fatal-loop policy. History belongs to this owner, not the host.
use super::{report::write_sysrq, Watchdog};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_system_properties as properties;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};

const HISTORY: &str = "/data/system/watchdog-timeout-history.txt";
const FATAL_COUNT: &str = "framework_watchdog.fatal_count";
const FATAL_WINDOW: &str = "framework_watchdog.fatal_window.second";
const IGNORE_COUNT: &str = "persist.debug.framework_watchdog.fatal_ignore";

fn log_warning(message: &str) {
    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "Watchdog", message);
}

fn log_error(message: &str) {
    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "Watchdog", message);
}

fn property_error(error: properties::Error) -> CallbackFailure {
    CallbackFailure::new(error)
}

fn boot_time() -> Result<String, CallbackFailure> {
    properties::get("ro.boottime.zygote").map_err(property_error)
}

fn read_history(boot: &str) -> Vec<String> {
    let content = match std::fs::read(HISTORY) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            log_error(&format!("Failed to read file {HISTORY}: {error}"));
            return Vec::new();
        }
    };
    // BufferedReader.readLine reads only the first line. Java trim/split discard trailing
    // empty components; a mismatched boot marker never carries history into a new Zygote.
    let decoded = String::from_utf8_lossy(&content);
    let line = decoded.lines().next().unwrap_or_default()
        .trim_matches(|c: char| c <= '\u{20}');
    let mut fields = line.split(':');
    let found_boot = fields.next().unwrap_or_default();
    let history = fields.next().unwrap_or_default();
    if found_boot != boot || history.is_empty() { return Vec::new(); }
    let mut values = history.split(',').map(str::to_owned).collect::<Vec<_>>();
    while values.last().map_or(false, String::is_empty) { values.pop(); }
    values
}

fn write_history(boot: &str, history: &[String]) {
    let text = format!("{boot}:{}", history.join(","));
    let result = OpenOptions::new().write(true).create(true).truncate(true).open(HISTORY)
        .and_then(|mut file| file.write_all(text.as_bytes()));
    if let Err(error) = result {
        log_error(&format!("Failed to write file {HISTORY}: {error}"));
    }
}

fn active_usb_connection() -> bool {
    let result = File::open("/sys/class/android_usb/android0/state")
        .and_then(|file| {
            let mut bytes = Vec::new();
            file.take(128).read_to_end(&mut bytes)?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        });
    match result {
        Ok(text) => text.trim() == "CONFIGURED",
        Err(error) => {
            log_warning(&format!("Failed to determine if device was on USB: {error}"));
            false
        }
    }
}

fn crash_loop_found() -> Result<bool, CallbackFailure> {
    let fatal_count = properties::get_int(FATAL_COUNT, 0).map_err(property_error)?;
    let fatal_window_seconds = properties::get_int(FATAL_WINDOW, 0).map_err(property_error)?;
    // TimeUnit.SECONDS.toMillis saturates rather than overflowing.
    let window = i64::from(fatal_window_seconds).saturating_mul(1_000);
    if fatal_count == 0 || window == 0 {
        if i64::from(fatal_count) != window {
            log_warning(&format!("sysprops '{FATAL_COUNT}' and '{FATAL_WINDOW}' should be set or unset together"));
        }
        return Ok(false);
    }
    let boot = boot_time()?;
    let now = native_framework::native_system_clock_client::elapsed_realtime();
    let mut history = read_history(&boot);
    // Preserve AOSP's exact copyOfRange start: length - fatalCount - 1.
    let start = (history.len() as i64 - i64::from(fatal_count) - 1).max(0);
    if start > history.len() as i64 {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
            "Watchdog crash history copyOfRange start exceeds end")));
    }
    history.drain(..start as usize);
    history.push(now.to_string());
    write_history(&boot, &history);
    if active_usb_connection() { return Ok(false); }

    let first = match history[0].parse::<i64>() {
        Ok(value) => value,
        Err(error) => {
            log_warning(&format!("Failed to parseLong {}: {error}", history[0]));
            write_history(&boot, &[]);
            return Ok(false);
        }
    };
    Ok(history.len() as i64 >= i64::from(fatal_count) && now.wrapping_sub(first) < window)
}

impl Watchdog {
    pub(super) fn break_crash_loop_if_needed(&self) -> Result<(), CallbackFailure> {
        if native_framework::native_build_time::is_user().map_err(CallbackFailure::new)? {
            return Ok(());
        }
        if !crash_loop_found()? { return Ok(()); }
        if properties::get_boolean(IGNORE_COUNT, false).map_err(property_error)? {
            return Ok(());
        }
        let result = OpenOptions::new().append(true).open("/dev/kmsg_debug")
            .and_then(|mut file| file.write_all(
                b"Fatal reset to escape the system_server crashing loop\n"));
        if let Err(error) = result { log_warning(&format!("Failed to append to kmsg: {error}")); }
        write_sysrq(b'c');
        Ok(())
    }
}

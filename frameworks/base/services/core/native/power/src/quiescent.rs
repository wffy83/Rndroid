// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PowerManagerService.sQuiescent, shared by PMS and its static lowLevelReboot path.
//! In-process endpoints refer to this PMS crate, not a second C++ carrier state.
use crate::native_power::PowerError;
use std::sync::atomic::{AtomicBool, Ordering};

static QUIESCENT: AtomicBool = AtomicBool::new(false);

extern "C" { fn native_power_userspace_reboot_in_progress() -> bool; }

pub(in crate::native_power) fn initialize() -> Result<(), PowerError> {
    // Preserve short-circuit evaluation and the exact string comparison. getBoolean
    // would incorrectly accept e.g. "true" for ro.boot.quiescent.
    let enabled = native_framework::native_system_properties::get("ro.boot.quiescent")
        .map_err(|error| PowerError::Environment(error.to_string()))? == "1"
        || unsafe { native_power_userspace_reboot_in_progress() };
    QUIESCENT.store(enabled, Ordering::Relaxed);
    Ok(())
}

pub(in crate::native_power) fn get() -> bool { QUIESCENT.load(Ordering::Relaxed) }
pub(in crate::native_power) fn clear() { QUIESCENT.store(false, Ordering::Relaxed); }

pub(in crate::native_power) fn reboot_reason(reason: Option<&str>) -> String {
    let mut reason = reason.unwrap_or("");
    if reason == "quiescent" {
        QUIESCENT.store(true, Ordering::Relaxed);
        reason = "";
    } else if let Some(prefix) = reason.strip_suffix(",quiescent") {
        QUIESCENT.store(true, Ordering::Relaxed);
        reason = prefix;
    }
    if matches!(reason, "recovery" | "recovery-update") { reason = "recovery"; }
    let mut result = reason.to_owned();
    if get() {
        if !result.is_empty() { result.push(','); }
        result.push_str("quiescent");
    }
    result
}

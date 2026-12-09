// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/config/sysui/SystemUiSystemPropertiesFlags.java
// Copyright (C) 2023 The Android Open Source Project

//! The process-shared SystemUiSystemPropertiesFlags default resolver for the reached DND flag.
//! The original Build snapshot and SystemProperties reader remain with their existing owners.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
#[cfg(native_framework_libcore)]
use crate::native_build_time;

use once_cell::sync::OnceCell;

const LOG_DND_STATE_EVENTS: &str = "persist.sysui.notification.log_dnd_state_events";
const NO_SORT_BY_INTERRUPTIVENESS: &str =
    "persist.sysui.notification.no_sort_by_interruptiveness";

// SystemUiSystemPropertiesFlags.MAIN_RESOLVER is chosen once when the class initializes.
// A debug resolver reads the property's current value on every isEnabled call; a production
// resolver reads no property and uses releasedFlag's true default.
static MAIN_RESOLVER: OnceCell<bool> = OnceCell::new();

/// The actual original read authority that failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlagErrorKind {
    /// Build's debug snapshot received an invalid property argument.
    BuildInvalidArgument,
    /// Build's debug snapshot property read failed.
    BuildRuntime,
    /// The debug override property argument was invalid.
    SystemPropertyInvalidArgument,
    /// The live debug override property read failed.
    SystemPropertyRuntime,
}

/// A failed resolver selection or live property query.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlagError {
    /// Source classification, not inferred from diagnostic text.
    pub kind: FlagErrorKind,
    /// The original source's full diagnostic.
    pub message: String,
}
impl std::fmt::Display for FlagError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for FlagError {}

fn main_resolver() -> Result<bool, native_build_time::Error> {
    // Build itself owns the original process-wide property snapshot. A failed selection is not
    // cached again here as a second error authority; only the successfully selected resolver is.
    MAIN_RESOLVER.get_or_try_init(native_build_time::is_debuggable)
        .map(|debuggable| *debuggable)
}

fn build_error(cause: native_build_time::Error) -> FlagError {
    FlagError {
        kind: match cause.code {
            1 => FlagErrorKind::BuildInvalidArgument,
            2 => FlagErrorKind::BuildRuntime,
            _ => unreachable!("paired Build error classification"),
        },
        message: cause.message,
    }
}

fn enabled(key: &str, default: bool) -> Result<bool, FlagError> {
    if !main_resolver().map_err(build_error)? { return Ok(default); }
    native_system_properties::get_boolean(key, default).map_err(|cause| FlagError {
        kind: match &cause {
            native_system_properties::Error::InvalidArgument(_) =>
                FlagErrorKind::SystemPropertyInvalidArgument,
            native_system_properties::Error::Runtime(_) => FlagErrorKind::SystemPropertyRuntime,
        },
        message: cause.to_string(),
    })
}

/// A lease of the original default resolver, whose selection stays in this shared owner.
#[derive(Clone, Copy, Debug)]
pub struct SystemUiFlagResolver;
impl SystemUiFlagResolver {
    /// Select MAIN_RESOLVER at the original getResolver expression.
    pub fn get() -> Result<Self, FlagError> { main_resolver().map_err(build_error).map(|_| Self) }

    /// Released DND logging flag with a live debug override.
    pub fn log_dnd_state_events_enabled(&self) -> Result<bool, FlagError> {
        enabled(LOG_DND_STATE_EVENTS, true)
    }

    /// Comparator's released flag, sampled at its original constructor.
    pub fn no_sort_by_interruptiveness_enabled(&self) -> Result<bool, FlagError> {
        enabled(NO_SORT_BY_INTERRUPTIVENESS, true)
    }

    /// Original released ongoing-dismissal flag.
    pub fn ongoing_dismissal_enabled(&self) -> Result<bool, FlagError> {
        enabled("persist.sysui.notification.ongoing_dismissal", true)
    }

    /// Original unreleased posting wake-lock flag.
    pub fn wake_lock_for_posting_notification_enabled(&self) -> Result<bool, FlagError> {
        enabled("persist.sysui.notification.wake_lock_for_posting_notification", false)
    }
}

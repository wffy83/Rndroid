// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 `WatchdogRollbackLogger` stats and rollback-test diagnostics.

use crate::runtime::HealthEvent;
use crate::state::VersionedPackage;
use std::ffi::{c_char, CString};

const ROLLBACK_TYPE_INITIATE: i32 = 1;
const ROLLBACK_TYPE_SUCCESS: i32 = 2;
const ROLLBACK_TYPE_FAILURE: i32 = 3;
const ROLLBACK_TYPE_BOOT_TRIGGERED: i32 = 4;

const ROLLBACK_REASON_UNKNOWN: i32 = 0;
const ROLLBACK_REASON_NATIVE_CRASH: i32 = 1;
const ROLLBACK_REASON_EXPLICIT_HEALTH_CHECK: i32 = 2;
const ROLLBACK_REASON_APP_CRASH: i32 = 3;
const ROLLBACK_REASON_APP_NOT_RESPONDING: i32 = 4;
const ROLLBACK_REASON_NATIVE_CRASH_DURING_BOOT: i32 = 5;

const ROLLBACK_TEST_PREFIX: &str = "persist.sys.rollbacktest.";

pub(crate) fn log_watchdog_event(
    logging_package: Option<&VersionedPackage>,
    event: HealthEvent,
    reason: i32,
    failing_package_or_process: &str,
) -> Result<(), String> {
    let rollback_type = rollback_type(event);
    let rollback_reason = rollback_reason(reason);
    let package_name = logging_package.map_or("", |package| package.package_name.as_str());
    let package_version_code = logging_package.map_or(0, |package| {
        (package.version_code & i64::from(i32::MAX)) as i32
    });

    log::info!(
        "Watchdog event occurred with type: {} logPackage: {} rollbackReason: {} failedPackageName: {}",
        rollback_type_name(rollback_type),
        versioned_package_log_name(logging_package),
        rollback_reason_name(rollback_reason),
        failing_package_or_process,
    );

    let package_name = CString::new(package_name)
        .map_err(|_| "Watchdog rollback package name contains an embedded NUL".to_owned())?;
    let failing_package_or_process = CString::new(failing_package_or_process).map_err(|_| {
        "Watchdog rollback failing package/process contains an embedded NUL".to_owned()
    })?;
    // SAFETY: both C strings remain live for the synchronous generated stats_write call. The
    // bridge supplies API-34's empty experiment_ids byte array.
    unsafe {
        native_rollback_write_watchdog_event(
            rollback_type,
            package_name.as_ptr(),
            package_version_code,
            rollback_reason,
            failing_package_or_process.as_ptr(),
        );
    }

    log_test_properties(
        logging_package,
        rollback_type,
        rollback_reason,
        failing_package_or_process
            .to_str()
            .map_err(|_| "Watchdog rollback process was not valid UTF-8".to_owned())?,
    )
}

fn log_test_properties(
    logging_package: Option<&VersionedPackage>,
    rollback_type: i32,
    rollback_reason: i32,
    failing_package_or_process: &str,
) -> Result<(), String> {
    if !rustutils::system_properties::read_bool(&format!("{ROLLBACK_TEST_PREFIX}enabled"), false)
        .map_err(|error| format!("read rollback test property: {error}"))?
    {
        return Ok(());
    }
    let key = format!(
        "{ROLLBACK_TEST_PREFIX}{}",
        rollback_type_name(rollback_type)
    );
    write_property(&key, "true")?;
    write_property(
        &format!("{key}.logPackage"),
        &versioned_package_name(logging_package),
    )?;
    write_property(
        &format!("{key}.rollbackReason"),
        rollback_reason_name(rollback_reason),
    )?;
    write_property(
        &format!("{key}.failedPackageName"),
        failing_package_or_process,
    )
}

fn write_property(name: &str, value: &str) -> Result<(), String> {
    rustutils::system_properties::write(name, value)
        .map_err(|error| format!("write rollback test property {name}: {error}"))
}

fn rollback_type(event: HealthEvent) -> i32 {
    match event {
        HealthEvent::Initiate => ROLLBACK_TYPE_INITIATE,
        HealthEvent::Success => ROLLBACK_TYPE_SUCCESS,
        HealthEvent::Failure => ROLLBACK_TYPE_FAILURE,
        HealthEvent::BootTriggered => ROLLBACK_TYPE_BOOT_TRIGGERED,
    }
}

fn rollback_reason(reason: i32) -> i32 {
    match reason {
        ROLLBACK_REASON_NATIVE_CRASH
        | ROLLBACK_REASON_EXPLICIT_HEALTH_CHECK
        | ROLLBACK_REASON_APP_CRASH
        | ROLLBACK_REASON_APP_NOT_RESPONDING
        | ROLLBACK_REASON_NATIVE_CRASH_DURING_BOOT => reason,
        _ => ROLLBACK_REASON_UNKNOWN,
    }
}

fn rollback_type_name(rollback_type: i32) -> &'static str {
    match rollback_type {
        ROLLBACK_TYPE_INITIATE => "ROLLBACK_INITIATE",
        ROLLBACK_TYPE_SUCCESS => "ROLLBACK_SUCCESS",
        ROLLBACK_TYPE_FAILURE => "ROLLBACK_FAILURE",
        ROLLBACK_TYPE_BOOT_TRIGGERED => "ROLLBACK_BOOT_TRIGGERED",
        _ => "UNKNOWN",
    }
}

fn rollback_reason_name(reason: i32) -> &'static str {
    match reason {
        ROLLBACK_REASON_NATIVE_CRASH => "REASON_NATIVE_CRASH",
        ROLLBACK_REASON_EXPLICIT_HEALTH_CHECK => "REASON_EXPLICIT_HEALTH_CHECK",
        ROLLBACK_REASON_APP_CRASH => "REASON_APP_CRASH",
        ROLLBACK_REASON_APP_NOT_RESPONDING => "REASON_APP_NOT_RESPONDING",
        ROLLBACK_REASON_NATIVE_CRASH_DURING_BOOT => "REASON_NATIVE_CRASH_DURING_BOOT",
        _ => "UNKNOWN",
    }
}

fn versioned_package_name(package: Option<&VersionedPackage>) -> String {
    package.map_or_else(String::new, |package| {
        format!(
            "VersionedPackage[{}/{}]",
            package.package_name, package.version_code
        )
    })
}

fn versioned_package_log_name(package: Option<&VersionedPackage>) -> String {
    package.map_or_else(
        || "null".to_owned(),
        |package| versioned_package_name(Some(package)),
    )
}

extern "C" {
    fn native_rollback_write_watchdog_event(
        rollback_type: i32,
        package_name: *const c_char,
        package_version_code: i32,
        rollback_reason: i32,
        failing_package_name: *const c_char,
    );
}

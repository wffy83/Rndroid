// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/SystemTimeZone.java
// Copyright 2022 The Android Open Source Project

//! com.android.server.SystemTimeZone: one process-shared class monitor and debug log.
use native_core_icu4j::native_zone_info_db::{has_time_zone, InitializationFailure};
use native_framework::native_system_properties as properties;
use once_cell::sync::Lazy;
use parking_lot::ReentrantMutex;
use std::sync::Arc;

const ZONE: &str = "persist.sys.timezone";
const CONFIDENCE: &str = "persist.sys.timezone_confidence";
static MONITOR: ReentrantMutex<()> = ReentrantMutex::new(());
static LOG: Lazy<native_framework::LocalLog> = Lazy::new(||
    native_framework::LocalLog::with_utc_timestamps(30));

/// Preserves the property catch classification and the original database failure.
#[derive(Debug)]
pub enum Error {
    Property(properties::Error),
    PropertyWrite(properties::WriteError),
    Initialization(Arc<InitializationFailure>),
}
impl From<properties::Error> for Error {
    fn from(error: properties::Error) -> Self { Self::Property(error) }
}
impl From<properties::WriteError> for Error {
    fn from(error: properties::WriteError) -> Self { Self::PropertyWrite(error) }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Property(error) => std::fmt::Display::fmt(error, f),
            Self::PropertyWrite(error) => std::fmt::Display::fmt(error, f),
            Self::Initialization(cause) => f.write_str(cause.message()),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::PropertyWrite(error) if matches!(error.kind(), properties::WriteErrorKind::Other) =>
                error.source(),
            _ => None,
        }
    }
}

fn valid(id: &str) -> Result<bool, Error> {
    if id.is_empty() { return Ok(false); }
    has_time_zone(id).map_err(Error::Initialization)
}

/// Reads the live property and maps out-of-range confidence to the original default.
pub fn confidence() -> Result<i32, Error> {
    let value = properties::get_int(CONFIDENCE, 0)?;
    Ok(if (0..=100).contains(&value) { value } else { 0 })
}

/// Updates properties. AlarmManager owns scheduling, the default zone and broadcasts.
pub fn set(id: &str, new_confidence: i32, info: &str) -> Result<bool, Error> {
    if !valid(id)? {
        LOG.log(&format!("setTimeZoneId: Invalid time zone ID. timeZoneId={id}, confidence={new_confidence}, logInfo={info}")).expect("constant UTC LocalLog has no default-zone failure");
        return Ok(false);
    }
    let _monitor = MONITOR.lock();
    let changed = properties::get(ZONE)? != id;
    if changed { native_framework::native_system_properties_values_owner::SystemProperties::set_str(ZONE, id)?; }
    let confidence_changed = confidence()? != new_confidence;
    if confidence_changed { native_framework::native_system_properties_values_owner::SystemProperties::set_str(CONFIDENCE, &new_confidence.to_string())?; }
    if changed || confidence_changed {
        LOG.log(&format!("Time zone or confidence set:  (new) timeZoneId={id}, (new) confidence={new_confidence}, logInfo={info}")).expect("constant UTC LocalLog has no default-zone failure");
    }
    Ok(changed)
}

/// Initializes the time zone before starting the original system services.
pub fn initialize() -> Result<(), Error> {
    let id = properties::get(ZONE)?;
    if !valid(&id)? {
        let info = format!("initializeTimeZoneSettingsIfRequired():{ZONE} is not valid ({id}); setting to GMT");
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "SystemTimeZone", &info);
        set("GMT", 0, &info)?;
    }
    Ok(())
}

/// Reads the current property value.
#[allow(dead_code)]
pub fn id() -> Result<String, Error> {
    properties::get(ZONE).map_err(Error::from)
}

/// Reads the original bounded log in chronological order.
#[allow(dead_code)]
pub fn dump() -> Result<String, Error> {
    let mut bytes = Vec::new();
    LOG.dump("", &mut bytes).expect("writing LocalLog to Vec cannot fail");
    Ok(String::from_utf8(bytes).expect("LocalLog writes UTF-8"))
}

/// Adds an event to the original LocalLog.
#[allow(dead_code)]
pub fn add_log(message: &str) {
    LOG.log(message).expect("constant UTC LocalLog has no default-zone failure");
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/ZenLog.java
// Copyright (c) 2014, The Android Open Source Project

//! Android 14 ZenLog's process-shared ring and restoration trace entry points.
#![allow(missing_docs)]

#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

use native_framework::native_notification_policy::Policy;
use native_framework::native_zen_mode_config::config::ZenModeConfig;
use native_framework::native_zen_mode_diff::ConfigDiff;
use native_utf16::EncodeUtf16 as _;
use once_cell::sync::OnceCell;
use std::{fmt, sync::Mutex};

#[allow(dead_code)] // Read only by the not-yet-paired ZenLog.dump consumer.
struct Entry {
    time_millis: i64,
    kind: i32,
    message: Vec<u16>,
}

#[allow(dead_code)] // `size` is read by the not-yet-paired ZenLog.dump consumer.
struct Ring {
    entries: Vec<Option<Entry>>,
    next: usize,
    size: usize,
}

// The mutex owns the single ring, corresponding to Java's synchronized MSGS array.
static RING: OnceCell<Mutex<Ring>> = OnceCell::new();

fn ring() -> Result<&'static Mutex<Ring>, native_framework::native_build_time::Error> {
    RING.get_or_try_init(|| {
        let capacity = if native_framework::native_build_time::is_debuggable()? {
            200
        } else {
            100
        };
        let mut entries = Vec::with_capacity(capacity);
        entries.resize_with(capacity, || None);
        Ok(Mutex::new(Ring {
            entries,
            next: 0,
            size: 0,
        }))
    })
}

fn append(kind: i32, message: &[u16]) {
    let message = message.to_vec();
    let mut ring = RING.get()
        .expect("ZenLog class initialized before append")
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let index = ring.next;
    ring.entries[index] = Some(Entry {
        time_millis: native_system_time::current_time_millis(),
        kind,
        message,
    });
    ring.next = (index + 1) % ring.entries.len();
    ring.size = (ring.size + 1).min(ring.entries.len());
}

const INTERCEPTED: i32 = 1;
const SET_ZEN_MODE: i32 = 6;
const CONFIG: i32 = 11;
const NOT_INTERCEPTED: i32 = 12;
const CONSOLIDATED_POLICY: i32 = 17;
const MATCHES_CALL_FILTER: i32 = 18;
const RECORD_CALLER: i32 = 19;
const CHECK_REPEAT_CALLER: i32 = 20;

/// The original Build.IS_DEBUGGABLE lookup failed while initializing the ring.
#[derive(Debug)]
pub struct ZenLogError(native_framework::native_build_time::Error);

impl fmt::Display for ZenLogError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(out)
    }
}
impl std::error::Error for ZenLogError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

fn initialize() -> Result<(), ZenLogError> {
    ring().map(|_| ()).map_err(ZenLogError)
}

fn text(value: &str) -> Vec<u16> {
    value.to_utf16_vec()
}

fn zen_mode_name(value: i32) -> &'static str {
    match value {
        0 => "off",
        1 => "important_interruptions",
        3 => "alarms",
        2 => "no_interruptions",
        _ => "unknown",
    }
}

pub fn trace_config(
    reason: &str,
    old: Option<&ZenModeConfig>,
    new: Option<&ZenModeConfig>,
) -> Result<(), ZenLogError> {
    // Java evaluates method arguments before ZenLog class initialization. Once entered,
    // initialization precedes constructing ConfigDiff or formatting any message.
    initialize()?;
    let diff = ConfigDiff::new(old, new);
    let mut message = text(reason);
    if diff.has_diff() {
        message.extend(text(",\n"));
        match new {
            Some(config) => message.extend(config.java_to_string_utf16()),
            None => message.extend(text("null")),
        }
        message.extend(text(",\n"));
        message.extend(diff.java_to_string_utf16());
    } else {
        message.extend(text(" no changes"));
    }
    append(CONFIG, &message);
    Ok(())
}

pub fn trace_set_zen_mode(zen: i32, reason: &str) -> Result<(), ZenLogError> {
    initialize()?;
    append(
        SET_ZEN_MODE,
        &text(&format!("{},{}", zen_mode_name(zen), reason)),
    );
    Ok(())
}

pub fn trace_set_consolidated_zen_policy(
    policy: &Policy,
    reason: &str,
) -> Result<(), ZenLogError> {
    initialize()?;
    append(CONSOLIDATED_POLICY, &text(&format!("{policy},{reason}")));
    Ok(())
}

pub fn trace_intercepted_utf16(record_key: &[u16], reason: &str) -> Result<(), ZenLogError> {
    initialize()?;
    let mut message = record_key.to_vec();
    message.push(u16::from(b','));
    message.extend(text(reason));
    append(INTERCEPTED, &message);
    Ok(())
}

pub fn trace_not_intercepted_utf16(
    record_key: &[u16],
    reason: &str,
) -> Result<(), ZenLogError> {
    initialize()?;
    let mut message = record_key.to_vec();
    message.push(u16::from(b','));
    message.extend(text(reason));
    append(NOT_INTERCEPTED, &message);
    Ok(())
}

pub fn trace_matches_call_filter(
    result: bool,
    reason: &str,
    calling_uid: i32,
) -> Result<(), ZenLogError> {
    initialize()?;
    append(
        MATCHES_CALL_FILTER,
        &text(&format!(
            "result={result}, reason={reason}, calling uid={calling_uid}"
        )),
    );
    Ok(())
}

pub fn trace_record_caller(has_phone: bool, has_uri: bool) -> Result<(), ZenLogError> {
    initialize()?;
    append(
        RECORD_CALLER,
        &text(&format!("has phone number={has_phone}, has uri={has_uri}")),
    );
    Ok(())
}

pub fn trace_check_repeat_caller(
    found: bool,
    has_phone: bool,
    has_uri: bool,
) -> Result<(), ZenLogError> {
    initialize()?;
    append(
        CHECK_REPEAT_CALLER,
        &text(&format!(
            "res={found}, given phone number={has_phone}, given uri={has_uri}"
        )),
    );
    Ok(())
}

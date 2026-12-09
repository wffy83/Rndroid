// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/compat/ChangeReporter.java
// Copyright (C) 2019 The Android Open Source Project

//! Original ChangeReporter: per-instance reports, separate synchronized checks, mark last.
use std::{collections::{BTreeMap, BTreeSet}, ffi::{c_char, CString}, sync::Mutex};
extern "C" {
    fn native_platform_compat_write_report(uid: i32, change: i64, state: i32, source: i32);
    fn __android_log_buf_write(buffer: i32, priority: i32, tag: *const c_char, text: *const c_char) -> i32;
}
/// Original ChangeReporter instance and its per-UID change history.
pub struct ChangeReporter {
    source: i32,
    reports: Mutex<BTreeMap<i32, BTreeSet<(i64, i32)>>>,
}

impl ChangeReporter {
    /// Creates the original report history for one caller and source.
    pub fn new(source: i32) -> Self {
        Self { source, reports: Mutex::new(BTreeMap::new()) }
    }

    fn reported(&self, uid: i32, change: i64, state: i32) -> bool {
        self.reports.lock().unwrap().get(&uid).is_some_and(|set| set.contains(&(change, state)))
    }

    pub(super) fn report(&self, uid: i32, change: i64, state: i32) {
        self.report_with(uid, change, state, || unsafe {
            native_platform_compat_write_report(uid, change, state, self.source);
        });
    }

    /// Runs the owner's report callback at the original output point.
    pub fn report_with(&self, uid: i32, change: i64, state: i32, write: impl FnOnce()) {
        if !self.reported(uid, change, state) {
            write();
        }
        if !self.reported(uid, change, state) {
            let state_name = match state {
                1 => "ENABLED",
                2 => "DISABLED",
                3 => "LOGGED",
                _ => "UNKNOWN",
            };
            let message = CString::new(format!(
                "Compat change id reported: {change}; UID {uid}; state: {state_name}"
            )).expect("constant/decimal debug message");
            unsafe {
                __android_log_buf_write(
                    if self.source == 2 { 3 } else { 0 },
                    3,
                    b"CompatibilityChangeReporter\0".as_ptr().cast(),
                    message.as_ptr(),
                );
            }
        }
        self.reports.lock().unwrap().entry(uid).or_default().insert((change, state));
    }

    /// Clears this instance’s report history for the given UID.
    pub fn reset(&self, uid: i32) {
        self.reports.lock().unwrap().remove(&uid);
    }
}

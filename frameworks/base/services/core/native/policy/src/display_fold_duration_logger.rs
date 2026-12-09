// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/policy/DisplayFoldDurationLogger.java
// Copyright (C) 2019 The Android Open Source Project

//! DisplayFoldDurationLogger's retained screen state and original MetricsLogger calls.

use native_framework::native_metrics_logger_client::{LogMaker, MetricsLogError, MetricsLogger};
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};

const SCREEN_STATE_UNKNOWN: i32 = -1;
const SCREEN_STATE_OFF: i32 = 0;
const SCREEN_STATE_ON_UNFOLDED: i32 = 1;
const SCREEN_STATE_ON_FOLDED: i32 = 2;
const LOG_SUBTYPE_DURATION_MASK: i32 = i32::MIN;
const NO_LAST_CHANGED: i64 = i64::MIN;

/// Java's two independent volatile fields, with their original write/read order. The logger
/// instance belongs to this controller rather than a class-static or Policy-local substitute.
pub(super) struct DisplayFoldDurationLogger {
    screen_state: AtomicI32,
    last_changed: AtomicI64,
    logger: MetricsLogger,
}

impl DisplayFoldDurationLogger {
    pub(super) fn new() -> Self {
        Self { screen_state: AtomicI32::new(SCREEN_STATE_UNKNOWN),
            last_changed: AtomicI64::new(NO_LAST_CHANGED), logger: MetricsLogger::new() }
    }

    #[allow(dead_code)] // Policy sleep callback has not reached this retained controller yet.
    pub(super) fn finished_waking_up(&self, folded: Option<bool>) {
        let state = match folded {
            None => SCREEN_STATE_UNKNOWN,
            Some(false) => SCREEN_STATE_ON_UNFOLDED,
            Some(true) => SCREEN_STATE_ON_FOLDED,
        };
        self.screen_state.store(state, Ordering::SeqCst);
        self.last_changed.store(native_framework::native_handler_runtime::uptime_millis() as i64, Ordering::SeqCst);
    }

    #[allow(dead_code)] // Policy sleep callback has not reached this retained controller yet.
    pub(super) fn finished_going_to_sleep(&self) -> Result<(), MetricsLogError> {
        self.log()?;
        self.screen_state.store(SCREEN_STATE_OFF, Ordering::SeqCst);
        self.last_changed.store(NO_LAST_CHANGED, Ordering::SeqCst);
        Ok(())
    }

    pub(super) fn set_device_folded(&self, folded: bool) -> Result<(), MetricsLogError> {
        let state = self.screen_state.load(Ordering::SeqCst);
        if state != SCREEN_STATE_ON_UNFOLDED && state != SCREEN_STATE_ON_FOLDED { return Ok(()); }
        self.log()?;
        self.screen_state.store(if folded { SCREEN_STATE_ON_FOLDED }
            else { SCREEN_STATE_ON_UNFOLDED }, Ordering::SeqCst);
        self.last_changed.store(native_framework::native_handler_runtime::uptime_millis() as i64, Ordering::SeqCst);
        Ok(())
    }

    pub(super) fn log_focused_app_with_fold_state(&self, folded: bool,
        package_name: Option<&[u16]>) -> Result<(), MetricsLogError> {
        let mut log = LogMaker::new(1594);
        log.set_type(4).set_subtype(i32::from(folded))
            .set_package_name_utf16(package_name.map(<[u16]>::to_vec));
        self.logger.write(&mut log)
    }

    fn log(&self) -> Result<(), MetricsLogError> {
        let last = self.last_changed.load(Ordering::SeqCst);
        if last == NO_LAST_CHANGED { return Ok(()); }
        let subtype = match self.screen_state.load(Ordering::SeqCst) {
            SCREEN_STATE_ON_UNFOLDED => LOG_SUBTYPE_DURATION_MASK,
            SCREEN_STATE_ON_FOLDED => LOG_SUBTYPE_DURATION_MASK | 1,
            _ => return Ok(()),
        };
        self.logger.write_display_fold(subtype, None,
            Some((native_framework::native_handler_runtime::uptime_millis() as i64).wrapping_sub(last)))
    }
}

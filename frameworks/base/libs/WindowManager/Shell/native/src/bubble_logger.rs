// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original BubbleLogger constructor: retains the same provided UiEventLogger.
use native_ui_event_logger_sdk::UiEventLogger;
use std::sync::Arc;

/// Original Shell logger; its constructor submits no event or StatsEvent.
pub struct BubbleLogger {
    _logger: UiEventLogger,
}
impl BubbleLogger {
    /// Original sole constructor assignment. Future bubble event operations are
    /// not implemented by substituting uid0/null for their real Bubble attribution.
    pub fn new(logger: UiEventLogger) -> Arc<Self> {
        Arc::new(Self { _logger: logger })
    }
}

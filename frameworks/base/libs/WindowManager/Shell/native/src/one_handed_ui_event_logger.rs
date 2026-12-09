// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original OneHandedUiEventLogger constructor and exact EVENT-to-UiEventEnum IDs.
use native_ui_event_logger_sdk::UiEventLogger;
use std::sync::Arc;

/// Same original stateless Shell logger around the one provided Frame logger.
pub struct OneHandedUiEventLogger { logger: UiEventLogger }
impl OneHandedUiEventLogger {
    /// Original sole constructor assignment; no event is written here.
    pub fn new(logger: UiEventLogger) -> Arc<Self> { Arc::new(Self { logger }) }
    /// Original switch: invalid tags write nothing; valid IDs use log(event), uid0/pkgnull.
    pub fn write_event(&self, tag: i32) {
        let event = match tag {
            0 => 366, 1 => 367, 2 => 368, 3 => 369, 4 => 370, 5 => 371, 6 => 372, 7 => 449,
            8 => 356, 9 => 357, 10 => 358, 11 => 359, 12 => 360, 13 => 361,
            14 => 362, 15 => 363, 16 => 364, 17 => 365, 18 => 847, 19 => 848, 20 => 870, 21 => 871,
            _ => return,
        };
        // Paired original shared UiEventLogger API producer is server-owned;
        // this APP never constructs StatsEvent or sends a substitute event.
        self.logger.log_id(event);
    }
}

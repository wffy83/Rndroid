// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ViewFrameInfo.java
// Copyright (C) 2020 The Android Open Source Project

//! android.view.ViewFrameInfo: one original timing record per ViewRootImpl.
#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

use crate::native_frame_info::FrameInfo;

/// Original mutable ViewRootImpl timing record, populated into Choreographer's frame.
#[derive(Default)]
pub struct ViewFrameInfo {
    /// Nanosecond draw-start timestamp for the current frame.
    pub draw_start: i64,
    /// Original frame flags accumulated by this ViewRootImpl.
    pub flags: i64,
    input_event_id: i32,
}

impl ViewFrameInfo {
    /// Merges the Root's flags, draw start and input ID into the same frame record.
    pub fn populate_frame_info(&self, frame: &mut FrameInfo) {
        frame.frame_info[0] |= self.flags;
        frame.frame_info[8] = self.draw_start;
        frame.frame_info[4] = i64::from(self.input_event_id);
    }
    /// Clears this record after processing, restoring the original invalid input ID.
    pub fn reset(&mut self) {
        self.draw_start = 0;
        self.input_event_id = 0; // Original IInputConstants.INVALID_INPUT_EVENT_ID.
        self.flags = 0;
    }
    /// Records the original monotonic draw-start time at the caller's draw point.
    pub fn mark_draw_start(&mut self) { self.draw_start = native_system_time::nano_time(); }
    /// Retains the ID of the actual input event associated with this frame.
    pub fn set_input_event(&mut self, id: i32) { self.input_event_id = id; }
}

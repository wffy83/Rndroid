// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/FrameInfo.java
// Copyright (C) 2015 The Android Open Source Project

//! Same android.graphics.FrameInfo long[12], with original indexes and ordered writes.
//! No Choreographer/HWUI frame state or separate clock is maintained here.

#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

#[cfg(not(native_framework_libcore))]
extern crate self as native_frame_info;

#[derive(Default)]
/// Original FrameInfo instance with one mutable twelve-long array.
pub struct FrameInfo {
    /// Same original array, initially zero, in HWUI's original index order.
    pub frame_info: [i64; 12],
}
impl FrameInfo {
    /// Original ordered vsync/timeline/frame-start writes, resetting flags at its original point.
    pub fn set_vsync(&mut self, intended: i64, used: i64, timeline_id: i64,
        deadline: i64, start: i64, interval: i64) {
        self.frame_info[1] = timeline_id;
        self.frame_info[2] = intended;
        self.frame_info[3] = used;
        self.frame_info[0] = 0;
        self.frame_info[9] = deadline;
        self.frame_info[10] = start;
        self.frame_info[11] = interval;
    }
    /// Adds the original bit flags to this same array's index zero.
    pub fn add_flags(&mut self, flags: i64) { self.frame_info[0] |= flags; }
    /// Captures System.nanoTime at the original input-handling milestone.
    pub fn mark_input_handling_start(&mut self) {
        self.frame_info[5] = native_system_time::nano_time();
    }
    /// Captures the original animation-start milestone on the calling thread.
    pub fn mark_animations_start(&mut self) {
        self.frame_info[6] = native_system_time::nano_time();
    }
    /// Captures the original traversal-start milestone on the calling thread.
    pub fn mark_perform_traversals_start(&mut self) {
        self.frame_info[7] = native_system_time::nano_time();
    }
}

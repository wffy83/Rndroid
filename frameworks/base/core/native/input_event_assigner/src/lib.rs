// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InputEventAssigner.java
// Copyright (C) 2021 The Android Open Source Project

//! android.view.InputEventAssigner's same per-Root gesture attribution fields.
use crate::native_input_event::InputEventReference;
use crate::native_motion_event::MotionEvent;
use std::sync::Mutex;

#[derive(Default)]
struct Fields { has_unprocessed_down: bool, down_event_id: i32 }

/// Original per-ViewRoot gesture attribution state, separate from the event object.
#[derive(Default)]
pub struct InputEventAssigner { fields: Mutex<Fields> }

impl InputEventAssigner {
    /// Clears the pending-down attribution after the original frame is processed.
    pub fn notify_frame_processed(&self) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .has_unprocessed_down = false;
    }

    /// Returns the original event ID, or the same unprocessed touchscreen-down
    /// ID for move events, while committing the original down/up/cancel fields.
    pub fn process_event(&self, event: &InputEventReference) -> i32 {
        if let Some(motion) = event.event().as_any().downcast_ref::<MotionEvent>() {
            if event.is_from_source(0x1002) { // Original SOURCE_TOUCHSCREEN.
                let action = motion.action_masked();
                if action == 0 {
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .has_unprocessed_down = true;
                    let id = event.id();
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .down_event_id = id;
                }
                {
                    let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if fields.has_unprocessed_down && action == 2 { return fields.down_event_id; }
                }
                if action == 3 || action == 1 {
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .has_unprocessed_down = false;
                }
            }
        }
        event.id()
    }
}

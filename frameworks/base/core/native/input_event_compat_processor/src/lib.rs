// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InputEventCompatProcessor.java
// Copyright (C) 2018 The Android Open Source Project

//! Original InputEventCompatProcessor constructor state. The processed-event
//! list owns actual InputEvent SDK leases; no borrowed InputConsumer event can
//! be retained in it or fabricated as a successfully processed event.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_input_event::InputEventReference;
use crate::native_view::ViewContext;
use std::sync::{Arc, Mutex};

/// Original processor, retaining its same Context and reusable processed-event list.
pub struct InputEventCompatProcessor {
    _context: Arc<dyn ViewContext>,
    target_sdk: i32,
    processed_events: Arc<ProcessedEvents>,
}
impl InputEventCompatProcessor {
    /// Assign the same original Context, evaluate its target SDK, then allocate
    /// the original reusable empty ArrayList. Root's configured subclass branch
    /// must still construct its actual compiled subclass, not this default one.
    pub fn new(context: Arc<dyn ViewContext>) -> Result<Self, CallbackFailure> {
        let target_sdk = context.application_target_sdk()?;
        Ok(Self { _context: context, target_sdk, processed_events: Arc::new(ProcessedEvents(Mutex::new(Vec::new()))) })
    }

    /// Original pre-M button compatibility mutation and nullable live processed list.
    pub fn process_input_event_for_compatibility(&self, event: InputEventReference)
        -> Option<Arc<ProcessedEvents>> {
        if self.target_sdk < 23 {
            if let Some(motion) = event.event().as_any().downcast_ref::<crate::native_motion_event::MotionEvent>() {
                let old = std::mem::take(&mut *self.processed_events.0.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner));
                drop(old); // Original clear precedes the same event's button reads.
                let buttons = motion.button_state();
                let compat = (buttons & (32 | 64)) >> 4;
                if compat != 0 { motion.set_button_state(buttons | compat); }
                self.processed_events.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(event);
                return Some(self.processed_events.clone());
            }
        }
        None
    }
    /// Original base processor returns the same event to the finish path.
    pub fn process_input_event_before_finish(&self, event: InputEventReference)
        -> Option<InputEventReference> { Some(event) }
}

/// The original reusable List itself, not a returned snapshot. Root's loop
/// rereads its live size/get on each iteration, with no guard across processing.
pub struct ProcessedEvents(Mutex<Vec<InputEventReference>>);
impl ProcessedEvents {
    /// Reads the original processed list's live size.
    pub fn len(&self) -> usize { self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len() }
    /// Tests the same live processed list for emptiness.
    pub fn is_empty(&self) -> bool { self.len() == 0 }
    /// Returns the same event lease at the live index, or the original bounds failure.
    pub fn get(&self, index: usize) -> Result<InputEventReference, CallbackFailure> {
        let fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(event) = fields.get(index) { return Ok(event.clone()); }
        let length = fields.len();
        drop(fields);
        let message = format!("Index {index} out of bounds for length {length}")
            .to_utf16_vec();
        Err(native_throwable_sdk::index_out_of_bounds_message(Some(&message)))
    }
}

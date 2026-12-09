// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InputEventReceiver.java
// Copyright (C) 2011 The Android Open Source Project

//! Read-only MotionEvent borrow used by WMS's existing PointerEventListener API.
//! The original InputEventReceiver owner alone consumes and acknowledges events.

#[cfg(not(native_framework_libcore))]
extern crate self as native_input_event_receiver_client;

use std::ffi::c_void;
use std::marker::PhantomData;
use std::ptr::NonNull;
use std::rc::Rc;

extern "C" {
    fn native_input_motion_source(motion: *const c_void) -> i32;
    fn native_input_motion_display_id(motion: *const c_void) -> i32;
    fn native_input_motion_action(motion: *const c_void) -> i32;
    fn native_input_motion_action_masked(motion: *const c_void) -> i32;
    fn native_input_motion_action_index(motion: *const c_void) -> i32;
    fn native_input_motion_classification(motion: *const c_void) -> i32;
    fn native_input_motion_pointer_count(motion: *const c_void) -> i32;
    fn native_input_motion_pointer_id(motion: *const c_void, pointer_index: i32) -> i32;
    fn native_input_motion_event_time_ns(motion: *const c_void) -> i64;
    fn native_input_motion_history_size(motion: *const c_void) -> i32;
    fn native_input_motion_historical_event_time_ns(motion: *const c_void,
        history_position: i32) -> i64;
    fn native_input_motion_historical_x(motion: *const c_void, pointer_index: i32,
        history_position: i32) -> f32;
    fn native_input_motion_historical_y(motion: *const c_void, pointer_index: i32,
        history_position: i32) -> f32;
    fn native_input_motion_is_touch_event(motion: *const c_void) -> bool;
    fn native_input_motion_x(motion: *const c_void, pointer_index: i32) -> f32;
    fn native_input_motion_y(motion: *const c_void, pointer_index: i32) -> f32;
    fn native_input_motion_raw_x(motion: *const c_void, pointer_index: i32) -> f32;
    fn native_input_motion_raw_y(motion: *const c_void, pointer_index: i32) -> f32;
    fn native_input_motion_cursor_x(motion: *const c_void) -> f32;
    fn native_input_motion_cursor_y(motion: *const c_void) -> f32;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum IndexKind { Pointer, History }

/// An invalid MotionEvent pointer or history index. The original JNI throws
/// `IllegalArgumentException`; callers must propagate this failure, not use a default value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MotionEventAccessError {
    kind: IndexKind,
    index: i32,
    count: usize,
}

impl std::fmt::Display for MotionEventAccessError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.kind {
            IndexKind::Pointer => write!(formatter,
                "invalid pointerIndex {} for MotionEvent with {} pointers", self.index, self.count),
            IndexKind::History => write!(formatter,
                "historyPos {} out of range for MotionEvent with {} historical samples",
                self.index, self.count),
        }
    }
}

impl std::error::Error for MotionEventAccessError {}

/// An immutable view of the original native MotionEvent, valid only while the receiver's
/// synchronous callback runs. It cannot be sent to another thread or retained as an owned event.
pub struct MotionEventView<'a> {
    raw: NonNull<c_void>,
    _callback: PhantomData<&'a c_void>,
    _not_send_sync: PhantomData<Rc<()>>,
}

impl MotionEventView<'_> {
    /// # Safety
    /// `raw` is the same live, immutable native MotionEvent owned by the actual
    /// InputEvent delivered to this synchronous listener call. Its owner must
    /// remain live and unrecycled, and no mutation may occur, for the full view
    /// lifetime. The view must not escape that call. No event lock is held while
    /// arbitrary listener code runs.
    pub unsafe fn from_borrowed(raw: *const c_void) -> Self {
        Self {
            raw: NonNull::new(raw.cast_mut()).expect("native receiver passed a live MotionEvent"),
            _callback: PhantomData,
            _not_send_sync: PhantomData,
        }
    }

    /// MotionEvent.getSource from the same transport event.
    pub fn source(&self) -> i32 {
        unsafe { native_input_motion_source(self.raw.as_ptr()) }
    }
    /// MotionEvent.getDisplayId from the same transport event.
    pub fn display_id(&self) -> i32 {
        unsafe { native_input_motion_display_id(self.raw.as_ptr()) }
    }
    /// Full encoded action, including pointer-index bits.
    pub fn action(&self) -> i32 {
        unsafe { native_input_motion_action(self.raw.as_ptr()) }
    }
    /// MotionEvent.getActionMasked.
    pub fn action_masked(&self) -> i32 {
        unsafe { native_input_motion_action_masked(self.raw.as_ptr()) }
    }
    /// MotionEvent.getActionIndex, including the encoded pointer-index bits.
    pub fn action_index(&self) -> i32 {
        unsafe { native_input_motion_action_index(self.raw.as_ptr()) }
    }
    /// MotionEvent.isTouchEvent on the same borrowed native event.
    pub fn is_touch_event(&self) -> bool {
        unsafe { native_input_motion_is_touch_event(self.raw.as_ptr()) }
    }
    /// InputEvent.isFromSource uses a full bit-mask match, not source equality.
    pub fn is_from_source(&self, source: i32) -> bool {
        (self.source() & source) == source
    }
    /// MotionEvent.getClassification.
    pub fn classification(&self) -> i32 {
        unsafe { native_input_motion_classification(self.raw.as_ptr()) }
    }
    /// Number of pointer coordinates in this event.
    pub fn pointer_count(&self) -> usize {
        unsafe { native_input_motion_pointer_count(self.raw.as_ptr()) as usize }
    }
    fn checked_pointer_index(&self, index: i32) -> Result<i32, MotionEventAccessError> {
        let count = self.pointer_count();
        if index < 0 || index as usize >= count {
            Err(MotionEventAccessError { kind: IndexKind::Pointer, index, count })
        } else { Ok(index) }
    }
    fn checked_history_position(&self, position: i32) -> Result<i32, MotionEventAccessError> {
        let count = self.history_size();
        if position < 0 || position as usize >= count {
            Err(MotionEventAccessError { kind: IndexKind::History, index: position, count })
        } else { Ok(position) }
    }
    /// MotionEvent.getPointerId; invalid indices are explicit failures as in the original JNI.
    pub fn pointer_id(&self, index: i32) -> Result<i32, MotionEventAccessError> {
        let index = self.checked_pointer_index(index)?;
        Ok(unsafe { native_input_motion_pointer_id(self.raw.as_ptr(), index) })
    }
    /// MotionEvent.getEventTime in uptime milliseconds, truncating native nanoseconds.
    pub fn event_time_millis(&self) -> i64 {
        (unsafe { native_input_motion_event_time_ns(self.raw.as_ptr()) }) / 1_000_000
    }
    /// Number of earlier samples in this same batched native MotionEvent.
    pub fn history_size(&self) -> usize {
        unsafe { native_input_motion_history_size(self.raw.as_ptr()) as usize }
    }
    /// MotionEvent.getHistoricalEventTime in uptime milliseconds.
    pub fn historical_event_time_millis(&self, position: i32)
        -> Result<i64, MotionEventAccessError> {
        let position = self.checked_history_position(position)?;
        Ok((unsafe { native_input_motion_historical_event_time_ns(self.raw.as_ptr(), position) })
            / 1_000_000)
    }
    /// MotionEvent.getHistoricalX for one validated pointer and history position.
    pub fn historical_x(&self, pointer_index: i32, position: i32)
        -> Result<f32, MotionEventAccessError> {
        let pointer_index = self.checked_pointer_index(pointer_index)?;
        let position = self.checked_history_position(position)?;
        Ok(unsafe { native_input_motion_historical_x(self.raw.as_ptr(), pointer_index, position) })
    }
    /// MotionEvent.getHistoricalY for one validated pointer and history position.
    pub fn historical_y(&self, pointer_index: i32, position: i32)
        -> Result<f32, MotionEventAccessError> {
        let pointer_index = self.checked_pointer_index(pointer_index)?;
        let position = self.checked_history_position(position)?;
        Ok(unsafe { native_input_motion_historical_y(self.raw.as_ptr(), pointer_index, position) })
    }
    /// Latest transformed X for one pointer, or None for an invalid index.
    pub fn x(&self, index: usize) -> Option<f32> {
        (index < self.pointer_count())
            .then(|| unsafe { native_input_motion_x(self.raw.as_ptr(), index as i32) })
    }
    /// Latest transformed Y for one pointer, or None for an invalid index.
    pub fn y(&self, index: usize) -> Option<f32> {
        (index < self.pointer_count())
            .then(|| unsafe { native_input_motion_y(self.raw.as_ptr(), index as i32) })
    }
    /// Latest compat-raw X for one pointer, or None for an invalid index.
    pub fn raw_x(&self, index: usize) -> Option<f32> {
        (index < self.pointer_count())
            .then(|| unsafe { native_input_motion_raw_x(self.raw.as_ptr(), index as i32) })
    }
    /// Latest compat-raw Y for one pointer, or None for an invalid index.
    pub fn raw_y(&self, index: usize) -> Option<f32> {
        (index < self.pointer_count())
            .then(|| unsafe { native_input_motion_raw_y(self.raw.as_ptr(), index as i32) })
    }
    /// MotionEvent.getXCursorPosition.
    pub fn cursor_x(&self) -> f32 {
        unsafe { native_input_motion_cursor_x(self.raw.as_ptr()) }
    }
    /// MotionEvent.getYCursorPosition.
    pub fn cursor_y(&self) -> f32 {
        unsafe { native_input_motion_cursor_y(self.raw.as_ptr()) }
    }
}

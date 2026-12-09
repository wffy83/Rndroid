// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InputEvent.java
// Copyright (C) 2010 The Android Open Source Project

//! Original InputEvent superclass state and same-object references. The class's
//! process sequence counter is linked only into Framework, never copied into APPs.
use native_handler_runtime::CallbackFailure;
use std::{any::Any, sync::{Arc, atomic::{AtomicBool, AtomicI32, Ordering}}};

static NEXT_SEQUENCE: AtomicI32 = AtomicI32::new(0);

/// Original InputEvent sequence and recycled state, shared by the concrete event.
pub struct InputEventState {
    sequence: AtomicI32,
    recycled: AtomicBool,
}
impl Default for InputEventState { fn default() -> Self { Self::new() } }
impl InputEventState {
    /// Allocates the next process-wide sequence number for a new event.
    pub fn new() -> Self {
        Self { sequence: AtomicI32::new(NEXT_SEQUENCE.fetch_add(1, Ordering::SeqCst)),
            recycled: AtomicBool::new(false) }
    }
    /// Returns this event's current original sequence number.
    pub fn sequence_number(&self) -> i32 { self.sequence.load(Ordering::Relaxed) }
    /// Clears recycled state and assigns the next sequence when obtaining a pooled event.
    pub fn prepare_for_reuse(&self) {
        self.recycled.store(false, Ordering::Relaxed);
        self.sequence.store(NEXT_SEQUENCE.fetch_add(1, Ordering::SeqCst), Ordering::Relaxed);
    }
    // TRACK_RECYCLED_LOCATION is the original false constant. Description is
    // evaluated only for the original error branch, before constructing its RTE.
    /// Marks the event recycled, returning the original double-recycle exception if necessary.
    /// The description is evaluated only for that exception branch.
    pub fn recycle(&self, description: impl FnOnce() -> Vec<u16>) -> Result<(), CallbackFailure> {
        if self.recycled.load(Ordering::Relaxed) {
            let mut message = description();
            message.extend(" recycled twice!".encode_utf16());
            return Err(native_throwable_sdk::runtime_exception_message(Some(&message)));
        }
        self.recycled.store(true, Ordering::Relaxed);
        Ok(())
    }
}

/// The concrete original class of an input event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputEventKind {
    /// A KeyEvent.
    Key,
    /// A MotionEvent.
    Motion,
}

/// Actual KeyEvent/MotionEvent virtual dispatch. Native events are owned by
/// their original class, not by InputEventReceiver's preallocated transport slot.
pub trait InputEvent: Send + Sync + Any {
    /// Borrows this same concrete event for original-class dispatch.
    fn as_any(&self) -> &dyn Any;
    /// Keeps this same allocation when a concrete-class consumer needs an owned reference.
    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync>;
    /// Identifies the concrete event class.
    fn kind(&self) -> InputEventKind;
    /// Returns the sequence used by InputEventReceiver's in-progress map.
    fn sequence_number(&self) -> i32;
    /// Returns the original native input event identifier.
    fn id(&self) -> i32;
    /// Returns the originating input device identifier.
    fn device_id(&self) -> i32;
    /// Returns the input source bit field without changing its Java int bits.
    fn source(&self) -> i32;
    /// Returns the display associated with this event.
    fn display_id(&self) -> i32;
    /// Returns the original event timestamp in nanoseconds.
    fn event_time_nanos(&self) -> i64;
    /// Changes this same event's source, including concrete-class cursor updates.
    fn set_source(&self, source: i32);
    /// Changes this same event's associated display.
    fn set_display_id(&self, display_id: i32);
    /// Applies the concrete event's original cancellation mutation.
    fn cancel(&self);
    /// Reads the original tainted flag.
    fn is_tainted(&self) -> bool;
    /// Changes the original tainted flag on this event.
    fn set_tainted(&self, tainted: bool);
    /// Obtains an independent original-class copy, including native Motion history.
    fn copy(&self) -> InputEventReference;
    /// Recycles through the concrete class's original recycler and error behavior.
    fn recycle(self: Arc<Self>) -> Result<(), CallbackFailure>;
    /// Performs the concrete class's original post-dispatch recycle decision.
    fn recycle_if_needed_after_dispatch(self: Arc<Self>) -> Result<(), CallbackFailure>;
}

/// A strong reference to the same concrete event; cloning does not copy its state.
#[derive(Clone)]
pub struct InputEventReference(Arc<dyn InputEvent>);
impl InputEventReference {
    /// Retains the supplied actual concrete event without changing its allocation.
    pub fn new<T: InputEvent>(event: Arc<T>) -> Self { Self(event) }
    /// Borrows the actual event's virtual-method receiver.
    pub fn event(&self) -> &dyn InputEvent { self.0.as_ref() }
    /// Same concrete event, using Rust's checked Arc downcast rather than a native copy.
    pub fn downcast<T: InputEvent>(&self) -> Option<Arc<T>> {
        self.0.clone().into_any().downcast::<T>().ok()
    }
    /// Returns this event's current original sequence number.
    pub fn sequence_number(&self) -> i32 { self.0.sequence_number() }
    /// Returns the original native event identifier.
    pub fn id(&self) -> i32 { self.0.id() }
    /// Returns the original input source bit field.
    pub fn source(&self) -> i32 { self.0.source() }
    /// Returns the original associated display identifier.
    pub fn display_id(&self) -> i32 { self.0.display_id() }
    /// Returns the original event timestamp in nanoseconds.
    pub fn event_time_nanos(&self) -> i64 { self.0.event_time_nanos() }
    /// Returns the original nanosecond timestamp converted to milliseconds.
    pub fn event_time_millis(&self) -> i64 { self.event_time_nanos() / 1_000_000 }
    /// Tests the original source-mask containment condition.
    pub fn is_from_source(&self, source: i32) -> bool { self.source() & source == source }
    /// Obtains a concrete-class copy rather than cloning this reference.
    pub fn copy(&self) -> Self { self.0.copy() }
    /// Invokes the actual event's explicit recycler.
    pub fn recycle(&self) -> Result<(), CallbackFailure> { self.0.clone().recycle() }
    /// Invokes the actual event's original post-dispatch recycle decision.
    pub fn recycle_if_needed_after_dispatch(&self) -> Result<(), CallbackFailure> {
        self.0.clone().recycle_if_needed_after_dispatch()
    }
}

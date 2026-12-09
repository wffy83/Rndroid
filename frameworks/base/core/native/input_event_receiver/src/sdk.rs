// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InputEventReceiver.java
// Copyright (C) 2011 The Android Open Source Project

//! Stateless InputEventReceiver constructor/finish/dispose SDK and synchronous
//! event loan. Receiver state and InputConsumer remain in the original Frame.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_input_event_receiver_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_choreographer_client;
#[cfg(not(native_framework_libcore))]
extern crate native_input_event_receiver_client;
#[cfg(not(native_framework_libcore))]
extern crate native_motion_event_client;
#[cfg(not(native_framework_libcore))]
extern crate native_velocity_tracker_client;

use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::{CallbackFailure, MessageQueue};
use crate::native_input_event_receiver_client::MotionEventView;
use std::{ffi::c_void, mem::MaybeUninit, panic::{catch_unwind, AssertUnwindSafe}, sync::Arc};

/// Original onInputEvent argument loan. The object is the actual owned Frame
/// InputEvent; motion is a same-object read-only borrow, not the transport event.
#[repr(C)]
pub(crate) struct EventLoan {
    /// Same InputEvent retained by Frame until this synchronous call returns.
    pub event: *const Reference,
    /// Null for a KeyEvent, otherwise this actual MotionEvent's native borrow.
    pub motion: *const c_void,
    /// Same Framework MotionEvent loan for Android APIs that take an event object.
    pub motion_event: *const c_void,
}
/// The selected subclass override and its weak, same-allocation source issuer.
/// No new dispatch table or owner is introduced: these are the original receiver
/// constructor/onInputEvent API callback projections only.
#[repr(C)]
#[derive(Clone)]
pub(crate) struct Callbacks {
    /// Actual subclass's inward binding; it must not strongly pin Application.
    pub object: SharedReference,
    /// Success reports an expired receiver or transfers its complete original
    /// receiver and enclosing root. Failure carries the original callback error.
    pub root: unsafe extern "C" fn(*const c_void, *mut bool, *mut SharedReference) -> *mut c_void,
    /// Synchronous selected override, returning its original owned failure.
    /// InputEvent recycling must not occur while any motion borrow is live.
    pub input_event:
        unsafe extern "C" fn(*const c_void, *const Reference, *const EventLoan) -> *mut c_void,
}

/// The original input receiver override and its independently retained callback source.
pub trait InputEventHandler: Send + Sync + 'static {
    /// Captures this same receiver's original source, or reports weak retirement.
    fn callback_source(&self) -> Option<SharedReference>;

    /// Receives the original event on the receiver's Looper. Finish consumes the event loan.
    fn on_input_event(&self, receiver: &InputEventReceiver, event: Event<'_>) -> Result<(), CallbackFailure>;
}

impl Callbacks {
    fn new<T: InputEventHandler>(handler: T) -> Self {
        Self { object: arc_reference(Arc::new(handler)), root: root::<T>, input_event: input_event::<T> }
    }
}

fn arc_reference<T: Send + Sync + 'static>(value: Arc<T>) -> SharedReference {
    unsafe { SharedReference::from_owned(Reference::from_raw_parts(
        Arc::into_raw(value).cast(), retain::<T>, release::<T>,
    )) }
}

// API: M:android.view.InputEventReceiver#onInputEvent(android.view.InputEvent)
unsafe extern "C" fn retain<T: Send + Sync>(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<T>()) };
}

// API: M:android.view.InputEventReceiver#onInputEvent(android.view.InputEvent)
unsafe extern "C" fn release<T: Send + Sync>(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<T>()) });
}

// API: M:android.view.InputEventReceiver#onInputEvent(android.view.InputEvent)
unsafe extern "C" fn root<T: InputEventHandler>(
    data: *const c_void, present: *mut bool, output: *mut SharedReference,
) -> *mut c_void {
    match catch_unwind(AssertUnwindSafe(|| unsafe { (&*data.cast::<T>()).callback_source() })) {
        Ok(source) => {
            unsafe { present.write(source.is_some()) };
            if let Some(source) = source { unsafe { output.write(source) }; }
            std::ptr::null_mut()
        }
        Err(_) => CallbackFailure::new(std::io::Error::other("InputEventReceiver source callback panicked"))
            .into_owned_handle(),
    }
}

// API: M:android.view.InputEventReceiver#onInputEvent(android.view.InputEvent)
unsafe extern "C" fn input_event<T: InputEventHandler>(
    data: *const c_void, receiver: *const Reference, loan: *const EventLoan,
) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(|| {
        let handler = unsafe { &*data.cast::<T>() };
        let receiver = InputEventReceiver(unsafe { SharedReference::from_owned((&*receiver).clone()) });
        handler.on_input_event(&receiver, Event { loan: unsafe { &*loan }, receiver: &receiver })
    }))
    .unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("InputEventReceiver callback panicked"))))
    .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Non-escaping synchronous event facade; the Frame allocation is not copied.
pub struct Event<'a> {
    loan: &'a EventLoan,
    receiver: &'a InputEventReceiver,
}
impl<'a> Event<'a> {
    /// Original MotionEvent's native read-only borrow until this event is finished.
    pub fn motion(&self) -> Option<MotionEventView<'_>> {
        let motion = self.loan.motion;
        (!motion.is_null()).then(|| unsafe { MotionEventView::from_borrowed(motion) })
    }
    /// Same Framework MotionEvent for callers using the resident Android SDK.
    pub fn original_motion(&self) -> Option<crate::native_motion_event_client::BorrowedMotionEvent<'_>> {
        let event = self.loan.motion_event;
        (!event.is_null()).then(|| unsafe { crate::native_motion_event_client::BorrowedMotionEvent::from_raw(event) })
    }
    /// Original MotionEvent.getX() on this same Frame event, retaining its
    /// actual pointer-index exception instead of converting it to Option.
    pub fn motion_x(&self) -> Result<f32, CallbackFailure> {
        self.motion_coordinate(native_input_event_receiver_sdk_motion_x)
    }
    /// Original MotionEvent.getY() on this same Frame event.
    pub fn motion_y(&self) -> Result<f32, CallbackFailure> {
        self.motion_coordinate(native_input_event_receiver_sdk_motion_y)
    }
    /// VelocityTracker.addMovement with this live Frame event.
    pub fn add_movement(&self, tracker: &crate::native_velocity_tracker_client::VelocityTracker)
        -> Result<(), CallbackFailure> {
        tracker.add_movement(self.original_motion())
    }
    /// Acknowledge and recycle this event after its motion borrows end.
    pub fn finish(self, handled: bool) -> Result<(), CallbackFailure> {
        checked(unsafe { native_input_event_receiver_sdk_finish(
            self.receiver.0.as_reference(), self.loan.event, handled,
        ) })
    }
    fn motion_coordinate(&self, getter: unsafe extern "C" fn(*const Reference, *mut f32) -> *mut c_void)
        -> Result<f32, CallbackFailure> {
        let mut output = 0.0;
        let failure = unsafe { getter(self.loan.event, &mut output) };
        if failure.is_null() { Ok(output) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
/// The actual original receiver reference, not an APP-side receiver/sequence map.
#[derive(Clone)]
pub struct InputEventReceiver(SharedReference);
impl InputEventReceiver {
    /// Retains the original receiver and enclosing objects across accepted delivery.
    pub fn retain_callback_source<T: Send + Sync + 'static>(source: Arc<T>) -> SharedReference {
        arc_reference(source)
    }

    /// Enables or disables batching on this original BatchedInputEventReceiver.
    /// Uses the receiver's actual Looper and batching state.
    pub fn set_batching_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        checked(unsafe { native_batched_input_event_receiver_sdk_set_enabled(self.0.as_reference(), enabled) })
    }
    /// Original BatchedInputEventReceiver consuming on this Looper's input frame phase.
    pub fn new_batched<T: InputEventHandler>(
        channel: &Reference,
        queue: &MessageQueue,
        choreographer: &crate::native_choreographer_client::Choreographer,
        handler: T,
        source: &SourceBinding,
    ) -> Result<Self, CallbackFailure> {
        let choreographer = choreographer.retained_owner_reference();
        let callbacks = Callbacks::new(handler);
        let queue = queue.clone().into_owned_native_handle();
        let mut output = MaybeUninit::uninit();
        checked(unsafe { native_batched_input_event_receiver_sdk_new(
            channel, queue, &choreographer, &callbacks, source, output.as_mut_ptr(),
        ) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Original ctor checks channel before looper, then assigns the same owners
    /// and registers the original queue's fd through the mature Frame peer.
    pub fn new<T: InputEventHandler>(
        channel: Option<&Reference>,
        queue: Option<&MessageQueue>,
        handler: T,
        source: &SourceBinding,
    ) -> Result<Self, CallbackFailure> {
        let callbacks = Callbacks::new(handler);
        let owned_queue = queue
            .map(MessageQueue::clone)
            .map(MessageQueue::into_owned_native_handle)
            .unwrap_or(std::ptr::null());
        let mut output = MaybeUninit::uninit();
        checked(unsafe { native_input_event_receiver_sdk_new(
            channel.map_or(std::ptr::null(), |channel| channel),
            owned_queue,
            &callbacks,
            source,
            output.as_mut_ptr(),
        ) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Same original dispose operation, on the original Receiver Looper. It
    /// removes the fd and disposes its shared channel before clearing its fields.
    pub fn dispose(&self) -> Result<(), CallbackFailure> {
        checked(unsafe { native_input_event_receiver_sdk_dispose(self.0.as_reference()) })
    }
    /// Same API object/code lease, for other reached receiver API consumers.
    pub fn as_reference(&self) -> &Reference {
        self.0.as_reference()
    }
}

fn checked(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

extern "C" {
    fn native_input_event_receiver_sdk_motion_x(event: *const Reference, output: *mut f32) -> *mut c_void;
    fn native_input_event_receiver_sdk_motion_y(event: *const Reference, output: *mut f32) -> *mut c_void;
    fn native_input_event_receiver_sdk_new(
        channel: *const Reference,
        owned_queue: *const c_void,
        callbacks: *const Callbacks,
        source: *const SourceBinding,
        output: *mut SharedReference,
    ) -> *mut c_void;
    fn native_batched_input_event_receiver_sdk_new(
        channel: *const Reference,
        owned_queue: *const c_void,
        choreographer: *const Reference,
        callbacks: *const Callbacks,
        source: *const SourceBinding,
        output: *mut SharedReference,
    ) -> *mut c_void;
    fn native_input_event_receiver_sdk_dispose(receiver: *const Reference) -> *mut c_void;
    fn native_batched_input_event_receiver_sdk_set_enabled(receiver: *const Reference, enabled: bool) -> *mut c_void;
    fn native_input_event_receiver_sdk_finish(
        receiver: *const Reference,
        event: *const Reference,
        handled: bool,
    ) -> *mut c_void;
}

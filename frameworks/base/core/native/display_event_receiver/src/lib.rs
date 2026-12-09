// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Framework DisplayEventReceiver, shared by LocalDisplayAdapter and Choreographer.
//! Uses the supplied queue's original Native Looper, not a Handler task or a new thread.

#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[cfg(not(native_framework_libcore))]
extern crate self as native_display_event_receiver;

use native_handler_runtime::{CallbackFailure, MessageQueue};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{Arc, Weak};

/// Original per-UID override, borrowed only for the duration of the native callback.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FrameRateOverride {
    /// UID, preserving the original Java int bits.
    pub uid: i32,
    /// Frame rate supplied by SurfaceFlinger.
    pub frame_rate_hz: f32,
}
/// Original libgui frame timeline, copied across the narrow C boundary.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameTimeline {
    /// SurfaceFlinger frame timeline identity.
    pub vsync_id: i64,
    /// CPU/GPU completion deadline in the monotonic clock.
    pub deadline: i64,
    /// Expected presentation time in the monotonic clock.
    pub expected_presentation_time: i64,
}
/// Same seven-slot data and preferred-index relationship as Android 14 VsyncEventData.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VsyncEventData {
    /// Interval supplied by SurfaceFlinger for this particular pulse.
    pub frame_interval: i64,
    /// Platform-preferred member of `frame_timelines`.
    pub preferred_frame_timeline_index: u32,
    /// Number of valid members in the fixed-capacity array.
    pub frame_timelines_length: u32,
    /// Ordered frame timelines, including unused capacity slots.
    pub frame_timelines: [FrameTimeline; 7],
}
impl VsyncEventData {
    /// Original preferredFrameTimeline getter; the producer's index is not normalized.
    pub fn preferred_frame_timeline(&self) -> Option<&FrameTimeline> {
        (self.preferred_frame_timeline_index < self.frame_timelines_length
            && self.preferred_frame_timeline_index < self.frame_timelines.len() as u32)
            .then(|| &self.frame_timelines[self.preferred_frame_timeline_index as usize])
    }
}
/// Original DisplayEventReceiver sources, not a client-local scheduling policy.
#[repr(i32)]
#[derive(Clone, Copy, Debug)]
pub enum VsyncSource {
    /// Android app-vsync scheduling source.
    App = 0,
    /// SurfaceFlinger-vsync scheduling source used by WMS animation threads.
    SurfaceFlinger = 1,
}
impl std::fmt::Display for FrameRateOverride {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{{uid={} frameRateHz={}}}", self.uid, native_float_client::to_string(self.frame_rate_hz))
    }
}
/// LocalDisplayAdapter's original DisplayEventListener, invoked on its DisplayThread Looper.
pub trait DisplayEventListener: Send + Sync + 'static {
    /// Default receiver callback is empty; Choreographer overrides it.
    fn on_vsync(&self, _timestamp: i64, _display: i64, _frame: u32,
        _data: &VsyncEventData) -> Result<(), CallbackFailure> { Ok(()) }
    /// Physical display connection/disconnection.
    fn on_hotplug(&self, timestamp: i64, display: i64, connected: bool) -> Result<(), CallbackFailure>;
    /// The actual render period, not a converted refresh rate.
    fn on_mode_changed(&self, timestamp: i64, display: i64, mode: i32, period: i64) -> Result<(), CallbackFailure>;
    /// Original ordered batch; no filtering or deduplication in the framework receiver.
    fn on_frame_rate_overrides(&self, timestamp: i64, display: i64, overrides: &[Arc<FrameRateOverride>]) -> Result<(), CallbackFailure>;
}
type Dispatch = unsafe extern "C" fn(*mut c_void, i32, i64, i64, i32, i64, *const FrameRateOverride, usize) -> *mut c_void;
type VsyncDispatch = unsafe extern "C" fn(*mut c_void, i64, i64, u32, *const VsyncEventData) -> *mut c_void;
extern "C" {
    fn native_display_events_create(queue: *const c_void, context: *mut c_void, dispatch: Dispatch,
        vsync_dispatch: Option<VsyncDispatch>, release: unsafe extern "C" fn(*mut c_void),
        source: i32, registration: i32, status: *mut i32) -> *mut c_void;
    fn native_display_events_release(receiver: *mut c_void);
    fn native_display_events_schedule_vsync(receiver: *mut c_void) -> i32;
    fn native_display_events_latest_vsync(receiver: *mut c_void, output: *mut VsyncEventData) -> i32;
}
struct ReceiverCallbacks { listener: Arc<dyn DisplayEventListener> }
unsafe extern "C" fn dispatch(context: *mut c_void, event: i32, timestamp: i64, display: i64,
    argument: i32, period: i64, values: *const FrameRateOverride, count: usize) -> *mut c_void {
    let Some(callbacks) = (*context.cast::<Weak<ReceiverCallbacks>>()).upgrade() else {
        return std::ptr::null_mut();
    };
    let result = match event {
        1 => callbacks.listener.on_hotplug(timestamp, display, argument != 0),
        2 => callbacks.listener.on_mode_changed(timestamp, display, argument, period),
        3 => {
            let values = if count == 0 { &[] } else { std::slice::from_raw_parts(values, count) };
            let overrides: Vec<_> = values.iter().map(|value| Arc::new(*value)).collect();
            callbacks.listener.on_frame_rate_overrides(timestamp, display, &overrides)
        },
        _ => unreachable!("paired Native display event"),
    };
    match result { Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle() }
}
unsafe extern "C" fn release(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Weak<ReceiverCallbacks>>()));
}
unsafe extern "C" fn dispatch_vsync(context: *mut c_void, timestamp: i64, display: i64,
    frame: u32, data: *const VsyncEventData) -> *mut c_void {
    let Some(callbacks) = (*context.cast::<Weak<ReceiverCallbacks>>()).upgrade() else {
        return std::ptr::null_mut();
    };
    match callbacks.listener.on_vsync(timestamp, display, frame, &*data) {
        Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle(),
    }
}

/// The native peer holds only a weak callback, as with the original Java receiver.
/// An in-flight libutils callback retains its peer and upgrades the callback before dispatch.
pub struct DisplayEventReceiver {
    native: Option<NonNull<c_void>>,
    _callbacks: Arc<ReceiverCallbacks>,
}
// Native registration/disposal use libutils synchronization. Callbacks require Send+Sync.
// Only exclusive Rust access can dispose the retained creation reference.
unsafe impl Send for DisplayEventReceiver {}
unsafe impl Sync for DisplayEventReceiver {}
impl DisplayEventReceiver {
    /// APP-source subscription on the supplied queue. The adapter supplies its original flags
    /// (mode-change | frame-override = 3); the Framework does not choose server policy.
    /// Does not request vsync or expose unrelated Choreographer/UI operations.
    pub fn new(queue: &MessageQueue, listener: Arc<dyn DisplayEventListener>, event_registration: i32) -> Result<Self, i32> {
        Self::create(queue, listener, VsyncSource::App, event_registration, false)
    }
    /// Choreographer's zero-registration receiver, on its original APP or SF vsync source.
    pub fn new_vsync(queue: &MessageQueue, listener: Arc<dyn DisplayEventListener>, source: VsyncSource) -> Result<Self, i32> {
        Self::create(queue, listener, source, 0, true)
    }
    fn create(queue: &MessageQueue, listener: Arc<dyn DisplayEventListener>, source: VsyncSource,
        event_registration: i32, receives_vsync: bool) -> Result<Self, i32> {
        let callbacks = Arc::new(ReceiverCallbacks { listener });
        let context = Box::into_raw(Box::new(Arc::downgrade(&callbacks))).cast();
        let mut status = 0;
        let native = unsafe { native_display_events_create(queue.clone().into_owned_native_handle(),
            context, dispatch, receives_vsync.then_some(dispatch_vsync), release,
            source as i32, event_registration, &mut status) };
        match NonNull::new(native) {
            Some(native) => Ok(Self { native: Some(native), _callbacks: callbacks }),
            None => Err(status),
        }
    }
    /// Original one-shot request to SurfaceFlinger through DisplayEventDispatcher.
    pub fn schedule_vsync(&self) -> Result<(), i32> {
        let Some(native) = self.native else { return Ok(()); };
        match unsafe { native_display_events_schedule_vsync(native.as_ptr()) } {
            0 => Ok(()), status => Err(status),
        }
    }
    /// The separate SurfaceFlinger query used when Choreographer resynchronizes a late frame.
    pub fn latest_vsync_event_data(&self) -> Result<VsyncEventData, i32> {
        let Some(native) = self.native else { return Err(-19); };
        let mut data = VsyncEventData::default();
        match unsafe { native_display_events_latest_vsync(native.as_ptr(), &mut data) } {
            0 => Ok(data), status => Err(status),
        }
    }
    /// Idempotent dispose; does not delete the supplied shared queue or its thread.
    pub fn dispose(&mut self) {
        if let Some(native) = self.native.take() { unsafe { native_display_events_release(native.as_ptr()) }; }
    }
}
impl Drop for DisplayEventReceiver {
    fn drop(&mut self) { self.dispose(); }
}

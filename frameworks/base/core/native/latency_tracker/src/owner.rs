// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original process-static LatencyTracker holder.
#[cfg(native_framework_libcore)]
use crate::{native_event_log_client, native_trace_client};

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod abi;
use abi::{Property, View};
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use native_handler_runtime::CallbackFailure;
use native_handler_runtime::{CallbackToken, Handler, HandlerError, MessageOptions, TypedEventDispatcher};

const ACTION_NAMES: [&str; 23] = [
    "ACTION_EXPAND_PANEL",
    "ACTION_TOGGLE_RECENTS",
    "ACTION_FINGERPRINT_WAKE_AND_UNLOCK",
    "ACTION_CHECK_CREDENTIAL",
    "ACTION_CHECK_CREDENTIAL_UNLOCKED",
    "ACTION_TURN_ON_SCREEN",
    "ACTION_ROTATE_SCREEN",
    "ACTION_FACE_WAKE_AND_UNLOCK",
    "ACTION_START_RECENTS_ANIMATION",
    "ACTION_ROTATE_SCREEN_CAMERA_CHECK",
    "ACTION_ROTATE_SCREEN_SENSOR",
    "ACTION_LOCKSCREEN_UNLOCK",
    "ACTION_USER_SWITCH",
    "ACTION_SWITCH_DISPLAY_UNFOLD",
    "ACTION_UDFPS_ILLUMINATE",
    "ACTION_SHOW_BACK_ARROW",
    "ACTION_LOAD_SHARE_SHEET",
    "ACTION_SHOW_SELECTION_TOOLBAR",
    "ACTION_FOLD_TO_AOD",
    "ACTION_SHOW_VOICE_INTERACTION",
    "ACTION_REQUEST_IME_SHOWN",
    "ACTION_REQUEST_IME_HIDDEN",
    "ACTION_SMARTSPACE_DOORBELL",
];

#[allow(dead_code)]
struct ActionProperties {
    action: i32,
    enabled: bool,
    sampling_interval: i32,
    trace_threshold: i32,
}

#[allow(dead_code)] // Sessions and properties gain live action consumers after construction.
struct Fields {
    enabled: bool,
    // Java SparseArray slots remain absent until the asynchronous initial DeviceConfig read.
    actions: Vec<ActionProperties>,
    sessions: Vec<Option<Session>>,
}

// The original Session owns its trace name, start time and timeout Runnable.
// No Application/image backedge: the same process-static tracker owns the state.
#[derive(Clone)]
struct Session {
    trace_name: Arc<[u16]>,
    timeout: CallbackToken,
    start_rtc: i64,
}
struct TimeoutEvent { action: i32, trace_name: Arc<[u16]> }
struct TimeoutDispatcher(LatencyTrackerReference);
impl TypedEventDispatcher<TimeoutEvent> for TimeoutDispatcher {
    fn dispatch(&self, event: TimeoutEvent) { let _ = self.try_dispatch(event); }
    fn try_dispatch(&self, event: TimeoutEvent) -> Result<(), CallbackFailure> {
        native_trace_client::instant_for_track_utf16(1 << 12,
            Some(&event.trace_name), Some(&"timeout".to_utf16_vec()));
        self.0.on_action_cancel(event.action)
    }
}
fn background_handler() -> Result<Handler, CallbackFailure> {
    crate::native_background_thread::BackgroundThread::process_shared()
        .map(|thread| thread.handler()).map_err(native_handler_runtime::callback_failure_from_io)
}
impl Session {
    fn stop(&self, cancel: bool) -> Result<(), CallbackFailure> {
        if cancel { native_trace_client::instant_for_track_utf16(1 << 12,
            Some(&self.trace_name), Some(&"cancel".to_utf16_vec())); }
        native_trace_client::async_trace_for_track_end_utf16(1 << 12, Some(&self.trace_name), 0);
        background_handler()?.remove_callbacks(self.timeout, None);
        Ok(())
    }
}

struct LatencyTracker {
    monitor: Monitor,
    fields: Mutex<Fields>,
    default_enabled: bool,
}

enum Holder {
    Uninitialized,
    Initializing(Box<LatencyTracker>),
    Ready(Box<LatencyTracker>),
    Failed(Box<LatencyTracker>),
}
static HOLDER: Mutex<Holder> = Mutex::new(Holder::Uninitialized);
// Java's class-initialization monitor blocks other threads but permits the initializing
// thread to reenter and read the already-assigned sLatencyTracker field.
static INITIALIZATION_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);

fn property<'a>(values: &'a [(&str, Option<&str>)], name: &str) -> Option<&'a str> {
    values
        .iter()
        .find(|(key, _)| *key == name)
        .and_then(|(_, value)| *value)
}

fn integer(values: &[(&str, Option<&str>)], name: &str, fallback: i32) -> i32 {
    let Some(raw) = property(values, name) else { return fallback; };
    match native_decimal_parse::i32_from_utf16(&raw.to_utf16_vec()) {
        Some(value) => value,
        None => {
            crate::native_log_output::error(
                crate::native_log_output::MAIN,
                "DeviceConfig",
                &format!("Parsing int failed for {name}"),
            );
            fallback
        }
    }
}

fn boolean(values: &[(&str, Option<&str>)], name: &str, fallback: bool) -> bool {
    property(values, name).map_or(fallback, |value| value.eq_ignore_ascii_case("true"))
}

impl LatencyTracker {
    fn new(default_enabled: bool) -> Self {
        Self {
            monitor: Monitor::new(),
            fields: Mutex::new(Fields {
                enabled: default_enabled,
                actions: Vec::new(),
                sessions: (0..ACTION_NAMES.len()).map(|_| None).collect(),
            }),
            default_enabled,
        }
    }

    fn update_properties(&self, properties: &[Property]) {
        // `updateProperties` holds the same original reentrant mLock through all defaults,
        // parse-error logging and the final state assignment. The Rust data lock never spans
        // a logger or callback that could reenter LatencyTracker.
        let _monitor = self.monitor.enter();
        let values = properties
            .iter()
            .map(|entry| {
                // SAFETY: the caller retains the borrowed key/value strings until this call ends.
                unsafe {
                    (
                        entry.key.text(),
                        entry.has_value.then(|| entry.value.text()),
                    )
                }
            })
            .collect::<Vec<_>>();
        let sampling_interval = integer(&values, "sampling_interval", 5);
        let enabled = boolean(&values, "enabled", self.default_enabled);
        let mut actions = Vec::with_capacity(ACTION_NAMES.len());
        for (action, name) in ACTION_NAMES.iter().enumerate() {
            let key = name.to_ascii_lowercase(); // Locale.ROOT over these ASCII action names.
            let legacy_threshold = integer(&values, &key, -1);
            actions.push(ActionProperties {
                action: action as i32,
                enabled: boolean(&values, &format!("{key}_enable"), enabled),
                sampling_interval: integer(
                    &values,
                    &format!("{key}_sample_interval"),
                    sampling_interval,
                ),
                trace_threshold: integer(
                    &values,
                    &format!("{key}_trace_threshold"),
                    legacy_threshold,
                ),
            });
        }
        let mut fields = self
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.enabled = enabled;
        fields.actions = actions;
        // Production onDeviceConfigPropertiesUpdated is empty (DEBUG=false). Test subclasses
        // do not share this process singleton and are outside this reached constructor call.
    }
}

/// Same process-static allocation used by the existing get/update ABI. The owner retains its
/// Box in every Holder state for process life; this reference creates no second holder/cache.
#[derive(Clone, Copy)]
pub struct LatencyTrackerReference(&'static LatencyTracker);
impl LatencyTrackerReference {
    /// Apply the original listener's Properties to the same mLock/action map, not a client copy.
    pub fn update_properties(&self, properties: &native_device_config_values::NativeDeviceConfigProperties) {
        let entries = properties.properties.iter().map(|(key, value)| Property {
            key: View::of(key), value: View::of(value.as_deref().unwrap_or("")),
            has_value: value.is_some(),
        }).collect::<Vec<_>>();
        self.0.update_properties(&entries);
    }
    /// Same enabled/duplicate gates, trace begin and android.bg timeout before publication.
    pub fn on_action_start(&self, action: i32, tag: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let _lock = self.0.monitor.enter();
        {
            let fields = self.0.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.actions.iter().find(|entry| entry.action == action)
                .map_or(false, |entry| entry.enabled) { return Ok(()); }
            if fields.sessions[action as usize].is_some() { return Ok(()); }
        }
        let mut name = format!("L<{}", ACTION_NAMES[action as usize]).to_utf16_vec();
        if let Some(tag) = tag.filter(|tag| !tag.is_empty()) {
            name.extend("::".encode_utf16()); name.extend_from_slice(tag);
        }
        name.push('>' as u16);
        let name: Arc<[u16]> = name.into();
        let start_rtc = native_handler_runtime::elapsed_realtime_millis() as i64;
        native_trace_client::async_trace_for_track_begin_utf16(1 << 12, Some(&name), Some(&name), 0);
        let timeout = CallbackToken::new();
        let event = TimeoutEvent { action, trace_name: name.clone() };
        match background_handler()?.typed(Arc::new(TimeoutDispatcher(*self))).send_delayed(
            event, 15_000, MessageOptions { callback_token: Some(timeout), ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => (),
            Err(HandlerError::CallbackFailed(error)) => return Err(error),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        self.0.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .sessions[action as usize] = Some(Session { trace_name: name, start_rtc, timeout });
        Ok(())
    }
    /// Cancel ignores the configured enabled bit, then removes the original timeout.
    pub fn on_action_cancel(&self, action: i32) -> Result<(), CallbackFailure> {
        let _lock = self.0.monitor.enter();
        let session = self.0.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .sessions.get(action as usize).and_then(Clone::clone);
        let Some(session) = session else { return Ok(()); };
        session.stop(true)?;
        let retired = self.0.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .sessions[action as usize].take();
        drop(retired);
        Ok(())
    }
    /// End rechecks the configured enabled bit before consuming the same Session.
    pub fn on_action_end(&self, action: i32) -> Result<(), CallbackFailure> {
        let _lock = self.0.monitor.enter();
        let session = {
            let fields = self.0.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.actions.iter().find(|entry| entry.action == action)
                .map_or(false, |entry| entry.enabled) { return Ok(()); }
            fields.sessions[action as usize].clone()
        };
        let Some(session) = session else { return Ok(()); };
        let end_rtc = native_handler_runtime::elapsed_realtime_millis() as i64;
        session.stop(false)?;
        let retired = self.0.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .sessions[action as usize].take();
        drop(retired);
        self.log_action(action, end_rtc.wrapping_sub(session.start_rtc) as i32)
    }
    fn log_action(&self, action: i32, duration: i32) -> Result<(), CallbackFailure> {
        let (sample, threshold) = {
            let _lock = self.0.monitor.enter();
            let fields = self.0.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(properties) = fields.actions.iter().find(|entry| entry.action == action)
                .filter(|entry| entry.enabled) else { return Ok(()); };
            let (interval, threshold) = (properties.sampling_interval, properties.trace_threshold);
            drop(fields);
            (native_core_oj::native_thread_local_random::current().next_int_bound(interval)? == 0, threshold)
        };
        use native_event_log_client::EventItem;
        let _ = native_event_log_client::write_event_array(36070,
            Some(&[EventItem::Int32(action), EventItem::Int32(duration)]));
        if threshold > 0 && duration >= threshold {
            crate::native_internal_util_primitives::perfetto_trigger::trigger(&format!(
                "com.android.telemetry.latency-tracker-{}", ACTION_NAMES[action as usize]));
        }
        if sample { crate::native_framework_stats_log_activity::ui_action_latency_reported(action + 1, duration); }
        Ok(())
    }

}

/// Typed Framework access to the existing holder. The original callback adapter is internal
/// to this owner; no new C ABI, initialization authority, or client-side tracker is created.
pub fn get_with_initializer(default_enabled: bool,
    initialize: impl FnOnce(LatencyTrackerReference) -> Result<(), CallbackFailure>)
    -> Result<LatencyTrackerReference, CallbackFailure> {
    get_inner(default_enabled, initialize).map_err(|error| match error {
        InitializationFailure::Original(error) => error,
        InitializationFailure::PreviouslyFailed => CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "LatencyTracker static holder initialization previously failed")),
    })
}

enum InitializationFailure {
    Original(CallbackFailure),
    PreviouslyFailed,
}

fn get_inner(default_enabled: bool,
    initialize: impl FnOnce(LatencyTrackerReference) -> Result<(), CallbackFailure>)
    -> Result<LatencyTrackerReference, InitializationFailure> {
    let _class_init = INITIALIZATION_MONITOR.enter();
    let tracker = {
        let mut holder = HOLDER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*holder {
            Holder::Ready(tracker) | Holder::Initializing(tracker) => {
                // Every Holder variant retains this same Box for process life.
                return Ok(LatencyTrackerReference(unsafe { &*(&**tracker as *const LatencyTracker) }));
            }
            Holder::Failed(_tracker) => {
                return Err(InitializationFailure::PreviouslyFailed);
            }
            Holder::Uninitialized => {
                let tracker = Box::new(LatencyTracker::new(default_enabled));
                let pointer = &*tracker as *const LatencyTracker;
                *holder = Holder::Initializing(tracker);
                LatencyTrackerReference(unsafe { &*pointer })
            }
        }
    };
    // Do not hold the non-reentrant Rust data lock through currentApplication's permission
    // query, BackgroundThread creation or Handler.post. Same-thread reentry sees the same
    // instance in Initializing; another thread waits on the Java-equivalent monitor above.
    let result = initialize(tracker);
    let mut holder = HOLDER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Holder::Initializing(tracker) = std::mem::replace(&mut *holder, Holder::Uninitialized)
    else { unreachable!("LatencyTracker class initialization ownership") };
    match result {
        Ok(()) => {
            let reference = LatencyTrackerReference(unsafe { &*(&*tracker as *const LatencyTracker) });
            *holder = Holder::Ready(tracker);
            Ok(reference)
        }
        Err(error) => {
            // Retain the assigned object if a reentrant caller obtained it before initialization
            // failed, but mark the class holder permanently failed for subsequent accesses.
            *holder = Holder::Failed(tracker);
            Err(InitializationFailure::Original(error))
        }
    }
}

/// Existing C holder access delegates to the same owner implementation as platform Rust.
/// # Safety
/// `status`/`failure` are writable; `context` stays live throughout `initialize`, which
/// returns null or exactly one failure allocated by the existing Handler SDK contract.
pub(crate) unsafe fn native_latency_tracker_get(
    default_enabled: bool,
    initialize: unsafe extern "C" fn(*const c_void, *const c_void) -> *mut c_void,
    context: *const c_void,
    status: *mut i32,
    failure: *mut *mut c_void,
) -> *const c_void {
    match get_inner(default_enabled, |tracker| {
        let error = initialize(context, (tracker.0 as *const LatencyTracker).cast());
        if error.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(error)) }
    }) {
        Ok(tracker) => {
            status.write(0);
            failure.write(std::ptr::null_mut());
            (tracker.0 as *const LatencyTracker).cast()
        }
        Err(InitializationFailure::Original(error)) => {
            status.write(1);
            failure.write(error.into_owned_handle());
            std::ptr::null()
        }
        Err(InitializationFailure::PreviouslyFailed) => {
            status.write(2);
            failure.write(std::ptr::null_mut());
            std::ptr::null()
        }
    }
}

/// Applies exactly one DeviceConfig.Properties snapshot to the shared tracker.
///
/// # Safety
/// `tracker` is the process-static owner and `properties` is a live array of borrowed UTF-8
/// views for the duration of this call.
pub(crate) unsafe fn native_latency_tracker_update(
    tracker: *const c_void,
    namespace: View,
    properties: *const Property,
    length: usize,
) -> bool {
    if namespace.text() != "latency_tracker" {
        return false;
    }
    (*tracker.cast::<LatencyTracker>())
        .update_properties(std::slice::from_raw_parts(properties, length));
    true
}

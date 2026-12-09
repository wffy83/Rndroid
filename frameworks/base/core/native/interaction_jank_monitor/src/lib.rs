// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/jank/InteractionJankMonitor.java
// Copyright (C) 2020 The Android Open Source Project

//! Process-shared InteractionJankMonitor and its original per-CUJ frame tracking.
#[cfg(native_framework_libcore)]
use crate::native_event_log_client;
#[cfg(native_framework_libcore)]
use crate::native_system_clock_client;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod display_resolution;
mod frame_tracker;
mod sdk_owner;
use display_resolution::DisplayResolutionTracker;
use frame_tracker::{FrameTracker, Target, CANCEL_NORMAL, CANCEL_TIMEOUT, END_NORMAL};
use native_device_config_read::{ApplicationDeviceConfig, DeviceConfigPropertiesExt,
    NativeDeviceConfigProperties};
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError,
    HandlerExecutor, MessageOptions, TypedEventDispatcher};
use crate::native_handler_runtime::HandlerThread;
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard, atomic::{AtomicBool, AtomicI32, Ordering}},
    time::{SystemTime, UNIX_EPOCH}};

const TAG: &str = "InteractionJankMonitor";
const NAMESPACE: &str = "interaction_jank_monitor";
const READ_CONFIG: &str = "android.permission.READ_DEVICE_CONFIG";
enum Instance {
    Uninitialized,
    Constructing,
    Complete(Result<Arc<InteractionJankMonitor>, CallbackFailure>),
}
static INSTANCE: Lazy<(Monitor, Mutex<Instance>)> =
    Lazy::new(|| (Monitor::new(), Mutex::new(Instance::Uninitialized)));

struct Fields {
    running: BTreeMap<i32, Arc<FrameTracker>>,
    timeouts: BTreeMap<i32, CallbackToken>,
}
/// The one original process-static monitor. Configuration and running sessions remain here.
pub struct InteractionJankMonitor {
    _worker: HandlerThread,
    handler: Handler,
    display_resolution: Arc<DisplayResolutionTracker>,
    lock: Monitor,
    fields: Mutex<Fields>,
    default_enabled: bool,
    enabled: AtomicBool,
    sampling_interval: AtomicI32,
    missed_frames: AtomicI32,
    frame_time_millis: AtomicI32,
}

/// Original InstanceHolder access: construct its actual worker and display listener before
/// currentApplication's permission check, and publish only after the constructor returns.
pub fn get_instance() -> Result<Arc<InteractionJankMonitor>, CallbackFailure> {
    let _initialization = INSTANCE.0.enter();
    {
        let mut instance = INSTANCE.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*instance {
            Instance::Complete(result) => return result.clone(),
            // A recursive constructor callback still observes the original unassigned
            // InstanceHolder.INSTANCE, not a second Worker or an early ready object.
            Instance::Constructing => return Err(native_throwable_sdk::null_pointer_message(None)),
            Instance::Uninitialized => *instance = Instance::Constructing,
        }
    }
    let result = construct();
    *INSTANCE.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
        Instance::Complete(result.clone());
    result
}
fn construct() -> Result<Arc<InteractionJankMonitor>, CallbackFailure> {
    let default_enabled = crate::native_build_time_owner::is_debuggable()?;
    let worker = HandlerThread::construct(format!("{TAG}-Worker"), 0)
        .map_err(native_handler_runtime::callback_failure_from_io)?;
    worker.start_constructed().map_err(native_handler_runtime::callback_failure_from_io)?;
    let handler = worker.thread_handler()?;
    let display_resolution = DisplayResolutionTracker::new(Some(&handler))?;
    let instance = Arc::new(InteractionJankMonitor {
        _worker: worker, handler, display_resolution, lock: Monitor::new(),
        fields: Mutex::new(Fields { running: BTreeMap::new(), timeouts: BTreeMap::new() }),
        default_enabled, enabled: AtomicBool::new(default_enabled),
        sampling_interval: AtomicI32::new(1), missed_frames: AtomicI32::new(3),
        frame_time_millis: AtomicI32::new(64),
    });
    instance.start_listening()?;
    Ok(instance)
}

/// Original Configuration.Builder.withSurface inputs. This owns the same nullable
/// Context and SurfaceControl through build/dispatch, not a copied display/package fact.
pub struct SurfaceConfigurationBuilder {
    /// Original CUJ integer.
    pub cuj: i32,
    /// Original explicitly supplied Context; there is no view fallback on this path.
    pub context: Option<Arc<dyn crate::native_view::ViewContext>>,
    /// Original supplied SurfaceControl wrapper.
    pub surface: Option<Arc<crate::native_surface_control_client::SurfaceControl>>,
    /// Original setTag result, in UTF-16 without lossy conversion.
    pub tag: Vec<u16>,
}

impl InteractionJankMonitor {
    fn start_listening(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let current = crate::native_activity_thread_package_manager::current_application_lease()
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        let object = current.application_object();
        let application = crate::native_application_activity_facet::activity_application_from_owner(object.owner())?;
        let context = native_context_sdk::Context::from_borrowed(&application.context_reference()?);
        if context.check_calling_or_self_permission(READ_CONFIG)
            .map_err(native_context_sdk::Error::into_callback_failure)? != 0 {
            return Ok(());
        }
        // The actual Application owns its resolver. Neither the Root Context nor a new
        // SystemServerDeviceConfig connection is substituted for this static DeviceConfig call.
        let config = ApplicationDeviceConfig::new(application.application_reference(),
            context.registration_user_id());
        let owner = self.clone();
        let executor = HandlerExecutor::with_original_class_name(&self.handler, "android.os.Handler");
        let listener_executor = executor.clone();
        post_result(executor.execute_fallible(move || {
            let result = (|| {
                let properties = config.read_properties(NAMESPACE, &[])
                    .map_err(|error| error.into_callback_failure())?;
                owner.update_properties(&properties)?;
                let listener_owner = owner.clone();
                let listener: Arc<native_device_config_read::HandlerListener> =
                    Arc::new(move |properties| listener_owner.update_properties(&properties));
                let target_sdk = current.application_info_target_sdk()?
                    .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
                config.register_executor_namespace_listener(NAMESPACE, target_sdk,
                    listener_executor, listener)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                Ok(())
            })();
            match result {
                Err(error) if native_throwable_sdk::has_catch_membership(&error,
                    native_throwable_sdk::CatchMembership::Security) => {
                    // This catch logs fresh permission/package values on the Worker, not
                    // values frozen before posting. Its own getter errors still escape.
                    let granted = context.check_calling_or_self_permission(READ_CONFIG)
                        .map_err(native_context_sdk::Error::into_callback_failure)?;
                    crate::native_log_output::debug(crate::native_log_output::MAIN, TAG,
                        &format!("Can't get properties: READ_DEVICE_CONFIG granted={granted}, package={}",
                            context.package_name()));
                    Ok(())
                }
                result => result,
            }
        }))
    }
    fn update_properties(&self, properties: &NativeDeviceConfigProperties)
        -> Result<(), CallbackFailure> {
        self.sampling_interval.store(properties.get_int("sampling_interval", 1), Ordering::Relaxed);
        self.missed_frames.store(properties.get_int("trace_threshold_missed_frames", 3), Ordering::Relaxed);
        self.frame_time_millis.store(properties.get_int("trace_threshold_frame_time_millis", 64), Ordering::Relaxed);
        if self.default_enabled && properties.get_boolean("debug_overlay_enabled", false) {
            // The actual optional overlay producer is not implemented. Do not turn its
            // positive DeviceConfig branch into a no-op or commit mEnabled past it.
            return Err(pending("InteractionMonitorDebugOverlay positive construction"));
        }
        self.enabled.store(properties.get_boolean("enabled", self.default_enabled), Ordering::SeqCst);
        Ok(())
    }
    fn post_event(&self, event: i32, cuj: i32, tag: Option<Vec<u16>>)
        -> Result<(), CallbackFailure> {
        // Instant.now and both SystemClock reads precede Handler.post on the caller.
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let (seconds, nano) = match now {
            Ok(now) => (now.as_secs().min(i64::MAX as u64) as i64, i64::from(now.subsec_nanos())),
            Err(before) => {
                let before = before.duration();
                let secs = before.as_secs().min(i64::MAX as u64) as i64;
                if before.subsec_nanos() == 0 { (-secs, 0) }
                else { (secs.wrapping_neg().wrapping_sub(1),
                    1_000_000_000 - i64::from(before.subsec_nanos())) }
            }
        };
        let unix = seconds.saturating_mul(1_000_000_000).wrapping_add(nano);
        let elapsed = native_system_clock_client::elapsed_realtime_nanos();
        let uptime = native_system_clock_client::uptime_nanos();
        post_result(HandlerExecutor::with_original_class_name(&self.handler,
            "android.os.Handler").execute_fallible(move || {
            use native_event_log_client::{EventItem, write_event_array};
            let mut items = vec![EventItem::Int32(cuj), EventItem::Int64(unix),
                EventItem::Int64(elapsed), EventItem::Int64(uptime)];
            if event == 37001 { items.push(tag.as_deref().map_or(EventItem::Null, EventItem::StringUtf16)); }
            write_event_array(event, Some(&items));
            Ok(())
        }))
    }
    fn tracker(&self, cuj: i32) -> Option<Arc<FrameTracker>> {
        let _original = self.lock.enter();
        lock(&self.fields).running.get(&cuj).cloned()
    }

    fn matching_tracker(fields: &Fields, tracker: &FrameTracker) -> bool {
        fields.running.get(&tracker.cuj()).is_some_and(|candidate| {
            std::ptr::eq(candidate.as_ref(), tracker)
        })
    }

    fn remove_timeout(&self, tracker: &FrameTracker) -> bool {
        let timeout = {
            let _original = self.lock.enter();
            let mut fields = lock(&self.fields);
            if !Self::matching_tracker(&fields, tracker) { return false; }
            fields.timeouts.remove(&tracker.cuj())
        };
        if let Some(token) = timeout {
            tracker.handler().remove_callbacks(token, None);
        }
        true
    }

    pub(in crate::native_interaction_jank_monitor) fn retire(&self, tracker: &FrameTracker) {
        let (retired, timeout) = {
            let _original = self.lock.enter();
            let mut fields = lock(&self.fields);
            if !Self::matching_tracker(&fields, tracker) { return; }
            (fields.running.remove(&tracker.cuj()), fields.timeouts.remove(&tracker.cuj()))
        };
        if let Some(timeout) = timeout {
            tracker.handler().remove_callbacks(timeout, None);
        }
        drop(retired);
    }

    fn finish_internal(&self, tracker: &Arc<FrameTracker>, reason: i32) -> Result<bool, CallbackFailure> {
        if !self.remove_timeout(tracker) { return Ok(false); }
        let finished = if reason == END_NORMAL {
            tracker.end(reason)
        } else {
            tracker.cancel(reason)
        };
        if !matches!(&finished, Ok(false)) { self.retire(tracker); }
        finished.map(|_| true)
    }

    /// Original cancel(cuj) posts its request even if monitoring has already stopped.
    pub fn cancel(self: &Arc<Self>, cuj: i32) -> Result<bool, CallbackFailure> {
        self.post_event(37003, cuj, None)?;
        self.finish(cuj, CANCEL_NORMAL)
    }

    /// Ends this CUJ on its original Handler and drains its final frame callbacks.
    pub fn end(self: &Arc<Self>, cuj: i32) -> Result<bool, CallbackFailure> {
        self.post_event(37002, cuj, None)?;
        self.finish(cuj, END_NORMAL)
    }

    fn finish(self: &Arc<Self>, cuj: i32, reason: i32) -> Result<bool, CallbackFailure> {
        let Some(tracker) = self.tracker(cuj) else { return Ok(false); };
        let owner = self.clone();
        let handler = tracker.handler();
        let output = Arc::new(AtomicBool::new(false));
        let result = output.clone();
        let posted = handler.run_with_scissors(move || {
            result.store(owner.finish_internal(&tracker, reason)?, Ordering::SeqCst);
            Ok(())
        }, 500).map_err(handler_failure);
        if !configuration_result(posted)? {
            return Ok(false);
        }
        Ok(output.load(Ordering::SeqCst))
    }

    /// Same original Configuration.Builder.withSurface validation and handler.
    pub fn begin(self: &Arc<Self>, builder: SurfaceConfigurationBuilder)
        -> Result<bool, CallbackFailure> {
        configuration_result((|| {
            let mut message = String::new();
            if builder.context.is_none() {
                message.push_str("Must pass in a context if only instrument surface; ");
            }
            if builder.surface.as_ref().map_or(true, |surface| !surface.is_valid()) {
                message.push_str("Must pass in a valid surface control if only instrument surface; ");
            }
            if !message.is_empty() {
                return Err(native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec())));
            }
            let context = builder.context.expect("validated Context");
            let surface = builder.surface.expect("validated SurfaceControl");
            let handler = context.main_thread_handler()?;
            self.begin_on_handler(builder.cuj, builder.tag, handler, move || {
                Ok(Some((display_id(context.as_ref())?, Target::Surface(surface))))
            })
        })())
    }

    /// Same original Configuration.Builder.withView as the Recents wrapper.
    pub fn begin_view(self: &Arc<Self>, view: crate::native_view::ViewReference, cuj: i32)
        -> Result<bool, CallbackFailure> {
        configuration_result((|| {
            if view_target(&view)?.is_none() {
                return Err(native_throwable_sdk::illegal_argument_message(Some(
                    &"FrameTracker requires an attached View with a renderer".to_utf16_vec())));
            }
            let handler = view.view().handler()?;
            self.begin_on_handler(cuj, Vec::new(), handler, move || {
                let Some(target) = view_target(&view)? else { return Ok(None); };
                let context = view.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                Ok(Some((display_id(context.as_ref())?, target)))
            })
        })())
    }

    fn begin_on_handler(self: &Arc<Self>, cuj: i32, tag: Vec<u16>, handler: Option<Handler>,
        prepare: impl FnOnce() -> Result<Option<(i32, Target)>, CallbackFailure> + Send + 'static)
        -> Result<bool, CallbackFailure> {
        self.post_event(37001, cuj, Some(tag.clone()))?;
        let handler = handler.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let tracker_handler = handler.clone();
        let owner = self.clone();
        let output = Arc::new(AtomicBool::new(false));
        let result = output.clone();
        let success = handler.run_with_scissors(move || {
            let selected = owner.begin_internal(cuj, &tag, tracker_handler, prepare)?;
            result.store(selected, Ordering::SeqCst);
            Ok(())
        }, 500).map_err(handler_failure)?;
        if !success {
            crate::native_log_output::debug(crate::native_log_output::MAIN, TAG, &format!("begin timed out, CUJ={cuj}"));
            return Ok(false);
        }
        Ok(output.load(Ordering::SeqCst))
    }

    fn begin_internal(self: &Arc<Self>, cuj: i32, tag: &[u16], handler: Handler,
        prepare: impl FnOnce() -> Result<Option<(i32, Target)>, CallbackFailure>)
        -> Result<bool, CallbackFailure> {
        let interval = self.sampling_interval.load(Ordering::Relaxed);
        let sample = native_core_oj::native_thread_local_random::current().next_int();
        if interval == 0 {
            return Err(native_throwable_sdk::arithmetic_message(Some(&"/ by zero".to_utf16_vec())));
        }
        if !self.enabled.load(Ordering::SeqCst) || sample.wrapping_rem(interval) != 0
            || self.tracker(cuj).is_some() {
            return Ok(false);
        }
        let Some((display, target)) = prepare()? else { return Ok(false); };
        let tracker = FrameTracker::new(Arc::downgrade(self), cuj, tag, display, target, handler, [
            self.missed_frames.load(Ordering::Relaxed), self.frame_time_millis.load(Ordering::Relaxed),
        ])?;
        let timeout = CallbackToken::new();
        {
            let _original = self.lock.enter();
            let mut fields = lock(&self.fields);
            if fields.running.contains_key(&cuj) { return Ok(false); }
            fields.running.insert(cuj, tracker.clone());
            fields.timeouts.insert(cuj, timeout);
        }
        let initialized = (|| {
            tracker.begin()?;
            let owner = Arc::downgrade(self);
            let target = Arc::downgrade(&tracker);
            post_action(&tracker.handler(), Some(timeout), 2000, move || {
                if let (Some(owner), Some(tracker)) = (owner.upgrade(), target.upgrade()) {
                    owner.finish_internal(&tracker, CANCEL_TIMEOUT)?;
                }
                Ok(())
            })
        })();
        if let Err(error) = initialized {
            let _ = tracker.cancel(CANCEL_NORMAL);
            self.retire(&tracker);
            return Err(error);
        }
        Ok(true)
    }

    pub(in crate::native_interaction_jank_monitor) fn trigger(&self, cuj: i32) -> Result<(), CallbackFailure> {
        post_result(HandlerExecutor::new(&self.handler).execute(move || {
            crate::native_internal_util_primitives::perfetto_trigger::trigger(
                &format!("com.android.telemetry.interaction-jank-monitor-{cuj}"));
        }))
    }

    pub(in crate::native_interaction_jank_monitor) fn display_resolution(&self, display_id: i32) -> i32 {
        self.display_resolution.get_resolution(display_id)
    }
}

fn view_target(view: &crate::native_view::ViewReference) -> Result<Option<Target>, CallbackFailure> {
    let Some(root) = view.view().get_view_root_impl()? else { return Ok(None); };
    let Some(renderer) = root.frame_metrics_renderer() else { return Ok(None); };
    let renderer = crate::native_threaded_renderer::ThreadedRenderer::from_reference(&renderer);
    Ok(Some(Target::View { root, renderer }))
}

fn display_id(context: &dyn crate::native_view::ViewContext) -> Result<i32, CallbackFailure> {
    Ok(context.display_no_verify()?.map_or(0, |display| display.id()))
}

fn configuration_result(result: Result<bool, CallbackFailure>) -> Result<bool, CallbackFailure> {
    match result {
        Err(error) if native_throwable_sdk::has_catch_membership(
            &error, native_throwable_sdk::CatchMembership::IllegalArgument) => {
            log_exception("FrameTracker request failed", &error)?;
            Ok(false)
        }
        result => result,
    }
}

type Action = Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>;

struct ActionDispatcher;
impl TypedEventDispatcher<Action> for ActionDispatcher {
    fn dispatch(&self, action: Action) {
        self.try_dispatch(action).expect("FrameTracker callback failure");
    }

    fn try_dispatch(&self, action: Action) -> Result<(), CallbackFailure> { action() }
}

pub(in crate::native_interaction_jank_monitor) fn post_action(handler: &Handler, token: Option<CallbackToken>, delay: u64,
    action: impl FnOnce() -> Result<(), CallbackFailure> + Send + 'static)
    -> Result<(), CallbackFailure> {
    handler.typed(Arc::new(ActionDispatcher)).send_delayed(Box::new(action), delay, MessageOptions {
        callback_token: token, ..MessageOptions::default()
    }).map_err(handler_failure)
}

pub(in crate::native_interaction_jank_monitor) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn log_exception(message: &str, error: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::borrowed_readout(error)
        .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 3,
        &TAG.to_utf16_vec(), &message.to_utf16_vec(), readout) }
        .map(|_| ()).map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
}
fn post_result(result: Result<(), HandlerError>) -> Result<(), CallbackFailure> {
    match result { Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(error) => Err(handler_failure(error)) }
}
fn handler_failure(error: HandlerError) -> CallbackFailure {
    match error { HandlerError::CallbackFailed(failure) => failure,
        error => CallbackFailure::new(error) }
}
fn pending(part: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        format!("Native original {part} is not implemented")))
}

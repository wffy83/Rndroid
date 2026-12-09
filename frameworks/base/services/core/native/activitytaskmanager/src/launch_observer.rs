// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityMetricsLogger's LaunchObserverRegistryImpl on the TaskSupervisor Looper.
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager::ActivityTaskMonitorGuard;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler};
use native_framework::native_intent::{ComponentName, ParcelledIntent};
#[cfg(target_os = "android")]
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(target_os = "android")]
use std::sync::Weak;

extern "C" {
    fn native_atms_metrics_uptime_nanos() -> i64;
    fn native_atms_metrics_elapsed_realtime_nanos() -> i64;
}

#[cfg(target_os = "android")]
static TRACE_SEQUENCE_ID: AtomicI32 = AtomicI32::new(0);
const IGNORE_CALLER: i32 = -1;
#[cfg(target_os = "android")]
fn metrics_boundary(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message.to_owned()))
}
#[cfg(target_os = "android")]
fn same_record(a: &Arc<dyn ActivityMetricsRecord>, b: &Arc<dyn ActivityMetricsRecord>) -> bool {
    std::ptr::eq(Arc::as_ptr(a) as *const (), Arc::as_ptr(b) as *const ())
}
#[cfg(target_os = "android")]
fn trace_begin(name: &str) {
    native_framework::native_trace_client::trace_begin(native_framework::native_trace_client::TAG_ACTIVITY_MANAGER, Some(name));
}
#[cfg(target_os = "android")]
fn trace_end() {
    native_framework::native_trace_client::trace_end(native_framework::native_trace_client::TAG_ACTIVITY_MANAGER);
}

/// Identity view of the actual ActivityRecord retained by TransitionInfo. This is not a
/// replacement record or a copied UID table; the later record owner supplies the same Arc.
#[cfg(target_os = "android")]
pub trait ActivityMetricsRecord: crate::native_activity_task_manager::ActivityTaskStarterRecord {
    /// Same selected ApplicationInfo UID, not another metrics UID authority.
    fn uid(&self) -> i32 { self.activity_info().uid }
    /// Same Record projection for the original Supervisor's lists.
    fn starter_record(self: Arc<Self>) -> Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>;
    /// Original display/windowing/task/bounds coalescing test at the call point.
    fn can_coalesce_with(&self, activity: &Arc<dyn ActivityMetricsRecord>) -> Result<bool, CallbackFailure>;
    /// Transfer the original cookie and launch-root fields from the previous same Record.
    fn transfer_launch_identity_from(&self, previous: &Arc<dyn ActivityMetricsRecord>) -> Result<(), CallbackFailure>;
    /// ActivityRecord.getAppCompatState at this call point, including its visibility short circuit.
    fn app_compat_state(&self) -> Result<i32, CallbackFailure>;
    /// Same LetterboxUiController; only letterboxed states read this value.
    fn letterbox_position_for_logging(&self) -> Result<i32, CallbackFailure>;
    /// The original same-display OpeningApps and collecting participant queries.
    fn is_opening_for_metrics(&self) -> Result<bool, CallbackFailure>;
    /// Original collecting-transition membership of this same ActivityRecord.
    fn is_collecting_for_metrics(&self) -> Result<bool, CallbackFailure>;
    /// Original display area's live top-running ActivityRecord identity test.
    fn is_top_running_in_display_area_for_metrics(&self) -> Result<bool, CallbackFailure>;
    /// Fields of the same ActivityRecord read by the original logging snapshot.
    fn launched_from_package_for_metrics(&self) -> Result<Option<String>, CallbackFailure>;
    /// Same ActivityRecord component's short name, evaluated at the metrics call point.
    fn short_component_for_metrics(&self) -> Result<String, CallbackFailure>;
    /// Original ActivityRecord user ID, not another UID or user lookup.
    fn user_id_for_metrics(&self) -> i32;
    /// Original style fills-parent fact used by the metrics snapshot.
    fn style_fills_parent_for_metrics(&self) -> Result<bool, CallbackFailure>;
}
#[cfg(not(target_os = "android"))]
pub(in crate::native_activity_task_manager) trait ActivityMetricsRecord: Send + Sync {
    fn uid(&self) -> i32;
}

/// The fields read by `notifyActivityLaunching` from an active original TransitionInfo.
/// Other fields are added with `notifyActivityLaunched`'s real record/Task consumer.
#[allow(dead_code)] // No producer is permitted before ActivityRecord launch is implemented.
struct TransitionInfo {
    launching_state: Arc<LaunchingState>,
    #[cfg(not(target_os = "android"))]
    last_launched_activity: Arc<dyn ActivityMetricsRecord>,
    #[cfg(target_os = "android")]
    fields: Arc<Mutex<TransitionInfoFields>>,
}

// LaunchingState retains this same payload, not the wrapper retaining LaunchingState.
// Java's two-way identity is thus preserved without a permanent Native Arc cycle.
#[cfg(target_os = "android")]
#[allow(dead_code)] // Later drawn/bind callbacks consume these same original delay fields.
struct TransitionInfoFields {
    last_launched_activity: Arc<dyn ActivityMetricsRecord>,
    transition_type: i32,
    process_running: bool,
    process_switch: bool,
    process_state: i32,
    process_oom_adj: i32,
    in_task_activity_start: bool,
    is_drawn: bool,
    source_type: i32,
    source_event_delay_ms: i32,
    current_transition_delay_ms: i32,
    starting_window_delay_ms: i32,
    bind_application_delay_ms: i32,
    windows_drawn_delay_ms: i32,
    reason: i32,
    logged_starting_window_drawn: bool,
    logged_transition_starting: bool,
    relaunched: bool,
    launch_trace_name: Option<String>,
    // The original deferred notifyFullyDrawn lambda's captured arguments. No self
    // reference is introduced into TransitionInfo; its real API writer remains
    // unpaired, and a nonempty value cannot be treated as a completed report.
    pending_fully_drawn: Option<(Arc<dyn ActivityMetricsRecord>, bool)>,
}

/// Snapshot the original scalar/string launch fields, but retain ApplicationInfo
/// and WindowProcessController themselves: the Fg runnable reads their live data.
#[cfg(target_os = "android")]
struct TransitionInfoSnapshot {
    application: Arc<Mutex<native_package_manager_internal_client::ResolvedActivity>>,
    process: Option<Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>>,
    package: String,
    class: String,
    launched_from_package: Option<String>,
    launch_token: Option<Vec<u16>>,
    short_component: String,
    process_name: String,
    source_type: i32,
    source_event_delay_ms: i32,
    reason: i32,
    starting_window_delay_ms: i32,
    bind_application_delay_ms: i32,
    windows_drawn_delay_ms: i32,
    transition_type: i32,
    user_id: i32,
    record_identity: i32,
    relaunched: bool,
    timestamp_ns: i64,
}
#[cfg(target_os = "android")]
impl TransitionInfoSnapshot {
    fn new(launching: &LaunchingState, fields: &Arc<Mutex<TransitionInfoFields>>)
        -> Result<Self, CallbackFailure> {
        let record = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_launched_activity.clone();
        let application = record.activity_info_reference();
        let package = record.activity_info().package_name;
        let class = record.activity_info().class_name;
        let launched_from_package = record.launched_from_package_for_metrics()?;
        let launch_token = record.activity_info().activity_launch_token;
        // ART's required-ABI / dex-optimization query is a removed VM mechanism.
        // No substitute ArtManager or optimizer state is introduced here.
        let (reason, source_event_delay_ms, starting_window_delay_ms,
            bind_application_delay_ms, windows_drawn_delay_ms, transition_type) = {
            let fields = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.reason, fields.source_event_delay_ms, fields.starting_window_delay_ms,
                fields.bind_application_delay_ms, fields.windows_drawn_delay_ms, fields.transition_type)
        };
        let process = record.process_for_metrics();
        let process_name = record.process_name()?;
        let source_type = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_type;
        let user_id = record.user_id_for_metrics();
        let short_component = record.short_component_for_metrics()?;
        let record_identity = record.identity_for_launch();
        let relaunched = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).relaunched;
        Ok(Self { application, process, package, class, launched_from_package,
            launch_token, short_component, process_name, source_type, source_event_delay_ms,
            reason, starting_window_delay_ms, bind_application_delay_ms, windows_drawn_delay_ms,
            transition_type, user_id, record_identity, relaunched,
            timestamp_ns: launching.start_realtime_ns })
    }
    fn app_start_type(&self) -> i32 {
        match self.transition_type { 7 => 3, 8 => 1, 9 if self.relaunched => 4, 9 => 2, _ => 0 }
    }
}

#[allow(dead_code)] // Starter/Home still require the same real execution and record chain.
pub(in crate::native_activity_task_manager) struct LaunchingState {
    pub(in crate::native_activity_task_manager) start_uptime_ns: i64,
    pub(in crate::native_activity_task_manager) start_realtime_ns: i64,
    trace_name: Mutex<Option<String>>,
    #[cfg(target_os = "android")]
    associated_transition: Mutex<Option<Arc<Mutex<TransitionInfoFields>>>>,
}

impl LaunchingState {
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn matches_waiting_activity(&self, activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>,
        target: &ComponentName) -> Result<bool, CallbackFailure> {
        let fields = self.associated_transition.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match fields {
            None => Ok(target == &activity.component_for_metrics()?),
            Some(fields) => {
                let last = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_launched_activity.clone();
                Ok(std::ptr::eq(Arc::as_ptr(&last) as *const (), Arc::as_ptr(activity) as *const ()))
            }
        }
    }
    fn new(_guard: &ActivityTaskMonitorGuard<'_>) -> Self {
        // Java field initializers run in this order before the constructor's trace branch.
        let start_uptime_ns = unsafe { native_atms_metrics_uptime_nanos() };
        let start_realtime_ns = unsafe { native_atms_metrics_elapsed_realtime_nanos() };
        #[cfg(target_os = "android")]
        let trace_name = if native_framework::native_trace_client::is_tag_enabled(
            native_framework::native_trace_client::TAG_ACTIVITY_MANAGER) {
            let seq = TRACE_SEQUENCE_ID.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
            let name = format!("launchingActivity#{seq}");
            native_framework::native_trace_client::async_trace_begin(native_framework::native_trace_client::TAG_ACTIVITY_MANAGER,
                Some(&name), 0);
            Some(name)
        } else { None };
        #[cfg(not(target_os = "android"))]
        let trace_name = None;
        Self { start_uptime_ns, start_realtime_ns, trace_name: Mutex::new(trace_name),
            #[cfg(target_os = "android")]
            associated_transition: Mutex::new(None) }
    }

    /// The original no-TransitionInfo abort: async end, `:failed` instant, then clear name.
    /// This is called only from the Logger's abort path, not as a Drop/RAII substitute.
    #[allow(dead_code)] // The real abort/notifyActivityLaunched owner is the next tx1 batch.
    fn stop_unassociated_trace(&self, _guard: &ActivityTaskMonitorGuard<'_>) {
        let name = self.trace_name.lock().unwrap().clone();
        if let Some(_name) = name {
            #[cfg(target_os = "android")]
            {
                native_framework::native_trace_client::async_trace_end(native_framework::native_trace_client::TAG_ACTIVITY_MANAGER,
                    Some(&_name), 0);
                native_framework::native_trace_client::instant(native_framework::native_trace_client::TAG_ACTIVITY_MANAGER,
                    Some(&format!("{_name}:failed")));
            }
            *self.trace_name.lock().unwrap() = None;
        }
    }
}

/// Current original AMS consumer. Other launch-event consumers remain unmigrated.
pub trait ActivityMetricsLaunchObserver: Send + Sync + 'static {
    /// Original default observer method; the registry still queues and orders this event even
    /// when the current AMS observer does not override it. The Arc retains the same Intent
    /// object through asynchronous delivery, not a snapshot of its Parcelled extras.
    fn on_intent_started(&self, _intent: Arc<Mutex<ParcelledIntent>>, _id: i64)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original default observer method when resolution/security aborts a launch sequence.
    fn on_intent_failed(&self, _id: i64) -> Result<(), CallbackFailure> { Ok(()) }
    /// ActivityMetricsLaunchObserver.onActivityLaunched; failures reach the original Looper.
    fn on_activity_launched(&self, id: i64, component: &ComponentName, temperature: i32)
        -> Result<(), CallbackFailure>;
    /// Terminal cancellation of a launched activity sequence.
    fn on_activity_launch_cancelled(&self, _id: i64) -> Result<(), CallbackFailure> { Ok(()) }
    /// First-frame completion of the active launch sequence.
    fn on_activity_launch_finished(&self, _id: i64, _component: &ComponentName,
        _timestamp_ns: i64) -> Result<(), CallbackFailure> { Ok(()) }
    /// Optional application-reported fully-drawn timestamp after launch completion.
    fn on_report_fully_drawn(&self, _id: i64, _timestamp_ns: i64)
        -> Result<(), CallbackFailure> { Ok(()) }
}

enum Event {
    Register(Arc<dyn ActivityMetricsLaunchObserver>),
    Unregister(Arc<dyn ActivityMetricsLaunchObserver>),
    IntentStarted(Arc<Mutex<ParcelledIntent>>, i64),
    IntentFailed(i64),
    Launched(i64, ComponentName, i32),
    LaunchCancelled(i64),
    LaunchFinished(i64, ComponentName, i64),
    FullyDrawn(i64, i64),
}

#[derive(Default)]
struct Registry { observers: Mutex<Vec<Arc<dyn ActivityMetricsLaunchObserver>>> }
impl TypedEventDispatcher<Event> for Registry {
    fn dispatch(&self, event: Event) {
        if let Err(error) = self.try_dispatch(event) { panic!("{error}"); }
    }
    fn try_dispatch(&self, event: Event) -> Result<(), CallbackFailure> {
        match event {
            Event::Register(observer) => self.observers.lock().unwrap().push(observer),
            Event::Unregister(observer) => {
                let removed = {
                    let mut observers = self.observers.lock().unwrap();
                    observers.iter().position(|entry| std::ptr::eq(
                        Arc::as_ptr(entry) as *const (), Arc::as_ptr(&observer) as *const ()))
                        .map(|index| observers.remove(index))
                };
                drop(removed);
            }
            Event::IntentStarted(intent, id) => {
                let observers = self.observers.lock().unwrap().clone();
                for observer in observers { observer.on_intent_started(Arc::clone(&intent), id)?; }
            }
            Event::IntentFailed(id) => {
                let observers = self.observers.lock().unwrap().clone();
                for observer in observers { observer.on_intent_failed(id)?; }
            }
            Event::Launched(id, component, temperature) => {
                // Mutations are queued on this same Handler, including reentrant registrations.
                // Do not hold a Rust storage lock while invoking another owner.
                let observers = self.observers.lock().unwrap().clone();
                for observer in observers {
                    observer.on_activity_launched(id, &component, temperature)?;
                }
            }
            Event::LaunchCancelled(id) => {
                let observers = self.observers.lock().unwrap().clone();
                for observer in observers { observer.on_activity_launch_cancelled(id)?; }
            }
            Event::LaunchFinished(id, component, timestamp_ns) => {
                let observers = self.observers.lock().unwrap().clone();
                for observer in observers {
                    observer.on_activity_launch_finished(id, &component, timestamp_ns)?;
                }
            }
            Event::FullyDrawn(id, timestamp_ns) => {
                let observers = self.observers.lock().unwrap().clone();
                for observer in observers { observer.on_report_fully_drawn(id, timestamp_ns)?; }
            }
        }
        Ok(())
    }
}

/// The one registry retained by this ATMS instance's ActivityMetricsLogger.
pub struct ActivityMetricsLaunchObserverRegistry { handler: TypedHandler<Event> }

/// ActivityTaskSupervisor.initialize constructs this owner before task-change notifications.
pub(in crate::native_activity_task_manager) struct ActivityMetricsLogger {
    #[cfg(target_os = "android")]
    metrics_logger: native_framework::native_metrics_logger::MetricsLogger,
    // Retain the original constructor inputs for later window-state logging; that path is
    // not implemented by observer registration and must not restart its time origin later.
    logger_handler: Handler,
    last_log_time_secs: Mutex<u64>,
    window_state: Mutex<i32>,
    // Arc preserves each Java TransitionInfo object's identity across the active list,
    // mLastTransitionInfo and LaunchingState association when their real producers arrive.
    // The inner Mutex is only Rust interior mutability; every access also requires the
    // caller's original ATMS global-monitor guard and never holds this mutex over callbacks.
    transition_info_list: Mutex<Vec<Arc<Mutex<TransitionInfo>>>>,
    #[cfg(target_os = "android")]
    last_transition_info: Mutex<Vec<(Arc<dyn ActivityMetricsRecord>, Arc<Mutex<TransitionInfo>>)>>,
    #[cfg(target_os = "android")]
    service: Mutex<Weak<crate::native_activity_task_manager::ActivityTaskManagerAuthority>>,
    #[cfg(target_os = "android")]
    app_hibernation_manager_internal: Mutex<Option<
        crate::native_app_hibernation_internal_client::AppHibernationManagerInternal>>,
    #[cfg(target_os = "android")]
    last_hibernation_states: Mutex<std::collections::BTreeMap<String, bool>>,
    #[cfg(target_os = "android")]
    package_uid_to_compat_state_info: Mutex<std::collections::BTreeMap<i32, Arc<Mutex<PackageCompatStateInfo>>>>,
    pub(in crate::native_activity_task_manager) launch_observers: ActivityMetricsLaunchObserverRegistry,
}
#[cfg(target_os = "android")]
struct PackageCompatStateInfo {
    visible_activities: Vec<Arc<dyn ActivityMetricsRecord>>,
    last_logged_activity: Option<Arc<dyn ActivityMetricsRecord>>,
    last_logged_state: i32,
}
#[cfg(target_os = "android")]
impl PackageCompatStateInfo {
    fn new() -> Self {
        Self { visible_activities: Vec::new(), last_logged_activity: None,
            last_logged_state: 1 /* NOT_VISIBLE */ }
    }
}
impl ActivityMetricsLogger {
    /// Original done(false) prefix/suffix; nothing is removed from the active list
    /// until synchronous logging setup and the original observer calls succeed.
    #[cfg(target_os = "android")]
    fn finish_drawn_transition(self: &Arc<Self>, info: &Arc<Mutex<TransitionInfo>>, timestamp: i64)
        -> Result<(), CallbackFailure> {
        let (launching, fields) = {
            let info = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (info.launching_state.clone(), info.fields.clone())
        };
        let trace_name = launching.trace_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(name) = trace_name {
            let associated = launching.associated_transition.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if associated.as_ref().map_or(false, |associated| Arc::ptr_eq(associated, &fields)) {
                native_framework::native_trace_client::async_trace_end(
                    native_framework::native_trace_client::TAG_ACTIVITY_MANAGER, Some(&name), 0);
                let (process_switch, transition_type, record) = {
                    let fields = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    (fields.process_switch, fields.transition_type, fields.last_launched_activity.clone())
                };
                let outcome = if !process_switch { "completed-same-process" }
                    else { match transition_type { 7 => "completed-cold", 8 => "completed-warm",
                        9 => "completed-hot", _ => "completed-cold" } };
                native_framework::native_trace_client::instant(
                    native_framework::native_trace_client::TAG_ACTIVITY_MANAGER,
                    Some(&format!("{name}:{outcome}:{}", record.activity_info().package_name)));
                *launching.trace_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            }
        }
        self.stop_launch_trace(info);
        let record = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_launched_activity.clone();
        let package = record.activity_info().package_name;
        let hibernating = self.last_hibernation_states.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&package).unwrap_or(false);
        if fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).process_switch {
            trace_begin("MetricsLogger:launchObserverNotifyActivityLaunchFinished");
            let posted = self.launch_observers.on_activity_launch_finished(
                launching.start_uptime_ns, record.component_for_metrics()?, timestamp);
            if posted.is_ok() { trace_end(); }
            let _ = posted.map_err(CallbackFailure::new)?;
        }
        self.log_app_transition_finished(&launching, &fields, hibernating)?;
        if fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).reason == 5 {
            return Err(metrics_boundary("ActivityMetricsLogger recents latency receiver is not paired"));
        }
        let removed = {
            let mut list = self.transition_info_list.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            list.iter().position(|entry| Arc::ptr_eq(entry, info)).map(|index| list.remove(index))
        };
        drop(removed);
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn log_app_transition_finished(self: &Arc<Self>, launching: &Arc<LaunchingState>,
        fields: &Arc<Mutex<TransitionInfoFields>>, hibernating: bool) -> Result<(), CallbackFailure> {
        let snapshot = TransitionInfoSnapshot::new(launching, fields)?;
        let record = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_launched_activity.clone();
        let opaque = record.style_fills_parent_for_metrics()?;
        let uptime_ns = launching.start_uptime_ns;
        let (transition_delay, process_state, oom_adj) = {
            let fields = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.current_transition_delay_ms, fields.process_state, fields.process_oom_adj)
        };
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let event = AppTransitionFinished { logger: self.clone(), _service: service, fields: fields.clone(),
            snapshot, opaque, uptime_ns, transition_delay, process_state, oom_adj, hibernating };
        let handler = self.logger_handler.typed(Arc::new(AppTransitionFinishedDispatcher));
        match handler.send(event, MessageOptions {
            callback_token: Some(native_framework::native_handler_runtime::CallbackToken::new()),
            ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => (), // Original Handler.post false is ignored.
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        if fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_fully_drawn.is_some() {
            return Err(metrics_boundary("ActivityMetricsLogger pending notifyFullyDrawn receiver is not paired"));
        }
        // The same ActivityInfo object, after the post and synchronous pending callback.
        record.activity_info_reference().lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .activity_launch_token = None;
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn log_app_transition(&self, event: &AppTransitionFinished) -> Result<(), CallbackFailure> {
        use native_framework::native_metrics_logger::{LogMaker, LogValue};
        let snapshot = &event.snapshot;
        let mut log = LogMaker::new(761);
        log.set_package_name(Some(&snapshot.package)).set_type(snapshot.transition_type)
            .add_tagged_data(871, Some(LogValue::Text(snapshot.class.to_utf16_vec())));
        let instant = snapshot.application.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .application_private_flags & 0x80 != 0;
        if let Some(package) = &snapshot.launched_from_package {
            log.add_tagged_data(904, Some(LogValue::Text(package.to_utf16_vec())));
        }
        if let Some(token) = &snapshot.launch_token { log.add_tagged_data(903, Some(LogValue::Text(token.clone()))); }
        log.add_tagged_data(905, Some(LogValue::Int32(i32::from(instant))))
            .add_tagged_data(325, Some(LogValue::Int64(event.uptime_ns / 1_000_000_000)))
            .add_tagged_data(319, Some(LogValue::Int32(event.transition_delay))).set_subtype(snapshot.reason);
        if snapshot.starting_window_delay_ms != -1 {
            log.add_tagged_data(321, Some(LogValue::Int32(snapshot.starting_window_delay_ms)));
        }
        if snapshot.bind_application_delay_ms != -1 {
            log.add_tagged_data(945, Some(LogValue::Int32(snapshot.bind_application_delay_ms)));
        }
        log.add_tagged_data(322, Some(LogValue::Int32(snapshot.windows_drawn_delay_ms)))
            // No ART/dex optimizer in the Native product: original createWithNoInfo fields.
            .add_tagged_data(1321, Some(LogValue::Int32(-1)))
            .add_tagged_data(1320, Some(LogValue::Int32(-1)));
        self.metrics_logger.write(&mut log).map_err(|error| unsafe { CallbackFailure::from_uncaught(
            native_framework::native_metrics_logger_client::into_uncaught(error)) })?;
        let code_path = snapshot.application.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .application_code_path.clone();
        let mut incremental = false;
        let mut loading = false;
        if let Some(path) = code_path {
            if native_framework::native_incremental_manager::is_incremental_path(&path) {
                incremental = true;
                // Same PMI getIncrementalStatesInfo is required only by the true
                // incfs branch; it is not replaced with a guessed loading=false.
                loading = self.incremental_loading(&snapshot.package, snapshot.user_id)?;
            }
        }
        let stopped = snapshot.application.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .application_flags & 0x0020_0000 != 0;
        let class_hash = snapshot.class.encode_utf16().fold(0i32,
            |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)));
        let uid = snapshot.application.lock().unwrap_or_else(std::sync::PoisonError::into_inner).uid;
        native_framework::native_framework_stats_log_activity::app_start_occurred(
            uid,
            &snapshot.package, snapshot.app_start_type(), &snapshot.class,
            snapshot.launched_from_package.as_deref(), instant, 0, snapshot.reason,
            event.transition_delay, snapshot.starting_window_delay_ms, snapshot.bind_application_delay_ms,
            snapshot.windows_drawn_delay_ms, snapshot.launch_token.as_deref(), -1, -1,
            snapshot.source_type, snapshot.source_event_delay_ms, event.hibernating, incremental, loading,
            class_hash, snapshot.timestamp_ns / 1_000_000, event.process_state, event.oom_adj,
            if stopped { 2 } else { 1 });
        if let Some(process) = &snapshot.process {
            let pid = process.pid();
            let uid = snapshot.application.lock().unwrap_or_else(std::sync::PoisonError::into_inner).uid;
            if let Some(memory) = crate::native_activity_manager_memory_stat::read_memory_stat(uid, pid)? {
                native_framework::native_framework_stats_log_activity::app_start_memory_state_captured(
                    uid, &snapshot.process_name, &snapshot.class, memory.pgfault, memory.pgmajfault,
                    memory.rss_bytes, memory.cache_bytes, memory.swap_bytes);
            }
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn incremental_loading(&self, _package: &str, _user_id: i32) -> Result<bool, CallbackFailure> {
        Err(metrics_boundary("PMI getIncrementalStatesInfo positive incfs receiver is not paired"))
    }

    #[cfg(target_os = "android")]
    fn log_app_displayed(&self, snapshot: &TransitionInfoSnapshot) -> Result<(), CallbackFailure> {
        use native_framework::native_event_log_client::{EventItem, write_event_array};
        let _ = write_event_array(30009, Some(&[EventItem::Int32(snapshot.user_id),
            EventItem::Int32(snapshot.record_identity), EventItem::String(&snapshot.short_component),
            EventItem::Int32(snapshot.windows_drawn_delay_ms)]));
        let mut text = format!("Displayed {} for user {}: ", snapshot.short_component, snapshot.user_id)
            .to_utf16_vec();
        native_framework::native_time_utils::append_duration(i64::from(snapshot.windows_drawn_delay_ms), &mut text)?;
        // Original Log.i (main buffer), not Slog.i (system buffer).
        native_framework::native_log_output::record_utf16(0, 4,
            &"ActivityTaskManager".to_utf16_vec(), &text);
        Ok(())
    }
    /// Original notifyTransitionStarting: clock first, reverse live reason reads,
    /// same active TransitionInfo and fields committed before the drawn callback.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn notify_transition_starting(self: &Arc<Self>, count: usize,
        reader: &mut dyn FnMut(usize) -> Result<(Arc<dyn ActivityMetricsRecord>, i32), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let timestamp = unsafe { native_atms_metrics_uptime_nanos() };
        for index in (0..count).rev() {
            let (activity, reason) = reader(index)?;
            let Some(info) = self.active_transition_for(&activity)? else { continue; };
            let (launching, fields) = {
                let info = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (info.launching_state.clone(), info.fields.clone())
            };
            let drawn = {
                let mut fields = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if fields.logged_transition_starting { continue; }
                fields.current_transition_delay_ms = timestamp.wrapping_sub(launching.start_uptime_ns)
                    .wrapping_div(1_000_000) as i32;
                fields.reason = reason;
                fields.logged_transition_starting = true;
                fields.is_drawn
            };
            if drawn { self.finish_drawn_transition(&info, timestamp)?; }
        }
        Ok(())
    }
    #[cfg(target_os = "android")]
    fn active_transition_for(&self, activity: &Arc<dyn ActivityMetricsRecord>)
        -> Result<Option<Arc<Mutex<TransitionInfo>>>, CallbackFailure> {
        let count = self.transition_info_list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let info = self.transition_info_list.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let fields = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fields.clone();
            let last = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_launched_activity.clone();
            if same_record(activity, &last) { return Ok(Some(info)); }
        }
        Ok(None)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn notify_activity_relaunched(&self, activity: &Arc<dyn ActivityMetricsRecord>)
        -> Result<(), CallbackFailure> {
        if let Some(info) = self.active_transition_for(activity)? {
            let fields = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fields.clone();
            fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).relaunched = true;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn notify_starting_window_drawn(&self, activity: &Arc<dyn ActivityMetricsRecord>)
        -> Result<(), CallbackFailure> {
        let Some(info) = self.active_transition_for(activity)? else { return Ok(()); };
        let (launching, fields) = {
            let info = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (info.launching_state.clone(), info.fields.clone())
        };
        let mut fields = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.logged_starting_window_drawn { return Ok(()); }
        fields.logged_starting_window_drawn = true;
        let now = unsafe { native_atms_metrics_uptime_nanos() };
        fields.starting_window_delay_ms = now.wrapping_sub(launching.start_uptime_ns)
            .wrapping_div(1_000_000) as i32;
        Ok(())
    }

    /// notifyWindowsDrawn's partial commits and the two snapshot values consumed by ActivityRecord.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn notify_windows_drawn(self: &Arc<Self>, activity: &Arc<dyn ActivityMetricsRecord>)
        -> Result<Option<(i32, i32)>, CallbackFailure> {
        let timestamp = unsafe { native_atms_metrics_uptime_nanos() };
        let Some(info) = self.active_transition_for(activity)? else { return Ok(None); };
        let (launching, fields) = {
            let info = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (info.launching_state.clone(), info.fields.clone())
        };
        if fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_drawn { return Ok(None); }
        let delay = timestamp.wrapping_sub(launching.start_uptime_ns).wrapping_div(1_000_000) as i32;
        let (launch_state, logged_transition_starting) = {
            let mut fields = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.windows_drawn_delay_ms = delay;
            fields.is_drawn = true;
            (match fields.transition_type { 8 => 2, 9 if fields.relaunched => 4, 9 => 3, 7 => 1, _ => -1 },
                fields.logged_transition_starting)
        };
        if logged_transition_starting
            || (!activity.is_opening_for_metrics()? && !activity.is_collecting_for_metrics()?) {
            self.finish_drawn_transition(&info, timestamp)?;
        }
        Ok(Some((delay, launch_state)))
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn log_app_compat_state(&self, activity: Arc<dyn ActivityMetricsRecord>)
        -> Result<(), CallbackFailure> {
        const NOT_VISIBLE: i32 = 1;
        const NOT_LETTERBOXED: i32 = 2;
        // getAppCompatState is evaluated before the UID map is populated.
        let uid = activity.activity_info().uid;
        let state = activity.app_compat_state()?;
        let info = self.package_uid_to_compat_state_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).entry(uid)
            .or_insert_with(|| Arc::new(Mutex::new(PackageCompatStateInfo::new()))).clone();
        let (last_state, last_activity) = {
            let fields = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.last_logged_state, fields.last_logged_activity.clone())
        };
        let visible = state != NOT_VISIBLE;
        let (removed, empty) = {
            let mut fields = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = fields.visible_activities.iter()
                .position(|record| same_record(&activity, record));
            let removed = if visible {
                if index.is_none() { fields.visible_activities.push(activity.clone()); }
                None
            } else { index.map(|index| fields.visible_activities.remove(index)) };
            (removed, fields.visible_activities.is_empty())
        };
        drop(removed);
        if !visible && empty {
            // The local info alias stays alive after SparseArray.remove; a later
            // internal log still updates this exact original object.
            let removed = self.package_uid_to_compat_state_info.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).remove(&uid);
            drop(removed);
        }
        if state == last_state { return Ok(()); }
        if !visible && !empty {
            if last_activity.as_ref().map_or(true, |last| same_record(&activity, last)) {
                self.find_app_compat_state_to_log(&info, uid)?;
            }
            return Ok(());
        }
        if last_activity.as_ref().map_or(false, |last| !same_record(&activity, last))
            && last_state != NOT_VISIBLE && last_state != NOT_LETTERBOXED {
            return Ok(());
        }
        self.log_app_compat_state_internal(activity, state, &info)
    }

    #[cfg(target_os = "android")]
    fn find_app_compat_state_to_log(&self, info: &Arc<Mutex<PackageCompatStateInfo>>, uid: i32)
        -> Result<(), CallbackFailure> {
        const NOT_VISIBLE: i32 = 1;
        const NOT_LETTERBOXED: i32 = 2;
        let last_state = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_logged_state;
        let mut selected = None;
        let mut selected_state = NOT_VISIBLE;
        let mut index = 0;
        loop {
            let activity = {
                let fields = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if index >= fields.visible_activities.len() { break; }
                fields.visible_activities[index].clone()
            };
            let state = activity.app_compat_state()?;
            if state == last_state {
                let previous = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .last_logged_activity.replace(activity);
                drop(previous);
                return Ok(());
            }
            if state == NOT_VISIBLE {
                native_framework::native_log_output::warning_record(
                    native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                    &format!("Visible activity with NOT_VISIBLE App Compat state for package UID: {uid}"));
            } else if selected_state == NOT_VISIBLE
                || (selected_state == NOT_LETTERBOXED && state != NOT_LETTERBOXED) {
                selected = Some(activity);
                selected_state = state;
            }
            index += 1;
        }
        if let Some(selected) = selected.filter(|_| selected_state != NOT_VISIBLE) {
            self.log_app_compat_state_internal(selected, selected_state, info)?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn log_app_compat_state_internal(&self, activity: Arc<dyn ActivityMetricsRecord>, state: i32,
        info: &Arc<Mutex<PackageCompatStateInfo>>) -> Result<(), CallbackFailure> {
        let previous = {
            let mut fields = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.last_logged_state = state;
            fields.last_logged_activity.replace(activity.clone())
        };
        drop(previous);
        let uid = activity.activity_info().uid;
        let position = if matches!(state, 3..=5) {
            activity.letterbox_position_for_logging()?
        } else { 1 /* NOT_LETTERBOXED_POSITION */ };
        native_framework::native_framework_stats_log_activity::app_compat_state_changed(
            uid, state, position);
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn log_window_state(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        const STATES: [&str; 5] = ["window_time_0", "window_time_1", "window_time_2",
            "window_time_3", "window_time_4"];
        let now = native_framework::native_handler_runtime::elapsed_realtime_millis() / 1000;
        let state = *self.window_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if state != -1 {
            // Only this owner's constructor and the mode cases below write the index.
            let name = STATES[state as usize];
            let last = *self.last_log_time_secs.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let duration = now.wrapping_sub(last) as i32;
            let logger = self.clone();
            let owner = service.clone();
            match native_framework::native_handler_runtime::HandlerExecutor::new(&self.logger_handler)
                .execute_fallible(move || {
                    let result = native_framework::native_metrics_logger::MetricsLogger::count(name, duration)
                        .map_err(|error| unsafe { CallbackFailure::from_uncaught(
                            native_framework::native_metrics_logger_client::into_uncaught(error)) });
                    // Keep the same logger and published ATMS root through execution or discard.
                    drop(logger);
                    drop(owner);
                    result
                }) {
                Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => (),
                Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure)) => return Err(failure),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        *self.last_log_time_secs.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = now;
        *self.window_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = -1;
        let Some(focused) = service.focused_root_task_for_metrics()? else { return Ok(()); };
        let task = focused.clone().launch_task();
        if task.activity_type() == 4 {
            *self.window_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = 3;
            return Ok(());
        }
        let mode = task.configuration()?.window.windowing_mode;
        let state = match mode { 1 => Some(0), 5 => Some(2), 6 => Some(4), 0 => None,
            _ => {
                native_framework::native_log_wtf::wtf_message(native_framework::native_log_output::SYSTEM,
                    "ActivityTaskManager", &format!("Unknown windowing mode for task={} windowingMode={mode}",
                        focused.launch_task_id())).map_err(|failure| failure.into_callback_failure())?;
                None
            }
        };
        if let Some(state) = state {
            *self.window_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = state;
        }
        Ok(())
    }
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn notify_activity_removed(&self, guard: &ActivityTaskMonitorGuard<'_>,
        activity: &Arc<dyn ActivityMetricsRecord>) -> Result<(), CallbackFailure> {
        self.remove_last_info(activity);
        let infos = self.transition_info_list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let active = infos.iter().rev().find(|info| {
            let fields = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fields.clone();
            let last = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_launched_activity.clone();
            same_record(activity, &last)
        }).cloned();
        if let Some(active) = active { self.abort_info(guard, &active)?; }
        let uid = activity.activity_info().uid;
        let (removed, last) = {
            let info = self.package_uid_to_compat_state_info.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).get(&uid).cloned();
            let Some(info) = info else { return Ok(()); };
            let mut info = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let removed = info.visible_activities.iter().position(|record| same_record(activity, record))
                .map(|index| info.visible_activities.remove(index));
            let last = if info.last_logged_activity.as_ref().map_or(false, |record| same_record(activity, record)) {
                info.last_logged_activity.take()
            } else { None };
            (removed, last)
        };
        drop(removed); drop(last);
        Ok(())
    }
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn bind_service(&self, service: Weak<crate::native_activity_task_manager::ActivityTaskManagerAuthority>) {
        *self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = service;
    }

    /// Original confirmed launch; the same Record is retained by both active list and
    /// last-info map. This internal Home caller's makeBasic options have no SourceInfo.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn notify_basic_activity_launched(self: &Arc<Self>, guard: &ActivityTaskMonitorGuard<'_>,
        launching: &Arc<LaunchingState>, result: i32, new_activity_created: bool,
        activity: Option<Arc<dyn ActivityMetricsRecord>>) -> Result<(), CallbackFailure> {
        let Some(activity) = activity else {
            return self.abort_launch(guard, launching);
        };
        let Some(task) = activity.task()? else { return self.abort_launch(guard, launching); };
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(|| metrics_boundary("ActivityMetricsLogger ATMS released"))?;
        let process = match activity.process_for_metrics() {
            Some(process) => Some(process),
            None => service.process_controller_for_launch_name(&activity.process_name()?, activity.uid())?,
        };
        let process_running = process.is_some();
        let process_switch = match process.as_ref() {
            Some(process) => !process.has_started_activity_for_metrics(activity.as_ref())?,
            None => true,
        };
        let (process_state, process_oom_adj) = process.as_ref().map_or((20, -10_000), |process|
            (process.current_proc_state_for_metrics(), process.current_adj_for_metrics()));
        let associated = launching.associated_transition.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if activity.is_reported_drawn() && activity.is_visible_for_metrics() {
            return self.abort_launch(guard, launching);
        }
        if let Some(fields) = associated {
            let previous = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .last_launched_activity.clone();
            if previous.can_coalesce_with(&activity)? {
                let info = Arc::new(Mutex::new(TransitionInfo {
                    launching_state: launching.clone(), fields: fields.clone(),
                }));
                let cross_package = previous.activity_info().package_name != activity.activity_info().package_name;
                if cross_package { self.stop_launch_trace(&info); }
                self.remove_last_info(&previous);
                activity.transfer_launch_identity_from(&previous)?;
                let drawn = activity.is_reported_drawn();
                let old = {
                    let mut fields = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let old = std::mem::replace(&mut fields.last_launched_activity, activity.clone());
                    fields.is_drawn = drawn;
                    old
                };
                drop(old);
                self.put_last_info(activity.clone(), info.clone());
                if cross_package { self.start_launch_trace(&info); }
                self.schedule_draw_check_if_sleeping(activity)?;
                return Ok(());
            }
        }
        let in_task_activity_start = task.is_visible_for_metrics()?;
        if !matches!(result, 0 | 2) { return self.abort_launch(guard, launching); }
        let transition_type = if !process_running { 7 }
            else if !new_activity_created && activity.attached_to_process()? { 9 } else { 8 };
        let fields = Arc::new(Mutex::new(TransitionInfoFields {
            last_launched_activity: activity.clone(), transition_type, process_running, process_switch,
            process_state, process_oom_adj, in_task_activity_start, is_drawn: activity.is_reported_drawn(),
            source_type: 0, source_event_delay_ms: -1, current_transition_delay_ms: 0,
            starting_window_delay_ms: -1, bind_application_delay_ms: -1, windows_drawn_delay_ms: 0,
            reason: 3, logged_starting_window_drawn: false, logged_transition_starting: false,
            relaunched: false, launch_trace_name: None, pending_fully_drawn: None,
        }));
        {
            let mut associated = launching.associated_transition.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if associated.is_none() { *associated = Some(fields.clone()); }
        }
        let info = Arc::new(Mutex::new(TransitionInfo { launching_state: launching.clone(), fields }));
        self.transition_info_list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(info.clone());
        self.put_last_info(activity.clone(), info.clone());
        self.start_launch_trace(&info);
        if process_switch {
            let component = activity.component_for_metrics()?;
            trace_begin("MetricsLogger:launchObserverNotifyActivityLaunched");
            let posted = self.launch_observers.on_activity_launched(launching.start_uptime_ns,
                component, match transition_type { 7 => 1, 8 => 2, 9 => 3, _ => -1 });
            if posted.is_ok() { trace_end(); }
            let _ = posted.map_err(CallbackFailure::new)?;
        } else {
            self.notify_intent_failed(launching.start_uptime_ns)?;
        }
        self.schedule_draw_check_if_sleeping(activity)?;
        let active = self.transition_info_list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        for previous in active.iter().rev().skip(1) {
            let fields = previous.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fields.clone();
            let (drawn, activity) = {
                let fields = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.is_drawn, fields.last_launched_activity.clone())
            };
            if drawn || !activity.is_visible_requested_for_metrics() { self.schedule_draw_check(activity, 0)?; }
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn put_last_info(&self, activity: Arc<dyn ActivityMetricsRecord>, info: Arc<Mutex<TransitionInfo>>) {
        let replaced = {
            let mut last = self.last_transition_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(index) = last.iter().position(|(record, _)| same_record(record, &activity)) {
                Some(std::mem::replace(&mut last[index], (activity, info)))
            } else { last.push((activity, info)); None }
        };
        drop(replaced);
    }

    #[cfg(target_os = "android")]
    fn remove_last_info(&self, activity: &Arc<dyn ActivityMetricsRecord>) {
        let removed = {
            let mut last = self.last_transition_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            last.iter().position(|(record, _)| same_record(record, activity)).map(|index| last.remove(index))
        };
        drop(removed);
    }

    #[cfg(target_os = "android")]
    fn start_launch_trace(&self, info: &Arc<Mutex<TransitionInfo>>) {
        let (launching, fields) = {
            let info = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (info.launching_state.clone(), info.fields.clone())
        };
        if launching.trace_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() { return; }
        let activity = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_launched_activity.clone();
        let name = format!("launching: {}", activity.activity_info().package_name);
        fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).launch_trace_name = Some(name.clone());
        native_framework::native_trace_client::async_trace_begin(native_framework::native_trace_client::TAG_ACTIVITY_MANAGER,
            Some(&name), launching.start_realtime_ns as i32);
    }

    #[cfg(target_os = "android")]
    fn stop_launch_trace(&self, info: &Arc<Mutex<TransitionInfo>>) {
        let (launching, fields) = {
            let info = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (info.launching_state.clone(), info.fields.clone())
        };
        let name = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).launch_trace_name.clone();
        if let Some(name) = name {
            native_framework::native_trace_client::async_trace_end(native_framework::native_trace_client::TAG_ACTIVITY_MANAGER,
                Some(&name), launching.start_realtime_ns as i32);
            fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).launch_trace_name = None;
        }
    }

    #[cfg(target_os = "android")]
    fn notify_intent_failed(&self, id: i64) -> Result<(), CallbackFailure> {
        trace_begin("MetricsLogger:launchObserverNotifyIntentFailed");
        let result = self.launch_observers.on_intent_failed(id);
        if result.is_ok() { trace_end(); }
        let _ = result.map_err(CallbackFailure::new)?;
        Ok(())
    }
    #[cfg(target_os = "android")]
    fn abort_launch(&self, guard: &ActivityTaskMonitorGuard<'_>, launching: &Arc<LaunchingState>)
        -> Result<(), CallbackFailure> {
        let associated = launching.associated_transition.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match associated {
            None => self.abort_unassociated(guard, launching).map_err(CallbackFailure::new),
            Some(fields) => self.abort_info(guard, &Arc::new(Mutex::new(TransitionInfo {
                launching_state: launching.clone(), fields,
            }))),
        }
    }

    #[cfg(target_os = "android")]
    fn abort_info(&self, guard: &ActivityTaskMonitorGuard<'_>, info: &Arc<Mutex<TransitionInfo>>)
        -> Result<(), CallbackFailure> {
        let (launching, fields) = {
            let info = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (info.launching_state.clone(), info.fields.clone())
        };
        let name = launching.trace_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(name) = name {
            native_framework::native_trace_client::async_trace_end(native_framework::native_trace_client::TAG_ACTIVITY_MANAGER, Some(&name), 0);
            let associated = launching.associated_transition.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let outcome = match associated {
                None => ":failed".to_owned(),
                Some(fields) => {
                    let record = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_launched_activity.clone();
                    format!(":canceled:{}", record.activity_info().package_name)
                }
            };
            native_framework::native_trace_client::instant(native_framework::native_trace_client::TAG_ACTIVITY_MANAGER, Some(&format!("{name}{outcome}")));
            *launching.trace_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
        self.stop_launch_trace(info);
        let record = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_launched_activity.clone();
        let package = record.activity_info().package_name;
        self.last_hibernation_states.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&package);
        self.remove_last_info(&record);
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(|| metrics_boundary("ActivityMetricsLogger ATMS released"))?;
        service.supervisor.stop_waiting_for_activity_visible(guard, &record.clone().starter_record())?;
        trace_begin("MetricsLogger:launchObserverNotifyActivityLaunchCancelled");
        let posted = self.launch_observers.on_activity_launch_cancelled(launching.start_uptime_ns);
        if posted.is_ok() { trace_end(); }
        let _ = posted.map_err(CallbackFailure::new)?;
        let removed = {
            let mut list = self.transition_info_list.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            list.iter().position(|entry| Arc::ptr_eq(&entry.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).fields, &fields))
                .map(|index| list.remove(index))
        };
        drop(removed);
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn schedule_draw_check_if_sleeping(self: &Arc<Self>, activity: Arc<dyn ActivityMetricsRecord>)
        -> Result<(), CallbackFailure> {
        if activity.display_sleeping_for_metrics()? { self.schedule_draw_check(activity, 3_000)?; }
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn notify_visibility_changed(self: &Arc<Self>, activity: Arc<dyn ActivityMetricsRecord>)
        -> Result<(), CallbackFailure> {
        // getActiveTransitionInfo is an identity lookup, not a package/Task-ID query.
        // Retire the extra Rust list borrow before querying Record/display or posting work.
        let active = self.transition_info_list.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let found = active.iter().rev().any(|info| {
            let fields = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fields.clone();
            let last = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .last_launched_activity.clone();
            same_record(&activity, &last)
        });
        drop(active);
        if !found { return Ok(()); }
        if activity.is_resumed() && activity.display_sleeping_for_metrics()? { return Ok(()); }
        if !activity.is_visible_requested_for_metrics() || activity.is_finishing_for_process() {
            self.schedule_draw_check(activity, 0)?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn schedule_draw_check(self: &Arc<Self>, activity: Arc<dyn ActivityMetricsRecord>, delay: u64)
        -> Result<(), CallbackFailure> {
        // Separate original message operands retain Task even if Record detaches later.
        let task = activity.task()?;
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(|| metrics_boundary("ActivityMetricsLogger ATMS released"))?;
        match service.activity_idle_launch_handler().typed(Arc::new(DrawCheckDispatcher))
            .send_delayed(DrawCheck { logger: self.clone(), task, activity }, delay, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    #[cfg(target_os = "android")]
    fn check_activity_to_be_drawn(&self, task: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>,
        activity: &Arc<dyn ActivityMetricsRecord>) -> Result<(), CallbackFailure> {
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(|| metrics_boundary("ActivityMetricsLogger ATMS released"))?;
        let guard = service.global_lock.enter_monitor();
        let active = self.transition_info_list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let info = active.iter().rev().find(|info| {
            let fields = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fields.clone();
            let last = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_launched_activity.clone();
            same_record(activity, &last)
        }).cloned();
        let Some(info) = info else { return Ok(()); };
        if let Some(task) = task {
            if task.has_activity_to_draw_for_metrics()? { return Ok(()); }
        }
        let fields = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fields.clone();
        let (record, transition_type, relaunched) = {
            let fields = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.last_launched_activity.clone(), fields.transition_type, fields.relaunched)
        };
        let activity_info = record.activity_info();
        let mut log = native_framework::native_metrics_logger::LogMaker::new(1144);
        log.set_package_name(Some(&activity_info.package_name)).set_type(transition_type)
            .add_tagged_data(871, Some(native_framework::native_metrics_logger::LogValue::Text(
                activity_info.class_name.to_utf16_vec())));
        self.metrics_logger.write(&mut log).map_err(CallbackFailure::new)?;
        native_framework::native_framework_stats_log_activity::app_start_canceled(
            activity_info.uid, &activity_info.package_name,
            match transition_type { 7 => 3, 8 => 1, 9 if relaunched => 4, 9 => 2, _ => 0 },
            &activity_info.class_name);
        self.abort_info(&guard, &info)
    }

    pub(in crate::native_activity_task_manager) fn new(supervisor_handler: &Handler) -> Result<Self, String> {
        let logger_handler = crate::native_fg_thread::FgThread::process_shared()
            .map_err(|error| error.to_string())?.handler();
        // Java field initializers allocate the live transition list before constructor time.
        let transition_info_list = Mutex::new(Vec::new());
        let last_log_time_secs = native_framework::native_handler_runtime::elapsed_realtime_millis() / 1000;
        Ok(Self {
            #[cfg(target_os = "android")]
            metrics_logger: native_framework::native_metrics_logger::MetricsLogger::new(),
            logger_handler,
            last_log_time_secs: Mutex::new(last_log_time_secs),
            window_state: Mutex::new(0),
            transition_info_list,
            #[cfg(target_os = "android")]
            last_transition_info: Mutex::new(Vec::new()),
            #[cfg(target_os = "android")]
            service: Mutex::new(Weak::new()),
            #[cfg(target_os = "android")]
            app_hibernation_manager_internal: Mutex::new(None),
            #[cfg(target_os = "android")]
            last_hibernation_states: Mutex::new(std::collections::BTreeMap::new()),
            #[cfg(target_os = "android")]
            package_uid_to_compat_state_info: Mutex::new(std::collections::BTreeMap::new()),
            launch_observers: ActivityMetricsLaunchObserverRegistry::new(supervisor_handler),
        })
    }

    /// Original notifyBeforePackageUnstopped. The caller holds ATMS.mGlobalLock; the
    /// enabled gate precedes the nullable LocalServices lookup and actual global query.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn notify_before_package_unstopped(&self, package: &str)
        -> Result<(), CallbackFailure> {
        if !crate::native_app_hibernation_service::is_app_hibernation_enabled() { return Ok(()); }
        let retained = self.app_hibernation_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let manager = match retained {
            Some(manager) => Some(manager),
            None => {
                let queried = crate::native_app_hibernation_internal_client::AppHibernationManagerInternal::get();
                let previous = std::mem::replace(&mut *self.app_hibernation_manager_internal.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner), queried.clone());
                drop(previous);
                queried
            }
        };
        if let Some(manager) = manager {
            let hibernating = manager.is_hibernating_globally(package)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            self.last_hibernation_states.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(package.to_owned(), hibernating);
        }
        Ok(())
    }

    /// Called while ATMS holds its global monitor, after the Starter's FD check. Reverse-list
    /// traversal first prefers the exact caller ActivityRecord and otherwise remembers the most
    /// recent matching UID. A new launch posts IntentStarted on the one Supervisor Looper.
    #[allow(dead_code)] // Requires real Starter/Home and notifyActivityLaunched producers.
    pub(in crate::native_activity_task_manager) fn notify_activity_launching(&self, guard: &ActivityTaskMonitorGuard<'_>,
        intent: Arc<Mutex<ParcelledIntent>>,
        caller: Option<&Arc<dyn ActivityMetricsRecord>>, calling_uid: i32)
        -> Result<Arc<LaunchingState>, HandlerError> {
        let mut existing: Option<Arc<LaunchingState>> = None;
        if calling_uid != IGNORE_CALLER {
            // The ATMS monitor already serializes Java's ArrayList. Release the short Rust
            // storage borrow before asking the actual ActivityRecord for its live UID.
            let active = self.transition_info_list.lock().unwrap().clone();
            for info in active.iter().rev() {
                let (last_activity, launching_state) = {
                    let info = info.lock().unwrap();
                    #[cfg(target_os = "android")]
                    let last = info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .last_launched_activity.clone();
                    #[cfg(not(target_os = "android"))]
                    let last = Arc::clone(&info.last_launched_activity);
                    (last, Arc::clone(&info.launching_state))
                };
                if let Some(caller) = caller {
                    if std::ptr::eq(Arc::as_ptr(caller) as *const (),
                        Arc::as_ptr(&last_activity) as *const ()) {
                        existing = Some(launching_state);
                        break;
                    }
                }
                if existing.is_none() && calling_uid == last_activity.uid() {
                    existing = Some(launching_state);
                }
            }
        }
        if let Some(existing) = existing { return Ok(existing); }
        let launching = Arc::new(LaunchingState::new(guard));
        #[cfg(target_os = "android")]
        native_framework::native_trace_client::trace_begin(native_framework::native_trace_client::TAG_ACTIVITY_MANAGER,
            Some("MetricsLogger:launchObserverNotifyIntentStarted"));
        let posted = self.launch_observers.on_intent_started(intent, launching.start_uptime_ns);
        #[cfg(target_os = "android")]
        if posted.is_ok() { native_framework::native_trace_client::trace_end(native_framework::native_trace_client::TAG_ACTIVITY_MANAGER); }
        let _ = posted?;
        Ok(launching)
    }

    /// Original `abort(LaunchingState, cause)` when no TransitionInfo has been associated.
    /// The associated-transition abort remains with its actual ActivityRecord producer.
    #[allow(dead_code)] // Called by the real notifyActivityLaunched failure path, still WIP.
    pub(in crate::native_activity_task_manager) fn abort_unassociated(&self, guard: &ActivityTaskMonitorGuard<'_>,
        state: &LaunchingState) -> Result<(), HandlerError> {
        state.stop_unassociated_trace(guard);
        #[cfg(target_os = "android")]
        native_framework::native_trace_client::trace_begin(native_framework::native_trace_client::TAG_ACTIVITY_MANAGER,
            Some("MetricsLogger:launchObserverNotifyIntentFailed"));
        let posted = self.launch_observers.on_intent_failed(state.start_uptime_ns);
        #[cfg(target_os = "android")]
        if posted.is_ok() { native_framework::native_trace_client::trace_end(native_framework::native_trace_client::TAG_ACTIVITY_MANAGER); }
        let _ = posted?;
        Ok(())
    }
}

#[cfg(target_os = "android")]
struct DrawCheck {
    logger: Arc<ActivityMetricsLogger>,
    task: Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>,
    activity: Arc<dyn ActivityMetricsRecord>,
}

#[cfg(target_os = "android")]
struct AppTransitionFinished {
    logger: Arc<ActivityMetricsLogger>,
    _service: Arc<crate::native_activity_task_manager::ActivityTaskManagerAuthority>,
    fields: Arc<Mutex<TransitionInfoFields>>,
    snapshot: TransitionInfoSnapshot,
    opaque: bool,
    uptime_ns: i64,
    transition_delay: i32,
    process_state: i32,
    oom_adj: i32,
    hibernating: bool,
}
#[cfg(target_os = "android")]
struct AppTransitionFinishedDispatcher;
#[cfg(target_os = "android")]
impl TypedEventDispatcher<AppTransitionFinished> for AppTransitionFinishedDispatcher {
    fn dispatch(&self, event: AppTransitionFinished) {
        if let Err(failure) = self.try_dispatch(event) { std::panic::panic_any(failure); }
    }
    fn try_dispatch(&self, event: AppTransitionFinished) -> Result<(), CallbackFailure> {
        // Java captures the same TransitionInfo object, not its process-switch
        // and in-task flags. Re-read each at the original Fg execution point.
        if event.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).process_switch {
            event.logger.log_app_transition(&event)?;
        }
        if event.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_task_activity_start {
            let uid = event.snapshot.application.lock().unwrap_or_else(std::sync::PoisonError::into_inner).uid;
            native_framework::native_framework_stats_log_activity::in_task_activity_started(uid,
                event.snapshot.app_start_type(), event.opaque, event.transition_delay,
                event.snapshot.windows_drawn_delay_ms, event.snapshot.timestamp_ns / 1_000_000);
        }
        if matches!(event.snapshot.transition_type, 7 | 8) {
            event.logger.log_app_displayed(&event.snapshot)?;
        }
        Ok(())
    }
}
#[cfg(target_os = "android")]
struct DrawCheckDispatcher;
#[cfg(target_os = "android")]
impl TypedEventDispatcher<DrawCheck> for DrawCheckDispatcher {
    fn dispatch(&self, event: DrawCheck) { self.try_dispatch(event).expect("Activity draw check failed"); }
    fn try_dispatch(&self, event: DrawCheck) -> Result<(), CallbackFailure> {
        event.logger.check_activity_to_be_drawn(event.task.as_ref(), &event.activity)
    }
}

impl ActivityMetricsLaunchObserverRegistry {
    fn posted(result: Result<(), HandlerError>) -> Result<bool, HandlerError> {
        match result {
            Ok(()) => Ok(true),
            Err(HandlerError::QueueClosed) => Ok(false),
            Err(error) => Err(error),
        }
    }
    pub(in crate::native_activity_task_manager) fn new(supervisor_handler: &Handler) -> Self {
        Self { handler: supervisor_handler.create_handler(false, false)
            .typed(Arc::new(Registry::default())) }
    }
    /// AOSP permits duplicate registrations and posts even when already on this Looper.
    pub fn register(&self, observer: Arc<dyn ActivityMetricsLaunchObserver>) -> Result<bool, HandlerError> {
        Self::posted(self.handler.send(Event::Register(observer), MessageOptions::default()))
    }
    /// Removes the first equal observer in registration order, asynchronously.
    pub fn unregister(&self, observer: Arc<dyn ActivityMetricsLaunchObserver>) -> Result<bool, HandlerError> {
        Self::posted(self.handler.send(Event::Unregister(observer), MessageOptions::default()))
    }
    /// Posts the same Intent reference at `notifyActivityLaunching`, before resolution and
    /// before subsequent launched/failed notifications on this Supervisor Looper.
    pub fn on_intent_started(&self, intent: Arc<Mutex<ParcelledIntent>>, id: i64)
        -> Result<bool, HandlerError> {
        Self::posted(self.handler.send(Event::IntentStarted(intent, id), MessageOptions::default()))
    }
    /// Posts the aborted event with the original uptime-nanos launch identifier.
    pub fn on_intent_failed(&self, id: i64) -> Result<bool, HandlerError> {
        Self::posted(self.handler.send(Event::IntentFailed(id), MessageOptions::default()))
    }
    /// ActivityMetricsLogger ingress; not a claim that all Activity launch producers are wired.
    pub fn on_activity_launched(&self, id: i64, component: ComponentName, temperature: i32)
        -> Result<bool, HandlerError> {
        Self::posted(self.handler.send(Event::Launched(id, component, temperature), MessageOptions::default()))
    }
    /// Enqueues the original terminal cancellation on the same Supervisor Looper.
    pub fn on_activity_launch_cancelled(&self, id: i64) -> Result<bool, HandlerError> {
        Self::posted(self.handler.send(Event::LaunchCancelled(id), MessageOptions::default()))
    }
    /// Enqueues the original first-frame completion with the latest activity component.
    pub fn on_activity_launch_finished(&self, id: i64, component: ComponentName,
        timestamp_ns: i64) -> Result<bool, HandlerError> {
        Self::posted(self.handler.send(Event::LaunchFinished(id, component, timestamp_ns),
            MessageOptions::default()))
    }
    /// Enqueues the optional application fully-drawn report without changing launch identity.
    pub fn on_report_fully_drawn(&self, id: i64, timestamp_ns: i64)
        -> Result<bool, HandlerError> {
        Self::posted(self.handler.send(Event::FullyDrawn(id, timestamp_ns),
            MessageOptions::default()))
    }
}

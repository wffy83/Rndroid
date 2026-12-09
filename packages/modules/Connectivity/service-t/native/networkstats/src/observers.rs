// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkStatsObservers' independent lazy HandlerThread and ordered registration, removal,
//! death and sample messages. The service's Handler and recorder histories are not substituted.
#![allow(missing_docs)]

use crate::recorder::EphemeralRecorder;
use binder::SpIBinder;
use native_binder_death::BinderDeathRecipient;
use native_context_sdk::{Context as NativeApplicationContext};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerThread, MessageOptions,
    TypedEventDispatcher, TypedHandler, THREAD_PRIORITY_DEFAULT};
use native_framework::native_network_stats::value::NetworkStats;
use native_network_stats_collection_client::IdentitySet;
use native_network_template_client::NetworkTemplate;
use std::{collections::{BTreeMap, HashMap}, fmt, io,
    sync::{Arc, Mutex, Weak, atomic::{AtomicI32, Ordering}}};

const SYSTEM_UID: i32 = 1000;
const MAX_REQUESTS_PER_UID: i32 = 100;
const MIN_THRESHOLD_BYTES: i64 = 2 * 1024 * 1024;
const MAINLINE_NETWORK_STACK: &str = "android.permission.MAINLINE_NETWORK_STACK";

#[derive(Clone)]
pub struct DataUsageRequest {
    pub request_id: i32,
    pub template: NetworkTemplate,
    pub threshold_bytes: i64,
}

/// The callback's original Binder is used for linkToDeath, even for a same-process manager.
pub trait UsageCallback: Send + Sync {
    fn binder(&self) -> &SpIBinder;
    fn on_threshold_reached(&self, request: &DataUsageRequest) -> Result<(), CallbackFailure>;
    fn on_callback_released(&self, request: &DataUsageRequest) -> Result<(), CallbackFailure>;
}

pub struct StatsContext {
    pub xt_snapshot: NetworkStats,
    pub uid_snapshot: NetworkStats,
    pub active_ifaces: HashMap<Option<Vec<u16>>, IdentitySet>,
    pub active_uid_ifaces: HashMap<Option<Vec<u16>>, IdentitySet>,
    pub current_time_millis: i64,
}

#[derive(Debug)]
pub enum ObserverDispatchError { Thread(io::Error), Handler(CallbackFailure), Send(HandlerError) }
impl fmt::Display for ObserverDispatchError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Thread(e) => e.fmt(out),
            Self::Handler(e) => e.fmt(out),
            Self::Send(e) => e.fmt(out),
        }
    }
}
impl std::error::Error for ObserverDispatchError {}

pub enum ObserverRegistrationError {
    Permission(binder::Status),
    Limit(i32),
    UnsupportedAccessLevel(i32),
    Dispatch(ObserverDispatchError),
    Death(native_binder_death::DeathLinkError),
}
impl fmt::Display for ObserverRegistrationError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Permission(e) => e.fmt(out),
            Self::Limit(uid) => write!(out, "Maximum number of NetworkStats requests reached for uid {uid}"),
            Self::UnsupportedAccessLevel(level) =>
                write!(out, "NetworkStatsObservers access level {level} requires UID history"),
            Self::Dispatch(e) => e.fmt(out),
            Self::Death(e) => e.fmt(out),
        }
    }
}
impl fmt::Debug for ObserverRegistrationError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, out) }
}
impl std::error::Error for ObserverRegistrationError {}

enum Event {
    Register(Arc<RequestInfo>),
    Unregister(i32, i32),
    Update(StatsContext),
}
impl Event {
    fn what(&self) -> i32 {
        match self { Self::Register(_) => 1, Self::Unregister(_, _) => 2, Self::Update(_) => 3 }
    }
}
struct LazyHandler { _thread: HandlerThread, handler: TypedHandler<Event> }
struct ObserverCore {
    handler: Mutex<Option<LazyHandler>>,
    requests: Mutex<BTreeMap<i32, Arc<RequestInfo>>>,
    per_uid: Mutex<HashMap<i32, i32>>,
    next_id: AtomicI32,
}
impl ObserverCore {
    fn handler(self: &Arc<Self>) -> Result<TypedHandler<Event>, ObserverDispatchError> {
        let mut slot = self.handler.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(existing) = slot.as_ref() { return Ok(existing.handler.clone()); }
        let thread = HandlerThread::start("NetworkStatsObservers", THREAD_PRIORITY_DEFAULT)
            .map_err(ObserverDispatchError::Thread)?;
        let queue = thread.looper_queue();
        let typed = Handler::new_on_queue(queue.as_ref()).map_err(ObserverDispatchError::Handler)?
            .typed(Arc::new(ObserverDispatch {
            core: Arc::downgrade(self),
        }));
        *slot = Some(LazyHandler { _thread: thread, handler: typed.clone() });
        Ok(typed)
    }
    fn send(self: &Arc<Self>, event: Event) -> Result<(), ObserverDispatchError> {
        let what = event.what();
        match self.handler()?.send(event, MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(e) => Err(ObserverDispatchError::Send(e)),
        }
    }
    fn unregister(&self, request_id: i32, caller_uid: i32)
        -> Result<(), CallbackFailure> {
        let info = {
            let mut requests = self.requests.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(info) = requests.get(&request_id) else {
                native_log_output::debug(native_log_output::MAIN, "NetworkStatsObservers",
                    &format!("Trying to unregister unknown request {request_id}"));
                return Ok(());
            };
            if caller_uid != SYSTEM_UID && info.calling_uid != caller_uid {
                native_log_output::warning(native_log_output::MAIN, "NetworkStatsObservers",
                    &format!("Caller uid {caller_uid} is not owner of request {request_id}"));
                return Ok(());
            }
            let info = Arc::clone(info);
            requests.remove(&request_id);
            info
        };
        {
            let mut counts = self.per_uid.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let count = counts.get_mut(&info.calling_uid).expect("registered request count");
            *count -= 1;
            if *count == 0 { counts.remove(&info.calling_uid); }
        }
        info.death.unlink(info.callback.binder()).map_err(CallbackFailure::new)?;
        info.callback.on_callback_released(&info.request)
    }
}
struct ObserverDispatch { core: Weak<ObserverCore> }
impl TypedEventDispatcher<Event> for ObserverDispatch {
    fn dispatch(&self, event: Event) {
        if let Err(error) = self.try_dispatch(event) {
            native_log_output::error_record(native_log_output::MAIN,
                "NetworkStatsObservers", &error.to_string());
        }
    }
    fn try_dispatch(&self, event: Event) -> Result<(), CallbackFailure> {
        let Some(core) = self.core.upgrade() else { return Ok(()); };
        match event {
            Event::Register(info) => {
                core.requests.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(info.request.request_id, info);
                Ok(())
            }
            Event::Unregister(request_id, uid) => core.unregister(request_id, uid),
            Event::Update(context) => {
                let requests: Vec<_> = core.requests.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .values().cloned().collect();
                for info in requests { info.update_stats(&context)?; }
                Ok(())
            }
        }
    }
}
struct RequestInfo {
    request: DataUsageRequest,
    callback: Arc<dyn UsageCallback>,
    calling_uid: i32,
    #[allow(dead_code)] calling_pid: i32,
    #[allow(dead_code)] calling_package: String,
    #[allow(dead_code)] access_level: i32,
    death: BinderDeathRecipient,
    recorder: Mutex<Option<EphemeralRecorder>>,
}
impl RequestInfo {
    fn update_stats(&self, context: &StatsContext) -> Result<(), CallbackFailure> {
        let mut recorder = self.recorder.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if recorder.is_none() {
            *recorder = Some(EphemeralRecorder::new());
            recorder.as_mut().expect("just assigned").record_snapshot(
                Some(context.xt_snapshot.clone()), &context.active_ifaces,
                context.current_time_millis).map_err(CallbackFailure::new)?;
            return Ok(());
        }
        let recording = recorder.as_mut().expect("existing recorder");
        recording.record_snapshot(Some(context.xt_snapshot.clone()), &context.active_ifaces,
            context.current_time_millis).map_err(CallbackFailure::new)?;
        let total = recording.since_boot().summary_total(&self.request.template)
            .map_err(CallbackFailure::new)?;
        if total.rx_bytes.wrapping_add(total.tx_bytes) > self.request.threshold_bytes {
            *recorder = Some(EphemeralRecorder::new());
            drop(recorder);
            self.callback.on_threshold_reached(&self.request)?;
        }
        Ok(())
    }
}

pub struct NetworkStatsObservers { core: Arc<ObserverCore> }
impl NetworkStatsObservers {
    pub fn new() -> Self {
        Self { core: Arc::new(ObserverCore { handler: Mutex::new(None),
            requests: Mutex::new(BTreeMap::new()), per_uid: Mutex::new(HashMap::new()),
            next_id: AtomicI32::new(0) }) }
    }
    #[allow(clippy::too_many_arguments)] // Original register receives these caller/identity values together.
    pub fn register(&self, context: &NativeApplicationContext, input: DataUsageRequest,
        callback: Arc<dyn UsageCallback>, calling_pid: i32, calling_uid: i32,
        calling_package: String, access_level: i32)
        -> Result<DataUsageRequest, ObserverRegistrationError> {
        // DEVICE is the reached NPMS branch. USER/DEFAULT need the independent UID-history
        // aggregation and cannot be substituted with the network-total implementation.
        if access_level != 3 {
            return Err(ObserverRegistrationError::UnsupportedAccessLevel(access_level));
        }
        let privileged = context.check_permission(Some(MAINLINE_NETWORK_STACK),
            std::process::id() as i32, calling_uid)
            .map_err(|error| ObserverRegistrationError::Permission(error.into_status()))? == 0;
        let threshold = if privileged { input.threshold_bytes }
            else { input.threshold_bytes.max(MIN_THRESHOLD_BYTES) };
        if threshold > input.threshold_bytes {
            native_log_output::warning(native_log_output::MAIN, "NetworkStatsObservers",
                &format!("Threshold was too low; overriding to {threshold} bytes"));
        }
        let request = DataUsageRequest {
            request_id: self.core.next_id.fetch_add(1, Ordering::SeqCst).wrapping_add(1),
            template: input.template, threshold_bytes: threshold,
        };
        let weak = Arc::downgrade(&self.core);
        let on_death_request = request.clone();
        let on_death_callback = Arc::clone(&callback);
        let death = BinderDeathRecipient::new_fallible(move |_| {
            if let Some(core) = weak.upgrade() {
                core.send(Event::Unregister(on_death_request.request_id, SYSTEM_UID))
                    .map_err(CallbackFailure::new)?;
            }
            on_death_callback.on_callback_released(&on_death_request)
        });
        match death.link(callback.binder()) {
            Ok(()) => {}
            Err(error) if error.is_remote_failure() => {
                self.core.send(Event::Unregister(request.request_id, SYSTEM_UID))
                    .map_err(ObserverRegistrationError::Dispatch)?;
                callback.on_callback_released(&request)
                    .map_err(|_| ObserverRegistrationError::Death(error))?;
            }
            Err(error) => return Err(ObserverRegistrationError::Death(error)),
        }
        let info = Arc::new(RequestInfo { request: request.clone(), callback,
            calling_uid, calling_pid, calling_package, access_level, death,
            recorder: Mutex::new(None) });
        {
            let mut counts = self.core.per_uid.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let count = counts.entry(calling_uid).or_default();
            if *count >= MAX_REQUESTS_PER_UID {
                return Err(ObserverRegistrationError::Limit(calling_uid));
            }
            *count += 1;
        }
        self.core.send(Event::Register(info)).map_err(ObserverRegistrationError::Dispatch)?;
        Ok(request)
    }
    pub fn unregister(&self, request_id: i32, calling_uid: i32)
        -> Result<(), ObserverDispatchError> {
        self.core.send(Event::Unregister(request_id, calling_uid))
    }
    pub fn update_stats(&self, context: StatsContext) -> Result<(), ObserverDispatchError> {
        self.core.send(Event::Update(context))
    }
}
impl Default for NetworkStatsObservers { fn default() -> Self { Self::new() } }

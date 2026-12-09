// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/job/controllers/ConnectivityController.java
// Copyright (C) 2014 The Android Open Source Project

//! Original ConnectivityController constructor, ordinary tracking and UID default callbacks.
//! Registrations use the same CM/CS authority; live NetworkAgent/capability matching remains
//! explicitly unfinished, not evidence of an absent network or a satisfied constraint.

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;

use crate::native_job_store::{service::{JobSchedulerService, ServiceError}, StoredJob};
use native_framework::native_activity_thread_runtime::{NativeApplicationContext,
    NativeContextConnectivityManager, NativeContextNetworkPolicyManager};
use native_framework::native_arrays::stable_sort_by;
use crate::native_appscheduling_thread::AppSchedulingModuleThread;
use native_connectivity_manager_client::{NetworkCallback, NetworkCallbackHandle};
use native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use native_network_client::Network;
use native_network_policy_manager_client::{NetworkPolicyListener,
    NetworkPolicyListenerHandle, WeakNetworkPolicyManager};
use crate::native_network_policy_manager_internal::NetworkPolicyManagerInternal;
use native_network_request_client::{NetworkCapabilities, NetworkRequestBuilder};
use native_framework::native_connectivity_manager::{
    self as manager_owner, DefaultNetworkCallback, DefaultNetworkCallbackHandle};
use std::{collections::BTreeMap, io, sync::{atomic::{AtomicI64, Ordering}, Arc, Mutex, Weak}};

enum CcAction {
    UpdateAll { allow_throttle: bool },
    Adjust,
    DataSaverToggled,
    UidPoliciesChanged { uid: i32, status: i32 },
}

// A queued Message retains its original controller state until dispatch, independent of the
// service table's lifetime. The Handler dispatcher itself holds no owner, so no Arc cycle forms.
struct CcMessage {
    owner: Arc<ConnectivityCore>,
    action: CcAction,
}

fn missing_owner() -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::BrokenPipe,
        "ConnectivityController callback after owner release"))
}

struct CcDispatcher;
impl TypedEventDispatcher<CcMessage> for CcDispatcher {
    fn dispatch(&self, event: CcMessage) {
        self.try_dispatch(event).expect("ConnectivityController Handler failed");
    }
    fn try_dispatch(&self, event: CcMessage) -> Result<(), CallbackFailure> {
        event.owner.handle_message(event.action)
    }
}

struct AllNetworksCallback(Arc<ConnectivityCore>);
impl NetworkCallback for AllNetworksCallback {
    fn on_available(&self, _network: Network) -> Result<(), CallbackFailure> {
        // Original override only logs; CM base callback immediately follows with capabilities.
        let _ = &self.0;
        Ok(())
    }
    fn on_capabilities_changed(&self, _network: Network,
        _capabilities: NetworkCapabilities) -> Result<(), CallbackFailure> {
        let _ = &self.0;
        Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
            "ConnectivityController live network capabilities/UID callbacks not paired")))
    }
    fn on_lost(&self, _network: Network) -> Result<(), CallbackFailure> {
        let _ = &self.0;
        Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
            "ConnectivityController live network loss/UID callbacks not paired")))
    }
}

struct PolicyCallback(Arc<ConnectivityCore>);
impl NetworkPolicyListener for PolicyCallback {
    fn on_restrict_background_changed(&self, _restrict: bool)
        -> Result<(), CallbackFailure> {
        self.0.post(CcAction::DataSaverToggled)
    }
    fn on_uid_policies_changed(&self, uid: i32, _policies: i32)
        -> Result<(), CallbackFailure> {
        let owner = &self.0;
        // Query the exact manager selected during construction, before posting the message.
        // Its Context cache is rooted by the already-published JobSchedulerInternal even if
        // NPMS registration fails after CM registration. A strong lease here would cycle via
        // NPMS Service -> registered listener -> this callback -> framework manager.
        let policy_manager = owner.policy_manager.as_ref()
            .and_then(WeakNetworkPolicyManager::upgrade)
            .ok_or_else(missing_owner)?;
        let status = policy_manager
            .get_restrict_background_status(uid)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        owner.post(CcAction::UidPoliciesChanged { uid, status })
    }
}

// The registration callbacks retain this original controller's live handling state, not a
// weak-upgrade facade. It does not own either callback handle, avoiding an Arc handle cycle.
struct ConnectivityCore {
    service: Weak<JobSchedulerService>,
    policy_manager: Option<WeakNetworkPolicyManager>,
    handler: TypedHandler<CcMessage>,
    tracked: Mutex<BTreeMap<usize, StoredJob>>,
    background_metered_allowed: Mutex<BTreeMap<i32, bool>>,
    manager: native_connectivity_manager_client::ConnectivityManager,
    uid_stats: Mutex<BTreeMap<i32, UidStats>>,
    callbacks: Mutex<BTreeMap<i32, UidCallbackEntry>>,
    pool: Mutex<Vec<UidCallbackEntry>>,
    sorted: Mutex<Vec<i32>>,
    last_adjust: AtomicI64,
    last_update: AtomicI64,
    // Actual constructor state. A live NetworkAgent/capability producer is still unpaired.
    available: Mutex<BTreeMap<i32, NetworkCapabilities>>,
    requested_whitelist: Mutex<BTreeMap<i32, BTreeMap<usize, StoredJob>>>,
}

/// One original controller instance retained in JobSchedulerService.mControllers.
pub(crate) struct ConnectivityController {
    core: Arc<ConnectivityCore>,
    _conn_manager: NativeContextConnectivityManager,
    _policy_manager: Option<NativeContextNetworkPolicyManager>,
    _policy_internal: Option<NetworkPolicyManagerInternal>,
    _network_callback: NetworkCallbackHandle,
    _policy_listener: NetworkPolicyListenerHandle,
}

impl ConnectivityController {
    pub(crate) fn new(service: &Arc<JobSchedulerService>, context: NativeApplicationContext,
        app_thread: &AppSchedulingModuleThread) -> Result<Arc<Self>, ServiceError> {
        let queue = app_thread.queue().ok_or(ServiceError::Incomplete(
            "ConnectivityController AppSchedulingModuleThread Looper"))?;
        // Original ordering: construct CcHandler, retrieve the three managers, construct the
        // clear-capabilities request, register CM first, then register NPMS listener.
        let conn_manager = context.connectivity_manager()
            .map_err(ServiceError::Connectivity)?
            .ok_or(ServiceError::Incomplete("ConnectivityController ConnectivityManager"))?;
        let policy_manager = context.network_policy_manager()
            .map_err(ServiceError::Connectivity)?;
        let policy_internal = NetworkPolicyManagerInternal::get();
        let core = Arc::new(ConnectivityCore {
            service: Arc::downgrade(service),
            policy_manager: policy_manager.as_ref().map(NativeContextNetworkPolicyManager::downgrade),
            handler: queue.create_handler(false, false)
                .typed(Arc::new(CcDispatcher)),
            tracked: Mutex::new(BTreeMap::new()),
            background_metered_allowed: Mutex::new(BTreeMap::new()),
            manager: conn_manager.as_manager().clone(),
            uid_stats: Mutex::new(BTreeMap::new()),
            callbacks: Mutex::new(BTreeMap::new()), pool: Mutex::new(Vec::new()),
            sorted: Mutex::new(Vec::new()), last_adjust: AtomicI64::new(0),
            last_update: AtomicI64::new(0), available: Mutex::new(BTreeMap::new()),
            requested_whitelist: Mutex::new(BTreeMap::new()),
        });
        let owner = Arc::new(Self {
            core: Arc::clone(&core),
            _conn_manager: conn_manager.clone(),
            _policy_manager: policy_manager.clone(),
            _policy_internal: policy_internal,
            _network_callback: NetworkCallbackHandle::new(
                Arc::new(AllNetworksCallback(Arc::clone(&core)))),
            _policy_listener: NetworkPolicyListenerHandle::new(
                Arc::new(PolicyCallback(core))),
        });
        let mut builder = NetworkRequestBuilder::new();
        builder.clear_capabilities();
        let request = builder.build();
        conn_manager.register_network_callback(&request, &owner._network_callback)
            .map_err(ServiceError::Connectivity)?;
        // A failed second registration does not roll back CM's static callback map or the
        // service-side LISTEN request: original constructor had no catch/unregister here.
        let policy_manager = policy_manager.as_ref().ok_or(ServiceError::Incomplete(
            "ConnectivityController NetworkPolicyManager"))?;
        policy_manager.register_listener(&owner._policy_listener)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
            .map_err(ServiceError::Connectivity)?;
        Ok(owner)
    }

    pub(crate) fn on_battery_state_changed(&self) -> Result<(), ServiceError> {
        self.core.post(CcAction::UpdateAll { allow_throttle: false })
            .map_err(ServiceError::Connectivity)
    }
}

impl ConnectivityCore {
    fn post(self: &Arc<Self>, action: CcAction) -> Result<(), CallbackFailure> {
        let message = CcMessage { owner: Arc::clone(self), action };
        let what = match &message.action {
            CcAction::UpdateAll { .. } => 1, CcAction::Adjust => 0,
            CcAction::DataSaverToggled => 2, CcAction::UidPoliciesChanged { .. } => 3,
        };
        match self.handler.send(message, MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // original sendToTarget false
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn handle_message(self: &Arc<Self>, event: CcAction) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(missing_owner)?;
        let _job_lock = service.job_monitor().enter();
        match event {
            CcAction::Adjust => return self.adjust_callbacks(&service)
                .map_err(ServiceError::into_callback_failure),
            CcAction::UpdateAll { allow_throttle } => {
                let now = native_system_clock_client::elapsed_realtime();
                let remaining = self.last_update.load(Ordering::Relaxed)
                    .wrapping_add(service.connectivity_update_interval()).wrapping_sub(now);
                if allow_throttle && remaining > 0 {
                    return self.post_delayed(CcAction::UpdateAll { allow_throttle: true },
                        remaining as u64);
                }
                self.handler.handler().remove_messages(1);
                self.update_tracked(&service, -1).map_err(ServiceError::into_callback_failure)?;
                self.last_update.store(native_system_clock_client::elapsed_realtime(), Ordering::Relaxed);
                return Ok(());
            },
            CcAction::DataSaverToggled => {
                self.handler.handler().remove_messages(2);
                self.background_metered_allowed.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).clear();
            },
            CcAction::UidPoliciesChanged { uid, status } => {
                let allowed = status != 3; // RESTRICT_BACKGROUND_STATUS_ENABLED
                let changed = {
                    let mut allowed_by_uid = self.background_metered_allowed.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if allowed_by_uid.get(&uid).copied().unwrap_or(false) == allowed { false }
                    else { allowed_by_uid.insert(uid, allowed); true }
                };
                if changed { self.update_tracked(&service, uid)
                    .map_err(ServiceError::into_callback_failure)?; }
                return Ok(());
            }
        }
        self.update_tracked(&service, -1).map_err(ServiceError::into_callback_failure)
    }
}

impl ConnectivityCore {
    fn adjust_callbacks(self: &Arc<Self>, service: &Arc<JobSchedulerService>)
        -> Result<(), ServiceError> {
        self.handler.handler().remove_messages(0);
        if cc_lock(&self.uid_stats).len() == cc_lock(&self.callbacks).len() { return Ok(()); }
        let now = native_system_clock_client::elapsed_realtime();
        if now.wrapping_sub(self.last_adjust.load(Ordering::Relaxed)) < 1_000 {
            self.post_delayed(CcAction::Adjust, 1_000).map_err(ServiceError::Connectivity)?;
            return Ok(());
        }
        self.last_adjust.store(now, Ordering::Relaxed);
        cc_lock(&self.sorted).clear();
        let uids = cc_lock(&self.uid_stats).keys().copied().collect::<Vec<_>>();
        for uid in uids {
            let jobs = cc_lock(&self.tracked).values().filter(|job| job.source_uid == uid)
                .cloned().collect::<Vec<_>>();
            if jobs.is_empty() { self.unregister_uid(service, uid)?; continue; }
            let updated = cc_lock(&self.uid_stats).get(&uid).expect("existing UID").updated;
            if updated.wrapping_add(30_000) < now {
                {
                    let mut all_stats = cc_lock(&self.uid_stats);
                    let stats = all_stats.get_mut(&uid).expect("existing UID");
                    stats.earliest = i64::MAX; stats.earliest_ej = i64::MAX;
                    stats.earliest_uij = i64::MAX; stats.ready = 0; stats.available = 0;
                    stats.ejs = 0; stats.uijs = 0;
                }
                for job in jobs {
                    let fields = job.info.fields();
                    let runtime = cc_lock(&job.runtime).as_ref().ok_or(ServiceError::Order(
                        "Connectivity JobStatus runtime for callback priority"))?.clone();
                    let expedited = fields.flags & (1 << 4) != 0
                        && runtime.expedited_quota_approved && runtime.expedited_tare_approved
                        || runtime.started_as_expedited_job;
                    let user_initiated = fields.flags & (1 << 5) != 0
                        && job.internal_flags & 6 == 0;
                    if service.would_be_ready_with_constraint(&job, crate::native_job_store::job_status::CONNECTIVITY)? {
                        cc_lock(&self.uid_stats).get_mut(&uid).expect("existing UID").ready += 1;
                        if self.network_available()? {
                            cc_lock(&self.uid_stats).get_mut(&uid).expect("existing UID").available += 1;
                        }
                        let mut all_stats = cc_lock(&self.uid_stats);
                        let stats = all_stats.get_mut(&uid).expect("existing UID");
                        stats.earliest = stats.earliest.min(runtime.enqueue_time);
                        if expedited { stats.earliest_ej = stats.earliest_ej.min(runtime.enqueue_time); }
                        else if user_initiated {
                            stats.earliest_uij = stats.earliest_uij.min(runtime.enqueue_time);
                        }
                    }
                    let mut all_stats = cc_lock(&self.uid_stats);
                    let stats = all_stats.get_mut(&uid).expect("existing UID");
                    if expedited { stats.ejs += 1; } else if user_initiated { stats.uijs += 1; }
                }
                cc_lock(&self.uid_stats).get_mut(&uid).expect("existing UID").updated = now;
            }
            cc_lock(&self.sorted).push(uid);
        }
        let stats = cc_lock(&self.uid_stats).clone();
        let mut sorted = cc_lock(&self.sorted).clone();
        stable_sort_by(&mut sorted, |left, right| {
            let left = &stats[left]; let right = &stats[right];
            let priority = |left: bool, right: bool| right.cmp(&left);
            priority(!left.running.is_empty(), !right.running.is_empty())
                .then(priority(left.ready > 0, right.ready > 0))
                .then(priority(left.available > 0, right.available > 0))
                .then(priority(left.bias >= 40, right.bias >= 40))
                .then(priority(left.uijs > 0, right.uijs > 0))
                .then(priority(left.ejs > 0, right.ejs > 0))
                .then(priority(left.bias >= 35, right.bias >= 35))
                .then(left.earliest_uij.cmp(&right.earliest_uij))
                .then(left.earliest_ej.cmp(&right.earliest_ej))
                .then(right.bias.cmp(&left.bias)).then(left.earliest.cmp(&right.earliest))
        });
        *cc_lock(&self.sorted) = sorted.clone();
        let mut changed = Vec::new();
        for (index, uid) in sorted.into_iter().enumerate().rev() {
            if index >= 125 {
                if self.unregister_uid(service, uid)? {
                    changed.extend(cc_lock(&self.tracked).values()
                        .filter(|job| job.source_uid == uid).cloned());
                }
            } else if !cc_lock(&self.callbacks).contains_key(&uid) { self.register_uid(uid)?; }
        }
        service.on_controller_jobs_changed(changed)
    }
}

fn cc_lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
#[derive(Clone, Default)]
struct UidStats {
    running: BTreeMap<usize, StoredJob>, ready: i32, available: i32, bias: i32,
    ejs: i32, uijs: i32, earliest: i64, earliest_ej: i64, earliest_uij: i64, updated: i64,
}
struct UidCallbackState { uid: i32, network: Option<Network>, blocked: i32 }
struct UidCallback { owner: Weak<ConnectivityCore>, fields: Mutex<UidCallbackState> }
#[derive(Clone)]
struct UidCallbackEntry { target: Arc<UidCallback>, handle: DefaultNetworkCallbackHandle }
impl DefaultNetworkCallback for UidCallback {
    fn on_available(&self, _network: Network) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_blocked_status_changed(&self, network: Network, reasons: i32)
        -> Result<(), CallbackFailure> {
        let uid = cc_lock(&self.fields).uid;
        if uid == -10_000 { return Ok(()); }
        let owner = self.owner.upgrade().ok_or_else(missing_owner)?;
        let service = owner.service.upgrade().ok_or_else(missing_owner)?;
        let _monitor = service.job_monitor().enter();
        { let mut fields = cc_lock(&self.fields); fields.network = Some(network); fields.blocked = reasons; }
        owner.update_tracked(&service, uid).map_err(ServiceError::into_callback_failure)
    }
    fn on_lost(&self, network: Network) -> Result<(), CallbackFailure> {
        let uid = cc_lock(&self.fields).uid;
        if uid == -10_000 { return Ok(()); }
        let owner = self.owner.upgrade().ok_or_else(missing_owner)?;
        let service = owner.service.upgrade().ok_or_else(missing_owner)?;
        let _monitor = service.job_monitor().enter();
        let changed = {
            let mut fields = cc_lock(&self.fields);
            if fields.network.as_ref() == Some(&network) { fields.network = None; true } else { false }
        };
        if changed {
            owner.update_tracked(&service, uid).map_err(ServiceError::into_callback_failure)?;
            owner.post_delayed(CcAction::Adjust, 1_000)?;
        }
        Ok(())
    }
}
impl ConnectivityController {
    pub(crate) fn track_job(&self, service: &JobSchedulerService, job: &StoredJob)
        -> Result<(), ServiceError> {
        if job.info.required_network().is_none() { return Ok(()); }
        cc_lock(&self.core.uid_stats).entry(job.source_uid).or_default();
        if service.would_be_ready_with_constraint(job, crate::native_job_store::job_status::CONNECTIVITY)? {
            cc_lock(&self.core.uid_stats).get_mut(&job.source_uid).expect("created UidStats").ready += 1;
        }
        cc_lock(&self.core.tracked).insert(Arc::as_ptr(&job.runtime) as usize, job.clone());
        cc_lock(&job.runtime).as_mut().ok_or(ServiceError::Order(
            "JobStatus runtime before Connectivity tracking"))?.tracking_controllers |= 1 << 1;
        self.core.update_constraint(service, job)?;
        Ok(())
    }
    pub(crate) fn stop_job(&self, job: &StoredJob) -> Result<(), ServiceError> {
        let tracked = {
            let mut runtime = cc_lock(&job.runtime);
            let runtime = runtime.as_mut().ok_or(ServiceError::Order(
                "JobStatus runtime before Connectivity removal"))?;
            let tracked = runtime.tracking_controllers & (1 << 1) != 0;
            runtime.tracking_controllers &= !(1 << 1);
            tracked
        };
        if !tracked { return Ok(()); }
        let identity = Arc::as_ptr(&job.runtime) as usize;
        cc_lock(&self.core.tracked).remove(&identity);
        { let mut stats = cc_lock(&self.core.uid_stats);
            let stats = stats.entry(job.source_uid).or_default();
            stats.ready -= 1; stats.running.remove(&identity); }
        self.core.revoke_exception(job)?;
        self.core.post(CcAction::Adjust).map_err(ServiceError::Connectivity)
    }
    pub(crate) fn prepare_for_execution(&self, job: &StoredJob) -> Result<(), ServiceError> {
        if job.info.required_network().is_some() {
            cc_lock(&self.core.uid_stats).entry(job.source_uid).or_default().running
                .insert(Arc::as_ptr(&job.runtime) as usize, job.clone());
        }
        Ok(())
    }
    pub(crate) fn unprepare_from_execution(&self, job: &StoredJob) -> Result<(), ServiceError> {
        if job.info.required_network().is_some() {
            cc_lock(&self.core.uid_stats).entry(job.source_uid).or_default().running
                .remove(&(Arc::as_ptr(&job.runtime) as usize));
            self.core.post(CcAction::Adjust).map_err(ServiceError::Connectivity)?;
        }
        Ok(())
    }
    pub(crate) fn evaluate_state(&self, job: &StoredJob) -> Result<(), ServiceError> {
        if job.info.required_network().is_none() { return Ok(()); }
        let service = self.core.service.upgrade().ok_or(ServiceError::Order(
            "Connectivity service before evaluateState"))?;
        if service.would_be_ready_with_constraint(job, crate::native_job_store::job_status::CONNECTIVITY)?
            && self.core.network_available()? {
            return Err(ServiceError::Incomplete(
                "Connectivity live-network matching and standby exception"));
        }
        self.core.revoke_exception(job)
    }

    pub(crate) fn reevaluate_uid(&self, uid: i32) -> Result<(), ServiceError> {
        let mut jobs: Vec<_> = cc_lock(&self.core.tracked).values()
            .filter(|job| job.source_uid == uid).cloned().collect();
        let identity_hash = |job: &StoredJob| (Arc::as_ptr(&job.runtime) as usize >> 3) & 0x7fff_ffff;
        stable_sort_by(&mut jobs, |left, right| identity_hash(left).cmp(&identity_hash(right)));
        for job in jobs.iter().rev() {
            self.evaluate_state(job)?;
        }
        Ok(())
    }
}
impl ConnectivityCore {
    fn post_delayed(self: &Arc<Self>, action: CcAction, delay: u64) -> Result<(), CallbackFailure> {
        let what = match &action { CcAction::Adjust => 0, CcAction::UpdateAll { .. } => 1,
            CcAction::DataSaverToggled => 2, CcAction::UidPoliciesChanged { .. } => 3 };
        match self.handler.send_delayed(CcMessage { owner: self.clone(), action }, delay,
            MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn register_pending(self: &Arc<Self>) -> Result<(), ServiceError> {
        let count = cc_lock(&self.callbacks).len();
        let sorted = cc_lock(&self.sorted).clone();
        if sorted.len() < count {
            native_log_wtf::wtf_message(native_log_wtf::SYSTEM, "JobScheduler.Connectivity",
                "There are more registered callbacks than sorted UIDs")
                .map_err(|error| ServiceError::Connectivity(error.into_callback_failure()))?;
        }
        for uid in sorted.into_iter().take(125).skip(count) { self.register_uid(uid)?; }
        Ok(())
    }
    fn register_uid(self: &Arc<Self>, uid: i32) -> Result<(), ServiceError> {
        let entry = cc_lock(&self.pool).pop().unwrap_or_else(|| {
            let target = Arc::new(UidCallback { owner: Arc::downgrade(self),
                fields: Mutex::new(UidCallbackState { uid: -10_000, network: None, blocked: 0 }) });
            UidCallbackEntry { handle: DefaultNetworkCallbackHandle::new(target.clone()), target }
        });
        { let mut fields = cc_lock(&entry.target.fields); fields.uid = uid; fields.network = None; }
        cc_lock(&self.callbacks).insert(uid, entry.clone());
        // Original publication precedes the call: failure retains that prefix, no rollback.
        manager_owner::register_default_network_callback_for_uid(
            &self.manager, uid, &entry.handle, self.handler.handler()).map_err(ServiceError::Connectivity)
    }
    fn update_constraint(self: &Arc<Self>, service: &JobSchedulerService, job: &StoredJob)
        -> Result<bool, ServiceError> {
        let entry = cc_lock(&self.callbacks).get(&job.source_uid).cloned();
        let Some(entry) = entry else {
            { let mut sorted = cc_lock(&self.sorted);
                if !sorted.contains(&job.source_uid) { sorted.push(job.source_uid); } }
            if cc_lock(&self.callbacks).len() >= 125 {
                self.post(CcAction::Adjust).map_err(ServiceError::Connectivity)?;
            } else { self.register_pending()?; }
            return service.set_job_constraint(job, crate::native_job_store::job_status::CONNECTIVITY,
                native_system_clock_client::elapsed_realtime(), false);
        };
        let (network, blocked) = {
            let fields = cc_lock(&entry.target.fields);
            (fields.network.clone(), fields.blocked)
        };
        let bias = cc_lock(&self.uid_stats).get(&job.source_uid).map_or(0, |stats| stats.bias);
        let fields = job.info.fields();
        let foreground = bias >= 30 || fields.flags & 1 != 0;
        let user_initiated = fields.flags & (1 << 5) != 0 && job.internal_flags & 6 == 0;
        let unbypassable = if foreground || user_initiated { !(7 | (1 << 16) | (1 << 17)) }
        else {
            let runtime = cc_lock(&job.runtime);
            let runtime = runtime.as_ref().ok_or(ServiceError::Order(
                "JobStatus runtime for default network blocked reasons"))?;
            if fields.flags & (1 << 4) != 0 && runtime.expedited_quota_approved
                && runtime.expedited_tare_approved || runtime.started_as_expedited_job { !7 }
            else { -1 }
        };
        if blocked & unbypassable == 0 && network.is_some() {
            return Err(ServiceError::Incomplete(
                "ConnectivityController live default network capabilities/matching"));
        }
        // This is the real null callback field, not an inference about host connectivity.
        service.set_job_constraint(job, crate::native_job_store::job_status::CONNECTIVITY,
            native_system_clock_client::elapsed_realtime(), false)
    }
    fn update_tracked(self: &Arc<Self>, service: &Arc<JobSchedulerService>, uid: i32)
        -> Result<(), ServiceError> {
        let callbacks = cc_lock(&self.callbacks).keys().copied().collect::<Vec<_>>();
        let jobs = cc_lock(&self.tracked).values().filter(|job|
            (uid == -1 || job.source_uid == uid) && callbacks.contains(&job.source_uid))
            .cloned().collect::<Vec<_>>();
        let mut changed = Vec::new();
        for job in jobs { if self.update_constraint(service, &job)? { changed.push(job); } }
        service.on_controller_jobs_changed(changed)
    }
    fn network_available(&self) -> Result<bool, ServiceError> {
        if cc_lock(&self.available).is_empty() { Ok(false) } // original loop has no entries
        else { Err(ServiceError::Incomplete("Connectivity live-network isSatisfied")) }
    }
    fn revoke_exception(&self, job: &StoredJob) -> Result<(), ServiceError> {
        {
            let mut whitelist = cc_lock(&self.requested_whitelist);
            let Some(jobs) = whitelist.get_mut(&job.source_uid) else { return Ok(()); };
            if jobs.remove(&(Arc::as_ptr(&job.runtime) as usize)).is_none() || !jobs.is_empty() {
                return Ok(());
            }
        }
        Err(ServiceError::Incomplete("NPM revoke live standby exception"))
    }
    fn unregister_uid(self: &Arc<Self>, service: &JobSchedulerService, uid: i32)
        -> Result<bool, ServiceError> {
        let entry = cc_lock(&self.callbacks).remove(&uid);
        let Some(entry) = entry else { return Ok(false); };
        manager_owner::unregister_default_network_callback(&self.manager, &entry.handle)
            .map_err(ServiceError::Connectivity)?;
        { let mut pool = cc_lock(&self.pool); if pool.len() < 125 { pool.push(entry.clone()); } }
        { let mut fields = cc_lock(&entry.target.fields); fields.network = None; fields.uid = -10_000; }
        let jobs = cc_lock(&self.tracked).values().filter(|job| job.source_uid == uid)
            .cloned().collect::<Vec<_>>();
        let now = native_system_clock_client::elapsed_realtime();
        let mut changed = false;
        for job in jobs {
            changed |= service.set_job_constraint(&job, crate::native_job_store::job_status::CONNECTIVITY, now, false)?;
        }
        Ok(changed)
    }
}

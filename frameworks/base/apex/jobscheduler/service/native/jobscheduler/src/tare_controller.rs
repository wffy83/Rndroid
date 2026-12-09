// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/job/controllers/TareController.java
// Copyright (C) 2021 The Android Open Source Project

//! TareController's original bill identity, listener and per-JobStatus tracking.
//!
//! A disabled TARE mode short-circuits affordability reads, not listener registration. IRS
//! retains the one listener and the original bill object for each new job/bill association.

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
use crate::native_job_store::{job_status::TARE_WEALTH, service::{JobSchedulerService, ServiceError},
    StoredJob};
use crate::native_tare_service::{ActionBill, AffordabilityChangeCallback,
    AffordabilityChangeListener, AnticipatedAction, EconomyManagerInternal};
use crate::native_appscheduling_thread::AppSchedulingModuleThread;
use native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions,
    TypedEventDispatcher};
use native_system_clock_client::elapsed_realtime;
use std::{collections::{BTreeMap, BTreeSet}, sync::{Arc, Mutex, Weak}};

const ACTION_PREFIX: i32 = 0x6000_0000;
const DEMOTED_BY_USER: i32 = 1 << 1;
const DEMOTED_SYSTEM_UIJ: i32 = 1 << 2;
const FLAG_EXPEDITED: i32 = 1 << 4;
const FLAG_USER_INITIATED: i32 = 1 << 5;

fn start_bill(start_action: i32, run_action: i32, duration_ms: i64) -> ActionBill {
    ActionBill::new(&[
        AnticipatedAction { action_id: ACTION_PREFIX | start_action,
            num_instantaneous_calls: 1, ongoing_duration_ms: 0 },
        AnticipatedAction { action_id: ACTION_PREFIX | run_action,
            num_instantaneous_calls: 0, ongoing_duration_ms: duration_ms },
    ])
}

struct BillTrack { bill: ActionBill, jobs: BTreeMap<usize, StoredJob> }

fn job_identity(job: &StoredJob) -> usize { Arc::as_ptr(&job.runtime) as usize }

#[derive(Default)]
struct TareState {
    enabled: bool,
    registered: BTreeMap<(i32, String), Vec<BillTrack>>,
    affordability: BTreeMap<(i32, String), Vec<(ActionBill, bool)>>,
    top_started: BTreeSet<usize>,
}

struct AffordabilityCallback(Weak<TareController>);
impl AffordabilityChangeCallback for AffordabilityCallback {
    fn on_affordability_changed(&self, user: i32, package: &str, bill: &ActionBill,
        can_afford: bool) -> Result<(), CallbackFailure> {
        self.0.upgrade().map_or(Ok(()), |owner|
            owner.on_affordability_changed(user, package, bill, can_afford)
                .map_err(CallbackFailure::new))
    }
}

struct ModeDispatcher(Arc<TareController>);
impl TypedEventDispatcher<()> for ModeDispatcher {
    fn dispatch(&self, message: ()) {
        self.try_dispatch(message).expect("TareController queued mode reevaluation failed");
    }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        self.0.reevaluate_mode().map_err(CallbackFailure::new)
    }
}

/// The single TareController at mControllers[12], retaining the same callback identity and
/// canonical start bills for every restored JobStatus in the service's original JobStore.
pub(crate) struct TareController {
    service: Weak<JobSchedulerService>,
    economy: Option<EconomyManagerInternal>,
    listener: AffordabilityChangeListener,
    bills: [ActionBill; 5],
    running_bills: [ActionBill; 5],
    state: Mutex<TareState>,
}

impl TareController {
    pub(crate) fn new(service: &Arc<JobSchedulerService>) -> Arc<Self> {
        Arc::new_cyclic(|weak| Self {
            service: Arc::downgrade(service),
            // Java's constructor retains a nullable LocalService; ConstantsObserver.start
            // reaches and requires it earlier than the first phase-600 bill registration.
            economy: EconomyManagerInternal::get(),
            listener: AffordabilityChangeListener::new(Arc::new(
                AffordabilityCallback(weak.clone()))),
            // MIN/LOW affordability is intentionally priced using DEFAULT actions; only
            // their ongoing note uses the MIN/LOW action ID in the original controller.
            bills: [start_bill(4, 5, 120_000), start_bill(4, 5, 60_000),
                start_bill(4, 5, 30_000), start_bill(2, 3, 30_000),
                start_bill(0, 1, 30_000)],
            running_bills: [ActionBill::new(&[AnticipatedAction {
                action_id: ACTION_PREFIX | 5, num_instantaneous_calls: 0,
                ongoing_duration_ms: 60_000 }]),
                ActionBill::new(&[AnticipatedAction { action_id: ACTION_PREFIX | 5,
                    num_instantaneous_calls: 0, ongoing_duration_ms: 30_000 }]),
                ActionBill::new(&[AnticipatedAction { action_id: ACTION_PREFIX | 5,
                    num_instantaneous_calls: 0, ongoing_duration_ms: 1_000 }]),
                ActionBill::new(&[AnticipatedAction { action_id: ACTION_PREFIX | 3,
                    num_instantaneous_calls: 0, ongoing_duration_ms: 1_000 }]),
                ActionBill::new(&[AnticipatedAction { action_id: ACTION_PREFIX | 1,
                    num_instantaneous_calls: 0, ongoing_duration_ms: 1_000 }])],
            state: Mutex::new(TareState::default()),
        })
    }

    pub(crate) fn on_constants_updated(self: &Arc<Self>, enabled: bool)
        -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Incomplete(
            "TareController JobSchedulerService lifetime"))?;
        let _lock = service.job_monitor().enter();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.enabled == enabled { return Ok(()); }
        state.enabled = enabled;
        drop(state);
        // onConstantsUpdatedLocked posts to the process-shared Handler even when no bill has
        // been registered yet. The queued closure strongly retains this controller.
        let handler = AppSchedulingModuleThread::get_handler()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?
            .ok_or(ServiceError::Incomplete("AppSchedulingModuleThread shared Handler"))?
            .typed(Arc::new(ModeDispatcher(self.clone())));
        match handler.send((), MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(ServiceError::Dispatch(error.to_string())),
        }
    }

    fn reevaluate_mode(&self) -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Incomplete(
            "TareController JobSchedulerService lifetime"))?;
        let _lock = service.job_monitor().enter();
        let jobs = service.all_jobs()?;
        if jobs.is_empty() { return Ok(()); }
        // The mode-change Runnable visits the full JobStore, not only jobs already in its bill
        // map. Its OFF branch also revises expedited approval and reenters two controllers.
        // Retain the queued boundary while that complete callback is still being paired.
        Err(ServiceError::Incomplete(
            "TareController queued mode update over restored JobStatus"))
    }

    /// Original maybeStartTrackingJobLocked. The service owns mLock while this method performs
    /// the initial wealth update and each synchronous EMI registration in bill order.
    pub(crate) fn track_job(&self, job: &StoredJob) -> Result<(), ServiceError> {
        let fields = job.info.fields();
        if fields.flags & FLAG_USER_INITIATED != 0
            && job.internal_flags & (DEMOTED_BY_USER | DEMOTED_SYSTEM_UIJ) == 0 {
            return self.set_wealth(job, true);
        }
        let enabled = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).enabled;
        if enabled {
            return Err(ServiceError::Incomplete(
                "TareController enabled-mode EMI.canPayFor and affordability cache"));
        }
        self.set_wealth(job, true)?;
        let requested_ej = fields.flags & FLAG_EXPEDITED != 0;
        if requested_ej {
            let service = self.service.upgrade().ok_or(ServiceError::Incomplete(
                "TareController JobSchedulerService lifetime"))?;
            let process_present = job.service_process_name.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
            let need_bucket = {
                let runtime = job.runtime.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let runtime = runtime.as_ref().ok_or(ServiceError::Order(
                    "JobStatus runtime before TareController"))?;
                runtime.needs_bucket_for_tare_approval(true, true)
            };
            let effective_bucket = if need_bucket {
                service.effective_standby_bucket(job)?
            } else { job.standby_bucket() };
            let mut runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let runtime = runtime.as_mut().ok_or(ServiceError::Order(
                "JobStatus runtime before TareController"))?;
            if runtime.set_expedited_tare_approved(true, process_present, effective_bucket, true) {
                // Original setExpeditedTareApproved immediately reevaluates BackgroundJobs and
                // Connectivity and may invoke onRunJobNow. Do not skip this for an EJ.
                return Err(ServiceError::Incomplete(
                    "TareController expedited approval BackgroundJobs/Connectivity callbacks"));
            }
        }
        for bill in self.possible_start_bills(job)? {
            self.add_job_to_bill_with(job, bill)?;
        }
        Ok(())
    }

    fn bill_index(&self, job: &StoredJob) -> Result<usize, ServiceError> {
        let priority = job.effective_priority()
            .map_err(|error| ServiceError::Store(error.to_string()))?;
        match priority {
            100 => Ok(0), 200 => Ok(1), 300 => Ok(2), 400 => Ok(3), 500 => Ok(4),
            _ => Err(ServiceError::Order("TareController unexpected effective priority")),
        }
    }

    fn possible_start_bills(&self, job: &StoredJob)
        -> Result<Vec<ActionBill>, ServiceError> {
        let index = self.bill_index(job)?;
        let mut bills = Vec::with_capacity(2);
        if job.info.fields().flags & FLAG_EXPEDITED != 0 {
            let expedited = self.bills[if index == 4 { 4 } else { 3 }].clone();
            bills.push(expedited);
        }
        let regular = self.bills[index].clone();
        if !bills.iter().any(|bill| *bill == regular) { bills.push(regular); }
        // ArraySet's valueAt order is ascending signed hash, with equal-hash insertion order.
        if let [first, second] = bills.as_mut_slice() {
            if first.hash_code() > second.hash_code() {
                std::mem::swap(first, second);
            }
        }
        Ok(bills)
    }

    /// Original prepareForExecutionLocked: remove all candidate start bills in map order,
    /// then register the running bill and note the ongoing event even when TARE mode is OFF.
    pub(crate) fn prepare_for_execution(&self, job: &StoredJob) -> Result<(), ServiceError> {
        if job.info.fields().flags & FLAG_USER_INITIATED != 0
            && job.internal_flags & (DEMOTED_BY_USER | DEMOTED_SYSTEM_UIJ) == 0 {
            return Ok(());
        }
        self.remove_job_bills(job)?;
        let service = self.service.upgrade().ok_or(ServiceError::Order(
            "TareController JobSchedulerService before execution"))?;
        if service.uid_bias(job.source_uid) == 40 {
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .top_started.insert(job_identity(job));
            return Ok(());
        }
        let index = self.bill_index(job)?;
        self.add_job_to_bill_with(job, self.running_bills[index].clone())?;
        let package = job.source_package.as_deref().ok_or(ServiceError::Order(
            "JobStatus source package before TARE ongoing start"))?;
        self.economy.as_ref().ok_or(ServiceError::Incomplete(
            "TareController EconomyManagerInternal LocalService"))?
            .note_ongoing_event_started(job.source_user_id, package,
                ACTION_PREFIX | (9 - index as i32 * 2), Some(&job.key.job_id.to_string()))
            .map_err(ServiceError::Tare)
    }

    /// Original unprepareFromExecutionLocked leaves the job tracked for future starts. It
    /// revisits every currently registered bill before restoring possible start bills.
    pub(crate) fn unprepare_from_execution(&self, job: &StoredJob)
        -> Result<(), ServiceError> {
        if job.info.fields().flags & FLAG_USER_INITIATED != 0
            && job.internal_flags & (DEMOTED_BY_USER | DEMOTED_SYSTEM_UIJ) == 0 {
            return Ok(());
        }
        let was_top = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .top_started.remove(&job_identity(job));
        if !was_top { self.note_ongoing_stop(job)?; }
        self.remove_job_bills(job)?;
        for bill in self.possible_start_bills(job)? {
            self.add_job_to_bill_with(job, bill)?;
        }
        Ok(())
    }

    fn note_ongoing_stop(&self, job: &StoredJob) -> Result<(), ServiceError> {
        let package = job.source_package.as_deref().ok_or(ServiceError::Order(
            "JobStatus source package before TARE ongoing stop"))?;
        let index = self.bill_index(job)?;
        self.economy.as_ref().ok_or(ServiceError::Incomplete(
            "TareController EconomyManagerInternal LocalService"))?
            .note_ongoing_event_stopped(job.source_user_id, package,
                ACTION_PREFIX | (9 - index as i32 * 2), Some(&job.key.job_id.to_string()))
            .map_err(ServiceError::Tare)
    }

    fn set_wealth(&self, job: &StoredJob, wealth: bool) -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Incomplete(
            "TareController JobSchedulerService lifetime"))?;
        service.set_job_constraint(job, TARE_WEALTH, elapsed_realtime(), wealth)?;
        Ok(())
    }

    fn add_job_to_bill_with(&self, job: &StoredJob, bill: ActionBill)
        -> Result<(), ServiceError> {
        let package = job.source_package.as_deref().ok_or(ServiceError::Order(
            "JobStatus source package before TareController"))?;
        let key = (job.source_user_id, package.to_owned());
        let inserted = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let tracks = state.registered.entry(key.clone()).or_default();
            if let Some(track) = tracks.iter_mut().find(|track| track.bill == bill) {
                track.jobs.insert(job_identity(job), job.clone()).is_none()
            } else {
                let mut jobs = BTreeMap::new();
                jobs.insert(job_identity(job), job.clone());
                // Insert after equal signed hashes, preserving the original ArrayMap order
                // when unregistration fails after a partial prefix.
                let hash = bill.hash_code();
                let position = tracks.partition_point(|track| track.bill.hash_code() <= hash);
                tracks.insert(position, BillTrack { bill: bill.clone(), jobs });
                true
            }
        };
        if inserted {
            self.economy.as_ref().ok_or(ServiceError::Incomplete(
                "TareController EconomyManagerInternal LocalService"))?
                .register_affordability_change_listener(key.0, &key.1, &self.listener, &bill)
                .map_err(ServiceError::Tare)?;
        }
        Ok(())
    }

    /// Original maybeStopTrackingJobLocked also stops an ongoing event for an active job.
    pub(crate) fn stop_job(&self, job: &StoredJob) -> Result<(), ServiceError> {
        let fields = job.info.fields();
        if fields.flags & FLAG_USER_INITIATED != 0
            && job.internal_flags & (DEMOTED_BY_USER | DEMOTED_SYSTEM_UIJ) == 0 {
            return Ok(());
        }
        let was_top = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .top_started.remove(&job_identity(job));
        let made_active = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order("JobStatus runtime before TARE stop"))?
            .made_active;
        if !was_top && made_active > 0 { self.note_ongoing_stop(job)?; }
        self.remove_job_bills(job)
    }

    /// Remove all currently registered bills in original ArrayMap iteration order; empty bill
    /// sets remain allocated and unregister failures retain the already-mutated job membership.
    fn remove_job_bills(&self, job: &StoredJob) -> Result<(), ServiceError> {
        let package = job.source_package.as_deref().ok_or(ServiceError::Order(
            "JobStatus source package before TareController stop"))?;
        let key = (job.source_user_id, package.to_owned());
        let bills = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.registered.get(&key).map_or(Vec::new(), |tracks|
                tracks.iter().map(|track| track.bill.clone()).collect())
        };
        for bill in bills {
            let unregister = {
                let mut state = self.state.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.registered.get_mut(&key).and_then(|tracks|
                    tracks.iter_mut().find(|track| track.bill == bill))
                    .map_or(true, |track| {
                        let removed = track.jobs.remove(&job_identity(job)).is_some();
                        removed && track.jobs.is_empty()
                    })
            };
            if unregister {
                self.economy.as_ref().ok_or(ServiceError::Incomplete(
                    "TareController EconomyManagerInternal LocalService"))?
                    .unregister_affordability_change_listener(key.0, &key.1,
                        &self.listener, &bill).map_err(ServiceError::Tare)?;
                let mut state = self.state.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(cached) = state.affordability.get_mut(&key) {
                    cached.retain(|(candidate, _)| candidate != &bill);
                }
            }
        }
        Ok(())
    }

    fn on_affordability_changed(&self, user: i32, package: &str, bill: &ActionBill,
        can_afford: bool) -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Incomplete(
            "TareController JobSchedulerService lifetime"))?;
        let _lock = service.job_monitor().enter();
        let key = (user, package.to_owned());
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let cached = state.affordability.entry(key.clone()).or_default();
        if let Some((_, value)) = cached.iter_mut().find(|(candidate, _)| candidate == bill) {
            *value = can_afford;
        } else { cached.push((bill.clone(), can_afford)); }
        let affected = state.registered.get(&key).and_then(|tracks|
            tracks.iter().find(|track| &track.bill == bill))
            .map_or(false, |track| !track.jobs.is_empty());
        drop(state);
        if affected { return Err(ServiceError::Incomplete(
            "TareController affordability callback JobStatus and controller reevaluation")); }
        Ok(())
    }
}

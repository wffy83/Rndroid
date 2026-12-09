// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/job/controllers/TimeController.java
// Copyright (C) 2014 The Android Open Source Project

//! TimeController's sorted JobStatus list and two original elapsed-realtime listener alarms.
//! AlarmManager remains lazy: construction makes listener identities, not registrations.

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
use crate::native_job_store::{job_status::{DEADLINE, TIMING_DELAY},
    service::{JobSchedulerService, ServiceError}, StoredJob};
use native_framework::native_activity_thread_runtime::{NativeApplicationContext, NativeContextAlarmManager};
use native_framework::native_alarm_manager_client::{OnAlarmListener, WorkSource};
use native_handler_runtime::CallbackFailure;
use native_system_clock_client::elapsed_realtime;
use once_cell::sync::OnceCell;
use std::{collections::LinkedList, sync::{Arc, Mutex, Weak,
    atomic::{AtomicI64, Ordering}}};

const DELAY_COALESCE_MS: i64 = 30_000;
const ELAPSED_REALTIME_WAKEUP: i32 = 2;
const ELAPSED_REALTIME: i32 = 3;
const WINDOW_HEURISTIC: i64 = -1;

fn same_job(left: &StoredJob, right: &StoredJob) -> bool {
    Arc::ptr_eq(&left.runtime, &right.runtime)
}

/// Controller slot after ConnectivityController, with the original lazy AlarmManager lookup.
pub struct TimeController {
    service: Weak<JobSchedulerService>,
    context: NativeApplicationContext,
    alarm: Mutex<Option<NativeContextAlarmManager>>,
    deadline_listener: OnceCell<OnAlarmListener>,
    delay_listener: OnceCell<OnAlarmListener>,
    next_deadline: AtomicI64,
    next_delay: AtomicI64,
    last_fired_delay: AtomicI64,
    tracked_jobs_by_deadline: Mutex<LinkedList<StoredJob>>,
}

impl TimeController {
    /// Preserves both Long.MAX_VALUE sentinels, a null lazy AlarmManager, and two retained
    /// OnAlarmListener identities without registering them before the first eligible job.
    pub fn new(service: &Arc<JobSchedulerService>, context: NativeApplicationContext)
        -> Arc<Self> {
        let owner = Arc::new(Self { service: Arc::downgrade(service), context,
            alarm: Mutex::new(None), deadline_listener: OnceCell::new(),
            delay_listener: OnceCell::new(), next_deadline: AtomicI64::new(i64::MAX),
            next_delay: AtomicI64::new(i64::MAX), last_fired_delay: AtomicI64::new(0),
            tracked_jobs_by_deadline: Mutex::new(LinkedList::new()) });
        owner.deadline_listener.set(OnAlarmListener::for_owner(&owner, |owner|
            owner.check_expired_deadlines_and_reset_alarm().map_err(CallbackFailure::new)))
            .ok().expect("new deadline listener slot");
        owner.delay_listener.set(OnAlarmListener::for_owner(&owner, |owner| {
            owner.last_fired_delay.store(elapsed_realtime(), Ordering::SeqCst);
            owner.check_expired_delays_and_reset_alarm().map_err(CallbackFailure::new)
        })).ok().expect("new delay listener slot");
        owner
    }

    fn service(&self) -> Result<Arc<JobSchedulerService>, ServiceError> {
        self.service.upgrade().ok_or(ServiceError::Order(
            "TimeController callback after JobSchedulerService release"))
    }

    fn alarm(&self) -> Result<NativeContextAlarmManager, ServiceError> {
        if let Some(alarm) = self.alarm.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone() { return Ok(alarm); }
        let alarm = self.context.alarm_manager().map_err(ServiceError::TimeBinder)?
            .ok_or(ServiceError::Incomplete("TimeController Context AlarmManager"))?;
        *self.alarm.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(alarm.clone());
        Ok(alarm)
    }

    fn update_alarm(&self, alarm_type: i32, trigger: i64, tag: &'static str,
        listener: &OnAlarmListener, source: &WorkSource) -> Result<(), ServiceError> {
        let manager = self.alarm()?;
        if trigger == i64::MAX {
            manager.cancel_listener(listener).map_err(ServiceError::TimeBinder)
        } else {
            manager.set_listener(alarm_type, trigger, WINDOW_HEURISTIC, 0,
                Some(tag), listener, None, Some(source)).map_err(ServiceError::TimeBinder)
        }
    }

    fn set_delay_alarm(&self, proposed: i64, source: &WorkSource)
        -> Result<(), ServiceError> {
        let floor = self.last_fired_delay.load(Ordering::SeqCst)
            .wrapping_add(DELAY_COALESCE_MS);
        let proposed = proposed.max(floor).max(elapsed_realtime());
        if self.next_delay.load(Ordering::SeqCst) == proposed { return Ok(()); }
        self.next_delay.store(proposed, Ordering::SeqCst);
        self.update_alarm(ELAPSED_REALTIME, proposed, "*job.delay*",
            self.delay_listener.get().expect("constructed delay listener"), source)
    }

    fn set_deadline_alarm(&self, proposed: i64, source: &WorkSource)
        -> Result<(), ServiceError> {
        let proposed = proposed.max(elapsed_realtime());
        if self.next_deadline.load(Ordering::SeqCst) == proposed { return Ok(()); }
        self.next_deadline.store(proposed, Ordering::SeqCst);
        self.update_alarm(ELAPSED_REALTIME_WAKEUP, proposed, "*job.deadline*",
            self.deadline_listener.get().expect("constructed deadline listener"), source)
    }

    fn remove_tracked(&self, job: &StoredJob) -> bool {
        let mut jobs = self.tracked_jobs_by_deadline.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let count = jobs.len();
        *jobs = jobs.iter().filter(|tracked| !same_job(tracked, job)).cloned().collect();
        count != jobs.len()
    }

    fn time_constraints(job: &StoredJob) -> Result<(bool, bool, bool, bool), ServiceError> {
        let runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let runtime = runtime.as_ref().ok_or(ServiceError::Order(
            "JobStatus runtime before TimeController"))?;
        Ok((runtime.required & TIMING_DELAY != 0, runtime.required & DEADLINE != 0,
            runtime.satisfied & TIMING_DELAY != 0, runtime.satisfied & DEADLINE != 0))
    }

    fn evaluate_deadline(service: &JobSchedulerService, job: &StoredJob, now: i64)
        -> Result<bool, ServiceError> {
        if job.latest_elapsed > now { return Ok(false); }
        if Self::time_constraints(job)?.0 {
            service.set_job_constraint(job, TIMING_DELAY, now, true)?;
        }
        service.set_job_constraint(job, DEADLINE, now, true)?;
        Ok(true)
    }

    fn evaluate_delay(service: &JobSchedulerService, job: &StoredJob, now: i64)
        -> Result<bool, ServiceError> {
        if job.earliest_elapsed > now { return Ok(false); }
        service.set_job_constraint(job, TIMING_DELAY, now, true)?;
        Ok(true)
    }

    pub(crate) fn track_job(&self, service: &JobSchedulerService,
        job: &StoredJob) -> Result<(), ServiceError> {
        let (timing, deadline, _, _) = Self::time_constraints(job)?;
        if !timing && !deadline { return Ok(()); }
        self.stop_job(job)?;
        let now = elapsed_realtime();
        if deadline && Self::evaluate_deadline(service, job, now)? { return Ok(()); }
        if timing && Self::evaluate_delay(service, job, now)? && !deadline { return Ok(()); }
        {
            let mut jobs = self.tracked_jobs_by_deadline.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // Reverse Java iterator inserts equal deadlines before existing equals.
            let position = jobs.iter().take_while(|tracked|
                tracked.latest_elapsed < job.latest_elapsed).count();
            let mut tail = jobs.split_off(position);
            jobs.push_back(job.clone());
            jobs.append(&mut tail);
        }
        job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or(ServiceError::Order("JobStatus runtime tracking TimeController"))?
            .tracking_controllers |= 1 << 5;
        let source = service.derive_work_source(job.source_uid,
            job.source_package.as_deref())?;
        if timing && service.would_be_ready_with_constraint(job, TIMING_DELAY)?
            && job.earliest_elapsed < self.next_delay.load(Ordering::SeqCst) {
            self.set_delay_alarm(job.earliest_elapsed, &source)?;
        }
        if deadline && service.would_be_ready_with_constraint(job, DEADLINE)?
            && job.latest_elapsed < self.next_deadline.load(Ordering::SeqCst) {
            self.set_deadline_alarm(job.latest_elapsed, &source)?;
        }
        Ok(())
    }

    pub(crate) fn stop_job(&self, job: &StoredJob) -> Result<(), ServiceError> {
        let tracked = {
            let mut runtime = job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let runtime = runtime.as_mut().ok_or(ServiceError::Order(
                "JobStatus runtime before TimeController stop"))?;
            let tracked = runtime.tracking_controllers & (1 << 5) != 0;
            runtime.tracking_controllers &= !(1 << 5);
            tracked
        };
        if tracked && self.remove_tracked(job) {
            self.check_expired_delays_and_reset_alarm()?;
            self.check_expired_deadlines_and_reset_alarm()?;
        }
        Ok(())
    }

    pub(crate) fn reevaluate_state(&self) -> Result<(), ServiceError> {
        self.check_expired_deadlines_and_reset_alarm()?;
        self.check_expired_delays_and_reset_alarm()
    }

    fn check_expired_deadlines_and_reset_alarm(&self) -> Result<(), ServiceError> {
        let service = self.service()?;
        let _lock = service.job_monitor().enter();
        let jobs = self.tracked_jobs_by_deadline.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).iter().cloned()
            .collect::<Vec<_>>();
        let now = elapsed_realtime();
        let mut next: Option<&StoredJob> = None;
        for job in &jobs {
            if !Self::time_constraints(job)?.1 { continue; }
            if Self::evaluate_deadline(&service, job, now)? {
                if service.job_status_ready_for_controller(job)? {
                    service.post_individual_job_check((*job).clone())?;
                }
                native_expresslog_counter::log_increment(
                    "job_scheduler.value_job_scheduler_job_deadline_expired_counter");
                self.remove_tracked(job);
                continue;
            }
            if service.would_be_ready_with_constraint(job, DEADLINE)? {
                next = Some(job);
                break;
            }
        }
        let (when, uid, package) = next.map_or((i64::MAX, 0, None), |job|
            (job.latest_elapsed, job.source_uid, job.source_package.as_deref()));
        let source = service.derive_work_source(uid, package)?;
        self.set_deadline_alarm(when, &source)
    }

    fn check_expired_delays_and_reset_alarm(&self) -> Result<(), ServiceError> {
        let service = self.service()?;
        let _lock = service.job_monitor().enter();
        let jobs = self.tracked_jobs_by_deadline.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).iter().cloned()
            .collect::<Vec<_>>();
        let now = elapsed_realtime();
        let mut next = (i64::MAX, 0, None::<String>);
        let mut changed = Vec::new();
        for job in jobs {
            let (timing, deadline, _, deadline_satisfied) = Self::time_constraints(&job)?;
            if !timing { continue; }
            if Self::evaluate_delay(&service, &job, now)? {
                if !deadline || deadline_satisfied { self.remove_tracked(&job); }
                changed.push(job.clone());
            } else if service.would_be_ready_with_constraint(&job, TIMING_DELAY)?
                && job.earliest_elapsed < next.0 {
                next = (job.earliest_elapsed, job.source_uid, job.source_package);
            }
        }
        if !changed.is_empty() { service.on_controller_jobs_changed(changed)?; }
        let source = service.derive_work_source(next.1, next.2.as_deref())?;
        self.set_delay_alarm(next.0, &source)
    }

    pub(crate) fn evaluate_state(&self, job: &StoredJob) -> Result<(), ServiceError> {
        let service = self.service()?;
        let now = elapsed_realtime();
        let (timing, deadline, delay_satisfied, deadline_satisfied) =
            Self::time_constraints(job)?;
        if deadline && !deadline_satisfied
            && job.latest_elapsed <= self.next_deadline.load(Ordering::SeqCst) {
            if Self::evaluate_deadline(&service, job, now)? {
                if service.job_status_ready_for_controller(job)? {
                    service.post_individual_job_check(job.clone())?;
                }
                self.remove_tracked(job);
                native_expresslog_counter::log_increment(
                    "job_scheduler.value_job_scheduler_job_deadline_expired_counter");
            } else if service.would_be_ready_with_constraint(job, DEADLINE)? {
                let source = service.derive_work_source(job.source_uid,
                    job.source_package.as_deref())?;
                self.set_deadline_alarm(job.latest_elapsed, &source)?;
            }
        }
        if timing && !delay_satisfied
            && job.earliest_elapsed <= self.next_delay.load(Ordering::SeqCst) {
            if Self::evaluate_delay(&service, job, now)? {
                let (_, deadline, _, deadline_satisfied) = Self::time_constraints(job)?;
                if !deadline || deadline_satisfied { self.remove_tracked(job); }
            } else if service.would_be_ready_with_constraint(job, TIMING_DELAY)? {
                let source = service.derive_work_source(job.source_uid,
                    job.source_package.as_deref())?;
                self.set_delay_alarm(job.earliest_elapsed, &source)?;
            }
        }
        Ok(())
    }
}

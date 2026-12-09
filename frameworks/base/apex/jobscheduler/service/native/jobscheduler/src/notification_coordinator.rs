// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! JobNotificationCoordinator: associations remain in JobScheduler, never in NMS or JobStore.
//! The caller holds the original global Job lock for mutation; the independent UIJ lock alone
//! protects the two NMS-visible query maps. No call into NMS holds either Rust map guard.

#[cfg(target_os = "android")]
use native_framework::native_log_wtf;

use crate::native_job_store::{job_service_context::JobServiceContext, StoredJob};
use binder::{ExceptionCode, Status, StatusCode};
use native_framework::native_binder_death::{failure::callback_failure_to_status, proxy::project_native_aidl_status};
use native_framework::native_notification::NotificationLease;
use crate::notification_manager_service::NotificationManagerServiceProduction;
use std::{collections::{BTreeMap, BTreeSet}, sync::{Arc, Mutex}};

const TAG: &str = "JobNotificationCoordinator";
const FLAG_USER_INITIATED_JOB: i32 = 0x8000;
type UserPackage = (i32, String);
type Associations = BTreeMap<i32, Vec<Arc<JobServiceContext>>>;

#[derive(Clone)]
struct Details {
    context: Arc<JobServiceContext>,
    package: UserPackage,
    id: i32,
    channel: Option<String>,
    pid: i32,
    uid: i32,
    end_policy: i32,
}

#[derive(Default)]
struct State {
    associations: BTreeMap<UserPackage, Associations>,
    details: BTreeMap<usize, Details>,
}

#[derive(Default)]
struct UijState {
    notifications: BTreeMap<UserPackage, Vec<i32>>,
    channels: BTreeMap<UserPackage, BTreeSet<Option<String>>>,
}

pub(crate) struct JobNotificationCoordinator {
    notification_manager: Option<Arc<NotificationManagerServiceProduction>>,
    state: Mutex<State>,
    uij: Mutex<UijState>,
}

fn context_key(context: &Arc<JobServiceContext>) -> usize { Arc::as_ptr(context) as usize }
fn exception(code: ExceptionCode, message: &str) -> Status {
    project_native_aidl_status(Status::new_exception_str(code, Some(message)))
}
fn started_as_uij(job: &StoredJob) -> binder::Result<bool> {
    let runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // Missing Native JobStatus runtime is an implementation gap, not an ordinary non-UIJ.
    runtime.as_ref().map(|runtime| runtime.started_as_user_initiated_job)
        .ok_or_else(|| Status::from(StatusCode::INVALID_OPERATION))
}

impl JobNotificationCoordinator {
    pub(crate) fn new() -> Self {
        Self { notification_manager: NotificationManagerServiceProduction::local_service(),
            state: Mutex::new(State::default()), uij: Mutex::new(UijState::default()) }
    }

    fn notification_manager(&self) -> binder::Result<&NotificationManagerServiceProduction> {
        self.notification_manager.as_deref().ok_or_else(||
            exception(ExceptionCode::NULL_POINTER, "NotificationManagerInternal is null"))
    }

    /// Original enqueue ordering, including state retained when NMS throws. The exact running
    /// context is the association identity; this is not inferred from scheduled JobInfo flags.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn enqueue(&self, context: &Arc<JobServiceContext>, package: &str,
        pid: i32, uid: i32, id: i32, notification: Option<&NotificationLease>, end_policy: i32)
        -> binder::Result<()> {
        let notification = notification.ok_or_else(||
            exception(ExceptionCode::NULL_POINTER, "notification"))?;
        if notification.snapshot().small_icon.is_none() {
            return Err(exception(ExceptionCode::ILLEGAL_ARGUMENT, "small icon required"));
        }
        let channel = notification.snapshot().channel_id;
        if !self.notification_manager()?.has_notification_channel(package, uid, channel.as_deref())
            .map_err(callback_failure_to_status)? {
            return Err(exception(ExceptionCode::ILLEGAL_ARGUMENT, "invalid notification channel"));
        }
        if end_policy != 0 && end_policy != 1 {
            return Err(exception(ExceptionCode::ILLEGAL_ARGUMENT, "invalid job end notification policy"));
        }
        let Some(job) = context.running_job() else {
            native_log_wtf::wtf_stack(native_log_wtf::SYSTEM, TAG,
                "enqueueNotification called with no running job");
            return Ok(());
        };
        let old = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .details.get(&context_key(context)).cloned();
        let uij = started_as_uij(&job)?;
        let metric = match (old.is_some(), uij) {
            (false, true) => "job_scheduler.value_cntr_w_uid_initial_set_notification_call_required",
            (false, false) => "job_scheduler.value_cntr_w_uid_initial_set_notification_call_optional",
            (true, true) => "job_scheduler.value_cntr_w_uid_subsequent_set_notification_call_required",
            (true, false) => "job_scheduler.value_cntr_w_uid_subsequent_set_notification_call_optional",
        };
        native_expresslog_counter::log_increment_with_uid(metric, job.key.calling_uid);
        if old.as_ref().map_or(false, |old| old.id != id) {
            self.remove(context, 0, Some(&job))?;
            native_expresslog_counter::log_increment_with_uid(
                "job_scheduler.value_cntr_w_uid_set_notification_changed_notification_ids",
                job.key.calling_uid);
        }
        let user = uid / 100_000;
        let key = (user, package.to_owned());
        if uij {
            notification.or_flags(FLAG_USER_INITIATED_JOB);
            let mut state = self.uij.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let ids = state.notifications.entry(key.clone()).or_default();
            if !ids.contains(&id) { ids.push(id); }
            // Read at the original post-query insertion point; channel validation must not
            // turn the mutable Notification into a snapshot for later getter calls.
            state.channels.entry(key.clone()).or_default()
                .insert(notification.snapshot().channel_id);
        }
        let channel = notification.snapshot().channel_id;
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let contexts = state.associations.entry(key.clone()).or_default().entry(id).or_default();
            if !contexts.iter().any(|other| Arc::ptr_eq(other, context)) {
                contexts.push(context.clone());
            }
            state.details.insert(context_key(context), Details { context: context.clone(),
                package: key, id, channel, pid, uid, end_policy });
        }
        self.notification_manager()?.enqueue_notification_internal(package, package, uid, pid, None,
            id, notification, user).map_err(callback_failure_to_status)
    }

    pub(crate) fn remove(&self, context: &Arc<JobServiceContext>, stop_reason: i32,
        completed: Option<&StoredJob>) -> binder::Result<()> {
        let (details, others) = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(details) = state.details.remove(&context_key(context)) else { return Ok(()); };
            let associated = state.associations.get_mut(&details.package)
                .and_then(|by_id| by_id.get_mut(&details.id));
            let removed = associated.and_then(|contexts| {
                contexts.iter().position(|other| Arc::ptr_eq(other, context)).map(|index| {
                    contexts.remove(index);
                    contexts.clone()
                })
            });
            let Some(others) = removed else {
                native_log_wtf::wtf(native_log_wtf::SYSTEM, TAG,
                    "Association data structures not in sync", None);
                return Ok(());
            };
            // SparseSetArray.remove also drops the empty notification-ID entry. The outer
            // UserPackage map, unlike the inner set, is retained by the original owner.
            if others.is_empty() {
                state.associations.get_mut(&details.package).expect("existing association")
                    .remove(&details.id);
            }
            (details, others)
        };
        let (user, package) = &details.package;
        let mut strip = true;
        if others.is_empty() {
            if details.end_policy == 1 || stop_reason == 11 || stop_reason == 13 {
                self.notification_manager()?.cancel_notification_internal(package, package,
                    details.uid, details.pid, None, details.id, *user)
                    .map_err(callback_failure_to_status)?;
                strip = false;
            }
        } else {
            strip = !self.is_used_for_any_uij(*user, package, details.id)?;
        }
        if strip {
            self.notification_manager()?.remove_user_initiated_job_flag(package, details.id, *user)
                .map_err(callback_failure_to_status)?;
        }
        if completed.map(started_as_uij).transpose()?.unwrap_or(false) {
            if !self.is_used_for_any_uij(*user, package, details.id)? {
                let mut state = self.uij.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(ids) = state.notifications.get_mut(&details.package) {
                    let index = ids.iter().position(|id| *id == details.id)
                        .ok_or_else(|| Status::from(StatusCode::INVALID_OPERATION))?;
                    ids.remove(index);
                    if ids.is_empty() { state.notifications.remove(&details.package); }
                }
            }
            let remaining = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .details.values().cloned().collect::<Vec<_>>();
            for other in remaining {
                if other.package != details.package { continue; }
                let channel = other.channel.as_ref().ok_or_else(||
                    exception(ExceptionCode::NULL_POINTER, "notificationChannel"))?;
                if Some(channel) != details.channel.as_ref() { continue; }
                if let Some(job) = other.context.running_job() {
                    if started_as_uij(&job)? { return Ok(()); }
                }
            }
            let mut state = self.uij.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(channels) = state.channels.get_mut(&details.package) {
                channels.remove(&details.channel);
                if channels.is_empty() { state.channels.remove(&details.package); }
            }
        }
        Ok(())
    }

    fn is_used_for_any_uij(&self, user: i32, package: &str, id: i32) -> binder::Result<bool> {
        let contexts = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .associations.get(&(user, package.to_owned())).and_then(|by_id| by_id.get(&id))
            .cloned().unwrap_or_default();
        for context in contexts.iter().rev() {
            if let Some(job) = context.running_job() {
                if started_as_uij(&job)? { return Ok(true); }
            }
        }
        Ok(false)
    }

    /// Must not enter the global Job lock: NMS calls this while enqueue holds its own lock.
    pub(crate) fn notification_associated(&self, id: i32, user: i32, package: &str) -> bool {
        self.uij.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .notifications.get(&(user, package.to_owned())).map_or(false, |ids| ids.contains(&id))
    }

    pub(crate) fn channel_associated(&self, channel: Option<&str>, user: i32, package: &str) -> bool {
        self.uij.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .channels.get(&(user, package.to_owned()))
            .map_or(false, |channels| channels.contains(&channel.map(str::to_owned)))
    }
}

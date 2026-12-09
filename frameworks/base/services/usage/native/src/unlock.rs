// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original UsageStatsService User0 unlock and private estimated-launch-time consumers.
//! H remains the UsageStats Handler; per-user launch alarms use BackgroundThread's Looper.

#[cfg(target_os = "android")]
use native_framework::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
#[cfg(target_os = "android")]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;

use super::*;
use crate::native_device_policy_internal_client::DevicePolicyManagerInternal;
use native_framework::native_throwable_sdk as throwable;

const DAY: i64 = 24 * 60 * 60 * 1_000;
const WEEK: i64 = 7 * DAY;
pub(super) type LaunchKey = (i32, String);

// Catch membership is positive producer information, never an opaque error-name guess.
pub(super) fn is_exception(error: &(dyn std::error::Error + 'static)) -> bool {
    if let Some(error) = error.downcast_ref::<CallbackFailure>() {
        return throwable::is_exception(error);
    }
    if let Some(error) = error.downcast_ref::<binder::Status>() {
        // This catch only borrows the original Status. Acquire its existing LocalException
        // lease; do not try to clone/reconstruct AStatus or consume the caller's cause.
        let Some(original) = native_framework::native_binder_death::failure::uncaught_exception(error)
            else { return false; };
        let original = unsafe { CallbackFailure::from_uncaught(original) };
        return throwable::is_exception(&original);
    }
    if let Some(error) = error.downcast_ref::<file_stream::Error>() {
        return error.is_io() || error.is_runtime_exception();
    }
    if let Some(error) = error.downcast_ref::<native_file_path_client::OperationError>() {
        return error.is_io() || error.is_runtime_exception();
    }
    if let Some(error) = error.downcast_ref::<io::Error>() {
        if native_framework::native_xml::file_exception(error).is_some() { return true; }
        return error.get_ref().map_or(false, |source| is_exception(source));
    }
    false
}

impl UsageStatsService {
    pub(super) fn on_user_unlocked(self: &Arc<Self>, user: i32) -> Result<()> {
        let installed = self.get_installed_packages(user)?;
        self.schedule_update_mappings_job(user)?;
        let delete_obsolete = self.should_delete_obsolete_data(user)?;
        let _monitor = self.state_monitor.enter();
        lock(&self.unlocked_users).insert(user);
        let unlock_event = Arc::new(Mutex::new(proto::Event::simple(
            "android".to_owned(), elapsed_realtime(), 28, 0)));
        let directory = ce_migration::migrate(&self.data_directory, user)?;
        let mut from_disk = Vec::new();
        self.load_pending_events_locked(user, &mut from_disk)?;
        let mut pending: std::collections::VecDeque<_> = from_disk.into_iter()
            .map(|event| Arc::new(Mutex::new(event))).collect();
        if let Some(events) = lock(&self.state).reported_events.get(&user) {
            pending.extend(events.iter().cloned());
        }
        let need_to_flush = !pending.is_empty();
        let standby = self.app_standby()?;
        let initialized = ce_user::CeUser::initialize(directory, user, current_time_millis(),
            installed.as_ref(), delete_obsolete,
            || standby.post_one_time_check_idle_states().map_err(|error| error.into()),
            |updated_user| {
                if updated_user != 0 {
                    return Err(unfinished("AppStandby initializeDefaultsForSystemApps non-system user"));
                }
                standby.initialize_defaults_from_context_package_manager()
                    .map_err(|error| error.into())
            });
        match initialized {
            Ok(service) => { lock(&self.state).user_states.insert(user, Some(service)); },
            Err(error) if is_exception(error.as_ref()) => {
                let manager = lock(&self.start).user_manager.clone()
                    .ok_or_else(throwable::null_pointer_failure)?;
                if manager.is_user_unlocked(user)? {
                    warning(format!("Failed to initialized unlocked user {user}"));
                    return Err(error);
                }
                warning(format!("Attempted to initialize service for stopped or removed user {user}"));
            },
            Err(error) => return Err(error),
        }
        if !matches!(lock(&self.state).user_states.get(&user), Some(Some(_))) {
            native_log_wtf::wtf(native_log_output::SYSTEM, TAG,
                &format!("Failed to fetch usage stats service for user {user}. The user might not have been initialized yet."), None);
            native_log_output::info(native_log_output::SYSTEM, TAG,
                &format!("Attempted to unlock stopped or removed user {user}"));
            return Ok(());
        }
        while let Some(event) = pending.pop_front() { self.report_unlocked_event(user, event)?; }
        self.report_unlocked_event(user, unlock_event)?;
        self.send(Message::LaunchTimesOnUnlock(user), 0)?;
        lock(&self.state).reported_events.remove(&user);
        let de = self.data_directory.join("system_de").join(user.to_string()).join("usagestats");
        ce_migration::delete_recursively(&file(&de)?)?;
        if need_to_flush {
            if let Some(Some(service)) = lock(&self.state).user_states.get_mut(&user) {
                service.persist_active_stats()?;
            }
        }
        Ok(())
    }

    fn should_delete_obsolete_data(&self, user: i32) -> Result<bool> {
        let cached = lock(&self.start).dpm_internal.clone();
        let policy = match cached {
            Some(policy) => Some(policy),
            None => {
                let policy = DevicePolicyManagerInternal::get_service().map(Arc::new);
                lock(&self.start).dpm_internal = policy.clone();
                policy
            }
        };
        match policy { Some(policy) => Ok(!policy.has_supervision_component(user)?),
            None => Ok(true) }
    }

    fn schedule_update_mappings_job(&self, user: i32) -> Result<()> {
        use native_framework::{native_job_info::JobInfoBuilder,
            native_persistable_bundle::{PersistableBundle, Value}};
        let package = self.context.package_name();
        let extras = PersistableBundle::new();
        extras.put(Some("user_id"), Value::Integer(user))?;
        let mut builder = JobInfoBuilder::new(user,
            Some((&package, "com.android.server.usage.UsageStatsIdleService")));
        builder.set_persisted(true);
        builder.set_minimum_latency(DAY);
        builder.set_override_deadline(2 * DAY);
        builder.set_extras(Some(&extras));
        let job = builder.build(native_compatibility_client::is_change_enabled(194_532_703),
            native_compatibility_client::is_change_enabled(253_665_015))?;
        let scheduler = self.context.job_scheduler()?.ok_or_else(throwable::null_pointer_failure)?;
        let scheduler = scheduler.for_namespace(Some("usagestats_mapping"))?;
        let client = scheduler.client();
        let pending = client.get_pending_job(user)?;
        if !native_framework::native_job_info::equals(&job, pending.as_ref())? {
            client.cancel(user)?;
            let _ = client.schedule(&job)?;
        }
        Ok(())
    }

    fn earliest_events(&self, user: i32, begin: i64, end: i64, package: Option<&str>)
        -> Result<Option<Vec<ce_user::EarlyEvent>>> {
        let _monitor = self.state_monitor.enter();
        if !lock(&self.unlocked_users).contains(&user) {
            warning(format!("Failed to query earliest {}events for locked user {user}",
                if package.is_some() { "package " } else { "" }));
            return Ok(None);
        }
        let standby = self.app_standby()?;
        let mut state = lock(&self.state);
        let Some(Some(service)) = state.user_states.get_mut(&user) else { return Ok(None); };
        service.query_earliest_events(begin, end, package, 1,
            || standby.post_one_time_check_idle_states().map_err(|error| error.into()))
    }

    fn launch_time_alarm(self: &Arc<Self>, user: i32)
        -> Result<Arc<crate::native_alarm_queue::AlarmQueue<LaunchKey>>> {
        // All call sites retain mLock, matching the original SparseArray get/create/store.
        if let Some(queue) = lock(&self.launch_time_alarms).get(&user).cloned() { return Ok(queue); }
        #[cfg(target_os = "android")]
        use native_framework::native_background_thread;
        let background = native_background_thread::BackgroundThread::process_shared()?;
        let queue = Arc::new(crate::native_alarm_queue::AlarmQueue::new(self.context.clone(),
            background.queue(), "*usage.launchTime*".to_owned(),
            "Estimated launch times".to_owned(), true, 30_000)?);
        let source = Arc::downgrade(self);
        queue.set_expiry_callback(Arc::new(move |expired: Vec<LaunchKey>| {
            let owner = source.upgrade().ok_or_else(|| CallbackFailure::from_boxed(
                unfinished("UsageStats launch alarm after service retirement")))?;
            let result: Result<()> = (|| {
                if !expired.is_empty() {
                    let mut pending = lock(&owner.pending_launch_times);
                    let set = pending.entry(user).or_default();
                    for (_, package) in expired { set.add(package); }
                    drop(pending);
                    owner.send(Message::NotifyLaunchTimes, 0)?;
                }
                Ok(())
            })();
            result.map_err(|error| callback_failure(error))
        }))?;
        lock(&self.launch_time_alarms).insert(user, queue.clone());
        Ok(queue)
    }

    pub(super) fn stage_launch_time(&self, user: i32, package: &str) -> bool {
        lock(&self.pending_launch_times).entry(user).or_default().add(package.to_owned())
    }

    pub(super) fn handle_launch_times_on_unlock(self: &Arc<Self>, user: i32) -> Result<()> {
        let _monitor = self.state_monitor.enter();
        let elapsed = elapsed_realtime();
        let now = current_time_millis();
        let Some(events) = self.earliest_events(user, now.wrapping_sub(WEEK), now, None)?
            else { return Ok(()); };
        let mut has_history = BTreeMap::new();
        let queue = self.launch_time_alarm(user)?;
        let standby = self.app_standby()?;
        let mut changed = false;
        for event in events {
            let history = *has_history.entry(event.package.clone())
                .or_insert_with(|| now.wrapping_sub(event.timestamp) > DAY);
            if event.kind != 1 { continue; }
            let mut estimate = standby.get_estimated_launch_time(&event.package, user)?;
            if estimate < now || estimate == i64::MAX {
                estimate = event.timestamp.wrapping_add(if history { WEEK } else { DAY });
                standby.set_estimated_launch_time(&event.package, user, estimate)?;
            }
            if estimate < now.wrapping_add(WEEK) {
                changed |= self.stage_launch_time(user, &event.package);
            }
            queue.add_alarm((user, event.package), elapsed.wrapping_add(estimate.wrapping_sub(now)))?;
        }
        if changed { self.send(Message::NotifyLaunchTimes, 0)?; }
        Ok(())
    }

    fn calculate_estimate(&self, user: i32, package: &str) -> Result<i64> {
        let _monitor = self.state_monitor.enter();
        let end = current_time_millis();
        let unknown = end.wrapping_add(365 * DAY);
        let Some(events) = self.earliest_events(user, end.wrapping_sub(WEEK), end, Some(package))?
            else { return Ok(unknown); };
        let Some(first) = events.first() else { return Ok(unknown); };
        let history = end.wrapping_sub(first.timestamp) > DAY;
        for event in events {
            if event.kind == 1 {
                let next = event.timestamp.wrapping_add(if history { WEEK } else { DAY });
                if next > end { return Ok(next); }
            }
        }
        Ok(unknown)
    }

    pub(super) fn estimated_package_launch_time(self: &Arc<Self>, user: i32, package: &str)
        -> Result<i64> {
        let standby = self.app_standby()?;
        let mut estimate = standby.get_estimated_launch_time(package, user)?;
        let now = current_time_millis();
        if estimate < now || estimate == i64::MAX {
            estimate = self.calculate_estimate(user, package)?;
            standby.set_estimated_launch_time(package, user, estimate)?;
            let _monitor = self.state_monitor.enter();
            self.launch_time_alarm(user)?.add_alarm((user, package.to_owned()),
                elapsed_realtime().wrapping_add(estimate.wrapping_sub(now)))?;
        }
        Ok(estimate)
    }

    pub(super) fn notify_launch_times_changed(self: &Arc<Self>) -> Result<()> {
        self.handler()?.remove_messages(9);
        let count = lock(&self.pending_launch_times).len();
        for index in (0..count).rev() {
            let (user, packages) = {
                let mut pending = lock(&self.pending_launch_times);
                let user = *pending.keys().nth(index).expect("only same H removes pending users");
                let packages = pending.remove(&user).expect("selected pending user");
                (user, packages)
            };
            for package in packages.iter().rev() {
                let next = self.estimated_package_launch_time(user, package)?;
                self.invoke_estimated_launch_time_changed(user, package, next)?;
            }
        }
        Ok(())
    }
}

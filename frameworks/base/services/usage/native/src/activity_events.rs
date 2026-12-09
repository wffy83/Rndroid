// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original UsageStatsService Activity lifecycle prefix and replay; no activity authority moves.
#[cfg(target_os = "android")]
use native_framework::native_array_set;
#[cfg(target_os = "android")]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_framework::native_throwable_sdk as throwable;

// The original mUsageReporters stores independently monitored ArraySet token objects. There is
// currently no issued Native reportUsageStart/Stop Binder producer; the map starts truly empty.
pub(super) struct ReporterTokens {
    monitor: ReentrantMonitor,
    tokens: Mutex<native_array_set::StringSet>,
}

fn note_time_result(result: std::result::Result<(), CallbackFailure>, message: &str,
    priority: i32, stack: bool) -> Result<()> {
    match result {
        Ok(()) => Ok(()),
        Err(original) if throwable::has_catch_membership(&original,
            throwable::CatchMembership::IllegalArgument) => {
            let readout = throwable::borrowed_readout(&original)
                .expect("positive original IllegalArgument membership has a readout");
            let tag: Vec<u16> = TAG.to_utf16_vec();
            let mut message: Vec<u16> = message.to_utf16_vec();
            if !stack {
                let text = throwable::callback_failure_to_string(&original)?;
                message.extend_from_slice(&text);
                return native_log_output::warning_nullable(native_log_output::SYSTEM,
                    Some(&tag), Some(&message)).map(|_| ()).map_err(|failure|
                        Box::new(failure) as _);
            }
            unsafe { native_framework::native_log_output::write_exception_utf16(native_log_output::SYSTEM,
                priority, &tag, &message, readout) }
                .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure).map(|_| ()).map_err(|failure|
                    Box::new(failure) as _)
        },
        Err(failure) => Err(Box::new(failure)),
    }
}

impl UsageStatsService {
    fn time_limit(&self) -> Result<Arc<AppTimeLimitController>> {
        lock(&self.start).app_time_limit.clone().ok_or_else(||
            Box::new(throwable::null_pointer_failure()) as _)
    }

    fn usage_source_package(&self, event: &SharedEvent) -> Option<String> {
        let source = lock(&self.state).usage_source;
        let event = lock(event);
        if source == 2 { Some(event.package.clone()) } else { event.task_root_package.clone() }
    }

    fn write_activity_usage(&self, event: &SharedEvent, uid: i32, kind: i32) {
        let package = lock(event).package.clone();
        native_framework::native_framework_stats_log_activity::app_usage_event_occurred(
            uid, &package, "", kind);
    }

    pub(super) fn report_activity_unlocked(self: &Arc<Self>, user: i32,
        shared: SharedEvent) -> Result<()> {
        let result: Result<()> = (|| {
            // Original UID lookup precedes isInstantApp, both outside the service mLock.
            let (kind, package) = { let event = lock(&shared);
                (event.kind, event.package.clone()) };
            let packages = lock(&self.start).package_manager_internal.clone()
                .ok_or_else(throwable::null_pointer_failure)?;
            let uid = if matches!(kind, 1 | 2 | 23) {
                packages.package_uid(&package.to_utf16_vec(), 0, user)?
            } else { 0 }; // DESTROYED does not acquire the later STOPPED uid.
            if packages.is_package_ephemeral(user, &package)? { lock(&shared).flags |= 1; }
            {
                let _monitor = self.state_monitor.enter();
                if !lock(&self.unlocked_users).contains(&user) {
                    let event = lock(&shared);
                    let message = format!("Failed to report event for locked user {user} ({}/{} eventType:{} instanceId:{})",
                        event.package, event.class_name.as_deref().unwrap_or("null"),
                        event.kind, event.instance_id);
                    drop(event);
                    native_log_wtf::wtf(native_log_output::SYSTEM, TAG, &message, None);
                    return Ok(());
                }
                if !self.activity_prefix(user, &shared, uid, kind)? { return Ok(()); }
                let notify = {
                    let mut state = lock(&self.state);
                    let Some(Some(service)) = state.user_states.get_mut(&user) else {
                        drop(state);
                        native_log_wtf::wtf(native_log_output::SYSTEM, TAG,
                            &format!("Failed to fetch usage stats service for user {user}. The user might not have been initialized yet."), None);
                        return Ok(());
                    };
                    service.report_activity(&mut lock(&shared), || self.app_standby()?
                        .post_one_time_check_idle_states().map_err(|failure| failure.into()),
                        || self.send(Message::Flush, FLUSH_INTERVAL))?
                };
                if notify { self.send(Message::Flush, FLUSH_INTERVAL)?; }
            }
            self.notify_usage_event_listeners(user, &event_reference::from_shared(shared.clone()))
        })();
        result.map_err(|failure| Box::new(callback_failure(failure)) as _)
    }

    // Caller retains the ORIGINAL recursive mLock, never a native fields/array loan over
    // AppTimeLimit, AppStandby, generated statistics, logging or Handler operations.
    fn activity_prefix(self: &Arc<Self>, user: i32, shared: &SharedEvent, uid: i32,
        kind: i32) -> Result<bool> {
        let instance = lock(shared).instance_id;
        match kind {
            1 => {
                self.write_activity_usage(shared, uid, 1);
                if lock(&self.state).visible_activities.contains_key(&instance) { return Ok(true); }
                let source = self.usage_source_package(shared);
                note_time_result(self.time_limit()?.note_usage_start(source.as_deref(), user),
                    "Failed to note usage start", 6, true)?;
                let data = { let event = lock(shared); ActivityData {
                    task_root_package: event.task_root_package.clone(),
                    task_root_class: event.task_root_class.clone(),
                    usage_source_package: source, last_event: 1 } };
                lock(&self.state).visible_activities.insert(instance, data);
                let package = lock(shared).package.clone();
                let standby = self.app_standby()?;
                let estimate = standby.get_estimated_launch_time(&package, user)?;
                let now = current_time_millis();
                if estimate < now || estimate > now.wrapping_add(7 * 24 * 60 * 60 * 1000) {
                    standby.set_estimated_launch_time(&package, user, 0)?;
                    if self.stage_launch_time(user, &package) {
                        self.send(Message::NotifyLaunchTimes, 0)?;
                    }
                }
            },
            2 => {
                // Retain only the decision, not a map entry/fields loan across the callback.
                let was_visible = lock(&self.state).visible_activities.contains_key(&instance);
                if !was_visible {
                    let source = self.usage_source_package(shared);
                    note_time_result(self.time_limit()?.note_usage_start(source.as_deref(), user),
                        "Failed to note usage start", 6, true)?;
                    let data = { let event = lock(shared); ActivityData {
                        task_root_package: event.task_root_package.clone(),
                        task_root_class: event.task_root_class.clone(),
                        usage_source_package: source, last_event: 0 } };
                    lock(&self.state).visible_activities.insert(instance, data);
                } else { self.write_activity_usage(shared, uid, 2); }
                let mut state = lock(&self.state);
                let data = state.visible_activities.get_mut(&instance).expect("same visible activity");
                data.last_event = 2;
                let mut event = lock(shared);
                if event.task_root_package.is_none() {
                    event.task_root_package = data.task_root_package.clone();
                    event.task_root_class = data.task_root_class.clone();
                }
            },
            23 | 24 => {
                if kind == 24 { lock(shared).kind = 23; }
                let previous = lock(&self.state).visible_activities.remove(&instance);
                let Some(previous) = previous else {
                    let event = lock(shared);
                    let message = format!("Unexpected activity event reported! ({}/{} event : {} instanceId : {})",
                        event.package, event.class_name.as_deref().unwrap_or("null"),
                        event.kind, event.instance_id);
                    drop(event);
                    native_log_output::warning_record(native_log_output::SYSTEM, TAG, &message);
                    return Ok(false);
                };
                if previous.last_event != 2 { self.write_activity_usage(shared, uid, 2); }
                let tokens = lock(&self.usage_reporters).remove(&instance);
                if let Some(tokens) = tokens {
                    let _monitor = tokens.monitor.enter();
                    let size = lock(&tokens.tokens).len();
                    for index in 0..size {
                        let token = lock(&tokens.tokens).iter().nth(index)
                            .map(str::to_owned).ok_or_else(|| unfinished(
                                "UsageReporter token ArraySet changed during noteUsageStop"))?;
                        let package = lock(shared).package.clone();
                        let source = format!("{package}/{token}");
                        note_time_result(self.time_limit()?.note_usage_stop(Some(&source), user),
                            "Failed to stop usage for during reporter death: ", 5, false)?;
                    }
                }
                {
                    let mut event = lock(shared);
                    if event.task_root_package.is_none() {
                        event.task_root_package = previous.task_root_package;
                        event.task_root_class = previous.task_root_class;
                    }
                }
                note_time_result(self.time_limit()?.note_usage_stop(
                    previous.usage_source_package.as_deref(), user), "Failed to note usage stop", 5, true)?;
            },
            _ => unreachable!("same selected activity family"),
        }
        Ok(true)
    }
}

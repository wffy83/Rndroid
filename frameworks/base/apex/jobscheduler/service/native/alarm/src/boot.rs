// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AlarmManagerService's original phase-500 fields, registrations and listener consumers.
//! A failed suffix retains the earlier fields/registrations; registration is not readiness.
use super::*;
use crate::native_appstandby_networkpolicy::{AppIdleStateChangeListener, NativeAppStandbyNetworkPolicyOwner};
use crate::native_appstate_tracker_device_idle::{
    AlarmListener, NativeAppStateTrackerDeviceIdleOwner,
};
use native_device_config_read::{NativeDeviceConfigListenerRegistration};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_handler_runtime::CallbackFailure;

#[derive(Default)]
pub(super) struct BootState {
    _app_ops: Option<native_framework::native_activity_thread_runtime::NativeContextAppOpsManager>,
    usage: Option<crate::native_usage_stats_internal_client::UsageStatsInternal>,
    tracker: Option<Arc<NativeAppStateTrackerDeviceIdleOwner>>,
    _role: Option<native_framework::native_activity_thread_runtime::NativeContextRoleManager>,
    pub(super) config: Option<SystemServerDeviceConfig>,
    registrations: Vec<NativeDeviceConfigListenerRegistration>,
    tare_listener: Option<crate::native_tare_service::TareStateChangeListener>,
    force_listener: Option<Arc<ForceListener>>,
    standby_listener: Option<Arc<StandbyListener>>,
    pub(super) tare_mode: i32,
}

fn status_failure(status: binder::Status) -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(status)
}
fn null_failure(message: &str) -> CallbackFailure {
    status_failure(binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER,
        Some(message),
    ))
}
fn alarm_failure(error: AlarmError) -> CallbackFailure {
    error.into_callback_failure()
}
fn boxed_failure(error: Box<dyn std::error::Error + Send + Sync>) -> CallbackFailure {
    let error = match error.downcast::<CallbackFailure>() {
        Ok(error) => return *error,
        Err(error) => error,
    };
    match error.downcast::<binder::Status>() {
        Ok(status) => status_failure(*status),
        Err(error) => CallbackFailure::from_boxed(error),
    }
}

impl NativeAlarmManagerService {
    pub(super) fn boot_state(&self) -> std::sync::MutexGuard<'_, BootState> {
        self.boot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Original onBootPhase(PHASE_SYSTEM_SERVICES_READY). Supply the existing process-shared
    /// DeviceConfig facade; this method creates no provider connection or private executor.
    /// It does not call DeviceIdle's tracker systemReady or require that later phase callback.
    pub fn on_system_services_ready(
        self: &Arc<Self>,
        config: SystemServerDeviceConfig,
    ) -> Result<(), CallbackFailure> {
        let context = self.dependencies.framework.application_context();
        {
            let _serial = self.lock_serial();
            self.constants_start(config)?;
            let app_ops = context.appops_manager().map_err(|error| match error {
                native_framework::native_activity_thread_runtime::NativeAppOpsConstructionError::Framework(
                    status,
                ) => status_failure(status),
                error => CallbackFailure::new(error),
            })?;
            self.boot_state()._app_ops = app_ops;
            self.phase_500_device_idle_lookup();
            self.boot_state().usage = crate::native_usage_stats_internal_client::UsageStatsInternal::get();
            let tracker = NativeAppStateTrackerDeviceIdleOwner::get();
            self.boot_state().tracker = tracker.clone();
            let tracker = tracker.ok_or_else(|| null_failure("Alarm AppStateTracker is null"))?;
            self.phase_500_app_state_tracker_lookup(tracker.clone());
            let listener = {
                let mut boot = self.boot_state();
                boot.force_listener
                    .get_or_insert_with(|| {
                        Arc::new(ForceListener(Arc::clone(self)))
                    })
                    .clone()
            };
            tracker.add_alarm_listener(listener);
            let battery = context
                .battery_manager()
                .map_err(status_failure)?
                .ok_or_else(|| null_failure("Alarm BatteryManager is null"))?;
            let charging = battery.is_charging().map_err(status_failure)?;
            self.lock_state().map_err(alarm_failure)?.app_standby_parole = charging;
            self.schedule_time_tick().map_err(alarm_failure)?;
            self.schedule_date_changed().map_err(alarm_failure)?;
        }
        // Only the IAppOpsService registration is inside the original checked catch.
        match self
            .dependencies
            .permissions
            .start_watching_exact_alarm_mode(Arc::clone(self))
        {
            Ok(()) => {}
            Err(AlarmError::Framework(status))
                if status.local_exception().is_none() && status.is_remote_transport_failure() => {}
            Err(error) => return Err(alarm_failure(error)),
        }
        self.refresh_exact_alarm_candidates()
            .map_err(alarm_failure)?;
        let standby = NativeAppStandbyNetworkPolicyOwner::get()
            .ok_or_else(|| null_failure("Alarm AppStandbyInternal is null"))?;
        let listener = Arc::new(StandbyListener(Arc::clone(self)));
        self.boot_state().standby_listener = Some(listener.clone());
        standby.add_listener(listener);
        self.phase_500_battery_stats_lookup();
        let role = context.role_manager().map_err(status_failure)?;
        self.boot_state()._role = role;
        self.phase_500_register_puller().map_err(boxed_failure)
    }

    fn constants_start(
        self: &Arc<Self>,
        config: SystemServerDeviceConfig,
    ) -> Result<(), CallbackFailure> {
        self.boot_state().config = Some(config.clone());
        let executor = crate::native_appscheduling_thread::AppSchedulingModuleThread::get_executor()
            .map_err(CallbackFailure::new)?
            .ok_or_else(|| null_failure("AppSchedulingModuleThread.getExecutor() is null"))?;
        let owner = Arc::clone(self);
        let registration = config
            .register_handler_namespace_listener(
                "alarm_manager",
                executor,
                Arc::new(move |properties| owner.on_alarm_properties_changed(properties)),
            )
            .map_err(status_failure)?;
        self.boot_state().registrations.push(registration);
        // Constants.start re-queries this LocalService, separately from the nullable original
        // constructor mEconomyManagerInternal reference used by later accounting operations.
        let economy = crate::native_tare_service::EconomyManagerInternal::get()
            .ok_or_else(|| null_failure("Alarm Constants EconomyManagerInternal is null"))?;
        let listener = {
            let mut boot = self.boot_state();
            boot.tare_listener
                .get_or_insert_with(|| {
                    crate::native_tare_service::TareStateChangeListener::new(Arc::new(
                        TareListener(Arc::clone(self)),
                    ))
                })
                .clone()
        };
        economy.register_tare_state_change_listener(&listener, 1)?;
        self.on_alarm_properties_changed(
            config
                .read_properties("alarm_manager", &[])
                .map_err(status_failure)?,
        )?;
        self.update_tare_mode(economy.get_policy_enabled_mode(1))
    }

    pub(super) fn policy_facts(&self, alarm: &Alarm) -> Result<AlarmPolicyFacts, AlarmError> {
        // Every calculator tests its own original exemption before touching its external owner.
        // Core clock alarms must not acquire unrelated UsageStats/AppStateTracker/TARE facts.
        let battery_saver_restricted = if crate::native_alarm::policy::is_exempt_from_battery_saver(alarm) {
            false
        } else {
            let tracker = { self.boot_state().tracker.clone() };
            match tracker {
                None => false,
                Some(tracker) => tracker
                    .are_alarms_restricted(
                        alarm.creator_uid,
                        alarm.source_package.as_deref(),
                        true,
                    )
                    .map_err(AlarmError::Original)?,
            }
        };
        let exempt = {
            let state = self.lock_state()?;
            state.constants.tare_enabled
                || crate::native_alarm::policy::is_exempt_from_app_standby(alarm)
                || state.app_standby_parole
        };
        let standby_bucket = if exempt {
            crate::native_alarm::StandbyBucket::Active
        } else {
            self.live_standby_bucket(
                alarm.source_package.as_deref(),
                user_id(alarm.creator_uid),
                elapsed_realtime(),
            )?
        };
        let tare_affordable = if !self.lock_state()?.constants.tare_enabled
            || crate::native_alarm::policy::is_exempt_from_tare(alarm)
        {
            true
        } else {
            return Err(AlarmError::DependencyUnavailable(
                "Alarm TARE ON affordability path is unfinished".to_owned(),
            ));
        };
        Ok(AlarmPolicyFacts {
            battery_saver_restricted,
            standby_bucket,
            tare_affordable,
        })
    }

    pub(super) fn tracker_background_restricted(&self, alarm: &Alarm) -> Result<bool, AlarmError> {
        let tracker = { self.boot_state().tracker.clone() };
        match tracker {
            None => Ok(false),
            Some(tracker) => tracker
                .are_alarms_restricted(alarm.creator_uid, alarm.source_package.as_deref(), false)
                .map_err(AlarmError::Original),
        }
    }

    pub(super) fn tracker_force_all_enabled(&self) -> bool {
        let tracker = { self.boot_state().tracker.clone() };
        tracker.map_or(false, |tracker| tracker.is_force_all_apps_standby_enabled())
    }

    pub(super) fn note_alarm_history(&self, alarm: &Alarm, start: bool) -> Result<(), AlarmError> {
        let operation = match &alarm.target {
            DeliveryTarget::PendingIntent(target) => Some(&target.operation),
            _ => None,
        };
        let activity = self.activity_manager_internal()?;
        if start {
            activity.note_alarm_start(
                operation,
                alarm.work_source.as_ref(),
                alarm.uid,
                alarm.stats_tag.as_deref(),
            )
        } else {
            activity.note_alarm_finish(
                operation,
                alarm.work_source.as_ref(),
                alarm.uid,
                alarm.stats_tag.as_deref(),
            )
        }
        .map_err(AlarmError::Original)
    }

    pub(super) fn live_standby_bucket(
        &self,
        package: Option<&str>,
        user: i32,
        now: i64,
    ) -> Result<crate::native_alarm::StandbyBucket, AlarmError> {
        let usage = self.boot_state().usage.clone().ok_or_else(|| {
            AlarmError::Original(null_failure("Alarm UsageStatsManagerInternal is null"))
        })?;
        let package = package
            .ok_or_else(|| AlarmError::Original(null_failure("Alarm sourcePackage is null")))?;
        let bucket = usage
            .get_app_standby_bucket(package, user, now)
            .map_err(AlarmError::DependencyUnavailable)?;
        Ok(match bucket {
            45 => crate::native_alarm::StandbyBucket::Restricted,
            value if value <= 10 => crate::native_alarm::StandbyBucket::Active,
            value if value <= 20 => crate::native_alarm::StandbyBucket::WorkingSet,
            value if value <= 30 => crate::native_alarm::StandbyBucket::Frequent,
            value if value < 50 => crate::native_alarm::StandbyBucket::Rare,
            _ => crate::native_alarm::StandbyBucket::Never,
        })
    }

    pub(super) fn update_battery_saver_alarms(&self, uid: Option<i32>) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        let revision = self.lock_state()?.store.delivery_revision();
        let mut index = 0;
        let mut changed = false;
        loop {
            let next = { self.lock_state()?.store.delivery_at(index, revision)? };
            let Some(mut alarm) = next else { break; };
            index += 1;
            if uid.map_or(false, |uid| uid != alarm.creator_uid) {
                continue;
            }
            let now = elapsed_realtime();
            if crate::native_alarm::policy::is_exempt_from_battery_saver(&alarm) {
                continue;
            }
            let tracker = { self.boot_state().tracker.clone() };
            let restricted = match tracker {
                None => false,
                Some(tracker) => tracker
                    .are_alarms_restricted(
                        alarm.creator_uid,
                        alarm.source_package.as_deref(),
                        true,
                    )
                    .map_err(AlarmError::Original)?,
            };
            let mut state = self.lock_state()?;
            let constants = state.constants.clone();
            let State { policy, store, .. } = &mut *state;
            let alarm = store.delivery_by_id_mut(alarm.id).unwrap_or(&mut alarm);
            let old = alarm.when_elapsed;
            policy.apply_battery_saver(alarm, restricted, &constants, now);
            changed |= old != alarm.when_elapsed;
        }
        self.lock_state()?.store.finish_delivery_updates(changed);
        if changed {
            self.reschedule_kernel(self.lock_state()?)?;
        }
        Ok(())
    }

    fn remove_stopped_alarms(&self, uid: i32) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        if uid == SYSTEM_UID {
            return Ok(());
        }
        self.remove_where_fallible_serialized(
            |alarm| {
                if alarm.uid != uid {
                    return Ok(false);
                }
                self.activity_manager_internal()?
                    .is_app_start_mode_disabled(uid, &alarm.package_name)
                    .map_err(|status| AlarmError::ActivityManager(Arc::new(status)))
            },
            RemovalReason::Undefined,
        )
    }
}

struct TareListener(Arc<NativeAlarmManagerService>);
impl crate::native_tare_service::TareStateChangeCallback for TareListener {
    fn on_tare_enabled_mode_changed(&self, mode: i32) -> Result<(), CallbackFailure> {
        self.0.update_tare_mode(mode)
    }
}
struct StandbyListener(Arc<NativeAlarmManagerService>);
impl AppIdleStateChangeListener for StandbyListener {
    fn on_app_idle_state_changed(
        &self,
        package: &str,
        user: i32,
        _: bool,
        _: i32,
        _: i32,
    ) -> Result<(), CallbackFailure> {
        self.0
            .post_alarm_message(
                crate::native_alarm::handler::AlarmMessage::StandbyChanged(user, package.to_owned()),
                0,
            )
            .map_err(alarm_failure)
    }
    fn trigger_temporary_quota_bump(
        &self,
        package: &str,
        user: i32,
    ) -> Result<(), CallbackFailure> {
        self.0
            .on_temporary_quota_bump(package, user)
            .map_err(alarm_failure)
    }
}
struct ForceListener(Arc<NativeAlarmManagerService>);
impl AlarmListener for ForceListener {
    fn update_all_alarms(&self) -> Result<(), CallbackFailure> {
        self.0
            .update_battery_saver_alarms(None)
            .map_err(alarm_failure)
    }
    fn update_alarms_for_uid(&self, uid: i32) -> Result<(), CallbackFailure> {
        self.0
            .update_battery_saver_alarms(Some(uid))
            .map_err(alarm_failure)
    }
    fn unblock_all_unrestricted_alarms(&self) -> Result<(), CallbackFailure> {
        self.0
            .send_all_unrestricted_pending_background()
            .map_err(alarm_failure)
    }
    fn unblock_alarms_for_uid(&self, uid: i32) -> Result<(), CallbackFailure> {
        self.0
            .send_pending_background(uid, None)
            .map_err(alarm_failure)
    }
    fn unblock_alarms_for_uid_package(
        &self,
        uid: i32,
        package: Option<&str>,
    ) -> Result<(), CallbackFailure> {
        self.0
            .send_pending_background(uid, package)
            .map_err(alarm_failure)
    }
    fn remove_alarms_for_uid(&self, uid: i32) -> Result<(), CallbackFailure> {
        self.0.remove_stopped_alarms(uid).map_err(alarm_failure)
    }
    fn handle_uid_cached_changed(&self, uid: i32, cached: bool) -> Result<(), CallbackFailure> {
        if native_framework::native_compat_changes_client::is_change_enabled_by_uid(265195908, uid)
            .map_err(status_failure)?
        {
            self.0
                .uid_cached_changed(uid, cached)
                .map_err(alarm_failure)?;
        }
        Ok(())
    }
}

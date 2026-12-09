// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemServer's original owner edges for AlarmManager's exact-alarm permission path.
//!
//! This is retained for the complete Alarm lifecycle composition. Constructing an adapter is
//! not an Alarm onStart/phase-500 receipt and does not publish the unfinished service.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_manager_service::process_owner::ActivityManagerProcessOwner;
use native_framework::native_activity_thread_runtime::{NativeApplicationContext, NativeSystemActivityThread,
    SendBroadcastRequest};
use crate::native_alarm::{alarm_status, AlarmActivityEffects, AlarmError, AlarmPermissionEffects, CallerIdentity,
    AlarmClockInfo, AlarmHandlerEffects, AlarmResourceFailure, NativeAlarmManagerService,
    UnpublishedNativeAlarmOwner};
use crate::native_appops_service::{AppOpsExactAlarmObserver, AppOpsExactAlarmRegistration,
    AppStateTrackerAppOpsFailure, NativeAppOpsAlarmProjection};
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_content_settings_client::NativeAlarmClockSettingsClient;
use native_framework::native_date_format::{best_date_time_pattern, format_millis,
    Failure, PatternOutcome};
#[cfg(not(native_icu_date_core))]
use native_framework::native_date_format::{long_time_pattern_for_locale, long_time_pattern_uses_24_hour};
use native_framework::native_intent::Intent;
use native_locale_client::LocaleValue;
use crate::native_permission_manager::PermissionAppOpsAdapter;
use crate::native_system_service::{SystemService, SystemServicePhaseFailure, TargetUser,
    PHASE_SYSTEM_SERVICES_READY};
use native_device_config_system_server::SystemServerDeviceConfig;
use std::sync::{Arc, Mutex};

const SCHEDULE_EXACT_ALARM: &str = "android.permission.SCHEDULE_EXACT_ALARM";
const USE_EXACT_ALARM: &str = "android.permission.USE_EXACT_ALARM";
const REQUIRE_EXACT_ALARM_PERMISSION: i64 = 171_306_433;
const ENFORCE_MINIMUM_WINDOW_ON_INEXACT_ALARMS: i64 = 185_199_076;
const ENABLE_USE_EXACT_ALARM: i64 = 218_533_173;
const SCHEDULE_EXACT_ALARM_DENIED_BY_DEFAULT: i64 = 226_439_802;
const SCHEDULE_EXACT_ALARM_DOES_NOT_ELEVATE_BUCKET: i64 = 262_645_982;
const PID_UNKNOWN: i32 = -1;

/// Same AMS LocalService selected by Alarm's original AMI field. The registry/AMS lifecycle
/// retains the authority; this host edge is weak so PendingIntent/Alarm cancellation cannot
/// create an owner cycle. One upgrade keeps the original authority alive for the whole call.
pub struct AlarmWakeupBridge(std::sync::Weak<
    crate::native_activity_manager_service::local_service::ActivityManagerLocalService>);

impl AlarmWakeupBridge {
    pub fn new(activity: &Arc<crate::native_activity_manager_service::local_service::ActivityManagerLocalService>) -> Self {
        Self(Arc::downgrade(activity))
    }
}

impl AlarmActivityEffects for AlarmWakeupBridge {
    fn note_wakeup_alarm(&self, alarm: &crate::native_alarm::Alarm) -> Result<(), AlarmError> {
        let activity = self.0.upgrade().ok_or_else(|| AlarmError::Original(
            native_framework::native_throwable_sdk::null_pointer_failure()))?;
        let sender = match &alarm.target {
            crate::native_alarm::DeliveryTarget::PendingIntent(target) => Some(target.operation.as_binder()),
            crate::native_alarm::DeliveryTarget::DirectListener { .. } => None,
        };
        activity.note_wakeup_alarm(sender.as_ref(), alarm.work_source.as_ref(), alarm.uid,
            Some(&alarm.package_name), alarm.stats_tag.as_deref()).map_err(AlarmError::Original)
    }
}

/// Message 2 keeps the original System Context, Settings provider holder and ActivityThread
/// broadcast transport. There is no Alarm-local settings cache, locale default or executor.
pub struct AlarmNextClockBridge {
    context: NativeApplicationContext,
    activity_thread: Arc<NativeSystemActivityThread>,
    settings: NativeAlarmClockSettingsClient,
}

impl AlarmNextClockBridge {
    pub fn new(context: NativeApplicationContext,
        activity_thread: Arc<NativeSystemActivityThread>,
        settings: NativeAlarmClockSettingsClient) -> Self {
        Self { context, activity_thread, settings }
    }

    fn cleaner_failure(failure: Failure) -> Result<(), AlarmError> {
        unsafe extern "C" fn append(context: *mut std::ffi::c_void,
            text: *const u8, length: usize) {
            if length != 0 {
                (*context.cast::<Vec<u8>>()).extend_from_slice(
                    std::slice::from_raw_parts(text, length));
            }
        }
        let mut description = Vec::<u8>::new();
        if let Some(describe) = failure.describe {
            unsafe { describe(failure.payload,
                (&mut description as *mut Vec<u8>).cast(), append); }
        }
        log::error!(target: "AlarmManager", "Cleaner terminated abnormally: {}",
            String::from_utf8_lossy(&description));
        if let Some(destroy) = failure.destroy { unsafe { destroy(failure.payload); } }
        // jdk.internal.ref.Cleaner.clean catches the original Throwable, prints the fatal
        // diagnostic, then invokes the existing native exit callback/terminal owner.
        native_framework::native_runtime_shutdown::exit(1)
    }

    #[cfg(native_icu_date_core)]
    fn pattern(outcome: PatternOutcome) -> Result<Vec<u16>, AlarmError> {
        outcome.into_callback_result().map_err(AlarmError::Original)
    }
    #[cfg(not(native_icu_date_core))]
    fn pattern(outcome: PatternOutcome) -> Result<Vec<u16>, AlarmError> {
        let mut outcome = outcome;
        let result = outcome.result().map(<[u16]>::to_vec).map_err(|error|
            AlarmError::DependencyUnavailable(format!(
                "DateTimePatternGenerator: code={} detail={} query={}",
                error.code, error.detail, error.query_code)));
        let mut failure = Failure::success();
        let mut cleanup_error = None;
        while unsafe { outcome.cleanup_next(&mut failure) } {
            if !failure.payload.is_null() {
                if let Err(error) = Self::cleaner_failure(failure) {
                    cleanup_error = Some(error);
                }
                failure = Failure::success();
            }
        }
        unsafe { outcome.release(); }
        if let Some(error) = cleanup_error { return Err(error); }
        result
    }

    fn formatted(&self, user: i32, alarm: Option<&AlarmClockInfo>)
        -> Result<String, AlarmError> {
        let use_24_hour = match self.settings.time_12_24(user).map_err(AlarmError::Settings)? {
            Some(value) => value == "24",
            None => {
                let resources = self.context.context_resources().map_err(|error|
                    AlarmError::Resources(AlarmResourceFailure(Arc::new(error))))?;
                let resources = resources.ok_or_else(|| AlarmError::Original(
                    native_framework::native_context_sdk::null_pointer_failure()))?;
                if !resources.is_direct_system() {
                    return Err(AlarmError::DependencyUnavailable(
                        "Alarm System Context uses an unattached package Resources configuration"
                            .to_owned()));
                }
                let configuration = native_framework::native_system_resources::configuration()
                    .map_err(AlarmError::DependencyUnavailable)?;
                let locale = configuration.locales.first_locale().ok_or_else(||
                    AlarmError::IllegalState("NullPointerException: Configuration.locale".to_owned()))?;
                #[cfg(native_icu_date_core)]
                { native_framework::native_date_format::is_24_hour_locale(&locale)
                    .map_err(AlarmError::Original)? }
                #[cfg(not(native_icu_date_core))]
                { let pattern = Self::pattern(long_time_pattern_for_locale(&locale))?;
                    long_time_pattern_uses_24_hour(&pattern) }
            }
        };
        let skeleton: Vec<u16> = if use_24_hour { "EHm" } else { "Ehma" }
            .to_utf16_vec();
        let locale = LocaleValue::default_value().map_err(|error| {
            #[cfg(native_icu_date_core)]
            { AlarmError::Original(native_framework::native_date_format::locale_pattern_failure(error)) }
            #[cfg(not(native_icu_date_core))]
            { AlarmError::DependencyUnavailable(error.to_string()) }
        })?;
        let pattern = Self::pattern(best_date_time_pattern(
            &locale, &skeleton, report_alarm_clock_date_format_compat))?;
        let Some(alarm) = alarm else { return Ok(String::new()); };
        let mut formatted = format_millis(&pattern, alarm.trigger_wall_time_millis());
        let result = formatted.result().map(<[u16]>::to_vec).map_err(|error|
            AlarmError::DependencyUnavailable(format!("DateFormat.format: {error:?}")));
        let mut failure = Failure::success();
        let mut cleanup_error = None;
        while unsafe { formatted.cleanup_next(&mut failure) } {
            if !failure.payload.is_null() {
                if let Err(error) = Self::cleaner_failure(failure) {
                    cleanup_error = Some(error);
                }
                failure = Failure::success();
            }
        }
        unsafe { formatted.release(); }
        if let Some(error) = cleanup_error { return Err(error); }
        String::from_utf16(&result?).map_err(|error|
            AlarmError::DependencyUnavailable(format!("DateFormat UTF-16: {error}")))
    }
}

extern "C" fn report_alarm_clock_date_format_compat() {
    let _ = native_compatibility_client::is_change_enabled(170_233_598);
}

impl AlarmHandlerEffects for AlarmNextClockBridge {
    fn next_alarm_clock_changed(&self, user: i32, alarm: Option<&AlarmClockInfo>)
        -> Result<(), AlarmError> {
        let formatted = self.formatted(user, alarm)?;
        // The original boolean result is ignored, including RemoteException -> false.
        let _ = self.settings.put_next_alarm_formatted(user, &formatted)
            .map_err(AlarmError::Settings)?;
        let mut intent = Intent::with_action("android.app.action.NEXT_ALARM_CLOCK_CHANGED");
        intent.flags = 0x2000_0000 | 0x0100_0000;
        self.activity_thread.send_broadcast(SendBroadcastRequest {
            calling_package: "android".to_owned(), calling_feature_id: None,
            intent, owner_payload: Vec::new(), resolved_type: None,
            required_permissions: Vec::new(), excluded_permissions: Vec::new(),
            excluded_packages: Vec::new(), app_op: None, options: Default::default(),
            result_to: None, initial_result: Default::default(), ordered: false,
            sticky: false, user_id: user, broadcast_allow_list: None,
            timeout_exempt: false, share_identity: false,
        }).map(|_| ()).map_err(AlarmError::Broadcast)
    }
}

/// Original AlarmManagerService SystemService entry, shared by the reached diagnostic and
/// normal paths. The owner retains phase-500 ordering and all registration state.
pub struct AlarmLifecycleSystemService {
    pub composition: UnpublishedNativeAlarmOwner,
    pub device_config: SystemServerDeviceConfig,
}

impl SystemService for AlarmLifecycleSystemService {
    fn name(&self) -> &'static str { "com.android.server.alarm.AlarmManagerService" }

    fn on_start(&self) -> Result<(), String> {
        // SystemServiceManager calls this on SystemServer's prepared main Looper after the
        // shared Thread parent and uncaught-exception setup. Alarm owns the sole waiter thread.
        unsafe { self.composition.on_start() }.map_err(|error| error.to_string())
    }

    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        // Same main-Looper/Thread-parent precondition as the original onStart above.
        unsafe { self.composition.on_start() }.map_err(|error|
            SystemServicePhaseFailure::Original(error.into_callback_failure()))
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        if phase == PHASE_SYSTEM_SERVICES_READY {
            return self.composition.owner.on_system_services_ready(self.device_config.clone())
                .map_err(|error| error.to_string());
        }
        Ok(())
    }

    fn on_boot_phase_typed(&self, phase: i32) -> Result<(), SystemServicePhaseFailure> {
        if phase == PHASE_SYSTEM_SERVICES_READY {
            return self.composition.owner.on_system_services_ready(self.device_config.clone())
                .map_err(SystemServicePhaseFailure::Original);
        }
        Ok(())
    }

    fn on_user_starting(&self, user: &TargetUser) -> Result<(), String> {
        let user_id = i32::try_from(user.user_id())
            .map_err(|_| "AlarmManagerService user ID exceeds Android range".to_owned())?;
        self.composition.owner.on_user_starting(user_id)
            .map_err(|error| error.to_string())
    }
}

/// No copied permission, AppOps or Compat state. All decisions are made at Alarm's call site.
pub struct AlarmPermissionBridge {
    context: NativeApplicationContext,
    appops: NativeAppOpsAlarmProjection,
    permission: PermissionAppOpsAdapter,
    processes: Arc<ActivityManagerProcessOwner>,
    registration: Mutex<Option<AppOpsExactAlarmRegistration>>,
}

impl AlarmPermissionBridge {
    pub fn new(context: NativeApplicationContext, appops: NativeAppOpsAlarmProjection,
        permission: PermissionAppOpsAdapter,
        processes: Arc<ActivityManagerProcessOwner>) -> Self {
        Self { context, appops, permission, processes, registration: Mutex::new(None) }
    }

    fn compat(&self, change_id: i64, package: Option<&str>, user: i32)
        -> Result<bool, AlarmError> {
        native_framework::native_compat_changes_client::is_change_enabled_by_package_nullable(
            change_id, package, user).map_err(|error| AlarmError::Framework(Arc::new(error)))
    }

    fn preflight(&self, permission: &str, package: Option<&str>, uid: i32)
        -> Result<bool, AlarmError> {
        self.context.check_permission_preflight(permission, PID_UNKNOWN, uid, package)
            .map(|result| result == 0)
            .map_err(|error| AlarmError::Framework(Arc::new(error)))
    }

    fn enforce_calling_or_self(&self, permission: &str, operation: &str)
        -> Result<(), AlarmError> {
        self.context.enforce_calling_or_self_permission(permission, Some(operation))
            .map_err(|error| AlarmError::Framework(Arc::new(error)))
    }

}

impl AlarmPermissionEffects for AlarmPermissionBridge {
    fn enforce_update_device_stats(&self, caller: CallerIdentity) -> Result<(), AlarmError> {
        self.context.enforce_permission("android.permission.UPDATE_DEVICE_STATS", caller.pid,
            caller.uid, Some("AlarmManager.set"))
            .map_err(|error| AlarmError::Framework(Arc::new(error)))
    }

    fn enforce_schedule_prioritized_alarm(&self, caller: CallerIdentity)
        -> Result<(), AlarmError> {
        self.context.enforce_permission("android.permission.SCHEDULE_PRIORITIZED_ALARM",
            caller.pid, caller.uid, Some("AlarmManager.setPrioritized"))
            .map_err(|error| AlarmError::Framework(Arc::new(error)))
    }

    fn enforce_set_time(&self, _caller: CallerIdentity) -> Result<(), AlarmError> {
        self.enforce_calling_or_self("android.permission.SET_TIME", "setTime")
    }

    fn enforce_set_time_zone(&self, _caller: CallerIdentity) -> Result<(), AlarmError> {
        self.enforce_calling_or_self("android.permission.SET_TIME_ZONE", "setTimeZone")
    }

    fn enforce_interact_across_users_full(&self, _caller: CallerIdentity)
        -> Result<(), AlarmError> {
        self.enforce_calling_or_self("android.permission.INTERACT_ACROSS_USERS_FULL",
            "hasScheduleExactAlarm")
    }

    fn enforce_dump(&self, _caller: CallerIdentity) -> Result<(), AlarmError> {
        self.enforce_calling_or_self("android.permission.DUMP", "getConfigVersion")
    }

    fn exact_alarm_change_enabled(&self, package: Option<&str>, user: i32)
        -> Result<bool, AlarmError> {
        self.compat(REQUIRE_EXACT_ALARM_PERMISSION, package, user)
    }

    fn use_exact_alarm_enabled(&self, package: Option<&str>, user: i32)
        -> Result<bool, AlarmError> {
        self.compat(ENABLE_USE_EXACT_ALARM, package, user)
    }

    fn schedule_exact_denied_by_default(&self, package: Option<&str>, user: i32)
        -> Result<bool, AlarmError> {
        self.compat(SCHEDULE_EXACT_ALARM_DENIED_BY_DEFAULT, package, user)
    }

    fn use_exact_alarm_preflight(&self, package: Option<&str>, uid: i32)
        -> Result<bool, AlarmError> {
        self.preflight(USE_EXACT_ALARM, package, uid)
    }

    fn schedule_exact_alarm_preflight(&self, package: &str, uid: i32)
        -> Result<bool, AlarmError> {
        self.preflight(SCHEDULE_EXACT_ALARM, Some(package), uid)
    }

    fn schedule_exact_alarm_app_op(&self, package: Option<&str>, uid: i32)
        -> Result<i32, AlarmError> {
        self.appops.check_exact_alarm_mode(uid, package)
            .map_err(AlarmError::DependencyUnavailable)
    }

    fn schedule_exact_alarm_default_app_op(&self) -> Result<i32, AlarmError> {
        self.appops.default_exact_alarm_mode().map_err(AlarmError::DependencyUnavailable)
    }

    fn schedule_exact_alarm_permission_check(&self, uid: i32) -> Result<bool, AlarmError> {
        self.context.check_permission(Some(SCHEDULE_EXACT_ALARM), PID_UNKNOWN, uid)
            .map(|result| result == 0)
            .map_err(|error| AlarmError::Framework(Arc::new(error)))
    }

    fn schedule_exact_alarm_packages(&self) -> Result<Vec<String>, AlarmError> {
        // PermissionManagerServiceInternal's local query reads the same live owner index.
        self.permission.app_op_permission_packages(SCHEDULE_EXACT_ALARM)
            .map_err(|error| AlarmError::DependencyUnavailable(error.to_string()))
    }

    fn start_watching_exact_alarm_mode(&self, owner: Arc<NativeAlarmManagerService>)
        -> Result<(), AlarmError> {
        // Do not hold an extra Rust mutex while registering an AppOps callback: registration
        // and a later callback may re-enter Alarm. AppOps itself rejects duplicate registration.
        if self.registration.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            return Err(AlarmError::IllegalState(
                "Alarm exact AppOps watcher was registered twice".to_owned()));
        }
        let registration = self.appops.register_exact_alarm_observer(
            Arc::new(AlarmExactAppOpsObserver(owner)))
            .map_err(|error| match error {
                AppStateTrackerAppOpsFailure::Authority(
                    crate::native_appops_service::AppOpsBinderError::Thrown(status)) =>
                    AlarmError::Framework(status),
                error => AlarmError::Original(error.into_callback_failure()),
            })?;
        *self.registration.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(registration);
        Ok(())
    }

    fn kill_uid(&self, app_id: i32, user_id: i32, reason: &str) -> Result<(), AlarmError> {
        // PermissionManagerService.killUid clears identity around the AMS call and restores it
        // even if the synchronous in-process process owner reports an error.
        let app_id = u32::try_from(app_id)
            .map_err(|_| AlarmError::InvalidArgument(format!("negative app ID {app_id}")))?;
        let _identity = BinderCallingIdentity::clear();
        self.processes.kill_uid_for_permission_change(app_id, user_id, reason)
            .map_err(|error| AlarmError::Delivery(error.to_string()))
    }

    fn minimum_window_change_enabled(&self, package: &str, user: i32)
        -> Result<bool, AlarmError> {
        self.compat(ENFORCE_MINIMUM_WINDOW_ON_INEXACT_ALARMS, Some(package), user)
    }

    fn schedule_exact_does_not_elevate_bucket(&self, package: &str, user: i32)
        -> Result<bool, AlarmError> {
        self.compat(SCHEDULE_EXACT_ALARM_DOES_NOT_ELEVATE_BUCKET, Some(package), user)
    }
}

/// AppOps retains this strong callback exactly as the anonymous AOSP Binder callback retains
/// its outer AlarmManagerService. Alarm's phase-500 lifecycle retains the registration handle.
pub struct AlarmExactAppOpsObserver(pub Arc<NativeAlarmManagerService>);

impl AppOpsExactAlarmObserver for AlarmExactAppOpsObserver {
    fn on_exact_alarm_op_changed(&self, uid: i32, package_name: Option<&str>)
        -> binder::Result<()> {
        self.0.on_exact_alarm_app_op_changed(uid, package_name).map_err(alarm_status)
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production boundaries for the API-34 Native DeviceIdleController owner.
//!
//! The host supplies the existing AppSchedulingModuleThread Handler/Looper and AlarmManager owner.
//! This module never starts a thread, daemon, executor, or alternate timer queue.

use crate::native_device_idle::{BatteryStatsCallError, DeviceIdleError};
use crate::native_device_idle::model::{
    AlarmKind, AlarmRequest, AllowlistSnapshot, AnyMotionResult, ConstraintMinimumState,
    DeviceIdleConstants, DirectTemporaryAllowlistRequest, HandlerEvent, HandlerEventKind, IdleMode,
    IdleSnapshot, TemporaryAllowlistOutcome, TemporaryAllowlistRequest, WakeLockKind,
    REASON_DOMAIN_VERIFICATION_V1, REASON_DOMAIN_VERIFICATION_V2, SYSTEM_UID,
    TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED, USER_SYSTEM,
};
use crate::native_device_idle::runtime::{DeviceIdleRuntime, RuntimeConfiguration};
use native_handler_runtime::CallbackFailure;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Permission required for permanent allowlist and idle-state mutations.
pub const DEVICE_POWER_PERMISSION: &str = "android.permission.DEVICE_POWER";
/// Permission required for Binder temporary-allowlist mutations.
pub const CHANGE_DEVICE_IDLE_TEMP_WHITELIST_PERMISSION: &str =
    "android.permission.CHANGE_DEVICE_IDLE_TEMP_WHITELIST";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Binder identity captured by the system-server service stub.
pub struct BinderCaller {
    /// Calling UID.
    pub uid: i32,
    /// Calling PID.
    pub pid: i32,
    /// Calling Android user.
    pub user_id: i32,
}

/// Monotonic clock supplied by system_server.
pub trait DeviceIdleClock: Send + Sync {
    /// Returns elapsed realtime in milliseconds.
    fn elapsed_realtime_millis(&self) -> i64;
}

/// Binder identity operations supplied by the system-server Binder runtime.
pub trait DeviceIdleBinderIdentityEffects: Send + Sync {
    /// Clears the current Binder calling identity and returns its restore token.
    fn clear_calling_identity(&self) -> Result<i64, String>;
    /// Restores a previously cleared Binder calling identity.
    fn restore_calling_identity(&self, token: i64) -> Result<(), String>;
}

/// Adapter over DeviceIdleController's Handler on AppSchedulingModuleThread.
pub trait DeviceIdleHandlerEffects: Send + Sync {
    /// Posts DeviceIdle work after `delay_millis` on the existing owner Handler.
    fn post(&self, event: HandlerEvent, delay_millis: i64) -> Result<(), String>;
    /// Removes all pending work identified by `kind`.
    fn remove(&self, kind: HandlerEventKind) -> Result<(), String>;
}

/// Adapter over AlarmManager/AlarmManagerInternal. `dispatch_alarm` must be invoked on the same
/// Handler selected by DeviceIdleController, matching Java OnAlarmListener delivery.
pub trait DeviceIdleAlarmEffects: Send + Sync {
    /// Schedules or replaces one DeviceIdle alarm.
    fn set(&self, request: AlarmRequest) -> Result<(), String>;
    /// Cancels one DeviceIdle alarm identity.
    fn cancel(&self, kind: AlarmKind) -> Result<(), String>;
    /// Returns AlarmManager's next wake-from-idle trigger, if represented by the host.
    fn next_wake_from_idle_elapsed_millis(&self) -> Result<i64, String>;
    /// Returns whether AlarmManager is currently in idle-until mode.
    fn is_idling(&self) -> Result<bool, String>;
}

/// PackageManager queries required by DeviceIdleController.
pub trait DeviceIdlePackageEffects: Send + Sync {
    /// Resolves a package UID in one Android user, or `None` when absent.
    fn package_uid(&self, package_name: &str, user_id: i32) -> Result<Option<i32>, String>;
    /// `PackageManager.MATCH_ANY_USER` lookup used by persistent user allowlist restore/mutation.
    fn package_app_id_any_user(&self, package_name: &str) -> Result<Option<i32>, String>;
    /// Resolves an app-id only when the package is a system package.
    fn system_package_app_id(&self, package_name: &str) -> Result<Option<i32>, String>;
    /// Returns whether PackageManager filters this package from the caller.
    fn filter_app_access(
        &self,
        package_name: &str,
        calling_uid: i32,
        calling_user_id: i32,
    ) -> Result<bool, String>;
}

/// SystemConfig allowlist source owned outside DeviceIdleController.
pub trait DeviceIdleSystemConfigEffects: Send + Sync {
    /// Returns declaration insertion order for the except-idle ArraySet; the owner reproduces
    /// `valueAt` hash order before PackageManager lookups.
    fn allow_in_power_save_except_idle(&self) -> Result<Vec<String>, String>;
    /// Returns declaration insertion order for the full-idle ArraySet.
    fn allow_in_power_save(&self) -> Result<Vec<String>, String>;
}

/// Permission and incoming-user enforcement supplied by system_server.
pub trait DeviceIdlePermissionEffects: Send + Sync {
    /// Checks a permission for a Binder UID/PID pair.
    fn has_permission(&self, uid: i32, pid: i32, permission: &str) -> Result<bool, String>;
    /// Applies ActivityManager's incoming-user policy and returns the resolved user.
    fn handle_incoming_user(
        &self,
        calling_uid: i32,
        calling_pid: i32,
        requested_user_id: i32,
        allow_all: bool,
        require_full: bool,
        operation: &str,
    ) -> Result<i32, String>;
}

/// Narrow ActivityManagerInternal effects owned by AMS.
pub trait DeviceIdleActivityManagerEffects: Send + Sync {
    /// Publishes complete permanent allowlist arrays to AMS.
    fn set_device_idle_allowlist(
        &self,
        all_app_ids: &[i32],
        except_idle_app_ids: &[i32],
    ) -> Result<(), String>;
    #[allow(clippy::too_many_arguments)]
    /// Publishes an add, extension, removal, or complete temporary allowlist to AMS.
    fn update_device_idle_temp_allowlist(
        &self,
        complete_app_ids: Option<&[i32]>,
        uid: i32,
        adding: bool,
        duration_millis: i64,
        temp_allowlist_type: i32,
        reason_code: i32,
        reason: Option<&str>,
        calling_uid: i32,
    ) -> Result<(), DeviceIdleError>;
    /// Returns AMS policy for push messaging after exemption quota is exceeded.
    fn push_messaging_over_quota_behavior(&self) -> Result<i32, String>;
}

/// Narrow PowerManagerInternal effects owned by PowerManager.
pub trait DeviceIdlePowerEffects: Send + Sync {
    /// Publishes the permanent full-idle app-id array.
    fn set_device_idle_allowlist(&self, app_ids: &[i32]) -> Result<(), String>;
    /// Publishes the complete temporary app-id array.
    fn set_device_idle_temp_allowlist(&self, app_ids: &[i32]) -> Result<(), String>;
    /// Enables or disables deep device-idle mode and reports whether state changed.
    fn set_device_idle_mode(&self, enabled: bool) -> Result<bool, String>;
    /// Enables or disables light device-idle mode and reports whether state changed.
    fn set_light_device_idle_mode(&self, enabled: bool) -> Result<bool, String>;
}

/// Narrow INetworkPolicyManager effects owned by NetworkPolicy.
pub trait DeviceIdleNetworkPolicyEffects: Send + Sync {
    /// Calls the same-process NPMS local Stub. Retain its original callback exception: this
    /// producer's permission/rule failures are not DeviceIdle's checked RemoteException catch.
    fn set_device_idle_mode(&self, enabled: bool) -> Result<(), CallbackFailure>;
    /// Publishes one temporary exemption delta with its attribution.
    fn on_temp_power_save_allowlist_change(
        &self,
        app_id: i32,
        added: bool,
        reason_code: i32,
        reason: Option<&str>,
    ) -> Result<(), CallbackFailure>;
}

/// BatteryStats notes emitted by DeviceIdleController.
pub trait DeviceIdleBatteryStatsEffects: Send + Sync {
    /// Records a device-idle mode transition.
    fn note_device_idle_mode(
        &self,
        mode: IdleMode,
        reason: Option<&str>,
        uid: i32,
    ) -> Result<(), String>;
    /// Records the first insertion of a temporary exemption.
    fn note_temp_allowlist_start(&self, reason: Option<&str>, uid: i32) -> Result<(), BatteryStatsCallError>;
    /// Records expiry or explicit removal of a temporary exemption.
    fn note_temp_allowlist_finish(&self, reason: Option<&str>, app_id: i32) -> Result<(), BatteryStatsCallError>;
}

/// AppStandbyInternal exemption-list publication.
pub trait DeviceIdleAppStandbyEffects: Send + Sync {
    /// Publishes complete permanent and temporary app-id lists.
    fn set_power_save_exemption_lists(
        &self,
        except_idle_app_ids: &[i32],
        user_app_ids: &[i32],
        temporary_app_ids: &[i32],
    ) -> Result<(), String>;
}

/// Broadcast effects owned by the system-server broadcast path.
pub trait DeviceIdleBroadcastEffects: Send + Sync {
    /// Sends the permanent power-save allowlist-changed broadcast.
    fn power_save_allowlist_changed(&self) -> Result<(), String>;
    /// Sends the temporary power-save allowlist-changed broadcast.
    fn power_save_temp_allowlist_changed(&self) -> Result<(), String>;
    /// Sends the requested idle-mode broadcast, optionally ordered.
    fn idle_mode_changed(&self, mode: IdleMode, ordered: bool) -> Result<(), String>;
}

/// Existing PowerManager wake-lock effects used by DeviceIdleController.
pub trait DeviceIdleWakeLockEffects: Send + Sync {
    /// Acquires the selected owner wake lock.
    fn acquire(&self, kind: WakeLockKind) -> Result<(), String>;
    /// Releases the selected owner wake lock.
    fn release(&self, kind: WakeLockKind) -> Result<(), String>;
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
/// Location providers successfully registered for idle sensing.
pub struct LocationMonitoring {
    /// Whether fused-location monitoring started.
    pub fused: bool,
    /// Whether GPS monitoring started.
    pub gps: bool,
}

/// Existing sensor and location owner effects used by deep idle.
pub trait DeviceIdleSensorLocationEffects: Send + Sync {
    /// Returns whether the configured significant-motion sensor exists.
    fn motion_sensor_available(&self) -> Result<bool, String>;
    /// Starts significant-motion monitoring and reports successful registration.
    fn start_significant_motion(&self) -> Result<bool, String>;
    /// Stops significant-motion monitoring.
    fn stop_significant_motion(&self) -> Result<(), String>;
    /// Starts an AnyMotion check.
    fn start_any_motion_check(&self) -> Result<(), String>;
    /// Stops an AnyMotion check.
    fn stop_any_motion_check(&self) -> Result<(), String>;
    /// Starts available fused and GPS location monitoring.
    fn start_location_monitoring(&self) -> Result<LocationMonitoring, String>;
    /// Stops all location monitoring started for DeviceIdle.
    fn stop_location_monitoring(&self) -> Result<(), String>;
}

/// Local DeviceIdleController listener callbacks.
pub trait DeviceIdleCallbackEffects: Send + Sync {
    /// Asks a registered constraint to start or stop monitoring.
    fn constraint_monitoring_changed(&self, id: u64, monitoring: bool) -> Result<(), String>;
    /// Reports stationary state to a registered listener.
    fn stationary_changed(&self, listener_id: u64, stationary: bool) -> Result<(), String>;
}

/// Non-fatal diagnostics sink supplied by Integration.
pub trait DeviceIdleDiagnostics: Send + Sync {
    /// Records an owner diagnostic without changing control flow.
    fn diagnostic(&self, message: &str);
}

/// Authorities available for DeviceIdleController construction and onStart.
/// AOSP does not resolve the remaining managers until phase 500.
pub struct NativeDeviceIdleDependencies {
    /// Monotonic clock.
    pub clock: Arc<dyn DeviceIdleClock>,
    /// Binder identity authority.
    pub binder_identity: Arc<dyn DeviceIdleBinderIdentityEffects>,
    /// AppSchedulingModuleThread Handler.
    pub handler: Arc<dyn DeviceIdleHandlerEffects>,
    /// PackageManager authority.
    pub package: Arc<dyn DeviceIdlePackageEffects>,
    /// SystemConfig authority.
    pub system_config: Arc<dyn DeviceIdleSystemConfigEffects>,
    /// Permission and incoming-user authority.
    pub permission: Arc<dyn DeviceIdlePermissionEffects>,
    /// Non-fatal diagnostic reporting.
    pub diagnostics: Arc<dyn DeviceIdleDiagnostics>,
}

/// Authorities obtained by DeviceIdleController at phase 500, after AlarmManager.onStart.
/// They are not constructor/onStart prerequisites in the original AOSP control flow.
pub struct NativeDeviceIdlePhase500Dependencies {
    /// AlarmManager and AlarmManagerInternal authority.
    pub alarms: Arc<dyn DeviceIdleAlarmEffects>,
    /// ActivityManagerInternal authority resolved at phase 500.
    pub activity_manager: Arc<dyn DeviceIdleActivityManagerEffects>,
    /// PowerManagerInternal authority resolved at phase 500.
    pub power: Arc<dyn DeviceIdlePowerEffects>,
    /// NetworkPolicyManagerInternal authority resolved at phase 500.
    pub network_policy: Arc<dyn DeviceIdleNetworkPolicyEffects>,
    /// BatteryStats authority resolved at phase 500.
    pub battery_stats: Arc<dyn DeviceIdleBatteryStatsEffects>,
    /// AppStateTracker/AppStandby authority readied at phase 500.
    pub app_standby: Arc<dyn DeviceIdleAppStandbyEffects>,
    /// Context broadcast authority and registered receivers created at phase 500.
    pub broadcasts: Arc<dyn DeviceIdleBroadcastEffects>,
    /// Two PowerManager wake locks constructed at phase 500.
    pub wake_locks: Arc<dyn DeviceIdleWakeLockEffects>,
    /// SensorManager, significant-motion and location registration authority.
    pub sensor_location: Arc<dyn DeviceIdleSensorLocationEffects>,
    /// Original in-process constraint and stationary-listener callbacks.
    pub callbacks: Arc<dyn DeviceIdleCallbackEffects>,
}

#[derive(Clone, Debug)]
/// Product configuration used to compose the Native owner.
pub struct NativeDeviceIdleConfiguration {
    /// Path to DeviceIdleController's `deviceidle.xml`.
    pub config_file: PathBuf,
    /// API-34 timing and policy constants.
    pub constants: DeviceIdleConstants,
    /// Whether the light-idle state machine is enabled.
    pub light_enabled: bool,
    /// Whether the deep-idle state machine is enabled.
    pub deep_enabled: bool,
    /// Whether deep idle uses the significant-motion sensor.
    pub use_motion_sensor: bool,
    /// Whether prefetch location handling is enabled.
    pub location_prefetch_enabled: bool,
}

#[must_use = "Integration must publish the owner and mark system-services-ready"]
/// Composed owner whose Binder and local services have not yet been published.
pub struct UnpublishedNativeDeviceIdleOwner {
    runtime: Arc<DeviceIdleRuntime>,
    published: Arc<AtomicBool>,
}

#[derive(Clone)]
/// Published DeviceIdleController owner handle.
pub struct NativeDeviceIdleOwner {
    runtime: Arc<DeviceIdleRuntime>,
    published: Arc<AtomicBool>,
}

/// Composes DeviceIdleController without creating threads or publishing services.
pub fn compose_native_device_idle(
    dependencies: NativeDeviceIdleDependencies,
    configuration: NativeDeviceIdleConfiguration,
) -> Result<UnpublishedNativeDeviceIdleOwner, String> {
    let runtime = Arc::new(DeviceIdleRuntime::new(
        dependencies,
        RuntimeConfiguration {
            config_file: configuration.config_file,
            constants: configuration.constants,
            light_enabled: configuration.light_enabled,
            deep_enabled: configuration.deep_enabled,
            use_motion_sensor: configuration.use_motion_sensor,
            location_prefetch_enabled: configuration.location_prefetch_enabled,
        },
    )?);
    Ok(UnpublishedNativeDeviceIdleOwner {
        runtime,
        published: Arc::new(AtomicBool::new(false)),
    })
}

impl UnpublishedNativeDeviceIdleOwner {
    /// Binder facade to register under `deviceidle` before publishing either LocalService.
    pub fn binder_service(&self) -> NativeDeviceIdleBinderService {
        NativeDeviceIdleBinderService {
            runtime: self.runtime.clone(),
        }
    }

    /// Called immediately after Integration registers the real `deviceidle` Binder. The returned
    /// owner then publishes DeviceIdleInternal and PowerAllowlistInternal, in that AOSP order.
    /// A later LocalServices failure does not undo the earlier Binder publication.
    pub fn mark_binder_published(self) -> NativeDeviceIdleOwner {
        self.published.store(true, Ordering::Release);
        NativeDeviceIdleOwner {
            runtime: self.runtime,
            published: self.published,
        }
    }
}

impl NativeDeviceIdleOwner {
    /// Publishes this same full owner under the original DeviceIdleInternal LocalServices key.
    /// SystemServer preserves the AOSP Binder-before-LocalService onStart order.
    pub fn publish_device_idle_internal(
        &self,
    ) -> Result<(), native_framework::native_local_services::DuplicateService> {
        crate::native_device_idle::local_service::publish_full(self.local_service())
    }

    /// Publishes PowerAllowlistInternal after DeviceIdleInternal, as in API-34 onStart.
    pub fn publish_power_allowlist_internal(
        &self,
    ) -> Result<(), native_framework::native_local_services::DuplicateService> {
        crate::native_device_idle::local_service::publish_power(NativeDeviceIdlePowerAllowlistLocalService {
            runtime: self.runtime.clone(),
            published: self.published.clone(),
        })
    }

    /// API-34 `PHASE_SYSTEM_SERVICES_READY` edge. The host supplies authorities obtained after
    /// AlarmManager.onStart. It publishes the initial arrays before allowing mutations; the
    /// remaining AOSP receiver, observer and sensing setup is still a separate required edge.
    pub fn on_system_services_ready(
        &self, dependencies: NativeDeviceIdlePhase500Dependencies,
    ) -> Result<(), String> {
        self.require_published()?;
        self.runtime.on_system_services_ready(dependencies)
    }

    /// Returns the trusted in-process local-service facade.
    pub fn local_service(&self) -> NativeDeviceIdleLocalService {
        NativeDeviceIdleLocalService {
            runtime: self.runtime.clone(),
            published: self.published.clone(),
        }
    }

    /// Returns the callback facade driven by existing Handler, Alarm, and system events.
    pub fn callbacks(&self) -> NativeDeviceIdleCallbacks {
        NativeDeviceIdleCallbacks {
            runtime: self.runtime.clone(),
            published: self.published.clone(),
        }
    }

    fn require_published(&self) -> Result<(), String> {
        require_published(&self.published)
    }
}

pub(in crate::native_device_idle) struct NativeDeviceIdlePowerAllowlistLocalService {
    runtime: Arc<DeviceIdleRuntime>,
    published: Arc<AtomicBool>,
}

impl NativeDeviceIdlePowerAllowlistLocalService {
    pub(in crate::native_device_idle) fn register(
        &self, listener: &crate::native_device_idle::TempAllowlistListener,
    ) -> Result<(), String> {
        require_published(&self.published)?;
        self.runtime.register_temp_allowlist_change_listener(listener);
        Ok(())
    }

    pub(in crate::native_device_idle) fn unregister(
        &self, listener: &crate::native_device_idle::TempAllowlistListener,
    ) -> Result<(), String> {
        require_published(&self.published)?;
        self.runtime.unregister_temp_allowlist_change_listener(listener);
        Ok(())
    }
}

#[derive(Clone)]
/// API-34 Binder-facing DeviceIdleController operations.
pub struct NativeDeviceIdleBinderService {
    pub(in crate::native_device_idle) runtime: Arc<DeviceIdleRuntime>,
}

impl NativeDeviceIdleBinderService {
    /// Adds installed packages to the persistent user power-save allowlist.
    pub fn add_power_save_allowlist_apps(
        &self,
        caller: BinderCaller,
        package_names: &[String],
    ) -> Result<usize, String> {
        self.require_permission(caller, DEVICE_POWER_PERMISSION)?;
        self.with_cleared_identity(|| self.runtime.add_user_allowlisted_packages(package_names))
    }

    /// Removes a package from the persistent user allowlist.
    pub fn remove_power_save_allowlist_app(
        &self,
        caller: BinderCaller,
        package_name: &str,
    ) -> Result<(), String> {
        self.require_permission(caller, DEVICE_POWER_PERMISSION)?;
        self.with_cleared_identity(|| {
            if self.runtime.remove_user_allowlisted_package(package_name)? {
                return Ok(());
            }
            if self.runtime.is_system_allowlisted_except_idle(package_name) {
                return Err("Cannot remove system allowlisted app".to_owned());
            }
            Ok(())
        })
    }

    /// Adds a package to the resettable except-idle allowlist used by the Binder shell command.
    pub fn add_power_save_allowlist_except_idle(
        &self,
        caller: BinderCaller,
        package_name: &str,
    ) -> Result<bool, String> {
        self.require_permission(caller, DEVICE_POWER_PERMISSION)?;
        self.with_cleared_identity(|| {
            self.runtime
                .add_allowlisted_package_except_idle(package_name)
        })
    }

    /// Removes all resettable except-idle additions made through the Binder shell command.
    pub fn reset_power_save_allowlist_except_idle(
        &self,
        caller: BinderCaller,
    ) -> Result<(), String> {
        self.require_permission(caller, DEVICE_POWER_PERMISSION)?;
        self.with_cleared_identity(|| self.runtime.reset_allowlisted_packages_except_idle())
    }

    /// Tests whether a package is currently present in the except-idle allowlist.
    pub fn is_power_save_allowlisted_except_idle(
        &self,
        caller: BinderCaller,
        package_name: &str,
    ) -> Result<bool, String> {
        self.require_permission(caller, DEVICE_POWER_PERMISSION)?;
        self.with_cleared_identity(|| {
            Ok(self.runtime.is_system_allowlisted_except_idle(package_name))
        })
    }

    /// Temporarily removes a SystemConfig package from the full-idle system allowlist.
    pub fn remove_system_power_allowlist_app(
        &self,
        caller: BinderCaller,
        package_name: &str,
    ) -> Result<bool, String> {
        self.require_permission(caller, DEVICE_POWER_PERMISSION)?;
        self.with_cleared_identity(|| self.runtime.remove_system_allowlisted_package(package_name))
    }

    /// Restores a previously removed SystemConfig full-idle package.
    pub fn restore_system_power_allowlist_app(
        &self,
        caller: BinderCaller,
        package_name: &str,
    ) -> Result<bool, String> {
        self.require_permission(caller, DEVICE_POWER_PERMISSION)?;
        self.with_cleared_identity(|| {
            self.runtime
                .restore_system_allowlisted_package(package_name)
        })
    }

    /// Adds or extends a permission-checked package temporary exemption.
    pub fn add_power_save_temp_allowlist_app(
        &self,
        caller: BinderCaller,
        package_name: String,
        duration_millis: i64,
        requested_user_id: i32,
        reason_code: i32,
        reason: Option<String>,
    ) -> Result<Option<TemporaryAllowlistOutcome>, DeviceIdleError> {
        self.require_permission(caller, CHANGE_DEVICE_IDLE_TEMP_WHITELIST_PERMISSION)?;
        let user_id = self.runtime.handle_incoming_user(
            caller,
            requested_user_id,
            false,
            false,
            "addPowerSaveTempWhitelistApp",
        )?;
        let temp_allowlist_type = self.runtime.temp_allowlist_type(
            reason_code,
            TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED,
        )?;
        if temp_allowlist_type < 0 {
            return Ok(None);
        }
        self.with_cleared_identity(|| {
            self.runtime
                .add_temporary_allowlist(TemporaryAllowlistRequest {
                    calling_uid: caller.uid,
                    package_name: package_name.clone(),
                    duration_millis,
                    temp_allowlist_type,
                    user_id,
                    sync: true,
                    reason_code,
                    reason: reason.clone(),
                })
        })
    }

    /// Temporarily exempts a package for the ordinary shell/API duration.
    pub fn allowlist_app_temporarily(
        &self,
        caller: BinderCaller,
        package_name: String,
        requested_user_id: i32,
        reason_code: i32,
        reason: Option<String>,
    ) -> Result<i64, DeviceIdleError> {
        let duration = self.runtime.temporary_allowlist_duration_millis();
        self.add_power_save_temp_allowlist_app(
            caller,
            package_name,
            duration,
            requested_user_id,
            reason_code,
            reason,
        )?;
        Ok(duration)
    }

    /// Temporarily exempts an MMS package for the configured MMS duration.
    pub fn add_power_save_temp_allowlist_app_for_mms(
        &self,
        caller: BinderCaller,
        package_name: String,
        requested_user_id: i32,
        reason_code: i32,
        reason: Option<String>,
    ) -> Result<i64, DeviceIdleError> {
        let duration = self.runtime.mms_allowlist_duration_millis();
        self.add_power_save_temp_allowlist_app(
            caller,
            package_name,
            duration,
            requested_user_id,
            reason_code,
            reason,
        )?;
        Ok(duration)
    }

    /// Temporarily exempts an SMS package for the configured SMS duration.
    pub fn add_power_save_temp_allowlist_app_for_sms(
        &self,
        caller: BinderCaller,
        package_name: String,
        requested_user_id: i32,
        reason_code: i32,
        reason: Option<String>,
    ) -> Result<i64, DeviceIdleError> {
        let duration = self.runtime.sms_allowlist_duration_millis();
        self.add_power_save_temp_allowlist_app(
            caller,
            package_name,
            duration,
            requested_user_id,
            reason_code,
            reason,
        )?;
        Ok(duration)
    }

    /// Exits device idle after enforcing `DEVICE_POWER`.
    pub fn exit_idle(&self, caller: BinderCaller, reason: String) -> Result<(), String> {
        self.require_permission(caller, DEVICE_POWER_PERMISSION)?;
        self.with_cleared_identity(|| self.runtime.exit_idle(reason.clone(), caller.uid))
    }

    /// Returns complete app-id allowlist arrays.
    pub fn allowlists(&self) -> Result<AllowlistSnapshot, String> {
        Ok(self.runtime.allowlist_snapshot())
    }

    /// Returns current deep/light idle state for Binder diagnostics.
    pub fn idle_snapshot(&self) -> Result<IdleSnapshot, String> {
        Ok(self.runtime.idle_snapshot())
    }

    /// Returns caller-visible SystemConfig allowlisted packages.
    pub fn visible_system_allowlist(
        &self,
        caller: BinderCaller,
        including_idle: bool,
    ) -> Result<Vec<String>, String> {
        self.runtime
            .visible_system_allowlist(caller, including_idle)
    }

    /// Returns the API-34 full system-plus-user package array for the two phase-500 consumers.
    pub fn visible_full_allowlist(
        &self, caller: BinderCaller, including_idle: bool,
    ) -> Result<Vec<String>, String> {
        self.runtime.visible_full_allowlist(caller, including_idle)
    }

    /// Returns caller-visible user allowlisted packages.
    pub fn visible_user_allowlist(&self, caller: BinderCaller) -> Result<Vec<String>, String> {
        self.runtime.visible_user_allowlist(caller)
    }

    /// Tests whether a caller-visible package is permanently exempted.
    pub fn is_power_save_allowlisted(
        &self,
        caller: BinderCaller,
        package_name: &str,
        including_idle: bool,
    ) -> Result<bool, String> {
        self.runtime
            .is_visible_allowlisted(caller, package_name, including_idle)
    }

    fn require_permission(&self, caller: BinderCaller, permission: &str) -> Result<(), String> {
        match self
            .runtime
            .has_permission(caller.uid, caller.pid, permission)?
        {
            true => Ok(()),
            false => Err(format!(
                "uid {} lacks required permission {permission}",
                caller.uid
            )),
        }
    }

    fn with_cleared_identity<T, E: From<String>>(
        &self,
        operation: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let token = self.runtime.clear_calling_identity()?;
        let result = operation();
        let restore = self.runtime.restore_calling_identity(token);
        match (result, restore) {
            (Ok(value), Ok(())) => Ok(value),
            (Err(error), Ok(())) => Err(error),
            (Ok(_), Err(error)) => Err(format!("restore DeviceIdle Binder identity: {error}").into()),
            (Err(_operation), Err(restore)) => Err(restore.into()),
        }
    }
}

#[derive(Clone)]
/// Trusted in-process `DeviceIdleInternal` operations.
pub struct NativeDeviceIdleLocalService {
    runtime: Arc<DeviceIdleRuntime>,
    published: Arc<AtomicBool>,
}

impl NativeDeviceIdleLocalService {
    /// Returns the same separately published arrays observed by NetworkPolicy's LocalService.
    pub fn allowlist_snapshot(&self) -> Result<AllowlistSnapshot, String> {
        self.require_published()?;
        Ok(self.runtime.allowlist_snapshot())
    }

    /// Returns the original immutable-per-rebuild user whitelist array identity.
    pub(in crate::native_device_idle) fn user_app_id_array(&self)
        -> Result<Arc<crate::native_device_idle::published_array::PublishedAppIdArray>, String> {
        self.require_published()?;
        Ok(self.runtime.user_app_id_array())
    }

    /// Returns the original temporary array identity, reused for same-length updates.
    pub(in crate::native_device_idle) fn temporary_app_id_array(&self)
        -> Result<Arc<crate::native_device_idle::published_array::PublishedAppIdArray>, String> {
        self.require_published()?;
        Ok(self.runtime.temporary_app_id_array())
    }

    /// API-34 DeviceIdleInternal.isAppOnWhitelist reads the published permanent full-idle array.
    pub fn is_app_on_whitelist(&self, app_id: i32) -> Result<bool, String> {
        self.require_published()?;
        Ok(self.runtime.is_app_on_whitelist(app_id))
    }

    /// Resolves and adds or extends a package temporary exemption.
    pub fn add_power_save_temp_allowlist_app(
        &self,
        request: TemporaryAllowlistRequest,
    ) -> Result<Option<TemporaryAllowlistOutcome>, DeviceIdleError> {
        self.require_published()?;
        self.runtime.add_temporary_allowlist(request)
    }

    /// Adds or extends a temporary exemption for an already resolved UID.
    pub fn add_power_save_temp_allowlist_app_direct(
        &self,
        request: DirectTemporaryAllowlistRequest,
    ) -> Result<TemporaryAllowlistOutcome, DeviceIdleError> {
        self.require_published()?;
        self.runtime.add_temporary_allowlist_direct(request)
    }

    /// Narrow D02 handoff. Invalid caller/reason/user/sync/tag combinations are rejected rather
    /// than silently broadening DomainVerification's privilege.
    pub fn add_domain_verification_temp_allowlist(
        &self,
        request: TemporaryAllowlistRequest,
    ) -> Result<Option<TemporaryAllowlistOutcome>, DeviceIdleError> {
        self.require_published()?;
        if request.calling_uid != SYSTEM_UID
            || request.user_id != USER_SYSTEM
            || !request.sync
            || !matches!(
                request.reason_code,
                REASON_DOMAIN_VERIFICATION_V1 | REASON_DOMAIN_VERIFICATION_V2
            )
            || request.reason.as_deref() != Some("domain verification agent")
            || request.temp_allowlist_type != TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED
        {
            return Err("invalid DomainVerification DeviceIdle handoff".into());
        }
        self.runtime.add_temporary_allowlist(request)
    }

    /// Explicitly removes a package temporary exemption when present.
    pub fn remove_power_save_temp_allowlist_app(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<bool, DeviceIdleError> {
        self.require_published()?;
        self.runtime
            .remove_temporary_allowlisted_package(package_name, user_id)
    }

    /// Updates JobScheduler maintenance activity.
    pub fn set_jobs_active(&self, active: bool) -> Result<(), String> {
        self.require_published()?;
        self.runtime.set_jobs_active(active)
    }

    /// Updates AlarmManager maintenance activity.
    pub fn set_alarms_active(&self, active: bool) -> Result<(), String> {
        self.require_published()?;
        self.runtime.set_alarms_active(active)
    }

    /// Returns the configured notification temporary-exemption duration.
    pub fn notification_allowlist_duration_millis(&self) -> Result<i64, String> {
        self.require_published()?;
        Ok(self.runtime.notification_allowlist_duration_millis())
    }

    /// Applies AMS push-messaging-over-quota policy to an exemption type.
    pub fn temp_allowlist_type(&self, reason_code: i32, default_type: i32) -> Result<i32, String> {
        self.require_published()?;
        self.runtime.temp_allowlist_type(reason_code, default_type)
    }

    /// Registers one named deep-idle constraint.
    pub fn register_constraint(
        &self,
        id: u64,
        name: String,
        minimum_state: ConstraintMinimumState,
    ) -> Result<(), String> {
        self.require_published()?;
        self.runtime.register_constraint(id, name, minimum_state)
    }

    /// Unregisters a deep-idle constraint and stops its monitoring.
    pub fn unregister_constraint(&self, id: u64) -> Result<(), String> {
        self.require_published()?;
        self.runtime.unregister_constraint(id)
    }

    /// Reports the current active state of a registered constraint.
    pub fn on_constraint_state_changed(&self, id: u64, active: bool) -> Result<(), String> {
        self.require_published()?;
        self.runtime.on_constraint_state_changed(id, active)
    }

    /// Registers a stationary-state listener and schedules its initial report.
    pub fn register_stationary_listener(&self, id: u64) -> Result<(), String> {
        self.require_published()?;
        self.runtime.register_stationary_listener(id)
    }

    /// Unregisters a stationary-state listener.
    pub fn unregister_stationary_listener(&self, id: u64) -> Result<(), String> {
        self.require_published()?;
        self.runtime.unregister_stationary_listener(id)
    }

    fn require_published(&self) -> Result<(), String> {
        require_published(&self.published)
    }
}

#[derive(Clone)]
/// Callback entry points driven by Integration on DeviceIdle's existing Handler.
pub struct NativeDeviceIdleCallbacks {
    runtime: Arc<DeviceIdleRuntime>,
    published: Arc<AtomicBool>,
}

impl NativeDeviceIdleCallbacks {
    /// Dispatches work previously posted through `DeviceIdleHandlerEffects`.
    pub fn dispatch_handler(&self, event: HandlerEvent) -> Result<(), DeviceIdleError> {
        self.require_published()?;
        self.runtime.dispatch_handler(event)
    }

    /// Dispatches an AlarmManager callback for one DeviceIdle alarm identity.
    pub fn dispatch_alarm(&self, kind: AlarmKind) -> Result<(), String> {
        self.require_published()?;
        self.runtime.dispatch_alarm(kind)
    }

    /// Reports display interactivity changes.
    pub fn update_interactivity(&self, screen_on: bool) -> Result<(), String> {
        self.require_published()?;
        self.runtime.update_interactivity(screen_on)
    }

    /// Reports keyguard visibility changes.
    pub fn update_keyguard(&self, showing: bool) -> Result<(), String> {
        self.require_published()?;
        self.runtime.update_keyguard(showing)
    }

    /// Reports battery charging-state changes.
    pub fn update_charging(&self, charging: bool) -> Result<(), String> {
        self.require_published()?;
        self.runtime.update_charging(charging)
    }

    /// Reports default-network connectivity changes.
    pub fn update_connectivity(&self, connected: bool) -> Result<(), String> {
        self.require_published()?;
        self.runtime.update_connectivity(connected)
    }

    /// Non-replacing `ACTION_PACKAGE_REMOVED` edge. The Package owner remains authoritative for
    /// deciding replacement and supplies only the removed package name here.
    pub fn on_package_removed(&self, package_name: &str) -> Result<(), String> {
        self.require_published()?;
        self.runtime
            .remove_user_allowlisted_package(package_name)
            .map(|_| ())
    }

    /// Enables or disables quick-doze mode.
    pub fn update_quick_doze(&self, enabled: bool) -> Result<(), String> {
        self.require_published()?;
        self.runtime.update_quick_doze(enabled)
    }

    /// Reports emergency-call activity, which prevents idle entry.
    pub fn update_emergency_call(&self, active: bool) -> Result<(), String> {
        self.require_published()?;
        self.runtime.update_emergency_call(active)
    }

    /// Reports significant motion.
    pub fn on_motion(&self) -> Result<(), String> {
        self.require_published()?;
        self.runtime.on_motion()
    }

    /// Reports an AnyMotion classification.
    pub fn on_any_motion(&self, result: AnyMotionResult) -> Result<(), String> {
        self.require_published()?;
        self.runtime.on_any_motion(result)
    }

    /// Reports a fused or GPS location fix used during idle sensing.
    pub fn on_location(&self, gps: bool, accuracy_meters: f32) -> Result<(), String> {
        self.require_published()?;
        self.runtime.on_location(gps, accuracy_meters)
    }

    /// Completion edge from the ordered idle-mode broadcast. Integration must call this only
    /// after the corresponding D03 broadcast result callback, preserving AOSP's minimum
    /// maintenance delay before the active operation is released.
    pub fn on_idle_broadcast_complete(&self, mode: IdleMode) -> Result<(), String> {
        self.require_published()?;
        self.runtime.on_idle_broadcast_complete(mode)
    }

    fn require_published(&self) -> Result<(), String> {
        require_published(&self.published)
    }
}

fn require_published(published: &AtomicBool) -> Result<(), String> {
    if published.load(Ordering::Acquire) {
        Ok(())
    } else {
        Err("DeviceIdle owner is not published".to_owned())
    }
}

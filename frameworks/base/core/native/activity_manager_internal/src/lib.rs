// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityManagerInternal.java
// Copyright (C) 2014 The Android Open Source Project

//! Stateless LocalServices facade for the original ActivityManagerInternal authority.
#[cfg(native_framework_libcore)]
use crate::native_local_services;
#[cfg(not(native_framework_libcore))]
use native_local_services_client as native_local_services;
use native_local_services::LocalService;
pub use native_local_services::DuplicateService;
pub use crate::native_notification::NotificationLease;
use std::{ffi::c_void, sync::Arc};
use native_handler_runtime::CallbackFailure;
use binder::SpIBinder;
use crate::native_pending_intent_client::NativePendingIntent;
use crate::native_power_manager_interface::WorkSource;
use crate::native_intent::ComponentName;
pub use crate::native_timeout_record::TimeoutRecord;

/// Original android.app.AnrController interface projected within this platform build.
/// Providers remain their actual owners; this declares no controller or default policy.
pub trait AnrController: Send + Sync {
    /// Original delay query, before stack collection and outside ATMS's global lock.
    fn get_anr_delay_millis(&self, package: &[u16], uid: i32) -> Result<i64, CallbackFailure>;
    /// Original selected controller notification after its positive delay query.
    fn on_anr_delay_started(&self, package: &[u16], uid: i32) -> Result<(), CallbackFailure>;
    /// Original UI-time decision made by the same selected controller.
    fn on_anr_delay_completed(&self, package: &[u16], uid: i32) -> Result<bool, CallbackFailure>;
}

/// Original input-dispatch ANR arguments, retaining the actual ActivityInfo member
/// and parent WPC. These are per-invocation references, never a process registry.
#[derive(Clone)]
pub struct InputDispatchingAnrMetadata {
    /// Original nullable activity short component name.
    pub activity_short_component_name: Option<String>,
    /// Same ActivityInfo.applicationInfo allocation; not bindApplication's object.
    pub application_info: Option<Arc<dyn std::any::Any + Send + Sync>>,
    /// Original nullable parent short component name.
    pub parent_short_component_name: Option<String>,
    /// Same original parent WPC, erased only until its declaring AMS owner reads it.
    pub parent_process: Option<Arc<dyn std::any::Any + Send + Sync>>,
}

/// Original ActivityId carried by ATMS.mH, with the shareable token, not the app token.
#[derive(Clone)]
pub struct ActivityUsageId {
    /// Task's actual id, or INVALID_TASK_ID when the Activity has no Task.
    pub task_id: i32,
    /// Same ActivityRecord.shareableActivityToken retained until the callback returns.
    pub token: SpIBinder,
}

/// Same-platform view of the original WM ActivityServiceConnectionsHolder. The
/// ConnectionRecord values are type-erased only until their allocating AMS consumes them.
pub trait ActivityServiceConnectionsHolder: Send + Sync + 'static {
    /// Binds the same resident holder allocation, rather than a temporary escaping facade.
    fn resident_binding(&self) -> Arc<dyn ActivityServiceConnectionsHolderBinding>;
    /// Identity of this original holder allocation, independent of an outward lifetime lease.
    fn holder_identity(&self) -> *const c_void;
    /// Adds this same ConnectionRecord to the original activity-owned booking set.
    fn add_connection(&self, connection: &Arc<dyn ActivityServiceConnection>);
    /// Removes this same ConnectionRecord, including during a pending disconnect.
    fn remove_connection(&self, connection: &Arc<dyn ActivityServiceConnection>);
    /// Original mVisibleForServiceConnection field; not an inferred Window state.
    fn is_activity_visible(&self) -> bool;
    /// Original nullable ActivityRecord.app getPid, with -1 only for null app.
    fn activity_pid(&self) -> i32;
    /// Copies the same booking set under the Record monitor, then visits it backwards
    /// outside that monitor. Each copied value roots its actual ConnectionRecord.
    fn for_each_connection(&self, visitor: &mut dyn FnMut(
        &Arc<dyn std::any::Any + Send + Sync>) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure>;
}

/// AMS's canonical ConnectionRecord member of the activity's original booking set.
/// WM never interprets its state; this facet only supplies the inward allocation
/// and its actual escaped member roots without a connection-to-holder lease ring.
pub trait ActivityServiceConnection: Send + Sync + 'static {
    /// Returns this exact allocation for the allocating AMS consumer's downcast.
    fn into_any(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync>;
    /// Retains the actual client/WPC, host and attributed client while this holder
    /// escapes. The holder itself already roots its Activity and must not be
    /// included in this lease, or the original booking would form a strong ring.
    fn retain_for_holder(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync>;
}

/// Inward binding to the original Activity-owned booking object. Escaping reads
/// acquire its same ActivityRecord and service roots before invoking the holder.
pub trait ActivityServiceConnectionsHolderBinding: Send + Sync + 'static {
    /// Retains the same holder, ActivityRecord, WMS and ATMS for the actual call.
    fn retain(&self) -> Result<Arc<dyn ActivityServiceConnectionsHolder>, CallbackFailure>;
}

/// Original AppRestrictionController listener; registration has no initial-value callback.
pub trait AppBackgroundRestrictionListener: Send + Sync + 'static {
    /// Receives a later constants change after the original AppStandby updates.
    fn on_auto_restricted_bucket_feature_flag_changed(&self, enabled: bool)
        -> Result<(), CallbackFailure>;
}
/// Original address of this service in the one LocalServices registry.
pub const LOCAL_SERVICE_NAME: &str = "android.app.ActivityManagerInternal";
/// ATMS.mH's original startProcess arguments, borrowed until the synchronous call returns.
pub struct ActivityProcessStart {
    /// Effective activity process name.
    pub process_name: String,
    /// Selected package name.
    pub package_name: String,
    /// Selected per-user UID.
    pub uid: i32,
    /// Selected Package Computer generation.
    pub package_generation: u64,
    /// Whether a prior launch failed with RemoteException.
    pub known_to_be_dead: bool,
    /// Whether this Activity is the top resumed target.
    pub is_top: bool,
    /// Uses the original next-activity hosting types during a pending pause.
    pub next_activity: bool,
    /// Resolved component package.
    pub component_package: String,
    /// Resolved component class.
    pub component_class: String,
}
/// Original LocalService operations admitted by current consumers. No AMS state is copied.
pub struct ActivityManagerInternalTable {
    /// Power Notifier's original global wakefulness callback on the AMS monitor.
    pub on_wakefulness_changed: unsafe fn(*mut c_void, i32) -> Result<(), CallbackFailure>,
    /// Original Notifier screen broadcast with AMS's actual result-to-app delivery.
    pub broadcast_screen_state: unsafe fn(*mut c_void, crate::native_intent::Intent,
        crate::native_broadcast_options::Snapshot, Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>)
        -> Result<(), CallbackFailure>,
    /// Original AMS monitor on this same LocalService owner.
    pub monitor: unsafe fn(*mut c_void) -> Result<(), CallbackFailure>,
    /// Original PID overload, with the caller's same timeout and above-system flag.
    pub input_dispatching_timed_out_pid: unsafe fn(*mut c_void, i32, bool, Arc<TimeoutRecord>)
        -> Result<i64, CallbackFailure>,
    /// Original same-ProcessRecord overload; owner is its actual WPC.mOwner facet.
    pub input_dispatching_timed_out_process: unsafe fn(*mut c_void, Option<&dyn std::any::Any>,
        InputDispatchingAnrMetadata, bool, Arc<TimeoutRecord>) -> Result<bool, CallbackFailure>,
    /// Original responsive PID lookup and same-record dialog dismissal.
    pub input_dispatching_resumed: unsafe fn(*mut c_void, i32) -> Result<(), CallbackFailure>,
    /// LocalService.appNotResponding on the same AMS owner, preserving the original
    /// nullable process-name dereference and same TimeoutRecord allocation.
    pub app_not_responding: unsafe fn(*mut c_void, Option<&str>, i32, Arc<TimeoutRecord>)
        -> Result<(), CallbackFailure>,
    /// AMS LocalService stores this same IUidObserver before registering it with its one
    /// UidObserverController, using the current Binder calling UID and no UID filter.
    pub register_network_policy_uid_observer: unsafe fn(*mut c_void, &SpIBinder, i32, i32, &str) -> binder::Result<()>,
    /// getUidProcessState: original mProcLock and active UID record, not pending-top state.
    pub uid_process_state: unsafe fn(*mut c_void, i32) -> i32,
    /// Same-platform LocalService acknowledgement of the original live UID sequence.
    pub notify_network_policy_rules_updated: unsafe fn(*mut c_void, i32, i64),
    /// Same-platform LocalService update of the original AMS blocked-reasons map.
    pub on_uid_blocked_reasons_changed: unsafe fn(*mut c_void, i32, i32),
    /// getBootTimeTempAllowListDuration: live Constants read without taking the AMS monitor.
    pub boot_time_temp_allowlist_duration: unsafe fn(*mut c_void) -> i64,
    /// Original volatile AMS.mBooting read, including the pre-systemReady false value.
    pub is_booting: unsafe fn(*mut c_void) -> bool,
    /// Original volatile AMS.mBooted read, independent of mBooting.
    pub is_booted: unsafe fn(*mut c_void) -> bool,
    /// Original mSystemReady volatile read, not a booting/phase proxy.
    pub is_system_ready: unsafe fn(*mut c_void) -> bool,
    /// Writes the same original volatile AMS boot flags, without dispatch or extra locking.
    pub set_booting: unsafe fn(*mut c_void, bool),
    /// Writes AMS.mBooted independently of mBooting.
    pub set_booted: unsafe fn(*mut c_void, bool),
    /// Synchronous LocalService.finishBooting with the original producer failure.
    pub finish_booting: unsafe fn(*mut c_void) -> Result<(), CallbackFailure>,
    /// AMS.mInternal.getCurrentUserId reads UserController's live current user, not target user.
    pub current_user_id: unsafe fn(*mut c_void) -> i32,
    /// UserController.isUserRunning(userId, flags), including stopped-key checks for unlock flags.
    pub is_user_running: unsafe fn(*mut c_void, i32, i32) -> binder::Result<bool>,
    /// getInstrumentationSourceUid: reverse active instrumentation under the original mProcLock.
    pub instrumentation_source_uid: unsafe fn(*mut c_void, i32) -> i32,
    /// AMS.getAppStartModeLOSP(... disabledOnly=true), under the original process monitor.
    pub is_app_start_mode_disabled: unsafe fn(*mut c_void, i32, &str) -> binder::Result<bool>,
    /// Alarm's UserController.handleIncomingUser with allowAll=false, ALLOW_NON_FULL, null package.
    pub handle_incoming_user: unsafe fn(*mut c_void, i32, i32, i32) -> binder::Result<i32>,
    /// ATMS ActivityStartController.checkTargetUser's startActivityAsUser reason/identity tuple.
    pub handle_incoming_user_for_activity_start: unsafe fn(*mut c_void, i32, i32, i32) -> binder::Result<i32>,
    /// Original WM/ATM allowAll=false, ALLOW_NON_FULL, null caller-package query.
    pub handle_incoming_user_non_full: unsafe fn(*mut c_void, i32, i32, i32, Option<&str>)
        -> Result<i32, CallbackFailure>,
    /// AppHibernationService's IActivityManager.handleIncomingUser with requireFull=true and
    /// its exact calling-method string, not the Alarm/ActivityStart ALLOW_NON_FULL tuple.
    pub handle_incoming_user_for_app_hibernation: unsafe fn(*mut c_void, i32, i32, i32, &str) -> binder::Result<i32>,
    /// CopyOnWriteArraySet registration on the same AppRestrictionController.
    pub add_app_background_restriction_listener: unsafe fn(*mut c_void,
        Arc<dyn AppBackgroundRestrictionListener>),
    /// Reads the same volatile ConstantsObserver field, including its constructor initial value.
    pub is_bg_auto_restricted_bucket_feature_flag_enabled: unsafe fn(*mut c_void) -> bool,
    /// Original start/finish attribution with the same sender Binder and nullable WorkSource.
    pub note_alarm: unsafe fn(*mut c_void, Option<&SpIBinder>, Option<&WorkSource>, i32,
        Option<&str>, bool) -> Result<(), CallbackFailure>,
    /// UserController.getStartedUserIds in the original ordering.
    pub get_started_user_ids: unsafe fn(*mut c_void) -> Vec<i32>,
    /// Internal active-record query under mProcLock, without Binder pending-top override.
    pub is_uid_active: unsafe fn(*mut c_void, i32) -> bool,
    /// Original AppRestrictionController RestrictionSettings query under mSettingsLock.
    pub restriction_level: unsafe fn(*mut c_void, i32) -> i32,
    /// AMS.LocalService.enforceCallingPermission; reads Binder identity on this thread.
    pub enforce_calling_permission: unsafe fn(*mut c_void, &str, &str) -> binder::Result<()>,
    /// Same-platform AMS close-dialog broadcast after ATMS releases its global lock.
    pub broadcast_close_system_dialogs: unsafe fn(*mut c_void, &str) -> Result<(), CallbackFailure>,
    /// Original LocalService update under the AMS monitor; no caller identity clearing.
    pub update_oom_levels_for_display: unsafe fn(*mut c_void, i32) -> binder::Result<()>,
    /// Original LocalService configuration broadcasts, retaining caller identity and AMS lock.
    pub broadcast_global_configuration_changed: unsafe fn(*mut c_void, i32, bool) -> binder::Result<()>,
    /// Original density-change callback: permission, cleared identity and AMS/ProcessList locks.
    pub kill_all_background_processes_except: unsafe fn(*mut c_void, i32, i32) -> binder::Result<()>,
    /// Same AppErrors immutable bad-process snapshot; null process name is distinct from empty.
    pub is_app_bad: unsafe fn(*mut c_void, Option<&str>, i32) -> bool,
    /// ATMS.mH calls the same AMS LocalService startProcess, never directly under WM lock.
    pub start_activity_process: unsafe fn(*mut c_void, &ActivityProcessStart)
        -> Result<(), CallbackFailure>,
    /// ActivityTaskSupervisor.checkStartAnyActivityPermission's first original check.
    /// The AMS owner applies checkComponentPermission's same-PID, deniedPermissions and UID
    /// ordering for START_ANY_ACTIVITY; a nonnull failure is an owned CallbackFailure.
    pub check_start_any_activity_permission: unsafe fn(*mut c_void, i32, i32)
        -> Result<bool, CallbackFailure>,
    /// TaskSupervisor's display check uses ATMS.checkPermission(INTERNAL_SYSTEM_WINDOW),
    /// which delegates to AMS.checkComponentPermission with owningUid=-1/exported=true.
    pub check_internal_system_window_permission: unsafe fn(*mut c_void, i32, i32)
        -> Result<bool, CallbackFailure>,
    /// Original LocalService applies ActiveServices FGS policy under the same AMS monitor.
    /// The lease's operations execute in its allocating image and retain the same Notification.
    pub apply_foreground_service_notification: unsafe fn(*mut c_void, &NotificationLease,
        Option<&str>, i32, &str, i32) -> Result<ServiceNotificationPolicy, CallbackFailure>,
    /// Original LocalService delegates to UserController under its own started-user state.
    /// A nonnull error preserves the unpaired credential-sharing branch as a failure.
    pub should_confirm_credentials: unsafe fn(*mut c_void, i32) -> Result<bool, CallbackFailure>,
    /// Same-platform original AMI callback, executed synchronously on ATMS's posted mH.
    /// All references remain borrowed for this call; this is not a new C ABI or APP layout.
    pub update_activity_usage_stats: unsafe fn(*mut c_void, &ComponentName, i32, i32,
        &SpIBinder, Option<&ComponentName>, &ActivityUsageId) -> Result<(), CallbackFailure>,
    /// Original LocalService.updateOomAdj on the posted ATMS mH, with the actual reason.
    /// This same-platform Rust call retains the original owner and its unchecked failure.
    pub update_oom_adj: unsafe fn(*mut c_void, i32) -> Result<(), CallbackFailure>,
    /// Same AMS LocalService called from the original WMS overlay Handler.
    pub set_has_overlay_ui: unsafe fn(*mut c_void, i32, bool) -> Result<(), CallbackFailure>,
    /// Original LocalService.trimApplications: full activity-reason trim on the
    /// same AMS monitor, invoked by Supervisor's posted ATMS mH work.
    pub trim_applications: unsafe fn(*mut c_void) -> Result<(), CallbackFailure>,
    /// Same AMS/ActiveServices cleanup after ATMS removes the original task.
    pub clean_up_removed_task_services: unsafe fn(*mut c_void, i32, &ComponentName,
        &crate::native_intent::ParcelledIntent) -> Result<(), CallbackFailure>,
    /// Each borrowed identity is the original WindowProcessController.mOwner.
    pub kill_processes_for_removed_task: unsafe fn(*mut c_void, &[&dyn std::any::Any])
        -> Result<(), CallbackFailure>,
    /// Original UserController profile array, read synchronously under its mLock.
    pub get_current_profile_ids: unsafe fn(*mut c_void) -> Vec<i32>,
    /// Original LocalService.getCurrentUser().isDemo, preserving a nullable
    /// UserInfo and the UserController permission/target-user path.
    pub get_current_user_is_demo: unsafe fn(*mut c_void) -> Result<Option<bool>,CallbackFailure>,
    /// Original LocalService delegates directly to the same AMS AppProfiler.
    pub update_cpu_stats: unsafe fn(*mut c_void),
    /// Same LocalService's immediate pending-top update, before the app transaction.
    pub add_pending_top_uid: unsafe fn(*mut c_void, i32, i32, Option<&SpIBinder>)
        -> Result<(), CallbackFailure>,
    /// ATMS.mH's original disconnectActivityFromServices on the same AMS/proc locks.
    pub disconnect_activity_from_services: unsafe fn(*mut c_void,
        &dyn ActivityServiceConnectionsHolder) -> Result<(), CallbackFailure>,
    /// Original LocalService delegates to its same BatteryStatsService, whose mLock
    /// snapshots clocks and posts to the existing service Handler.
    pub update_foreground_time_if_on_battery: unsafe fn(*mut c_void, &str, i32, i64)
        -> Result<(), CallbackFailure>,
    /// Original ATMS mH callback to the same AMS/BatteryStats activity-usage producer.
    pub update_battery_stats: unsafe fn(*mut c_void, &ComponentName, i32, i32, bool)
        -> Result<(), CallbackFailure>,
    /// Original LocalService.broadcastIntent with no result receiver or options. The
    /// same-platform borrowed Intent and appId list remain live through synchronous enqueue.
    pub broadcast_intent: unsafe fn(*mut c_void, &crate::native_intent::Intent, &[String], i32,
        Option<&[i32]>) -> binder::Result<()>,
    /// Original LocalService keyguard usage event, executed on ATMS.mH using the same AMS owner.
    pub report_cur_keyguard_usage_event: unsafe fn(*mut c_void, bool) -> Result<(), CallbackFailure>,
    /// ATMS.checkPermission(DEVICE_POWER), at the original caller PID/UID before identity clear.
    pub check_device_power_permission: unsafe fn(*mut c_void, i32, i32) -> Result<bool, CallbackFailure>,
}

/// ActivityManagerInternal.ServiceNotificationPolicy wire values in declaration order.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceNotificationPolicy {
    /// Not associated with an active foreground ServiceRecord.
    NotForegroundService = 0,
    /// The associated foreground notification must be displayed now.
    ShowImmediately = 1,
    /// Defer a new display; only update if it was already visible.
    UpdateOnly = 2,
}

/// Retained original LocalService, not another AMS authority or cached projection.
#[derive(Clone)]
pub struct ActivityManagerInternal(Arc<LocalService>);
impl ActivityManagerInternal {
    /// Delivers the original wakefulness, including noninteractive transitions such as Dozing to Asleep.
    pub fn on_wakefulness_changed(&self, wakefulness: i32) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().on_wakefulness_changed)(
            self.0.context(), wakefulness) }
    }

    /// Broadcasts the supplied original screen Intent to registered receivers on the same queue.
    pub fn broadcast_screen_state(&self, intent: crate::native_intent::Intent,
        options: crate::native_broadcast_options::Snapshot,
        complete: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>)
        -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().broadcast_screen_state)(
            self.0.context(), intent, options, complete) }
    }
    /// Broadcasts the original reason using AMS's registered receivers and queue.
    pub fn broadcast_close_system_dialogs(&self, reason: &str) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().broadcast_close_system_dialogs)(
            self.0.context(), reason) }
    }
    /// Original queued ActivityManagerInternal.cleanUpServices.
    pub fn clean_up_removed_task_services(&self, user: i32, component: &ComponentName,
        base: &crate::native_intent::ParcelledIntent) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().clean_up_removed_task_services)(
            self.0.context(), user, component, base) }
    }

    /// Original queued process batch. AMS owns the actual process-state and kill decisions.
    pub fn kill_processes_for_removed_task(&self, processes: &[&dyn std::any::Any])
        -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().kill_processes_for_removed_task)(
            self.0.context(), processes) }
    }
    /// Original LocalService.monitor, without a new thread or a copied AMS lock.
    pub fn monitor(&self) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().monitor)(self.0.context()) }
    }
    /// Original PID timeout entry, retaining its same TimeoutRecord through return.
    pub fn input_dispatching_timed_out_pid(&self, pid: i32, above_system: bool, timeout: Arc<TimeoutRecord>)
        -> Result<i64, CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().input_dispatching_timed_out_pid)(
            self.0.context(), pid, above_system, timeout) }
    }
    /// Original process timeout entry. The caller retains the declaring WPC and
    /// actual owner while this borrowed process facet is used, including failure RETURN.
    pub fn input_dispatching_timed_out_process(&self, owner: Option<&dyn std::any::Any>,
        metadata: InputDispatchingAnrMetadata, above_system: bool, timeout: Arc<TimeoutRecord>)
        -> Result<bool, CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().input_dispatching_timed_out_process)(
            self.0.context(), owner, metadata, above_system, timeout) }
    }
    /// Original matching responsiveness, without an extra Handler/identity boundary.
    pub fn input_dispatching_resumed(&self, pid: i32) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().input_dispatching_resumed)(self.0.context(), pid) }
    }
    /// Original synchronous LocalService call; no new Handler or identity clear.
    pub fn app_not_responding(&self, process_name: Option<&str>, uid: i32,
        timeout: Arc<TimeoutRecord>) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().app_not_responding)(
            self.0.context(), process_name, uid, timeout) }
    }
    /// Original KEYGUARD_SHOWN/HIDDEN global usage events for the live current user/profiles.
    pub fn report_cur_keyguard_usage_event(&self, showing: bool) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().report_cur_keyguard_usage_event)(
            self.0.context(), showing) }
    }
    /// Same AMS checkComponentPermission authority, not Context's calling-only permission.
    pub fn check_device_power_permission(&self, pid: i32, uid: i32)
        -> Result<bool, CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().check_device_power_permission)(
            self.0.context(), pid, uid) }
    }
    /// Original synchronous LocalService.addPendingTopUid; no WM-to-AM Handler hop.
    pub fn add_pending_top_uid(&self, uid: i32, pid: i32, thread: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().add_pending_top_uid)(
            self.0.context(), uid, pid, thread) }
    }
    /// Same constructor-retained AMS LocalService CPU foreground attribution.
    pub fn update_foreground_time_if_on_battery(&self, package: &str, uid: i32,
        cpu_time_diff: i64) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>()
            .update_foreground_time_if_on_battery)(self.0.context(), package, uid, cpu_time_diff) }
    }

    /// PMS BroadcastHelper's original no-result LocalService call; no Binder identity is
    /// supplied by Package, and this retained registration is not looked up again.
    pub fn broadcast_intent(&self, intent: &crate::native_intent::Intent,
        permissions: &[String], user_id: i32, app_id_allow_list: Option<&[i32]>)
        -> binder::Result<()> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().broadcast_intent)(
            self.0.context(), intent, permissions, user_id, app_id_allow_list) }
    }
    /// Original ActivityManagerInternal.updateActivityUsageStats, preserving both Binder
    /// identities and nullable task root. The caller supplies the original Handler dispatch.
    pub fn update_activity_usage_stats(&self, component: &ComponentName, user: i32, event: i32,
        app_token: &SpIBinder, task_root: Option<&ComponentName>, activity_id: &ActivityUsageId)
        -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().update_activity_usage_stats)(
            self.0.context(), component, user, event, app_token, task_root, activity_id) }
    }
    /// Original ActivityManagerInternal.updateOomAdj; does not clear the caller's identity.
    pub fn update_oom_adj(&self, reason: i32) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().update_oom_adj)(
            self.0.context(), reason) }
    }
    /// Original LocalService.setHasOverlayUi, preserving its same target record.
    pub fn set_has_overlay_ui(&self, pid: i32, shown: bool) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().set_has_overlay_ui)(
            self.0.context(), pid, shown) }
    }
    /// Original activity-idle callback, not VM GC or a new process-cleanup owner.
    pub fn trim_applications(&self) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().trim_applications)(self.0.context()) }
    }
    /// Original LocalService.getCurrentProfileIds; preserves query and append order.
    pub fn get_current_profile_ids(&self) -> Vec<i32> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().get_current_profile_ids)(
            self.0.context()) }
    }
    /// Original updateCpuStats has no extra AMS monitor or identity clearing.
    pub fn update_cpu_stats(&self) {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().update_cpu_stats)(self.0.context()) }
    }

    /// Original synchronous WM holder removal; its allocating owner remains retained.
    pub fn disconnect_activity_from_services(&self, holder: &dyn ActivityServiceConnectionsHolder)
        -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().disconnect_activity_from_services)(
            self.0.context(), holder) }
    }
    /// Original ActivityManagerInternal.updateBatteryStats, invoked on ATMS.mH.
    pub fn update_battery_stats(&self, activity: &ComponentName, uid: i32,
        user_id: i32, resumed: bool) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().update_battery_stats)(
            self.0.context(), activity, uid, user_id, resumed) }
    }
    /// Borrows the exact LocalServices registration retained by this original mInternal field.
    /// Only the publishing AMS owner may verify and interpret its context and table; consumers
    /// must not cast either opaque pointer or perform a second registry lookup.
    pub fn original_local_service(&self) -> &LocalService { &self.0 }

    /// Original ActivityStartInterceptor work-profile credential query, using the one AMS
    /// UserController and retaining the caller's global-lock/identity position.
    pub fn should_confirm_credentials(&self, user_id: i32)
        -> Result<bool, CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().should_confirm_credentials)(
            self.0.context(), user_id) }
    }
    /// ATMS's static checkPermission(START_ANY_ACTIVITY,pid,uid), through the one AMS
    /// PermissionAuthority rather than ContextImpl's differently attributed check.
    pub fn check_start_any_activity_permission(&self, pid: i32, uid: i32)
        -> Result<bool, CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().check_start_any_activity_permission)(
            self.0.context(), pid, uid) }
    }
    /// SafeActivityOptions' display check, on the same retained AMS permission authority.
    pub fn check_internal_system_window_permission(&self, pid: i32, uid: i32)
        -> Result<bool, CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().check_internal_system_window_permission)(
            self.0.context(), pid, uid) }
    }
    /// NMS's same-process LocalService callback; `notification` remains the original object.
    pub fn apply_foreground_service_notification(&self,
        notification: &NotificationLease, tag: Option<&str>, id: i32,
        package: &str, user_id: i32)
        -> Result<ServiceNotificationPolicy, CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().apply_foreground_service_notification)(
            self.0.context(), notification, tag, id, package, user_id) }
    }
    /// Dispatches the original synchronous AMI startProcess callback on ATMS.mH's thread.
    /// A nonnull return retains the producer's failure, not a reconstructed status string.
    pub fn start_activity_process(&self, request: &ActivityProcessStart)
        -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().start_activity_process)(self.0.context(), request) }
    }

    /// Registers NPMS's retained original IUidObserver on the same AMS LocalService path.
    /// This method does not clear Binder identity or construct a second observer endpoint.
    pub fn register_network_policy_uid_observer(&self, observer: &SpIBinder,
        which: i32, cutpoint: i32, calling_package: &str) -> binder::Result<()> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().register_network_policy_uid_observer)(
            self.0.context(), observer, which, cutpoint, calling_package) }
    }

    /// Reads AMS AppErrors without acquiring the AMS process or crash-handling monitor.
    pub fn is_app_bad(&self, process_name: Option<&str>, uid: i32) -> bool {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().is_app_bad)(self.0.context(), process_name, uid) }
    }

    /// Calls the same AMS LocalService; the original ATMS Handler determines scheduling.
    pub fn kill_all_background_processes_except(&self, min_target_sdk: i32,
        max_proc_state: i32) -> binder::Result<()> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().kill_all_background_processes_except)(
            self.0.context(), min_target_sdk, max_proc_state) }
    }
    /// Sends the original configuration/conditional locale and split broadcasts through AMS.
    pub fn broadcast_global_configuration_changed(&self, changes: i32, init_locale: bool)
        -> binder::Result<()> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().broadcast_global_configuration_changed)(
            self.0.context(), changes, init_locale) }
    }
    /// Updates ProcessList thresholds through the original AMS LocalService.
    pub fn update_oom_levels_for_display(&self, display_id: i32) -> binder::Result<()> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().update_oom_levels_for_display)(
            self.0.context(), display_id) }
    }
    /// Original AMS authority checks the current Binder caller before ATMS takes mGlobalLock.
    pub fn enforce_calling_permission(&self, permission: &str, function: &str)
        -> binder::Result<()> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().enforce_calling_permission)(
            self.0.context(), permission, function) }
    }
    /// Returns the same UserController started-user projection at this call site.
    pub fn get_started_user_ids(&self) -> Vec<i32> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().get_started_user_ids)(self.0.context()) }
    }
    /// Records the original alarm start, including direct listeners with no PendingIntent.
    pub fn note_alarm_start(&self, operation: Option<&NativePendingIntent>,
        work_source: Option<&WorkSource>, source_uid: i32, tag: Option<&str>)
        -> Result<(), CallbackFailure> {
        self.note_alarm(operation, work_source, source_uid, tag, true)
    }
    /// Records completion using the same source attribution and original statistics owner.
    pub fn note_alarm_finish(&self, operation: Option<&NativePendingIntent>,
        work_source: Option<&WorkSource>, source_uid: i32, tag: Option<&str>)
        -> Result<(), CallbackFailure> {
        self.note_alarm(operation, work_source, source_uid, tag, false)
    }
    fn note_alarm(&self, operation: Option<&NativePendingIntent>,
        work_source: Option<&WorkSource>, source_uid: i32, tag: Option<&str>, start: bool)
        -> Result<(), CallbackFailure> {
        let sender = operation.map(NativePendingIntent::as_binder);
        unsafe { (self.0.table::<ActivityManagerInternalTable>().note_alarm)(
            self.0.context(), sender.as_ref(), work_source, source_uid, tag, start) }
    }
    /// Registers and strongly retains the same listener without replaying an initial flag.
    pub fn add_app_background_restriction_listener(&self,
        listener: Arc<dyn AppBackgroundRestrictionListener>) {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().add_app_background_restriction_listener)(
            self.0.context(), listener) }
    }
    /// Original direct ConstantsObserver read; this does not start config observation.
    pub fn is_bg_auto_restricted_bucket_feature_flag_enabled(&self) -> bool {
        unsafe { (self.0.table::<ActivityManagerInternalTable>()
            .is_bg_auto_restricted_bucket_feature_flag_enabled)(self.0.context()) }
    }
    /// Queries live AMS UserController state at this call site; no Storage/user-state copy.
    pub fn is_user_running(&self, user_id: i32, flags: i32) -> binder::Result<bool> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().is_user_running)(
            self.0.context(), user_id, flags) }
    }

    /// The same UserController current-user field observed by DisplayPolicy and Task ctor.
    pub fn current_user_id(&self) -> i32 {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().current_user_id)(self.0.context()) }
    }
    /// Nullable SAME current UserInfo projection; consumers perform the original
    /// dereference instead of treating a missing user as non-demo.
    pub fn current_user_is_demo(&self) -> Result<Option<bool>,CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().get_current_user_is_demo)(self.0.context()) }
    }

    /// Applies the original AMS instant-app start rejection against live UID and Package state.
    pub fn is_app_start_mode_disabled(&self, uid: i32, package: &str) -> binder::Result<bool> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().is_app_start_mode_disabled)(
            self.0.context(), uid, package) }
    }
    /// Preserves the supplied Binder PID/UID and the Alarm caller's null package.
    pub fn handle_incoming_user(&self, pid: i32, uid: i32, requested: i32)
        -> binder::Result<i32> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().handle_incoming_user)(
            self.0.context(), pid, uid, requested) }
    }
    /// Resolves the target user at ATMS's original ActivityStartController preflight point.
    /// Unlike the Alarm caller above, AMS retains the `startActivityAsUser` reason in errors.
    pub fn handle_incoming_user_for_activity_start(&self, pid: i32, uid: i32, requested: i32)
        -> binder::Result<i32> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().handle_incoming_user_for_activity_start)(
            self.0.context(), pid, uid, requested) }
    }
    /// Original WM/ATM user validation on the constructor-retained AM LocalService.
    pub fn handle_incoming_user_non_full(&self, pid: i32, uid: i32, requested: i32,
        name: Option<&str>)
        -> Result<i32, CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().handle_incoming_user_non_full)(
            self.0.context(), pid, uid, requested, name) }
    }
    /// Resolves AppHibernation's caller/user tuple on the same AMS UserController authority.
    pub fn handle_incoming_user_for_app_hibernation(&self, pid: i32, uid: i32, requested: i32,
        method: &str) -> binder::Result<i32> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().handle_incoming_user_for_app_hibernation)(
            self.0.context(), pid, uid, requested, method) }
    }
    /// Original nullable lookup, without a readiness or Binder query.
    pub fn get() -> Option<Self> { LocalService::get(LOCAL_SERVICE_NAME).map(|value| Self(Arc::new(value))) }
    /// Original internal UID state; nonexistent records return PROCESS_STATE_NONEXISTENT.
    pub fn uid_process_state(&self, uid: i32) -> i32 {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().uid_process_state)(self.0.context(), uid) }
    }
    /// Acknowledges completed NPMS rules on the same live UidRecord.
    pub fn notify_network_policy_rules_updated(&self, uid: i32, sequence: i64) {
        unsafe { (self.0.table::<ActivityManagerInternalTable>()
            .notify_network_policy_rules_updated)(self.0.context(), uid, sequence); }
    }
    /// Changes the original AMS blocked-reasons table without clearing Binder identity.
    pub fn on_uid_blocked_reasons_changed(&self, uid: i32, reasons: i32) {
        unsafe { (self.0.table::<ActivityManagerInternalTable>()
            .on_uid_blocked_reasons_changed)(self.0.context(), uid, reasons); }
    }
    /// Original LocalService query, distinct from IActivityManager.isUidActive.
    pub fn is_uid_active(&self, uid: i32) -> bool {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().is_uid_active)(self.0.context(), uid) }
    }
    /// Reads the same controller's currently established restriction levels.
    pub fn restriction_level(&self, uid: i32) -> i32 {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().restriction_level)(self.0.context(), uid) }
    }
    /// Live signed Constants value; do not clamp it or create a per-consumer default.
    pub fn boot_time_temp_allowlist_duration(&self) -> i64 {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().boot_time_temp_allowlist_duration)(self.0.context()) }
    }
    /// Reads the same AMS.mBooting field that systemReady and ensureBootCompleted write.
    pub fn is_booting(&self) -> bool {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().is_booting)(self.0.context()) }
    }
    /// Original LocalService.isSystemReady on the same AMS field.
    pub fn is_system_ready(&self) -> bool {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().is_system_ready)(self.0.context()) }
    }
    /// Reads the same AMS.mBooted field, not a derived processes-ready bit.
    pub fn is_booted(&self) -> bool {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().is_booted)(self.0.context()) }
    }
    /// Original LocalService volatile field write; the caller retains its original lock.
    pub fn set_booting(&self, value: bool) {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().set_booting)(self.0.context(), value) }
    }
    /// Original LocalService volatile field write, not a computed readiness value.
    pub fn set_booted(&self, value: bool) {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().set_booted)(self.0.context(), value) }
    }
    /// Calls the same AMS synchronously on the caller's thread, preserving its failure lease.
    pub fn finish_booting(&self) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().finish_booting)(self.0.context()) }
    }
    /// Original signed source UID, including INVALID_UID=-1 when no active target matches.
    pub fn instrumentation_source_uid(&self, uid: i32) -> i32 {
        unsafe { (self.0.table::<ActivityManagerInternalTable>().instrumentation_source_uid)(self.0.context(), uid) }
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 modern broadcast queue on ActivityManager's existing authority lock and Handler.
//!
//! The default API-34 product uses `BroadcastQueueModernImpl`: every target process owns a queue,
//! dispatch parallelism is bounded globally, only one cold process start is pending, and ordered
//! or prioritized receivers are unblocked by the `BroadcastRecord` beyond-count. This module keeps
//! those ownership rules without adding a thread. Package resolution, User routing, permissions,
//! AppOps and the AOSP `BroadcastSkipPolicy` decision remain injected owner boundaries; no Binder
//! callback is made while the AMS state lock is held.

#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::background_start::{BackgroundStartPrivilegeEntity, BackgroundStartPrivileges};
use super::process::{
    BroadcastBootStartState, HostingRecord, HostingType, ProcessDeathPhase, ProcessDeathResult, ProcessKey,
    ProcessLifecycleHooks, ProcessLifecyclePostAction, ProcessListAuthority,
    ProcessListBroadcastResultReceipt,
    ProcessRecordReportReference,
    ProcessServiceReference,
    ProcessRecordCreationInfo, ProcessSnapshot, ProcessStartDisposition, ProcessStartSpec,
    PROCESS_STATE_TOP, PROCESS_STATE_RECEIVER,
};
use super::state::{ActivityManagerState, SharedActivityManagerState};
use super::user_controller::IncomingUserMode;
use binder::SpIBinder;
use native_framework::native_handler_runtime::{
    uptime_millis, CallbackFailure, Handler, MessageOptions, ObjectToken, TypedEventDispatcher,
    TypedHandler,
};
use super::uid_observer::{UidObserverCallbacks, UidObserverConfig, UidObserverController,
    UidObserverHandle, UidObserverCallbackFailure, UID_OBSERVER_PROCSTATE};
#[cfg(target_os = "android")]
use native_framework::native_content_runtime::ContentObserverServiceEndpoint;
#[cfg(target_os = "android")]
use native_framework::native_content_settings_client::NativeBroadcastSettingsClient;
#[cfg(target_os = "android")]
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_intent::{ComponentName, Intent, IntentFilter, IntentFilterKey};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub const FLAG_RECEIVER_REGISTERED_ONLY: u32 = 0x4000_0000;
pub const FLAG_RECEIVER_REPLACE_PENDING: u32 = 0x2000_0000;
pub const FLAG_RECEIVER_FOREGROUND: u32 = 0x1000_0000;
pub const FLAG_RECEIVER_NO_ABORT: u32 = 0x0800_0000;
pub const FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT: u32 = 0x0400_0000;
pub const FLAG_RECEIVER_INCLUDE_BACKGROUND: u32 = 0x0100_0000;
pub const FLAG_RECEIVER_EXCLUDE_BACKGROUND: u32 = 0x0080_0000;
pub const FLAG_RECEIVER_FROM_SHELL: u32 = 0x0040_0000;
pub const FLAG_RECEIVER_BOOT_UPGRADE: u32 = 0x0200_0000;
pub const FLAG_RECEIVER_VISIBLE_TO_INSTANT_APPS: u32 = 0x0020_0000;
pub const FLAG_RECEIVER_OFFLOAD: u32 = 0x8000_0000;

pub const RECEIVER_VISIBLE_TO_INSTANT_APPS: u32 = 0x1;
pub const RECEIVER_EXPORTED: u32 = 0x2;
pub const RECEIVER_NOT_EXPORTED: u32 = 0x4;

pub const RECEIVER_FLAG_SYSTEM_USER_ONLY: u32 = 0x2000_0000;
pub const RECEIVER_FLAG_SINGLE_USER: u32 = 0x4000_0000;

pub const USER_ALL: i32 = -1;
pub const SYSTEM_UID: u32 = 1000;
pub const ROOT_UID: u32 = 0;
const SHELL_UID: u32 = 2_000;

pub const TEMPORARY_ALLOWLIST_TYPE_NONE: i32 = -1;
const TEMPORARY_ALLOWLIST_REASON_UNKNOWN: i32 = 0;

const ACTION_SHUTDOWN: &str = "android.intent.action.ACTION_SHUTDOWN";
const DISALLOW_DEBUGGING_FEATURES: &str = "no_debugging_features";

// Scope-authorized diagnostic exclusions only, not a Package/component registry or a query.
// Keep exact package/class/action pairs. CalendarProvider's real PRE_BOOT upgrade and
// LatinIME remain selected; Calendar UI BOOT/reminder work is a separate diagnostic group.
// QSB's restored advanced Launcher widget is limited to its two original unlock broadcasts.
// GCE's BOOT configuration and VIRTUAL_DEVICE_BOOT_* host events remain unfinished.
// RKP/enterprise configuration and the three exact APP WorkManager restorations are unfinished.
// ExtServices/other WorkManager paths and unknown data/security consumers remain selected.
fn defer_core_diagnostic_lifecycle_receiver(package: &str, class: &str, action: Option<&str>) -> bool {
    const BOOT: &str = "android.intent.action.BOOT_COMPLETED";
    const LOCKED: &str = "android.intent.action.LOCKED_BOOT_COMPLETED";
    const MOUNTED: &str = "android.intent.action.MEDIA_MOUNTED";
    const PRE_BOOT: &str = "android.intent.action.PRE_BOOT_COMPLETED";
    matches!((package, class, action),
        ("com.android.ons", "com.android.ons.ONSAutoBoot", Some(LOCKED))
        | ("com.android.documentsui", "com.android.documentsui.PreBootReceiver", Some(PRE_BOOT))
        | ("com.android.providers.contacts", "com.android.providers.contacts.ContactsUpgradeReceiver", Some(PRE_BOOT))
        | ("com.android.providers.media.module", "com.android.providers.media.MediaUpgradeReceiver", Some(PRE_BOOT))
        | ("com.android.managedprovisioning", "com.android.managedprovisioning.ota.PreBootListener", Some(PRE_BOOT))
        | ("android", "com.android.server.BootReceiver", Some(BOOT))
        | ("com.android.google.gce.gceservice", "com.android.google.gce.gceservice.GceBroadcastReceiver", Some(BOOT))
        | ("com.android.rkpdapp", "com.android.rkpdapp.BootReceiver", Some(BOOT))
        | ("com.android.managedprovisioning", "com.android.managedprovisioning.BootReminder", Some(BOOT))
        | ("com.android.statementservice", "androidx.work.impl.background.systemalarm.RescheduleReceiver", Some(BOOT))
        | ("com.android.rkpdapp", "androidx.work.impl.background.systemalarm.RescheduleReceiver", Some(BOOT))
        | ("com.android.devicelockcontroller", "androidx.work.impl.background.systemalarm.RescheduleReceiver", Some(BOOT))
        | ("com.android.permissioncontroller", "com.android.permissioncontroller.permission.service.PermissionStorageTimeChangeReceiver", Some(BOOT))
        | ("com.android.devicelockcontroller", "com.android.devicelockcontroller.receivers.LockedBootCompletedReceiver", Some(LOCKED))
        | ("com.android.devicelockcontroller", "com.android.devicelockcontroller.receivers.CheckInBootCompletedReceiver", Some(BOOT))
        | ("com.android.devicelockcontroller", "com.android.devicelockcontroller.receivers.LockTaskBootCompletedReceiver", Some(BOOT))
        | ("com.android.calendar", "com.android.calendar.alerts.AlertReceiver", Some(BOOT))
        | ("com.android.calendar", "com.android.calendar.UpgradeReceiver", Some(BOOT))
        | ("com.android.providers.calendar", "com.android.providers.calendar.CalendarReceiver", Some(BOOT))
        | ("com.android.quicksearchbox", "com.android.quicksearchbox.SearchWidgetProvider",
            Some("android.appwidget.action.APPWIDGET_ENABLED" | "android.appwidget.action.APPWIDGET_UPDATE"))
        | ("com.android.camera2", "com.android.camera.SetActivitiesCameraReceiver", Some(BOOT))
        | ("com.android.gallery3d", "com.android.camera.DisableCameraReceiver", Some(BOOT))
        | ("com.android.contacts", "com.android.contacts.interactions.OnBootOrUpgradeReceiver", Some(BOOT))
        | ("com.android.deskclock", "com.android.deskclock.AlarmInitReceiver", Some(BOOT | LOCKED))
        | ("com.android.dynsystem", "com.android.dynsystem.BootCompletedReceiver", Some(BOOT))
        | ("android.ext.services", "android.ext.services.common.BootCompletedReceiver", Some(BOOT))
        | ("com.android.healthconnect.controller", "com.android.healthconnect.controller.safetycenter.SafetySourceBroadcastReceiver", Some(BOOT))
        | ("com.android.imsserviceentitlement", "com.android.imsserviceentitlement.fcm.FcmRegistrationReceiver", Some(BOOT))
        | ("com.android.intentresolver", "com.android.intentresolver.ChooserActivityReEnabler", Some(BOOT))
        | ("com.android.providers.media.module", "com.android.providers.media.MediaReceiver", Some(BOOT | MOUNTED))
        | ("com.android.providers.downloads", "com.android.providers.downloads.DownloadReceiver", Some(BOOT | MOUNTED))
        | ("com.android.mtp", "com.android.mtp.MtpReceiver", Some(BOOT))
        | ("com.android.nfc", "com.android.nfc.NfcBootCompletedReceiver", Some(BOOT))
        | ("com.android.ondevicepersonalization.services", "com.android.ondevicepersonalization.services.OnDevicePersonalizationBroadcastReceiver", Some(BOOT))
        | ("com.android.packageinstaller", "com.android.packageinstaller.TemporaryFileManager", Some(BOOT))
        | ("com.android.permissioncontroller", "com.android.permissioncontroller.permission.service.LocationAccessCheck$SetupPeriodicBackgroundLocationAccessCheck", Some(BOOT))
        | ("com.android.permissioncontroller", "com.android.permissioncontroller.privacysources.SetupPeriodicNotificationListenerCheck", Some(BOOT))
        | ("com.android.permissioncontroller", "com.android.permissioncontroller.hibernation.HibernationBroadcastReceiver", Some(BOOT))
        | ("com.android.permissioncontroller", "com.android.permissioncontroller.privacysources.SafetyCenterReceiver", Some(BOOT))
        | ("com.android.permissioncontroller", "com.android.permissioncontroller.safetycenter.service.SafetyCenterBackgroundRefreshJobService$SetupSafetyCenterBackgroundRefreshReceiver", Some(BOOT))
        | ("com.android.permissioncontroller", "com.android.permissioncontroller.permission.service.v34.SafetyLabelChangesJobService$Receiver", Some(BOOT))
        | ("com.android.permissioncontroller", "com.android.permissioncontroller.privacysources.AccessibilityOnBootReceiver", Some(BOOT))
        | ("com.android.settings", "com.android.settings.fuelgauge.batteryusage.BootBroadcastReceiver", Some(BOOT))
        | ("com.android.settings", "com.android.settings.fuelgauge.BatterySettingsMigrateChecker", Some(BOOT))
        | ("com.android.settings", "com.android.settings.fuelgauge.batterytip.AnomalyConfigReceiver", Some(BOOT))
        | ("com.android.settings", "com.android.settings.sim.receivers.SimCompleteBootReceiver", Some(BOOT))
        | ("com.android.settings", "com.android.settings.safetycenter.SafetySourceBroadcastReceiver", Some(BOOT))
        | ("com.android.shell", "com.android.shell.HeapDumpReceiver", Some(BOOT))
        | ("com.android.statementservice", "com.android.statementservice.domain.BootCompletedReceiver", Some(BOOT))
        | ("com.android.stk", "com.android.stk.BootCompletedReceiver", Some(BOOT))
        | ("com.android.storagemanager", "com.android.storagemanager.automatic.AutomaticStorageBroadcastReceiver", Some(BOOT))
        | ("com.android.phone", "com.android.phone.vvm.VvmSimStateTracker", Some(BOOT))
        | ("com.android.traceur", "com.android.traceur.Receiver", Some(BOOT))
        | ("com.android.messaging", "com.android.messaging.receiver.BootAndPackageReplacedReceiver", Some(BOOT))
        | ("com.android.dialer", "com.android.dialer.app.calllog.CallLogReceiver", Some(BOOT))
        | ("com.android.dialer", "com.android.voicemail.VoicemailPowerCycleReceiver", Some(BOOT))
        | ("com.android.cellbroadcastreceiver.module", "com.android.cellbroadcastreceiver.CellBroadcastReceiver", Some(BOOT))
    )
}

const MAX_RECEIVERS_ALLOWED_PER_APP: usize = 1_000;
const FIRST_APPLICATION_UID: u32 = 10_000;
const PER_USER_RANGE: u32 = 100_000;
#[path = "broadcast_constants.rs"]
mod constants;
use constants::{BroadcastConstants, BroadcastConstantsState};

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BroadcastCaller {
    pub pid: i32,
    pub uid: u32,
    /// Live caller process when the Binder transaction originates in an app process. AOSP passes
    /// a null `callerApp` for retained-identity sends such as PendingIntent because the creator
    /// process is allowed to be dead; do not synthesize a ProcessRecord for that path.
    pub process: Option<ProcessKey>,
    /// Original callerPackage, including null for UserController's internal AMS sends.
    pub package_name: Option<String>,
    pub feature_id: Option<String>,
    pub instant_app: bool,
    pub instrumented: bool,
    pub system: bool,
}

/// Exact sender fields stored in Android 14's `BroadcastRecord` for delivery policy.
///
/// Initial sticky delivery deliberately has `pid/uid = -1` and a null package/feature while the
/// original sticky sender UID is retained separately for only the dynamic-receiver exported
/// check. This prevents a retained sender from gaining association, IntentFirewall, permission,
/// or AppOps identity during re-delivery.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BroadcastPolicyContext {
    pub calling_pid: i32,
    pub calling_uid: i32,
    pub calling_package: Option<String>,
    pub calling_feature_id: Option<String>,
    pub original_sticky_calling_uid: Option<u32>,
    pub initial_sticky: bool,
}

/// Package's immutable receiver-query receipt.  Only a selected process start resolves its
/// executable, GIDs and ISA; manifest matching and skip policy do not require an APP image.
pub trait BroadcastReceiverLaunchSource: fmt::Debug + Send + Sync + 'static {
    fn process_start_spec(&self) -> Result<ProcessStartSpec, String>;
}

#[derive(Clone, Debug)]
pub struct ResolvedBroadcastReceiver {
    pub component: ComponentName,
    /// Nonzero Package generation which supplied this resolved receiver and process projection.
    pub package_generation: u64,
    pub process: ProcessRecordCreationInfo,
    /// Retains the query-time ApplicationInfo and Package snapshot through hold/retry.
    pub launch: Arc<dyn BroadcastReceiverLaunchSource>,
    pub permission: Option<String>,
    pub exported: bool,
    pub visible_to_instant_app: bool,
    pub instant_app: bool,
    pub priority: i32,
    pub persistent: bool,
    pub receiver_flags: u32,
    /// Package-wide `ApplicationInfo.attributionTags` used for manifest receiver AppOps notes.
    pub attribution_tags: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BroadcastOptions {
    /// Original response-event identifier from the sending BroadcastOptions owner.
    pub id_for_response_event: i64,
    pub defer_until_active: bool,
    pub urgent: bool,
    /// API-34 `BroadcastOptions.isAlarmBroadcast()`. BroadcastRecord retains this source fact and
    /// treats it as urgent; AlarmManager remains the only authority allowed to set it.
    pub alarm_broadcast: bool,
    /// API-34 `BroadcastOptions.isInteractive()`. BroadcastRecord retains this source fact and
    /// treats it as urgent; the sending owner remains responsible for its provenance.
    pub interactive: bool,
    pub temporary_allowlist_duration_millis: i64,
    pub temporary_allowlist_type: i32,
    pub temporary_allowlist_reason_code: i32,
    pub temporary_allowlist_reason: Option<String>,
    /// Original ComponentOptions value retained in BroadcastRecord options; direct Context
    /// sends still have BackgroundStartPrivileges.NONE, independently of this nullable field.
    pub background_activity_launch_allowed: Option<bool>,
    pub background_activity_launch_allowed_by_permission: bool,
    pub minimum_target_sdk: i32,
    pub maximum_target_sdk: i32,
    /// `(changeId, requiredEnabledState)` from `BroadcastOptions.setRequireCompatChange`.
    pub required_compat_change: Option<(u64, bool)>,
    pub delivery_group_policy: BroadcastDeliveryGroupPolicy,
    pub delivery_group_extras_merger: Option<native_framework::native_bundle_merger::BundleMerger>,
    /// The original separate nullable fragments; partial keys retain their transported values.
    pub delivery_group_matching_namespace: Option<String>,
    pub delivery_group_matching_key: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BroadcastDeliveryGroupPolicy {
    All,
    MostRecent,
    Merged,
}

impl Default for BroadcastOptions {
    fn default() -> Self {
        Self {
            defer_until_active: false,
            id_for_response_event: 0,
            urgent: false,
            alarm_broadcast: false,
            interactive: false,
            temporary_allowlist_duration_millis: 0,
            temporary_allowlist_type: TEMPORARY_ALLOWLIST_TYPE_NONE,
            temporary_allowlist_reason_code: TEMPORARY_ALLOWLIST_REASON_UNKNOWN,
            temporary_allowlist_reason: None,
            background_activity_launch_allowed: None,
            background_activity_launch_allowed_by_permission: false,
            minimum_target_sdk: 0,
            maximum_target_sdk: i32::MAX,
            required_compat_change: None,
            delivery_group_policy: BroadcastDeliveryGroupPolicy::All,
            delivery_group_extras_merger: None,
            delivery_group_matching_namespace: None,
            delivery_group_matching_key: None,
        }
    }
}

impl From<native_framework::native_broadcast_options::Snapshot> for BroadcastOptions {
    fn from(value: native_framework::native_broadcast_options::Snapshot) -> Self {
        Self {
            id_for_response_event: value.id_for_response_event,
            delivery_group_policy: match value.delivery_group_policy {
                1 => BroadcastDeliveryGroupPolicy::MostRecent,
                2 => BroadcastDeliveryGroupPolicy::Merged,
                _ => BroadcastDeliveryGroupPolicy::All,
            },
            delivery_group_extras_merger: value.delivery_group_extras_merger,
            delivery_group_matching_namespace: value.delivery_group_matching_namespace,
            delivery_group_matching_key: value.delivery_group_matching_key,
            defer_until_active: value.deferral_policy == 2,
            minimum_target_sdk: value.minimum_target_sdk,
            maximum_target_sdk: value.maximum_target_sdk,
            temporary_allowlist_duration_millis: value.temporary_allowlist_duration_millis,
            temporary_allowlist_type: value.temporary_allowlist_type,
            temporary_allowlist_reason_code: value.temporary_allowlist_reason_code,
            temporary_allowlist_reason: value.temporary_allowlist_reason,
            alarm_broadcast: value.alarm_broadcast,
            background_activity_launch_allowed: value.background_activity_launch_allowed,
            background_activity_launch_allowed_by_permission:
                value.background_activity_launch_allowed_by_permission,
            ..Self::default()
        }
    }
}

impl BroadcastOptions {
    /// Project a fresh original makeBasic/setTemporaryAppAllowlist/toBundle object. The shared
    /// Framework owner alone normalizes the complete tuple; AMS does not copy setter policy.
    pub fn temporary_app_allowlist(duration: i64, kind: i32, reason_code: i32,
        reason: Option<&str>) -> Self
    {
        let mut options = native_framework::native_broadcast_options::BroadcastOptions::make_basic();
        options.set_temporary_app_allowlist(duration, kind, reason_code, reason);
        let value = options.snapshot().expect("makeBasic uses DELIVERY_GROUP_POLICY_ALL");
        Self {
            id_for_response_event: value.id_for_response_event,
            temporary_allowlist_duration_millis: value.temporary_allowlist_duration_millis,
            temporary_allowlist_type: value.temporary_allowlist_type,
            temporary_allowlist_reason_code: value.temporary_allowlist_reason_code,
            temporary_allowlist_reason: value.temporary_allowlist_reason,
            ..Self::default()
        }
    }

    fn has_temporary_allowlist(&self) -> bool {
        self.temporary_allowlist_duration_millis > 0
    }
}

/// Opaque owner payload carried beside structural Intent fields. The action owner defines its
/// schema; this deliberately does not recreate Java Bundle/Parcelable semantics.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BroadcastPayload(pub Vec<u8>);

/// Receiving side of the original options' BundleMerger value boundary.
pub fn decode_extras_merger(bytes: &[u8]) -> Result<native_framework::native_bundle_merger::BundleMerger, String> {
    native_framework::native_bundle_merger::BundleMerger::from_wire(bytes).map_err(str::to_owned)
}

/// Owner-local projection of `BroadcastRecord.filterExtrasForReceiver`.
///
/// AMS never interprets the payload. Package and other action owners may install a pure filter
/// which returns receiver-specific bytes, or `None` when visibility filtering removes every
/// extra and the delivery must be skipped.
pub trait BroadcastPayloadFilter: fmt::Debug + Send + Sync + 'static {
    fn filter_for_receiver(
        &self,
        receiving_uid: u32,
        payload: &BroadcastPayload,
    ) -> Result<Option<BroadcastPayload>, String>;
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BroadcastResult {
    pub code: i32,
    pub data: Option<String>,
    pub payload: BroadcastPayload,
    pub abort: bool,
}

#[derive(Clone, Debug)]
pub struct BroadcastRequest {
    pub intent: Intent,
    pub payload: BroadcastPayload,
    pub payload_filter: Option<Arc<dyn BroadcastPayloadFilter>>,
    pub resolved_type: Option<String>,
    pub required_permissions: Vec<String>,
    pub excluded_permissions: Vec<String>,
    pub excluded_packages: Vec<String>,
    pub app_op: Option<i32>,
    pub options: BroadcastOptions,
    pub result_to: Option<SpIBinder>,
    pub initial_result: BroadcastResult,
    pub ordered: bool,
    pub sticky: bool,
    pub user_id: i32,
    pub timeout_exempt: bool,
    pub share_identity: bool,
    /// AOSP `BroadcastRecord.mBackgroundStartPrivileges`, normally NONE and populated by
    /// PendingIntent or another already-authorized AMS-local caller.
    pub background_start_privileges: BackgroundStartPrivileges,
}

/// Narrow process-local equivalent of `Context.sendBroadcastAsUser` for an explicit component.
///
/// The action owner supplies its opaque payload and exact component. AMS supplies only its normal
/// system UID identity and BroadcastQueue state machine; it never interprets the payload or
/// resolves an alternate component.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExplicitSystemBroadcastRequest {
    pub action: String,
    pub component: ComponentName,
    pub owner_payload: BroadcastPayload,
    pub user_id: i32,
    pub receiver_flags: u32,
    pub options: BroadcastOptions,
}

#[derive(Clone, Debug)]
pub struct ReceiverRegistration {
    /// Null is Context.registerReceiver(null, ...): query matching sticky state only.
    pub callback: Option<SpIBinder>,
    pub filter: IntentFilter,
    pub package_name: String,
    pub feature_id: Option<String>,
    pub receiver_id: Option<String>,
    pub required_permission: Option<String>,
    pub user_id: i32,
    pub flags: u32,
}

#[derive(Clone, Debug)]
pub struct BroadcastDelivery {
    pub intent: Intent,
    pub payload: BroadcastPayload,
    pub result: BroadcastResult,
    pub ordered: bool,
    pub sticky: bool,
    pub assume_delivered: bool,
    pub sending_user_id: i32,
    pub sending_uid: Option<u32>,
    pub sending_package: Option<String>,
}

/// Package-owned per-user visibility allow-list passed to
/// `ActivityManagerInternal.broadcastIntent`.
///
/// Values are Android appIds, not full UIDs. `None` means unrestricted while an empty vector is
/// deliberately restrictive for application UIDs. Package's AppsFilter emits this vector in
/// ascending order; matching intentionally uses binary search just like API 34.
pub type BroadcastAllowList = Vec<i32>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageBroadcastDispatchResult {
    /// At least one selected process has one of `packages` as its primary package.
    pub found_process: bool,
    /// Number of exact application-thread generations for which an oneway call was accepted.
    pub scheduled_processes: usize,
}

pub trait BroadcastPackageSource: Send + Sync + 'static {
    /// PMS.checkPermission through its existing PermissionManagerInternal reference.
    /// The skip policy catches only remote transaction failures for this query.
    fn check_permission(
        &self,
        permission_name: &str,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<i32>;
    fn package_belongs_to_uid(&self, package_name: &str, uid: u32) -> Result<bool, String>;
    fn is_protected_broadcast(&self, action: Option<&str>) -> Result<bool, String>;

    fn is_package_instant_app(&self, package_name: &str, user_id: u32) -> Result<bool, String>;

    fn is_package_available(&self, package_name: &str, user_id: u32) -> Result<bool, String>;
    fn resolve_receivers(
        &self,
        intent: &Intent,
        resolved_type: Option<&str>,
        calling_uid: u32,
        user_id: u32,
    ) -> Result<Vec<ResolvedBroadcastReceiver>, String>;

    fn set_package_stopped_state(
        &self,
        package_name: &str,
        stopped: bool,
        user_id: u32,
    ) -> Result<(), String>;
}

pub trait BroadcastUserSource: Send + Sync + 'static {
    fn handle_incoming_user(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        requested_user_id: i32,
        allow_all: bool,
        allow_mode: IncomingUserMode,
        calling_package: Option<&str>,
    ) -> Result<i32, String>;

    fn started_user_ids(&self) -> Result<Vec<u32>, String>;

    fn is_user_or_parent_running(&self, user_id: u32) -> Result<bool, String>;

    fn is_user_running(&self, user_id: u32) -> Result<bool, String>;

    fn has_user_restriction(&self, user_id: u32, restriction: &str) -> Result<bool, String>;
}

pub trait BroadcastPermissionSource: Send + Sync + 'static {
    /// Original broadcastIntentLocked allowlist gate against the real sender, not PI creator.
    fn can_temporarily_allowlist(&self, real_pid: i32, real_uid: u32) -> Result<bool, String>;
    fn can_send_protected_broadcast(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        caller_persistent: bool,
        action: Option<&str>,
    ) -> Result<bool, String>;

    fn can_send_sticky_broadcast(&self, calling_pid: i32, calling_uid: u32)
        -> Result<bool, String>;
}

pub trait BroadcastCompatSource: Send + Sync + 'static {
    fn dynamic_receiver_requires_explicit_export(&self, uid: u32) -> Result<bool, String>;

    /// Evaluates `BroadcastOptions.requireCompatChangeId` against the receiver UID at the final
    /// delivery boundary. Implementations which have not attached PlatformCompat fail closed for
    /// broadcasts that request this gate instead of treating an unknown change as enabled.
    fn is_change_enabled_for_uid(&self, change_id: u64, uid: u32) -> Result<bool, String> {
        Err(format!(
            "PlatformCompat change {change_id} is unavailable for receiver UID {uid}"
        ))
    }
}

/// AOSP `BroadcastSkipPolicy` integration. Implementations re-read Package, Permission, AppOps,
/// User, association/firewall, background-start and compat state for every delivery attempt.
/// A policy rejection skips one receiver; a Framework exception leaves the
/// scheduling state intact and escapes to the original Handler or Binder caller.
#[derive(Debug)]
pub enum BroadcastPolicyFailure {
    Skip(String),
    Exception(Arc<binder::Status>),
}

impl From<String> for BroadcastPolicyFailure {
    fn from(reason: String) -> Self { Self::Skip(reason) }
}

pub trait BroadcastDeliveryPolicySource: Send + Sync + 'static {
    fn check_delivery(
        &self,
        request: &BroadcastRequest,
        caller: &BroadcastCaller,
        context: &BroadcastPolicyContext,
        target: &BroadcastReceiverTarget,
    ) -> Result<(), BroadcastPolicyFailure>;
}

pub trait BroadcastApplicationThreadTransport: Send + Sync + 'static {
    /// Allocates the owner's actual local IIntentReceiver Binder; no filter registration,
    /// process substitute or side-channel callback registry is involved.
    fn create_local_result_receiver(&self, callback: Arc<dyn BroadcastLocalResultReceiver>)
        -> SpIBinder;
    /// Original ApplicationThread.updateTimeZone, preserving the Binder status for AMS's
    /// RemoteException-only catch. Unlike component callbacks it runs on the receiving thread.
    fn update_time_zone(&self, application_thread: &SpIBinder) -> binder::Result<()>;

    fn schedule_registered_receiver(
        &self,
        application_thread: &SpIBinder,
        receiver: &SpIBinder,
        delivery: &BroadcastDelivery,
    ) -> binder::Result<()>;

    fn schedule_manifest_receiver(
        &self,
        application_thread: &SpIBinder,
        receiver: &ResolvedBroadcastReceiver,
        delivery: &BroadcastDelivery,
    ) -> binder::Result<()>;

    /// API-34 `IApplicationThread.dispatchPackageBroadcast` on the same oneway Binder object as
    /// component lifecycle calls, preserving per-object transaction order.
    fn dispatch_package_broadcast(
        &self,
        application_thread: &SpIBinder,
        command: i32,
        packages: &[String],
    ) -> Result<(), String>;
}

/// Process-local equivalent of API-34's in-process `IIntentReceiver` result callback.
///
/// AMS retains its actual Binder until BroadcastRecord completion. The system ProcessRecord's
/// SameProcessApplicationThread posts on FgThread, and ApplicationThread invokes the Stub there.
/// Any further Handler hop belongs to the original callback owner (for example ShutdownThread).
pub trait BroadcastLocalResultReceiver: Send + Sync + 'static {
    /// Same-process IIntentReceiver Stub callback. An unchecked producer failure remains an
    /// owned Handler failure on android.fg; a second oneway Binder status cannot carry it back.
    fn perform_receive(&self, delivery: BroadcastDelivery) -> Result<(), CallbackFailure>;
}

/// AMS-local handoff from BroadcastQueueModernImpl to OomAdjuster after active-receiver changes.
pub trait BroadcastOomAdjusterSource: Send + Sync + 'static {
    fn enqueue_process(&self, process: &ProcessRecordReportReference) -> Result<(), CallbackFailure>;
    #[cfg(target_os = "android")]
    fn unfreeze_temporarily(&self, process: &ProcessRecordReportReference, reason: i32)
        -> Result<(), CallbackFailure>;
    fn update_pending_targets(&self, reason: i32) -> Result<(), CallbackFailure>;
}

/// Exact BroadcastOptions handoff to D06 immediately before one receiver callback.
///
/// D03 selects the current receiver generation and transports the requested values. The source
/// owns `DeviceIdleInternal.getTempAllowListType`, freezer-delay handling, and every other
/// power-policy decision; D03 does not reinterpret these owner-supplied values.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BroadcastTemporaryAllowlistRequest {
    pub target_process: ProcessKey,
    pub target_pid: i32,
    pub target_start_seq: u64,
    pub target_uid: u32,
    pub duration_millis: u64,
    pub allowlist_type: i32,
    pub reason_code: i32,
    pub reason: Option<String>,
    pub calling_uid: u32,
}

pub trait BroadcastTemporaryAllowlistSource: Send + Sync + 'static {
    fn apply_temporary_allowlist(
        &self,
        request: BroadcastTemporaryAllowlistRequest,
    ) -> Result<(), CallbackFailure>;
}

/// Generation-bound API-34 `TimeoutRecord.forBroadcastReceiver` input produced by
/// BroadcastQueue after it has made the active receiver terminal under the AMS lock.
#[derive(Clone, Debug)]
pub struct BroadcastReceiverTimeout {
    pub process: super::process::ProcessAnrReference,
    pub intent: Intent,
    pub receiver_package: String,
    pub receiver_class: Option<String>,
    pub timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>,
}

/// Narrow AMS/AnrHelper route for a real broadcast-receiver timeout.
///
/// BroadcastQueue owns timeout detection and ordering. The AMS AppErrors/AnrHelper owner owns
/// ANR policy, diagnostics collection and process effects and must consume the exact generation
/// supplied here rather than looking a process up again by raw PID.
pub trait BroadcastAnrSource: Send + Sync + 'static {
    fn app_not_responding(&self, timeout: BroadcastReceiverTimeout)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum BroadcastReceiverTarget {
    Registered {
        filter_id: u64,
        receiver: SpIBinder,
        process: ProcessKey,
        pid: i32,
        start_seq: u64,
        uid: u32,
        user_id: i32,
        package_name: String,
        feature_id: Option<String>,
        receiver_id: Option<String>,
        required_permission: Option<String>,
        instant_app: bool,
        visible_to_instant_app: bool,
        exported: bool,
        priority: i32,
    },
    Manifest(ResolvedBroadcastReceiver),
}

impl BroadcastReceiverTarget {
    pub fn process_key(&self) -> &ProcessKey {
        match self {
            Self::Registered { process, .. } => process,
            Self::Manifest(receiver) => &receiver.process.key,
        }
    }

    pub fn uid(&self) -> u32 {
        match self {
            Self::Registered { uid, .. } => *uid,
            Self::Manifest(receiver) => receiver.process.package_uid,
        }
    }

    pub fn package_name(&self) -> &str {
        match self {
            Self::Registered { package_name, .. } => package_name,
            Self::Manifest(receiver) => &receiver.process.package_name,
        }
    }

    fn priority(&self) -> i32 {
        match self {
            Self::Registered { priority, .. } => *priority,
            Self::Manifest(receiver) => receiver.priority,
        }
    }

    fn is_registered(&self) -> bool {
        matches!(self, Self::Registered { .. })
    }

    fn identity_eq(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Registered {
                    filter_id: first, ..
                },
                Self::Registered {
                    filter_id: second, ..
                },
            ) => first == second,
            (Self::Manifest(first), Self::Manifest(second)) => first.component == second.component,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeliveryState {
    Pending,
    Delivered,
    Skipped,
    TimedOut,
    Failure,
    Scheduled,
    Deferred,
}

impl DeliveryState {
    fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Delivered | Self::Skipped | Self::TimedOut | Self::Failure
        )
    }

    fn is_beyond(self) -> bool {
        self.is_terminal() || self == Self::Deferred
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BroadcastSendDisposition {
    Enqueued { receiver_count: usize },
    Replaced { receiver_count: usize },
}

#[derive(Clone, Debug)]
pub enum BroadcastError {
    Original(Arc<binder::Status>),
    PayloadMerge(String),
    Package(String),
    User(String),
    UserStopped(i32),
    Permission(String),
    Compat(String),
    CallerProcessMissing,
    CallerProcessMismatch,
    CallerPackageMismatch(String),
    IsolatedCaller,
    InvalidReceiverFlags,
    ExplicitExportRequired(String),
    ProtectedBroadcastDenied(Option<String>),
    StickyBroadcastDenied,
    StickyCantHavePermission,
    StickyComponent,
    StickyConflict {
        user_id: i32,
    },
    PublicBootUpgradeFlagDenied,
    TemporaryAllowlistDenied(String),
    ReceiverIdentityMismatch(String),
    TooManyReceivers {
        pid: i32,
        package_name: String,
    },
    ReceiverNotRegistered,
    ConflictingResultReceivers,
    UnorderedResultToDenied(u32),
    ProcessesNotReady,
    InvalidExplicitBroadcast(String),
    ExplicitReceiverUnavailable {
        component: ComponentName,
        resolved_count: usize,
    },
    PendingIntentResultProcessNotReady,
    AnrSourceNotReady,
    IdentifierExhausted,
}

impl fmt::Display for BroadcastError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Original(status) => status.fmt(formatter),
            Self::PayloadMerge(message) => write!(formatter, "broadcast payload merge: {message}"),
            Self::TemporaryAllowlistDenied(message) => formatter.write_str(message),
            Self::Package(message) => write!(formatter, "Package owner failed: {message}"),
            Self::User(message) => write!(formatter, "User owner failed: {message}"),
            Self::UserStopped(user_id) => write!(formatter, "user {user_id} is stopped"),
            Self::Permission(message) => write!(formatter, "Permission owner failed: {message}"),
            Self::Compat(message) => write!(formatter, "PlatformCompat failed: {message}"),
            Self::CallerProcessMissing => formatter.write_str("broadcast caller process is absent"),
            Self::CallerProcessMismatch => {
                formatter.write_str("broadcast caller PID/UID/process identity does not match AMS")
            }
            Self::CallerPackageMismatch(package) => write!(
                formatter,
                "package {package} does not belong to the broadcast caller UID"
            ),
            Self::IsolatedCaller => formatter.write_str("isolated process cannot use broadcasts"),
            Self::InvalidReceiverFlags => formatter
                .write_str("receiver cannot be both RECEIVER_EXPORTED and RECEIVER_NOT_EXPORTED"),
            Self::ExplicitExportRequired(package) => write!(
                formatter,
                "{package} must specify RECEIVER_EXPORTED or RECEIVER_NOT_EXPORTED"
            ),
            Self::ProtectedBroadcastDenied(action) => {
                write!(
                    formatter,
                    "permission denial sending protected broadcast {action:?}"
                )
            }
            Self::StickyBroadcastDenied => {
                formatter.write_str("permission denial sending sticky broadcast")
            }
            Self::StickyCantHavePermission => {
                formatter.write_str("sticky broadcast cannot enforce receiver permissions")
            }
            Self::StickyComponent => {
                formatter.write_str("sticky broadcast cannot target a specific component")
            }
            Self::StickyConflict { user_id } => write!(
                formatter,
                "sticky broadcast for user {user_id} conflicts with an existing global broadcast"
            ),
            Self::PublicBootUpgradeFlagDenied => formatter.write_str(
                "FLAG_RECEIVER_BOOT_UPGRADE is reserved for ActivityManager internal broadcasts",
            ),
            Self::ReceiverIdentityMismatch(message) => formatter.write_str(message),
            Self::TooManyReceivers { pid, package_name } => write!(
                formatter,
                "too many registered receivers for pid {pid}, package {package_name}"
            ),
            Self::ReceiverNotRegistered => formatter.write_str("receiver is not registered"),
            Self::ConflictingResultReceivers => formatter.write_str(
                "a process-local broadcast result callback cannot be combined with a Binder result receiver",
            ),
            Self::UnorderedResultToDenied(uid) => write!(
                formatter,
                "UID {uid} cannot request a result callback for an unordered broadcast"
            ),
            Self::ProcessesNotReady => formatter.write_str(
                "cannot launch broadcast receivers before ActivityManager processes are ready",
            ),
            Self::InvalidExplicitBroadcast(message) => {
                write!(formatter, "invalid explicit system broadcast: {message}")
            }
            Self::ExplicitReceiverUnavailable {
                component,
                resolved_count,
            } => write!(
                formatter,
                "explicit broadcast component {component} resolved to {resolved_count} manifest receivers"
            ),
            Self::PendingIntentResultProcessNotReady => formatter.write_str(
                "broadcast result receiver has no generation-bound resultToApp receipt",
            ),
            Self::AnrSourceNotReady => {
                formatter.write_str("broadcast AMS/AnrHelper source is not attached")
            }
            Self::IdentifierExhausted => formatter.write_str("broadcast identifier exhausted"),
        }
    }
}

impl std::error::Error for BroadcastError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BroadcastDiagnostic {
    ObserverUpdateFailed { message: String },
    DeliverySkipped {
        record_id: u64,
        receiver_index: usize,
        reason: String,
    },
    ApplicationThreadCallFailed {
        process: ProcessKey,
        operation: &'static str,
        message: String,
    },
    /// An app-process `resultTo` reached a final/cancelled boundary without the mandatory
    /// ProcessList-owned `resultToApp` receipt.  This is a fail-closed invariant violation;
    /// BroadcastQueue never substitutes a process or calls the finished receiver directly.
    ResultToAppReceiptMissing,
    ProcessStartFailed {
        process: ProcessKey,
        message: String,
    },
    PackageUnstopFailed {
        package_name: String,
        user_id: u32,
        message: String,
    },
    CpuDelayTimeUnavailable {
        process: ProcessKey,
        message: String,
    },
    AnrCallFailed {
        process: ProcessKey,
        message: String,
    },
    EventQueueClosed,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct BroadcastId(u64);

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct RegisteredFilterId(u64);

#[derive(Clone)]
struct RegisteredFilterRecord {
    receiver: SpIBinder,
    filter: IntentFilter,
    package_name: String,
    feature_id: Option<String>,
    receiver_id: Option<String>,
    required_permission: Option<String>,
    user_id: i32,
    instant_app: bool,
    visible_to_instant_app: bool,
    exported: bool,
    process: ProcessKey,
    pid: i32,
    start_seq: u64,
    uid: u32,
}

impl RegisteredFilterRecord {
    fn target(&self, filter_id: RegisteredFilterId) -> BroadcastReceiverTarget {
        BroadcastReceiverTarget::Registered {
            filter_id: filter_id.0,
            receiver: self.receiver.clone(),
            process: self.process.clone(),
            pid: self.pid,
            start_seq: self.start_seq,
            uid: self.uid,
            user_id: self.user_id,
            package_name: self.package_name.clone(),
            feature_id: self.feature_id.clone(),
            receiver_id: self.receiver_id.clone(),
            required_permission: self.required_permission.clone(),
            instant_app: self.instant_app,
            visible_to_instant_app: self.visible_to_instant_app,
            exported: self.exported,
            priority: self.filter.priority,
        }
    }
}

struct ReceiverListRecord {
    pid: i32,
    uid: u32,
    user_id: i32,
    filters: Vec<RegisteredFilterId>,
    // Original ReceiverList.app retains this exact record independently of name/PID maps.
    app: ProcessRecordReportReference,
}

#[derive(Clone)]
struct StickyBroadcast {
    request: BroadcastRequest,
    original_calling_uid: u32,
}

#[derive(Clone)]
struct BroadcastLocalResultTarget {
    receiver: SpIBinder,
    callback: Arc<dyn BroadcastLocalResultReceiver>,
    result_to_app: Option<ProcessListBroadcastResultReceipt>,
}

impl BroadcastLocalResultTarget {
    fn result_effect(self, delivery: Box<BroadcastDelivery>) -> Option<BroadcastEffect> {
        // The modern queue drops a result when resultToApp has no live thread; a missing
        // bootstrap system record does not turn a valid broadcast into an acceptance error.
        Some(BroadcastEffect::ResultTo {
            completed_record: None,
            retained_record: None,
            result_to_app: Box::new(self.result_to_app?), receiver: self.receiver,
            local_callback: Some(self.callback), delivery,
        })
    }
}

/// Immutable routing facts attached to one accepted broadcast request.
///
/// These are arguments of `ActivityManagerService.broadcastIntentLocked`, not mutable queue or
/// Package authority. Keeping them together prevents the request owner from being split across a
/// growing positional parameter list while retaining each call path's exact identity/result mode.
struct BroadcastSendContext {
    /// Original realCallingPid/realCallingUid, distinct from a PendingIntent's retained creator.
    real_caller: (i32, u32),
    broadcast_allow_list: Option<BroadcastAllowList>,
    validate_live_caller: bool,
    /// API-34 `BroadcastRecord.resultToApp`, selected by ProcessList from the raw
    /// `IApplicationThread` at the ActivityManager ingress. BroadcastQueue retains this opaque
    /// receipt and revalidates it immediately before every final/cancelled result delivery.
    result_to_app: Option<ProcessListBroadcastResultReceipt>,
    local_result_to: Option<BroadcastLocalResultTarget>,
    require_explicit_manifest_receiver: bool,
}

impl StickyBroadcast {
    fn initial_delivery_request(&self) -> BroadcastRequest {
        BroadcastRequest {
            intent: self.request.intent.clone(),
            // Owner payload is the Native equivalent of extras carried inside AOSP's retained
            // Intent, so it survives the sticky copy even though sender-side delivery policy does
            // not.
            payload: self.request.payload.clone(),
            payload_filter: None,
            resolved_type: None,
            required_permissions: Vec::new(),
            excluded_permissions: Vec::new(),
            excluded_packages: Vec::new(),
            app_op: None,
            options: BroadcastOptions {
                defer_until_active: self.request.options.defer_until_active,
                ..BroadcastOptions::default()
            },
            result_to: None,
            initial_result: BroadcastResult::default(),
            ordered: false,
            sticky: true,
            user_id: USER_ALL,
            timeout_exempt: false,
            share_identity: false,
            background_start_privileges: BackgroundStartPrivileges::None,
        }
    }
}

struct BroadcastRecord {
    caller: BroadcastCaller,
    policy_context: BroadcastPolicyContext,
    request: BroadcastRequest,
    receivers: Vec<BroadcastReceiverTarget>,
    delivery: Vec<DeliveryState>,
    delivery_reasons: Vec<String>,
    blocked_until_beyond_count: Vec<isize>,
    beyond_count: usize,
    terminal_count: usize,
    result: BroadcastResult,
    enqueue_uptime_millis: u64,
    result_to_app: Option<ProcessListBroadcastResultReceipt>,
    local_result_to: Option<BroadcastLocalResultTarget>,
    initial_sticky: bool,
    anr_count: u32,
}

// A BroadcastRecord is the same object in the pending queues, the owning map and
// a setDeliveryState stack frame. The original frame retains it across resultTo
// delivery even when Binder reentry removes it from the map. Keep that root here,
// rather than copying result state or looking the record up again after the call.
#[derive(Default)]
struct BroadcastRecords {
    entries: BTreeMap<BroadcastId, Arc<Mutex<BroadcastRecord>>>,
}

impl BroadcastRecords {
    fn get(&self, id: &BroadcastId) -> Option<MutexGuard<'_, BroadcastRecord>> {
        self.entries.get(id).map(|record| lock_unpoisoned(record))
    }

    fn get_mut(&self, id: &BroadcastId) -> Option<MutexGuard<'_, BroadcastRecord>> {
        self.get(id)
    }

    fn retain(&self, id: &BroadcastId) -> Option<Arc<Mutex<BroadcastRecord>>> {
        self.entries.get(id).cloned()
    }

    fn insert(&mut self, id: BroadcastId, record: BroadcastRecord) {
        self.entries.insert(id, Arc::new(Mutex::new(record)));
    }

    fn remove(&mut self, id: &BroadcastId) -> Option<Arc<Mutex<BroadcastRecord>>> {
        self.entries.remove(id)
    }

    fn contains_key(&self, id: &BroadcastId) -> bool {
        self.entries.contains_key(id)
    }

    fn iter(&self) -> impl Iterator<Item = (&BroadcastId, MutexGuard<'_, BroadcastRecord>)> {
        self.entries.iter().map(|(id, record)| (id, lock_unpoisoned(record)))
    }
}

impl BroadcastRecord {
    fn is_blocked(&self, index: usize) -> bool {
        self.blocked_until_beyond_count[index] >= 0
            && self.beyond_count < self.blocked_until_beyond_count[index] as usize
    }

    fn is_assumed_delivered(&self, index: usize) -> bool {
        self.receivers[index].is_registered()
            && !self.request.ordered
            && self.request.result_to.is_none()
            && self.local_result_to.is_none()
    }

    fn has_result_to(&self) -> bool {
        self.request.result_to.is_some() || self.local_result_to.is_some()
    }

    fn is_urgent(&self) -> bool {
        self.request.options.urgent
            || self.request.options.alarm_broadcast
            || self.request.options.interactive
            || self.request.intent.flags & FLAG_RECEIVER_FOREGROUND != 0
    }

    fn is_offload(&self) -> bool {
        self.request.intent.flags & FLAG_RECEIVER_OFFLOAD != 0
    }

    fn is_prioritized(&self) -> bool {
        !self.request.ordered
            && self
                .blocked_until_beyond_count
                .first()
                .map_or(false, |blocked| *blocked != -1)
    }

    fn all_receivers_pending(&self) -> bool {
        self.delivery
            .iter()
            .all(|state| *state == DeliveryState::Pending)
    }

    fn set_delivery_state(&mut self, index: usize, state: DeliveryState, reason: String) -> bool {
        let old = self.delivery[index];
        if old.is_terminal() || old == state {
            return false;
        }
        if state.is_terminal() {
            self.terminal_count += 1;
        }
        self.delivery[index] = state;
        self.delivery_reasons[index] = reason;
        let previous_beyond = self.beyond_count;
        if index >= self.beyond_count {
            while self.beyond_count < self.delivery.len()
                && self.delivery[self.beyond_count].is_beyond()
            {
                self.beyond_count += 1;
            }
        }
        previous_beyond != self.beyond_count
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum QueueClass {
    Urgent,
    Normal,
    Offload,
}

#[derive(Clone, Copy)]
struct PendingDelivery {
    record: BroadcastId,
    index: usize,
}

#[derive(Clone)]
struct ActiveDelivery {
    pending: PendingDelivery,
    class: QueueClass,
    generation: u64,
    timeout_token: Option<ObjectToken>,
}

#[derive(Default)]
struct BroadcastProcessQueue {
    // Original queue.app; null for an uncreated cold process. Attach replaces
    // this with the actual ProcessRecord, and cleanup clears it before demotion.
    app: Option<ProcessRecordReportReference>,
    // Original setProcessAndUidState members, not an independently sampled ProcessMap view.
    uid_foreground: bool,
    process_freezable: bool,
    process_instrumented: bool,
    process_persistent: bool,
    // None is the original mRunnableAtInvalidated bit; Some stores the Java long result.
    runnable_at: Option<i64>,
    last_deferred_states: bool,
    // Equivalent position in the original UID -> processNameNext creation chain. This is
    // metadata on the sole queue, not another process/receiver registry or independent counter.
    creation_order: (u64, usize),
    urgent: VecDeque<PendingDelivery>,
    normal: VecDeque<PendingDelivery>,
    offload: VecDeque<PendingDelivery>,
    active: Option<ActiveDelivery>,
    // Original mRunning membership precedes notifyStartedRunning/makeActiveNextPending.
    // A failing WPC call must leave that same promotion prefix in place.
    running: bool,
    running_oom_adjusted: bool,
    active_count_consecutive_urgent: usize,
    active_count_consecutive_normal: usize,
    next_generation: u64,
}

impl BroadcastProcessQueue {
    fn set_process_and_uid_state(&mut self, app: Option<ProcessRecordReportReference>,
        uid_foreground: bool, freezable: bool) -> bool {
        self.app = app;
        // Native diagnostics do not cache queue strings, so replacing app already makes
        // all subsequent diagnostic formatting observe the same new record/PID.
        let (foreground, freezable, instrumented, persistent) = self.app.as_ref().map_or(
            (false, false, false, false), |app| (uid_foreground, freezable,
                app.broadcast_process_instrumented(), app.broadcast_process_persistent()));
        let changed = self.uid_foreground != foreground || self.process_freezable != freezable
            || self.process_instrumented != instrumented || self.process_persistent != persistent;
        self.uid_foreground = foreground;
        self.process_freezable = freezable;
        self.process_instrumented = instrumented;
        self.process_persistent = persistent;
        if changed { self.runnable_at = None; }
        changed
    }

    fn enqueue(&mut self, delivery: PendingDelivery, class: QueueClass) {
        self.runnable_at = None;
        match class {
            QueueClass::Urgent => self.urgent.push_back(delivery),
            QueueClass::Normal => self.normal.push_back(delivery),
            QueueClass::Offload => self.offload.push_back(delivery),
        }
    }

    fn enqueue_front(&mut self, delivery: PendingDelivery, class: QueueClass) {
        self.runnable_at = None;
        match class {
            QueueClass::Urgent => self.urgent.push_front(delivery),
            QueueClass::Normal => self.normal.push_front(delivery),
            QueueClass::Offload => self.offload.push_front(delivery),
        }
    }

    fn pending_count(&self) -> usize {
        self.urgent.len() + self.normal.len() + self.offload.len()
    }

    fn queue(&self, class: QueueClass) -> &VecDeque<PendingDelivery> {
        match class {
            QueueClass::Urgent => &self.urgent,
            QueueClass::Normal => &self.normal,
            QueueClass::Offload => &self.offload,
        }
    }

    fn queue_mut(&mut self, class: QueueClass) -> &mut VecDeque<PendingDelivery> {
        self.runnable_at = None;
        match class {
            QueueClass::Urgent => &mut self.urgent,
            QueueClass::Normal => &mut self.normal,
            QueueClass::Offload => &mut self.offload,
        }
    }

    /// Mirrors `BroadcastProcessQueue.queueForNextBroadcast(high, low, ...)`.
    ///
    /// AOSP only lets a lower-priority queue make starvation progress when its head is no newer
    /// than the high-priority head and it is not blocked by an ordered/prioritized tranche. The
    /// selected head is authoritative: callers must not walk into another class when it is
    /// blocked, since that would violate the record's beyond-count ordering.
    fn queue_for_next_broadcast(
        &self,
        records: &BroadcastRecords,
        high: QueueClass,
        low: Option<QueueClass>,
        consecutive_high: usize,
        max_consecutive_high: usize,
    ) -> Option<QueueClass> {
        if self.queue(high).is_empty() {
            return low;
        }
        let Some(low) = low else {
            return Some(high);
        };
        if self.queue(low).is_empty() {
            return Some(high);
        }
        if consecutive_high < max_consecutive_high {
            return Some(high);
        }

        let low_pending = self.queue(low).front()?;
        let high_pending = self.queue(high).front()?;
        let (low_time, low_blocked) = {
            let low_record = records.get(&low_pending.record)?;
            (low_record.enqueue_uptime_millis, low_record.is_blocked(low_pending.index))
        };
        let high_time = records.get(&high_pending.record)?.enqueue_uptime_millis;
        let low_is_eligible = low_time <= high_time && !low_blocked;
        Some(if low_is_eligible { low } else { high })
    }

    fn next_queue_class(
        &self,
        records: &BroadcastRecords,
        constants: &BroadcastConstantsState,
    ) -> Option<QueueClass> {
        let next_normal = self.queue_for_next_broadcast(
            records,
            QueueClass::Normal,
            (!self.offload.is_empty()).then_some(QueueClass::Offload),
            self.active_count_consecutive_normal,
            constants.max_consecutive_normal_dispatches,
        );
        self.queue_for_next_broadcast(
            records,
            QueueClass::Urgent,
            next_normal,
            self.active_count_consecutive_urgent,
            constants.max_consecutive_urgent_dispatches,
        )
    }

    fn any_pending(
        &self,
        records: &BroadcastRecords,
        predicate: impl Fn(&BroadcastRecord, usize) -> bool,
    ) -> bool {
        self.urgent
            .iter()
            .chain(self.normal.iter())
            .chain(self.offload.iter())
            .any(|pending| {
                records
                    .get(&pending.record)
                    .map_or(false, |record| predicate(&record, pending.index))
            })
    }

    fn next_candidate(
        &mut self,
        records: &BroadcastRecords,
        _process: Option<&ProcessSnapshot>,
        _now: u64,
        constants: &BroadcastConstantsState,
    ) -> Option<(PendingDelivery, QueueClass, i64)> {
        let class = self.next_queue_class(records, constants)?;
        let pending = self.queue(class).front().copied()?;
        let record = records.get(&pending.record)?;
        if !matches!(record.delivery[pending.index], DeliveryState::Pending | DeliveryState::Deferred) {
            return None;
        }
        let enqueue = record.enqueue_uptime_millis as i64;
        let blocked = record.is_blocked(pending.index);
        let core = record.receivers[pending.index].uid() % PER_USER_RANGE < FIRST_APPLICATION_UID;
        let deferred = record.request.options.defer_until_active;
        let foreground = record.request.intent.flags & FLAG_RECEIVER_FOREGROUND != 0;
        let prioritized = record.is_prioritized();
        let result_to = record.has_result_to();
        // The following per-queue counters scan these same canonical records. Do not
        // retain a short record-data guard across another read of the same object.
        drop(record);
        let runnable_at = if let Some(value) = self.runnable_at { value } else {
            let delayed = |delay| enqueue.wrapping_add(delay);
            let mut value = if blocked { i64::MAX }
            else if self.any_pending(records, |r, _| r.request.intent.flags & FLAG_RECEIVER_FOREGROUND != 0
                && !r.request.options.defer_until_active)
                || self.any_pending(records, |r, _| r.request.options.interactive)
                || self.any_pending(records, |r, _| r.caller.instrumented)
                || self.process_instrumented { delayed(constants.delay_urgent_millis) }
            else if self.uid_foreground || self.app.as_ref().map_or(false,
                |app| app.broadcast_set_proc_state() == PROCESS_STATE_TOP) {
                delayed(constants.delay_foreground_process_millis)
            } else if self.process_persistent { delayed(constants.delay_persistent_process_millis) }
            else if core
                || self.any_pending(records, |r, _| r.request.ordered)
                || self.any_pending(records, |r, _| r.request.options.alarm_broadcast)
                || self.any_pending(records, |r, _| r.is_prioritized() && !r.request.options.defer_until_active)
                || self.any_pending(records, |r, i| !r.receivers[i].is_registered()) { enqueue }
            else if self.process_freezable {
                if deferred
                    && !self.any_pending(records, |r, _| !r.request.options.defer_until_active) { i64::MAX }
                else if deferred && foreground { delayed(constants.delay_urgent_millis) }
                else if deferred && (prioritized || result_to) { enqueue }
                else { delayed(constants.delay_cached_millis) }
            } else if self.any_pending(records, |r, _| r.has_result_to()) { enqueue }
            else { delayed(constants.delay_normal_millis) };
            // BLOCKED returns before MAX_PENDING in the original updateRunnableAt.
            if !blocked && self.pending_count() >= constants.max_pending_broadcasts {
                value = value.min(enqueue);
            }
            self.runnable_at = Some(value);
            value
        };
        Some((pending, class, runnable_at))
    }

    fn make_active(&mut self, pending: PendingDelivery, class: QueueClass) -> ActiveDelivery {
        let popped = self.queue_mut(class).pop_front();
        debug_assert!(
            matches!(popped, Some(value) if value.record == pending.record && value.index == pending.index)
        );
        self.next_generation = self.next_generation.saturating_add(1);
        match class {
            QueueClass::Urgent => {
                self.active_count_consecutive_urgent += 1;
            }
            QueueClass::Normal => {
                self.active_count_consecutive_urgent = 0;
                self.active_count_consecutive_normal += 1;
            }
            QueueClass::Offload => {
                self.active_count_consecutive_urgent = 0;
                self.active_count_consecutive_normal = 0;
            }
        }
        let active = ActiveDelivery {
            pending,
            class,
            generation: self.next_generation,
            timeout_token: None,
        };
        self.active = Some(active.clone());
        active
    }
}

#[derive(Default)]
pub(crate) struct BroadcastQueueState {
    next_broadcast_id: u64,
    next_filter_id: u64,
    receivers: BTreeMap<SpIBinder, ReceiverListRecord>,
    filters: BTreeMap<RegisteredFilterId, RegisteredFilterRecord>,
    sticky: BTreeMap<(i32, Option<String>), Vec<StickyBroadcast>>,
    records: BroadcastRecords,
    process_queues: BTreeMap<ProcessKey, BroadcastProcessQueue>,
    // BroadcastQueueModernImpl.mUidForeground, written by its original PROCSTATE observer.
    uid_foreground: BTreeSet<i32>,
    // Original mConstants aliases mFgConstants; not a copied constants owner or table.
    constants: Option<Arc<BroadcastConstants>>,
    // Original mRunnableHead linkage, represented by the same owner's ordered queue keys.
    runnable: Vec<ProcessKey>,
    pending_cold_start: Option<ProcessKey>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct BroadcastOomFacts {
    pub(crate) receiving: bool,
    pub(crate) scheduling_group: i32,
}

impl BroadcastQueueState {
    fn update_runnable_list(&mut self, process: &ProcessKey) {
        let Some(constants) = self.constants.as_ref().map(|value| value.snapshot()) else { return; };
        self.update_runnable_list_with_constants(process, &constants);
    }

    fn update_runnable_list_with_constants(&mut self, process: &ProcessKey,
        constants: &BroadcastConstantsState) {
        if self.process_queues.get(process).map_or(true, |queue| queue.running) { return; }
        let runnable_at = {
            let Self { records, process_queues, .. } = self;
            process_queues.get_mut(process).and_then(|queue|
                queue.next_candidate(records, None, 0, constants)).map(|value| value.2)
        };
        let position = self.runnable.iter().position(|key| key == process);
        if let Some(time) = runnable_at.filter(|time| *time != i64::MAX) {
            if let Some(position) = position {
                let previous_lower = position == 0 || self.process_queues.get(&self.runnable[position - 1])
                    .and_then(|queue| queue.runnable_at).map_or(false, |previous| previous <= time);
                let next_higher = position + 1 == self.runnable.len()
                    || self.process_queues.get(&self.runnable[position + 1])
                        .and_then(|queue| queue.runnable_at).map_or(false, |next| next >= time);
                if previous_lower && next_higher { return; }
                self.runnable.remove(position);
            }
            let position = self.runnable.iter().position(|key| self.process_queues.get(key)
                .and_then(|queue| queue.runnable_at).map_or(true, |existing| existing > time))
                .unwrap_or(self.runnable.len());
            self.runnable.insert(position, process.clone());
        } else if let Some(position) = position { self.runnable.remove(position); }
        remove_empty_queue(self, process);
    }

    fn invalidate_unblocked_queues(&mut self, record: BroadcastId, previous_beyond: usize) {
        let Some(source) = self.records.get(&record) else { return; };
        let mut changed = Vec::new();
        for (key, queue) in &mut self.process_queues {
            let unblocked = queue.urgent.iter().chain(queue.normal.iter()).chain(queue.offload.iter())
                .any(|pending| pending.record == record
                    && source.blocked_until_beyond_count[pending.index] >= 0
                    && previous_beyond <= source.blocked_until_beyond_count[pending.index] as usize
                    && !source.is_blocked(pending.index));
            if unblocked { queue.runnable_at = None; changed.push(key.clone()); }
        }
        drop(source);
        for key in changed { self.update_runnable_list(&key); }
    }

    fn set_queue_process(&mut self, process: &ProcessKey,
        app: Option<ProcessRecordReportReference>, freezable: bool,
        _constants: &BroadcastConstantsState) -> bool {
        let foreground = self.uid_foreground.contains(&(process.uid as i32));
        let Some(queue) = self.process_queues.get_mut(process) else { return false; };
        queue.set_process_and_uid_state(app, foreground, freezable)
    }

    pub(crate) fn oom_facts_for_process(&self, process: &ProcessKey) -> BroadcastOomFacts {
        let Some(queue) = self.process_queues.get(process) else {
            return BroadcastOomFacts {
                receiving: false,
                scheduling_group: super::process::SCHED_GROUP_BACKGROUND,
            };
        };
        let active = queue.active.as_ref();
        // BroadcastProcessQueue.getPreferredSchedulingGroupLocked boosts only foreground-flagged
        // work, not every urgent class (alarm and interactive broadcasts are urgent but retain the
        // background scheduling group). Pending foreground records count only when they are not
        // themselves defer-until-active, and the active record is checked separately because it
        // has already left the pending queue.
        let active_foreground = active
            .and_then(|active| self.records.get(&active.pending.record))
            .map_or(false, |record| {
                record.request.intent.flags & FLAG_RECEIVER_FOREGROUND != 0
            });
        let pending_foreground = queue
            .urgent
            .iter()
            .chain(queue.normal.iter())
            .chain(queue.offload.iter())
            .any(|pending| {
                self.records.get(&pending.record).map_or(false, |record| {
                    !record.request.options.defer_until_active
                        && record.request.intent.flags & FLAG_RECEIVER_FOREGROUND != 0
                })
            });
        BroadcastOomFacts {
            receiving: active.is_some(),
            scheduling_group: if active.is_some() && (active_foreground || pending_foreground) {
                super::process::SCHED_GROUP_DEFAULT
            } else {
                super::process::SCHED_GROUP_BACKGROUND
            },
        }
    }
}

/// Fixed identity of one active API-34 receiver timeout. It never escapes the BroadcastQueue
/// main-Handler path, and its generation prevents a stale timeout from terminalizing a later
/// delivery to the same process.
#[derive(Clone)]
struct BroadcastTimeoutTarget {
    process: ProcessKey,
    expected_process: Box<ProcessSnapshot>,
    record: BroadcastId,
    index: usize,
    generation: u64,
}

/// Source-shaped soft-timeout facts retained only until the one hard-timeout decision.
///
/// `last_cpu_delay_millis` is the exact ProcessList kernel observation made when dispatching the
/// receiver; `expected_process` is the same generation used for the second observation. Keeping
/// both in this owner-local message carrier avoids a timeout cache or a raw-PID requery.
#[derive(Clone)]
struct BroadcastSoftTimeout {
    target: BroadcastTimeoutTarget,
    expected_process: Box<ProcessSnapshot>,
    last_cpu_delay_millis: u64,
    soft_timeout_millis: u64,
    timeout_token: ObjectToken,
}

#[derive(Clone)]
enum BroadcastQueueEvent {
    ProcessFreezableChanged {
        process: ProcessServiceReference,
        // Same original queue and complete ProcessRecord/WPC root until dispatch/cancel.
        _owner: Arc<BroadcastQueueInner>,
    },
    Update,
    HealthCheck,
    TimeoutSoft(BroadcastSoftTimeout),
    TimeoutHard(BroadcastTimeoutTarget),
    RemoveBackgroundStartPrivileges {
        process: ProcessKey,
        record: BroadcastId,
    },
}

// Receiver scheduling runs policy and may fail at the caller's dispatch boundary.
// Keep it separate from completion/cleanup effects: a resultTo callback or timeout
// cancellation must not accidentally become another receiver dispatch.
enum BroadcastDispatch {
    ColdStart {
        process: ProcessKey,
        record: BroadcastId,
        index: usize,
        generation: u64,
    },
    Deliver {
        process: ProcessKey,
        record: BroadcastId,
        index: usize,
        generation: u64,
    },
}

enum BroadcastEffect {
    ResultTo {
        completed_record: Option<BroadcastId>,
        retained_record: Option<(BroadcastId, Arc<Mutex<BroadcastRecord>>)>,
        // The opaque ProcessList receipt is intentionally retained until the final/cancelled
        // delivery boundary; boxing changes only the enum layout, not that lifetime or its
        // mandatory revalidation immediately before the Binder transaction.
        result_to_app: Box<ProcessListBroadcastResultReceipt>,
        receiver: SpIBinder,
        local_callback: Option<Arc<dyn BroadcastLocalResultReceiver>>,
        delivery: Box<BroadcastDelivery>,
    },
    /// The acceptance boundary should reject this state.  Retain it as a concrete fail-closed
    /// terminal effect so a corrupted/incomplete record cannot turn a missing `resultToApp`
    /// receipt into a successful final result.
    ResultToAppReceiptMissing,
    EnqueueOomAdj {
        app: ProcessRecordReportReference,
    },
    CancelTimeout {
        token: ObjectToken,
    },
    // ReceiverList.app retires after the short AMS storage borrow ends.
    RetireReceiverApp(ProcessRecordReportReference),
}

struct BroadcastQueueDispatcher {
    inner: Weak<BroadcastQueueInner>,
}

fn broadcast_status_failure(status: Arc<binder::Status>) -> native_framework::native_handler_runtime::CallbackFailure {
    match native_framework::native_binder_death::proxy::uncaught_exception(&status) {
        Some(failure) => unsafe { native_framework::native_handler_runtime::CallbackFailure::from_uncaught(failure) },
        None => native_framework::native_handler_runtime::CallbackFailure::new(status),
    }
}

impl TypedEventDispatcher<BroadcastQueueEvent> for BroadcastQueueDispatcher {
    fn dispatch(&self, _event: BroadcastQueueEvent) {
        unreachable!("BroadcastQueue uses fallible Handler dispatch")
    }

    fn try_dispatch(&self, event: BroadcastQueueEvent)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>
    {
        let Some(inner) = self.inner.upgrade() else { return Ok(()); };
        match event {
            BroadcastQueueEvent::ProcessFreezableChanged { process, _owner } => {
                let _owner_monitor = inner.state.lock_owner();
                inner.refresh_process_queue(&process)?;
            }
            BroadcastQueueEvent::Update => return inner.handle_update().map_err(|status| {
                match native_framework::native_binder_death::proxy::uncaught_exception(&status) {
                    Some(failure) => unsafe {
                        native_framework::native_handler_runtime::CallbackFailure::from_uncaught(failure)
                    },
                    None => native_framework::native_handler_runtime::CallbackFailure::new(status),
                }
            }),
            BroadcastQueueEvent::HealthCheck => inner.health_check(),
            BroadcastQueueEvent::TimeoutSoft(timeout) => return inner.handle_timeout_soft(timeout)
                .map_err(broadcast_status_failure),
            BroadcastQueueEvent::TimeoutHard(timeout) => return inner.handle_timeout_hard(timeout),
            BroadcastQueueEvent::RemoveBackgroundStartPrivileges { process, record } =>
                inner.remove_background_start_privileges(&process, record),
        }
        Ok(())
    }
}

struct BroadcastQueueInner {
    state: SharedActivityManagerState,
    process_list: ProcessListAuthority,
    package: Arc<dyn BroadcastPackageSource>,
    users: Arc<dyn BroadcastUserSource>,
    permissions: Arc<dyn BroadcastPermissionSource>,
    compat: Arc<dyn BroadcastCompatSource>,
    delivery_policy: Arc<dyn BroadcastDeliveryPolicySource>,
    application_threads: Arc<dyn BroadcastApplicationThreadTransport>,
    oom_adjuster: Arc<dyn BroadcastOomAdjusterSource>,
    temporary_allowlist: Mutex<Option<Arc<dyn BroadcastTemporaryAllowlistSource>>>,
    anr: Mutex<Option<Arc<dyn BroadcastAnrSource>>>,
    events: Mutex<Option<TypedHandler<BroadcastQueueEvent>>>,
    // AMS MainHandler.UPDATE_TIME_ZONE, not a BroadcastQueue update or a new Handler identity.
    time_zone_updates: TypedHandler<()>,
    diagnostics: Mutex<Vec<BroadcastDiagnostic>>,
    fg_constants: Arc<BroadcastConstants>,
    bg_constants: Arc<BroadcastConstants>,
    // Original mRunning.length is allocated once in the modern queue constructor.
    // Later live settings change the soft/urgent limits, not that allocation.
    running_capacity: usize,
    // Explicit core recovery diagnostic selection only, never an installed/artifact fact.
    defer_non_core_lifecycle_receivers_for_core_diagnostic: AtomicBool,
    uid_observer: Mutex<Option<(UidObserverController, UidObserverHandle)>>,
}

struct BroadcastUidObserver {
    inner: Weak<BroadcastQueueInner>,
}

impl UidObserverCallbacks for BroadcastUidObserver {
    fn on_uid_state_changed(&self, uid: i32, proc_state: i32, _seq: i64, _capability: i32)
        -> Result<(), UidObserverCallbackFailure> {
        if let Some(inner) = self.inner.upgrade() {
            let _owner = inner.state.lock_owner();
            let queues = {
                let mut global = inner.state.lock();
                if proc_state == PROCESS_STATE_TOP { global.broadcasts.uid_foreground.insert(uid); }
                else { global.broadcasts.uid_foreground.remove(&uid); }
                let mut queues: Vec<_> = global.broadcasts.process_queues.iter()
                    .filter(|(key, _)| key.uid as i32 == uid)
                    .map(|(key, queue)| (queue.creation_order, key.clone(), queue.app.clone())).collect();
                native_framework::native_arrays::stable_sort_by(&mut queues,
                    |left, right| left.0.cmp(&right.0));
                queues
            };
            for (_, key, app) in queues {
                let freezable = app.as_ref().map_or(false, |app| app.broadcast_process_freezable());
                inner.set_queue_process(&key, app, freezable)
                    .map_err(UidObserverCallbackFailure::Unchecked)?;
            }
            inner.enqueue_update(0);
        }
        Ok(())
    }
}

struct ActivityManagerTimeZoneDispatcher {
    processes: ProcessListAuthority,
    application_threads: Arc<dyn BroadcastApplicationThreadTransport>,
}

impl TypedEventDispatcher<()> for ActivityManagerTimeZoneDispatcher {
    fn dispatch(&self, _: ()) { unreachable!("use fallible AMS time-zone dispatch") }

    fn try_dispatch(&self, (): ()) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.processes.update_time_zones(|thread|
            self.application_threads.update_time_zone(thread))
            // Shared Handler retains the actual status and releases it after its last reference;
            // no Rust unwind crosses the C ABI and a runtime failure stops this dispatch.
            .map_err(native_framework::native_handler_runtime::CallbackFailure::new)
    }
}

struct BroadcastProcessLifecycleHooks {
    inner: Weak<BroadcastQueueInner>,
}

#[derive(Clone)]
pub struct BroadcastQueueAuthority {
    inner: Arc<BroadcastQueueInner>,
}

impl BroadcastQueueAuthority {
    /// Original modern BroadcastQueue.onApplicationProblemLocked. ReceiverList
    /// unregister belongs to ProcessReceiverRecord death cleanup, not this call.
    /// BroadcastQueueModernImpl.onApplicationProblemLocked uses queue cleanup,
    /// not ReceiverList unregistration (which belongs to application death).
    pub fn on_application_problem(&self, process: &super::process::ProcessAnrReference)
        -> Result<(), CallbackFailure> {
        let _owner = self.inner.state.lock_owner();
        let record = process.report_reference();
        let key = record.key();
        let (same_queue, clear_cold) = {
            let mut global = self.inner.state.lock();
            let same = global.broadcasts.process_queues.get(key).and_then(|queue| queue.app.as_ref())
                .map_or(false, |app| app.same_record(&record));
            let cold = same && global.broadcasts.pending_cold_start.as_ref() == Some(key);
            if cold { global.broadcasts.pending_cold_start = None; }
            (same, cold)
        };
        if clear_cold { self.inner.enqueue_update_original(0)?; }
        if !same_queue { return Ok(()); }
        self.inner.set_queue_process(key, None, false)?;
        let effects = {
            let mut global = self.inner.state.lock();
            let active = global.broadcasts.process_queues.get(key)
                .and_then(|queue| queue.active.clone());
            active.map_or_else(Vec::new, |active| complete_active_with_result_locked(
                &mut global.broadcasts, key, active, DeliveryState::Failure,
                "onApplicationCleanupLocked".to_owned(), None))
        };
        self.inner.execute_effects(effects).map_err(broadcast_status_failure)?;
        let mut did_something = false;
        // BroadcastProcessQueue.forEachMatchingBroadcast visits normal, urgent,
        // then offload. Each consumer completes before its membership is removed.
        for class in [QueueClass::Normal, QueueClass::Urgent, QueueClass::Offload] {
            loop {
                let selected = {
                    let global = self.inner.state.lock();
                    let state = &global.broadcasts;
                    state.process_queues.get(key).and_then(|queue| queue.queue(class).iter()
                        .find(|pending| state.records.get(&pending.record).map_or(false, |record|
                            record.receivers[pending.index].is_registered())).copied())
                };
                let Some(pending) = selected else { break; };
                let effects = {
                    let mut global = self.inner.state.lock();
                    finish_record_receiver_locked(&mut global.broadcasts, pending.record,
                        pending.index, DeliveryState::Skipped,
                        "mBroadcastConsumerSkip".to_owned(), None)
                };
                self.inner.execute_effects(effects).map_err(broadcast_status_failure)?;
                if let Some(queue) = self.inner.state.lock().broadcasts.process_queues.get_mut(key) {
                    queue.queue_mut(class).retain(|item|
                        item.record != pending.record || item.index != pending.index);
                }
                did_something = true;
            }
        }
        let empty = self.inner.state.lock().broadcasts.process_queues.get(key)
            .map_or(true, |queue| queue.pending_count() == 0);
        if did_something || empty {
            self.inner.update_runnable_list(key)?;
            self.inner.enqueue_update_original(0)?;
        }
        Ok(())
    }
    /// SystemServer selects this once from its existing core-recovery diagnostic profile,
    /// before publishing the queue. Only the explicitly authorized component/action pairs are
    /// excluded; other entry points and normal products retain their original selection.
    pub fn defer_non_core_lifecycle_receivers_for_core_diagnostic(&self) {
        self.inner.defer_non_core_lifecycle_receivers_for_core_diagnostic.store(true, AtomicOrdering::Release);
    }

    /// Original modern queue H7 replacement, with Message.obj's same record identity.
    pub fn on_process_freezable_changed(&self, record: &ProcessRecordReportReference)
        -> Result<(), CallbackFailure> {
        let process = record.retained_service_reference()?;
        let events = lock_unpoisoned(&self.inner.events).clone()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let token = process.oom_message_object_token();
        match events.handler().remove_messages_with_token(7, Some(token)) {
            Ok(_) => {},
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) => return Err(error),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        match events.send(BroadcastQueueEvent::ProcessFreezableChanged { process,
            _owner: self.inner.clone() }, MessageOptions { what: 7,
                object_token: Some(token), ..MessageOptions::default() }) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        process_list: ProcessListAuthority,
        activity_manager_main_handler: &Handler,
        package: Arc<dyn BroadcastPackageSource>,
        users: Arc<dyn BroadcastUserSource>,
        permissions: Arc<dyn BroadcastPermissionSource>,
        compat: Arc<dyn BroadcastCompatSource>,
        delivery_policy: Arc<dyn BroadcastDeliveryPolicySource>,
        application_threads: Arc<dyn BroadcastApplicationThreadTransport>,
        oom_adjuster: Arc<dyn BroadcastOomAdjusterSource>,
    ) -> Result<Self, String> {
        let state = process_list.shared_state();
        let fg_constants = BroadcastConstants::new(true)?;
        let bg_constants = BroadcastConstants::new(false)?;
        let initial_constants = fg_constants.snapshot();
        let running_capacity = initial_constants.max_running_process_queues
            + initial_constants.extra_running_urgent_process_queues;
        state.lock().broadcasts.constants = Some(fg_constants.clone());
        let time_zone_updates = activity_manager_main_handler.typed(Arc::new(
            ActivityManagerTimeZoneDispatcher {
                processes: process_list.clone(),
                application_threads: application_threads.clone(),
            },
        ));
        let inner = Arc::new(BroadcastQueueInner {
            state,
            process_list,
            package,
            users,
            permissions,
            compat,
            delivery_policy,
            application_threads,
            oom_adjuster,
            temporary_allowlist: Mutex::new(None),
            anr: Mutex::new(None),
            events: Mutex::new(None),
            time_zone_updates,
            diagnostics: Mutex::new(Vec::new()),
            fg_constants,
            bg_constants,
            running_capacity,
            defer_non_core_lifecycle_receivers_for_core_diagnostic: AtomicBool::new(false),
            uid_observer: Mutex::new(None),
        });
        // Original mLocalHandler is distinct from inherited mHandler, on its same Looper.
        let local_handler = activity_manager_main_handler.create_handler(false, false);
        *lock_unpoisoned(&inner.events) = Some(local_handler.typed(Arc::new(
            BroadcastQueueDispatcher {
                inner: Arc::downgrade(&inner),
            },
        )));
        inner
            .process_list
            .install_lifecycle_hooks(Arc::new(BroadcastProcessLifecycleHooks {
                inner: Arc::downgrade(&inner),
            }));
        Ok(Self { inner })
    }

    /// Constants portion of BroadcastQueueModernImpl.start, in foreground/background order.
    /// The lifecycle must still complete UID observer and health-check registration.
    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)]
    pub fn start_observers(&self, settings: NativeBroadcastSettingsClient,
        service: Arc<dyn ContentObserverServiceEndpoint>, config: SystemServerDeviceConfig,
        handler: &Handler, target_sdk: i32, uid_observers: UidObserverController,
        uncaught: fn(&str) -> !) -> Result<(), String> {
        self.inner.fg_constants.start_observing(settings.clone(), service.clone(),
            config.clone(), handler, target_sdk, uncaught)?;
        self.inner.bg_constants.start_observing(settings, service, config,
            handler, target_sdk, uncaught)?;
        let handle = uid_observers.register(Arc::new(BroadcastUidObserver {
            inner: Arc::downgrade(&self.inner),
        }), UidObserverConfig {
            calling_uid: 1000,
            calling_package: Some("android".to_owned()),
            which: UID_OBSERVER_PROCSTATE,
            cutpoint: PROCESS_STATE_TOP,
            can_interact_across_users: true,
            uids: None,
        }).map_err(|error| format!("registering BroadcastQueue UID observer: {error:?}"))?;
        *lock_unpoisoned(&self.inner.uid_observer) = Some((uid_observers, handle));
        self.inner.schedule_health_check(0);
        Ok(())
    }

    /// Advances AMS's real `mProcessesReady` gate once at the matching SystemServer phase.
    pub fn mark_processes_ready(&self) -> Result<(), String> {
        self.inner.process_list.mark_processes_ready()
    }

    pub fn processes_ready(&self) -> bool {
        self.inner.process_list.processes_ready()
    }

    /// Invoked by AMS `finishBooting()` after successful phase-1000 dispatch.
    pub fn start_processes_on_hold(&self) -> Result<usize, CallbackFailure> {
        self.inner.process_list.start_processes_on_hold()
    }

    /// Attaches D06's one real power/freezer policy edge. The source is immutable after attach so
    /// an accepted BroadcastRecord cannot lose its allowlist authority before delivery.
    pub fn attach_temporary_allowlist_source(
        &self,
        source: Arc<dyn BroadcastTemporaryAllowlistSource>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.temporary_allowlist);
        if slot.is_some() {
            return Err("broadcast temporary-allowlist source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    /// Attaches the one AMS/AnrHelper receiver-timeout consumer before the queue is published.
    /// The route is immutable so an accepted record cannot lose its terminal ANR effect.
    pub fn attach_anr_source(&self, source: Arc<dyn BroadcastAnrSource>) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.anr);
        if slot.is_some() {
            return Err("broadcast ANR source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    pub fn register_receiver(
        &self,
        caller: &BroadcastCaller,
        caller_record: &ProcessRecordReportReference,
        caller_thread: Option<&SpIBinder>,
        ipc_uid: u32,
        mut registration: ReceiverRegistration,
        registration_owner: parking_lot::ReentrantMutexGuard<'_, ()>,
    ) -> Result<Option<(Intent, BroadcastPayload)>, BroadcastError> {
        if caller.uid != SYSTEM_UID
            && registration.package_name != "android"
            && !caller_record.has_package(&registration.package_name)
        {
            return Err(BroadcastError::CallerPackageMismatch(
                registration.package_name,
            ));
        }
        // AMS.isInstantApp(callerApp,...): core UIDs return before reading info;
        // otherwise read this same selected record, not a fresh Package query.
        let caller_instant_app = caller.uid % PER_USER_RANGE >= FIRST_APPLICATION_UID
            && caller_record.is_instant_app();
        registration.user_id = self
            .inner
            .users
            .handle_incoming_user(
                caller.pid,
                caller.uid,
                registration.user_id,
                true,
                IncomingUserMode::FullOnly,
                Some(&registration.package_name),
            )
            .map_err(BroadcastError::User)?;

        // IntentFilter.SYSTEM_LOW/HIGH_PRIORITY; use the original core callerApp UID.
        let priority = registration.filter.priority;
        if caller.uid % PER_USER_RANGE < FIRST_APPLICATION_UID && priority > -1000 && priority < 1000 {
            for action in registration.filter.actions.iter() {
                if action.starts_with("android.intent.action.USER_")
                    || action.starts_with("android.intent.action.PACKAGE_")
                    || action.starts_with("android.intent.action.UID_")
                    || action.starts_with("android.intent.action.EXTERNAL_")
                    || action.starts_with("android.bluetooth.") {
                    // Original DEBUG_BROADCAST is false. Nonzero app priorities are preserved.
                    if priority == 0 { registration.filter.priority = 1000; }
                    break;
                }
            }
        }

        // ActivityManager treats an actionless filter as containing one null action; Package's
        // protected-broadcast query is false for that value. It must not bypass the explicit
        // exported-state requirement.
        // This Package source is the in-process snapshot authority. Its String errors are
        // Native snapshot failures, not RemoteException; preserve those errors unchanged.
        let mut only_protected = true;
        if registration.filter.actions.is_empty() {
            only_protected = self.inner.package.is_protected_broadcast(None)
                .map_err(BroadcastError::Package)?;
        } else {
            for action in registration.filter.actions.iter() {
                if only_protected {
                    only_protected = self.inner.package.is_protected_broadcast(Some(action))
                        .map_err(BroadcastError::Package)?;
                }
            }
        }
        // This original branch tests Binder.getCallingUid(), not callerApp.info.uid.
        // The Native SDK-sandbox policy owner is not connected; do not silently admit it
        // by replacing the IPC identity with the selected system callerApp.
        if native_framework::native_process_uid::is_sdk_sandbox_uid(ipc_uid as i32) {
            return Err(BroadcastError::Original(Arc::new(
                native_framework::native_binder_death::failure::callback_failure_to_status(
                    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                        "NativeBoundary: SDK sandbox receiver registration policy is not paired"))))));
        }
        let explicit_export = registration.flags & (RECEIVER_EXPORTED | RECEIVER_NOT_EXPORTED);
        if explicit_export == (RECEIVER_EXPORTED | RECEIVER_NOT_EXPORTED) {
            return Err(BroadcastError::InvalidReceiverFlags);
        }
        let requires_explicit = self
            .inner
            .compat
            .dynamic_receiver_requires_explicit_export(caller.uid)
            .map_err(BroadcastError::Compat)?;
        if registration.flags & RECEIVER_VISIBLE_TO_INSTANT_APPS != 0
            && registration.flags & RECEIVER_NOT_EXPORTED != 0
            && requires_explicit
        {
            return Err(BroadcastError::InvalidReceiverFlags);
        }
        if !only_protected
            && registration.callback.is_some()
            && explicit_export == 0
            && requires_explicit
        {
            return Err(BroadcastError::ExplicitExportRequired(
                registration.package_name,
            ));
        }
        if explicit_export == 0 {
            registration.flags |= RECEIVER_EXPORTED;
        }

        // Original first synchronized(AMS) section covers callerApp lookup through these
        // Package/User/Compat decisions, with no Rust data loan across their calls.
        drop(registration_owner);
        // The second original section rechecks that same callerApp/thread before insertion.
        // A concurrent death/unregister must never leave an empty ReceiverList.
        let (returned_sticky, needs_update) = {
            let mut global = self.inner.state.lock();
            let matching_stickies = collect_matching_stickies_locked(
                &global.broadcasts,
                caller.uid,
                &registration.filter,
            )
            .into_iter()
            .filter(|sticky| {
                !caller_instant_app
                    || sticky.request.intent.flags & FLAG_RECEIVER_VISIBLE_TO_INSTANT_APPS != 0
            })
            .collect::<Vec<_>>();
            let first_matching_sticky = matching_stickies.first().map(|sticky| {
                (
                    sticky.request.intent.clone(),
                    sticky.request.payload.clone(),
                )
            });
            let Some(callback) = registration.callback.clone() else {
                return Ok(first_matching_sticky);
            };
            // Original callerApp is the retained object, even after name/PID-map removal.
            // This existing reader only returns that same record's live getThread field.
            let same_thread = caller_record.application_thread_for_oom().as_ref()
                .map_or(false, |thread| Some(thread) == caller_thread);
            if !same_thread { return Ok(None); }
            let exported = registration.flags & RECEIVER_EXPORTED != 0;
            let returned_sticky = matching_stickies
                .iter()
                .find(|sticky| {
                    exported
                        || sticky.original_calling_uid == caller.uid
                        || can_access_unexported_components(sticky.original_calling_uid)
                })
                .map(|sticky| {
                    (
                        sticky.request.intent.clone(),
                        sticky.request.payload.clone(),
                    )
                });
            let global: &mut ActivityManagerState = &mut global;
            let processes = &global.processes;
            let state = &mut global.broadcasts;
            let existing = state.receivers.get(&callback);
            let receiver_exists = existing.is_some();
            if let Some(existing) = existing {
                if existing.uid != caller.uid {
                    return Err(BroadcastError::ReceiverIdentityMismatch(format!(
                        "Receiver requested to register for uid {} was previously registered for uid {} callerPackage is {}",
                        caller.uid, existing.uid, registration.package_name)));
                } else if existing.pid != caller.pid {
                    return Err(BroadcastError::ReceiverIdentityMismatch(format!(
                        "Receiver requested to register for pid {} was previously registered for pid {} callerPackage is {}",
                        caller.pid, existing.pid, registration.package_name)));
                } else if existing.user_id != registration.user_id {
                    return Err(BroadcastError::ReceiverIdentityMismatch(format!(
                        "Receiver requested to register for user {} was previously registered for user {} callerPackage is {}",
                        registration.user_id, existing.user_id, registration.package_name)));
                }
            } else {
                // API-34 limits ReceiverList objects, not the number of IntentFilter entries
                // attached to each object. A shared callback may register many distinct filters
                // without consuming another receiver slot.
                let total = state
                    .receivers
                    .values()
                    .filter(|receiver| receiver.app.same_record(caller_record))
                    .count();
                if total >= MAX_RECEIVERS_ALLOWED_PER_APP {
                    return Err(BroadcastError::TooManyReceivers {
                        pid: caller.pid,
                        package_name: registration.package_name,
                    });
                }
            }
            let duplicate = existing.map_or(false, |existing| {
                existing.filters.iter().any(|id| {
                    state
                        .filters
                        .get(id)
                        .map_or(false, |filter| filter.filter == registration.filter)
                })
            });
            // AMS constructs a fresh BroadcastFilter even for a duplicate registration and uses
            // that exact object for initial sticky delivery. Keep a transient identity for that
            // delivery while leaving the resolver and ReceiverList unchanged.
            let filter_id = next_filter_id(state)?;
            if !receiver_exists {
                state.receivers.insert(
                    callback.clone(),
                    ReceiverListRecord {
                        pid: caller.pid,
                        uid: caller.uid,
                        user_id: registration.user_id,
                        filters: Vec::new(),
                        app: caller_record.clone(),
                    },
                );
            }
            let receiver_app = &state.receivers.get(&callback)
                .expect("ReceiverList inserted in the same locked commit disappeared").app;
            let filter_record = RegisteredFilterRecord {
                receiver: callback.clone(),
                filter: registration.filter,
                package_name: registration.package_name,
                feature_id: registration.feature_id,
                receiver_id: registration.receiver_id,
                required_permission: registration.required_permission,
                user_id: registration.user_id,
                instant_app: caller_instant_app,
                visible_to_instant_app: registration.flags & RECEIVER_VISIBLE_TO_INSTANT_APPS != 0,
                exported: registration.flags & RECEIVER_EXPORTED != 0,
                process: receiver_app.key().clone(),
                pid: caller.pid,
                start_seq: receiver_app.start_seq(),
                uid: caller.uid,
            };
            if !duplicate {
                state.filters.insert(filter_id, filter_record.clone());
                state
                    .receivers
                    .get_mut(&callback)
                    .expect("ReceiverList inserted in the same locked commit disappeared")
                    .filters
                    .push(filter_id);
            }
            let has_matching_stickies = !matching_stickies.is_empty();
            for sticky in matching_stickies {
                enqueue_broadcast_locked(
                    state,
                    processes,
                    BroadcastCaller {
                        pid: -1,
                        uid: sticky.original_calling_uid,
                        process: None,
                        package_name: None,
                        feature_id: None,
                        instant_app: false,
                        instrumented: false,
                        system: true,
                    },
                    sticky.initial_delivery_request(),
                    vec![filter_record.target(filter_id)],
                    None,
                    None,
                    true,
                )?;
            }
            (returned_sticky, !duplicate || has_matching_stickies)
        };
        if needs_update {
            self.inner.enqueue_update(0);
        }
        Ok(returned_sticky)
    }

    pub fn unregister_receiver(
        &self,
        receiver: &SpIBinder,
    ) -> Result<(), BroadcastError> {
        let effects = {
            let mut global = self.inner.state.lock();
            let state = &mut global.broadcasts;
            if !state.receivers.contains_key(receiver) { return Ok(()); }
            // Same original ReceiverList/filter removal and active-delivery completion.
            // No current Binder caller is substituted for the registering callerApp.
            remove_receiver_locked(state, receiver)
        };
        self.inner.execute_effects(effects).map_err(BroadcastError::Original)?;
        self.inner.enqueue_update(0);
        Ok(())
    }

    pub fn send_broadcast(
        &self,
        caller: &BroadcastCaller,
        request: BroadcastRequest,
    ) -> Result<BroadcastSendDisposition, BroadcastError> {
        self.send_broadcast_internal(
            caller,
            request,
            BroadcastSendContext {
                real_caller: (caller.pid, caller.uid),
                broadcast_allow_list: None,
                validate_live_caller: true,
                result_to_app: None,
                local_result_to: None,
                require_explicit_manifest_receiver: false,
            },
        )
    }

    /// Native `broadcastIntent` request carrying Package's AppsFilter projection for one user.
    /// Supplying a list can only remove application-space recipients; core UIDs remain eligible.
    pub fn send_broadcast_with_allow_list(
        &self,
        caller: &BroadcastCaller,
        request: BroadcastRequest,
        broadcast_allow_list: Option<BroadcastAllowList>,
    ) -> Result<BroadcastSendDisposition, BroadcastError> {
        self.send_broadcast_internal(
            caller,
            request,
            BroadcastSendContext {
                real_caller: (caller.pid, caller.uid),
                broadcast_allow_list,
                validate_live_caller: true,
                result_to_app: None,
                local_result_to: None,
                require_explicit_manifest_receiver: false,
            },
        )
    }

    /// Public API-34 `broadcastIntentWithFeature` path when the caller requested a final result.
    ///
    /// ActivityManager's Binder ingress derives this receipt from the exact caller
    /// `IApplicationThread`; BroadcastQueue never manufactures it from PID, UID, package, or the
    /// result receiver Binder.  The receipt is retained and revalidated by ProcessList at the
    /// final-result transaction, matching `BroadcastRecord.resultToApp`.
    pub fn send_broadcast_with_allow_list_and_result_to_app(
        &self,
        caller: &BroadcastCaller,
        request: BroadcastRequest,
        broadcast_allow_list: Option<BroadcastAllowList>,
        result_to_app: ProcessListBroadcastResultReceipt,
    ) -> Result<BroadcastSendDisposition, BroadcastError> {
        if request.result_to.is_none() {
            return Err(BroadcastError::PendingIntentResultProcessNotReady);
        }
        self.send_broadcast_internal(
            caller,
            request,
            BroadcastSendContext {
                real_caller: (caller.pid, caller.uid),
                broadcast_allow_list,
                validate_live_caller: true,
                result_to_app: Some(result_to_app),
                local_result_to: None,
                require_explicit_manifest_receiver: false,
            },
        )
    }

    /// PendingIntentController dispatches with the retained creator identity after clearing the
    /// current sender Binder identity. The creator process is intentionally not required to be
    /// alive. A finished receiver remains rejected until the AMS ingress supplies its current
    /// sender application-thread's generation-bound `resultToApp` receipt.
    pub fn send_broadcast_from_pending_intent(
        &self,
        caller: &BroadcastCaller,
        request: BroadcastRequest,
        real_caller: (i32, u32),
    ) -> Result<BroadcastSendDisposition, BroadcastError> {
        if request.result_to.is_some() {
            // ActivityManagerInternal.broadcastIntentInPackage resolves resultToThread to the
            // exact ProcessRecord and stores it in BroadcastRecord.resultToApp. The current
            // PendingIntent attachment supplies only IIntentReceiver; delivering it directly
            // would bypass IApplicationThread ordering, OOM/freezer policy and generation
            // revalidation. Refuse this incomplete route until ProcessList supplies that receipt.
            return Err(BroadcastError::PendingIntentResultProcessNotReady);
        }
        self.send_broadcast_internal(
            caller,
            request,
            BroadcastSendContext {
                real_caller,
                broadcast_allow_list: None,
                validate_live_caller: false,
                result_to_app: None,
                local_result_to: None,
                require_explicit_manifest_receiver: false,
            },
        )
    }

    /// API-34 `ActivityManagerInternal.broadcastIntentInPackage` path for a PendingIntent
    /// finished receiver. The caller-facing AMS ingress resolves the raw
    /// `IApplicationThread resultToThread` through ProcessList before calling this method; this
    /// queue retains only that opaque receipt beside `resultTo`.
    pub fn send_broadcast_from_pending_intent_with_result_to_app(
        &self,
        caller: &BroadcastCaller,
        request: BroadcastRequest,
        real_caller: (i32, u32),
        result_to_app: ProcessListBroadcastResultReceipt,
    ) -> Result<BroadcastSendDisposition, BroadcastError> {
        if request.result_to.is_none() {
            // A receipt must not become an ambient process capability when the source request
            // did not supply an IIntentReceiver to consume it.
            return Err(BroadcastError::PendingIntentResultProcessNotReady);
        }
        self.send_broadcast_internal(
            caller,
            request,
            BroadcastSendContext {
                real_caller,
                broadcast_allow_list: None,
                validate_live_caller: false,
                result_to_app: Some(result_to_app),
                local_result_to: None,
                require_explicit_manifest_receiver: false,
            },
        )
    }

    /// Process-local `Context.sendBroadcastAsUser` path used by a system-server owner after it
    /// clears the incoming Binder identity. The broadcast still traverses the one AMS queue and
    /// every Package/Permission/AppOps/User delivery gate; only app-process caller validation is
    /// inapplicable because this process is the authority host itself.
    pub fn send_broadcast_from_system_server(
        &self,
        request: BroadcastRequest,
    ) -> Result<BroadcastSendDisposition, BroadcastError> {
        self.send_broadcast_from_system_server_internal(request, None, None, false, None)
    }

    /// ActivityManagerInternal.broadcastCloseSystemDialogs delivers to registered
    /// receivers under the original AMS monitor with the close reason's group key.
    #[cfg(target_os = "android")]
    pub fn broadcast_close_system_dialogs(&self, reason: &str)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        const ACTION: &str = "android.intent.action.CLOSE_SYSTEM_DIALOGS";
        let mut intent = Intent::with_action(ACTION);
        intent.flags = FLAG_RECEIVER_REGISTERED_ONLY | FLAG_RECEIVER_FOREGROUND;
        intent.extra_reason = Some(Some(reason.to_owned()));
        let request = BroadcastRequest {
            intent,
            payload: BroadcastPayload::default(),
            payload_filter: None,
            resolved_type: None,
            required_permissions: Vec::new(),
            excluded_permissions: Vec::new(),
            excluded_packages: Vec::new(),
            app_op: None,
            options: BroadcastOptions {
                defer_until_active: true,
                delivery_group_policy: BroadcastDeliveryGroupPolicy::MostRecent,
                delivery_group_matching_namespace: Some(ACTION.to_owned()),
                delivery_group_matching_key: Some(reason.to_owned()),
                ..BroadcastOptions::default()
            },
            result_to: None,
            initial_result: BroadcastResult::default(),
            ordered: false,
            sticky: false,
            user_id: USER_ALL,
            timeout_exempt: false,
            share_identity: false,
            background_start_privileges: BackgroundStartPrivileges::None,
        };
        let caller = BroadcastCaller {
            pid: -1,
            uid: SYSTEM_UID,
            process: None,
            package_name: None,
            feature_id: None,
            instant_app: false,
            instrumented: false,
            system: true,
        };
        let _ams = self.inner.state.lock_owner();
        self.send_broadcast_internal(&caller, request, BroadcastSendContext {
            real_caller: (binder::ThreadState::get_calling_pid(), binder::ThreadState::get_calling_uid()),
            broadcast_allow_list: None,
            validate_live_caller: false,
            result_to_app: None,
            local_result_to: None,
            require_explicit_manifest_receiver: false,
        }).map(|_| ()).map_err(native_framework::native_handler_runtime::CallbackFailure::new)
    }

    /// AMS.LocalService.broadcastIntent's no-result/no-options overload. Unlike Context's
    /// system-server sender, the original caller package is null and both caller identities
    /// are captured under AMS before clearCallingIdentity. Package supplies no caller facts.
    pub fn broadcast_intent_from_local_service(&self, intent: Intent,
        required_permissions: Vec<String>, user_id: i32, app_id_allow_list: Option<Vec<i32>>)
        -> Result<BroadcastSendDisposition, BroadcastError> {
        self.broadcast_intent_with_payload_from_local_service(intent, BroadcastPayload::default(), None,
            required_permissions, user_id, app_id_allow_list)
    }

    /// AMS.LocalService.broadcastIntent's owner payload and receiver-specific extras overload.
    pub fn broadcast_intent_with_payload_from_local_service(&self, mut intent: Intent,
        payload: BroadcastPayload, payload_filter: Option<Arc<dyn BroadcastPayloadFilter>>,
        required_permissions: Vec<String>, user_id: i32, app_id_allow_list: Option<Vec<i32>>)
        -> Result<BroadcastSendDisposition, BroadcastError> {
        let _ams = self.inner.state.lock_owner();
        // The selected PackageChanged Intent has BEFORE_BOOT and no file descriptors. For
        // an unselected premature Intent the original Slog diagnostic still needs actual
        // Intent.toString; explicitly stop there instead of accepting a system caller.
        if !self.inner.process_list.processes_ready()
            && intent.flags & (FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT
                | FLAG_RECEIVER_REGISTERED_ONLY) == 0 {
            let failure = native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "verifyBroadcastLocked's premature Intent.toString diagnostic is not paired"));
            return Err(BroadcastError::Original(Arc::new(
                native_framework::native_binder_death::failure::callback_failure_with_status(
                    failure, binder::Status::from(binder::StatusCode::INVALID_OPERATION)))));
        }
        if intent.flags & FLAG_RECEIVER_BOOT_UPGRADE != 0 {
            let message: Vec<u16> = "Can't use FLAG_RECEIVER_BOOT_UPGRADE here".to_utf16_vec();
            let failure = native_throwable_sdk::illegal_argument_message(Some(&message));
            return Err(BroadcastError::Original(Arc::new(
                native_framework::native_binder_death::failure::callback_failure_with_status(
                    failure, binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                        Some("Can't use FLAG_RECEIVER_BOOT_UPGRADE here"))))));
        }
        if intent.flags & FLAG_RECEIVER_FROM_SHELL != 0
            && !matches!(native_framework::native_binder_process::BinderTransactionContext::capture()
                .calling_uid(), ROOT_UID | SHELL_UID) {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "ActivityManager", &format!("Removing FLAG_RECEIVER_FROM_SHELL because caller is UID {}",
                    native_framework::native_binder_process::BinderTransactionContext::capture().calling_uid()));
            intent.flags &= !FLAG_RECEIVER_FROM_SHELL;
        }
        let transaction = native_framework::native_binder_process::BinderTransactionContext::capture();
        let caller = BroadcastCaller {
            pid: transaction.calling_pid(), uid: transaction.calling_uid(),
            process: None, package_name: None, feature_id: None, instant_app: false,
            instrumented: false,
            system: matches!(transaction.calling_uid() % 100_000,
                0 | 1000 | 1001 | 1002 | 1027 | 1068 | 1073),
        };
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        self.send_broadcast_internal(&caller, BroadcastRequest {
            intent, payload, payload_filter,
            resolved_type: None, required_permissions, excluded_permissions: Vec::new(),
            excluded_packages: Vec::new(), app_op: None, options: BroadcastOptions::default(),
            result_to: None, initial_result: BroadcastResult::default(), ordered: false,
            sticky: false, user_id, timeout_exempt: false, share_identity: false,
            background_start_privileges: BackgroundStartPrivileges::None,
        }, BroadcastSendContext {
            real_caller: (caller.pid, caller.uid),
            broadcast_allow_list: app_id_allow_list,
            validate_live_caller: false, result_to_app: None, local_result_to: None,
            require_explicit_manifest_receiver: false,
        })
    }

    /// Original AMS BatteryCallback.batterySendBroadcast. This is not a Context broadcast:
    /// callerApp/package/feature are null, callingPid is -1, and Binder identity is not cleared.
    /// The incoming Intent retains BatteryStats' flags; the ordinary queue owns all delivery.
    pub fn send_broadcast_from_battery_stats(
        &self,
        intent: Intent,
    ) -> Result<BroadcastSendDisposition, BroadcastError> {
        let _ams = self.inner.state.lock_owner();
        let transaction = native_framework::native_binder_process::BinderTransactionContext::capture();
        let caller = BroadcastCaller {
            pid: -1, uid: SYSTEM_UID, process: None, package_name: None, feature_id: None,
            instant_app: false, instrumented: false, system: true,
        };
        self.send_broadcast_internal(&caller, BroadcastRequest {
            intent, payload: BroadcastPayload::default(), payload_filter: None, resolved_type: None,
            required_permissions: Vec::new(), excluded_permissions: Vec::new(),
            excluded_packages: Vec::new(), app_op: None, options: BroadcastOptions::default(),
            result_to: None, initial_result: BroadcastResult::default(), ordered: false,
            sticky: false, user_id: USER_ALL, timeout_exempt: false, share_identity: false,
            background_start_privileges: BackgroundStartPrivileges::None,
        }, BroadcastSendContext {
            real_caller: (transaction.calling_pid(), transaction.calling_uid()),
            broadcast_allow_list: None, validate_live_caller: false, result_to_app: None,
            local_result_to: None, require_explicit_manifest_receiver: false,
        })
    }

    /// AMS.LocalService.broadcastGlobalConfigurationChanged. All sends share the original
    /// AMS monitor; retain null caller/package, SYSTEM_UID and the live Binder real caller.
    pub fn broadcast_global_configuration_changed(
        &self, changes: i32, init_locale: bool,
        boot_time_allowlist_duration: impl FnOnce() -> i64,
    ) -> Result<(), BroadcastError> {
        let _ams = self.inner.state.lock_owner();
        let send = |action: &str, flags, required_permissions, options| {
            let transaction = native_framework::native_binder_process::BinderTransactionContext::capture();
            let result = self.send_broadcast_from_system_server_internal(BroadcastRequest {
                intent: Intent { action: Some(action.to_owned()), flags, ..Intent::default() },
                payload: BroadcastPayload::default(), payload_filter: None, resolved_type: None,
                required_permissions, excluded_permissions: Vec::new(),
                excluded_packages: Vec::new(), app_op: None, options,
                result_to: None, initial_result: BroadcastResult::default(), ordered: false,
                sticky: false, user_id: USER_ALL, timeout_exempt: false, share_identity: false,
                background_start_privileges: BackgroundStartPrivileges::None,
            }, None, None, false,
                Some((transaction.calling_pid(), transaction.calling_uid())));
            // broadcastIntentLocked returns these result codes; LocalService ignores them.
            match result {
                Ok(_) | Err(BroadcastError::UserStopped(_))
                    | Err(BroadcastError::StickyCantHavePermission) => Ok(()),
                Err(error) => Err(error),
            }
        };
        let mut options = native_framework::native_broadcast_options::BroadcastOptions::make_basic();
        options.set_delivery_group_policy(1).set_deferral_policy(2);
        send("android.intent.action.CONFIGURATION_CHANGED",
            FLAG_RECEIVER_REGISTERED_ONLY | FLAG_RECEIVER_REPLACE_PENDING
                | FLAG_RECEIVER_FOREGROUND | FLAG_RECEIVER_VISIBLE_TO_INSTANT_APPS,
            Vec::new(), options.snapshot().expect("MOST_RECENT needs no merger").into())?;

        // ActivityInfo.CONFIG_LOCALE and CONFIG_DENSITY; no other configuration fields
        // participate in the original locale/split broadcast predicates.
        const CONFIG_LOCALE: i32 = 0x0004;
        const CONFIG_DENSITY: i32 = 0x1000;
        if changes & CONFIG_LOCALE != 0 {
            let mut flags = 0x0000_0800 // Intent.FLAG_RECEIVER_OFFLOAD_FOREGROUND
                | FLAG_RECEIVER_INCLUDE_BACKGROUND | FLAG_RECEIVER_VISIBLE_TO_INSTANT_APPS;
            if init_locale || !self.inner.process_list.processes_ready() {
                flags |= FLAG_RECEIVER_REGISTERED_ONLY;
            }
            let mut options = native_framework::native_broadcast_options::BroadcastOptions::make_basic();
            options.set_temporary_app_allowlist(boot_time_allowlist_duration(),
                0, 206, Some("")); // FGS_ALLOWED, REASON_LOCALE_CHANGED
            options.set_delivery_group_policy(1).set_deferral_policy(2);
            send("android.intent.action.LOCALE_CHANGED", flags, Vec::new(),
                options.snapshot().expect("MOST_RECENT needs no merger").into())?;
        }
        if !init_locale && changes & (CONFIG_LOCALE | CONFIG_DENSITY) != 0 {
            send("android.intent.action.SPLIT_CONFIGURATION_CHANGED",
                FLAG_RECEIVER_REPLACE_PENDING | FLAG_RECEIVER_INCLUDE_BACKGROUND,
                vec!["android.permission.INSTALL_PACKAGES".to_owned()],
                BroadcastOptions::default())?;
        }
        Ok(())
    }

    /// AppHibernationService's original in-process IActivityManager.broadcastIntentWithFeature
    /// call supplies null caller and callingFeatureId after clearing Binder identity. The
    /// normal Context helper above would attribute `android` as callingPackage instead; keep
    /// this exact null-package system UID entry while reusing the same AMS queue/policy owner.
    pub fn send_broadcast_from_app_hibernation(
        &self,
        request: BroadcastRequest,
    ) -> Result<BroadcastSendDisposition, BroadcastError> {
        let pid = i32::try_from(std::process::id()).map_err(|_| BroadcastError::Permission(
            "system_server PID exceeds Android's signed range".to_owned()))?;
        self.send_broadcast_from_system_server_internal(
            request, None, None, false, Some((pid, SYSTEM_UID)))
    }

    /// Package/SystemServer counterpart of `send_broadcast_with_allow_list`.
    ///
    /// Package calls this once per concrete user with the corresponding AppsFilter appId vector;
    /// AMS owns only transport and recipient filtering and never derives the list itself.
    pub fn send_broadcast_from_system_server_with_allow_list(
        &self,
        request: BroadcastRequest,
        broadcast_allow_list: Option<BroadcastAllowList>,
    ) -> Result<BroadcastSendDisposition, BroadcastError> {
        self.send_broadcast_from_system_server_internal(request, broadcast_allow_list, None, false, None)
    }

    /// Sends one owner-composed opaque payload to exactly one manifest component under the
    /// system_server identity. A zero or ambiguous Package result is an acceptance failure, so
    /// the calling owner can invalidate any callback token associated with the request.
    pub fn send_explicit_broadcast_from_system_server(
        &self,
        request: ExplicitSystemBroadcastRequest,
    ) -> Result<BroadcastSendDisposition, BroadcastError> {
        if request.action.is_empty() {
            return Err(BroadcastError::InvalidExplicitBroadcast(
                "action is empty".to_owned(),
            ));
        }
        if request.component.package_name().is_empty() || request.component.class_name().is_empty()
        {
            return Err(BroadcastError::InvalidExplicitBroadcast(
                "component is empty".to_owned(),
            ));
        }
        if request.user_id < 0 {
            return Err(BroadcastError::InvalidExplicitBroadcast(format!(
                "user {} is not concrete",
                request.user_id
            )));
        }
        let broadcast = BroadcastRequest {
            intent: Intent {
                action: Some(request.action),
                component: Some(request.component),
                flags: request.receiver_flags,
                ..Intent::default()
            },
            payload: request.owner_payload,
            payload_filter: None,
            resolved_type: None,
            required_permissions: Vec::new(),
            excluded_permissions: Vec::new(),
            excluded_packages: Vec::new(),
            app_op: None,
            options: request.options,
            result_to: None,
            initial_result: BroadcastResult::default(),
            ordered: false,
            sticky: false,
            user_id: request.user_id,
            timeout_exempt: false,
            share_identity: false,
            background_start_privileges: BackgroundStartPrivileges::None,
        };
        self.send_broadcast_from_system_server_internal(broadcast, None, None, true, None)
    }

    /// API-34 `ActivityManagerInternal.broadcastIntentWithCallback` for an in-process owner.
    ///
    /// The callback remains attached to the same queue record as every registered and manifest
    /// receiver.  Once all deliveries become terminal (or the record is empty/cancelled), AMS
    /// follows the original system ProcessRecord/FgThread/ApplicationThread IIntentReceiver
    /// path. It is not an ActivityThread main-Handler callback shortcut.
    pub fn send_broadcast_from_system_server_with_callback(
        &self,
        request: BroadcastRequest,
        callback: Arc<dyn BroadcastLocalResultReceiver>,
    ) -> Result<BroadcastSendDisposition, BroadcastError> {
        if request.result_to.is_some() {
            return Err(BroadcastError::ConflictingResultReceivers);
        }
        let _owner = self.inner.state.lock_owner();
        let transaction = native_framework::native_binder_process::BinderTransactionContext::capture();
        let real_caller = (transaction.calling_pid(), transaction.calling_uid());
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        self.send_broadcast_from_system_server_internal(
            request,
            None,
            Some(BroadcastLocalResultTarget {
                receiver: self.inner.application_threads.create_local_result_receiver(callback.clone()),
                callback,
                result_to_app: self.inner.process_list.system_process_for_broadcast_result(),
            }),
            false,
            Some(real_caller),
        )
    }

    /// UserController.Injector's original broadcastIntent edge: actual sender is AMS,
    /// realCallingPid/Uid are the values retained by startUserInternal/AMS.systemReady.
    /// The default modern queue converts Injector broadcasts to unordered; local result
    /// receivers are spliced into the real system ProcessRecord as in broadcastIntentLocked.
    #[cfg(target_os = "android")]
    pub(crate) fn send_broadcast_from_user_controller(
        &self,
        mut request: BroadcastRequest,
        real_caller: (i32, u32),
        callback: Option<Arc<dyn BroadcastLocalResultReceiver>>,
    ) -> Result<BroadcastSendDisposition, BroadcastError> {
        if request.result_to.is_some() {
            return Err(BroadcastError::ConflictingResultReceivers);
        }
        request.ordered = false; // UserController.Injector.broadcastIntent, modern queue.
        let _owner = self.inner.state.lock_owner();
        self.send_broadcast_from_system_server_internal(request, None,
            callback.map(|callback| BroadcastLocalResultTarget {
                receiver: self.inner.application_threads.create_local_result_receiver(callback.clone()),
                callback,
                result_to_app: self.inner.process_list.system_process_for_broadcast_result(),
            }),
            false, Some(real_caller))
    }

    /// PreBootBroadcaster calls broadcastIntentLocked directly, not UserController.Injector.
    /// Retain its ordered request and current Binder identity under the original AMS monitor.
    #[cfg(target_os = "android")]
    pub(crate) fn send_ordered_pre_boot_broadcast(
        &self,
        request: BroadcastRequest,
        real_caller: (i32, u32),
        callback: Arc<dyn BroadcastLocalResultReceiver>,
    ) -> Result<BroadcastSendDisposition, BroadcastError> {
        if request.result_to.is_some() {
            return Err(BroadcastError::ConflictingResultReceivers);
        }
        let _owner = self.inner.state.lock_owner();
        self.send_broadcast_from_system_server_internal(request, None,
            Some(BroadcastLocalResultTarget {
                receiver: self.inner.application_threads.create_local_result_receiver(callback.clone()),
                callback,
                result_to_app: self.inner.process_list.system_process_for_broadcast_result(),
            }), false, Some(real_caller))
    }

    fn send_broadcast_from_system_server_internal(
        &self,
        request: BroadcastRequest,
        broadcast_allow_list: Option<BroadcastAllowList>,
        local_result_to: Option<BroadcastLocalResultTarget>,
        require_explicit_manifest_receiver: bool,
        real_caller: Option<(i32, u32)>,
    ) -> Result<BroadcastSendDisposition, BroadcastError> {
        let pid = i32::try_from(std::process::id()).map_err(|_| {
            BroadcastError::Permission(
                "system_server PID exceeds Android's signed range".to_owned(),
            )
        })?;
        let caller = BroadcastCaller {
            pid,
            uid: SYSTEM_UID,
            process: None,
            // Context sends have a package; UserController.Injector passes null.
            package_name: if real_caller.is_some() { None } else { Some("android".to_owned()) },
            feature_id: None,
            instant_app: false,
            instrumented: false,
            system: true,
        };
        self.send_broadcast_internal(
            &caller,
            request,
            BroadcastSendContext {
                real_caller: real_caller.unwrap_or((caller.pid, caller.uid)),
                broadcast_allow_list,
                validate_live_caller: false,
                result_to_app: None,
                local_result_to,
                require_explicit_manifest_receiver,
            },
        )
    }

    fn schedule_canceled_result(
        &self,
        caller: &BroadcastCaller,
        request: &BroadcastRequest,
        result_to_app: Option<ProcessListBroadcastResultReceipt>,
        local_result_to: Option<BroadcastLocalResultTarget>,
    ) -> Result<(), BroadcastError> {
        if request.result_to.is_none() && local_result_to.is_none() {
            return Ok(());
        }
        let delivery = Box::new(BroadcastDelivery {
            intent: request.intent.clone(),
            payload: request.payload.clone(),
            result: BroadcastResult {
                code: 0,
                data: None,
                payload: BroadcastPayload::default(),
                abort: false,
            },
            ordered: false,
            sticky: false,
            assume_delivered: true,
            sending_user_id: request.user_id,
            sending_uid: request.share_identity.then_some(caller.uid),
            sending_package: request.share_identity.then(|| caller.package_name.clone()).flatten(),
        });
        let effect = if let Some(target) = local_result_to {
            let Some(effect) = target.result_effect(delivery) else { return Ok(()); };
            effect
        } else {
            let Some(receiver) = request.result_to.clone() else {
                return Ok(());
            };
            match result_to_app {
                Some(result_to_app) => BroadcastEffect::ResultTo {
                    completed_record: None,
            retained_record: None,
                    result_to_app: Box::new(result_to_app),
                    receiver,
                    local_callback: None,
                    delivery,
                },
                None => BroadcastEffect::ResultToAppReceiptMissing,
            }
        };
        self.inner.execute_effect(effect).map_err(BroadcastError::Original)
    }

    fn send_broadcast_internal(
        &self,
        caller: &BroadcastCaller,
        mut request: BroadcastRequest,
        context: BroadcastSendContext,
    ) -> Result<BroadcastSendDisposition, BroadcastError> {
        let BroadcastSendContext {
            real_caller,
            mut broadcast_allow_list,
            validate_live_caller,
            result_to_app,
            local_result_to,
            require_explicit_manifest_receiver,
        } = context;
        // Original broadcastIntentLocked is one synchronized(AMS) interval. Inner data borrows
        // still end before callbacks; the reentrant owner monitor must not be replaced by them.
        let _ams = self.inner.state.lock_owner();
        let mut caller = caller.clone();
        // `ActivityManagerService.verifyBroadcastLocked` reserves BOOT_UPGRADE for its internal
        // owner paths. A Native client calling the typed public Binder must not bypass that gate.
        if validate_live_caller && request.intent.flags & FLAG_RECEIVER_BOOT_UPGRADE != 0 {
            return Err(BroadcastError::PublicBootUpgradeFlagDenied);
        }
        // The Java ingress removes FROM_SHELL for every public caller except root and shell.
        // Preserve the same observable Intent before Package resolution and firewall policy.
        if validate_live_caller
            && request.intent.flags & FLAG_RECEIVER_FROM_SHELL != 0
            && !matches!(caller.uid, ROOT_UID | SHELL_UID)
        {
            request.intent.flags &= !FLAG_RECEIVER_FROM_SHELL;
        }
        if !request.timeout_exempt && lock_unpoisoned(&self.inner.anr).is_none() {
            return Err(BroadcastError::AnrSourceNotReady);
        }
        let caller_process = if validate_live_caller {
            Some(self.inner.validate_caller(&caller, false)?)
        } else {
            // PendingIntent dispatch retains its creator UID/package after process death, while
            // process-local system-server sends have no app ProcessRecord to validate. Do not
            // project persistence from an unrelated process which reused either PID; only an
            // exact live app ProcessRecord validated above may carry that fact.
            None
        };
        if let Some(process) = caller_process.as_ref() {
            // The public Binder entry derives callerPackage from callerApp.info; it is not a
            // caller-selected same-UID attribution. Reject a forged shared-UID package before
            // Package/AppOps policy observes it.
            if caller.uid != SYSTEM_UID
                && caller.package_name.as_deref() != Some("android")
                && caller.package_name.as_deref() != Some(process.package_name.as_str())
            {
                return Err(BroadcastError::CallerPackageMismatch(
                    caller.package_name.unwrap_or_else(|| "null".to_owned())));
            }
        }
        // An app-process result receiver has source-defined `resultToApp` ownership.  Do not
        // turn the validated sender snapshot above into a second result-process projection: only
        // AMS ingress may supply ProcessList's opaque receipt, and ProcessList alone refreshes
        // it at final delivery.  A missing receipt is an acceptance failure, not a successful
        // broadcast with a locally substituted or direct Binder completion.
        let result_to_app = if request.result_to.is_some() && local_result_to.is_none() {
            Some(result_to_app.ok_or(BroadcastError::PendingIntentResultProcessNotReady)?)
        } else {
            if result_to_app.is_some() {
                return Err(BroadcastError::PendingIntentResultProcessNotReady);
            }
            None
        };
        if let Some(package) = caller.package_name.as_deref() {
            if !self.inner.package.package_belongs_to_uid(package, caller.uid)
                .map_err(BroadcastError::Package)? && package != "android" {
                return Err(BroadcastError::CallerPackageMismatch(package.to_owned()));
            }
        }
        if !self.inner.process_list.processes_ready()
            && request.intent.flags & FLAG_RECEIVER_BOOT_UPGRADE == 0
        {
            // Public Context sends pass API-34 verifyBroadcastLocked before reaching the queue.
            // Internal system_server owners call broadcastIntentLocked directly: they are always
            // accepted here, then converted to registered-only so pre-boot delivery cannot start
            // a process.
            if !caller.system
                && request.intent.flags
                    & (FLAG_RECEIVER_REGISTERED_ONLY | FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT)
                    == 0
            {
                return Err(BroadcastError::ProcessesNotReady);
            }
            // ActivityManagerService.broadcastIntentLocked converts every allowed pre-boot send
            // into registered-only delivery so it cannot cold-start a manifest receiver.
            request.intent.add_flags(FLAG_RECEIVER_REGISTERED_ONLY);
        }
        // AMS.isInstantApp returns before consulting Package for system/root/native UIDs.
        // Native app/PendingIntent ingress supplies its actual package; null here belongs to
        // the internal system-UID path, not a guessed "android" package attribution.
        caller.instant_app = if caller.uid % 100_000 < FIRST_APPLICATION_UID {
            false
        } else {
            let package = caller.package_name.as_deref().ok_or_else(|| {
                BroadcastError::Package("Unable to determine caller package name".to_owned())
            })?;
            self.inner.package.is_package_instant_app(package, caller.uid / 100_000)
                .map_err(BroadcastError::Package)?
        };
        request.user_id = self
            .inner
            .users
            .handle_incoming_user(
                caller.pid,
                caller.uid,
                request.user_id,
                true,
                IncomingUserMode::NonFull,
                caller.package_name.as_deref(),
            )
            .map_err(BroadcastError::User)?;
        if !request.ordered
            && (request.result_to.is_some() || local_result_to.is_some())
            && caller.uid % 100_000 >= FIRST_APPLICATION_UID
        {
            return Err(BroadcastError::UnorderedResultToDenied(caller.uid));
        }
        if request.user_id == USER_ALL && broadcast_allow_list.is_some() {
            // API-34 rejects applying one user's visibility projection to other users by
            // replacing it with the most restrictive application-space allow-list.
            broadcast_allow_list = Some(Vec::new());
        }
        // BroadcastRecord.calculateDeferUntilActive gives every unordered result-to broadcast
        // this policy regardless of caller options or urgency.  It keeps the completion callback
        // behind real receiver completion instead of treating registered delivery as assumed.
        if request.ordered {
            request.options.defer_until_active = false;
        } else if request.result_to.is_some() || local_result_to.is_some() {
            request.options.defer_until_active = true;
        }
        // AOSP excludes stopped packages for every broadcast unless INCLUDE_STOPPED is also set.
        request
            .intent
            .add_flags(native_framework::native_intent::FLAG_EXCLUDE_STOPPED_PACKAGES);
        let (delivery_users, registered_delivery_users) = if request.user_id == USER_ALL {
            let users = self
                .inner
                .users
                .started_user_ids()
                .map_err(BroadcastError::User)?;
            let mut manifest_users = users.clone();
            let mut registered_users = users.clone();
            if caller.uid == SHELL_UID {
                let mut allowed = Vec::with_capacity(users.len());
                for user_id in &users {
                    if !self
                        .inner
                        .users
                        .has_user_restriction(*user_id, DISALLOW_DEBUGGING_FEATURES)
                        .map_err(BroadcastError::User)?
                    {
                        allowed.push(*user_id);
                    }
                }
                // API 34 applies the shell restriction both in
                // collectReceiverComponents() and in the per-user registered-receiver query.
                manifest_users = allowed.clone();
                registered_users = allowed;
            }
            (manifest_users, registered_users)
        } else {
            let user_id = u32::try_from(request.user_id).map_err(|_| {
                BroadcastError::User(format!("unsupported special user {}", request.user_id))
            })?;
            let running = self
                .inner
                .users
                .is_user_or_parent_running(user_id)
                .map_err(BroadcastError::User)?;
            let boot_upgrade =
                caller.uid == SYSTEM_UID && request.intent.flags & FLAG_RECEIVER_BOOT_UPGRADE != 0;
            let shutdown = request.intent.action.as_deref() == Some(ACTION_SHUTDOWN);
            if !running && !boot_upgrade && !shutdown {
                self.schedule_canceled_result(&caller, &request, result_to_app, local_result_to)?;
                return Err(BroadcastError::UserStopped(request.user_id));
            }
            let manifest_users = if caller.uid == SHELL_UID
                && self
                    .inner
                    .users
                    .has_user_restriction(user_id, DISALLOW_DEBUGGING_FEATURES)
                    .map_err(BroadcastError::User)?
            {
                // collectReceiverComponents() skips a shell-restricted concrete user; the
                // registered-receiver query only has special filtering for USER_ALL.
                Vec::new()
            } else {
                vec![user_id]
            };
            (manifest_users, vec![user_id])
        };
        // Original gate is after stopped-user handling and before protected-broadcast policy.
        // A positive duration is checked even if a malformed raw option has type NONE.
        if request.options.temporary_allowlist_duration_millis > 0
            && !self.inner.permissions.can_temporarily_allowlist(real_caller.0, real_caller.1)
                .map_err(BroadcastError::Permission)?
        {
            let message = format!("Permission Denial: {} broadcast from {} (pid={}, uid={}) requires android.permission.CHANGE_DEVICE_IDLE_TEMP_WHITELIST or android.permission.START_ACTIVITIES_FROM_BACKGROUND or android.permission.START_FOREGROUND_SERVICES_FROM_BACKGROUND",
                request.intent.action.as_deref().unwrap_or("null"), caller.package_name.as_deref().unwrap_or("null"), caller.pid, caller.uid);
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager", &message);
            return Err(BroadcastError::TemporaryAllowlistDenied(message));
        }
        let protected = self
            .inner
            .package
            .is_protected_broadcast(request.intent.action.as_deref())
            .map_err(BroadcastError::Package)?;
        if protected
            && !self
                .inner
                .permissions
                .can_send_protected_broadcast(
                    caller.pid,
                    caller.uid,
                    caller_process
                        .as_ref()
                        .map(|process| process.persistent)
                        .unwrap_or(false),
                    request.intent.action.as_deref(),
                )
                .map_err(BroadcastError::Permission)?
        {
            return Err(BroadcastError::ProtectedBroadcastDenied(
                request.intent.action,
            ));
        }
        if request.intent.action.as_deref() == Some("android.intent.action.TIMEZONE_CHANGED") {
            // AMS queues UPDATE_TIME_ZONE before sticky/receiver resolution and delivery. The
            // original sendEmptyMessage result is ignored (including a quitting queue).
            let _ = self.inner.time_zone_updates.send((), MessageOptions {
                what: 13, ..MessageOptions::default()
            });
        }
        if request.sticky
            && !self
                .inner
                .permissions
                .can_send_sticky_broadcast(caller.pid, caller.uid)
                .map_err(BroadcastError::Permission)?
        {
            return Err(BroadcastError::StickyBroadcastDenied);
        }
        if request.sticky {
            if !request.required_permissions.is_empty() {
                self.schedule_canceled_result(&caller, &request, result_to_app, local_result_to)?;
                return Err(BroadcastError::StickyCantHavePermission);
            }
            if request.intent.component.is_some() {
                return Err(BroadcastError::StickyComponent);
            }
            let mut global = self.inner.state.lock();
            if validate_live_caller
                && !caller_process_is_current_locked(
                    &global,
                    &caller,
                    caller_process
                        .as_ref()
                        .expect("live broadcast caller lost its initial snapshot"),
                )
            {
                return Err(BroadcastError::CallerProcessMismatch);
            }
            if request.user_id != USER_ALL {
                let global_key = (USER_ALL, request.intent.action.clone());
                let conflicts = global
                    .broadcasts
                    .sticky
                    .get(&global_key)
                    .map_or(false, |values| {
                        values.iter().any(|sticky| {
                            sticky.request.intent.filter_key() == request.intent.filter_key()
                        })
                    });
                if conflicts {
                    return Err(BroadcastError::StickyConflict {
                        user_id: request.user_id,
                    });
                }
            }
            let key = (request.user_id, request.intent.action.clone());
            let values = global.broadcasts.sticky.entry(key).or_default();
            if let Some(existing) = values
                .iter_mut()
                .find(|sticky| sticky.request.intent.filter_key() == request.intent.filter_key())
            {
                *existing = StickyBroadcast {
                    request: request.clone(),
                    original_calling_uid: caller.uid,
                };
            } else {
                values.push(StickyBroadcast {
                    request: request.clone(),
                    original_calling_uid: caller.uid,
                });
            }
        }

        let mut manifest = if request.intent.flags & FLAG_RECEIVER_REGISTERED_ONLY == 0 {
            let mut resolved = Vec::new();
            let mut single_user_receivers = BTreeSet::new();
            for user_id in &delivery_users {
                for receiver in self
                    .inner
                    .package
                    .resolve_receivers(
                        &request.intent,
                        request.resolved_type.as_deref(),
                        caller.uid,
                        *user_id,
                    )
                    .map_err(BroadcastError::Package)?
                {
                    if *user_id != 0
                        && receiver.receiver_flags & RECEIVER_FLAG_SYSTEM_USER_ONLY != 0
                    {
                        continue;
                    }
                    if receiver.receiver_flags & RECEIVER_FLAG_SINGLE_USER != 0
                        && !single_user_receivers.insert(receiver.component.clone())
                    {
                        continue;
                    }
                    resolved.push(receiver);
                }
            }
            resolved
        } else {
            Vec::new()
        };
        if let Some(component) = request.intent.component.as_ref() {
            // Package owns component facts, but an explicit Intent can never be redirected to a
            // different ResolveInfo. This also keeps its owner-specific opaque payload from
            // reaching an unrelated receiver if a Package projection is stale or malformed.
            manifest.retain(|receiver| &receiver.component == component);
        }
        manifest.retain(|receiver| {
            receiver.process.target_sdk_version >= request.options.minimum_target_sdk
                && receiver.process.target_sdk_version <= request.options.maximum_target_sdk
        });
        if let Some(allow_list) = broadcast_allow_list.as_deref() {
            manifest.retain(|receiver| {
                receiver_allowed_by_app_id(receiver.process.package_uid, allow_list)
            });
        }
        if require_explicit_manifest_receiver && manifest.len() != 1 {
            let component = request.intent.component.clone().ok_or_else(|| {
                BroadcastError::InvalidExplicitBroadcast("component is absent".to_owned())
            })?;
            return Err(BroadcastError::ExplicitReceiverUnavailable {
                component,
                resolved_count: manifest.len(),
            });
        }
        // Intentional diagnostic difference, after the real Package selection and all original
        // recipient filters, but before any BroadcastRecord/ProcessRecord for these targets.
        // Do not rewrite Package state, manufacture an artifact or turn an unknown Native
        // launch failure into AOSP's RuntimeException/null-app recovery. No deferred target is
        // delivered, acknowledged, or assigned a fake finished/skipped delivery state.
        if self.inner.defer_non_core_lifecycle_receivers_for_core_diagnostic.load(AtomicOrdering::Acquire)
            && caller.system && caller.uid == SYSTEM_UID
        {
            manifest.retain(|receiver| {
                if receiver.process.user_id != 0 || !defer_core_diagnostic_lifecycle_receiver(
                    receiver.component.package_name(), receiver.component.class_name(),
                    request.intent.action.as_deref()) {
                    return true;
                }
                // One short Android log record per actually excluded component/action, not a
                // joined list that liblog could truncate or an unbound Rust log facade.
                native_framework::native_log_output::warning_record(
                    native_framework::native_log_output::SYSTEM, "ActivityManager",
                    &format!("CORE RECOVERY DIAGNOSTIC: lifecycle receiver deferred user0 component={}/{} action={:?}; not enqueued/called/ACKed; normal APP remains unfinished",
                        receiver.component.package_name(), receiver.component.class_name(),
                        request.intent.action));
                false
            });
        }
        let (receiver_count, replaced, effects) = {
            let mut global = self.inner.state.lock();
            if validate_live_caller
                && !caller_process_is_current_locked(
                    &global,
                    &caller,
                    caller_process
                        .as_ref()
                        .expect("live broadcast caller lost its initial snapshot"),
                )
            {
                return Err(BroadcastError::CallerProcessMismatch);
            }
            // Registered-receiver resolution and enqueue share one AMS lock generation. This
            // prevents an unregister/death race from materializing a stale target after its
            // ReceiverList has already been removed.
            let mut receivers = resolve_registered_receivers_locked(
                &global.broadcasts,
                &request.intent,
                &registered_delivery_users,
            );
            if let Some(allow_list) = broadcast_allow_list.as_deref() {
                receivers.retain(|receiver| receiver_allowed_by_app_id(receiver.uid(), allow_list));
            }
            receivers.extend(manifest.into_iter().map(BroadcastReceiverTarget::Manifest));
            native_framework::native_arrays::stable_sort_by(&mut receivers,
                |left, right| right.priority().cmp(&left.priority()));
            let receiver_count = receivers.len();
            let global: &mut ActivityManagerState = &mut global;
            let processes = &global.processes;
            let state = &mut global.broadcasts;
            let mut delivery_group_effects = match request.options.delivery_group_policy {
                BroadcastDeliveryGroupPolicy::MostRecent =>
                    apply_most_recent_delivery_group_locked(state, &caller, &request, &receivers),
                BroadcastDeliveryGroupPolicy::Merged =>
                    apply_merged_delivery_group_locked(state, &caller, &mut request, &receivers)?,
                BroadcastDeliveryGroupPolicy::All => Vec::new(),
            };
            if request.intent.flags & FLAG_RECEIVER_REPLACE_PENDING != 0 {
                if let Some(effects) = replace_pending_broadcast_locked(
                    state,
                    processes,
                    &caller,
                    &request,
                    &receivers,
                    result_to_app.clone(),
                    local_result_to.clone(),
                )? {
                    delivery_group_effects.extend(effects);
                    (receiver_count, true, delivery_group_effects)
                } else {
                    let id = enqueue_broadcast_locked(
                        state,
                        processes,
                        caller.clone(),
                        request,
                        receivers,
                        result_to_app,
                        local_result_to,
                        false,
                    )?;
                    delivery_group_effects.extend(finish_empty_record_locked(state, id));
                    (receiver_count, false, delivery_group_effects)
                }
            } else {
                let id = enqueue_broadcast_locked(
                    state,
                    processes,
                    caller.clone(),
                    request,
                    receivers,
                    result_to_app,
                    local_result_to,
                    false,
                )?;
                delivery_group_effects.extend(finish_empty_record_locked(state, id));
                (receiver_count, false, delivery_group_effects)
            }
        };
        self.inner.execute_effects(effects).map_err(BroadcastError::Original)?;
        self.inner.enqueue_update(0);
        Ok(if replaced {
            BroadcastSendDisposition::Replaced { receiver_count }
        } else {
            BroadcastSendDisposition::Enqueued { receiver_count }
        })
    }

    /// API-34 `ProcessList.sendPackageBroadcastLocked` over the canonical Native application
    /// thread Binder. Selection follows reverse LRU order and calls remain outside the AMS lock.
    /// Each selected target retains its exact Binder token and start sequence; a target replaced
    /// before its call is skipped instead of delivering Package cache invalidation to a new
    /// process generation.
    pub fn dispatch_package_broadcast(
        &self,
        command: i32,
        packages: &[String],
        user_id: i32,
    ) -> PackageBroadcastDispatchResult {
        let targets = {
            let global = self.inner.state.lock();
            global
                .processes
                .lru_snapshots()
                .into_iter()
                .rev()
                .filter(|process| {
                    process.attached
                        && process.application_thread.is_some()
                        && (user_id == USER_ALL
                            || i32::try_from(process.user_id).ok() == Some(user_id))
                })
                .collect::<Vec<_>>()
        };
        let found_process = targets.iter().any(|process| {
            packages
                .iter()
                .any(|package| package == &process.package_name)
        });
        let mut scheduled_processes = 0;
        for target in targets {
            let Some(expected_thread) = target.application_thread.as_ref() else {
                continue;
            };
            let current = self.inner.process_list.snapshot(&target.key);
            let is_current = current.as_ref().map_or(false, |current| {
                current.pid == target.pid
                    && current.start_seq == target.start_seq
                    && current.attached
                    && current.application_thread.as_ref() == Some(expected_thread)
            });
            if !is_current {
                continue;
            }
            match self.inner.application_threads.dispatch_package_broadcast(
                expected_thread,
                command,
                packages,
            ) {
                Ok(()) => scheduled_processes += 1,
                Err(message) => lock_unpoisoned(&self.inner.diagnostics).push(
                    BroadcastDiagnostic::ApplicationThreadCallFailed {
                        process: target.key,
                        operation: "dispatchPackageBroadcast",
                        message,
                    },
                ),
            }
        }
        PackageBroadcastDispatchResult {
            found_process,
            scheduled_processes,
        }
    }

    pub fn finish_receiver(
        &self,
        caller: &BroadcastCaller,
        result: BroadcastResult,
    ) -> Result<bool, BroadcastError> {
        let _owner = self.inner.state.lock_owner();
        let caller_process = self.inner.validate_caller(caller, false)?;
        let effects = {
            let mut global = self.inner.state.lock();
            // `finishReceiver` may have entered Binder before this process died and its PID/key
            // was reused. Only the exact attached ProcessRecord generation which passed the
            // initial Binder boundary may complete the current receiver.
            if !caller_process_is_current_locked(&global, caller, &caller_process) {
                return Err(BroadcastError::CallerProcessMismatch);
            }
            finish_active_receiver_locked(
                &mut global.broadcasts,
                &caller_process.key,
                result,
                DeliveryState::Delivered,
                "remote app".to_owned(),
            )
        };
        let did_finish = effects.is_some();
        self.inner.execute_effects(effects.unwrap_or_default()).map_err(BroadcastError::Original)?;
        if did_finish {
            self.inner.enqueue_update(0);
        }
        Ok(did_finish)
    }

    /// AMS `forceStopPackageLocked(null, ..., doit=false)` removes user sticky broadcasts even
    /// on its check-only path. This is the same mStickyBroadcasts map used by ordinary sends and
    /// registrations; no receiver/queue cancellation or Handler dispatch occurs here.
    pub fn remove_sticky_broadcasts_for_user(&self, user_id: i32) {
        let mut global = self.inner.state.lock();
        global.broadcasts.sticky.retain(|(sticky_user_id, _), _| *sticky_user_id != user_id);
    }

    /// Mirrors `cleanupDisabledPackageReceiversLocked` for Package disable/uninstall and user
    /// stop. ProcessList death removes registered receiver registrations; this queue pass also
    /// skips already-enqueued registered and manifest deliveries, plus user-sticky broadcasts.
    pub fn cleanup_disabled_package_receivers(
        &self,
        package_name: Option<&str>,
        filter_by_classes: Option<&BTreeSet<String>>,
        user_id: i32,
        do_it: bool,
    ) -> Result<bool, BroadcastError> {
        // ActivityManager explicitly refuses the nonsensical all-packages/all-users force stop.
        if package_name.is_none() && user_id == USER_ALL {
            return Ok(false);
        }
        let (did_something, effects) = {
            let mut global = self.inner.state.lock();
            let state = &mut global.broadcasts;
            let mut matching = Vec::new();
            for (record_id, record) in state.records.iter() {
                for (index, target) in record.receivers.iter().enumerate() {
                    if record.delivery[index].is_terminal() {
                        continue;
                    }
                    let (target_user_id, target_package, target_class, process) = match target {
                        BroadcastReceiverTarget::Registered {
                            user_id,
                            package_name,
                            process,
                            ..
                        } => (*user_id, package_name.as_str(), None, process),
                        BroadcastReceiverTarget::Manifest(receiver) => (
                            receiver.process.user_id as i32,
                            receiver.component.package_name(),
                            Some(receiver.component.class_name()),
                            &receiver.process.key,
                        ),
                    };
                    if user_id != USER_ALL && target_user_id != user_id {
                        continue;
                    }
                    if package_name.map_or(false, |package_name| target_package != package_name) {
                        continue;
                    }
                    if filter_by_classes.map_or(false, |classes| {
                        target_class.map_or(true, |class_name| !classes.contains(class_name))
                    }) {
                        continue;
                    }
                    // BroadcastProcessQueue.forEachMatchingBroadcast visits
                    // only its three pending deques, not its active receiver.
                    if state.process_queues.get(process).and_then(|queue| queue.active.as_ref())
                        .map_or(false, |active| active.pending.record == *record_id
                            && active.pending.index == index) {
                        continue;
                    }
                    matching.push((*record_id, index, process.clone()));
                }
            }
            let has_sticky = package_name.is_none()
                && state
                    .sticky
                    .keys()
                    .any(|(sticky_user_id, _)| *sticky_user_id == user_id);
            if matching.is_empty() && !has_sticky {
                return Ok(false);
            }
            if !do_it {
                return Ok(true);
            }
            if has_sticky {
                state
                    .sticky
                    .retain(|(sticky_user_id, _), _| *sticky_user_id != user_id);
            }
            let mut effects = Vec::new();
            for (record_id, index, process) in matching {
                if !state.records.get(&record_id).map_or(false, |record| {
                    index < record.delivery.len() && !record.delivery[index].is_terminal()
                }) {
                    continue;
                }
                let active = state
                    .process_queues
                    .get(&process)
                    .and_then(|queue| queue.active.clone())
                    .filter(|active| {
                        active.pending.record == record_id && active.pending.index == index
                    });
                if let Some(active) = active {
                    effects.extend(complete_active_with_result_locked(
                        state,
                        &process,
                        active,
                        DeliveryState::Skipped,
                        "package disabled".to_owned(),
                        None,
                    ));
                } else {
                    remove_pending_delivery_locked(state, &process, record_id, index);
                    effects.extend(finish_record_receiver_locked(
                        state,
                        record_id,
                        index,
                        DeliveryState::Skipped,
                        "package disabled".to_owned(),
                        None,
                    ));
                }
            }
            (true, effects)
        };
        self.inner.execute_effects(effects).map_err(BroadcastError::Original)?;
        self.inner.enqueue_update(0);
        Ok(did_something)
    }

    /// API-34 `ActivityManagerService.clearBroadcastQueueForUserLocked`, used immediately before
    /// UserController enqueues ACTION_USER_STOPPING. The existing cleanup path owns active,
    /// pending, manifest, registered and sticky record terminalization.
    pub fn clear_broadcast_queue_for_user(&self, user_id: u32) -> Result<bool, String> {
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))?;
        self.cleanup_disabled_package_receivers(None, None, user_id, true)
            .map_err(|error| error.to_string())
    }

    pub fn drain_diagnostics(&self) -> Vec<BroadcastDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.inner.diagnostics))
    }
}

impl BroadcastQueueInner {
    fn set_queue_process(self: &Arc<Self>, key: &ProcessKey,
        app: Option<ProcessRecordReportReference>, freezable: bool) -> Result<(), CallbackFailure> {
        let changed = self.state.lock().broadcasts.set_queue_process(key, app, freezable,
            &self.fg_constants.snapshot());
        if changed { self.update_runnable_list(key)?; }
        Ok(())
    }

    fn update_runnable_list(self: &Arc<Self>, key: &ProcessKey) -> Result<(), CallbackFailure> {
        if self.state.lock().broadcasts.process_queues.get(key)
            .map_or(true, |queue| queue.running) { return Ok(()); }
        self.update_deferred_states(key)?;
        self.state.lock().broadcasts.update_runnable_list(key);
        Ok(())
    }

    fn update_deferred_states(self: &Arc<Self>, key: &ProcessKey) -> Result<(), CallbackFailure> {
        let (pending, next, reason) = {
            let mut global = self.state.lock();
            let state = &mut global.broadcasts;
            let Some(queue) = state.process_queues.get(key) else { return Ok(()); };
            let pending: Vec<_> = queue.normal.iter().chain(queue.urgent.iter())
                .chain(queue.offload.iter()).filter_map(|item|
                    state.records.retain(&item.record).map(|record| (*item, record))).collect();
            let want = queue.process_freezable && !pending.is_empty()
                && pending.iter().all(|(_, root)| lock_unpoisoned(root)
                    .request.options.defer_until_active);
            if want == queue.last_deferred_states { return Ok(()); }
            state.process_queues.get_mut(key).unwrap().last_deferred_states = want;
            let (next, reason) = if want { (DeliveryState::Deferred, "mBroadcastConsumerDeferApply") }
                else { (DeliveryState::Pending, "mBroadcastConsumerDeferClear") };
            (pending, next, reason)
        };
        let old = if next == DeliveryState::Deferred { DeliveryState::Pending }
            else { DeliveryState::Deferred };
        for (item, root) in pending {
            let matches = {
                let record = lock_unpoisoned(&root);
                record.request.options.defer_until_active && record.delivery[item.index] == old
            };
            if !matches { continue; }
            self.set_deferred_delivery_state(item.record, &root, item.index, next, reason)?;
            // forEachMatchingBroadcast invalidates after each consumer, even if the
            // delivery state's high-water mark did not change.
            if let Some(queue) = self.state.lock().broadcasts.process_queues.get_mut(key) {
                queue.runnable_at = None;
            }
        }
        Ok(())
    }

    // setDeliveryState(null, null, r, ...) for the two original defer consumers.
    // Neither transition is terminal, so there is no notifyFinishReceiver or active trace.
    fn set_deferred_delivery_state(self: &Arc<Self>, id: BroadcastId,
        root: &Arc<Mutex<BroadcastRecord>>, index: usize, next: DeliveryState,
        reason: &str) -> Result<(), CallbackFailure> {
        let beyond_changed = lock_unpoisoned(root).set_delivery_state(index, next, reason.to_owned());
        if !beyond_changed { return Ok(()); }
        let complete = {
            let record = lock_unpoisoned(root);
            record.beyond_count == record.receivers.len()
        };
        if complete {
            let effect = {
                let record = lock_unpoisoned(root);
                final_result_effect(&record, id)
            };
            if let Some(mut effect) = effect {
                if let BroadcastEffect::ResultTo { completed_record, retained_record, .. } = &mut effect {
                    // Deferred is beyond, but not terminal: clear resultTo without removing
                    // the same record still referenced by its pending receiver queues.
                    *completed_record = None;
                    *retained_record = Some((id, Arc::clone(root)));
                }
                self.execute_effect(effect).map_err(broadcast_status_failure)?;
            } else {
                let retired = {
                    let mut record = lock_unpoisoned(root);
                    (record.request.result_to.take(), record.local_result_to.take())
                };
                drop(retired);
            }
        }
        let serialized = {
            let record = lock_unpoisoned(root);
            record.request.ordered || record.is_prioritized()
        };
        if serialized {
            let mut receiver_index = 0;
            loop {
                let other = {
                    let record = lock_unpoisoned(root);
                    if receiver_index >= record.receivers.len() { None }
                    else { Some((record.receivers[receiver_index].process_key().clone(),
                        !record.delivery[receiver_index].is_terminal() || receiver_index == index)) }
                };
                let Some((key, refresh)) = other else { break; };
                if refresh {
                    let exists = {
                        let mut global = self.state.lock();
                        global.broadcasts.process_queues.get_mut(&key).map(|queue| {
                            queue.runnable_at = None;
                        }).is_some()
                    };
                    if exists { self.update_runnable_list(&key)?; }
                }
                receiver_index += 1;
            }
            self.enqueue_update(0);
        }
        Ok(())
    }

    fn refresh_process_queue(self: &Arc<Self>, process: &ProcessServiceReference)
        -> Result<(), CallbackFailure> {
        let app = {
            let global = self.state.lock();
            let queue = global.broadcasts.process_queues.get(process.key());
            let Some(app) = queue.and_then(|queue| queue.app.as_ref()) else { return Ok(()); };
            if app.pid() != process.pid() { return Ok(()); }
            app.clone()
        };
        let freezable = app.broadcast_process_freezable();
        self.set_queue_process(process.key(), Some(app), freezable)?;
        self.enqueue_update(0);
        Ok(())
    }
    fn schedule_health_check(&self, delay: u64) {
        let events = lock_unpoisoned(&self.events).clone();
        let accepted = events.as_ref().map(|events| {
            let options = MessageOptions { what: 5, ..MessageOptions::default() };
            if delay == 0 { events.send(BroadcastQueueEvent::HealthCheck, options).is_ok() }
            else { events.send_delayed(BroadcastQueueEvent::HealthCheck, delay, options).is_ok() }
        }).unwrap_or(false);
        if !accepted {
            lock_unpoisoned(&self.diagnostics).push(BroadcastDiagnostic::EventQueueClosed);
        }
    }

    fn health_check(&self) {
        let state = self.state.lock();
        let mut invalid = None;
        for queue in state.broadcasts.process_queues.values() {
            if let Some(active) = &queue.active {
                if !state.broadcasts.records.contains_key(&active.pending.record) {
                    invalid = Some("active broadcast record is missing");
                    break;
                }
            }
        }
        drop(state);
        if let Some(message) = invalid {
            lock_unpoisoned(&self.diagnostics).push(
                BroadcastDiagnostic::ObserverUpdateFailed { message: message.to_owned() });
        } else {
            self.schedule_health_check(60_000);
        }
    }

    fn validate_caller(
        &self,
        caller: &BroadcastCaller,
        reject_isolated: bool,
    ) -> Result<ProcessSnapshot, BroadcastError> {
        let process = self
            .process_list
            .snapshot_for_pid(caller.pid)
            .ok_or(BroadcastError::CallerProcessMissing)?;
        if caller.process.as_ref() != Some(&process.key)
            || process.key.uid != caller.uid
            || process.pid != caller.pid
            || !process.attached
        {
            return Err(BroadcastError::CallerProcessMismatch);
        }
        if reject_isolated && process.isolated {
            return Err(BroadcastError::IsolatedCaller);
        }
        Ok(process)
    }

    fn enqueue_update_original(&self, delay_millis: u64) -> Result<(), CallbackFailure> {
        let events = lock_unpoisoned(&self.events).clone()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        events.handler().remove_messages(1);
        let options = MessageOptions { what: 1, ..MessageOptions::default() };
        let result = if delay_millis == 0 { events.send(BroadcastQueueEvent::Update, options) }
            else { events.send_delayed(BroadcastQueueEvent::Update, delay_millis, options) };
        match result {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn enqueue_update(&self, delay_millis: u64) {
        let events = lock_unpoisoned(&self.events).clone();
        let accepted = events
            .as_ref()
            .map(|events| {
                // Same original mLocalHandler/MSG_UPDATE_RUNNING_LIST: remove precedes send.
                events.handler().remove_messages(1);
                let options = MessageOptions { what: 1, ..MessageOptions::default() };
                if delay_millis == 0 {
                    events
                        .send(BroadcastQueueEvent::Update, options)
                        .is_ok()
                } else {
                    events
                        .send_delayed(
                            BroadcastQueueEvent::Update,
                            delay_millis,
                            options,
                        )
                        .is_ok()
                }
            })
            .unwrap_or(false);
        if !accepted {
            lock_unpoisoned(&self.diagnostics).push(BroadcastDiagnostic::EventQueueClosed);
        }
    }

    fn handle_update(self: &Arc<Self>) -> Result<(), Arc<binder::Status>> {
        // BroadcastQueueModernImpl.updateRunningList holds mService throughout
        // selection, policy, cold/warm scheduling and OOM adjustment. Short data
        // borrows below must not release that owner-level exclusion.
        let _owner = self.state.lock_owner();
        let constants = self.fg_constants.snapshot();
        let mut available = {
            let global = self.state.lock();
            let running = global.broadcasts.process_queues.values()
                .filter(|queue| queue.running).count();
            let urgent = global.broadcasts.process_queues.values()
                .filter(|queue| queue.active.as_ref()
                    .map_or(false, |active| active.class == QueueClass::Urgent)).count();
            self.running_capacity as i64 - running as i64
                - urgent.min(constants.extra_running_urgent_process_queues) as i64
        };
        // Original capacity early return precedes cancellation of a future update.
        if available == 0 { return Ok(()); }
        let now = uptime_millis();
        let events = lock_unpoisoned(&self.events).clone();
        if let Some(events) = &events { events.handler().remove_messages(1); }
        if available < 0 { return Ok(()); }
        let mut update_oom_adj = false;
        while available > 0 {
            let outcome = {
                let mut global = self.state.lock();
                choose_next_delivery_locked(&mut global, &constants, now)
                    .map_err(|failure| Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(failure)))?
            };
            match outcome {
                ScheduleOutcome::Promote { process, warm_app } => {
                    update_oom_adj |= self.execute_promotion(process, warm_app)?;
                    // A promotion consumes this invocation's budget even if scheduling
                    // synchronously completes and demotes the queue again.
                    available -= 1;
                }
                ScheduleOutcome::Wait(when) => {
                    // sendEmptyMessageAtTime uses the queue's absolute uptime; it neither
                    // removes again nor reads a second now to turn this into a delay.
                    if !events.as_ref().map_or(false, |events| events.send_at_time(
                        BroadcastQueueEvent::Update, when,
                        MessageOptions { what: 1, ..MessageOptions::default() }).is_ok()) {
                        lock_unpoisoned(&self.diagnostics).push(BroadcastDiagnostic::EventQueueClosed);
                    }
                    break;
                }
                ScheduleOutcome::Idle => break,
            }
        }
        // Modern drains once after warm scheduling, including Wait/Idle loop exits.
        // Receiver/notify failures bypass this normal tail, as in the original.
        if update_oom_adj {
            self.oom_adjuster.update_pending_targets(3)
                .map_err(|failure| Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(failure)))?;
        }
        Ok(())
    }

    fn notify_started_running(&self, app: &ProcessRecordReportReference,
        running_oom_adjusted: bool) -> Result<(), Arc<binder::Status>> {
        app.increment_cur_receivers();
        let process = app.retained_service_reference()
            .map_err(|failure| Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(failure)))?;
        {
            let mut global = self.state.lock();
            let dependencies = global.services.lru_dependencies_for_client_record(&process);
            global.processes.update_lru_service_record(&process, false, None, &dependencies);
        }
        if running_oom_adjusted {
            process.force_oom_process_state_up_to(PROCESS_STATE_RECEIVER)
                .map_err(|failure| Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(failure)))?;
            self.oom_adjuster.enqueue_process(app)
                .map_err(|failure| Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(failure)))?;
        }
        Ok(())
    }

    fn execute_promotion(self: &Arc<Self>, process: ProcessKey,
        warm_app: Option<ProcessRecordReportReference>)
        -> Result<bool, Arc<binder::Status>> {
        let running_oom_adjusted = self.state.lock().broadcasts.process_queues.get(&process)
            .expect("promoted BroadcastProcessQueue disappeared").running_oom_adjusted;
        if let Some(app) = warm_app.as_ref() {
            self.notify_started_running(app, running_oom_adjusted)?;
        }
        let (dispatch, failed) = {
            let mut global = self.state.lock();
            let state = &mut global.broadcasts;
            let queue = state.process_queues.get_mut(&process)
                .expect("promoted BroadcastProcessQueue disappeared");
            // Original makeActiveNextPending/removeNextBroadcast selects AFTER
            // notifyStartedRunning: WPC configuration delivery can reenter AMS.
            let constants = self.fg_constants.snapshot();
            let next = queue.next_queue_class(&state.records, &constants)
                .and_then(|class| queue.queue(class).front().copied().map(|pending| (pending, class)));
            let (pending, class) = match next {
                Some(next) => next,
                None => {
                    // Original queueForNextBroadcast returns the empty offload
                    // queue when all three are empty. removeNextBroadcast resets
                    // both counters BEFORE its null SomeArgs causes the NPE.
                    queue.active_count_consecutive_urgent = 0;
                    queue.active_count_consecutive_normal = 0;
                    return Err(Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(
                        native_framework::native_throwable_sdk::null_pointer_failure())));
                }
            };
            let active = queue.make_active(pending, class);
            if warm_app.is_some() {
                (Some(BroadcastDispatch::Deliver { process: process.clone(), record: pending.record,
                    index: pending.index, generation: active.generation }), None)
            } else {
                let target = global.broadcasts.records.get(&pending.record)
                    .and_then(|record| record.receivers.get(pending.index).cloned());
                if matches!(target, Some(BroadcastReceiverTarget::Manifest(_))) {
                    (Some(BroadcastDispatch::ColdStart { process: process.clone(), record: pending.record,
                        index: pending.index, generation: active.generation }), None)
                } else {
                    let effects = complete_active_locked(&mut global.broadcasts, &process,
                        pending.record, pending.index, active.generation, DeliveryState::Failure,
                        "registered receiver process is gone".to_owned());
                    (None, Some(effects))
                }
            }
        };
        if let Some(dispatch) = dispatch { self.execute_dispatch(dispatch)?; }
        if let Some(effects) = failed {
            lock_unpoisoned(&self.diagnostics).push(BroadcastDiagnostic::ProcessStartFailed {
                process, message: "registered receiver cannot cold start".to_owned() });
            self.execute_effects(effects)?;
        }
        Ok(warm_app.is_some() && running_oom_adjusted)
    }

    fn execute_effects(self: &Arc<Self>, effects: Vec<BroadcastEffect>) -> Result<(), Arc<binder::Status>> {
        for effect in effects {
            self.execute_effect(effect)?;
        }
        Ok(())
    }

    fn execute_dispatch(self: &Arc<Self>, dispatch: BroadcastDispatch) -> Result<(), Arc<binder::Status>> {
        // Also covers warm delivery during synchronous ProcessList finish-attach.
        // Reentry on this thread is permitted; no mutable state borrow spans it.
        let _owner = self.state.lock_owner();
        match dispatch {
            BroadcastDispatch::ColdStart {
                process,
                record,
                index,
                generation,
            } => self.execute_cold_start(process, record, index, generation),
            BroadcastDispatch::Deliver {
                process,
                record,
                index,
                generation,
            } => {
                self.execute_delivery(process, record, index, generation)
            }
        }
    }

    fn execute_effect(self: &Arc<Self>, effect: BroadcastEffect) -> Result<(), Arc<binder::Status>> {
        let _owner = self.state.lock_owner();
        match effect {
            BroadcastEffect::ResultTo {
                completed_record,
                retained_record,
                result_to_app,
                receiver,
                local_callback,
                delivery,
            } => {
                // Original resultToApp is this exact strong ProcessRecord/WPC pair. Read its
                // current oneway thread; replacement or removal from ProcessMap is not a
                // reason to look up or substitute another object at result delivery.
                let process = result_to_app.process();
                let trace_pre_boot = delivery.intent.action.as_deref()
                    == Some("android.intent.action.PRE_BOOT_COMPLETED");
                let callback_local = local_callback.as_ref()
                    .map(|callback| Arc::as_ptr(callback) as *const () as usize);
                if trace_pre_boot {
                    if native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
                        native_framework::native_log_output::warning_record(
                            native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                            &format!("DIAG tail phase=preboot.result.enter record={:?} callback_local={callback_local:?} user={} result_pid={} result_uid={} result_start_seq={} payload=REDACTED",
                                completed_record.as_ref().map(|record| record.0), delivery.sending_user_id,
                                process.pid, process.key.uid, process.start_seq));
                    }
                }
                let Some(application_thread) = self.process_list
                    .oneway_thread_for_broadcast_result(result_to_app.as_ref()) else {
                    if trace_pre_boot {
                        native_framework::native_log_output::warning_record(
                            native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                            &format!("DIAG tail phase=preboot.result.no_thread record={:?} callback_local={callback_local:?} user={} payload=REDACTED",
                                completed_record.as_ref().map(|record| record.0), delivery.sending_user_id));
                    }
                    self.release_completed_result(completed_record, retained_record.as_ref());
                    return Ok(());
                };
                #[cfg(target_os = "android")]
                self.oom_adjuster.unfreeze_temporarily(
                    &self.process_list.broadcast_result_record(result_to_app.as_ref()), 2)
                    .map_err(|error| Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(error)))?;
                if delivery.sending_uid.map_or(false, |uid| uid != process.key.uid) {
                    return Err(Arc::new(binder::Status::new_exception_str(
                        binder::ExceptionCode::UNSUPPORTED_OPERATION,
                        Some("P1: shared result identity requires original Package grantImplicitAccess"))));
                }
                if trace_pre_boot {
                    if native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
                        native_framework::native_log_output::warning_record(
                            native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                            &format!("DIAG tail phase=preboot.result.schedule_call record={:?} callback_local={callback_local:?} user={} payload=REDACTED",
                                completed_record.as_ref().map(|record| record.0), delivery.sending_user_id));
                    }
                }
                let dispatch = if let Some(callback) = local_callback {
                    application_thread.schedule_local_result_receiver(
                        Arc::clone(&self.application_threads), &receiver, callback, &delivery)
                } else {
                    application_thread.schedule_registered_receiver(
                        Arc::clone(&self.application_threads), &receiver, &delivery)
                };
                if trace_pre_boot {
                    if native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
                        native_framework::native_log_output::warning_record(
                            native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                            &format!("DIAG tail phase=preboot.result.schedule_return record={:?} callback_local={callback_local:?} user={} ok={} payload=REDACTED",
                                completed_record.as_ref().map(|record| record.0), delivery.sending_user_id,
                                dispatch.is_ok()));
                    }
                }
                if let Err(status) = dispatch {
                    if !native_framework::native_binder_death::is_remote_aidl_exception_status(&status) {
                        return Err(Arc::new(status));
                    }
                    let record_root = retained_record.clone().or_else(|| completed_record.and_then(|id| {
                        self.state.lock().broadcasts.records.retain(&id).map(|record| (id, record))
                    }));
                    let record = record_root.map(|(id, root)| {
                        let record = lock_unpoisoned(&root);
                        // BroadcastId is the original retained record's stable Native object
                        // identity; do not use the moved map value or a delivery clone's address.
                        let label = record.request.intent.action.clone()
                            .unwrap_or_else(|| record.request.intent.to_string());
                        format!("BroadcastRecord{{{:x} {label}/u{}}}",
                            id.0 as u32, record.request.user_id)
                    });
                    let app = self.process_list.broadcast_result_process_description(result_to_app.as_ref());
                    let description = original_remote_result_text(&status);
                    let (Some(description), Some(record), Some(app)) = (description, record, app) else {
                        lock_unpoisoned(&self.diagnostics).push(
                            BroadcastDiagnostic::ApplicationThreadCallFailed {
                                process: process.key.clone(), operation: "P1: original result RemoteException log readout",
                                message: status.to_string(),
                            });
                        return Err(Arc::new(status));
                    };
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "BroadcastQueue",
                        &format!("Failed to schedule result of {record} via {app}: {description}"));
                    self.process_list.kill_undelivered_broadcast_result(result_to_app.as_ref())
                        .map_err(|failure| Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(failure)))?;
                    lock_unpoisoned(&self.diagnostics).push(
                        BroadcastDiagnostic::ApplicationThreadCallFailed {
                            process: process.key.clone(),
                            operation: "schedule broadcast result",
                            message: status.to_string(),
                        },
                    );
                }
                self.release_completed_result(completed_record, retained_record.as_ref());
            }
            BroadcastEffect::ResultToAppReceiptMissing => {
                lock_unpoisoned(&self.diagnostics)
                    .push(BroadcastDiagnostic::ResultToAppReceiptMissing);
                return Err(Arc::new(binder::Status::new_exception_str(
                    binder::ExceptionCode::UNSUPPORTED_OPERATION,
                    Some("P1: accepted remote resultTo has no original ProcessRecord receipt"))));
            }
            BroadcastEffect::EnqueueOomAdj { app } => {
                // notifyStoppedRunning only adds the exact queue.app to the pending set.
                self.oom_adjuster.enqueue_process(&app)
                    .map_err(|failure| Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(failure)))?;
            }
            BroadcastEffect::RetireReceiverApp(app) => drop(app),
            BroadcastEffect::CancelTimeout { token } => {
                let events = lock_unpoisoned(&self.events).clone();
                if let Some(events) = events {
                    for what in [2, 3] {
                        let _ = events.handler().remove_messages_with_token(what, Some(token));
                    }
                }
            }
        }
        Ok(())
    }

    fn release_completed_result(&self, record_id: Option<BroadcastId>,
        retained: Option<&(BroadcastId, Arc<Mutex<BroadcastRecord>>)>) {
        if let Some((_, root)) = retained {
            let retired = {
                let mut record = lock_unpoisoned(root);
                (record.request.result_to.take(), record.local_result_to.take())
            };
            drop(retired);
        }
        let Some(record_id) = record_id else { return; };
        // Scheduling succeeded, there was no live oneway thread, or the original Remote
        // catch finished. An unchecked scheduling failure does not reach this release.
        let record = { self.state.lock().broadcasts.records.remove(&record_id) };
        drop(record); // final Binder/callback release outside the temporary data borrow
    }

    fn prepare_delivery(
        &self,
        process: &ProcessKey,
        record_id: BroadcastId,
        index: usize,
        generation: u64,
    ) -> Option<(
        BroadcastCaller,
        BroadcastPolicyContext,
        BroadcastRequest,
        BroadcastReceiverTarget,
        BroadcastDelivery,
    )> {
        let global = self.state.lock();
        let queue = global.broadcasts.process_queues.get(process)?;
        if !active_matches(queue, record_id, index, generation) {
            return None;
        }
        let record = global.broadcasts.records.get(&record_id)?;
        let target = record.receivers.get(index)?.clone();
        let delivery = make_delivery(&record, index);
        Some((
            record.caller.clone(),
            record.policy_context.clone(),
            record.request.clone(),
            target,
            delivery,
        ))
    }

    fn check_delivery_policy(
        &self,
        caller: &BroadcastCaller,
        context: &BroadcastPolicyContext,
        request: &BroadcastRequest,
        target: &BroadcastReceiverTarget,
    ) -> Result<(), BroadcastPolicyFailure> {
        self.delivery_policy
            .check_delivery(request, caller, context, target)
    }

    /// `BroadcastQueueModernImpl.scheduleReceiverColdLocked` consults the skip policy before
    /// requesting a process start, then consults it again on the warm delivery path. Reserve the
    /// sole cold-start slot under the AMS lock, perform owner calls lock-free, and revalidate the
    /// exact active generation before mutating ProcessList.
    fn execute_cold_start(
        self: &Arc<Self>,
        process: ProcessKey,
        record_id: BroadcastId,
        index: usize,
        generation: u64,
    ) -> Result<(), Arc<binder::Status>> {
        let Some(mut prepared) = self.prepare_delivery(&process, record_id, index, generation)
        else {
            return Ok(());
        };
        let BroadcastReceiverTarget::Manifest(receiver) = &prepared.3 else {
            {
                let mut global = self.state.lock();
                let active = global
                    .broadcasts
                    .process_queues
                    .get(&process)
                    .map_or(false, |queue| {
                        active_matches(queue, record_id, index, generation)
                    });
                if active && global.broadcasts.pending_cold_start.as_ref() == Some(&process) {
                    global.broadcasts.pending_cold_start = None;
                }
            }
            self.fail_delivery(
                process,
                record_id,
                index,
                generation,
                "registered receiver cannot cold start",
            )?;
            return Ok(());
        };
        if let Err(reason) =
            self.check_delivery_policy(&prepared.0, &prepared.1, &prepared.2, &prepared.3)
        {
            let reason = match reason {
                BroadcastPolicyFailure::Exception(status) => return Err(status),
                BroadcastPolicyFailure::Skip(reason) => reason,
            };
            {
                let mut global = self.state.lock();
                let active = global
                    .broadcasts
                    .process_queues
                    .get(&process)
                    .map_or(false, |queue| {
                        active_matches(queue, record_id, index, generation)
                    });
                if active && global.broadcasts.pending_cold_start.as_ref() == Some(&process) {
                    global.broadcasts.pending_cold_start = None;
                }
            }
            self.skip_delivery(&process, record_id, index, generation, reason)?;
            return Ok(());
        }
        if let Err(reason) = specialize_delivery(&prepared.2, &prepared.3, &mut prepared.4) {
            {
                let mut global = self.state.lock();
                let active = global
                    .broadcasts
                    .process_queues
                    .get(&process)
                    .map_or(false, |queue| {
                        active_matches(queue, record_id, index, generation)
                    });
                if active && global.broadcasts.pending_cold_start.as_ref() == Some(&process) {
                    global.broadcasts.pending_cold_start = None;
                }
            }
            self.skip_delivery(&process, record_id, index, generation, reason)?;
            return Ok(());
        }

        let mut start_attempt = None;
        let outcome = {
            let mut global = self.state.lock();
            let active = global
                .broadcasts
                .process_queues
                .get(&process)
                .map_or(false, |queue| {
                    active_matches(queue, record_id, index, generation)
                });
            if !active {
                if global.broadcasts.pending_cold_start.as_ref() == Some(&process) {
                    global.broadcasts.pending_cold_start = None;
                }
                ColdStartOutcome::Stale
            } else if global.broadcasts.pending_cold_start.as_ref() != Some(&process) {
                ColdStartOutcome::Stale
            } else {
                self.process_list.note_package_locked(
                    &mut global.processes,
                    &process,
                    receiver.process.package_uid,
                    &receiver.process.package_name,
                );
                if global
                    .processes
                    .snapshot(&process)
                    .map_or(false, |process| {
                        process.attached && process.application_thread.is_some()
                    })
                {
                    global.broadcasts.pending_cold_start = None;
                    ColdStartOutcome::BecameWarm(BroadcastDispatch::Deliver {
                        process: process.clone(),
                        record: record_id,
                        index,
                        generation,
                    })
                } else {
                    let hosting = HostingRecord {
                        hosting_type: HostingType::Broadcast,
                        name: Some(receiver.component.flatten_to_string()),
                        action: prepared.2.intent.action.clone(),
                        defining_package_name: Some(receiver.process.package_name.clone()),
                        defining_process_name: Some(receiver.process.key.process_name.clone()),
                    };
                    let processes_ready = global.processes_ready;
                    let started = self.process_list.request_broadcast_start_locked(
                        &mut global.processes,
                        BroadcastBootStartState {
                            processes_ready,
                            allow_while_booting:
                                prepared.2.intent.flags & FLAG_RECEIVER_BOOT_UPGRADE != 0,
                        },
                        receiver.process.clone(),
                        receiver.package_generation,
                        Arc::clone(&receiver.launch),
                        hosting,
                    );
                    // Keep the exact selected app through original RuntimeException
                    // recovery. End only the data borrow, not the surrounding AMS
                    // monitor, before forceStop can call back into these owners.
                    let app = global.processes.receiver_record_for_broadcast_key(&process)
                        .map(|record| record.retained_service_reference()).transpose()
                        .map_err(|failure| Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(failure)))?;
                    start_attempt = Some((started, app));
                    ColdStartOutcome::Pending
                }
            }
        };
        let outcome = if let Some((started, app)) = start_attempt {
                let (attempt, returned_record) = match started {
                    Ok((disposition, record)) => (Ok(disposition), Some(record)),
                    Err(error) => (Err(error), None),
                };
                let disposition = self.process_list.complete_start_attempt(attempt, app.as_ref())
                    .map_err(|error| Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(
                        error.into_callback_failure())))?;
                let mut global = self.state.lock();
                if !global.broadcasts.process_queues.get(&process).map_or(false, |queue|
                    active_matches(queue, record_id, index, generation)) {
                    ColdStartOutcome::Stale
                } else {
                    global.broadcasts.process_queues.get_mut(&process)
                        .expect("same locked active BroadcastProcessQueue disappeared").app =
                        if disposition == ProcessStartDisposition::StartFailed { None } else { returned_record };
                    match disposition {
                        ProcessStartDisposition::StartFailed => {
                            global.broadcasts.pending_cold_start = None;
                            let message = "startProcessLocked failed".to_owned();
                            let effects = complete_active_locked(&mut global.broadcasts, &process,
                                record_id, index, generation, DeliveryState::Failure, message.clone());
                            ColdStartOutcome::Failed { message, effects }
                        }
                        ProcessStartDisposition::AlreadyRunning { .. } => {
                            if global.processes.snapshot(&process).map_or(false, |record|
                                record.attached && record.application_thread.is_some()) {
                                global.broadcasts.pending_cold_start = None;
                                ColdStartOutcome::BecameWarm(BroadcastDispatch::Deliver {
                                    process: process.clone(), record: record_id, index, generation,
                                })
                            } else { ColdStartOutcome::Pending }
                        }
                        ProcessStartDisposition::AlreadyPending { .. }
                        | ProcessStartDisposition::Held
                        | ProcessStartDisposition::Enqueued { .. } => ColdStartOutcome::Pending,
                    }
                }
        } else { outcome };
        match outcome {
            ColdStartOutcome::BecameWarm(dispatch) => {
                let (app, running_oom_adjusted) = {
                    let global = self.state.lock();
                    let queue = global.broadcasts.process_queues.get(&process)
                        .expect("same cold-start BroadcastProcessQueue disappeared");
                    (queue.app.clone(), queue.running_oom_adjusted)
                };
                if let Some(app) = app.as_ref() { self.notify_started_running(app, running_oom_adjusted)?; }
                self.oom_adjuster.update_pending_targets(3)
                    .map_err(|failure| Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(failure)))?;
                self.execute_dispatch(dispatch)?;
            }
            ColdStartOutcome::Pending | ColdStartOutcome::Stale => {}
            ColdStartOutcome::Failed { message, effects } => {
                lock_unpoisoned(&self.diagnostics)
                    .push(BroadcastDiagnostic::ProcessStartFailed { process, message });
                self.execute_effects(effects)?;
                self.enqueue_update(0);
            }
        }
        Ok(())
    }

    fn execute_delivery(
        self: &Arc<Self>,
        process: ProcessKey,
        record_id: BroadcastId,
        index: usize,
        generation: u64,
    ) -> Result<(), Arc<binder::Status>> {
        let Some(mut prepared) = self.prepare_delivery(&process, record_id, index, generation)
        else {
            return Ok(());
        };
        let Some(mut snapshot) = self.process_list.snapshot(&process) else {
            self.fail_delivery(process, record_id, index, generation, "process is gone")?;
            return Ok(());
        };
        if let BroadcastReceiverTarget::Registered { pid, start_seq, .. } = &prepared.3 {
            if snapshot.pid != *pid || snapshot.start_seq != *start_seq {
                self.skip_delivery(
                    &process,
                    record_id,
                    index,
                    generation,
                    "registered receiver process generation changed".to_owned(),
                )?;
                return Ok(());
            }
        }
        #[cfg(target_os = "android")]
        {
            let app = self.state.lock().broadcasts.process_queues.get(&process)
                .and_then(|queue| queue.app.clone());
            if let Some(app) = app {
                self.oom_adjuster.unfreeze_temporarily(&app, 3)
                    .map_err(|error| Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(error)))?;
                if !app.broadcast_process_warm() {
                    self.fail_delivery(process, record_id, index, generation,
                        "process died during cached thaw")?;
                    return Ok(());
                }
            }
        }
        if snapshot.in_full_backup {
            self.skip_delivery(
                &process,
                record_id,
                index,
                generation,
                "isInFullBackup".to_owned(),
            )?;
            return Ok(());
        }
        if let Err(reason) =
            self.check_delivery_policy(&prepared.0, &prepared.1, &prepared.2, &prepared.3)
        {
            let reason = match reason {
                BroadcastPolicyFailure::Exception(status) => return Err(status),
                BroadcastPolicyFailure::Skip(reason) => reason,
            };
            self.skip_delivery(&process, record_id, index, generation, reason)?;
            return Ok(());
        }
        // dispatchReceivers commits the CPU/soft-timeout prefix before granting background
        // starts, applying the temporary allowlist, or marking this receiver SCHEDULED.
        // In particular, a typed failure/reentry in AMS/OOM/DeviceIdle observes that exact prefix.
        let timeout_sample = if self.process_list.processes_ready()
            && !prepared.2.timeout_exempt
            && !prepared.4.assume_delivered
        {
            match self.process_list.sample_cpu_delay_time(&snapshot) {
                Ok(sample) => Some(sample),
                Err(error) => {
                    let message = error.to_string();
                    lock_unpoisoned(&self.diagnostics).push(
                        BroadcastDiagnostic::CpuDelayTimeUnavailable {
                            process: process.clone(),
                            message: message.clone(),
                        },
                    );
                    self.fail_delivery(process, record_id, index, generation, &message)?;
                    return Ok(());
                }
            }
        } else {
            None
        };
        if let Some(sample) = timeout_sample.as_ref() {
            snapshot = sample.process().clone();
        }
        let timeout_token = {
            let mut global = self.state.lock();
            let active = global
                .broadcasts
                .process_queues
                .get(&process)
                .map_or(false, |queue| {
                    active_matches(queue, record_id, index, generation)
                });
            let process_is_current = global
                .processes
                .snapshot(&process)
                .map_or(false, |current| {
                    current.pid == snapshot.pid
                        && current.start_seq == snapshot.start_seq
                        && current.application_thread == snapshot.application_thread
                        && current.attached
                });
            if !active || !process_is_current {
                return Ok(());
            }
            let token = timeout_sample.as_ref().map(|_| ObjectToken::new());
            if let Some(active) = global
                .broadcasts
                .process_queues
                .get_mut(&process)
                .and_then(|queue| queue.active.as_mut())
            {
                active.timeout_token = token;
            }
            token
        };

        if let Some((timeout_token, timeout_sample)) = timeout_token.zip(timeout_sample) {
            let constants = if prepared.2.intent.flags & FLAG_RECEIVER_FOREGROUND != 0 {
                self.fg_constants.snapshot()
            } else {
                self.bg_constants.snapshot()
            };
            let soft_timeout_millis = if prepared.2.intent.flags & FLAG_RECEIVER_FOREGROUND != 0 {
                constants.foreground_timeout_millis
            } else {
                constants.background_timeout_millis
            };
            let events = lock_unpoisoned(&self.events).clone()
                .ok_or_else(|| Arc::new(binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER, None::<&str>)))?;
            let result = events.send_delayed(
                BroadcastQueueEvent::TimeoutSoft(BroadcastSoftTimeout {
                    target: BroadcastTimeoutTarget {
                        process: process.clone(),
                        expected_process: Box::new(timeout_sample.process().clone()),
                        record: record_id,
                        index,
                        generation,
                    },
                    expected_process: Box::new(timeout_sample.process().clone()),
                    last_cpu_delay_millis: timeout_sample.milliseconds(),
                    soft_timeout_millis,
                    timeout_token,
                }),
                soft_timeout_millis,
                MessageOptions {
                    what: 2,
                    object_token: Some(timeout_token),
                    ..MessageOptions::default()
                },
            );
            // The original Handler.sendMessageDelayed false result is ignored. A real typed
            // enqueue failure is not rewritten into receiver failure or a string diagnostic.
            match result {
                Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => {},
                Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) =>
                    return Err(Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(error))),
                Err(error) => return Err(Arc::new(
                    native_framework::native_binder_death::failure::callback_failure_to_status(
                        CallbackFailure::new(error)))),
            }
        }

        let granted_background_start_privileges = {
            let mut global = self.state.lock();
            if !global.broadcasts.process_queues.get(&process).map_or(false, |queue|
                active_matches(queue, record_id, index, generation)) {
                return Ok(());
            }
            global.processes.add_or_update_background_start_privileges(
                &process,
                BackgroundStartPrivilegeEntity::Broadcast(record_id.0),
                prepared.2.background_start_privileges.clone(),
            )
        };
        if granted_background_start_privileges {
            self.schedule_background_start_privilege_removal(
                process.clone(), record_id,
                prepared.2.intent.flags & FLAG_RECEIVER_FOREGROUND != 0)?;
        }

        if prepared.2.options.has_temporary_allowlist() {
            let source = lock_unpoisoned(&self.temporary_allowlist).clone();
            let source = source.ok_or_else(|| Arc::new(binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER, None::<&str>)))?;
            let label = prepared.2.intent.action.clone()
                .unwrap_or_else(|| prepared.2.intent.to_string());
            let result = source.apply_temporary_allowlist(BroadcastTemporaryAllowlistRequest {
                        target_process: snapshot.key.clone(),
                        target_pid: snapshot.pid,
                        target_start_seq: snapshot.start_seq,
                        target_uid: snapshot.key.uid,
                        // The modern queue preserves the positive Java long duration.
                        duration_millis: prepared.2.options.temporary_allowlist_duration_millis as u64,
                        allowlist_type: prepared.2.options.temporary_allowlist_type,
                        reason_code: prepared.2.options.temporary_allowlist_reason_code,
                        reason: Some(format!("{:x} {label}/u{}",
                            record_id.0 as u32, prepared.2.user_id)),
                        calling_uid: prepared.0.uid,
                    });
            result.map_err(|error|
                Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(error)))?;
        }

        {
            let global = self.state.lock();
            if !global.broadcasts.process_queues.get(&process).map_or(false, |queue|
                active_matches(queue, record_id, index, generation)) {
                return Ok(());
            }
            if let Some(mut record) = global.broadcasts.records.get_mut(&record_id) {
                record.set_delivery_state(index, DeliveryState::Scheduled, "scheduled".to_owned());
            };
        }
        // Original getReceiverIntent and live application-thread lookup follow SCHEDULED,
        // including their normal failure cleanup; neither may move ahead of the prefixes above.
        if let Err(reason) = specialize_delivery(&prepared.2, &prepared.3, &mut prepared.4) {
            self.skip_delivery(&process, record_id, index, generation, reason)?;
            return Ok(());
        }
        let Some((application_thread, receiver_process)) = self.process_list
            .oneway_thread_for_broadcast_delivery(&snapshot) else {
            self.fail_delivery(
                process,
                record_id,
                index,
                generation,
                "application thread is absent",
            )?;
            return Ok(());
        };

        // Original notifyScheduleRegisteredReceiver/notifyScheduleReceiver precede the
        // ApplicationThread call (and manifest package bookkeeping). The source ID filter
        // runs before target-package, clocks, UID state or the UsageStats LocalService.
        if prepared.2.options.id_for_response_event > 0 {
            let target_package = prepared.2.intent.package_name.as_deref().or_else(||
                prepared.2.intent.component.as_ref().map(ComponentName::package_name));
            if target_package.is_some() {
                return Err(Arc::new(binder::Status::new_exception_str(
                    binder::ExceptionCode::UNSUPPORTED_OPERATION,
                    Some("BroadcastQueue reportBroadcastDispatched positive response ID writer is unpaired"))));
            }
        }

        if let BroadcastReceiverTarget::Manifest(receiver) = &prepared.3 {
            if let Err(message) = self.package.set_package_stopped_state(
                &receiver.process.package_name,
                false,
                receiver.process.user_id,
            ) {
                lock_unpoisoned(&self.diagnostics).push(BroadcastDiagnostic::PackageUnstopFailed {
                    package_name: receiver.process.package_name.clone(),
                    user_id: receiver.process.user_id,
                    message,
                });
            }
        }

        let operation;
        let call = match &prepared.3 {
            BroadcastReceiverTarget::Registered { receiver, .. } => {
                operation = "scheduleRegisteredReceiver";
                application_thread.schedule_registered_receiver(
                    Arc::clone(&self.application_threads),
                    receiver,
                    &prepared.4,
                )
            }
            BroadcastReceiverTarget::Manifest(receiver) => {
                operation = "scheduleReceiver";
                application_thread.schedule_manifest_receiver(
                    Arc::clone(&self.application_threads),
                    receiver,
                    &prepared.4,
                )
            }
        };
        if let Err(status) = call {
            // BroadcastQueueModernImpl catches RemoteException, not an arbitrary
            // local Exception/Error or opaque callback failure. Keep that original
            // Status/Throwable and every committed prefix when it escapes.
            if !native_framework::native_binder_death::is_remote_aidl_exception_status(&status) {
                return Err(Arc::new(status));
            }
            let message = status.to_string();
            lock_unpoisoned(&self.diagnostics).push(
                BroadcastDiagnostic::ApplicationThreadCallFailed {
                    process: process.clone(),
                    operation,
                    message: message.clone(),
                },
            );
            // Original app.killLocked precedes failure completion. It does not
            // remove/restart the ProcessRecord or cancel the already-posted
            // background-start privilege timeout; real death owns that cleanup.
            self.process_list.kill_undelivered_broadcast(&receiver_process)
                .map_err(|failure| Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(failure)))?;
            if matches!(prepared.3, BroadcastReceiverTarget::Manifest(_)) {
                let effects = {
                    let mut global = self.state.lock();
                    requeue_active_locked(
                        &mut global.broadcasts,
                        &process,
                        record_id,
                        index,
                        generation,
                        format!("application-thread call failed: {message}"),
                    )
                };
                self.execute_effects(effects)?;
            } else {
            self.fail_delivery(process, record_id, index, generation, &message)?;
            }
            self.enqueue_update(0);
            return Ok(());
        }
        if prepared.4.assume_delivered {
            let effects = {
                let mut global = self.state.lock();
                complete_active_locked(
                    &mut global.broadcasts,
                    &process,
                    record_id,
                    index,
                    generation,
                    DeliveryState::Delivered,
                    "assuming delivered".to_owned(),
                )
            };
            self.execute_effects(effects)?;
            self.enqueue_update(0);
        }
        Ok(())
    }

    fn skip_delivery(
        self: &Arc<Self>,
        process: &ProcessKey,
        record_id: BroadcastId,
        index: usize,
        generation: u64,
        reason: String,
    ) -> Result<(), Arc<binder::Status>> {
        lock_unpoisoned(&self.diagnostics).push(BroadcastDiagnostic::DeliverySkipped {
            record_id: record_id.0,
            receiver_index: index,
            reason: reason.clone(),
        });
        let effects = {
            let mut global = self.state.lock();
            complete_active_locked(
                &mut global.broadcasts,
                process,
                record_id,
                index,
                generation,
                DeliveryState::Skipped,
                reason,
            )
        };
        self.execute_effects(effects)?;
        self.enqueue_update(0);
        Ok(())
    }

    fn fail_delivery(
        self: &Arc<Self>,
        process: ProcessKey,
        record: BroadcastId,
        index: usize,
        generation: u64,
        reason: &str,
    ) -> Result<(), Arc<binder::Status>> {
        let effects = {
            let mut global = self.state.lock();
            complete_active_locked(
                &mut global.broadcasts,
                &process,
                record,
                index,
                generation,
                DeliveryState::Failure,
                reason.to_owned(),
            )
        };
        self.execute_effects(effects)?;
        self.enqueue_update(0);
        Ok(())
    }

    fn timeout_is_current(
        &self,
        target: &BroadcastTimeoutTarget,
        timeout_token: ObjectToken,
    ) -> bool {
        let global = self.state.lock();
        let active_is_current = global
            .broadcasts
            .process_queues
            .get(&target.process)
            .and_then(|queue| queue.active.as_ref())
            .map_or(false, |active| {
                active.pending.record == target.record
                    && active.pending.index == target.index
                    && active.generation == target.generation
                    && active.timeout_token == Some(timeout_token)
            });
        let process_is_current =
            global
                .processes
                .snapshot(&target.process)
                .map_or(false, |current| {
                    current.pid == target.expected_process.pid
                        && current.start_seq == target.expected_process.start_seq
                        && current.application_thread == target.expected_process.application_thread
                        && current.attached
                });
        active_is_current && process_is_current
    }

    /// API-34's soft receiver timeout samples the exact same ProcessRecord generation again and
    /// extends once by its runnable-but-waiting CPU delay. The hard timeout remains a separate
    /// message on AMS's existing main Handler so a concurrent `finishReceiver` can cancel both
    /// messages through their shared object token.
    fn handle_timeout_soft(self: &Arc<Self>, timeout: BroadcastSoftTimeout)
        -> Result<(), Arc<binder::Status>> {
        // deliveryTimeoutSoft() retains mService through CPU sampling and posting.
        let _owner = self.state.lock_owner();
        let BroadcastSoftTimeout {
            target,
            expected_process,
            last_cpu_delay_millis,
            soft_timeout_millis,
            timeout_token,
        } = timeout;
        if !self.timeout_is_current(&target, timeout_token) {
            return Ok(());
        }
        let current_cpu_delay_millis = match self
            .process_list
            .sample_cpu_delay_time(expected_process.as_ref())
        {
            Ok(sample) => sample.milliseconds(),
            Err(error) => {
                let message = error.to_string();
                lock_unpoisoned(&self.diagnostics).push(
                    BroadcastDiagnostic::CpuDelayTimeUnavailable {
                        process: target.process.clone(),
                        message: message.clone(),
                    },
                );
                self.fail_delivery(
                    target.process,
                    target.record,
                    target.index,
                    target.generation,
                    &message,
                )?;
                return Ok(());
            }
        };
        if !self.timeout_is_current(&target, timeout_token) {
            return Ok(());
        }

        // `MathUtils.constrain(current - last, 0, softTimeoutMillis)`: a lower raw kernel
        // counter has the same zero-extension result as the source expression, while an actual
        // unavailable counter was rejected above rather than silently treated as zero.
        let hard_timeout_millis = current_cpu_delay_millis
            .saturating_sub(last_cpu_delay_millis)
            .min(soft_timeout_millis);
        let accepted = lock_unpoisoned(&self.events)
            .as_ref()
            .map(|events| {
                events
                    .send_delayed(
                        BroadcastQueueEvent::TimeoutHard(target.clone()),
                        hard_timeout_millis,
                        MessageOptions {
                            what: 3,
                            object_token: Some(timeout_token),
                            ..MessageOptions::default()
                        },
                    )
                    .is_ok()
            })
            .unwrap_or(false);
        if !accepted {
            self.fail_delivery(
                target.process,
                target.record,
                target.index,
                target.generation,
                "broadcast hard timeout queue is closed",
            )?;
        }
        Ok(())
    }

    fn handle_timeout_hard(self: &Arc<Self>, target: BroadcastTimeoutTarget)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // deliveryTimeoutHard() also includes resultTo, ANR and demotion effects.
        let _owner = self.state.lock_owner();
        let (effects, timeout) = {
            let mut global = self.state.lock();
            let active_is_current = global
                .broadcasts
                .process_queues
                .get(&target.process)
                .map_or(false, |queue| {
                    active_matches(queue, target.record, target.index, target.generation)
                });
            if !active_is_current {return Ok(());}
            let process_root = global.broadcasts.process_queues.get(&target.process)
                .and_then(|queue| queue.app.as_ref())
                .map(super::process::ProcessAnrReference::from_report).transpose()?;
            let timeout = if process_root.as_ref().map_or(false, |process| !process.is_debugging()) {
                let record = global
                    .broadcasts
                    .records
                    .get(&target.record)
                    .expect("current broadcast timeout lost its record");
                let receiver = record
                    .receivers
                    .get(target.index)
                    .expect("current broadcast timeout lost its receiver");
                let (receiver_package, receiver_class) = match receiver {
                    BroadcastReceiverTarget::Registered { package_name, .. } =>
                        (package_name.clone(), None),
                    BroadcastReceiverTarget::Manifest(receiver) => (
                        receiver.component.package_name().to_owned(),
                        Some(receiver.component.class_name().to_owned()),
                    ),
                };
                let mut log_intent = record.request.intent.clone();
                if let Some(class) = &receiver_class {
                    log_intent.component = Some(ComponentName::new(receiver_package.clone(), class.clone()));
                } else { log_intent.package_name = Some(receiver_package.clone()); }
                let timeout = native_framework::native_timeout_record::TimeoutRecord::for_broadcast_receiver(
                    format!("Broadcast of {log_intent}"));
                Some(BroadcastReceiverTimeout {
                    process: process_root.expect("same nonnull original queue.app"),
                    intent: record.request.intent.clone(),
                    receiver_package,
                    receiver_class,
                    timeout,
                })
            } else {
                None
            };
            if let Some(mut record) = global.broadcasts.records.get_mut(&target.record) {
                record.anr_count = record.anr_count.saturating_add(1);
            }
            let effects = complete_active_locked(
                &mut global.broadcasts,
                &target.process,
                target.record,
                target.index,
                target.generation,
                DeliveryState::TimedOut,
                "delivery timeout".to_owned(),
            );
            (effects, timeout)
        };
        let mut result_effects = Vec::new();
        let mut post_anr_effects = Vec::new();
        for effect in effects {
            if matches!(
                &effect,
                BroadcastEffect::ResultTo { .. }
                    | BroadcastEffect::ResultToAppReceiptMissing
            ) {
                result_effects.push(effect);
            } else {
                post_anr_effects.push(effect);
            }
        }
        // BroadcastQueueModernImpl's setDeliveryState schedules resultTo at the terminal
        // beyond-count transition before finishReceiverActiveLocked enters appNotResponding.
        self.execute_effects(result_effects).map_err(broadcast_status_failure)?;
        // The source is mandatory for accepted timeout-eligible records and immutable after
        // attachment, so absence here indicates a broken construction invariant.
        if let Some(timeout) = timeout {
            let process = timeout.process.key().clone();
            let source = lock_unpoisoned(&self.anr).clone();
            let result = source
                .ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other, "broadcast ANR source detached")))
                .and_then(|source| source.app_not_responding(timeout));
            if let Err(error) = result {
                lock_unpoisoned(&self.diagnostics)
                    .push(BroadcastDiagnostic::AnrCallFailed { process, message: error.to_string() });
                return Err(error);
            }
        }
        // demoteFromRunning/OOM bookkeeping follows the ANR call in API 34.
        self.execute_effects(post_anr_effects).map_err(broadcast_status_failure)?;
        self.enqueue_update(0);
        Ok(())
    }

    fn schedule_background_start_privilege_removal(
        &self,
        process: ProcessKey,
        record: BroadcastId,
        foreground: bool,
    ) -> Result<(), Arc<binder::Status>> {
        let constants = if foreground { self.fg_constants.snapshot() }
            else { self.bg_constants.snapshot() };
        let events = lock_unpoisoned(&self.events).clone()
            .ok_or_else(|| Arc::new(binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, None::<&str>)))?;
        match events.send_delayed(
            BroadcastQueueEvent::RemoveBackgroundStartPrivileges { process, record },
            constants.allow_bg_activity_start_timeout_millis,
            MessageOptions { what: 4, ..MessageOptions::default() },
        ) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) =>
                Err(Arc::new(native_framework::native_binder_death::failure::callback_failure_to_status(error))),
            Err(error) => Err(Arc::new(
                native_framework::native_binder_death::failure::callback_failure_to_status(
                    CallbackFailure::new(error)))),
        }
    }

    fn remove_background_start_privileges(&self, process: &ProcessKey, record: BroadcastId) {
        self.state
            .lock()
            .processes
            .remove_background_start_privileges(
                process,
                BackgroundStartPrivilegeEntity::Broadcast(record.0),
            );
    }
}

// Throwable.toString's original virtual description, held by the producer's independent
// lease until the mature text owner finishes. No callback C definition or replacement type.
fn original_remote_result_text(status: &binder::Status) -> Option<String> {
    let original = native_framework::native_binder_death::proxy::uncaught_exception(status)?;
    struct Lease(*mut std::ffi::c_void, unsafe extern "C" fn(*mut std::ffi::c_void));
    impl Drop for Lease {
        fn drop(&mut self) { unsafe { (self.1)(self.0); } }
    }
    let _lease = Lease(original.error.payload,
        original.error.destroy.expect("original RemoteException lease owner"));
    if original.readout.context.is_null() { return None; }
    let describe = original.readout.operations.describe?;
    let text = unsafe { native_throwable_text_abi::Description::described(
        "", original.readout.context, describe) };
    if text.code() != 0 { return None; }
    String::from_utf16(text.message()?).ok()
}

impl Drop for BroadcastQueueInner {
    fn drop(&mut self) {
        if let Some((controller, handle)) = lock_unpoisoned(&self.uid_observer).take() {
            controller.unregister(handle);
        }
    }
}

impl ProcessLifecycleHooks for BroadcastProcessLifecycleHooks {
    fn process_finished_attach(
        &self,
        shared: &SharedActivityManagerState,
        process: &ProcessSnapshot,
        record: &ProcessServiceReference,
    ) -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(false);
        };
        let app = record.report_reference();
        let freezable = app.broadcast_process_freezable();
        inner.set_queue_process(&process.key, Some(app), freezable)?;
        let mut state = shared.lock();
        // onApplicationAttachedLocked only schedules when this is the one queue
        // occupying mRunningColdStart. An active warm queue is not a new delivery
        // request; scheduling it again would duplicate an outstanding receiver.
        if state.broadcasts.pending_cold_start.as_ref() != Some(&process.key) {
            return Ok(false);
        }
        let Some(queue) = state
            .broadcasts
            .process_queues
            .get(&process.key) else {
                return Ok(false);
            };
        let active = queue.active.clone();
        let app = queue.app.clone();
        let running_oom_adjusted = queue.running_oom_adjusted;
        state.broadcasts.pending_cold_start = None;
        drop(state);
        if let Some(app) = app.as_ref() {
            inner.notify_started_running(app, running_oom_adjusted)
                .map_err(broadcast_status_failure)?;
        }
        inner.oom_adjuster.update_pending_targets(3)?;
        let process_key = process.key.clone();
        if let Some(active) = active {
            inner.execute_dispatch(BroadcastDispatch::Deliver {
                process: process_key,
                record: active.pending.record,
                index: active.pending.index,
                generation: active.generation,
            }).map_err(|status| unsafe { native_framework::native_context_abi::StatusRef::borrow(&status)
                .copy_result().expect_err("Broadcast dispatch returned an error status") })
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            // AOSP onApplicationAttachedLocked reports work when it dispatches the waiting
            // cold-start receiver, independent of when finishReceiver later arrives.
            inner.enqueue_update(0);
            return Ok(true);
        }
        // Clearing the cold-start slot permits another process to start even
        // when this receiver awaits an asynchronous finishReceiver callback.
        inner.enqueue_update(0);
        Ok(true)
    }

    fn process_died_locked(
        &self,
        state: &mut ActivityManagerState,
        death: &ProcessDeathResult,
        _allow_restart: bool,
        phase: ProcessDeathPhase,
    ) -> Option<ProcessLifecyclePostAction> {
        if phase == ProcessDeathPhase::Receivers {
            // ProcessReceiverRecord cleanup calls removeReceiverLocked before
            // Provider cleanup. Do not finish/demote a queue in that operation;
            // onApplicationCleanupLocked is a later original sequence point.
            let app = death.record.report_reference();
            let tokens = state.broadcasts.receivers.iter()
                .filter(|(_, receiver)| receiver.app.same_record(&app))
                .map(|(token, _)| token.clone()).collect::<Vec<_>>();
            let mut retired = Vec::new();
            for token in tokens.into_iter().rev() {
                if let Some(receiver) = state.broadcasts.receivers.remove(&token) {
                    for filter in receiver.filters { state.broadcasts.filters.remove(&filter); }
                    retired.push(receiver.app);
                }
            }
            if retired.is_empty() { return None; }
            return Some(Box::new(move || { drop(retired); Ok(()) }));
        }
        if !matches!(phase, ProcessDeathPhase::All | ProcessDeathPhase::Broadcast) { return None; }
        let inner = self.inner.upgrade()?;
        let effects = cleanup_process_locked(&mut state.broadcasts, &death.dead_process.key,
            &death.record.report_reference())?;
        if effects.is_empty()
            && !state
                .broadcasts
                .process_queues
                .contains_key(&death.dead_process.key)
        {
            return None;
        }
        Some(Box::new(move || {
            inner.execute_effects(effects).map_err(broadcast_status_failure)?;
            inner.enqueue_update(0);
            Ok(())
        }))
    }

    fn process_start_timed_out_locked(
        &self,
        state: &mut ActivityManagerState,
        target: super::process::ProcessStartTimeoutTarget<'_>,
    ) -> Option<ProcessLifecyclePostAction> {
        let inner = self.inner.upgrade()?;
        let record = target.record();
        if let super::process::ProcessStartTimeoutTarget::PredecessorSuccessor(_, phase) = target {
            if phase != super::process::ProcessStartTimeoutPhase::Broadcast { return None; }
            let record = record.clone();
            return Some(Box::new(move || {
                let _owner = inner.state.lock_owner();
                let effects = {
                    let mut global = inner.state.lock();
                    cleanup_process_locked(&mut global.broadcasts, record.key(),
                        &record.report_reference())
                };
                if let Some(effects) = effects {
                    inner.execute_effects(effects).map_err(broadcast_status_failure)?;
                    inner.enqueue_update(0);
                }
                Ok(())
            }));
        }
        let effects = cleanup_process_locked(&mut state.broadcasts, record.key(),
            &record.report_reference())?;
        Some(Box::new(move || {
            inner.execute_effects(effects).map_err(broadcast_status_failure)?;
            inner.enqueue_update(0);
            Ok(())
        }))
    }
}

fn caller_process_is_current_locked(
    state: &ActivityManagerState,
    caller: &BroadcastCaller,
    expected: &ProcessSnapshot,
) -> bool {
    state
        .processes
        .snapshot_for_pid(caller.pid)
        .map(|current| {
            caller.process.as_ref() == Some(&current.key)
                && current.key == expected.key
                && current.key.uid == caller.uid
                && current.pid == caller.pid
                && current.start_seq == expected.start_seq
                && current.application_thread == expected.application_thread
                && current.attached
        })
        .unwrap_or(false)
}

enum ScheduleOutcome {
    Promote {
        process: ProcessKey,
        warm_app: Option<ProcessRecordReportReference>,
    },
    Wait(u64),
    Idle,
}

enum ColdStartOutcome {
    BecameWarm(BroadcastDispatch),
    Pending,
    Stale,
    Failed {
        message: String,
        effects: Vec<BroadcastEffect>,
    },
}

fn choose_next_delivery_locked(
    global: &mut ActivityManagerState,
    constants: &BroadcastConstantsState,
    now: u64,
) -> Result<ScheduleOutcome, CallbackFailure> {
    let running = global
        .broadcasts
        .process_queues
        .values()
        .filter(|queue| queue.running)
        .count();
    let mut best: Option<(i64, ProcessKey, PendingDelivery, QueueClass)> = None;
    // Account for structural deque changes from existing removal/demotion consumers.
    let mut invalidated: Vec<_> = global.broadcasts.process_queues.iter()
        .filter(|(_, queue)| !queue.running && queue.runnable_at.is_none())
        .map(|(key, queue)| (queue.creation_order, key.clone())).collect();
    native_framework::native_arrays::stable_sort_by(&mut invalidated,
        |left, right| left.0.cmp(&right.0));
    for (_, key) in invalidated { global.broadcasts.update_runnable_list_with_constants(&key, constants); }
    let keys = global.broadcasts.runnable.clone();
    for process in keys {
        let snapshot = global.processes.snapshot(&process);
        let state = &mut global.broadcasts;
        let queue = state.process_queues.get_mut(&process).expect("same AMS queue membership");
        if queue.running {
            continue;
        }
        if state.pending_cold_start.is_some()
            && !queue.app.as_ref().map_or(false, |app| app.broadcast_process_warm())
        {
            continue;
        }
        let Some((pending, class, runnable_at)) = queue.next_candidate(
            &state.records,
            snapshot.as_ref(),
            now,
            constants,
        ) else {
            continue;
        };
        let urgent = class == QueueClass::Urgent;
        let capacity = constants.max_running_process_queues
            + if urgent {
                constants.extra_running_urgent_process_queues
            } else {
                0
            };
        if running >= capacity {
            continue;
        }
        let candidate = (runnable_at, process, pending, class);
        if best
            .as_ref()
            .map_or(true, |best| candidate.0.cmp(&best.0) == Ordering::Less)
        {
            best = Some(candidate);
        }
    }
    let Some((runnable_at, process, _, _)) = best else {
        return Ok(ScheduleOutcome::Idle);
    };
    if runnable_at == i64::MAX { return Ok(ScheduleOutcome::Idle); }
    if runnable_at > now as i64 {
        return Ok(ScheduleOutcome::Wait(runnable_at as u64));
    }
    // Original pending counters include all queue classes, including broadcasts
    // other than the active candidate. Capture before makeActive removes the head.
    let queue = global.broadcasts.process_queues.get(&process)
        .expect("selected BroadcastProcessQueue disappeared");
    let mut running_oom_adjusted = false;
    for item in queue.urgent.iter().chain(queue.normal.iter()).chain(queue.offload.iter()) {
        let record = global.broadcasts.records.get(&item.record).ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "pending BroadcastProcessQueue entry lost its original BroadcastRecord")))?;
        let target = record.receivers.get(item.index).ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "pending BroadcastProcessQueue entry lost its original receiver index")))?;
        running_oom_adjusted |= record.request.ordered || record.has_result_to()
            || matches!(target, BroadcastReceiverTarget::Manifest(_));
    }
    let warm_app = queue.app.as_ref().filter(|app| app.broadcast_process_warm()).cloned();
    if warm_app.is_none() {
        if global.broadcasts.pending_cold_start.is_some() { return Ok(ScheduleOutcome::Idle); }
        global.broadcasts.pending_cold_start = Some(process.clone());
    }
    let queue = global.broadcasts.process_queues.get_mut(&process)
        .expect("selected BroadcastProcessQueue disappeared");
    queue.running = true;
    queue.running_oom_adjusted = running_oom_adjusted;
    global.broadcasts.runnable.retain(|key| key != &process);
    Ok(ScheduleOutcome::Promote { process, warm_app })
}

fn next_filter_id(state: &mut BroadcastQueueState) -> Result<RegisteredFilterId, BroadcastError> {
    state.next_filter_id = state
        .next_filter_id
        .checked_add(1)
        .ok_or(BroadcastError::IdentifierExhausted)?;
    Ok(RegisteredFilterId(state.next_filter_id))
}

fn next_broadcast_id(state: &mut BroadcastQueueState) -> Result<BroadcastId, BroadcastError> {
    state.next_broadcast_id = state
        .next_broadcast_id
        .checked_add(1)
        .ok_or(BroadcastError::IdentifierExhausted)?;
    Ok(BroadcastId(state.next_broadcast_id))
}

fn collect_matching_stickies_locked(
    state: &BroadcastQueueState,
    calling_uid: u32,
    filter: &IntentFilter,
) -> Vec<StickyBroadcast> {
    let calling_user = i32::try_from(calling_uid / 100_000).unwrap_or(i32::MAX);
    let users = [USER_ALL, calling_user];
    let mut result = Vec::new();
    let actions = if filter.actions.is_empty() {
        vec![None]
    } else {
        filter.actions.iter().cloned().map(Some).collect()
    };
    for action in actions {
        for sticky_user in users {
            if let Some(values) = state.sticky.get(&(sticky_user, action.clone())) {
                result.extend(
                    values
                        .iter()
                        .filter(|sticky| {
                            filter
                                .match_query(&sticky.request.intent.query(), false)
                                .is_some()
                        })
                        .cloned(),
                );
            }
        }
    }
    result
}

fn can_access_unexported_components(uid: u32) -> bool {
    matches!(uid % 100_000, ROOT_UID | SYSTEM_UID)
}

fn resolve_registered_receivers_locked(
    state: &BroadcastQueueState,
    intent: &Intent,
    delivery_users: &[u32],
) -> Vec<BroadcastReceiverTarget> {
    // ActivityManagerService only queries ReceiverResolver when the broadcast
    // has no explicit component.  An explicit broadcast belongs exclusively
    // to the manifest component returned by PackageManager; matching a
    // dynamically registered filter as well would duplicate delivery and
    // expose a component-targeted payload to an unrelated receiver.
    if intent.component.is_some() {
        return Vec::new();
    }
    state
        .filters
        .iter()
        .filter(|(_, filter)| {
            filter.user_id == USER_ALL
                || u32::try_from(filter.user_id)
                    .ok()
                    .map_or(false, |user_id| delivery_users.contains(&user_id))
        })
        .filter(|(_, filter)| filter.filter.match_query(&intent.query(), false).is_some())
        .filter(|(_, filter)| {
            intent
                .package_name
                .as_ref()
                .map_or(true, |package| package == &filter.package_name)
        })
        .map(|(id, filter)| filter.target(*id))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn enqueue_broadcast_locked(
    state: &mut BroadcastQueueState,
    processes: &super::process::ProcessListState,
    caller: BroadcastCaller,
    request: BroadcastRequest,
    receivers: Vec<BroadcastReceiverTarget>,
    result_to_app: Option<ProcessListBroadcastResultReceipt>,
    local_result_to: Option<BroadcastLocalResultTarget>,
    initial_sticky: bool,
) -> Result<BroadcastId, BroadcastError> {
    let id = next_broadcast_id(state)?;
    let blocked = calculate_blocked_until_beyond_count(&receivers, request.ordered);
    let enqueue_uptime_millis = uptime_millis();
    let result = request.initial_result.clone();
    let calling_uid = i32::try_from(caller.uid).map_err(|_| {
        BroadcastError::Permission(format!(
            "Android caller UID {} exceeds the signed range",
            caller.uid
        ))
    })?;
    let policy_context = if initial_sticky {
        BroadcastPolicyContext {
            calling_pid: -1,
            calling_uid: -1,
            calling_package: None,
            calling_feature_id: None,
            original_sticky_calling_uid: Some(caller.uid),
            initial_sticky: true,
        }
    } else {
        BroadcastPolicyContext {
            calling_pid: caller.pid,
            calling_uid,
            calling_package: caller.package_name.clone(),
            calling_feature_id: caller.feature_id.clone(),
            // The normal constructor retains -1 even for the original sticky send. Only the
            // synthetic registerReceiver record carries the original sender UID separately.
            original_sticky_calling_uid: None,
            initial_sticky: false,
        }
    };
    let record = BroadcastRecord {
        caller,
        policy_context,
        request,
        delivery: vec![DeliveryState::Pending; receivers.len()],
        delivery_reasons: vec![String::new(); receivers.len()],
        blocked_until_beyond_count: blocked,
        beyond_count: 0,
        terminal_count: 0,
        result,
        enqueue_uptime_millis,
        result_to_app,
        local_result_to,
        initial_sticky,
        anr_count: 0,
        receivers,
    };
    for (index, receiver) in record.receivers.iter().enumerate() {
        let class = if record.is_urgent() {
            QueueClass::Urgent
        } else if record.is_offload() {
            QueueClass::Offload
        } else {
            QueueClass::Normal
        };
        let foreground = state.uid_foreground.contains(&(receiver.uid() as i32));
        state
            .process_queues
            .entry(receiver.process_key().clone())
            .or_insert_with(|| {
                // Original getOrCreateProcessQueue: setQueueProcess(created,
                // mService.getProcessRecordLocked(processName,uid)) once here.
                let app = processes.receiver_record_for_broadcast_key(receiver.process_key());
                let freezable = app.as_ref().map_or(false, |app| app.broadcast_process_freezable());
                let mut queue = BroadcastProcessQueue { creation_order: (id.0, index), ..Default::default() };
                queue.set_process_and_uid_state(app, foreground, freezable);
                queue
            })
            .enqueue(PendingDelivery { record: id, index }, class);
    }
    let queue_keys: Vec<_> = record.receivers.iter().map(|receiver| receiver.process_key().clone()).collect();
    state.records.insert(id, record);
    for key in queue_keys { state.update_runnable_list(&key); }
    Ok(id)
}

// BroadcastRecord.matchesDeliveryGroup for this path, which supplies no matching IntentFilter.
// A partially present key counts as absent for the filterEquals fallback, but both fragments
// must compare exactly when either record has a complete key. Never concatenate the fragments.
fn matches_delivery_group(new: &BroadcastRequest, old: &BroadcastRequest) -> bool {
    let new_options = &new.options;
    let old_options = &old.options;
    let new_key_absent = new_options.delivery_group_matching_namespace.is_none()
        || new_options.delivery_group_matching_key.is_none();
    let old_key_absent = old_options.delivery_group_matching_namespace.is_none()
        || old_options.delivery_group_matching_key.is_none();
    if new_key_absent && old_key_absent {
        new.intent.filter_key() == old.intent.filter_key()
    } else {
        new_options.delivery_group_matching_namespace == old_options.delivery_group_matching_namespace
            && new_options.delivery_group_matching_key == old_options.delivery_group_matching_key
    }
}

#[cfg(test)]
mod dropbox_merge_tests {
    #[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use super::*;
    use binder::{binder_impl::Binder as RawBinder, Interface};
    use native_dropbox_broadcast_payload::{EntryAdded, ACTION_ENTRY_ADDED};

    fn receiver(name: &str, uid: u32) -> BroadcastReceiverTarget {
        BroadcastReceiverTarget::Registered {
            filter_id: u64::from(uid), receiver: RawBinder::new(()).as_binder(),
            process: ProcessKey::new(name, uid), pid: uid as i32, start_seq: 1, uid, user_id: 0,
            package_name: name.to_owned(), feature_id: None, receiver_id: None,
            required_permission: None, instant_app: false, visible_to_instant_app: false,
            exported: true, priority: 0,
        }
    }
    fn request(tag: &str, time: i64, count: i32) -> BroadcastRequest {
        let merger = native_framework::native_bundle_merger::BundleMerger::new();
        merger.set_default_merge_strategy(1);
        merger.set_merge_strategy(&"time".to_utf16_vec(), 4);
        merger.set_merge_strategy(&"android.os.extra.DROPPED_COUNT".to_utf16_vec(), 25);
        let mut options = native_framework::native_broadcast_options::BroadcastOptions::make_basic();
        options.set_delivery_group_policy(2).set_delivery_group_extras_merger(&merger)
            .set_delivery_group_matching_key(ACTION_ENTRY_ADDED, tag).set_deferral_policy(2);
        BroadcastRequest {
            intent: Intent::with_action(ACTION_ENTRY_ADDED),
            payload: BroadcastPayload(EntryAdded::new(tag, time, count).encode().unwrap()),
            payload_filter: None, resolved_type: None,
            required_permissions: vec!["android.permission.READ_LOGS".to_owned()],
            excluded_permissions: Vec::new(), excluded_packages: Vec::new(), app_op: None,
            options: options.snapshot().unwrap().into(), result_to: None,
            initial_result: BroadcastResult::default(), ordered: false, sticky: false,
            user_id: USER_ALL, timeout_exempt: false, share_identity: false,
            background_start_privileges: BackgroundStartPrivileges::None,
        }
    }
    #[test]
    fn aosp_dropbox_merged_queue_samples() {
        // BroadcastQueueModernImplTest's DropBox A/B/A sample and multiple-receiver exclusion.
        // Original DropBox uses namespace/key, not the test helper's optional matching filter.
        let mut state = BroadcastQueueState::default();
        let processes = super::super::process::ProcessListState::default();
        let caller = BroadcastCaller { pid: 100, uid: SYSTEM_UID, process: None,
            package_name: Some("android".to_owned()), feature_id: None, instant_app: false,
            instrumented: false, system: true };
        let green = receiver("green", 10001);
        let red = receiver("red", 10002);
        let old_a = enqueue_broadcast_locked(&mut state, &processes, caller.clone(), request("TAG_A", 1000, 2),
            vec![green.clone()], None, None, false).unwrap();
        let old_b = enqueue_broadcast_locked(&mut state, &processes, caller.clone(), request("TAG_B", 2000, 4),
            vec![green.clone()], None, None, false).unwrap();
        let mut next = request("TAG_A", 3000, 7);
        assert!(apply_merged_delivery_group_locked(&mut state, &caller, &mut next,
            &[green.clone()]).unwrap().is_empty());
        assert_eq!(EntryAdded::decode(&next.payload.0).unwrap(), EntryAdded::new("TAG_A", 3000, 10));
        assert!(!state.records.contains_key(&old_a));
        assert!(state.records.contains_key(&old_b));
        assert_eq!(state.process_queues[green.process_key()].normal.len(), 1);

        let mut next_b = request("TAG_B", 4000, 6);
        let original = next_b.payload.clone();
        apply_merged_delivery_group_locked(&mut state, &caller, &mut next_b,
            &[green.clone(), red.clone()]).unwrap();
        assert_eq!(next_b.payload, original);
        assert!(state.records.contains_key(&old_b));
        let mut other_caller = caller.clone();
        other_caller.uid += 1;
        apply_merged_delivery_group_locked(&mut state, &other_caller, &mut next_b,
            &[green.clone()]).unwrap();
        assert!(state.records.contains_key(&old_b));
        next_b.options.delivery_group_extras_merger = None;
        apply_merged_delivery_group_locked(&mut state, &caller, &mut next_b,
            &[green.clone()]).unwrap();
        assert!(state.records.contains_key(&old_b));

        let mut ordered = request("TAG_A", 1000, 2);
        ordered.ordered = true;
        let old_ordered = enqueue_broadcast_locked(&mut state, &processes, caller.clone(), ordered,
            vec![green.clone(), red], None, None, false).unwrap();
        let original = next.payload.clone();
        apply_merged_delivery_group_locked(&mut state, &caller, &mut next, &[green]).unwrap();
        assert_eq!(next.payload, original);
        assert!(state.records.contains_key(&old_ordered));

        // BroadcastRecord.isReceiverEquals ignores UID for the same manifest component.
        // Reuse the existing ProcessList host fixture; no process is started by this queue test.
        fn manifest(uid: u32) -> BroadcastReceiverTarget {
            #[derive(Debug)]
            struct Launch(ProcessStartSpec);
            impl BroadcastReceiverLaunchSource for Launch {
                fn process_start_spec(&self) -> Result<ProcessStartSpec, String> {
                    Ok(self.0.clone())
                }
            }
            let spec = super::super::process::tests::spec("pkg", uid);
            BroadcastReceiverTarget::Manifest(ResolvedBroadcastReceiver {
                component: ComponentName::new("pkg", "pkg.Receiver"), package_generation: 1,
                process: ProcessRecordCreationInfo::from_launch(&spec), launch: Arc::new(Launch(spec)),
                permission: None,
                exported: true, visible_to_instant_app: false, instant_app: false,
                priority: 0, persistent: false, receiver_flags: 0, attribution_tags: Vec::new(),
            })
        }
        let mut cross_user = BroadcastQueueState::default();
        let old = enqueue_broadcast_locked(&mut cross_user, &processes, caller.clone(), request("TAG_A", 1000, 2),
            vec![manifest(10001)], None, None, false).unwrap();
        let mut incoming = request("TAG_A", 3000, 7);
        apply_merged_delivery_group_locked(&mut cross_user, &caller, &mut incoming,
            &[manifest(1010001)]).unwrap();
        assert!(!cross_user.records.contains_key(&old));
        assert_eq!(EntryAdded::decode(&incoming.payload.0).unwrap(), EntryAdded::new("TAG_A", 3000, 10));
    }
}

fn apply_merged_delivery_group_locked(
    state: &mut BroadcastQueueState,
    caller: &BroadcastCaller,
    request: &mut BroadcastRequest,
    receivers: &[BroadcastReceiverTarget],
) -> Result<Vec<BroadcastEffect>, BroadcastError> {
    // BroadcastQueueModernImpl deliberately does not apply MERGED to multiple receivers.
    // With no receiver the original matching predicate cannot select any queued delivery.
    if receivers.len() != 1 { return Ok(Vec::new()); }
    let Some(rules) = request.options.delivery_group_extras_merger.clone() else {
        return Ok(Vec::new());
    };
    let receiver = &receivers[0];
    // Original containsReceiver compares manifest components without UID. Scan all process
    // queues even though the new record has one receiver: USER_ALL can match an older record
    // whose same component belonged to another user/process. SparseArray is visited backwards;
    // same-UID processNameNext follows creation order, then normal/urgent/offload FIFO queues.
    let mut queues = state.process_queues.iter().collect::<Vec<_>>();
    native_framework::native_arrays::stable_sort_by(&mut queues,
        |(left_key, left_queue), (right_key, right_queue)| {
            (right_key.uid as i32).cmp(&(left_key.uid as i32))
                .then_with(|| left_queue.creation_order.cmp(&right_queue.creation_order))
        });
    let pending = queues.into_iter().flat_map(|(_, queue)| queue.normal.iter()
        .chain(queue.urgent.iter()).chain(queue.offload.iter()).copied()).collect::<Vec<_>>();
    let mut effects = Vec::new();
    for pending in pending {
        let Some(mut record) = state.records.get_mut(&pending.record) else { continue; };
        let index = pending.index;
        let delivery = record.delivery[index];
        if !matches!(delivery, DeliveryState::Pending | DeliveryState::Deferred)
            || record.caller.uid != caller.uid || record.request.user_id != request.user_id
            || !matches_delivery_group(request, &record.request)
            || !record.receivers[index].identity_eq(receiver)
        { continue; }
        if (record.request.ordered || record.is_prioritized()
            || (record.has_result_to() && delivery != DeliveryState::Deferred))
            && !record.receivers.iter().all(|old| old.identity_eq(receiver))
        { continue; }
        // A typed action-owner projection is required by D01; do not create a generic Bundle or
        // move the field rules into AMS. Other actions' MERGED projections are not yet delivered.
        if request.intent.action.as_deref() != Some(native_framework::native_dropbox_broadcast_payload::ACTION_ENTRY_ADDED)
            || record.request.intent.action.as_deref() != Some(native_framework::native_dropbox_broadcast_payload::ACTION_ENTRY_ADDED)
        {
            return Err(BroadcastError::PayloadMerge("action-owner MERGED projection is not implemented".to_owned()));
        }
        request.payload = BroadcastPayload(native_framework::native_dropbox_broadcast_payload::EntryAdded::merge_wire(
            &rules, &request.payload.0, &record.request.payload.0).map_err(BroadcastError::PayloadMerge)?);
        record.set_delivery_state(index, DeliveryState::Skipped,
            "mBroadcastConsumerSkipAndCanceled".to_owned());
        record.result = BroadcastResult::default();
        let finished = record.terminal_count == record.receivers.len();
        let result = finished.then(|| final_result_effect(&record, pending.record)).flatten();
        drop(record);
        remove_pending_delivery_from_queues(state, pending.record, index);
        if finished {
            remove_pending_record_from_queues(state, pending.record);
            if result.is_none() { state.records.remove(&pending.record); }
            effects.extend(result);
        }
    }
    Ok(effects)
}

fn apply_most_recent_delivery_group_locked(
    state: &mut BroadcastQueueState,
    caller: &BroadcastCaller,
    request: &BroadcastRequest,
    receivers: &[BroadcastReceiverTarget],
) -> Vec<BroadcastEffect> {
    let candidates = state
        .records
        .iter()
        .filter_map(|(record_id, record)| {
            (record.caller.uid == caller.uid
                && record.request.user_id == request.user_id
                && matches_delivery_group(request, &record.request))
                .then_some(*record_id)
        })
        .collect::<Vec<_>>();
    let mut effects = Vec::new();
    for record_id in candidates {
        let (replaced_indices, finished, final_effect) = {
            let Some(mut record) = state.records.get_mut(&record_id) else {
                continue;
            };
            let contains_all_receivers = record.receivers.iter().all(|old_receiver| {
                receivers
                    .iter()
                    .any(|new_receiver| old_receiver.identity_eq(new_receiver))
            });
            let record_requires_superset = record.request.ordered || record.is_prioritized();
            let mut replaced_indices = Vec::new();
            for (index, receiver) in record.receivers.iter().enumerate() {
                let delivery_state = record.delivery[index];
                if !matches!(
                    delivery_state,
                    DeliveryState::Pending | DeliveryState::Deferred
                ) || !receivers
                    .iter()
                    .any(|replacement| receiver.identity_eq(replacement))
                {
                    continue;
                }
                // Ordered and prioritized records are one serialization graph. Likewise, an
                // unordered resultTo record must remain whole unless this exact receiver was
                // already deferred. AOSP only supersedes these records when the new receiver set
                // is a superset, preventing a partial skip from corrupting result/beyond state.
                if (record_requires_superset
                    || (record.has_result_to() && delivery_state != DeliveryState::Deferred))
                    && !contains_all_receivers
                {
                    continue;
                }
                replaced_indices.push(index);
            }
            if replaced_indices.is_empty() {
                continue;
            }
            record.result = BroadcastResult {
                code: 0,
                data: None,
                payload: BroadcastPayload::default(),
                abort: false,
            };
            for index in &replaced_indices {
                record.set_delivery_state(
                    *index,
                    DeliveryState::Skipped,
                    "superseded by most-recent delivery group".to_owned(),
                );
            }
            let finished = record.terminal_count == record.receivers.len();
            let final_effect = finished.then(|| final_result_effect(&record, record_id)).flatten();
            (replaced_indices, finished, final_effect)
        };
        for index in replaced_indices {
            remove_pending_delivery_from_queues(state, record_id, index);
        }
        if finished {
            remove_pending_record_from_queues(state, record_id);
            if final_effect.is_none() { state.records.remove(&record_id); }
            effects.extend(final_effect);
        }
    }
    effects
}

fn remove_pending_delivery_from_queues(
    state: &mut BroadcastQueueState,
    record: BroadcastId,
    index: usize,
) {
    for queue in state.process_queues.values_mut() {
        let is_target =
            |pending: &PendingDelivery| pending.record == record && pending.index == index;
        queue.runnable_at = None;
        queue.urgent.retain(|pending| !is_target(pending));
        queue.normal.retain(|pending| !is_target(pending));
        queue.offload.retain(|pending| !is_target(pending));
    }
    state
        .process_queues
        .retain(|_, queue| queue.running || queue.pending_count() != 0);
}

fn replace_pending_broadcast_locked(
    state: &mut BroadcastQueueState,
    processes: &super::process::ProcessListState,
    caller: &BroadcastCaller,
    request: &BroadcastRequest,
    receivers: &[BroadcastReceiverTarget],
    result_to_app: Option<ProcessListBroadcastResultReceipt>,
    local_result_to: Option<BroadcastLocalResultTarget>,
) -> Result<Option<Vec<BroadcastEffect>>, BroadcastError> {
    let key: IntentFilterKey = request.intent.filter_key();
    let class = if request.options.urgent
        || request.options.alarm_broadcast
        || request.options.interactive
        || request.intent.flags & FLAG_RECEIVER_FOREGROUND != 0
    {
        QueueClass::Urgent
    } else if request.intent.flags & FLAG_RECEIVER_OFFLOAD != 0 {
        QueueClass::Offload
    } else {
        QueueClass::Normal
    };
    let mut replaced = Vec::new();
    let mut enqueue_time = uptime_millis();
    // API-34 searches the matching per-process/class queue newest-to-oldest for every new
    // receiver. One new record may therefore replace more than one older record, while a record
    // with a different receiver set is still eligible when this exact receiver matches.
    for receiver in receivers {
        let Some(queue) = state.process_queues.get(receiver.process_key()) else {
            continue;
        };
        let existing = queue.queue(class).iter().rev().find_map(|pending| {
            let record = state.records.get(&pending.record)?;
            let old_receiver = record.receivers.get(pending.index)?;
            (record.caller.uid == caller.uid
                && record.request.user_id == request.user_id
                && record.request.intent.filter_key() == key
                && record.all_receivers_pending()
                && old_receiver.identity_eq(receiver))
            .then_some(pending.record)
        });
        let Some(existing) = existing else {
            continue;
        };
        if let Some(record) = state.records.get(&existing) {
            enqueue_time = record.enqueue_uptime_millis;
        }
        if !replaced.contains(&existing) {
            replaced.push(existing);
        }
    }
    if replaced.is_empty() {
        return Ok(None);
    }
    // Modern BroadcastQueue marks every still-pending receiver skipped, changes the old result
    // to Activity.RESULT_CANCELED, and only then schedules its result-to callback.  Keeping that
    // callback is essential for in-process completion owners as well as app Binder receivers.
    let mut effects = Vec::new();
    for existing in replaced {
        let replaced_result = state.records.get_mut(&existing).and_then(|mut record| {
            record.result = BroadcastResult {
                code: 0,
                data: None,
                payload: BroadcastPayload::default(),
                abort: false,
            };
            for index in 0..record.receivers.len() {
                record.set_delivery_state(
                    index,
                    DeliveryState::Skipped,
                    "replaced by newer broadcast".to_owned(),
                );
            }
            final_result_effect(&record, existing)
        });
        remove_pending_record_from_queues(state, existing);
        if replaced_result.is_none() { state.records.remove(&existing); }
        effects.extend(replaced_result);
    }
    let id = enqueue_broadcast_locked(
        state,
        processes,
        caller.clone(),
        request.clone(),
        receivers.to_vec(),
        result_to_app,
        local_result_to,
        false,
    )?;
    if let Some(mut record) = state.records.get_mut(&id) {
        record.enqueue_uptime_millis = enqueue_time;
    }
    effects.extend(finish_empty_record_locked(state, id));
    Ok(Some(effects))
}

fn finish_empty_record_locked(
    state: &mut BroadcastQueueState,
    record_id: BroadcastId,
) -> Vec<BroadcastEffect> {
    let is_empty = state
        .records
        .get(&record_id)
        .map_or(false, |record| record.receivers.is_empty());
    if !is_empty {
        return Vec::new();
    }
    let effect = state.records.get(&record_id)
        .and_then(|record| final_result_effect(&record, record_id));
    if effect.is_none() { state.records.remove(&record_id); }
    effect.into_iter().collect()
}

fn remove_pending_record_from_queues(state: &mut BroadcastQueueState, record: BroadcastId) {
    for queue in state.process_queues.values_mut() {
        queue.runnable_at = None;
        queue.urgent.retain(|pending| pending.record != record);
        queue.normal.retain(|pending| pending.record != record);
        queue.offload.retain(|pending| pending.record != record);
    }
    state
        .process_queues
        .retain(|_, queue| queue.running || queue.pending_count() != 0);
}

fn calculate_blocked_until_beyond_count(
    receivers: &[BroadcastReceiverTarget],
    ordered: bool,
) -> Vec<isize> {
    let mut blocked = vec![0; receivers.len()];
    let mut last_priority = 0;
    let mut last_priority_index = 0;
    for (index, receiver) in receivers.iter().enumerate() {
        if ordered {
            blocked[index] = index as isize;
        } else {
            let priority = receiver.priority();
            if index == 0 || priority != last_priority {
                last_priority = priority;
                last_priority_index = index;
                blocked[index] = index as isize;
            } else {
                blocked[index] = last_priority_index as isize;
            }
        }
    }
    if blocked.last() == Some(&0) {
        blocked.fill(-1);
    }
    blocked
}

fn active_matches(
    queue: &BroadcastProcessQueue,
    record: BroadcastId,
    index: usize,
    generation: u64,
) -> bool {
    queue.active.as_ref().map_or(false, |active| {
        active.pending.record == record
            && active.pending.index == index
            && active.generation == generation
    })
}

fn make_delivery(record: &BroadcastRecord, index: usize) -> BroadcastDelivery {
    BroadcastDelivery {
        intent: record.request.intent.clone(),
        payload: record.request.payload.clone(),
        result: record.result.clone(),
        ordered: record.request.ordered,
        sticky: record.initial_sticky,
        assume_delivered: record.is_assumed_delivered(index),
        sending_user_id: record.request.user_id,
        sending_uid: record.request.share_identity.then_some(record.caller.uid),
        sending_package: record
            .request
            .share_identity
            .then(|| record.caller.package_name.clone()).flatten(),
    }
}

fn specialize_delivery(
    request: &BroadcastRequest,
    target: &BroadcastReceiverTarget,
    delivery: &mut BroadcastDelivery,
) -> Result<(), String> {
    if let Some(filter) = request.payload_filter.as_ref() {
        let Some(payload) = filter.filter_for_receiver(target.uid(), &delivery.payload)? else {
            return Err("getReceiverIntent: payload filtered for receiver".to_owned());
        };
        delivery.payload = payload;
    }
    if let BroadcastReceiverTarget::Manifest(receiver) = target {
        delivery.intent.component = Some(receiver.component.clone());
    }
    Ok(())
}

fn complete_active_locked(
    state: &mut BroadcastQueueState,
    process: &ProcessKey,
    record_id: BroadcastId,
    index: usize,
    generation: u64,
    delivery_state: DeliveryState,
    reason: String,
) -> Vec<BroadcastEffect> {
    let Some(active) = state
        .process_queues
        .get(process)
        .and_then(|queue| queue.active.clone())
    else {
        return Vec::new();
    };
    if active.pending.record != record_id
        || active.pending.index != index
        || active.generation != generation
    {
        return Vec::new();
    }
    let mut effects =
        finish_record_receiver_locked(state, record_id, index, delivery_state, reason, None);
    let oom_app = state.process_queues.get(process).and_then(|queue| {
        let app = queue.app.as_ref()?;
        app.decrement_cur_receivers();
        queue.running_oom_adjusted.then(|| app.clone())
    });
    if let Some(queue) = state.process_queues.get_mut(process) {
        queue.active = None;
        queue.running = false;
    }
    state.update_runnable_list(process);
    if state.pending_cold_start.as_ref() == Some(process) {
        state.pending_cold_start = None;
    }
    remove_empty_queue(state, process);
    if let Some(app) = oom_app { effects.insert(0, BroadcastEffect::EnqueueOomAdj { app }); }
    if let Some(token) = active.timeout_token {
        effects.insert(0, BroadcastEffect::CancelTimeout { token });
    }
    effects.shrink_to_fit();
    effects
}

fn requeue_active_locked(
    state: &mut BroadcastQueueState,
    process: &ProcessKey,
    record_id: BroadcastId,
    index: usize,
    generation: u64,
    reason: String,
) -> Vec<BroadcastEffect> {
    let Some(active) = state
        .process_queues
        .get(process)
        .and_then(|queue| queue.active.clone())
    else {
        return Vec::new();
    };
    if active.pending.record != record_id
        || active.pending.index != index
        || active.generation != generation
    {
        return Vec::new();
    }
    let Some(mut record) = state.records.get_mut(&record_id) else {
        return Vec::new();
    };
    record.set_delivery_state(index, DeliveryState::Pending, reason);
    drop(record);
    let oom_app = state.process_queues.get(process).and_then(|queue| {
        let app = queue.app.as_ref()?;
        app.decrement_cur_receivers();
        queue.running_oom_adjusted.then(|| app.clone())
    });
    let queue = state
        .process_queues
        .get_mut(process)
        .expect("active BroadcastProcessQueue disappeared during requeue");
    queue.active = None;
    queue.running = false;
    queue.enqueue_front(active.pending, active.class);
    if state.pending_cold_start.as_ref() == Some(process) {
        state.pending_cold_start = None;
    }
    let mut effects = Vec::new();
    if let Some(app) = oom_app { effects.push(BroadcastEffect::EnqueueOomAdj { app }); }
    if let Some(token) = active.timeout_token {
        effects.insert(0, BroadcastEffect::CancelTimeout { token });
    }
    effects
}

fn finish_active_receiver_locked(
    state: &mut BroadcastQueueState,
    process: &ProcessKey,
    mut result: BroadcastResult,
    delivery_state: DeliveryState,
    reason: String,
) -> Option<Vec<BroadcastEffect>> {
    let active = state.process_queues.get(process)?.active.clone()?;
    let record = state.records.get(&active.pending.record)?;
    if record.request.intent.flags & FLAG_RECEIVER_NO_ABORT != 0 {
        result.abort = record.result.abort;
    }
    let applied_result = record.request.ordered.then_some(result);
    drop(record);
    Some(complete_active_with_result_locked(
        state,
        process,
        active,
        delivery_state,
        reason,
        applied_result,
    ))
}

fn complete_active_with_result_locked(
    state: &mut BroadcastQueueState,
    process: &ProcessKey,
    active: ActiveDelivery,
    delivery_state: DeliveryState,
    reason: String,
    result: Option<BroadcastResult>,
) -> Vec<BroadcastEffect> {
    let mut effects = finish_record_receiver_locked(
        state,
        active.pending.record,
        active.pending.index,
        delivery_state,
        reason,
        result,
    );
    let oom_app = state.process_queues.get(process).and_then(|queue| {
        let app = queue.app.as_ref()?;
        app.decrement_cur_receivers();
        queue.running_oom_adjusted.then(|| app.clone())
    });
    if let Some(queue) = state.process_queues.get_mut(process) {
        queue.active = None;
        queue.running = false;
    }
    state.update_runnable_list(process);
    if state.pending_cold_start.as_ref() == Some(process) {
        state.pending_cold_start = None;
    }
    remove_empty_queue(state, process);
    if let Some(app) = oom_app { effects.insert(0, BroadcastEffect::EnqueueOomAdj { app }); }
    if let Some(token) = active.timeout_token {
        effects.insert(0, BroadcastEffect::CancelTimeout { token });
    }
    effects.shrink_to_fit();
    effects
}

fn finish_record_receiver_locked(
    state: &mut BroadcastQueueState,
    record_id: BroadcastId,
    index: usize,
    delivery_state: DeliveryState,
    reason: String,
    result: Option<BroadcastResult>,
) -> Vec<BroadcastEffect> {
    let Some(mut record) = state.records.get_mut(&record_id) else {
        return Vec::new();
    };
    if let Some(result) = result {
        record.result = result;
    }
    let previous_beyond = record.beyond_count;
    record.set_delivery_state(index, delivery_state, reason);
    if record.request.ordered
        && record.result.abort
        && record.request.intent.flags & FLAG_RECEIVER_NO_ABORT == 0
    {
        for remaining in index + 1..record.receivers.len() {
            record.set_delivery_state(remaining, DeliveryState::Skipped, "result abort".to_owned());
        }
    }
    let terminal = record.terminal_count >= record.receivers.len();
    let effect = terminal.then(|| final_result_effect(&record, record_id)).flatten();
    let beyond_changed = record.beyond_count != previous_beyond;
    drop(record);
    if beyond_changed {
        state.invalidate_unblocked_queues(record_id, previous_beyond);
    }
    if !terminal {
        return Vec::new();
    }
    remove_pending_record_from_queues(state, record_id);
    if effect.is_none() { state.records.remove(&record_id); }
    effect.into_iter().collect()
}

fn final_result_effect(record: &BroadcastRecord, record_id: BroadcastId) -> Option<BroadcastEffect> {
    let delivery = Box::new(BroadcastDelivery {
        intent: record.request.intent.clone(),
        payload: record.request.payload.clone(),
        result: record.result.clone(),
        ordered: false,
        sticky: record.initial_sticky,
        assume_delivered: true,
        sending_user_id: record.request.user_id,
        sending_uid: record.request.share_identity.then_some(record.caller.uid),
        sending_package: record
            .request
            .share_identity
            .then(|| record.caller.package_name.clone()).flatten(),
    });
    if let Some(target) = record.local_result_to.clone() {
        return target.result_effect(delivery).map(|mut effect| {
            if let BroadcastEffect::ResultTo { completed_record, .. } = &mut effect {
                *completed_record = Some(record_id);
            }
            effect
        });
    }
    let receiver = record.request.result_to.clone()?;
    Some(match record.result_to_app.clone() {
        Some(result_to_app) => BroadcastEffect::ResultTo {
            completed_record: Some(record_id),
            retained_record: None,
            result_to_app: Box::new(result_to_app),
            receiver,
            local_callback: None,
            delivery,
        },
        None => BroadcastEffect::ResultToAppReceiptMissing,
    })
}

fn remove_receiver_locked(
    state: &mut BroadcastQueueState,
    receiver: &SpIBinder,
) -> Vec<BroadcastEffect> {
    let Some(list) = state.receivers.remove(receiver) else {
        return Vec::new();
    };
    for filter in list.filters {
        state.filters.remove(&filter);
    }
    let active_process = state.process_queues.iter().find_map(|(process, queue)| {
        let active = queue.active.as_ref()?;
        let record = state.records.get(&active.pending.record)?;
        match &record.receivers[active.pending.index] {
            BroadcastReceiverTarget::Registered {
                receiver: active_receiver,
                ..
            } if active_receiver == receiver => Some(process.clone()),
            _ => None,
        }
    });
    let mut effects = active_process
        .and_then(|process| {
            let active = state
                .process_queues
                .get(&process)
                .and_then(|queue| queue.active.clone())?;
            Some(complete_active_with_result_locked(
                state,
                &process,
                active,
                DeliveryState::Delivered,
                "receiver unregistered".to_owned(),
                None,
            ))
        })
        .unwrap_or_default();
    effects.push(BroadcastEffect::RetireReceiverApp(list.app));
    effects
}

fn cleanup_process_locked(
    state: &mut BroadcastQueueState,
    process: &ProcessKey,
    record: &ProcessRecordReportReference,
) -> Option<Vec<BroadcastEffect>> {
    // An old process, or a startProcessLocked callback before queue.app is
    // assigned, must not clean up another ProcessRecord's queue.
    let same_queue = state.process_queues.get(process).and_then(|queue| queue.app.as_ref())
        .map_or(false, |app| app.same_record(record));
    // Original onApplicationCleanupLocked clears queue.app before failing and
    // demoting the active broadcast, so notifyStoppedRunning observes null.
    if same_queue {
        if let Some(queue) = state.process_queues.get_mut(process) {
            queue.set_process_and_uid_state(None, false, false);
        }
    }
    let receiver_tokens = state
        .receivers
        .iter()
        .filter(|(_, receiver)| receiver.app.same_record(record))
        .map(|(token, _)| token.clone())
        .collect::<Vec<_>>();
    let mut retired = Vec::new();
    for token in receiver_tokens {
        if let Some(list) = state.receivers.remove(&token) {
            for filter in list.filters {
                state.filters.remove(&filter);
            }
            retired.push(list.app);
        }
    }
    // Registered receivers belong to the retained app even when it has no queue,
    // or a replacement app now owns the queue under the same ProcessKey.
    if !same_queue {
        return if retired.is_empty() { None } else {
            Some(retired.into_iter().map(BroadcastEffect::RetireReceiverApp).collect())
        };
    }
    let mut effects = Vec::new();
    if let Some(active) = state
        .process_queues
        .get(process)
        .and_then(|queue| queue.active.clone())
    {
        effects.extend(complete_active_with_result_locked(
            state,
            process,
            active,
            DeliveryState::Failure,
            "process died".to_owned(),
            None,
        ));
    }
    if let Some(queue) = state.process_queues.get_mut(process) {
        let mut removed = Vec::new();
        for pending in queue
            .urgent
            .iter()
            .chain(queue.normal.iter())
            .chain(queue.offload.iter())
            .copied()
        {
            if state.records.get(&pending.record).map_or(false, |record| {
                record.receivers[pending.index].is_registered()
            }) {
                removed.push(pending);
            }
        }
        queue.runnable_at = None;
        queue.urgent.retain(|pending| {
            !removed
                .iter()
                .any(|test| test.record == pending.record && test.index == pending.index)
        });
        queue.normal.retain(|pending| {
            !removed
                .iter()
                .any(|test| test.record == pending.record && test.index == pending.index)
        });
        queue.offload.retain(|pending| {
            !removed
                .iter()
                .any(|test| test.record == pending.record && test.index == pending.index)
        });
        for pending in removed {
            effects.extend(finish_record_receiver_locked(
                state,
                pending.record,
                pending.index,
                DeliveryState::Skipped,
                "registered receiver process died".to_owned(),
                None,
            ));
        }
    }
    if state.pending_cold_start.as_ref() == Some(process) {
        state.pending_cold_start = None;
    }
    remove_empty_queue(state, process);
    effects.extend(retired.into_iter().map(BroadcastEffect::RetireReceiverApp));
    Some(effects)
}

fn remove_empty_queue(state: &mut BroadcastQueueState, process: &ProcessKey) {
    let empty = state.process_queues.get(process).map_or(false, |queue| {
        !queue.running && queue.pending_count() == 0
            && !queue.app.as_ref().map_or(false, |app| app.broadcast_process_warm())
    });
    if empty {
        state.process_queues.remove(process);
        state.runnable.retain(|key| key != process);
    }
}

fn remove_pending_delivery_locked(
    state: &mut BroadcastQueueState,
    process: &ProcessKey,
    record: BroadcastId,
    index: usize,
) {
    if let Some(queue) = state.process_queues.get_mut(process) {
        let retain = |pending: &PendingDelivery| pending.record != record || pending.index != index;
        queue.runnable_at = None;
        queue.urgent.retain(retain);
        queue.normal.retain(retain);
        queue.offload.retain(retain);
    }
    remove_empty_queue(state, process);
}

fn receiver_allowed_by_app_id(uid: u32, allow_list: &[i32]) -> bool {
    const FIRST_APPLICATION_UID: u32 = 10_000;
    const PER_USER_RANGE: u32 = 100_000;

    let app_id = uid % PER_USER_RANGE;
    if app_id < FIRST_APPLICATION_UID {
        return true;
    }
    i32::try_from(app_id)
        .ok()
        .map_or(false, |app_id| allow_list.binary_search(&app_id).is_ok())
}

#[cfg(test)]
mod package_visibility_tests {
    use super::receiver_allowed_by_app_id;

    #[test]
    fn null_equivalent_is_handled_by_caller_and_empty_keeps_only_core_uids() {
        assert!(receiver_allowed_by_app_id(1_000, &[]));
        assert!(receiver_allowed_by_app_id(10 * 100_000 + 1_000, &[]));
        assert!(!receiver_allowed_by_app_id(10_000, &[]));
        assert!(!receiver_allowed_by_app_id(10 * 100_000 + 10_000, &[]));
    }

    #[test]
    fn sorted_apps_filter_values_match_app_id_across_users() {
        let allow_list = [10_001, 10_003, 10_007];
        assert!(receiver_allowed_by_app_id(10_003, &allow_list));
        assert!(receiver_allowed_by_app_id(
            12 * 100_000 + 10_003,
            &allow_list
        ));
        assert!(!receiver_allowed_by_app_id(10_004, &allow_list));
    }
}

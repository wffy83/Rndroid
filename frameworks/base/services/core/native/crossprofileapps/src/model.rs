// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 CrossProfileApps owner values and narrow AOSP-owner contracts.
//!
//! This module owns no Package, User, Permission, AppOps, DevicePolicy, ActivityManager, or
//! ActivityTaskManager state.  It names only the exact facts/effects consumed by
//! `CrossProfileAppsServiceImpl`, so the final system-server composition can bind the one live
//! authority at each original Android owner boundary.

use binder::SpIBinder;
use native_framework::native_intent::{ComponentName, Intent};
use std::fmt;
use std::sync::Arc;

pub const CROSS_PROFILE_APPS_SERVICE: &str = "crossprofileapps";
pub const PER_USER_RANGE: u32 = 100_000;

pub const INTERACT_ACROSS_PROFILES: &str = "android.permission.INTERACT_ACROSS_PROFILES";
pub const INTERACT_ACROSS_USERS: &str = "android.permission.INTERACT_ACROSS_USERS";
pub const INTERACT_ACROSS_USERS_FULL: &str = "android.permission.INTERACT_ACROSS_USERS_FULL";
pub const START_CROSS_PROFILE_ACTIVITIES: &str =
    "android.permission.START_CROSS_PROFILE_ACTIVITIES";
pub const CONFIGURE_INTERACT_ACROSS_PROFILES: &str =
    "android.permission.CONFIGURE_INTERACT_ACROSS_PROFILES";
pub const MANAGE_APP_OPS_MODES: &str = "android.permission.MANAGE_APP_OPS_MODES";

pub const ACTION_CAN_INTERACT_ACROSS_PROFILES_CHANGED: &str =
    "android.content.pm.action.CAN_INTERACT_ACROSS_PROFILES_CHANGED";
pub const ACTION_MAIN: &str = "android.intent.action.MAIN";
pub const CATEGORY_LAUNCHER: &str = "android.intent.category.LAUNCHER";
pub const ACTION_MANAGE_CROSS_PROFILE_ACCESS: &str = "android.settings.MANAGE_CROSS_PROFILE_ACCESS";

pub const FLAG_ACTIVITY_NEW_TASK: u32 = 0x1000_0000;
pub const FLAG_ACTIVITY_RESET_TASK_IF_NEEDED: u32 = 0x0020_0000;

/// `AppOpsManager.MODE_ALLOWED`.
pub const APP_OP_MODE_ALLOWED: i32 = 0;

/// Binder caller captured before CrossProfileApps clears identity for a specific AOSP dependency.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CrossProfileCaller {
    pub uid: u32,
    pub pid: i32,
}

impl CrossProfileCaller {
    pub fn user_id(self) -> u32 {
        self.uid / PER_USER_RANGE
    }
}

/// One AppOps mode.  AppOps remains responsible for validating mode values and mapping the
/// `INTERACT_ACROSS_PROFILES` permission to its operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CrossProfileAppOpMode(pub i32);

impl CrossProfileAppOpMode {
    pub const ALLOWED: Self = Self(APP_OP_MODE_ALLOWED);
}

/// Semantic reset outcome for the direct `CrossProfileAppsInternal` local-service edge.
///
/// This intentionally is not an AppOps numeric mode.  The caller may request the resource
/// default `Allowed` outcome or AppOps' live `Default` outcome, while CrossProfileApps remains
/// the owner that resolves the latter through its real AppOps dependency.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CrossProfileAppsLocalAppOpResetMode {
    Allowed,
    Default,
}

/// Typed extras carried by the CrossProfileApps Intent operation.
///
/// This is intentionally not a process-wide Bundle replacement.  A Native Framework client
/// rejects a value it cannot represent; omitting an extra while crossing profiles would be a
/// semantic/security bug.  D04 owns Activity/Task decoding after the exact typed handoff.
#[derive(Clone, Debug, PartialEq)]
pub enum CrossProfileIntentExtraValue {
    Null,
    String(String),
    Boolean(bool),
    Integer(i32),
    Long(i64),
    Double(f64),
    ByteArray(Vec<u8>),
    StringArray(Vec<String>),
    BooleanArray(Vec<bool>),
    IntegerArray(Vec<i32>),
    LongArray(Vec<i64>),
    DoubleArray(Vec<f64>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CrossProfileIntentExtra {
    pub key: String,
    pub value: CrossProfileIntentExtraValue,
}

/// Structural Android Intent plus this operation's typed extras.
#[derive(Clone, Debug)]
pub struct CrossProfileIntent {
    pub intent: Intent,
    pub extras: Vec<CrossProfileIntentExtra>,
}

impl CrossProfileIntent {
    pub fn new(intent: Intent, extras: Vec<CrossProfileIntentExtra>) -> Self {
        Self { intent, extras }
    }

    pub fn component(&self) -> Option<&ComponentName> {
        self.intent.component.as_ref()
    }
}

/// The CrossProfileApps portion of ActivityOptions that is observable before D04 owns the final
/// ActivityTask launch.  `present` is distinct from an empty options object: API 34 uses it when
/// deciding the `NEW_TASK` flag for a main-activity launch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CrossProfileActivityOptions {
    pub present: bool,
    pub launch_display_id: i32,
    pub launch_task_id: i32,
    pub avoid_move_to_front: bool,
    pub disallow_enter_picture_in_picture_while_launching: bool,
    pub force_open_cross_profile_apps_animation: bool,
}

impl Default for CrossProfileActivityOptions {
    fn default() -> Self {
        Self {
            present: false,
            launch_display_id: -1,
            launch_task_id: -1,
            avoid_move_to_front: false,
            disallow_enter_picture_in_picture_while_launching: false,
            force_open_cross_profile_apps_animation: false,
        }
    }
}

/// Parsed Binder request for the component/main-activity API.
#[derive(Clone)]
pub struct CrossProfileStartActivityRequest {
    pub caller_application_thread: Option<SpIBinder>,
    pub calling_package: String,
    pub calling_feature_id: Option<String>,
    pub component: ComponentName,
    pub target_user_id: u32,
    pub launch_main_activity: bool,
    pub target_task: Option<SpIBinder>,
    pub options: CrossProfileActivityOptions,
}

/// Parsed Binder request for the arbitrary-own-activity Intent API.
#[derive(Clone)]
pub struct CrossProfileStartIntentRequest {
    pub caller_application_thread: Option<SpIBinder>,
    pub calling_package: String,
    pub calling_feature_id: Option<String>,
    pub intent: CrossProfileIntent,
    pub target_user_id: u32,
    pub calling_activity: Option<SpIBinder>,
    pub options: CrossProfileActivityOptions,
}

/// Fully validated Package resolution result used by CrossProfileApps' own exported/main checks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CrossProfileResolvedActivity {
    pub component: ComponentName,
    pub exported: bool,
}

/// One explicit receiver target selected by Package before ActivityManager receives the broadcast.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CrossProfileBroadcastTarget {
    pub component: ComponentName,
}

/// Exact policy-relevant broadcast flags selected by `sendCanInteractAcrossProfilesChangedBroadcast`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CrossProfileBroadcastFlags {
    pub registered_only: bool,
    pub include_background: bool,
    pub foreground: bool,
}

/// A single explicit changed-permission broadcast.  ActivityManager owns its asynchronous queue,
/// receiver Binder death, permission/app-op checks, and final delivery; CrossProfileApps retains
/// no callback or recipient after this call returns.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CrossProfileAppsChangedBroadcast {
    pub package_name: String,
    pub target: CrossProfileBroadcastTarget,
    pub user_id: u32,
    pub flags: CrossProfileBroadcastFlags,
}

/// One exact ActivityTaskManager handoff.  `activity_or_task_token` is `targetTask` for the
/// component API and `callingActivity` for the Intent API.  ATMS/D04 owns the token's Binder
/// death relationship and task/result semantics; this owner never links a second death recipient.
#[derive(Clone)]
pub struct CrossProfileActivityLaunchRequest {
    pub caller_application_thread: Option<SpIBinder>,
    pub calling_package: String,
    pub calling_feature_id: Option<String>,
    pub intent: CrossProfileIntent,
    pub activity_or_task_token: Option<SpIBinder>,
    pub target_user_id: u32,
    pub options: CrossProfileActivityOptions,
}

/// DevicePolicy metrics emitted at the same points as the Java owner.  The injected sink is the
/// real DevicePolicyEventLogger route, not a replacement event subsystem.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CrossProfileAppsMetric {
    GetTargetUserProfiles {
        package_name: String,
    },
    StartActivityAsUser {
        package_name: String,
    },
    StartActivityByIntent {
        package_name: String,
        calling_user_is_managed_profile: bool,
    },
    SetInteractAcrossProfilesAppOp {
        package_name: String,
        new_mode: CrossProfileAppOpMode,
        app_declares_cross_profile: bool,
    },
}

/// Package facts queried by API-34 `CrossProfileAppsServiceImpl`.
///
/// Calls whose name contains `after_identity_clear` must run against the existing Package owner
/// while `Binder.clearCallingIdentity()` is active. Calls carrying `filter_calling_uid` preserve
/// the original Binder caller used by API-34 `queryIntentActivities`; target-profile package
/// enumeration instead deliberately uses the system-server identity after its enclosing clear.
pub trait CrossProfileAppsPackageSource: Send + Sync + 'static {
    fn ensure_cross_profile_apps_package_ready(&self) -> Result<(), String>;

    fn package_enabled_after_identity_clear(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, String>;

    fn package_installed_after_identity_clear(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, String>;

    /// Uses the current Binder identity.  The authority deliberately chooses whether this is
    /// called before or inside a `BinderCallingIdentity` scope, matching each Java call site.
    fn package_uid_for_current_identity(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<u32>, String>;

    /// `None` is the caught `RemoteException` outcome of `IPackageManager` in API 34 and maps to
    /// `false`; an `Err` is a broken Native Package composition and must fail closed.
    fn app_op_permission_packages(
        &self,
        permission: &str,
        user_id: u32,
    ) -> Result<Option<Vec<String>>, String>;

    fn query_activities_for_original_caller(
        &self,
        intent: &CrossProfileIntent,
        filter_calling_uid: u32,
        user_id: u32,
    ) -> Result<Vec<CrossProfileResolvedActivity>, String>;

    fn query_broadcast_receivers_for_current_identity(
        &self,
        intent: &CrossProfileIntent,
        user_id: u32,
    ) -> Result<Vec<CrossProfileBroadcastTarget>, String>;

    fn app_declares_cross_profile(&self, package_name: &str) -> Result<bool, String>;

    fn installed_application_package_names_for_current_caller(
        &self,
        calling_uid: u32,
        calling_user_id: u32,
    ) -> Result<Vec<String>, String>;
}

/// User/profile facts. User remains responsible for disabled, partial, removing and profile-group
/// filtering; CrossProfileApps never caches this topology.
///
/// API 34's `UserManager.getEnabledProfileIds` excludes `FLAG_DISABLED`, but does **not** exclude
/// a managed profile merely because `FLAG_QUIET_MODE` is set. Keeping that distinction in the
/// method name prevents the live User attachment from silently hiding a quiet work profile.
pub trait CrossProfileAppsUserSource: Send + Sync + 'static {
    fn ensure_cross_profile_apps_user_ready(&self) -> Result<(), String>;
    fn enabled_profile_ids_including_quiet(&self, user_id: u32) -> Result<Vec<u32>, String>;
    fn profile_ids(&self, user_id: u32, enabled_only: bool) -> Result<Vec<u32>, String>;
    fn is_same_profile_group_after_identity_clear(
        &self,
        first_user_id: u32,
        second_user_id: u32,
    ) -> Result<bool, String>;
    fn is_managed_profile_after_identity_clear(&self, user_id: u32) -> Result<bool, String>;
}

/// Permission owner's two distinct API-34 checks.  The preflight check includes the app-op
/// coupling of `INTERACT_ACROSS_PROFILES`; CrossProfileApps must not approximate it with a plain
/// granted-permission bit.
pub trait CrossProfileAppsPermissionSource: Send + Sync + 'static {
    fn ensure_cross_profile_apps_permission_ready(&self) -> Result<(), String>;
    fn check_component_permission(&self, permission: &str, uid: u32) -> Result<bool, String>;
    fn check_interact_across_profiles_preflight(
        &self,
        package_name: &str,
        pid: i32,
        uid: u32,
    ) -> Result<bool, String>;
}

/// AppOps owner calls.  CrossProfileApps neither stores an app-op mode nor reimplements AppOps'
/// uid/package validation and persistence.
pub trait CrossProfileAppsAppOpsSource: Send + Sync + 'static {
    fn ensure_cross_profile_apps_app_ops_ready(&self) -> Result<(), String>;
    fn package_belongs_to_uid(&self, uid: u32, package_name: &str) -> Result<bool, String>;
    fn current_interact_across_profiles_mode_after_identity_clear(
        &self,
        uid: u32,
        package_name: &str,
    ) -> Result<CrossProfileAppOpMode, String>;
    fn set_interact_across_profiles_uid_mode(
        &self,
        uid: u32,
        new_mode: CrossProfileAppOpMode,
    ) -> Result<(), String>;
    fn default_interact_across_profiles_mode(&self) -> Result<CrossProfileAppOpMode, String>;
}

/// DevicePolicy facts read by CrossProfileApps.  All three methods are called under the precise
/// clean-identity scopes used by the Java owner.
pub trait CrossProfileAppsDevicePolicySource: Send + Sync + 'static {
    fn ensure_cross_profile_apps_device_policy_ready(&self) -> Result<(), String>;
    fn all_cross_profile_packages_after_identity_clear(
        &self,
        calling_user_id: u32,
    ) -> Result<Vec<String>, String>;
    fn default_cross_profile_packages_after_identity_clear(&self) -> Result<Vec<String>, String>;
    fn profile_owner_after_identity_clear(
        &self,
        user_id: u32,
    ) -> Result<Option<ComponentName>, String>;
}

/// Existing ActivityManager effects.  Delivery stays on AMS's existing broadcast machinery and
/// `kill_uid_for_permission_change` stays on AMS/ProcessList's original path.
pub trait CrossProfileAppsActivityManagerSource: Send + Sync + 'static {
    fn ensure_cross_profile_apps_activity_manager_ready(&self) -> Result<(), String>;
    fn kill_uid_for_permission_change(&self, uid: u32) -> Result<(), String>;
    fn send_can_interact_across_profiles_changed(
        &self,
        broadcast: CrossProfileAppsChangedBroadcast,
    ) -> Result<(), String>;
}

/// D04's sole ActivityTaskManager handoff.  It owns validation of application-thread/activity
/// Binder liveness, target-task result routing, task placement and all Activity/Window behavior.
pub trait CrossProfileAppsActivityTaskManagerSource: Send + Sync + 'static {
    fn ensure_cross_profile_apps_activity_task_manager_ready(&self) -> Result<(), String>;
    fn start_activity_as_user(
        &self,
        request: CrossProfileActivityLaunchRequest,
    ) -> Result<(), String>;
}

/// DevicePolicyEventLogger's existing event route.  Java logging is non-throwing, so this narrow
/// sink has no fallible completion and must be backed by the real logger at host composition.
pub trait CrossProfileAppsMetricsSource: Send + Sync + 'static {
    /// Requires the real DevicePolicy event route. A no-op metrics sink would make successful
    /// calls observably differ from API 34 and from the corresponding CTS event assertions.
    fn ensure_cross_profile_apps_metrics_ready(&self) -> Result<(), String>;
    fn log_cross_profile_apps_event(&self, event: CrossProfileAppsMetric);
}

/// The only permitted state of the D04 launch edge before D04 is Native.  It is an explicit
/// rejection state, not a mock, fallback launcher, or successful no-op.
pub enum CrossProfileAppsActivityTaskManagerBinding {
    UnavailableUntilD04,
    Attached(Arc<dyn CrossProfileAppsActivityTaskManagerSource>),
}

/// Errors deliberately preserve Android's observable distinction between denied calls, malformed
/// values and a missing mandatory Native owner.  Java exception class hierarchy is not retained.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CrossProfileAppsError {
    Security(String),
    IllegalArgument(String),
    IllegalState(String),
}

impl fmt::Display for CrossProfileAppsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Security(message)
            | Self::IllegalArgument(message)
            | Self::IllegalState(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for CrossProfileAppsError {}

/// Error shape of the direct `CrossProfileAppsInternal` Package lookup.
///
/// DevicePolicy's API-34 caller catches only `PackageManager.NameNotFoundException` from
/// `verifyPackageHasInteractAcrossProfilePermission` and turns that one condition into `false`.
/// Keep it distinct from a broken owner dependency or a permission/AppOps failure.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CrossProfileAppsLocalError {
    PackageNotFound { package_name: String, user_id: u32 },
    Authority(CrossProfileAppsError),
}

impl fmt::Display for CrossProfileAppsLocalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PackageNotFound {
                package_name,
                user_id,
            } => write!(
                formatter,
                "package {package_name} is not installed for user {user_id}"
            ),
            Self::Authority(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for CrossProfileAppsLocalError {}

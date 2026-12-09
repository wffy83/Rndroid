// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 LauncherApps owner values and its narrow AOSP-owner dependency edges.
//!
//! These are deliberately projections, not copies of Package, User, Shortcut, Installer, DPM,
//! Permission, or AMS state.  Every implementation is supplied by the real owner at SystemServer
//! composition time; LauncherApps keeps only registrations and callback cookies.

#![allow(missing_docs)]

use native_launcher_apps_aidl::aidl::com::android::server::pm::nativelauncherapps::INativeLauncherIntentSender::INativeLauncherIntentSender;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};

pub const PER_USER_RANGE: u32 = 100_000;
pub const SYSTEM_UID: u32 = 1_000;
pub const FIRST_APPLICATION_UID: u32 = 10_000;

pub const FLAG_ACTIVITY_NEW_TASK: u32 = 0x1000_0000;
pub const FLAG_ACTIVITY_RESET_TASK_IF_NEEDED: u32 = 0x0020_0000;
pub const FLAG_ACTIVITY_NEW_DOCUMENT: u32 = 0x0008_0000;
pub const FLAG_ACTIVITY_MULTIPLE_TASK: u32 = 0x0800_0000;
pub const FLAG_ACTIVITY_NO_USER_ACTION: u32 = 0x0004_0000;

pub const MATCH_DIRECT_BOOT_AWARE: u32 = 0x0008_0000;
pub const MATCH_DIRECT_BOOT_UNAWARE: u32 = 0x0004_0000;
pub const MATCH_DISABLED_COMPONENTS: u32 = 0x0000_0200;

pub const COMPONENT_ENABLED_STATE_DEFAULT: i32 = 0;
pub const COMPONENT_ENABLED_STATE_ENABLED: i32 = 1;
pub const COMPONENT_ENABLED_STATE_DISABLED: i32 = 2;
pub const COMPONENT_ENABLED_STATE_DISABLED_USER: i32 = 3;
pub const COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED: i32 = 4;

pub const RESTRICTION_HIDE_FROM_SUGGESTIONS: u32 = 1;

pub const FLAG_CACHE_NOTIFICATION_SHORTCUTS: i32 = 0;
pub const FLAG_CACHE_BUBBLE_SHORTCUTS: i32 = 1;
pub const FLAG_CACHE_PEOPLE_TILE_SHORTCUTS: i32 = 2;

pub const SHORTCUT_CACHE_NOTIFICATION: u32 = 1 << 0;
pub const SHORTCUT_CACHE_BUBBLE: u32 = 1 << 1;
pub const SHORTCUT_CACHE_PEOPLE_TILE: u32 = 1 << 2;

pub const SHORTCUT_FLAG_DYNAMIC: u32 = 1 << 0;
pub const SHORTCUT_FLAG_PINNED: u32 = 1 << 1;
pub const SHORTCUT_FLAG_MANIFEST: u32 = 1 << 3;
pub const SHORTCUT_FLAG_CACHED_ALL: u32 = 0x3c00;

pub const SHORTCUT_QUERY_MATCH_DYNAMIC: u32 = 1 << 0;
pub const SHORTCUT_QUERY_MATCH_PINNED: u32 = 1 << 1;
pub const SHORTCUT_QUERY_GET_KEY_FIELDS_ONLY: u32 = 1 << 2;
pub const SHORTCUT_QUERY_MATCH_MANIFEST: u32 = 1 << 3;
pub const SHORTCUT_QUERY_MATCH_CACHED: u32 = 1 << 4;
pub const SHORTCUT_QUERY_MATCH_PINNED_BY_ANY_LAUNCHER: u32 = 1 << 10;
pub const SHORTCUT_QUERY_GET_PERSONS_DATA: u32 = 1 << 11;
pub const SHORTCUT_QUERY_MATCH_ALL_KINDS: u32 = SHORTCUT_QUERY_MATCH_DYNAMIC
    | SHORTCUT_QUERY_MATCH_PINNED
    | SHORTCUT_QUERY_MATCH_MANIFEST
    | SHORTCUT_QUERY_MATCH_CACHED;
pub const SHORTCUT_QUERY_MATCH_ALL_KINDS_WITH_ALL_PINNED: u32 =
    SHORTCUT_QUERY_MATCH_ALL_KINDS | SHORTCUT_QUERY_MATCH_PINNED_BY_ANY_LAUNCHER;

pub const PENDING_INTENT_BACKGROUND_ACTIVITY_START_SYSTEM_DEFINED: i32 = 0;
pub const PENDING_INTENT_BACKGROUND_ACTIVITY_START_ALLOWED: i32 = 1;

pub const REQUEST_LAUNCHER_ACTIVITIES: i32 = 1;
pub const REQUEST_RESOLVE_ACTIVITY: i32 = 2;
pub const REQUEST_SHORTCUT_CONFIG_ACTIVITIES: i32 = 3;
pub const REQUEST_PACKAGE_ENABLED: i32 = 4;
pub const REQUEST_SUSPENDED_EXTRAS: i32 = 5;
pub const REQUEST_APPLICATION_INFO: i32 = 6;
pub const REQUEST_USAGE_LIMIT: i32 = 7;
pub const REQUEST_ACTIVITY_ENABLED: i32 = 8;
pub const REQUEST_SHORTCUTS: i32 = 9;
pub const REQUEST_SHORTCUT_ICON: i32 = 10;
pub const REQUEST_ALL_INSTALLER_SESSIONS: i32 = 11;
pub const REQUEST_ACTIVITY_OVERRIDES: i32 = 12;
pub const REQUEST_SHORTCUT_CONFIG_INTENT: i32 = 13;
pub const REQUEST_SHORTCUT_INTENT: i32 = 14;
pub const REQUEST_ACTIVITY_LAUNCH_INTENT: i32 = 15;
pub const REQUEST_HAS_SHORTCUT_HOST_PERMISSION: i32 = 16;
pub const REQUEST_HIDE_FROM_SUGGESTIONS: i32 = 17;

pub const ACTION_START_MAIN_ACTIVITY: i32 = 1;
pub const ACTION_START_SHORTCUT: i32 = 2;
pub const ACTION_START_SESSION_DETAILS: i32 = 3;
pub const ACTION_SHOW_APP_DETAILS: i32 = 4;
pub const ACTION_PIN_SHORTCUTS: i32 = 5;
pub const ACTION_CACHE_SHORTCUTS: i32 = 6;
pub const ACTION_UNCACHE_SHORTCUTS: i32 = 7;

pub const PACKAGE_EVENT_ADDED: i32 = 1;
pub const PACKAGE_EVENT_REMOVED: i32 = 2;
pub const PACKAGE_EVENT_CHANGED: i32 = 3;
pub const PACKAGE_EVENT_AVAILABLE: i32 = 4;
pub const PACKAGE_EVENT_UNAVAILABLE: i32 = 5;
pub const PACKAGE_EVENT_SUSPENDED: i32 = 6;
pub const PACKAGE_EVENT_UNSUSPENDED: i32 = 7;
pub const PACKAGE_EVENT_SHORTCUT_CHANGED: i32 = 8;
pub const PACKAGE_EVENT_LOADING_PROGRESS: i32 = 9;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CallerIdentity {
    pub uid: u32,
    pub pid: u32,
}

impl CallerIdentity {
    pub fn user_id(&self) -> u32 {
        self.uid / PER_USER_RANGE
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct ComponentName {
    pub package_name: String,
    pub class_name: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IntentSpec {
    pub action: Option<String>,
    pub data_uri: Option<String>,
    pub mime_type: Option<String>,
    pub package_name: Option<String>,
    pub component: Option<ComponentName>,
    pub categories: Vec<String>,
    pub flags: u32,
    pub referrer_uri: Option<String>,
    pub application_uid: i32,
    pub source_bounds: Option<RectSpec>,
}

impl IntentSpec {
    pub fn main_launcher(package_name: &str) -> Self {
        Self {
            action: Some("android.intent.action.MAIN".to_owned()),
            data_uri: None,
            mime_type: None,
            package_name: Some(package_name.to_owned()),
            component: None,
            categories: vec!["android.intent.category.LAUNCHER".to_owned()],
            flags: 0,
            referrer_uri: None,
            application_uid: -1,
            source_bounds: None,
        }
    }

    pub fn create_shortcut(package_name: Option<&str>) -> Self {
        Self {
            action: Some("android.intent.action.CREATE_SHORTCUT".to_owned()),
            data_uri: None,
            mime_type: None,
            package_name: package_name.map(str::to_owned),
            component: None,
            categories: Vec::new(),
            flags: 0,
            referrer_uri: None,
            application_uid: -1,
            source_bounds: None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RectSpec {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActivityLaunchOptions {
    pub apply_activity_flags_for_bubbles: bool,
    pub apply_multiple_task_flag_for_shortcut: bool,
    pub apply_no_user_action_flag_for_shortcut: bool,
    pub pending_intent_background_activity_start_mode: i32,
    pub splash_screen_theme: Option<String>,
}

impl Default for ActivityLaunchOptions {
    fn default() -> Self {
        Self {
            apply_activity_flags_for_bubbles: false,
            apply_multiple_task_flag_for_shortcut: false,
            apply_no_user_action_flag_for_shortcut: false,
            pending_intent_background_activity_start_mode:
                PENDING_INTENT_BACKGROUND_ACTIVITY_START_SYSTEM_DEFINED,
            splash_screen_theme: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExtraValue {
    Null,
    String(String),
    Int(i32),
    Long(i64),
    Double(f64),
    Boolean(bool),
    Bytes(Vec<u8>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
    DoubleArray(Vec<f64>),
    BooleanArray(Vec<bool>),
    StringArray(Vec<String>),
    Bundle(LauncherExtras),
}

pub type LauncherExtras = BTreeMap<String, ExtraValue>;

#[derive(Clone, Debug)]
pub struct ActivityInfo {
    /// Complete original PMS value. Existing internal policy projections must not rebuild a
    /// partial ApplicationInfo or replace its resource fields when returning the selected wire.
    pub original: LauncherActivityRead,
    pub component: ComponentName,
    pub user_id: u32,
    pub uid: u32,
    pub enabled: bool,
    pub exported: bool,
    pub direct_boot_aware: bool,
    pub synthetic: bool,
    /// `IncrementalStatesInfo` projected by `LauncherActivityInfoInternal`.
    pub incremental_loading: bool,
    pub incremental_loading_progress: f32,
}

#[derive(Clone, Debug)]
pub struct ActivityOverride {
    pub source_package_name: String,
    pub activity: ActivityInfo,
}

#[derive(Clone, Debug)]
pub struct ApplicationInfo {
    pub original: LauncherApplicationRead,
    pub package_name: String,
    pub user_id: u32,
    pub uid: u32,
    pub version_code: i64,
    pub enabled: bool,
    pub system_app: bool,
    pub updated_system_app: bool,
    pub suspended: bool,
    pub loading: bool,
    pub loading_progress: f32,
    pub suspended_launcher_extras: LauncherExtras,
    pub requested_permissions: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ShortcutInfo {
    pub user_id: u32,
    pub id: String,
    pub package_name: String,
    pub activity: Option<ComponentName>,
    pub last_changed_timestamp: i64,
    pub flags: u32,
    pub icon_resource_id: u32,
    pub icon_uri: Option<String>,
    pub locus_id: Option<String>,
    pub starting_theme_resource_name: Option<String>,
    pub removed: bool,
}

/// Original ShortcutInfo entries, retained as the same objects through each
/// listener's filter and serialized only at that listener's Binder call.
#[cfg(target_os = "android")]
pub type CallbackShortcutInfo = crate::native_shortcut_state::ShortcutInfo;
// Existing non-platform host samples keep their original input carrier. This
// alias constructs no Android object and is not selected by the phone graph.
#[cfg(not(target_os = "android"))]
pub type CallbackShortcutInfo = ShortcutInfo;
#[cfg(not(target_os = "android"))]
impl ShortcutInfo {
    pub(crate) fn user_id(&self) -> u32 { self.user_id }
    pub(crate) fn package_name(&self) -> String { self.package_name.clone() }
    pub(crate) fn icon_resource_id(&self) -> u32 { self.icon_resource_id }
    pub(crate) fn icon_uri(&self) -> Option<String> { self.icon_uri.clone() }
    pub(crate) fn starting_theme_resource_name(&self) -> Option<String> { self.starting_theme_resource_name.clone() }
    pub(crate) fn activity(&self) -> Option<ComponentName> { self.activity.clone() }
    pub(crate) fn last_changed_timestamp(&self) -> i64 { self.last_changed_timestamp }
    pub(crate) fn id(&self) -> String { self.id.clone() }
    pub(crate) fn locus_id(&self) -> Option<String> { self.locus_id.clone() }
    pub(crate) fn flags(&self) -> u32 { self.flags }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ShortcutQuery {
    pub changed_since: i64,
    /// `None` is unset; `Some("")` is an explicitly set package and must reach Shortcut as a
    /// no-match query rather than changing ID/locus validation.
    pub package_name: Option<String>,
    /// `ShortcutQueryWrapper` preserves outer-list nullability, empty-list presence, each
    /// nullable String/LocusId entry, and list order.  A null locus entry matches a shortcut
    /// with no LocusId, matching AOSP's `ArraySet<LocusId>.contains(null)` behavior.
    pub shortcut_ids: Option<Vec<Option<String>>>,
    pub locus_ids: Option<Vec<Option<String>>>,
    pub activity: Option<ComponentName>,
    pub query_flags: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionInfo {
    pub session_id: i32,
    pub user_id: u32,
    pub installer_uid: u32,
    pub app_package_name: Option<String>,
    pub active: bool,
    pub progress: f32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UsageLimit {
    pub total_usage_limit_millis: i64,
    pub usage_remaining_millis: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfileInfo {
    pub user_id: u32,
    pub managed_profile: bool,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PackageEvent {
    Added {
        package_name: String,
        user_id: u32,
    },
    InternalRemoved {
        package_name: String,
        user_id: u32,
        replacing: bool,
        visibility_allow_list_app_ids: Option<Vec<u32>>,
    },
    Modified {
        package_name: String,
        user_id: u32,
    },
    StateChanged {
        package_name: String,
        user_id: u32,
    },
    Available {
        package_names: Vec<String>,
        user_id: u32,
        replacing: bool,
    },
    Unavailable {
        package_names: Vec<String>,
        user_id: u32,
        replacing: bool,
    },
    Suspended {
        package_names: Vec<String>,
        user_id: u32,
    },
    Unsuspended {
        package_names: Vec<String>,
        user_id: u32,
    },
    ShortcutChanged {
        package_name: String,
        user_id: u32,
    },
    LoadingProgress {
        package_name: String,
        user_id: u32,
        progress: f32,
    },
}

/// The client-visible event after LauncherApps has applied its owner-specific profile,
/// visibility, allow-list, suspension-extra, and Shortcut query filtering.
#[derive(Clone, Debug, PartialEq)]
pub struct AppsChangedEvent {
    pub kind: i32,
    pub user_id: u32,
    pub package_name: Option<String>,
    pub package_names: Vec<String>,
    pub replacing: bool,
    pub loading_progress: f32,
    pub visibility_allow_list_app_ids: Vec<u32>,
    pub launcher_extras: LauncherExtras,
    pub shortcuts: Vec<LauncherShortcutRead>,
}

/// Original complete ShortcutInfo values from the same Shortcut owner. Key-only
/// results use that owner's clone flags, not an independently reduced LA DTO.
pub type LauncherShortcutRead = native_shortcut_service_aidl::aidl::com::android::server::pm::
    nativeshortcut::NativeShortcutInfo::NativeShortcutInfo;

#[derive(Clone, Debug, PartialEq)]
pub enum InstallerSessionEvent {
    Created {
        session_id: i32,
        user_id: u32,
    },
    BadgingChanged {
        session_id: i32,
        user_id: u32,
    },
    ActiveChanged {
        session_id: i32,
        user_id: u32,
        active: bool,
    },
    ProgressChanged {
        session_id: i32,
        user_id: u32,
        progress: f32,
    },
    Finished {
        session_id: i32,
        user_id: u32,
        success: bool,
    },
}

impl InstallerSessionEvent {
    pub fn user_id(&self) -> u32 {
        match self {
            Self::Created { user_id, .. }
            | Self::BadgingChanged { user_id, .. }
            | Self::ActiveChanged { user_id, .. }
            | Self::ProgressChanged { user_id, .. }
            | Self::Finished { user_id, .. } => *user_id,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LauncherRequest {
    pub kind: i32,
    pub user_id: u32,
    pub calling_package: String,
    pub package_name: Option<String>,
    pub component: Option<ComponentName>,
    pub shortcut_id: Option<String>,
    pub shortcut_query: Option<ShortcutQuery>,
    pub flags: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LauncherAction {
    pub kind: i32,
    pub user_id: u32,
    pub calling_package: String,
    pub calling_feature_id: Option<String>,
    pub package_name: Option<String>,
    pub component: Option<ComponentName>,
    pub shortcut_id: Option<String>,
    pub shortcut_ids: Vec<String>,
    pub cache_flags: i32,
    pub source_bounds: Option<RectSpec>,
    pub options: Option<ActivityLaunchOptions>,
}

#[derive(Clone, Debug, Default)]
pub struct LauncherResult {
    pub boolean_value: bool,
    pub int_value: i32,
    /// A list-producing LauncherApps method returns `null` rather than an empty list for this
    /// exact cross-profile denial; keep that shape visible to the Framework client.
    pub profile_access_denied: bool,
    pub resolved_activity: Option<ActivityInfo>,
    pub application: Option<ApplicationInfo>,
    pub launcher_extras: Option<LauncherExtras>,
    pub activities: Vec<ActivityInfo>,
    pub activity_overrides: Vec<ActivityOverride>,
    pub shortcuts: Vec<ShortcutInfo>,
    pub sessions: Vec<SessionInfo>,
    pub usage_limit: Option<UsageLimit>,
}

#[derive(Clone, Debug)]
pub enum LauncherAppsError {
    /// Same original Throwable supplied by another Android owner.
    Original(native_handler_runtime::CallbackFailure),
    Security(String),
    IllegalArgument(String),
    IllegalState(String),
    NotFound(String),
    ActivityNotFound(String),
    Dependency(String),
}

impl fmt::Display for LauncherAppsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Original(original) => fmt::Display::fmt(original, formatter),
            Self::Security(message)
            | Self::IllegalArgument(message)
            | Self::IllegalState(message)
            | Self::NotFound(message)
            | Self::ActivityNotFound(message)
            | Self::Dependency(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for LauncherAppsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Original(original) => Some(original), _ => None }
    }
}

pub trait AppsChangedListener: Send + Sync {
    fn on_package_event(&self, event: AppsChangedEvent)
        -> Result<(), native_handler_runtime::CallbackFailure>;
}

pub trait ShortcutChangeListener: Send + Sync {
    fn on_shortcuts_added_or_updated(
        &self,
        package_name: &str,
        user_id: u32,
        shortcuts: Vec<CallbackShortcutInfo>,
    ) -> Result<(), native_handler_runtime::CallbackFailure>;
    fn on_shortcuts_removed(
        &self,
        package_name: &str,
        user_id: u32,
        shortcuts: Vec<CallbackShortcutInfo>,
    ) -> Result<(), native_handler_runtime::CallbackFailure>;
}

pub trait InstallerSessionListener: Send + Sync {
    fn on_installer_session_event(&self, event: InstallerSessionEvent) -> Result<(), String>;
}

/// Package's actual visibility/component authority.  All methods see `caller` explicitly because
/// LauncherApps clears Binder identity around the same PackageManagerInternal calls in AOSP.
pub trait LauncherAppsPackageAccess: Send + Sync {
    /// Original IPackageManager.getPackageUid input, including null and malformed
    /// UTF-16. LauncherApps, not this producer, owns its RemoteException catch.
    fn package_uid_utf16(&self, package_name: Option<&[u16]>, flags: i64, user_id: i32)
        -> Result<i32, LauncherAppsError>;
    /// Ordered PMI.queryIntentActivities result, with one generated ActivityInfo
    /// and nested ApplicationInfo from each selected Computer. Incremental state
    /// is deliberately read separately at the original LauncherApps loop point.
    #[allow(clippy::too_many_arguments)]
    fn launcher_activity_infos(&self, caller_uid: u32, action: &str,
        category: Option<&str>, package_name: Option<&[u16]>,
        component: Option<&LauncherComponentRead>, flags: u32, user_id: i32)
        -> Result<Vec<LauncherActivityRead>, LauncherAppsError>;
    fn launcher_activity_info(&self, caller_uid: u32,
        component: Option<&LauncherComponentRead>, flags: u32, user_id: i32)
        -> Result<Option<LauncherActivityRead>, LauncherAppsError>;
    fn launcher_application_info(&self, caller_uid: u32, package_name: Option<&[u16]>,
        flags: i64, user_id: i32)
        -> Result<Option<LauncherApplicationRead>, LauncherAppsError>;
    /// Exact getPackageInfo(...).applicationInfo.enabled, not a flags=0 app lookup.
    fn launcher_package_enabled(&self, caller_uid: u32, package_name: Option<&[u16]>,
        flags: u32, user_id: i32) -> Result<Option<bool>, LauncherAppsError>;
    fn launcher_component_enabled_setting(&self, caller_uid: u32,
        component: Option<&LauncherComponentRead>, user_id: i32)
        -> Result<i32, LauncherAppsError>;
    fn launcher_incremental_states_info(&self, package_name: &[u16],
        caller_uid: u32, user_id: i32)
        -> Result<Option<LauncherIncrementalStates>, LauncherAppsError>;
    fn launcher_installed_applications(&self, caller_uid: u32, flags: u32, user_id: i32)
        -> Result<Vec<LauncherApplicationRead>, LauncherAppsError>;
    /// Separate getPackage/getRequestedPermissions at shouldShowSyntheticActivity,
    /// not a permission field borrowed from an earlier ApplicationInfo snapshot.
    fn launcher_package_requests_permissions(&self, package_name: &[u16])
        -> Result<bool, LauncherAppsError>;
    fn launcher_can_query_package(&self, caller_uid: u32, package_name: Option<&[u16]>)
        -> Result<bool, LauncherAppsError>;
    fn verify_calling_package(
        &self,
        caller: &CallerIdentity,
        package_name: &str,
    ) -> Result<(), LauncherAppsError>;
    fn is_package_visible(
        &self,
        caller_uid: u32,
        package_name: &str,
        user_id: u32,
        filter_uninstalled: bool,
    ) -> Result<bool, LauncherAppsError>;
    fn query_activities(
        &self,
        caller_uid: u32,
        intent: &IntentSpec,
        flags: u32,
        user_id: u32,
    ) -> Result<Vec<ActivityInfo>, LauncherAppsError>;
    fn activity_info(
        &self,
        caller_uid: u32,
        component: &ComponentName,
        flags: u32,
        user_id: u32,
    ) -> Result<Option<ActivityInfo>, LauncherAppsError>;
    fn application_info(
        &self,
        caller_uid: u32,
        package_name: &str,
        flags: u32,
        user_id: u32,
    ) -> Result<Option<ApplicationInfo>, LauncherAppsError>;
    fn installed_applications(
        &self,
        caller_uid: u32,
        user_id: u32,
    ) -> Result<Vec<ApplicationInfo>, LauncherAppsError>;
    fn component_enabled_setting(
        &self,
        caller_uid: u32,
        component: &ComponentName,
        user_id: u32,
    ) -> Result<i32, LauncherAppsError>;
    fn distracting_restrictions(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<u32, LauncherAppsError>;
    fn suspended_launcher_extras(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<LauncherExtras>, LauncherAppsError>;
    fn package_uid(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<u32>, LauncherAppsError>;
    fn for_each_installed_package(&self, user_id: i32,
        action: &mut dyn FnMut(&[u16]) -> Result<(), LauncherAppsError>) -> Result<(), LauncherAppsError>;
    fn register_loading_progress_listener(
        &self,
        package_name: &str,
        user_id: u32,
        listener: Arc<dyn LoadingProgressListener>,
    ) -> Result<(), LauncherAppsError>;
}

/// Same original values used on the selected typed LauncherApps read wire.
pub type LauncherComponentRead = native_launcher_apps_aidl::aidl::com::android::server::pm::
    nativelauncherapps::NativeComponent::NativeComponent;
pub type LauncherActivityRead = native_launcher_apps_aidl::aidl::com::android::server::pm::
    nativelauncherapps::NativeActivityInfo::NativeActivityInfo;
pub type LauncherApplicationRead = native_launcher_apps_aidl::aidl::com::android::server::pm::
    nativelauncherapps::NativeApplicationInfo::NativeApplicationInfo;
pub type LauncherSessionRead = native_package_installer_aidl::aidl::com::android::server::pm::
    nativepackageinstaller::NativeInstallSessionInfo::NativeInstallSessionInfo;
pub type LauncherInstallerCallback = dyn native_package_installer_aidl::aidl::com::android::server::pm::
    nativepackageinstaller::INativePackageInstallerCallback::INativePackageInstallerCallback;

/// Original IncrementalStatesInfo read at its own PackageManagerInternal call.
pub struct LauncherIncrementalStates {
    pub loading: bool,
    pub progress: f32,
}

/// User's profile fact owner.  LauncherApps performs the exact preflight sequence before asking
/// `is_profile_accessible`, so User remains the only owner of profile grouping/enabled facts.
pub trait LauncherAppsUserAccess: Send + Sync {
    /// Same UserManager.getUserInfo result; null is dereferenced by the original service caller.
    fn user_info_managed_profile(&self, user_id: i32) -> Result<Option<bool>, LauncherAppsError>;
    /// Original UMS LocalService signed user arguments, including invalid negative IDs.
    fn is_profile_accessible_signed(&self, calling_user_id: i32, target_user_id: i32,
        message: &str, throw_security_exception: bool) -> Result<bool, LauncherAppsError>;
    fn is_calling_user_a_profile(&self, user_id: u32) -> Result<bool, LauncherAppsError>;
    fn is_profile_accessible(
        &self,
        calling_user_id: u32,
        target_user_id: u32,
        message: &str,
        throw_security_exception: bool,
    ) -> Result<bool, LauncherAppsError>;
    /// Exact `UserManager.getUserProfiles()` projection used by LauncherAppsService.onStart;
    /// this is intentionally distinct from `getEnabledProfileIds(callingUser)` used by session
    /// enumeration.
    fn system_user_profiles(&self) -> Result<Vec<u32>, LauncherAppsError>;
    fn enabled_profile_ids(&self, user_id: u32) -> Result<Vec<u32>, LauncherAppsError>;
    fn profiles(&self, user_id: u32) -> Result<Vec<ProfileInfo>, LauncherAppsError>;
}

pub trait LauncherAppsPermissionAccess: Send + Sync {
    /// Same mContext PermissionChecker preflight, including its same-process
    /// package attribution. This is NOT Context.enforceCallingPermission.
    fn dump_callback_preflight(&self, caller: &CallerIdentity) -> Result<i32, LauncherAppsError>;
    /// The register branch's following mContext.getPackageManager().getNameForUid
    /// expression. No name/package state is retained by LauncherApps.
    fn dump_callback_name_for_uid(&self, uid: i32) -> Result<Option<String>, LauncherAppsError>;
    fn has_interact_across_users_full(
        &self,
        caller: &CallerIdentity,
    ) -> Result<bool, LauncherAppsError>;
    fn has_access_shortcuts(&self, caller: &CallerIdentity) -> Result<bool, LauncherAppsError>;
    fn has_start_tasks_from_recents(
        &self,
        caller: &CallerIdentity,
    ) -> Result<bool, LauncherAppsError>;
}

pub trait LauncherAppsDevicePolicyAccess: Send + Sync {
    /// The original constructor's Context.getSystemService call, after both Shortcut
    /// registrations and after the callback Handler was obtained. Preserve a null manager.
    fn finish_constructor_context_lookup(&self) -> Result<(), LauncherAppsError>;
    fn device_owner_exists(&self) -> Result<bool, LauncherAppsError>;
    fn profile_owner_package(&self, user_id: u32) -> Result<Option<String>, LauncherAppsError>;
    fn launcher_shortcut_overrides(&self) -> Result<BTreeMap<String, String>, LauncherAppsError>;
}

pub trait LauncherAppsSettingsAccess: Send + Sync {
    fn show_hidden_launcher_icon_apps_enabled(&self) -> Result<bool, LauncherAppsError>;
}

pub trait LauncherAppsShortcutAccess: Send + Sync {
    fn get_shortcuts_original(&self, _caller: &CallerIdentity, _calling_package: &str,
        _calling_user: u32, _target_user: u32, _query_package: Option<&str>, _flags: u32) -> Result<Vec<
        native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::NativeShortcutInfo::NativeShortcutInfo>,
        LauncherAppsError> {
        Err(LauncherAppsError::Dependency("NativeBoundary: original Shortcut LocalService full read is not paired".into()))
    }
    fn has_shortcut_host_permission(
        &self,
        caller: &CallerIdentity,
        calling_package: &str,
    ) -> Result<bool, LauncherAppsError>;
    fn get_shortcuts(
        &self,
        caller: &CallerIdentity,
        calling_package: &str,
        calling_user_id: u32,
        target_user_id: u32,
        query: &ShortcutQuery,
    ) -> Result<Vec<ShortcutInfo>, LauncherAppsError>;
    fn pin_shortcuts(
        &self,
        caller: &CallerIdentity,
        calling_package: &str,
        calling_user_id: u32,
        target_package: &str,
        target_user_id: u32,
        shortcut_ids: &[String],
    ) -> Result<(), LauncherAppsError>;
    // This mirrors ShortcutService's narrow launcher-to-owner call shape; do not introduce a
    // cross-owner request container solely to reduce argument count.
    #[allow(clippy::too_many_arguments)]
    fn cache_shortcuts(
        &self,
        caller: &CallerIdentity,
        calling_package: &str,
        calling_user_id: u32,
        target_package: &str,
        target_user_id: u32,
        shortcut_ids: &[String],
        cache_flags: u32,
        cache: bool,
    ) -> Result<(), LauncherAppsError>;
    fn is_pinned_by_caller(
        &self,
        calling_user_id: u32,
        calling_package: &str,
        target_package: &str,
        shortcut_id: &str,
        target_user_id: u32,
    ) -> Result<bool, LauncherAppsError>;
    fn create_shortcut_intents(
        &self,
        caller: &CallerIdentity,
        calling_user_id: u32,
        calling_package: &str,
        target_package: &str,
        shortcut_id: &str,
        target_user_id: u32,
    ) -> Result<Vec<IntentSpec>, LauncherAppsError>;
    fn starting_theme_resource_name(
        &self,
        caller: &CallerIdentity,
        calling_user_id: u32,
        calling_package: &str,
        target_package: &str,
        shortcut_id: &str,
        target_user_id: u32,
    ) -> Result<Option<String>, LauncherAppsError>;
    /// Source `ShortcutServiceInternal.addListener(mPackageMonitor)`: this edge contains only
    /// package/user invalidation.  LauncherApps re-queries each launcher's snapshot on
    /// `android.bg`, exactly as `MyPackageMonitor.onShortcutChanged` does.
    fn add_launcher_apps_package_listener(
        &self,
        listener: Arc<dyn ShortcutPackageChangeSink>,
    ) -> Result<(), LauncherAppsError>;
    fn remove_launcher_apps_package_listener(&self) -> Result<(), LauncherAppsError>;
    /// Source `ShortcutServiceInternal.addShortcutChangeCallback(mShortcutChangeHandler)`: this
    /// edge carries the original changed/removed list on ShortcutService's delivery thread.
    fn add_launcher_apps_shortcut_change_listener(
        &self,
        listener: Arc<dyn ShortcutOwnerEventSink>,
    ) -> Result<(), LauncherAppsError>;
    fn remove_launcher_apps_shortcut_change_listener(&self) -> Result<(), LauncherAppsError>;
}

/// Narrow source-side `ShortcutChangeListener` edge consumed by LauncherApps' PackageMonitor.
pub trait ShortcutPackageChangeSink: Send + Sync {
    fn on_shortcut_package_changed(
        &self,
        package_name: String,
        user_id: u32,
    ) -> Result<(), LauncherAppsError>;
}

pub trait ShortcutOwnerEventSink: Send + Sync {
    fn on_shortcut_owner_event(
        &self,
        package_name: String,
        user_id: u32,
        removed: bool,
        shortcuts: &[CallbackShortcutInfo],
    ) -> Result<(), LauncherAppsError>;
}

pub trait LoadingProgressListener: Send + Sync {
    fn on_loading_progress(
        &self,
        package_name: String,
        user_id: u32,
        progress: f32,
    ) -> Result<(), LauncherAppsError>;
}

pub trait LauncherAppsInstallerAccess: Send + Sync {
    /// PackageInstallerService.getAllSessions returns its real generateInfoForCaller(false)
    /// values. An icon field is not populated by this method; a later SessionInfo getter owns
    /// its separate getSessionInfo(true) call, not LauncherApps' bulk transport.
    fn launcher_sessions(&self, user_id: i32) -> Result<Vec<LauncherSessionRead>, LauncherAppsError>;
    /// Original same-object IPackageInstallerCallback and PackageInstallerService's local
    /// IntPredicate overload. The one PIS RCL owns the calling-UID/predicate cookie; Frame
    /// unregisters directly through its same PackageInstaller Binder.
    fn register_package_installer_callback_original(&self,
        callback: &binder::Strong<LauncherInstallerCallback>,
        user_check: Arc<dyn Fn(i32) -> Result<bool, LauncherAppsError> + Send + Sync>)
        -> Result<(), LauncherAppsError>;
    fn all_sessions_as_system(&self, user_id: u32) -> Result<Vec<SessionInfo>, LauncherAppsError>;
    fn register_launcher_callback(
        &self,
        caller: CallerIdentity,
        user_check: Arc<dyn Fn(u32) -> bool + Send + Sync>,
        listener: Arc<dyn InstallerSessionListener>,
    ) -> Result<Arc<dyn InstallerSessionSubscription>, LauncherAppsError>;
}

pub trait InstallerSessionSubscription: Send + Sync {
    fn unregister(&self) -> Result<(), LauncherAppsError>;
}

pub trait LauncherAppsUsageStatsAccess: Send + Sync {
    fn is_caller_recents(&self, caller_uid: u32) -> Result<bool, LauncherAppsError>;
    fn app_usage_limit(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<UsageLimit>, LauncherAppsError>;
}

/// D04 is the sole owner of ActivityTask dispatch and PendingIntent state. LauncherApps only
/// forms the validated Android request and asks this edge to execute it.
pub trait LauncherAppsComponentDispatcher: Send + Sync {
    fn ensure_launcher_apps_activity_dispatch_ready(&self) -> Result<(), LauncherAppsError>;

    fn start_activity_as_user(
        &self,
        caller: &CallerIdentity,
        calling_package: &str,
        calling_feature_id: Option<&str>,
        intent: IntentSpec,
        options: ActivityLaunchOptions,
        user_id: u32,
    ) -> Result<bool, LauncherAppsError>;
    fn start_activities_as_package(
        &self,
        publisher_package: &str,
        publisher_feature_id: Option<&str>,
        intents: Vec<IntentSpec>,
        options: ActivityLaunchOptions,
        user_id: u32,
    ) -> Result<bool, LauncherAppsError>;
    fn create_activity_intent_sender(
        &self,
        request: PendingActivityIntentRequest,
    ) -> Result<StrongIntentSender, LauncherAppsError>;
}

/// The one late D04 ActivityTaskManager/PendingIntent edge.
///
/// LauncherApps itself is publishable before D04. Query, callback, PackageInstaller and Shortcut
/// operations remain available; only operations which actually need Activity/Task dispatch fail
/// with the explicit unavailable error below. The binding is one-way so a live service can never
/// silently switch Activity authority or Binder-death ownership.
pub struct LauncherAppsComponentDispatcherBinding {
    source: Mutex<Option<Arc<dyn LauncherAppsComponentDispatcher>>>,
}

impl LauncherAppsComponentDispatcherBinding {
    pub fn unavailable_until_d04() -> Arc<Self> {
        Arc::new(Self {
            source: Mutex::new(None),
        })
    }

    pub fn attached(
        source: Arc<dyn LauncherAppsComponentDispatcher>,
    ) -> Result<Arc<Self>, LauncherAppsError> {
        source.ensure_launcher_apps_activity_dispatch_ready()?;
        Ok(Arc::new(Self {
            source: Mutex::new(Some(source)),
        }))
    }

    pub fn attach(
        &self,
        source: Arc<dyn LauncherAppsComponentDispatcher>,
    ) -> Result<(), LauncherAppsError> {
        source.ensure_launcher_apps_activity_dispatch_ready()?;
        let mut binding = self.source.lock().map_err(|_| {
            LauncherAppsError::IllegalState(
                "LauncherApps D04 ActivityTaskManager binding lock is poisoned".to_owned(),
            )
        })?;
        if binding.is_some() {
            return Err(LauncherAppsError::IllegalState(
                "LauncherApps D04 ActivityTaskManager was attached more than once".to_owned(),
            ));
        }
        *binding = Some(source);
        Ok(())
    }

    fn source(&self) -> Result<Arc<dyn LauncherAppsComponentDispatcher>, LauncherAppsError> {
        self.source
            .lock()
            .map_err(|_| {
                LauncherAppsError::IllegalState(
                    "LauncherApps D04 ActivityTaskManager binding lock is poisoned".to_owned(),
                )
            })?
            .as_ref()
            .cloned()
            .ok_or_else(|| {
                LauncherAppsError::IllegalState(
                    "LauncherApps activity dispatch is unavailable until the real D04 ActivityTaskManager authority is attached"
                        .to_owned(),
                )
            })
    }
}

impl LauncherAppsComponentDispatcher for LauncherAppsComponentDispatcherBinding {
    fn ensure_launcher_apps_activity_dispatch_ready(&self) -> Result<(), LauncherAppsError> {
        self.source()?
            .ensure_launcher_apps_activity_dispatch_ready()
    }

    fn start_activity_as_user(
        &self,
        caller: &CallerIdentity,
        calling_package: &str,
        calling_feature_id: Option<&str>,
        intent: IntentSpec,
        options: ActivityLaunchOptions,
        user_id: u32,
    ) -> Result<bool, LauncherAppsError> {
        self.source()?.start_activity_as_user(
            caller,
            calling_package,
            calling_feature_id,
            intent,
            options,
            user_id,
        )
    }

    fn start_activities_as_package(
        &self,
        publisher_package: &str,
        publisher_feature_id: Option<&str>,
        intents: Vec<IntentSpec>,
        options: ActivityLaunchOptions,
        user_id: u32,
    ) -> Result<bool, LauncherAppsError> {
        self.source()?.start_activities_as_package(
            publisher_package,
            publisher_feature_id,
            intents,
            options,
            user_id,
        )
    }

    fn create_activity_intent_sender(
        &self,
        request: PendingActivityIntentRequest,
    ) -> Result<StrongIntentSender, LauncherAppsError> {
        self.source()?.create_activity_intent_sender(request)
    }
}

pub type StrongIntentSender = binder::Strong<dyn INativeLauncherIntentSender>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingActivityIntentRequest {
    pub creator_package: String,
    pub creator_uid: u32,
    pub user_id: u32,
    pub intents: Vec<IntentSpec>,
    pub one_shot: bool,
    pub immutable: bool,
    pub mutable: bool,
    pub cancel_current: bool,
    pub update_current: bool,
    pub options: ActivityLaunchOptions,
}

/// D03's broadcast/component lifecycle path owns receiver registration.  This edge makes the
/// first/last callback transition in LauncherApps match PackageMonitor registration exactly.
pub trait LauncherAppsBroadcastDispatcher: Send + Sync {
    fn register_launcher_apps_package_monitor(
        &self,
        sink: Arc<dyn LauncherAppsPackageEventSink>,
    ) -> Result<(), LauncherAppsError>;
    fn unregister_launcher_apps_package_monitor(&self) -> Result<(), LauncherAppsError>;
}

pub trait LauncherAppsPackageEventSink: Send + Sync {
    fn on_package_event(&self, event: PackageEvent) -> Result<(), LauncherAppsError>;
}

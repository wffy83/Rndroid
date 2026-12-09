// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Validated AIDL conversion for the owner-specific LauncherApps boundary.

#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_launcher_apps_owner::model::*;
use native_launcher_apps_aidl::aidl::com::android::server::pm::nativelauncherapps::{
    NativeActivityInfo::NativeActivityInfo as AidlActivityInfo,
    NativeActivityLaunchOptions::NativeActivityLaunchOptions as AidlActivityLaunchOptions,
    NativeActivityOverride::NativeActivityOverride as AidlActivityOverride,
    NativeApplicationInfo::NativeApplicationInfo as AidlApplicationInfo,
    NativeComponent::NativeComponent as AidlComponent,
    NativeExtraValue::NativeExtraValue as AidlExtraValue,
    NativeLauncherAction::NativeLauncherAction as AidlLauncherAction,
    NativeLauncherExtras::NativeLauncherExtras as AidlLauncherExtras,
    NativeLauncherRequest::NativeLauncherRequest as AidlLauncherRequest,
    NativeLauncherResult::NativeLauncherResult as AidlLauncherResult,
    NativePackageEvent::NativePackageEvent as AidlPackageEvent, NativeRect::NativeRect as AidlRect,
    NativeSessionInfo::NativeSessionInfo as AidlSessionInfo,
    NativeShortcutInfo::NativeShortcutInfo as AidlShortcutInfo,
    NativeShortcutQuery::NativeShortcutQuery as AidlShortcutQuery,
    NativeUsageLimit::NativeUsageLimit as AidlUsageLimit,
};
const EXTRA_NULL: i32 = 0;
const EXTRA_STRING: i32 = 1;
const EXTRA_INT: i32 = 2;
const EXTRA_LONG: i32 = 3;
const EXTRA_DOUBLE: i32 = 4;
const EXTRA_BOOLEAN: i32 = 5;
const EXTRA_BYTES: i32 = 6;
const EXTRA_INT_ARRAY: i32 = 7;
const EXTRA_LONG_ARRAY: i32 = 8;
const EXTRA_DOUBLE_ARRAY: i32 = 9;
const EXTRA_BOOLEAN_ARRAY: i32 = 10;
const EXTRA_STRING_ARRAY: i32 = 11;
const EXTRA_BUNDLE: i32 = 12;

pub fn request_from_aidl(value: &AidlLauncherRequest) -> Result<LauncherRequest, String> {
    Ok(LauncherRequest {
        kind: value.r#kind,
        user_id: unsigned(value.r#userId, "userId")?,
        calling_package: required(&value.r#callingPackage, "callingPackage")?.to_owned(),
        package_name: empty_to_none(&value.r#packageName),
        component: value
            .r#component
            .as_ref()
            .map(component_from_aidl)
            .transpose()?,
        shortcut_id: empty_to_none(&value.r#shortcutId),
        shortcut_query: value
            .r#shortcutQuery
            .as_ref()
            .map(shortcut_query_from_aidl)
            .transpose()?,
        flags: value.r#flags as u32,
    })
}

pub fn action_from_aidl(value: &AidlLauncherAction) -> Result<LauncherAction, String> {
    Ok(LauncherAction {
        kind: value.r#kind,
        user_id: unsigned(value.r#userId, "userId")?,
        calling_package: required(&value.r#callingPackage, "callingPackage")?.to_owned(),
        calling_feature_id: empty_to_none(&value.r#callingFeatureId),
        package_name: empty_to_none(&value.r#packageName),
        component: value
            .r#component
            .as_ref()
            .map(component_from_aidl)
            .transpose()?,
        shortcut_id: empty_to_none(&value.r#shortcutId),
        shortcut_ids: value.r#shortcutIds.clone(),
        cache_flags: value.r#cacheFlags,
        source_bounds: value.r#sourceBounds.as_ref().map(rect_from_aidl),
        options: value.r#options.as_ref().map(options_from_aidl),
    })
}

pub fn result_to_aidl(value: &LauncherResult) -> AidlLauncherResult {
    AidlLauncherResult {
        r#booleanValue: value.boolean_value,
        r#intValue: value.int_value,
        r#profileAccessDenied: value.profile_access_denied,
        r#resolvedActivity: value.resolved_activity.as_ref().map(activity_to_aidl),
        r#application: value.application.as_ref().map(application_to_aidl),
        r#launcherExtras: value
            .launcher_extras
            .as_ref()
            .map(|extras| AidlLauncherExtras {
                r#values: extras_to_aidl(extras),
            }),
        r#activities: value.activities.iter().map(activity_to_aidl).collect(),
        r#activityOverrides: value
            .activity_overrides
            .iter()
            .map(activity_override_to_aidl)
            .collect(),
        r#shortcuts: value.shortcuts.iter().map(shortcut_to_aidl).collect(),
        r#sessions: value.sessions.iter().map(session_to_aidl).collect(),
        r#usageLimit: value.usage_limit.as_ref().map(usage_limit_to_aidl),
    }
}

pub fn package_event_to_aidl(value: &AppsChangedEvent) -> AidlPackageEvent {
    AidlPackageEvent {
        r#kind: value.kind,
        r#userId: signed(value.user_id),
        r#packageName: value.package_name.clone(),
        r#packageNames: value.package_names.clone(),
        r#replacing: value.replacing,
        r#loadingProgress: value.loading_progress,
        r#visibilityAllowListAppIds: value
            .visibility_allow_list_app_ids
            .iter()
            .map(|app_id| signed(*app_id))
            .collect(),
        r#launcherExtras: extras_to_aidl(&value.launcher_extras),
        r#shortcuts: value.shortcuts.clone(),
    }
}

pub fn component_from_aidl(value: &AidlComponent) -> Result<ComponentName, String> {
    Ok(ComponentName {
        // The selected original read methods retain UTF-16 directly and bypass this legacy
        // scalar-only request model. Never substitute U+FFFD for an unsupported scalar key.
        package_name: String::from_utf16(&value.r#packageName)
            .map_err(|_| "NativeBoundary: scalar launcher request package contains unpaired UTF-16".to_owned())?,
        class_name: String::from_utf16(&value.r#className)
            .map_err(|_| "NativeBoundary: scalar launcher request class contains unpaired UTF-16".to_owned())?,
    })
}

pub fn component_to_aidl(value: &ComponentName) -> AidlComponent {
    AidlComponent {
        r#packageName: value.package_name.to_utf16_vec(),
        r#className: value.class_name.to_utf16_vec(),
    }
}

pub fn options_from_aidl(value: &AidlActivityLaunchOptions) -> ActivityLaunchOptions {
    ActivityLaunchOptions {
        apply_activity_flags_for_bubbles: value.r#applyActivityFlagsForBubbles,
        apply_multiple_task_flag_for_shortcut: value.r#applyMultipleTaskFlagForShortcut,
        apply_no_user_action_flag_for_shortcut: value.r#applyNoUserActionFlagForShortcut,
        pending_intent_background_activity_start_mode: value
            .r#pendingIntentBackgroundActivityStartMode,
        splash_screen_theme: empty_to_none(&value.r#splashScreenTheme),
    }
}

/// Copies nullable `ShortcutQueryWrapper` fields from the inbound wire verbatim: it neither
/// reorders, drops, nor defaults list entries, and `Some("")` remains distinct from unset.
pub fn shortcut_query_from_aidl(value: &AidlShortcutQuery) -> Result<ShortcutQuery, String> {
    Ok(ShortcutQuery {
        changed_since: value.r#changedSince,
        // `setPackage("")` is present in API 34: it passes the ID/locus presence check and
        // naturally returns no package match. Only a null package is unset.
        package_name: value.r#packageName.clone(),
        shortcut_ids: value.r#shortcutIds.clone(),
        locus_ids: value.r#locusIds.clone(),
        activity: value
            .r#activity
            .as_ref()
            .map(component_from_aidl)
            .transpose()?,
        query_flags: value.r#queryFlags as u32,
    })
}

pub fn activity_to_aidl(value: &ActivityInfo) -> AidlActivityInfo {
    let mut original = value.original.clone();
    original.synthetic = value.synthetic;
    original.incrementalLoading = value.incremental_loading;
    original.incrementalLoadingProgress = value.incremental_loading_progress;
    original
}

pub fn activity_override_to_aidl(value: &ActivityOverride) -> AidlActivityOverride {
    AidlActivityOverride {
        r#sourcePackageName: value.source_package_name.clone(),
        r#activity: activity_to_aidl(&value.activity),
    }
}

pub fn application_to_aidl(value: &ApplicationInfo) -> AidlApplicationInfo {
    value.original.clone()
}

pub fn shortcut_to_aidl(value: &ShortcutInfo) -> AidlShortcutInfo {
    AidlShortcutInfo {
        r#userId: signed(value.user_id),
        r#id: value.id.clone(),
        r#packageName: value.package_name.clone(),
        r#activity: value.activity.as_ref().map(component_to_aidl),
        r#lastChangedTimestamp: value.last_changed_timestamp,
        r#flags: value.flags as i32,
        r#iconResourceId: signed(value.icon_resource_id),
        r#iconUri: value.icon_uri.clone(),
        r#locusId: value.locus_id.clone(),
        r#startingThemeResourceName: value.starting_theme_resource_name.clone(),
        r#removed: value.removed,
    }
}

/// The existing callback DTO is formed only for this listener's Binder send.
/// The matched input still retains the same original ShortcutInfo allocation;
/// it was not frozen while entering LauncherApps or filtering another listener.
pub fn callback_shortcut_to_aidl(value: &CallbackShortcutInfo, removed: bool) -> AidlShortcutInfo {
    AidlShortcutInfo {
        r#userId: signed(value.user_id()),
        r#id: value.id(),
        r#packageName: value.package_name(),
        r#activity: value.activity().map(|activity| AidlComponent {
            r#packageName: activity.package_name.to_utf16_vec(),
            r#className: activity.class_name.to_utf16_vec(),
        }),
        r#lastChangedTimestamp: value.last_changed_timestamp(),
        r#flags: value.flags() as i32,
        r#iconResourceId: signed(value.icon_resource_id()),
        r#iconUri: value.icon_uri(),
        r#locusId: value.locus_id(),
        r#startingThemeResourceName: value.starting_theme_resource_name(),
        removed,
    }
}

pub fn session_to_aidl(value: &SessionInfo) -> AidlSessionInfo {
    AidlSessionInfo {
        r#sessionId: value.session_id,
        r#userId: signed(value.user_id),
        r#installerUid: signed(value.installer_uid),
        r#appPackageName: value.app_package_name.clone(),
        r#active: value.active,
        r#progress: value.progress,
    }
}

pub fn usage_limit_to_aidl(value: &UsageLimit) -> AidlUsageLimit {
    AidlUsageLimit {
        r#totalUsageLimitMillis: value.total_usage_limit_millis,
        r#usageRemainingMillis: value.usage_remaining_millis,
    }
}

pub fn extras_to_aidl(values: &LauncherExtras) -> Vec<AidlExtraValue> {
    values
        .iter()
        .map(|(key, value)| {
            let mut output = AidlExtraValue {
                r#key: key.clone(),
                r#kind: EXTRA_NULL,
                r#stringValue: None,
                r#intValue: 0,
                r#longValue: 0,
                r#doubleValue: 0.0,
                r#booleanValue: false,
                r#bytesValue: Vec::new(),
                r#intArrayValue: Vec::new(),
                r#longArrayValue: Vec::new(),
                r#doubleArrayValue: Vec::new(),
                r#booleanArrayValue: Vec::new(),
                r#stringArrayValue: Vec::new(),
                r#bundleValue: Vec::new(),
            };
            match value {
                ExtraValue::Null => {}
                ExtraValue::String(item) => {
                    output.r#kind = EXTRA_STRING;
                    output.r#stringValue = Some(item.clone());
                }
                ExtraValue::Int(item) => {
                    output.r#kind = EXTRA_INT;
                    output.r#intValue = *item;
                }
                ExtraValue::Long(item) => {
                    output.r#kind = EXTRA_LONG;
                    output.r#longValue = *item;
                }
                ExtraValue::Double(item) => {
                    output.r#kind = EXTRA_DOUBLE;
                    output.r#doubleValue = *item;
                }
                ExtraValue::Boolean(item) => {
                    output.r#kind = EXTRA_BOOLEAN;
                    output.r#booleanValue = *item;
                }
                ExtraValue::Bytes(item) => {
                    output.r#kind = EXTRA_BYTES;
                    output.r#bytesValue = item.clone();
                }
                ExtraValue::IntArray(item) => {
                    output.r#kind = EXTRA_INT_ARRAY;
                    output.r#intArrayValue = item.clone();
                }
                ExtraValue::LongArray(item) => {
                    output.r#kind = EXTRA_LONG_ARRAY;
                    output.r#longArrayValue = item.clone();
                }
                ExtraValue::DoubleArray(item) => {
                    output.r#kind = EXTRA_DOUBLE_ARRAY;
                    output.r#doubleArrayValue = item.clone();
                }
                ExtraValue::BooleanArray(item) => {
                    output.r#kind = EXTRA_BOOLEAN_ARRAY;
                    output.r#booleanArrayValue = item.clone();
                }
                ExtraValue::StringArray(item) => {
                    output.r#kind = EXTRA_STRING_ARRAY;
                    output.r#stringArrayValue = item.clone();
                }
                ExtraValue::Bundle(item) => {
                    output.r#kind = EXTRA_BUNDLE;
                    output.r#bundleValue = extras_to_aidl(item);
                }
            }
            output
        })
        .collect()
}

fn rect_from_aidl(value: &AidlRect) -> RectSpec {
    RectSpec {
        left: value.r#left,
        top: value.r#top,
        right: value.r#right,
        bottom: value.r#bottom,
    }
}

pub fn unsigned(value: i32, name: &str) -> Result<u32, String> {
    u32::try_from(value).map_err(|_| format!("{name} must not be negative"))
}

pub fn signed(value: u32) -> i32 {
    i32::try_from(value).expect("Android uid/user id must fit signed Binder int")
}

fn required<'a>(value: &'a str, name: &str) -> Result<&'a str, String> {
    // A non-null AIDL `String` may still be empty.  Android's ComponentName and LauncherApps
    // entry points defer that value to Package/Shortcut (or their normal security mismatch), so
    // do not turn it into an unrelated Native-boundary validation failure.
    let _ = name;
    Ok(value)
}

fn empty_to_none(value: &Option<String>) -> Option<String> {
    // Nullable Binder strings distinguish `null` from an empty package/action/data value.  The
    // latter must reach the owner unchanged so Package/Intent applies the AOSP error or matching
    // behavior; only required fields are rejected by `required` above.
    value.clone()
}

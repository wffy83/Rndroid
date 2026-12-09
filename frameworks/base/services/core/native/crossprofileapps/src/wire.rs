// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Owner-specific AIDL conversion for CrossProfileApps.
//!
//! AIDL is only the process boundary. The durable package/user/app-op policy facts never enter
//! these parcelables, and no generic Bundle/Intent compatibility layer is introduced here.

use crate::native_cross_profile_apps_owner::model::*;
pub use native_cross_profile_apps_aidl::aidl::com::android::server::pm::nativecrossprofileapps::NativeCrossProfileActivityOptions::NativeCrossProfileActivityOptions as AidlActivityOptions;
pub use native_cross_profile_apps_aidl::aidl::com::android::server::pm::nativecrossprofileapps::NativeCrossProfileComponent::NativeCrossProfileComponent as AidlComponent;
pub use native_cross_profile_apps_aidl::aidl::com::android::server::pm::nativecrossprofileapps::NativeCrossProfileIntent::NativeCrossProfileIntent as AidlIntent;
pub use native_cross_profile_apps_aidl::aidl::com::android::server::pm::nativecrossprofileapps::NativeCrossProfileIntentExtra::NativeCrossProfileIntentExtra as AidlIntentExtra;
pub use native_cross_profile_apps_aidl::aidl::com::android::server::pm::nativecrossprofileapps::NativeCrossProfileStartActivityRequest::NativeCrossProfileStartActivityRequest as AidlStartActivityRequest;
pub use native_cross_profile_apps_aidl::aidl::com::android::server::pm::nativecrossprofileapps::NativeCrossProfileStartIntentRequest::NativeCrossProfileStartIntentRequest as AidlStartIntentRequest;
use native_framework::native_intent::{ComponentName, Intent, IntentData, OrderedStringSet};

pub const EXTRA_NULL: i32 = 0;
pub const EXTRA_STRING: i32 = 1;
pub const EXTRA_BOOLEAN: i32 = 2;
pub const EXTRA_INTEGER: i32 = 3;
pub const EXTRA_LONG: i32 = 4;
pub const EXTRA_DOUBLE: i32 = 5;
pub const EXTRA_BYTE_ARRAY: i32 = 6;
pub const EXTRA_STRING_ARRAY: i32 = 7;
pub const EXTRA_BOOLEAN_ARRAY: i32 = 8;
pub const EXTRA_INTEGER_ARRAY: i32 = 9;
pub const EXTRA_LONG_ARRAY: i32 = 10;
pub const EXTRA_DOUBLE_ARRAY: i32 = 11;

pub fn component_from_aidl(value: &AidlComponent) -> ComponentName {
    ComponentName::new(value.r#packageName.clone(), value.r#className.clone())
}

pub fn component_to_aidl(value: &ComponentName) -> AidlComponent {
    AidlComponent {
        r#packageName: value.package_name().to_owned(),
        r#className: value.class_name().to_owned(),
    }
}

pub fn intent_from_aidl(value: &AidlIntent) -> Result<CrossProfileIntent, String> {
    let extras = value
        .r#extras
        .iter()
        .map(extra_from_aidl)
        .collect::<Result<Vec<_>, _>>()?;
    // URI decomposition remains at Package/D03's shared Intent resolver owner. The raw URI is
    // retained exactly here; the Package adapter must construct its resolver query from that
    // authoritative value instead of accepting a CrossProfileApps-local URI parser.
    let intent = Intent {
        action: value.r#action.clone(),
        data_uri: value.r#dataUri.clone(),
        mime_type: value.r#mimeType.clone(),
        identifier: value.r#identifier.clone(),
        package_name: value.r#packageName.clone(),
        component: value.r#component.as_ref().map(component_from_aidl),
        categories: value
            .r#categories
            .iter()
            .cloned()
            .collect::<OrderedStringSet>(),
        flags: value.r#flags as u32,
        data: IntentData {
            mime_type: value.r#mimeType.clone(),
            has_uri: value.r#dataUri.is_some(),
            ..IntentData::default()
        },
        ..Intent::default()
    };
    Ok(CrossProfileIntent::new(intent, extras))
}

pub fn intent_to_aidl(value: &CrossProfileIntent) -> AidlIntent {
    AidlIntent {
        r#action: value.intent.action.clone(),
        r#dataUri: value.intent.data_uri.clone(),
        r#mimeType: value.intent.mime_type.clone(),
        r#identifier: value.intent.identifier.clone(),
        r#packageName: value.intent.package_name.clone(),
        r#component: value.intent.component.as_ref().map(component_to_aidl),
        r#categories: value.intent.categories.iter().cloned().collect(),
        r#flags: value.intent.flags as i32,
        r#extras: value.extras.iter().map(extra_to_aidl).collect(),
    }
}

pub fn activity_options_from_aidl(value: &AidlActivityOptions) -> CrossProfileActivityOptions {
    CrossProfileActivityOptions {
        present: value.r#present,
        launch_display_id: value.r#launchDisplayId,
        launch_task_id: value.r#launchTaskId,
        avoid_move_to_front: value.r#avoidMoveToFront,
        disallow_enter_picture_in_picture_while_launching: value
            .r#disallowEnterPictureInPictureWhileLaunching,
        force_open_cross_profile_apps_animation: value.r#forceOpenCrossProfileAppsAnimation,
    }
}

pub fn activity_options_to_aidl(value: &CrossProfileActivityOptions) -> AidlActivityOptions {
    AidlActivityOptions {
        r#present: value.present,
        r#launchDisplayId: value.launch_display_id,
        r#launchTaskId: value.launch_task_id,
        r#avoidMoveToFront: value.avoid_move_to_front,
        r#disallowEnterPictureInPictureWhileLaunching: value
            .disallow_enter_picture_in_picture_while_launching,
        r#forceOpenCrossProfileAppsAnimation: value.force_open_cross_profile_apps_animation,
    }
}

pub fn start_activity_request_from_aidl(
    value: &AidlStartActivityRequest,
) -> Result<CrossProfileStartActivityRequest, String> {
    Ok(CrossProfileStartActivityRequest {
        caller_application_thread: value.r#callerApplicationThread.clone(),
        calling_package: value.r#callingPackage.clone(),
        calling_feature_id: value.r#callingFeatureId.clone(),
        component: component_from_aidl(&value.r#component),
        target_user_id: user_id_from_wire(value.r#userId)?,
        launch_main_activity: value.r#launchMainActivity,
        target_task: value.r#targetTask.clone(),
        options: activity_options_from_aidl(&value.r#options),
    })
}

pub fn start_activity_request_to_aidl(
    value: &CrossProfileStartActivityRequest,
) -> Result<AidlStartActivityRequest, String> {
    Ok(AidlStartActivityRequest {
        r#callerApplicationThread: value.caller_application_thread.clone(),
        r#callingPackage: value.calling_package.clone(),
        r#callingFeatureId: value.calling_feature_id.clone(),
        r#component: component_to_aidl(&value.component),
        r#userId: user_id_to_wire(value.target_user_id)?,
        r#launchMainActivity: value.launch_main_activity,
        r#targetTask: value.target_task.clone(),
        r#options: activity_options_to_aidl(&value.options),
    })
}

pub fn start_intent_request_from_aidl(
    value: &AidlStartIntentRequest,
) -> Result<CrossProfileStartIntentRequest, String> {
    Ok(CrossProfileStartIntentRequest {
        caller_application_thread: value.r#callerApplicationThread.clone(),
        calling_package: value.r#callingPackage.clone(),
        calling_feature_id: value.r#callingFeatureId.clone(),
        intent: intent_from_aidl(&value.r#intent)?,
        target_user_id: user_id_from_wire(value.r#userId)?,
        calling_activity: value.r#callingActivity.clone(),
        options: activity_options_from_aidl(&value.r#options),
    })
}

pub fn start_intent_request_to_aidl(
    value: &CrossProfileStartIntentRequest,
) -> Result<AidlStartIntentRequest, String> {
    Ok(AidlStartIntentRequest {
        r#callerApplicationThread: value.caller_application_thread.clone(),
        r#callingPackage: value.calling_package.clone(),
        r#callingFeatureId: value.calling_feature_id.clone(),
        r#intent: intent_to_aidl(&value.intent),
        r#userId: user_id_to_wire(value.target_user_id)?,
        r#callingActivity: value.calling_activity.clone(),
        r#options: activity_options_to_aidl(&value.options),
    })
}

fn extra_from_aidl(value: &AidlIntentExtra) -> Result<CrossProfileIntentExtra, String> {
    let key = value.r#key.clone();
    let decoded_value = match value.r#kind {
        EXTRA_NULL => CrossProfileIntentExtraValue::Null,
        EXTRA_STRING => CrossProfileIntentExtraValue::String(
            value
                .r#stringValue
                .clone()
                .ok_or_else(|| "cross-profile string extra is missing its value".to_owned())?,
        ),
        EXTRA_BOOLEAN => CrossProfileIntentExtraValue::Boolean(value.r#booleanValue),
        EXTRA_INTEGER => CrossProfileIntentExtraValue::Integer(value.r#intValue),
        EXTRA_LONG => CrossProfileIntentExtraValue::Long(value.r#longValue),
        EXTRA_DOUBLE => CrossProfileIntentExtraValue::Double(value.r#doubleValue),
        EXTRA_BYTE_ARRAY => CrossProfileIntentExtraValue::ByteArray(value.r#bytesValue.clone()),
        EXTRA_STRING_ARRAY => {
            CrossProfileIntentExtraValue::StringArray(value.r#stringArrayValue.clone())
        }
        EXTRA_BOOLEAN_ARRAY => {
            CrossProfileIntentExtraValue::BooleanArray(value.r#booleanArrayValue.clone())
        }
        EXTRA_INTEGER_ARRAY => {
            CrossProfileIntentExtraValue::IntegerArray(value.r#intArrayValue.clone())
        }
        EXTRA_LONG_ARRAY => CrossProfileIntentExtraValue::LongArray(value.r#longArrayValue.clone()),
        EXTRA_DOUBLE_ARRAY => {
            CrossProfileIntentExtraValue::DoubleArray(value.r#doubleArrayValue.clone())
        }
        kind => {
            return Err(format!(
                "unsupported cross-profile Intent extra kind {kind}"
            ))
        }
    };
    Ok(CrossProfileIntentExtra {
        key,
        value: decoded_value,
    })
}

fn extra_to_aidl(value: &CrossProfileIntentExtra) -> AidlIntentExtra {
    let mut result = AidlIntentExtra {
        r#key: value.key.clone(),
        r#kind: EXTRA_NULL,
        r#stringValue: None,
        r#booleanValue: false,
        r#intValue: 0,
        r#longValue: 0,
        r#doubleValue: 0.0,
        r#bytesValue: Vec::new(),
        r#stringArrayValue: Vec::new(),
        r#booleanArrayValue: Vec::new(),
        r#intArrayValue: Vec::new(),
        r#longArrayValue: Vec::new(),
        r#doubleArrayValue: Vec::new(),
    };
    match &value.value {
        CrossProfileIntentExtraValue::Null => {}
        CrossProfileIntentExtraValue::String(item) => {
            result.r#kind = EXTRA_STRING;
            result.r#stringValue = Some(item.clone());
        }
        CrossProfileIntentExtraValue::Boolean(item) => {
            result.r#kind = EXTRA_BOOLEAN;
            result.r#booleanValue = *item;
        }
        CrossProfileIntentExtraValue::Integer(item) => {
            result.r#kind = EXTRA_INTEGER;
            result.r#intValue = *item;
        }
        CrossProfileIntentExtraValue::Long(item) => {
            result.r#kind = EXTRA_LONG;
            result.r#longValue = *item;
        }
        CrossProfileIntentExtraValue::Double(item) => {
            result.r#kind = EXTRA_DOUBLE;
            result.r#doubleValue = *item;
        }
        CrossProfileIntentExtraValue::ByteArray(item) => {
            result.r#kind = EXTRA_BYTE_ARRAY;
            result.r#bytesValue = item.clone();
        }
        CrossProfileIntentExtraValue::StringArray(item) => {
            result.r#kind = EXTRA_STRING_ARRAY;
            result.r#stringArrayValue = item.clone();
        }
        CrossProfileIntentExtraValue::BooleanArray(item) => {
            result.r#kind = EXTRA_BOOLEAN_ARRAY;
            result.r#booleanArrayValue = item.clone();
        }
        CrossProfileIntentExtraValue::IntegerArray(item) => {
            result.r#kind = EXTRA_INTEGER_ARRAY;
            result.r#intArrayValue = item.clone();
        }
        CrossProfileIntentExtraValue::LongArray(item) => {
            result.r#kind = EXTRA_LONG_ARRAY;
            result.r#longArrayValue = item.clone();
        }
        CrossProfileIntentExtraValue::DoubleArray(item) => {
            result.r#kind = EXTRA_DOUBLE_ARRAY;
            result.r#doubleArrayValue = item.clone();
        }
    }
    result
}

pub fn user_id_from_wire(user_id: i32) -> Result<u32, String> {
    u32::try_from(user_id).map_err(|_| format!("negative Android user ID {user_id}"))
}

pub fn user_id_to_wire(user_id: u32) -> Result<i32, String> {
    i32::try_from(user_id).map_err(|_| format!("Android user ID {user_id} exceeds Binder int"))
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Validated parcel conversion for the ShortcutService Binder surface.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::{
    NativeCapabilityBinding::NativeCapabilityBinding as AidlCapabilityBinding,
    NativeComponent::NativeComponent as AidlComponent, NativeIcon::NativeIcon as AidlIcon,
    NativeIntent::NativeIntent as AidlIntent, NativePerson::NativePerson as AidlPerson,
    NativePinRequest::NativePinRequest as AidlPinRequest,
    NativeShareShortcut::NativeShareShortcut as AidlShareShortcut,
    NativeShortcutInfo::NativeShortcutInfo as AidlShortcutInfo,
    NativeShortcutMutation::NativeShortcutMutation as AidlShortcutMutation,
    NativeShortcutMutationResult::NativeShortcutMutationResult as AidlMutationResult,
    NativeShortcutQuery::NativeShortcutQuery as AidlShortcutQuery,
    NativeUsageLimit::NativeUsageLimit as AidlUsageLimit, NativeValue::NativeValue as AidlValue,
};
use crate::native_shortcut_state::*;
use std::collections::BTreeMap;

const VALUE_NULL: i32 = 0;
const VALUE_STRING: i32 = 1;
const VALUE_LONG: i32 = 2;
const VALUE_BOOLEAN: i32 = 3;
const VALUE_BYTES: i32 = 4;
const VALUE_STRING_ARRAY: i32 = 5;

const ICON_RESOURCE: i32 = 1;
const ICON_BITMAP: i32 = 2;
const ICON_ADAPTIVE_BITMAP: i32 = 3;
const ICON_URI: i32 = 4;
const ICON_ADAPTIVE_URI: i32 = 5;

pub const MUTATION_SET_DYNAMIC: i32 = 0;
pub const MUTATION_ADD_DYNAMIC: i32 = 1;
pub const MUTATION_UPDATE: i32 = 2;
pub const MUTATION_PUSH_DYNAMIC: i32 = 3;
pub const MUTATION_REMOVE_DYNAMIC: i32 = 4;
pub const MUTATION_REMOVE_ALL_DYNAMIC: i32 = 5;
pub const MUTATION_DISABLE: i32 = 6;
pub const MUTATION_ENABLE: i32 = 7;
pub const MUTATION_REMOVE_LONG_LIVED: i32 = 8;

pub const QUERY_PUBLISHER_DYNAMIC: i32 = 0;
pub const QUERY_PUBLISHER_MANIFEST: i32 = 1;
pub const QUERY_PUBLISHER_PINNED: i32 = 2;
pub const QUERY_PUBLISHER_CACHED: i32 = 3;
pub const QUERY_LAUNCHER: i32 = 4;

pub fn component_from_aidl(value: &AidlComponent) -> Result<ComponentName, String> {
    required(&value.r#packageName, "component package")?;
    required(&value.r#className, "component class")?;
    Ok(ComponentName {
        package_name: value.r#packageName.clone(),
        class_name: value.r#className.clone(),
    })
}

pub fn component_to_aidl(value: &ComponentName) -> AidlComponent {
    AidlComponent {
        r#packageName: value.package_name.clone(),
        r#className: value.class_name.clone(),
    }
}

pub fn intent_from_aidl(value: &AidlIntent) -> Result<IntentSpec, String> {
    Ok(IntentSpec {
        action: value.r#action.clone(),
        data_uri: value.r#dataUri.clone(),
        mime_type: value.r#mimeType.clone(),
        package_name: value.r#packageName.clone(),
        component: value
            .r#component
            .as_ref()
            .map(component_from_aidl)
            .transpose()?,
        categories: value.r#categories.iter().cloned().collect(),
        flags: value.r#flags as u32,
        extras: bundle_from_aidl(&value.r#extras)?,
    })
}

pub fn intent_to_aidl(value: &IntentSpec) -> AidlIntent {
    AidlIntent {
        r#action: value.action.clone(),
        r#dataUri: value.data_uri.clone(),
        r#mimeType: value.mime_type.clone(),
        r#packageName: value.package_name.clone(),
        r#component: value.component.as_ref().map(component_to_aidl),
        r#categories: value.categories.iter().map(|category| category.to_owned()).collect(),
        r#flags: value.flags as i32,
        r#extras: bundle_to_aidl(&value.extras),
    }
}

// The legacy scalar Binder projection is not ShortcutInfo.mIntents storage. Android
// platform builds retain canonical Intent API references in state; the same Frame
// allocating issuer performs the finite loan on both sides of this existing wire.
#[cfg(not(target_os = "android"))]
fn shortcut_intent_from_aidl(value: &AidlIntent) -> Result<ShortcutIntent, ShortcutError> {
    intent_from_aidl(value).map_err(Into::into)
}
#[cfg(not(target_os = "android"))]
fn shortcut_intent_to_aidl(value: &ShortcutIntent) -> Result<AidlIntent, ShortcutError> {
    Ok(intent_to_aidl(value))
}
#[cfg(target_os = "android")]
fn shortcut_intent_from_aidl(value: &AidlIntent) -> Result<ShortcutIntent, ShortcutError> {
    let value = intent_from_aidl(value)?;
    if !value.extras.is_empty() {
        return Err(ShortcutError::Dependency("NativeBoundary: legacy Shortcut Intent extras transport".into()));
    }
    let mut intent = crate::native_shortcut_service::original_intent_owner::Utf16Intent::default();
    intent.value.action = value.action.as_deref().map(|value| value.to_utf16_vec());
    intent.value.data_uri = value.data_uri.map(|value| std::sync::Arc::new(
        crate::native_shortcut_service::original_uri::Uri::parse(&value.to_utf16_vec())));
    intent.value.data.has_uri = intent.value.data_uri.is_some();
    intent.value.mime_type = value.mime_type.as_deref().map(|value| value.to_utf16_vec());
    intent.value.package_name = value.package_name.as_deref().map(|value| value.to_utf16_vec());
    intent.value.component = value.component.map(|value|
        crate::native_shortcut_service::original_intent::component_reference::ComponentReference::from_utf16_component(
            std::sync::Arc::new(crate::native_shortcut_service::original_intent::Utf16ComponentName::from_utf16(
                value.package_name.to_utf16_vec(), value.class_name.to_utf16_vec()))));
    for category in value.categories { intent.value.categories.add(category.to_utf16_vec()); }
    intent.value.flags = value.flags;
    Ok(unsafe { ShortcutIntent::from_owned_reference(crate::native_shortcut_service::original_intent_owner::reference(intent)) })
}
#[cfg(target_os = "android")]
fn shortcut_intent_to_aidl(value: &ShortcutIntent) -> Result<AidlIntent, ShortcutError> {
    let original = unsafe { crate::native_shortcut_service::original_intent_owner::original(value.as_reference()) }
        .map_err(ShortcutError::Original)?;
    let intent = original.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    if intent.extras.is_some() || intent.selector.is_some() || intent.source_bounds.is_some()
        || intent.original_intent.is_some() || intent.value.identifier.is_some()
        || intent.content_user_hint != -2 || intent.value.categories.is_present() && intent.value.categories.is_empty() {
        return Err(ShortcutError::Dependency("NativeBoundary: legacy Shortcut wire cannot represent these original Intent fields".into()));
    }
    fn scalar(value: &[u16]) -> Result<String, ShortcutError> {
        String::from_utf16(value).map_err(|_| ShortcutError::Dependency(
            "NativeBoundary: legacy Shortcut scalar wire cannot represent this UTF16 String".into()))
    }
    let component = intent.value.component.as_ref().map(|component| {
        Ok::<_, ShortcutError>(AidlComponent {
            r#packageName: scalar(&component.package_utf16().map_err(ShortcutError::Original)?)?,
            r#className: scalar(&component.class_utf16().map_err(ShortcutError::Original)?)?,
        })
    }).transpose()?;
    Ok(AidlIntent {
        r#action: intent.value.action.as_deref().map(scalar).transpose()?,
        r#dataUri: intent.value.data_uri.as_ref().map(|uri| scalar(&uri.spelling())).transpose()?,
        r#mimeType: intent.value.mime_type.as_deref().map(scalar).transpose()?,
        r#packageName: intent.value.package_name.as_deref().map(scalar).transpose()?,
        r#component,
        r#categories: intent.value.categories.iter().map(scalar).collect::<Result<_, _>>()?,
        r#flags: intent.value.flags as i32,
        r#extras: Vec::new(),
    })
}

fn bundle_from_aidl(values: &[AidlValue]) -> Result<Bundle, String> {
    if values.len() > 65_536 {
        return Err("bundle contains too many entries".into());
    }
    let mut result = BTreeMap::new();
    for item in values {
        required(&item.r#key, "bundle key")?;
        let value = match item.r#kind {
            VALUE_NULL => Value::Null,
            VALUE_STRING => Value::String(
                item.r#stringValue
                    .clone()
                    .ok_or_else(|| "string bundle value missing".to_owned())?,
            ),
            VALUE_LONG => Value::Long(item.r#longValue),
            VALUE_BOOLEAN => Value::Boolean(item.r#booleanValue),
            VALUE_BYTES => Value::Bytes(item.r#bytesValue.clone()),
            VALUE_STRING_ARRAY => Value::StringArray(item.r#stringArrayValue.clone()),
            unknown => return Err(format!("unknown bundle value kind {unknown}")),
        };
        if result.insert(item.r#key.clone(), value).is_some() {
            return Err(format!("duplicate bundle key {:?}", item.r#key));
        }
    }
    Ok(result)
}

fn bundle_to_aidl(bundle: &Bundle) -> Vec<AidlValue> {
    bundle
        .iter()
        .map(|(key, value)| {
            let mut output = AidlValue {
                r#key: key.clone(),
                r#kind: VALUE_NULL,
                r#stringValue: None,
                r#longValue: 0,
                r#booleanValue: false,
                r#bytesValue: Vec::new(),
                r#stringArrayValue: Vec::new(),
            };
            match value {
                Value::Null => {}
                Value::String(value) => {
                    output.r#kind = VALUE_STRING;
                    output.r#stringValue = Some(value.clone());
                }
                Value::Long(value) => {
                    output.r#kind = VALUE_LONG;
                    output.r#longValue = *value;
                }
                Value::Boolean(value) => {
                    output.r#kind = VALUE_BOOLEAN;
                    output.r#booleanValue = *value;
                }
                Value::Bytes(value) => {
                    output.r#kind = VALUE_BYTES;
                    output.r#bytesValue = value.clone();
                }
                Value::StringArray(value) => {
                    output.r#kind = VALUE_STRING_ARRAY;
                    output.r#stringArrayValue = value.clone();
                }
            }
            output
        })
        .collect()
}

fn icon_from_aidl(value: &AidlIcon) -> Result<IconSpec, String> {
    Ok(IconSpec {
        kind: match value.r#kind {
            ICON_RESOURCE => IconKind::Resource,
            ICON_BITMAP => IconKind::Bitmap,
            ICON_ADAPTIVE_BITMAP => IconKind::AdaptiveBitmap,
            ICON_URI => IconKind::Uri,
            ICON_ADAPTIVE_URI => IconKind::AdaptiveUri,
            unknown => return Err(format!("unknown shortcut icon kind {unknown}")),
        },
        resource_id: optional_unsigned(value.r#resourceId, "icon resourceId")?,
        resource_package: value.r#resourcePackage.clone(),
        uri: value.r#uri.clone(),
        encoded_data: value.r#encodedData.clone(),
        width: optional_unsigned(value.r#width, "icon width")?,
        height: optional_unsigned(value.r#height, "icon height")?,
    })
}

fn icon_to_aidl(value: &IconSpec) -> AidlIcon {
    AidlIcon {
        r#kind: match value.kind {
            IconKind::Resource => ICON_RESOURCE,
            IconKind::Bitmap => ICON_BITMAP,
            IconKind::AdaptiveBitmap => ICON_ADAPTIVE_BITMAP,
            IconKind::Uri => ICON_URI,
            IconKind::AdaptiveUri => ICON_ADAPTIVE_URI,
        },
        r#resourceId: value.resource_id as i32,
        r#resourcePackage: value.resource_package.clone(),
        r#uri: value.uri.clone(),
        r#encodedData: value.encoded_data.clone(),
        r#width: value.width as i32,
        r#height: value.height as i32,
        r#adaptive: matches!(value.kind, IconKind::AdaptiveBitmap | IconKind::AdaptiveUri),
    }
}

fn person_from_aidl(value: &AidlPerson) -> Person {
    Person {
        name: value.r#name.clone(),
        uri: value.r#uri.clone(),
        key: value.r#key.clone(),
        icon_png: value.r#iconPng.clone(),
        is_bot: value.r#bot,
        is_important: value.r#important,
    }
}

fn person_to_aidl(value: &Person) -> AidlPerson {
    AidlPerson {
        r#name: value.name.clone(),
        r#uri: value.uri.clone(),
        r#key: value.key.clone(),
        r#iconPng: value.icon_png.clone(),
        r#bot: value.is_bot,
        r#important: value.is_important,
    }
}

fn categories_from_aidl(values:&[String])->ShortcutCategories{
    #[cfg(target_os="android")]
    { values.iter().map(|value|value.to_utf16_vec()).collect() }
    #[cfg(not(target_os="android"))]
    { values.iter().cloned().collect() }
}
fn categories_to_aidl(values:&ShortcutCategories)->Result<Vec<String>,ShortcutError>{
    #[cfg(target_os="android")]
    { values.iter().map(|value|String::from_utf16(value).map_err(|_|ShortcutError::Dependency(
        "NativeBoundary: legacy Shortcut scalar wire cannot represent this UTF16 category".into()))).collect() }
    #[cfg(not(target_os="android"))]
    { Ok(values.iter().cloned().collect()) }
}

pub fn shortcut_from_aidl(value: &AidlShortcutInfo) -> Result<ShortcutInfo, ShortcutError> {
    required(&value.r#id, "shortcut id")?;
    required(&value.r#packageName, "shortcut package")?;
    Ok(ShortcutInfo::new(ShortcutFields {
        user_id: unsigned(value.r#userId, "userId")?,
        id: value.r#id.clone(),
        package_name: value.r#packageName.clone(),
        activity: value
            .r#activity
            .as_ref()
            .map(component_from_aidl)
            .transpose()?,
        short_label: value.r#shortLabel.clone(),
        long_label: value.r#longLabel.clone(),
        disabled_message: value.r#disabledMessage.clone(),
        short_label_resource_id: optional_unsigned(
            value.r#shortLabelResourceId,
            "short label resource",
        )?,
        long_label_resource_id: optional_unsigned(
            value.r#longLabelResourceId,
            "long label resource",
        )?,
        disabled_message_resource_id: optional_unsigned(
            value.r#disabledMessageResourceId,
            "disabled message resource",
        )?,
        short_label_resource_name: value.r#shortLabelResourceName.clone(),
        long_label_resource_name: value.r#longLabelResourceName.clone(),
        disabled_message_resource_name: value.r#disabledMessageResourceName.clone(),
        categories: categories_from_aidl(&value.r#categories),
        intents: value
            .r#intents
            .iter()
            .map(shortcut_intent_from_aidl)
            .collect::<Result<_, _>>()?,
        rank: optional_unsigned(value.r#rank, "rank")?,
        extras: bundle_from_aidl(&value.r#extras)?,
        last_changed_timestamp: value.r#lastChangedTimestamp,
        flags: value.r#flags as u32,
        icon: value.r#icon.as_ref().map(icon_from_aidl).transpose()?,
        icon_resource_id: value.r#iconResourceId as u32,
        bitmap_path: value.r#bitmapPath.clone(),
        icon_resource_name: value.r#iconResourceName.clone(),
        icon_uri: value.r#iconUri.clone(),
        locus_id: value.r#locusId.clone(),
        starting_theme_resource_name: value.r#startingThemeResourceName.clone(),
        persons: value.r#persons.iter().map(person_from_aidl).collect(),
        capability_bindings: value
            .r#capabilityBindings
            .iter()
            .map(|binding| CapabilityBinding {
                capability: binding.r#capability.clone(),
                parameter: binding.r#parameter.clone(),
                values: binding.r#values.clone(),
            })
            .collect(),
        disabled_reason: value.r#disabledReason,
        excluded_surfaces: value.r#excludedSurfaces as u32,
        implicit_rank: 0,
        rank_changed: false,
    }))
}

pub fn shortcut_to_aidl(value: &ShortcutInfo) -> Result<AidlShortcutInfo, ShortcutError> {
    // Parcelable transport reads this explicit value snapshot at the boundary;
    // it is not a second authoritative ShortcutInfo object.
    let value={value.fields().clone()};
    Ok(AidlShortcutInfo {
        r#userId: value.user_id as i32,
        r#id: value.id.clone(),
        r#packageName: value.package_name.clone(),
        r#activity: value.activity.as_ref().map(component_to_aidl),
        r#shortLabel: value.short_label.clone(),
        r#longLabel: value.long_label.clone(),
        r#disabledMessage: value.disabled_message.clone(),
        r#shortLabelResourceId: value.short_label_resource_id as i32,
        r#longLabelResourceId: value.long_label_resource_id as i32,
        r#disabledMessageResourceId: value.disabled_message_resource_id as i32,
        r#shortLabelResourceName: value.short_label_resource_name.clone(),
        r#longLabelResourceName: value.long_label_resource_name.clone(),
        r#disabledMessageResourceName: value.disabled_message_resource_name.clone(),
        r#categories: categories_to_aidl(&value.categories)?,
        r#intents: value.intents.iter().map(shortcut_intent_to_aidl).collect::<Result<_, _>>()?,
        r#rank: value.rank as i32,
        r#extras: bundle_to_aidl(&value.extras),
        r#lastChangedTimestamp: value.last_changed_timestamp,
        r#flags: value.flags as i32,
        r#icon: value.icon.as_ref().map(icon_to_aidl),
        r#iconResourceId: value.icon_resource_id as i32,
        r#bitmapPath: value.bitmap_path.clone(),
        r#iconResourceName: value.icon_resource_name.clone(),
        r#iconUri: value.icon_uri.clone(),
        r#locusId: value.locus_id.clone(),
        r#startingThemeResourceName: value.starting_theme_resource_name.clone(),
        r#persons: value.persons.iter().map(person_to_aidl).collect(),
        r#capabilityBindings: value
            .capability_bindings
            .iter()
            .map(|binding| AidlCapabilityBinding {
                r#capability: binding.capability.clone(),
                r#parameter: binding.parameter.clone(),
                r#values: binding.values.clone(),
            })
            .collect(),
        r#disabledReason: value.disabled_reason,
        r#excludedSurfaces: value.excluded_surfaces as i32,
    })
}

pub fn mutation_from_aidl(value: &AidlShortcutMutation) -> Result<PublisherMutation, ShortcutError> {
    Ok(PublisherMutation {
        kind: match value.r#kind {
            MUTATION_SET_DYNAMIC => PublisherMutationKind::SetDynamic,
            MUTATION_ADD_DYNAMIC => PublisherMutationKind::AddDynamic,
            MUTATION_UPDATE => PublisherMutationKind::Update,
            MUTATION_PUSH_DYNAMIC => PublisherMutationKind::PushDynamic,
            MUTATION_REMOVE_DYNAMIC => PublisherMutationKind::RemoveDynamic,
            MUTATION_REMOVE_ALL_DYNAMIC => PublisherMutationKind::RemoveAllDynamic,
            MUTATION_DISABLE => PublisherMutationKind::Disable,
            MUTATION_ENABLE => PublisherMutationKind::Enable,
            MUTATION_REMOVE_LONG_LIVED => PublisherMutationKind::RemoveLongLived,
            unknown => return Err(format!("unknown shortcut mutation kind {unknown}").into()),
        },
        user_id: unsigned(value.r#userId, "userId")?,
        package_name: value.r#packageName.clone(),
        shortcuts: value
            .r#shortcuts
            .iter()
            .map(shortcut_from_aidl)
            .collect::<Result<_, _>>()?,
        shortcut_ids: value.r#shortcutIds.clone(),
        disabled_message: value.r#disabledMessage.clone(),
        disabled_message_resource_id: optional_unsigned(
            value.r#disabledMessageResourceId,
            "disabledMessageResourceId",
        )?,
        for_pin_request: value.r#forPinRequest,
    })
}

pub fn mutation_to_aidl(
    value: &PublisherMutation,
    kind: i32,
) -> Result<AidlShortcutMutation, ShortcutError> {
    Ok(AidlShortcutMutation {
        kind,
        r#userId: signed(value.user_id, "userId")?,
        r#packageName: value.package_name.clone(),
        r#callingFeatureId: None,
        r#shortcuts: value.shortcuts.iter().map(shortcut_to_aidl).collect::<Result<_, _>>()?,
        r#shortcutIds: value.shortcut_ids.clone(),
        r#disabledMessage: value.disabled_message.clone(),
        r#disabledMessageResourceId: signed(value.disabled_message_resource_id, "resourceId")?,
        r#forPinRequest: value.for_pin_request,
    })
}

pub fn mutation_result_to_aidl(value: &MutationResult) -> Result<AidlMutationResult, ShortcutError> {
    Ok(AidlMutationResult {
        r#success: value.success,
        r#changed: value.changed,
        r#remainingCalls: value.remaining_calls as i32,
        r#resetTimeMillis: value.reset_time_millis,
        r#shortcuts: value.shortcuts.iter().map(shortcut_to_aidl).collect::<Result<_, _>>()?,
    })
}

pub fn mutation_result_from_aidl(value: &AidlMutationResult) -> Result<MutationResult, ShortcutError> {
    Ok(MutationResult {
        success: value.r#success,
        changed: value.r#changed,
        remaining_calls: optional_unsigned(value.r#remainingCalls, "remainingCalls")?,
        reset_time_millis: value.r#resetTimeMillis,
        shortcuts: value
            .r#shortcuts
            .iter()
            .map(shortcut_from_aidl)
            .collect::<Result<_, _>>()?,
    })
}

pub fn query_from_aidl(value: &AidlShortcutQuery) -> Result<ShortcutQuery, String> {
    let mut flags = value.r#queryFlags as u32;
    flags |= match value.r#kind {
        QUERY_PUBLISHER_DYNAMIC => MATCH_DYNAMIC,
        QUERY_PUBLISHER_MANIFEST => MATCH_MANIFEST,
        QUERY_PUBLISHER_PINNED => MATCH_PINNED,
        QUERY_PUBLISHER_CACHED => MATCH_CACHED,
        QUERY_LAUNCHER => 0,
        unknown => return Err(format!("unknown shortcut query kind {unknown}")),
    };
    Ok(ShortcutQuery {
        user_id: unsigned(value.r#userId, "userId")?,
        launcher_user_id: unsigned(value.r#launcherUserId, "launcherUserId")?,
        package_name: value.r#packageName.clone(),
        shortcut_ids: value.r#shortcutIds.iter().cloned().collect(),
        locus_ids: value.r#locusIds.iter().cloned().collect(),
        activity: value
            .r#activity
            .as_ref()
            .map(component_from_aidl)
            .transpose()?,
        changed_since: value.r#changedSince,
        query_flags: flags,
        clone_flags: value.r#cloneFlags as u32,
        calling_package: value.r#callingPackage.clone(),
    })
}

pub fn query_to_aidl(value: &ShortcutQuery, kind: i32) -> Result<AidlShortcutQuery, String> {
    Ok(AidlShortcutQuery {
        kind,
        r#userId: signed(value.user_id, "userId")?,
        r#launcherUserId: signed(value.launcher_user_id, "launcherUserId")?,
        r#packageName: value.package_name.clone(),
        r#shortcutIds: value.shortcut_ids.iter().cloned().collect(),
        r#locusIds: value.locus_ids.iter().cloned().collect(),
        r#activity: value.activity.as_ref().map(component_to_aidl),
        r#changedSince: value.changed_since,
        r#queryFlags: value.query_flags as i32,
        r#cloneFlags: value.clone_flags as i32,
        r#callingPackage: value.calling_package.clone(),
        r#callingFeatureId: None,
    })
}

pub fn usage_to_aidl(value: &UsageLimit) -> AidlUsageLimit {
    AidlUsageLimit {
        r#maxShortcutCountPerActivity: value.max_shortcuts_per_activity as i32,
        r#maxShortcutCountPerApp: value.max_shortcuts_per_app as i32,
        r#maxUpdatesPerInterval: value.max_updates_per_interval as i32,
        r#remainingCallCount: value.remaining_call_count as i32,
        r#rateLimitResetTimeMillis: value.reset_time_millis,
        r#iconMaxWidth: value.icon_max_width as i32,
        r#iconMaxHeight: value.icon_max_height as i32,
    }
}

pub fn pin_from_aidl(value: &AidlPinRequest) -> Result<PinRequest, ShortcutError> {
    Ok(PinRequest {
        request_type: value.r#requestType,
        user_id: unsigned(value.r#userId, "userId")?,
        package_name: value.r#packageName.clone(),
        shortcut: value
            .r#shortcut
            .as_ref()
            .map(shortcut_from_aidl)
            .transpose()?,
        app_widget_provider_info: value.r#appWidgetProviderInfo.clone(),
        app_widget_extras: value.r#appWidgetExtras.clone(),
    })
}

pub fn pin_to_aidl(value: &PinRequest) -> Result<AidlPinRequest, ShortcutError> {
    Ok(AidlPinRequest {
        r#requestType: value.request_type,
        r#userId: signed(value.user_id, "userId")?,
        r#packageName: value.package_name.clone(),
        r#shortcut: value.shortcut.as_ref().map(shortcut_to_aidl).transpose()?,
        r#appWidgetProviderInfo: value.app_widget_provider_info.clone(),
        r#appWidgetExtras: value.app_widget_extras.clone(),
    })
}

pub fn share_to_aidl(value: &ShareShortcut) -> Result<AidlShareShortcut, ShortcutError> {
    Ok(AidlShareShortcut {
        r#shortcut: shortcut_to_aidl(&value.shortcut)?,
        r#targetComponent: component_to_aidl(&value.target_component),
    })
}

pub fn unsigned(value: i32, name: &str) -> Result<u32, String> {
    u32::try_from(value).map_err(|_| format!("{name} must be non-negative"))
}

pub fn optional_unsigned(value: i32, name: &str) -> Result<u32, String> {
    unsigned(value, name)
}

pub fn signed(value: u32, name: &str) -> Result<i32, String> {
    i32::try_from(value).map_err(|_| format!("{name} does not fit signed Binder integer"))
}

fn required(value: &str, name: &str) -> Result<(), String> {
    if value.is_empty() {
        Err(format!("{name} must not be empty"))
    } else {
        Ok(())
    }
}

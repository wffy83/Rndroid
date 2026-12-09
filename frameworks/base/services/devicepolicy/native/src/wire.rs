// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Typed AIDL parcel conversion for the owner-specific DevicePolicy surface.
//!
//! Application restrictions are recursive Bundles, while AIDL parcelables cannot recursively
//! name themselves.  The DevicePolicy Binder therefore transports a validated pre-order tree;
//! this format is never shared outside the DevicePolicy owner.

#[cfg(target_os = "android")]
use native_framework::native_intent;

use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyBundle::NativeDevicePolicyBundle as AidlBundle;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyBundleNode::NativeDevicePolicyBundleNode as AidlBundleNode;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyAdminProperties::NativeDevicePolicyAdminProperties as AidlAdminProperties;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyComponent::NativeDevicePolicyComponent as AidlComponent;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyEngineRequest::NativeDevicePolicyEngineRequest as AidlEngineRequest;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyLifecycle::NativeDevicePolicyLifecycle as AidlLifecycle;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyOptionalString::NativeDevicePolicyOptionalString as AidlOptionalString;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyOwner::NativeDevicePolicyOwner as AidlOwner;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyOwnerProperties::NativeDevicePolicyOwnerProperties as AidlOwnerProperties;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyPersistableBundle::NativeDevicePolicyPersistableBundle as AidlPersistableBundle;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyPersistableBundleNode::NativeDevicePolicyPersistableBundleNode as AidlPersistableBundleNode;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyProperty::NativeDevicePolicyProperty as AidlProperty;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyPropertyValue::NativeDevicePolicyPropertyValue as AidlPropertyValue;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyTrustAgent::NativeDevicePolicyTrustAgent as AidlTrustAgent;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyUpdate::NativeDevicePolicyUpdate as AidlUpdate;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyUserProperties::NativeDevicePolicyUserProperties as AidlUserProperties;
use crate::native_device_policy_state::{
    DevicePolicyAdminPropertyRequest, DevicePolicyBundle, DevicePolicyEngineRequest,
    DevicePolicyLifecycle, DevicePolicyOwner, DevicePolicyProperty, DevicePolicyPropertyValue,
    DevicePolicyOwnerPropertyRequest, DevicePolicyPersistableBundle,
    DevicePolicyPersistableValue, DevicePolicyTrustAgent, DevicePolicyUpdate,
    DevicePolicyUserPropertyRequest, DevicePolicyValue,
};
use native_intent::ComponentName;
use std::collections::BTreeMap;

const BOOLEAN: i32 = 1;
const INTEGER: i32 = 2;
const STRING: i32 = 3;
const STRING_ARRAY: i32 = 4;
const BUNDLE: i32 = 5;
const BUNDLE_ARRAY: i32 = 6;

const PERSISTABLE_NULL: i32 = 0;
const PERSISTABLE_BOOLEAN: i32 = 1;
const PERSISTABLE_INTEGER: i32 = 2;
const PERSISTABLE_LONG: i32 = 3;
const PERSISTABLE_DOUBLE: i32 = 4;
const PERSISTABLE_STRING: i32 = 5;
const PERSISTABLE_BOOLEAN_ARRAY: i32 = 6;
const PERSISTABLE_INTEGER_ARRAY: i32 = 7;
const PERSISTABLE_LONG_ARRAY: i32 = 8;
const PERSISTABLE_DOUBLE_ARRAY: i32 = 9;
const PERSISTABLE_STRING_ARRAY: i32 = 10;
const PERSISTABLE_BUNDLE: i32 = 11;

const PROPERTY_BOOLEAN: i32 = 1;
const PROPERTY_INTEGER: i32 = 2;
const PROPERTY_LONG: i32 = 3;
const PROPERTY_STRING: i32 = 4;
const PROPERTY_STRINGS: i32 = 5;
const PROPERTY_BUNDLE: i32 = 6;
const PROPERTY_BUNDLES: i32 = 7;
const PROPERTY_COMPONENT: i32 = 8;
const PROPERTY_PERSISTABLE_BUNDLE: i32 = 9;
const PROPERTY_TRUST_AGENTS: i32 = 10;

pub fn component_to_aidl(component: &ComponentName) -> AidlComponent {
    AidlComponent {
        r#packageName: component.package_name().to_owned(),
        r#className: component.class_name().to_owned(),
    }
}

pub fn component_from_aidl(component: &AidlComponent) -> Result<ComponentName, String> {
    if component.r#packageName.is_empty() || component.r#className.is_empty() {
        return Err("DevicePolicy component package and class must be non-empty".to_owned());
    }
    Ok(ComponentName::new(
        component.r#packageName.clone(),
        component.r#className.clone(),
    ))
}

pub fn owner_to_aidl(owner: &DevicePolicyOwner) -> AidlOwner {
    AidlOwner {
        r#admin: component_to_aidl(&owner.admin),
        r#userId: owner.user_id,
        r#name: owner.name.clone(),
        r#remoteBugreportUri: owner.remote_bugreport_uri.clone(),
        r#remoteBugreportHash: owner.remote_bugreport_hash.clone(),
        r#organizationOwned: owner.organization_owned,
        r#deviceOwnerType: owner.device_owner_type,
    }
}

pub fn owner_from_aidl(owner: &AidlOwner) -> Result<DevicePolicyOwner, String> {
    Ok(DevicePolicyOwner {
        admin: component_from_aidl(&owner.r#admin)?,
        user_id: owner.r#userId,
        name: owner.r#name.clone(),
        remote_bugreport_uri: owner.r#remoteBugreportUri.clone(),
        remote_bugreport_hash: owner.r#remoteBugreportHash.clone(),
        organization_owned: owner.r#organizationOwned,
        device_owner_type: owner.r#deviceOwnerType,
    })
}

pub fn property_to_aidl(property: &DevicePolicyProperty) -> Result<AidlProperty, String> {
    Ok(AidlProperty {
        r#name: property.name.clone(),
        r#value: property
            .value
            .as_ref()
            .map(property_value_to_aidl)
            .transpose()?,
    })
}

pub fn property_from_aidl(property: &AidlProperty) -> Result<DevicePolicyProperty, String> {
    if property.r#name.is_empty() {
        return Err("DevicePolicy property name must be non-empty".to_owned());
    }
    Ok(DevicePolicyProperty {
        name: property.r#name.clone(),
        value: property
            .r#value
            .as_ref()
            .map(property_value_from_aidl)
            .transpose()?,
    })
}

pub fn properties_to_aidl(
    properties: &[DevicePolicyProperty],
) -> Result<Vec<AidlProperty>, String> {
    properties.iter().map(property_to_aidl).collect()
}

pub fn properties_from_aidl(
    properties: &[AidlProperty],
) -> Result<Vec<DevicePolicyProperty>, String> {
    properties.iter().map(property_from_aidl).collect()
}

pub fn property_value_to_aidl(
    value: &DevicePolicyPropertyValue,
) -> Result<AidlPropertyValue, String> {
    let mut parcel = AidlPropertyValue::default();
    match value {
        DevicePolicyPropertyValue::Boolean(value) => {
            parcel.r#kind = PROPERTY_BOOLEAN;
            parcel.r#booleanValue = *value;
        }
        DevicePolicyPropertyValue::Integer(value) => {
            parcel.r#kind = PROPERTY_INTEGER;
            parcel.r#integerValue = *value;
        }
        DevicePolicyPropertyValue::Long(value) => {
            parcel.r#kind = PROPERTY_LONG;
            parcel.r#longValue = *value;
        }
        DevicePolicyPropertyValue::String(value) => {
            parcel.r#kind = PROPERTY_STRING;
            parcel.r#stringValue = value.clone();
        }
        DevicePolicyPropertyValue::Strings(values) => {
            parcel.r#kind = PROPERTY_STRINGS;
            parcel.r#stringValues = values.as_ref().map(|values| {
                values
                    .iter()
                    .cloned()
                    .map(Some)
                    .collect::<Vec<Option<String>>>()
            });
        }
        DevicePolicyPropertyValue::Component(value) => {
            parcel.r#kind = PROPERTY_COMPONENT;
            parcel.r#componentValue = Some(component_to_aidl(value));
        }
        DevicePolicyPropertyValue::Bundle(value) => {
            parcel.r#kind = PROPERTY_BUNDLE;
            parcel.r#bundleValue = Some(bundle_to_aidl(value)?);
        }
        DevicePolicyPropertyValue::Bundles(values) => {
            parcel.r#kind = PROPERTY_BUNDLES;
            parcel.r#bundleValues = Some(
                values
                    .iter()
                    .map(|value| bundle_to_aidl(value).map(Some))
                    .collect::<Result<Vec<_>, _>>()?,
            );
        }
        DevicePolicyPropertyValue::PersistableBundle(value) => {
            parcel.r#kind = PROPERTY_PERSISTABLE_BUNDLE;
            parcel.r#persistableBundleValue = Some(persistable_bundle_to_aidl(value)?);
        }
        DevicePolicyPropertyValue::TrustAgents(values) => {
            parcel.r#kind = PROPERTY_TRUST_AGENTS;
            parcel.r#trustAgentValues = Some(
                values
                    .iter()
                    .map(|value| trust_agent_to_aidl(value).map(Some))
                    .collect::<Result<Vec<_>, _>>()?,
            );
        }
    }
    Ok(parcel)
}

pub fn property_value_from_aidl(
    value: &AidlPropertyValue,
) -> Result<DevicePolicyPropertyValue, String> {
    match value.r#kind {
        PROPERTY_BOOLEAN => Ok(DevicePolicyPropertyValue::Boolean(value.r#booleanValue)),
        PROPERTY_INTEGER => Ok(DevicePolicyPropertyValue::Integer(value.r#integerValue)),
        PROPERTY_LONG => Ok(DevicePolicyPropertyValue::Long(value.r#longValue)),
        PROPERTY_STRING => Ok(DevicePolicyPropertyValue::String(
            value.r#stringValue.clone(),
        )),
        PROPERTY_STRINGS => Ok(DevicePolicyPropertyValue::Strings(
            value
                .r#stringValues
                .as_ref()
                .map(|values| {
                    values
                        .iter()
                        .map(|value| {
                            value.clone().ok_or_else(|| {
                                "DevicePolicy property String list contains a null item".to_owned()
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()
                })
                .transpose()?,
        )),
        PROPERTY_COMPONENT => Ok(DevicePolicyPropertyValue::Component(component_from_aidl(
            value.r#componentValue.as_ref().ok_or_else(|| {
                "DevicePolicy component property lacks its ComponentName parcel".to_owned()
            })?,
        )?)),
        PROPERTY_BUNDLE => Ok(DevicePolicyPropertyValue::Bundle(bundle_from_aidl(
            value
                .r#bundleValue
                .as_ref()
                .ok_or_else(|| "DevicePolicy bundle property lacks its Bundle parcel".to_owned())?,
        )?)),
        PROPERTY_BUNDLES => Ok(DevicePolicyPropertyValue::Bundles(
            value
                .r#bundleValues
                .as_ref()
                .ok_or_else(|| "DevicePolicy bundle-list property lacks its parcels".to_owned())?
                .iter()
                .map(|value| {
                    bundle_from_aidl(value.as_ref().ok_or_else(|| {
                        "DevicePolicy bundle-list property contains a null Bundle parcel".to_owned()
                    })?)
                })
                .collect::<Result<Vec<_>, _>>()?,
        )),
        PROPERTY_PERSISTABLE_BUNDLE => Ok(DevicePolicyPropertyValue::PersistableBundle(
            persistable_bundle_from_aidl(value.r#persistableBundleValue.as_ref().ok_or_else(
                || "DevicePolicy persistable Bundle property lacks its parcel".to_owned(),
            )?)?,
        )),
        PROPERTY_TRUST_AGENTS => Ok(DevicePolicyPropertyValue::TrustAgents(
            value
                .r#trustAgentValues
                .as_ref()
                .ok_or_else(|| "DevicePolicy trust-agent property lacks its parcels".to_owned())?
                .iter()
                .map(|value| {
                    trust_agent_from_aidl(value.as_ref().ok_or_else(|| {
                        "DevicePolicy trust-agent property contains a null parcel".to_owned()
                    })?)
                })
                .collect::<Result<Vec<_>, _>>()?,
        )),
        kind => Err(format!("unknown DevicePolicy property value kind {kind}")),
    }
}

#[allow(dead_code)] // The Binder service compiles this shared wire module but only the client consumes it.
pub fn admin_properties_to_aidl(
    request: &DevicePolicyAdminPropertyRequest,
) -> Result<AidlAdminProperties, String> {
    Ok(AidlAdminProperties {
        r#admin: component_to_aidl(&request.admin),
        r#adminUserId: request.admin_user_id,
        r#parent: request.parent,
        r#properties: properties_to_aidl(&request.properties)?,
    })
}

#[allow(dead_code)] // The Framework client compiles this shared wire module but only the server consumes it.
pub fn admin_properties_from_aidl(
    request: &AidlAdminProperties,
) -> Result<DevicePolicyAdminPropertyRequest, String> {
    Ok(DevicePolicyAdminPropertyRequest {
        admin: component_from_aidl(&request.r#admin)?,
        admin_user_id: request.r#adminUserId,
        parent: request.r#parent,
        properties: properties_from_aidl(&request.r#properties)?,
    })
}

#[allow(dead_code)] // The Binder service compiles this shared wire module but only the client consumes it.
pub fn user_properties_to_aidl(
    request: &DevicePolicyUserPropertyRequest,
) -> Result<AidlUserProperties, String> {
    Ok(AidlUserProperties {
        r#admin: component_to_aidl(&request.admin),
        r#adminUserId: request.admin_user_id,
        r#targetUserId: request.target_user_id,
        r#properties: properties_to_aidl(&request.properties)?,
    })
}

#[allow(dead_code)] // The Framework client compiles this shared wire module but only the server consumes it.
pub fn user_properties_from_aidl(
    request: &AidlUserProperties,
) -> Result<DevicePolicyUserPropertyRequest, String> {
    Ok(DevicePolicyUserPropertyRequest {
        admin: component_from_aidl(&request.r#admin)?,
        admin_user_id: request.r#adminUserId,
        target_user_id: request.r#targetUserId,
        properties: properties_from_aidl(&request.r#properties)?,
    })
}

#[allow(dead_code)] // The Binder service compiles this shared wire module but only the client consumes it.
pub fn owner_properties_to_aidl(
    request: &DevicePolicyOwnerPropertyRequest,
) -> Result<AidlOwnerProperties, String> {
    Ok(AidlOwnerProperties {
        r#admin: component_to_aidl(&request.admin),
        r#ownerUserId: request.owner_user_id,
        r#properties: properties_to_aidl(&request.properties)?,
    })
}

#[allow(dead_code)] // The Framework client compiles this shared wire module but only the server consumes it.
pub fn owner_properties_from_aidl(
    request: &AidlOwnerProperties,
) -> Result<DevicePolicyOwnerPropertyRequest, String> {
    Ok(DevicePolicyOwnerPropertyRequest {
        admin: component_from_aidl(&request.r#admin)?,
        owner_user_id: request.r#ownerUserId,
        properties: properties_from_aidl(&request.r#properties)?,
    })
}

#[allow(dead_code)] // The Binder service compiles this shared wire module but only the client consumes it.
pub fn engine_request_to_aidl(
    request: &DevicePolicyEngineRequest,
) -> Result<AidlEngineRequest, String> {
    Ok(AidlEngineRequest {
        r#admin: component_to_aidl(&request.admin),
        r#adminUserId: request.admin_user_id,
        r#targetUserId: request.target_user_id,
        r#global: request.global,
        r#identifier: request.identifier.clone(),
        r#keyArgument: request.key_argument.clone(),
        r#value: request
            .value
            .as_ref()
            .map(property_value_to_aidl)
            .transpose()?,
    })
}

#[allow(dead_code)] // The Framework client compiles this shared wire module but only the server consumes it.
pub fn engine_request_from_aidl(
    request: &AidlEngineRequest,
) -> Result<DevicePolicyEngineRequest, String> {
    if request.r#identifier.is_empty() {
        return Err("DevicePolicyEngine identifier must be non-empty".to_owned());
    }
    Ok(DevicePolicyEngineRequest {
        admin: component_from_aidl(&request.r#admin)?,
        admin_user_id: request.r#adminUserId,
        target_user_id: request.r#targetUserId,
        global: request.r#global,
        identifier: request.r#identifier.clone(),
        key_argument: request.r#keyArgument.clone(),
        value: request
            .r#value
            .as_ref()
            .map(property_value_from_aidl)
            .transpose()?,
    })
}

#[allow(dead_code)] // The Framework client compiles this shared wire module but only the server consumes it.
pub fn lifecycle_from_aidl(lifecycle: &AidlLifecycle) -> Result<DevicePolicyLifecycle, String> {
    Ok(DevicePolicyLifecycle {
        kind: lifecycle.r#kind,
        user_id: lifecycle.r#userId,
        package_name: lifecycle.r#packageName.clone(),
        admin: lifecycle
            .r#admin
            .as_ref()
            .map(component_from_aidl)
            .transpose()?,
        role_name: lifecycle.r#roleName.clone(),
    })
}

#[allow(dead_code)] // The Framework client compiles this shared wire module but only the server consumes it.
pub fn update_to_aidl(update: &DevicePolicyUpdate) -> AidlUpdate {
    AidlUpdate {
        r#kind: update.kind,
        r#result: update.result,
        r#userId: update.user_id,
        r#targetUserId: update.target_user_id,
        r#global: update.global,
        r#policyKey: update.policy_key.clone(),
        r#adminPackageName: update.admin_package_name.clone(),
        r#admin: update.admin.as_ref().map(component_to_aidl),
    }
}

pub fn bundle_to_aidl(bundle: &DevicePolicyBundle) -> Result<AidlBundle, String> {
    let mut nodes = Vec::new();
    append_bundle(&mut nodes, -1, bundle)?;
    Ok(AidlBundle { nodes })
}

pub fn bundle_from_aidl(bundle: &AidlBundle) -> Result<DevicePolicyBundle, String> {
    let parents = bundle
        .r#nodes
        .iter()
        .map(|node| node.r#parentIndex)
        .collect::<Vec<_>>();
    let (roots, children) = validated_preorder_tree(&parents)?;
    bundle_from_indexes(&bundle.r#nodes, &children, &roots)
}

/// Converts the owner-local `PersistableBundle` parcel tree.  This is intentionally a different
/// codec from application restrictions: `PersistableBundle` admits numeric arrays and nested
/// maps, while application restrictions use Android's six-value Bundle contract.
pub fn persistable_bundle_to_aidl(
    bundle: &DevicePolicyPersistableBundle,
) -> Result<AidlPersistableBundle, String> {
    let mut nodes = Vec::new();
    append_persistable_bundle(&mut nodes, -1, bundle)?;
    Ok(AidlPersistableBundle { nodes })
}

pub fn persistable_bundle_from_aidl(
    bundle: &AidlPersistableBundle,
) -> Result<DevicePolicyPersistableBundle, String> {
    let parents = bundle
        .r#nodes
        .iter()
        .map(|node| node.r#parentIndex)
        .collect::<Vec<_>>();
    let (roots, children) = validated_preorder_tree(&parents)?;
    persistable_bundle_from_indexes(&bundle.r#nodes, &children, &roots)
}

fn append_persistable_bundle(
    nodes: &mut Vec<AidlPersistableBundleNode>,
    parent_index: i32,
    bundle: &DevicePolicyPersistableBundle,
) -> Result<(), String> {
    for (key, value) in bundle {
        if key.is_empty() {
            return Err("DevicePolicy PersistableBundle contains an empty key".to_owned());
        }
        append_persistable_value(nodes, parent_index, key, value)?;
    }
    Ok(())
}

fn append_persistable_value(
    nodes: &mut Vec<AidlPersistableBundleNode>,
    parent_index: i32,
    key: &str,
    value: &DevicePolicyPersistableValue,
) -> Result<(), String> {
    let index = next_index(nodes.len())?;
    let kind = match value {
        DevicePolicyPersistableValue::Null => PERSISTABLE_NULL,
        DevicePolicyPersistableValue::Boolean(_) => PERSISTABLE_BOOLEAN,
        DevicePolicyPersistableValue::Integer(_) => PERSISTABLE_INTEGER,
        DevicePolicyPersistableValue::Long(_) => PERSISTABLE_LONG,
        DevicePolicyPersistableValue::Double(_) => PERSISTABLE_DOUBLE,
        DevicePolicyPersistableValue::String(_) => PERSISTABLE_STRING,
        DevicePolicyPersistableValue::BooleanArray(_) => PERSISTABLE_BOOLEAN_ARRAY,
        DevicePolicyPersistableValue::IntegerArray(_) => PERSISTABLE_INTEGER_ARRAY,
        DevicePolicyPersistableValue::LongArray(_) => PERSISTABLE_LONG_ARRAY,
        DevicePolicyPersistableValue::DoubleArray(_) => PERSISTABLE_DOUBLE_ARRAY,
        DevicePolicyPersistableValue::StringArray(_) => PERSISTABLE_STRING_ARRAY,
        DevicePolicyPersistableValue::PersistableBundle(_) => PERSISTABLE_BUNDLE,
    };
    let mut node = AidlPersistableBundleNode {
        r#key: Some(key.to_owned()),
        r#parentIndex: parent_index,
        kind,
        r#booleanValue: false,
        r#integerValue: 0,
        r#longValue: 0,
        r#doubleValue: 0.0,
        r#stringValue: None,
        r#booleanArrayValue: None,
        r#integerArrayValue: None,
        r#longArrayValue: None,
        r#doubleArrayValue: None,
        r#stringArrayValue: None,
    };
    match value {
        DevicePolicyPersistableValue::Null | DevicePolicyPersistableValue::PersistableBundle(_) => {
        }
        DevicePolicyPersistableValue::Boolean(value) => node.r#booleanValue = *value,
        DevicePolicyPersistableValue::Integer(value) => node.r#integerValue = *value,
        DevicePolicyPersistableValue::Long(value) => node.r#longValue = *value,
        DevicePolicyPersistableValue::Double(value) => node.r#doubleValue = f64::from_bits(*value),
        DevicePolicyPersistableValue::String(value) => node.r#stringValue = Some(value.clone()),
        DevicePolicyPersistableValue::BooleanArray(values) => {
            node.r#booleanArrayValue = Some(values.clone())
        }
        DevicePolicyPersistableValue::IntegerArray(values) => {
            node.r#integerArrayValue = Some(values.clone())
        }
        DevicePolicyPersistableValue::LongArray(values) => {
            node.r#longArrayValue = Some(values.clone())
        }
        DevicePolicyPersistableValue::DoubleArray(values) => {
            node.r#doubleArrayValue =
                Some(values.iter().map(|value| f64::from_bits(*value)).collect())
        }
        DevicePolicyPersistableValue::StringArray(values) => {
            node.r#stringArrayValue = Some(values.iter().cloned().map(Some).collect())
        }
    }
    nodes.push(node);
    if let DevicePolicyPersistableValue::PersistableBundle(values) = value {
        append_persistable_bundle(nodes, index, values)?;
    }
    Ok(())
}

fn persistable_bundle_from_indexes(
    nodes: &[AidlPersistableBundleNode],
    children: &[Vec<usize>],
    indexes: &[usize],
) -> Result<DevicePolicyPersistableBundle, String> {
    let mut bundle = BTreeMap::new();
    for index in indexes {
        let node = &nodes[*index];
        let key = node
            .r#key
            .clone()
            .ok_or_else(|| format!("DevicePolicy PersistableBundle node {index} lacks a key"))?;
        if key.is_empty() {
            return Err(format!(
                "DevicePolicy PersistableBundle node {index} has an empty key"
            ));
        }
        if bundle.contains_key(&key) {
            return Err(format!(
                "duplicate DevicePolicy PersistableBundle key {key:?}"
            ));
        }
        bundle.insert(key, persistable_value_from_node(*index, nodes, children)?);
    }
    Ok(bundle)
}

fn persistable_value_from_node(
    index: usize,
    nodes: &[AidlPersistableBundleNode],
    children: &[Vec<usize>],
) -> Result<DevicePolicyPersistableValue, String> {
    let node = &nodes[index];
    match node.r#kind {
        PERSISTABLE_NULL => {
            ensure_leaf(children, index, "PersistableBundle null")?;
            Ok(DevicePolicyPersistableValue::Null)
        }
        PERSISTABLE_BOOLEAN => {
            ensure_leaf(children, index, "PersistableBundle boolean")?;
            Ok(DevicePolicyPersistableValue::Boolean(node.r#booleanValue))
        }
        PERSISTABLE_INTEGER => {
            ensure_leaf(children, index, "PersistableBundle integer")?;
            Ok(DevicePolicyPersistableValue::Integer(node.r#integerValue))
        }
        PERSISTABLE_LONG => {
            ensure_leaf(children, index, "PersistableBundle long")?;
            Ok(DevicePolicyPersistableValue::Long(node.r#longValue))
        }
        PERSISTABLE_DOUBLE => {
            ensure_leaf(children, index, "PersistableBundle double")?;
            Ok(DevicePolicyPersistableValue::Double(
                node.r#doubleValue.to_bits(),
            ))
        }
        PERSISTABLE_STRING => {
            ensure_leaf(children, index, "PersistableBundle string")?;
            Ok(DevicePolicyPersistableValue::String(
                node.r#stringValue.clone().ok_or_else(|| {
                    format!("DevicePolicy PersistableBundle string node {index} lacks its value")
                })?,
            ))
        }
        PERSISTABLE_BOOLEAN_ARRAY => {
            ensure_leaf(children, index, "PersistableBundle boolean array")?;
            Ok(DevicePolicyPersistableValue::BooleanArray(
                node.r#booleanArrayValue.clone().ok_or_else(|| {
                    format!(
                        "DevicePolicy PersistableBundle boolean-array node {index} lacks its values"
                    )
                })?,
            ))
        }
        PERSISTABLE_INTEGER_ARRAY => {
            ensure_leaf(children, index, "PersistableBundle integer array")?;
            Ok(DevicePolicyPersistableValue::IntegerArray(
                node.r#integerArrayValue.clone().ok_or_else(|| {
                    format!(
                        "DevicePolicy PersistableBundle int-array node {index} lacks its values"
                    )
                })?,
            ))
        }
        PERSISTABLE_LONG_ARRAY => {
            ensure_leaf(children, index, "PersistableBundle long array")?;
            Ok(DevicePolicyPersistableValue::LongArray(
                node.r#longArrayValue.clone().ok_or_else(|| {
                    format!(
                        "DevicePolicy PersistableBundle long-array node {index} lacks its values"
                    )
                })?,
            ))
        }
        PERSISTABLE_DOUBLE_ARRAY => {
            ensure_leaf(children, index, "PersistableBundle double array")?;
            Ok(DevicePolicyPersistableValue::DoubleArray(
                node.r#doubleArrayValue
                    .as_ref()
                    .ok_or_else(|| {
                        format!(
                            "DevicePolicy PersistableBundle double-array node {index} lacks its values"
                        )
                    })?
                    .iter()
                    .map(|value| value.to_bits())
                    .collect(),
            ))
        }
        PERSISTABLE_STRING_ARRAY => {
            ensure_leaf(children, index, "PersistableBundle string array")?;
            Ok(DevicePolicyPersistableValue::StringArray(
                node.r#stringArrayValue
                    .as_ref()
                    .ok_or_else(|| {
                        format!(
                            "DevicePolicy PersistableBundle string-array node {index} lacks its values"
                        )
                    })?
                    .iter()
                    .map(|value| {
                        value.clone().ok_or_else(|| {
                            format!(
                                "DevicePolicy PersistableBundle string-array node {index} contains a null item"
                            )
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            ))
        }
        PERSISTABLE_BUNDLE => Ok(DevicePolicyPersistableValue::PersistableBundle(
            persistable_bundle_from_indexes(nodes, children, &children[index])?,
        )),
        kind => Err(format!(
            "unknown DevicePolicy PersistableBundle node kind {kind}"
        )),
    }
}

fn trust_agent_to_aidl(agent: &DevicePolicyTrustAgent) -> Result<AidlTrustAgent, String> {
    Ok(AidlTrustAgent {
        r#component: component_to_aidl(&agent.component),
        r#options: agent
            .options
            .as_ref()
            .map(persistable_bundle_to_aidl)
            .transpose()?,
    })
}

fn trust_agent_from_aidl(agent: &AidlTrustAgent) -> Result<DevicePolicyTrustAgent, String> {
    Ok(DevicePolicyTrustAgent {
        component: component_from_aidl(&agent.r#component)?,
        options: agent
            .r#options
            .as_ref()
            .map(persistable_bundle_from_aidl)
            .transpose()?,
    })
}

fn append_bundle(
    nodes: &mut Vec<AidlBundleNode>,
    parent_index: i32,
    bundle: &DevicePolicyBundle,
) -> Result<(), String> {
    for (key, value) in bundle {
        append_value(nodes, parent_index, Some(key), value)?;
    }
    Ok(())
}

fn append_value(
    nodes: &mut Vec<AidlBundleNode>,
    parent_index: i32,
    key: Option<&str>,
    value: &DevicePolicyValue,
) -> Result<(), String> {
    let index = next_index(nodes.len())?;
    let kind = match value {
        DevicePolicyValue::Boolean(_) => BOOLEAN,
        DevicePolicyValue::Integer(_) => INTEGER,
        DevicePolicyValue::String(_) => STRING,
        DevicePolicyValue::StringArray(_) => STRING_ARRAY,
        DevicePolicyValue::Bundle(_) => BUNDLE,
        DevicePolicyValue::BundleArray(_) => BUNDLE_ARRAY,
    };
    let mut node = AidlBundleNode {
        r#key: key.map(str::to_owned),
        r#parentIndex: parent_index,
        kind,
        r#booleanValue: false,
        r#integerValue: 0,
        r#longValue: 0,
        r#stringValue: None,
        r#stringArrayValue: None,
    };
    match value {
        DevicePolicyValue::Boolean(value) => node.r#booleanValue = *value,
        DevicePolicyValue::Integer(value) => node.r#integerValue = *value,
        DevicePolicyValue::String(value) => node.r#stringValue = value.clone(),
        DevicePolicyValue::StringArray(value) => {
            node.r#stringArrayValue = optional_strings_to_aidl(value)
        }
        DevicePolicyValue::Bundle(_) | DevicePolicyValue::BundleArray(_) => {}
    }
    nodes.push(node);
    match value {
        DevicePolicyValue::Bundle(values) => append_bundle(nodes, index, values)?,
        DevicePolicyValue::BundleArray(values) => {
            for values in values {
                let child_index = next_index(nodes.len())?;
                nodes.push(AidlBundleNode {
                    r#key: None,
                    r#parentIndex: index,
                    r#kind: BUNDLE,
                    r#booleanValue: false,
                    r#integerValue: 0,
                    r#longValue: 0,
                    r#stringValue: None,
                    r#stringArrayValue: None,
                });
                append_bundle(nodes, child_index, values)?;
            }
        }
        DevicePolicyValue::Boolean(_)
        | DevicePolicyValue::Integer(_)
        | DevicePolicyValue::String(_)
        | DevicePolicyValue::StringArray(_) => {}
    }
    Ok(())
}

fn bundle_from_indexes(
    nodes: &[AidlBundleNode],
    children: &[Vec<usize>],
    indexes: &[usize],
) -> Result<DevicePolicyBundle, String> {
    let mut bundle = BTreeMap::new();
    for index in indexes {
        let node = &nodes[*index];
        let key = node
            .r#key
            .clone()
            .ok_or_else(|| format!("DevicePolicy bundle node {index} lacks a key"))?;
        if bundle.contains_key(&key) {
            return Err(format!("duplicate DevicePolicy bundle key {key:?}"));
        }
        bundle.insert(key, value_from_node(*index, nodes, children)?);
    }
    Ok(bundle)
}

fn value_from_node(
    index: usize,
    nodes: &[AidlBundleNode],
    children: &[Vec<usize>],
) -> Result<DevicePolicyValue, String> {
    let node = &nodes[index];
    match node.r#kind {
        BOOLEAN => {
            ensure_leaf(children, index, "boolean")?;
            Ok(DevicePolicyValue::Boolean(node.r#booleanValue))
        }
        INTEGER => {
            ensure_leaf(children, index, "integer")?;
            Ok(DevicePolicyValue::Integer(node.r#integerValue))
        }
        STRING => {
            ensure_leaf(children, index, "string")?;
            Ok(DevicePolicyValue::String(node.r#stringValue.clone()))
        }
        STRING_ARRAY => {
            ensure_leaf(children, index, "string array")?;
            Ok(DevicePolicyValue::StringArray(optional_strings_from_aidl(
                &node.r#stringArrayValue,
            )?))
        }
        BUNDLE => Ok(DevicePolicyValue::Bundle(bundle_from_indexes(
            nodes,
            children,
            &children[index],
        )?)),
        BUNDLE_ARRAY => {
            let mut values = Vec::with_capacity(children[index].len());
            for child_index in &children[index] {
                let child = &nodes[*child_index];
                if child.r#kind != BUNDLE || child.r#key.is_some() {
                    return Err(format!(
                        "DevicePolicy bundle-array node {index} has an invalid child {child_index}"
                    ));
                }
                values.push(bundle_from_indexes(
                    nodes,
                    children,
                    &children[*child_index],
                )?);
            }
            Ok(DevicePolicyValue::BundleArray(values))
        }
        kind => Err(format!("unknown DevicePolicy bundle node kind {kind}")),
    }
}

fn optional_strings_to_aidl(
    values: &Option<Vec<Option<String>>>,
) -> Option<Vec<Option<AidlOptionalString>>> {
    values.as_ref().map(|values| {
        values
            .iter()
            .map(|value| {
                Some(AidlOptionalString {
                    r#present: value.is_some(),
                    r#value: value.clone(),
                })
            })
            .collect()
    })
}

fn optional_strings_from_aidl(
    values: &Option<Vec<Option<AidlOptionalString>>>,
) -> Result<Option<Vec<Option<String>>>, String> {
    values
        .as_ref()
        .map(|values| {
            values
                .iter()
                .map(|value| {
                    let value = value.as_ref().ok_or_else(|| {
                        "DevicePolicy string-array contains null optional String parcel".to_owned()
                    })?;
                    if value.r#present {
                        value
                            .r#value
                            .clone()
                            .map(Some)
                            .ok_or_else(|| "present optional String has null value".to_owned())
                    } else if value.r#value.is_none() {
                        Ok(None)
                    } else {
                        Err("absent optional String has a value".to_owned())
                    }
                })
                .collect()
        })
        .transpose()
}

fn validated_preorder_tree(parents: &[i32]) -> Result<(Vec<usize>, Vec<Vec<usize>>), String> {
    let mut roots = Vec::new();
    let mut children = vec![Vec::new(); parents.len()];
    for (index, parent) in parents.iter().copied().enumerate() {
        if parent == -1 {
            roots.push(index);
            continue;
        }
        let parent = usize::try_from(parent)
            .map_err(|_| format!("negative DevicePolicy parent index at node {index}"))?;
        if parent >= index {
            return Err(format!(
                "DevicePolicy parent index {parent} is not before child {index}"
            ));
        }
        children[parent].push(index);
    }
    Ok((roots, children))
}

fn ensure_leaf(children: &[Vec<usize>], index: usize, kind: &str) -> Result<(), String> {
    if children[index].is_empty() {
        Ok(())
    } else {
        Err(format!("DevicePolicy {kind} node {index} has children"))
    }
}

fn next_index(length: usize) -> Result<i32, String> {
    i32::try_from(length).map_err(|_| "DevicePolicy Bundle exceeds Binder index range".to_owned())
}

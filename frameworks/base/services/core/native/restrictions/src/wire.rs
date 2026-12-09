// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Typed AIDL parcel conversion for the owner-specific Restrictions surface.
//!
//! Android Bundles are recursive while AIDL parcelables cannot recursively name themselves.  The
//! wire format is therefore a validated pre-order tree: every node names its preceding parent and
//! `BUNDLE_ARRAY` owns synthetic, keyless `BUNDLE` element nodes.  This stays confined to the
//! Restrictions owner and never becomes a general Bundle transport.

use native_restrictions_service_aidl::aidl::com::android::server::restrictions::nativerestrictions::NativeOptionalString::NativeOptionalString as AidlOptionalString;
use native_restrictions_service_aidl::aidl::com::android::server::restrictions::nativerestrictions::NativePersistableBundle::NativePersistableBundle as AidlPersistableBundle;
use native_restrictions_service_aidl::aidl::com::android::server::restrictions::nativerestrictions::NativePersistableNode::NativePersistableNode as AidlPersistableNode;
use native_restrictions_service_aidl::aidl::com::android::server::restrictions::nativerestrictions::NativeRestrictionNode::NativeRestrictionNode as AidlRestrictionNode;
use native_restrictions_service_aidl::aidl::com::android::server::restrictions::nativerestrictions::NativeRestrictionsBundle::NativeRestrictionsBundle as AidlRestrictionsBundle;
use native_restrictions_service_aidl::aidl::com::android::server::restrictions::nativerestrictions::NativeRestrictionsComponent::NativeRestrictionsComponent as AidlComponent;
use native_restrictions_service_aidl::aidl::com::android::server::restrictions::nativerestrictions::NativeRestrictionsLocalApprovalIntent::NativeRestrictionsLocalApprovalIntent as AidlLocalApprovalIntent;
use native_restrictions_state::{
    ApplicationRestrictionValue, ApplicationRestrictions, PersistableRestrictions, PersistableValue,
    RestrictionsLocalApprovalIntent,
};
use std::collections::BTreeMap;

const APP_BOOLEAN: i32 = 1;
const APP_INTEGER: i32 = 2;
const APP_STRING: i32 = 3;
const APP_STRING_ARRAY: i32 = 4;
const APP_BUNDLE: i32 = 5;
const APP_BUNDLE_ARRAY: i32 = 6;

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

pub fn application_restrictions_to_aidl(
    restrictions: &ApplicationRestrictions,
) -> Result<AidlRestrictionsBundle, String> {
    let mut nodes = Vec::new();
    append_application_bundle(&mut nodes, -1, restrictions)?;
    Ok(AidlRestrictionsBundle { nodes })
}

pub fn application_restrictions_from_aidl(
    restrictions: &AidlRestrictionsBundle,
) -> Result<ApplicationRestrictions, String> {
    let parents = restrictions
        .r#nodes
        .iter()
        .map(|node| node.r#parentIndex)
        .collect::<Vec<_>>();
    let (roots, children) = validated_preorder_tree(&parents)?;
    application_bundle_from_indexes(&restrictions.r#nodes, &children, &roots)
}

pub fn persistable_restrictions_to_aidl(
    restrictions: &PersistableRestrictions,
) -> Result<AidlPersistableBundle, String> {
    let mut nodes = Vec::new();
    append_persistable_bundle(&mut nodes, -1, restrictions)?;
    Ok(AidlPersistableBundle { nodes })
}

pub fn persistable_restrictions_from_aidl(
    restrictions: &AidlPersistableBundle,
) -> Result<PersistableRestrictions, String> {
    let parents = restrictions
        .r#nodes
        .iter()
        .map(|node| node.r#parentIndex)
        .collect::<Vec<_>>();
    let (roots, children) = validated_preorder_tree(&parents)?;
    persistable_bundle_from_indexes(&restrictions.r#nodes, &children, &roots)
}

pub fn local_approval_intent_to_aidl(
    intent: &RestrictionsLocalApprovalIntent,
) -> AidlLocalApprovalIntent {
    AidlLocalApprovalIntent {
        r#action: intent.action.clone(),
        r#packageName: intent.package_name.clone(),
        r#component: AidlComponent {
            r#packageName: intent.component.package_name().to_owned(),
            r#className: intent.component.class_name().to_owned(),
        },
    }
}

fn append_application_bundle(
    nodes: &mut Vec<AidlRestrictionNode>,
    parent_index: i32,
    restrictions: &ApplicationRestrictions,
) -> Result<(), String> {
    for (key, value) in restrictions {
        append_application_entry(nodes, parent_index, Some(key), value)?;
    }
    Ok(())
}

fn append_application_entry(
    nodes: &mut Vec<AidlRestrictionNode>,
    parent_index: i32,
    key: Option<&str>,
    value: &ApplicationRestrictionValue,
) -> Result<(), String> {
    let index = next_wire_index(nodes.len())?;
    let kind = match value {
        ApplicationRestrictionValue::Boolean(_) => APP_BOOLEAN,
        ApplicationRestrictionValue::Integer(_) => APP_INTEGER,
        ApplicationRestrictionValue::String(_) => APP_STRING,
        ApplicationRestrictionValue::StringArray(_) => APP_STRING_ARRAY,
        ApplicationRestrictionValue::Bundle(_) => APP_BUNDLE,
        ApplicationRestrictionValue::BundleArray(_) => APP_BUNDLE_ARRAY,
    };
    let mut node = new_application_node(parent_index, key, kind);
    match value {
        ApplicationRestrictionValue::Boolean(value) => node.r#booleanValue = *value,
        ApplicationRestrictionValue::Integer(value) => node.r#integerValue = *value,
        ApplicationRestrictionValue::String(value) => node.r#stringValue = value.clone(),
        ApplicationRestrictionValue::StringArray(value) => {
            node.r#stringArrayValue = optional_string_array_to_aidl(value)
        }
        ApplicationRestrictionValue::Bundle(_) | ApplicationRestrictionValue::BundleArray(_) => {}
    }
    nodes.push(node);

    match value {
        ApplicationRestrictionValue::Bundle(children) => {
            append_application_bundle(nodes, index, children)?
        }
        ApplicationRestrictionValue::BundleArray(values) => {
            for children in values {
                let child_index = next_wire_index(nodes.len())?;
                nodes.push(new_application_node(index, None, APP_BUNDLE));
                append_application_bundle(nodes, child_index, children)?;
            }
        }
        ApplicationRestrictionValue::Boolean(_)
        | ApplicationRestrictionValue::Integer(_)
        | ApplicationRestrictionValue::String(_)
        | ApplicationRestrictionValue::StringArray(_) => {}
    }
    Ok(())
}

fn new_application_node(parent_index: i32, key: Option<&str>, kind: i32) -> AidlRestrictionNode {
    AidlRestrictionNode {
        r#key: key.map(str::to_owned),
        r#parentIndex: parent_index,
        kind,
        r#booleanValue: false,
        r#integerValue: 0,
        r#stringValue: None,
        r#stringArrayValue: None,
    }
}

fn application_bundle_from_indexes(
    nodes: &[AidlRestrictionNode],
    children: &[Vec<usize>],
    indexes: &[usize],
) -> Result<ApplicationRestrictions, String> {
    let mut bundle = BTreeMap::new();
    for index in indexes {
        let node = &nodes[*index];
        let key = node
            .r#key
            .clone()
            .ok_or_else(|| format!("application restriction node {index} has no key"))?;
        if bundle.contains_key(&key) {
            return Err(format!("duplicate application restriction key {key:?}"));
        }
        bundle.insert(key, application_value_from_node(*index, nodes, children)?);
    }
    Ok(bundle)
}

fn application_value_from_node(
    index: usize,
    nodes: &[AidlRestrictionNode],
    children: &[Vec<usize>],
) -> Result<ApplicationRestrictionValue, String> {
    let node = &nodes[index];
    match node.r#kind {
        APP_BOOLEAN => {
            ensure_leaf(children, index, "boolean application restriction")?;
            Ok(ApplicationRestrictionValue::Boolean(node.r#booleanValue))
        }
        APP_INTEGER => {
            ensure_leaf(children, index, "integer application restriction")?;
            Ok(ApplicationRestrictionValue::Integer(node.r#integerValue))
        }
        APP_STRING => {
            ensure_leaf(children, index, "string application restriction")?;
            Ok(ApplicationRestrictionValue::String(
                node.r#stringValue.clone(),
            ))
        }
        APP_STRING_ARRAY => {
            ensure_leaf(children, index, "string-array application restriction")?;
            Ok(ApplicationRestrictionValue::StringArray(
                optional_string_array_from_aidl(&node.r#stringArrayValue)?,
            ))
        }
        APP_BUNDLE => Ok(ApplicationRestrictionValue::Bundle(
            application_bundle_from_indexes(nodes, children, &children[index])?,
        )),
        APP_BUNDLE_ARRAY => {
            let mut values = Vec::with_capacity(children[index].len());
            for child_index in &children[index] {
                let child = &nodes[*child_index];
                if child.r#kind != APP_BUNDLE || child.r#key.is_some() {
                    return Err(format!(
                        "bundle-array node {index} has a non-bundle or keyed element at {child_index}"
                    ));
                }
                values.push(application_bundle_from_indexes(
                    nodes,
                    children,
                    &children[*child_index],
                )?);
            }
            Ok(ApplicationRestrictionValue::BundleArray(values))
        }
        unknown => Err(format!("unknown application restriction kind {unknown}")),
    }
}

fn append_persistable_bundle(
    nodes: &mut Vec<AidlPersistableNode>,
    parent_index: i32,
    restrictions: &PersistableRestrictions,
) -> Result<(), String> {
    for (key, value) in restrictions {
        append_persistable_entry(nodes, parent_index, key.as_deref(), value)?;
    }
    Ok(())
}

fn append_persistable_entry(
    nodes: &mut Vec<AidlPersistableNode>,
    parent_index: i32,
    key: Option<&str>,
    value: &PersistableValue,
) -> Result<(), String> {
    let index = next_wire_index(nodes.len())?;
    let kind = match value {
        PersistableValue::Null => PERSISTABLE_NULL,
        PersistableValue::Boolean(_) => PERSISTABLE_BOOLEAN,
        PersistableValue::Integer(_) => PERSISTABLE_INTEGER,
        PersistableValue::Long(_) => PERSISTABLE_LONG,
        PersistableValue::Double(_) => PERSISTABLE_DOUBLE,
        PersistableValue::String(_) => PERSISTABLE_STRING,
        PersistableValue::BooleanArray(_) => PERSISTABLE_BOOLEAN_ARRAY,
        PersistableValue::IntegerArray(_) => PERSISTABLE_INTEGER_ARRAY,
        PersistableValue::LongArray(_) => PERSISTABLE_LONG_ARRAY,
        PersistableValue::DoubleArray(_) => PERSISTABLE_DOUBLE_ARRAY,
        PersistableValue::StringArray(_) => PERSISTABLE_STRING_ARRAY,
        PersistableValue::Bundle(_) => PERSISTABLE_BUNDLE,
    };
    let mut node = new_persistable_node(parent_index, key, kind);
    match value {
        PersistableValue::Null | PersistableValue::Bundle(_) => {}
        PersistableValue::Boolean(value) => node.r#booleanValue = *value,
        PersistableValue::Integer(value) => node.r#integerValue = *value,
        PersistableValue::Long(value) => node.r#longValue = *value,
        PersistableValue::Double(value) => node.r#doubleValue = *value,
        PersistableValue::String(value) => node.r#stringValue = value.clone(),
        PersistableValue::BooleanArray(value) => node.r#booleanArrayValue = value.clone(),
        PersistableValue::IntegerArray(value) => node.r#integerArrayValue = value.clone(),
        PersistableValue::LongArray(value) => node.r#longArrayValue = value.clone(),
        PersistableValue::DoubleArray(value) => node.r#doubleArrayValue = value.clone(),
        PersistableValue::StringArray(value) => {
            node.r#stringArrayValue = optional_string_array_to_aidl(value)
        }
    }
    nodes.push(node);
    if let PersistableValue::Bundle(children) = value {
        append_persistable_bundle(nodes, index, children)?;
    }
    Ok(())
}

fn new_persistable_node(parent_index: i32, key: Option<&str>, kind: i32) -> AidlPersistableNode {
    AidlPersistableNode {
        r#key: key.map(str::to_owned),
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
    }
}

fn persistable_bundle_from_indexes(
    nodes: &[AidlPersistableNode],
    children: &[Vec<usize>],
    indexes: &[usize],
) -> Result<PersistableRestrictions, String> {
    let mut bundle = BTreeMap::new();
    for index in indexes {
        let key = nodes[*index].r#key.clone();
        if bundle.contains_key(&key) {
            return Err(format!("duplicate persistable restriction key {key:?}"));
        }
        bundle.insert(key, persistable_value_from_node(*index, nodes, children)?);
    }
    Ok(bundle)
}

fn persistable_value_from_node(
    index: usize,
    nodes: &[AidlPersistableNode],
    children: &[Vec<usize>],
) -> Result<PersistableValue, String> {
    let node = &nodes[index];
    match node.r#kind {
        PERSISTABLE_NULL => {
            ensure_leaf(children, index, "null persistable restriction")?;
            Ok(PersistableValue::Null)
        }
        PERSISTABLE_BOOLEAN => {
            ensure_leaf(children, index, "boolean persistable restriction")?;
            Ok(PersistableValue::Boolean(node.r#booleanValue))
        }
        PERSISTABLE_INTEGER => {
            ensure_leaf(children, index, "integer persistable restriction")?;
            Ok(PersistableValue::Integer(node.r#integerValue))
        }
        PERSISTABLE_LONG => {
            ensure_leaf(children, index, "long persistable restriction")?;
            Ok(PersistableValue::Long(node.r#longValue))
        }
        PERSISTABLE_DOUBLE => {
            ensure_leaf(children, index, "double persistable restriction")?;
            Ok(PersistableValue::Double(node.r#doubleValue))
        }
        PERSISTABLE_STRING => {
            ensure_leaf(children, index, "string persistable restriction")?;
            Ok(PersistableValue::String(node.r#stringValue.clone()))
        }
        PERSISTABLE_BOOLEAN_ARRAY => {
            ensure_leaf(children, index, "boolean-array persistable restriction")?;
            Ok(PersistableValue::BooleanArray(
                node.r#booleanArrayValue.clone(),
            ))
        }
        PERSISTABLE_INTEGER_ARRAY => {
            ensure_leaf(children, index, "integer-array persistable restriction")?;
            Ok(PersistableValue::IntegerArray(
                node.r#integerArrayValue.clone(),
            ))
        }
        PERSISTABLE_LONG_ARRAY => {
            ensure_leaf(children, index, "long-array persistable restriction")?;
            Ok(PersistableValue::LongArray(node.r#longArrayValue.clone()))
        }
        PERSISTABLE_DOUBLE_ARRAY => {
            ensure_leaf(children, index, "double-array persistable restriction")?;
            Ok(PersistableValue::DoubleArray(
                node.r#doubleArrayValue.clone(),
            ))
        }
        PERSISTABLE_STRING_ARRAY => {
            ensure_leaf(children, index, "string-array persistable restriction")?;
            Ok(PersistableValue::StringArray(
                optional_string_array_from_aidl(&node.r#stringArrayValue)?,
            ))
        }
        PERSISTABLE_BUNDLE => Ok(PersistableValue::Bundle(persistable_bundle_from_indexes(
            nodes,
            children,
            &children[index],
        )?)),
        unknown => Err(format!("unknown persistable restriction kind {unknown}")),
    }
}

fn optional_string_array_to_aidl(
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

fn optional_string_array_from_aidl(
    values: &Option<Vec<Option<AidlOptionalString>>>,
) -> Result<Option<Vec<Option<String>>>, String> {
    let Some(values) = values else {
        return Ok(None);
    };
    let mut result = Vec::with_capacity(values.len());
    for (index, value) in values.iter().enumerate() {
        let value = value
            .as_ref()
            .ok_or_else(|| format!("null optional-string element at index {index}"))?;
        match (value.r#present, &value.r#value) {
            (false, None) => result.push(None),
            (true, Some(value)) => result.push(Some(value.clone())),
            (false, Some(_)) => {
                return Err(format!(
                    "optional-string element {index} has a value while marked absent"
                ))
            }
            (true, None) => {
                return Err(format!(
                    "optional-string element {index} is marked present without a value"
                ))
            }
        }
    }
    Ok(Some(result))
}

fn validated_preorder_tree(
    parent_indexes: &[i32],
) -> Result<(Vec<usize>, Vec<Vec<usize>>), String> {
    let mut roots = Vec::new();
    let mut children = vec![Vec::new(); parent_indexes.len()];
    let mut active_ancestors = Vec::new();
    for (index, parent_index) in parent_indexes.iter().copied().enumerate() {
        if parent_index == -1 {
            roots.push(index);
            active_ancestors.clear();
            active_ancestors.push(index);
            continue;
        }
        if parent_index < 0 {
            return Err(format!(
                "node {index} has invalid parent index {parent_index}"
            ));
        }
        let parent_index = usize::try_from(parent_index)
            .map_err(|_| format!("node {index} has invalid parent index"))?;
        if parent_index >= index {
            return Err(format!(
                "node {index} parent {parent_index} does not precede its child"
            ));
        }
        let ancestor_position = active_ancestors
            .iter()
            .rposition(|ancestor| *ancestor == parent_index)
            .ok_or_else(|| {
                format!("node {index} parent {parent_index} violates the pre-order tree contract")
            })?;
        active_ancestors.truncate(ancestor_position + 1);
        active_ancestors.push(index);
        children[parent_index].push(index);
    }
    Ok((roots, children))
}

fn ensure_leaf(children: &[Vec<usize>], index: usize, label: &str) -> Result<(), String> {
    if children[index].is_empty() {
        Ok(())
    } else {
        Err(format!("{label} node {index} has child nodes"))
    }
}

fn next_wire_index(length: usize) -> Result<i32, String> {
    i32::try_from(length).map_err(|_| "Restrictions wire payload has too many nodes".to_owned())
}

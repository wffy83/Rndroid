// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Framework VisibilityDocument/VisibilityPermissionDocument schema
//! and builders. Service holds these same immutable documents; it does not
//! duplicate their statics or re-create callback-time timestamps in its worker.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::model::{Document, Property, PropertyConfig, Schema, SetSchemaRequest, Text, Visibility};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
use once_cell::sync::OnceCell;
fn text(value: &str) -> Text { value.to_utf16_vec() }
fn string(name: &str) -> PropertyConfig {
    PropertyConfig::String { name: text(name), cardinality: 1, indexing: 0, tokenizer: 0,
        joinable: 0, propagate_delete: false }
}
/// Original class-initialized VisibilityDocument.SCHEMA allocation.
pub fn schema() -> Arc<Schema> {
    static SCHEMA: OnceCell<Arc<Schema>> = OnceCell::new();
    Arc::clone(SCHEMA.get_or_init(|| Arc::new(Schema { schema_type: text("VisibilityType"), properties: vec![
        PropertyConfig::Boolean { name: text("notPlatformSurfaceable"), cardinality: 2 },
        string("packageName"), PropertyConfig::Bytes { name: text("sha256Cert"), cardinality: 1 },
        PropertyConfig::Document { name: text("permission"), cardinality: 1,
            schema_type: text("VisibilityPermissionType"), index_nested: false },
    ] })))
}
/// Original class-initialized nested permission SCHEMA allocation.
pub fn permission_schema() -> Arc<Schema> {
    static SCHEMA: OnceCell<Arc<Schema>> = OnceCell::new();
    Arc::clone(SCHEMA.get_or_init(|| Arc::new(Schema { schema_type: text("VisibilityPermissionType"),
        properties: vec![PropertyConfig::Long { name: text("allRequiredPermissions"), cardinality: 1, indexing: 0 }] })))
}
fn string_hash(value: &[u16]) -> i32 {
    value.iter().fold(0i32, |hash, value| hash.wrapping_mul(31).wrapping_add(i32::from(*value)))
}
fn array_hash(values: impl IntoIterator<Item = i32>) -> i32 {
    values.into_iter().fold(1i32, |hash, value| hash.wrapping_mul(31).wrapping_add(value))
}
fn package_hash(value: &(Text, Vec<u8>)) -> i32 {
    // PackageIdentifier.hashCode is the original BundleUtil.deepHashCode over
    // sorted [packageName,sha256Certificate] keys and their String/byte[] hashes.
    let keys = array_hash([string_hash(&text("packageName")), string_hash(&text("sha256Certificate"))]);
    array_hash([keys, string_hash(&value.0), array_hash(value.1.iter().map(|byte| i32::from(*byte as i8)))])
}
/// Original VisibilityDocument.Builder field/setter order. PackageIdentifier
/// and integer/permission sets keep signed-hash/collision order and equality.
pub fn document(id: &[u16], configuration: &Visibility) -> Result<Arc<Document>, CallbackFailure> {
    let mut result = Document::new(Vec::new(), id.to_vec(), text("VisibilityType"));
    result.properties.insert(text("notPlatformSurfaceable"), Property::Booleans(vec![!configuration.displayed_by_system]));
    let mut packages: Vec<(Text, Vec<u8>)> = Vec::new();
    for package in &configuration.packages {
        if packages.contains(package) { continue; }
        let hash = package_hash(package);
        let index = packages.iter().position(|value| package_hash(value) > hash).unwrap_or(packages.len());
        packages.insert(index, package.clone());
    }
    let mut permissions: Vec<Vec<i32>> = Vec::new();
    for permission in &configuration.permission_sets {
        let mut permission = permission.clone();
        permission.sort_unstable(); permission.dedup();
        if permissions.contains(&permission) { continue; }
        let hash = permission.iter().fold(0i32, |sum, value| sum.wrapping_add(*value));
        let index = permissions.iter().position(|value| value.iter().fold(0i32, |sum, value| sum.wrapping_add(*value)) > hash)
            .unwrap_or(permissions.len());
        permissions.insert(index, permission);
    }
    if !permissions.is_empty() {
        let documents = permissions.iter().enumerate().map(|(index, permissions)| {
            // Original array LHS i++ is evaluated before String.valueOf(i):
            // the first child document id is "1", not "0".
            let mut child = Document::new(Vec::new(), text(&(index + 1).to_string()), text("VisibilityPermissionType"));
            child.properties.insert(text("allRequiredPermissions"), Property::Longs(permissions.iter().map(|value| i64::from(*value)).collect()));
            Arc::new(child)
        }).collect();
        result.properties.insert(text("permission"), Property::Documents(documents));
    }
    // Original build always installs these two arrays, even when empty.
    result.properties.insert(text("packageName"), Property::Strings(packages.iter().map(|value| value.0.clone()).collect()));
    result.properties.insert(text("sha256Cert"), Property::Bytes(packages.into_iter().map(|value| value.1).collect()));
    Ok(Arc::new(result))
}
/// Original toVisibilityDocuments builds one document for EVERY schema,
/// including all-default settings, before the synchronous Binder call.
pub fn documents(request: &SetSchemaRequest) -> Result<Vec<Arc<Document>>, CallbackFailure> {
    request.schemas.iter().map(|schema| {
        let fallback = Visibility { schema_type: schema.schema_type.clone(), displayed_by_system: true,
            permission_sets: Vec::new(), packages: Vec::new() };
        let visibility = request.visibility.iter().find(|value| value.schema_type == schema.schema_type).unwrap_or(&fallback);
        document(&schema.schema_type, visibility)
    }).collect()
}

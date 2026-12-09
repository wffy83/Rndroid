// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual original ContactPoint.SCHEMA and Person.getSchema properties. The
//! original builder's fingerprint String property is not silently redesigned.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::config::ContactsIndexerConfig;
use native_framework::native_app_search_manager::model::{PropertyConfig, Schema};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
fn text(value: &str) -> Vec<u16> {
    value.to_utf16_vec()
}
fn string(name: &str, repeated: bool, indexed: bool) -> PropertyConfig {
    PropertyConfig::String {
        name: text(name),
        cardinality: if repeated { 1 } else { 2 },
        indexing: if indexed { 2 } else { 0 },
        tokenizer: if indexed { 1 } else { 0 },
        joinable: 0,
        propagate_delete: false,
    }
}
/// Original static ContactPoint schema allocation shared by requests.
pub(crate) fn contact_point() -> Arc<Schema> {
    static SCHEMA: once_cell::sync::OnceCell<Arc<Schema>> = once_cell::sync::OnceCell::new();
    SCHEMA
        .get_or_init(|| {
            Arc::new(Schema {
                schema_type: text("builtin:ContactPoint"),
                properties: vec![
                    string("label", false, true),
                    string("appId", true, false),
                    string("address", true, true),
                    string("email", true, true),
                    string("telephone", true, true),
                ],
            })
        })
        .clone()
}
/// Original new Person schema with the current flag read at this call.
pub(crate) fn person(config: &ContactsIndexerConfig) -> Result<Arc<Schema>, CallbackFailure> {
    let index_names = config.index_names()?;
    let mut properties = vec![string("name", false, true)];
    for name in ["givenName", "middleName", "familyName"] {
        properties.push(string(name, false, index_names));
    }
    properties.extend([
        string("externalUri", false, false),
        PropertyConfig::Long {
            name: text("additionalNameTypes"),
            cardinality: 1,
            indexing: 0,
        },
        string("additionalNames", true, true),
        PropertyConfig::Boolean {
            name: text("isImportant"),
            cardinality: 2,
        },
        PropertyConfig::Boolean {
            name: text("isBot"),
            cardinality: 2,
        },
        string("imageUri", false, false),
        PropertyConfig::Document {
            name: text("contactPoints"),
            cardinality: 1,
            schema_type: text("builtin:ContactPoint"),
            index_nested: true,
        },
        string("affiliations", true, true),
        string("relations", true, false),
        string("notes", true, true),
        string("fingerprint", false, false),
    ]);
    Ok(Arc::new(Schema {
        schema_type: text("builtin:Person"),
        properties,
    }))
}

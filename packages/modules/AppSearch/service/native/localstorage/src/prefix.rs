// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PrefixUtil package/database rewriting. Prefix validation errors are
//! checked AppSearchException, not a silent empty-schema/document substitute.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::error::{Error, Result};
use native_icing_proto::{document::DocumentProto, schema::SchemaTypeConfigProto};

pub(crate) fn create(package: &str, database: &str) -> String { format!("{package}${database}/") }
fn malformed(value: &str) -> Error {
    Error::app_search(2, Some(&format!("The prefixed value \"{value}\" doesn't contain a valid database name")
        .to_utf16_vec()))
}
pub(crate) fn get(value: &str) -> Result<&str> {
    value.find('/').map(|index| &value[..index + 1]).ok_or_else(|| malformed(value))
}
pub(crate) fn remove(value: &str) -> Result<&str> {
    value.find('/').map(|index| &value[index + 1..]).ok_or_else(|| malformed(value))
}
/// Original PrefixUtil.getPackageName used by UserStorageInfo on the same
/// Icing-produced namespace. Its malformed-prefix log and empty result remain
/// in this owner; callers do not duplicate package delimiter parsing.
pub fn package(value: &str) -> &str {
    match value.find('$') { Some(index) => &value[..index], None => {
        native_log_output::error_record(0, "AppSearchPrefixUtil",
            &format!("Malformed prefix doesn't contain package delimiter: {value}"));
        ""
    } }
}
pub(crate) fn database(value: &str) -> Result<&str> {
    let Some(package) = value.find('$') else {
        native_log_output::error_record(0, "AppSearchPrefixUtil",
            &format!("Malformed prefix doesn't contain package delimiter: {value}"));
        return Ok("");
    };
    let Some(database) = value.find('/') else {
        native_log_output::error_record(0, "AppSearchPrefixUtil",
            &format!("Malformed prefix doesn't contain database delimiter: {value}"));
        return Ok("");
    };
    value.get(package + 1..database).ok_or_else(|| Error::Other(native_handler_runtime::CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::InvalidData,
            "NativeBoundary: original substring has database delimiter before its package delimiter"))))
}
pub(crate) fn add_document(value: &mut DocumentProto, prefix: &str) {
    value.set_schema(format!("{prefix}{}", value.get_schema()));
    value.set_namespace(format!("{prefix}{}", value.get_namespace()));
    for property in value.mut_properties().iter_mut() {
        for document in property.mut_document_values().iter_mut() { add_document(document, prefix); }
    }
}
pub(crate) fn remove_document(value: &mut DocumentProto) -> Result<String> {
    let schema_prefix = get(value.get_schema())?.to_owned();
    let namespace_prefix = get(value.get_namespace())?;
    if schema_prefix != namespace_prefix {
        return Err(Error::app_search(2, Some(&format!(
            "Found unexpected multiple prefix names in document: {schema_prefix}, {namespace_prefix}")
            .to_utf16_vec())));
    }
    value.set_schema(remove(value.get_schema())?.to_owned());
    value.set_namespace(remove(value.get_namespace())?.to_owned());
    for property in value.mut_properties().iter_mut() {
        for document in property.mut_document_values().iter_mut() {
            let nested_prefix = remove_document(document)?;
            if schema_prefix != nested_prefix {
                return Err(Error::app_search(2, Some(&format!(
                    "Found unexpected multiple prefix names in document: {schema_prefix}, {nested_prefix}")
                    .to_utf16_vec())));
            }
        }
    }
    Ok(schema_prefix)
}
pub(crate) fn add_schema(value: &mut SchemaTypeConfigProto, prefix: &str) {
    value.set_schema_type(format!("{prefix}{}", value.get_schema_type()));
    for property in value.mut_properties().iter_mut() {
        if !property.get_schema_type().is_empty() {
            property.set_schema_type(format!("{prefix}{}", property.get_schema_type()));
        }
    }
}
pub(crate) fn remove_schema(value: &mut SchemaTypeConfigProto) -> Result<()> {
    let prefix = get(value.get_schema_type())?.to_owned();
    value.set_schema_type(remove(value.get_schema_type())?.to_owned());
    for property in value.mut_properties().iter_mut() {
        if !property.get_schema_type().is_empty() {
            // The original schema helper uses substring(typePrefix.length),
            // not getPrefix/validation of each nested property's prefix.
            let unprefixed = property.get_schema_type().get(prefix.len()..).ok_or_else(|| Error::Other(
                native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                    "NativeBoundary: original nested schema substring exceeds its actual engine String"))))?.to_owned();
            property.set_schema_type(unprefixed);
        }
    }
    Ok(())
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original SchemaToProtoConverter/GenericDocumentToProtoConverter.
//! UTF-16 client Strings use the Java protobuf UTF-8 fallback at this boundary;
//! local mutable ShortcutInfo fields were already read into immutable documents.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::error::{illegal_state, invalid_argument, Result};
use native_framework::native_app_search_manager::model::{proto_text, Document, Property, PropertyConfig, Schema};
use native_icing_proto::{document::{DocumentProto, PropertyProto}, schema::{self, SchemaTypeConfigProto}};
use protobuf::ProtobufEnum;
use std::sync::Arc;

fn enum_value<E: ProtobufEnum>(value: i32, name: &str) -> Result<E> {
    E::from_i32(value).ok_or_else(|| invalid_argument(&format!("Invalid {name}: {value}")))
}
pub(crate) fn schema(value: &Schema, version: i32) -> Result<SchemaTypeConfigProto> {
    let mut result = SchemaTypeConfigProto::new();
    result.set_schema_type(proto_text(&value.schema_type));
    result.set_version(version);
    // The original converter does not set parent_types in this method.
    for property in &value.properties {
        let mut converted = schema::PropertyConfigProto::new();
        converted.set_property_name(proto_text(property.name()));
        let data_type = match property { PropertyConfig::String { .. } => 1,
            PropertyConfig::Long { .. } => 2, PropertyConfig::Double { .. } => 3,
            PropertyConfig::Boolean { .. } => 4, PropertyConfig::Bytes { .. } => 5,
            PropertyConfig::Document { .. } => 6 };
        converted.set_data_type(enum_value(data_type, "dataType")?);
        converted.set_cardinality(ProtobufEnum::from_i32(property.cardinality())
            .ok_or_else(|| invalid_argument(&format!("Invalid cardinality: {data_type}")))?);
        match property {
            PropertyConfig::String { indexing, tokenizer, joinable, propagate_delete, .. } => {
                if *joinable != 0 {
                    if *joinable != 1 { return Err(invalid_argument(&format!("Invalid joinableValueType: {joinable}"))); }
                    let mut config = schema::JoinableConfig::new();
                    config.set_value_type(enum_value(*joinable, "joinableValueType")?);
                    config.set_propagate_delete(*propagate_delete);
                    converted.set_joinable_config(config);
                }
                if !(0..=2).contains(indexing) { return Err(invalid_argument(&format!("Invalid indexingType: {indexing}"))); }
                let mut config = schema::StringIndexingConfig::new();
                config.set_term_match_type(enum_value(*indexing, "indexingType")?);
                config.set_tokenizer_type(enum_value(*tokenizer, "tokenizerType")?);
                converted.set_string_indexing_config(config);
            },
            PropertyConfig::Long { indexing, .. } if *indexing != 0 => {
                if *indexing != 1 { return Err(invalid_argument(&format!("Invalid indexingType: {indexing}"))); }
                let mut config = schema::IntegerIndexingConfig::new();
                config.set_numeric_match_type(enum_value(*indexing, "indexingType")?);
                converted.set_integer_indexing_config(config);
            },
            PropertyConfig::Document { schema_type, index_nested, .. } => {
                converted.set_schema_type(proto_text(schema_type));
                let mut config = schema::DocumentIndexingConfig::new();
                config.set_index_nested_properties(*index_nested);
                converted.set_document_indexing_config(config);
            },
            _ => (),
        }
        result.mut_properties().push(converted);
    }
    Ok(result)
}
pub(crate) fn document(value: &Document) -> DocumentProto {
    let mut result = DocumentProto::new();
    result.set_uri(proto_text(&value.id));
    result.set_schema(proto_text(&value.schema_type));
    result.set_namespace(proto_text(&value.namespace));
    result.set_score(value.score);
    result.set_ttl_ms(value.ttl_ms);
    result.set_creation_timestamp_ms(value.creation_timestamp_ms);
    for (name, values) in &value.properties {
        let mut property = PropertyProto::new();
        property.set_name(proto_text(name));
        match values {
            Property::Strings(values) => for value in values { property.mut_string_values().push(proto_text(value)); },
            Property::Longs(values) => property.mut_int64_values().extend_from_slice(values),
            Property::Doubles(values) => property.mut_double_values().extend_from_slice(values),
            Property::Booleans(values) => property.mut_boolean_values().extend_from_slice(values),
            Property::Bytes(values) => for value in values { property.mut_bytes_values().push(value.clone()); },
            Property::Documents(values) => for value in values { property.mut_document_values().push(document(value)); },
        }
        result.mut_properties().push(property);
    }
    result
}
pub(crate) fn model_schema(value: &SchemaTypeConfigProto) -> Result<Schema> {
    let mut value = value.clone();
    crate::prefix::remove_schema(&mut value)?;
    let mut result = Schema { schema_type: value.get_schema_type().to_utf16_vec(), properties: Vec::new() };
    for property in value.get_properties() {
        let name = property.get_property_name().to_utf16_vec();
        let cardinality = property.get_cardinality().value();
        let converted = match property.get_data_type().value() {
            1 => PropertyConfig::String { name, cardinality,
                indexing: property.get_string_indexing_config().get_term_match_type().value(),
                tokenizer: property.get_string_indexing_config().get_tokenizer_type().value(),
                joinable: property.get_joinable_config().get_value_type().value(),
                propagate_delete: property.get_joinable_config().get_propagate_delete() },
            2 => PropertyConfig::Long { name, cardinality, indexing: property.get_integer_indexing_config().get_numeric_match_type().value() },
            3 => PropertyConfig::Double { name, cardinality }, 4 => PropertyConfig::Boolean { name, cardinality },
            5 => PropertyConfig::Bytes { name, cardinality }, 6 => PropertyConfig::Document { name, cardinality,
                schema_type: property.get_schema_type().to_utf16_vec(),
                index_nested: property.get_document_indexing_config().get_index_nested_properties() },
            _ => return Err(invalid_argument(&format!("Invalid dataType: {:?}", property.get_data_type()))),
        };
        result.properties.push(converted);
    }
    Ok(result)
}
pub(crate) fn generic_document(value: &DocumentProto, prefix: &str,
    mut find_schema: impl FnMut(&str) -> Option<SchemaTypeConfigProto> + Copy) -> Result<Arc<Document>> {
    let mut result = Document::new(value.get_namespace().to_utf16_vec(),
        value.get_uri().to_utf16_vec(), value.get_schema().to_utf16_vec());
    result.score = value.get_score();
    result.ttl_ms = value.get_ttl_ms();
    result.creation_timestamp_ms = value.get_creation_timestamp_ms();
    for property in value.get_properties() {
        let name = property.get_name().to_utf16_vec();
        let values = if !property.get_string_values().is_empty() {
            Property::Strings(property.get_string_values().iter().map(|value| value.to_utf16_vec()).collect())
        } else if !property.get_int64_values().is_empty() { Property::Longs(property.get_int64_values().to_vec())
        } else if !property.get_double_values().is_empty() { Property::Doubles(property.get_double_values().to_vec())
        } else if !property.get_boolean_values().is_empty() { Property::Booleans(property.get_boolean_values().to_vec())
        } else if !property.get_bytes_values().is_empty() { Property::Bytes(property.get_bytes_values().to_vec())
        } else if !property.get_document_values().is_empty() {
            Property::Documents(property.get_document_values().iter()
                .map(|value| generic_document(value, prefix, find_schema)).collect::<Result<Vec<_>>>()?)
        } else {
            let schema = find_schema(&format!("{prefix}{}", value.get_schema()))
                .ok_or_else(|| crate::error::Error::Other(native_throwable_sdk::null_pointer_failure()))?;
            let data_type = schema.get_properties().iter().find(|value| value.get_property_name() == property.get_name())
                .map_or(0, |value| value.get_data_type().value());
            match data_type { 1 => Property::Strings(Vec::new()), 2 => Property::Longs(Vec::new()),
                3 => Property::Doubles(Vec::new()), 4 => Property::Booleans(Vec::new()),
                5 => Property::Bytes(Vec::new()), 6 => Property::Documents(Vec::new()),
                _ => return Err(illegal_state(&format!("Unknown type of value: {}", property.get_name()))),
            }
        };
        result.properties.insert(name, values);
    }
    Ok(Arc::new(result))
}

/// Original SearchSpecToProtoConverter's single-database/no-JoinSpec query
/// deletion projection. Cache intersection is not a caller authorization filter.
pub(crate) fn search_spec(query:&[u16], spec:&native_framework::native_app_search_manager::model::SearchSpec,
    prefix:&str, namespaces:&crate::StringElements,schemas:&crate::StringElements,
    use_read_only:impl FnOnce()->std::result::Result<bool,native_handler_runtime::CallbackFailure>)
    ->Result<Option<native_icing_proto::search::SearchSpecProto>> {
    fn intersect(prefix:&str,candidates:&crate::StringElements,filters:&[Vec<u16>])->Result<crate::StringElements>{
        let result=crate::string_elements();
        if filters.is_empty(){
            let size=candidates.size();for index in 0..size{result.add(candidates.value_at(index)?)?;}
        }else{for filter in filters{
            let name=Arc::new(format!("{prefix}{}",proto_text(filter)));
            if candidates.contains(Some(&name))?{result.add(Some(name))?;}
        }}Ok(result)
    }
    let namespaces=intersect(prefix,namespaces,&spec.namespaces)?;
    if namespaces.is_empty(){return Ok(None);}
    let schemas=intersect(prefix,schemas,&spec.schemas)?;
    if schemas.is_empty(){return Ok(None);}
    let mut result=native_icing_proto::search::SearchSpecProto::new();
    result.set_query(proto_text(query));
    for index in 0..namespaces.size(){result.mut_namespace_filters().push((*namespaces.value_at(index)?.expect("nonnull namespace producer")).clone());}
    for index in 0..schemas.size(){result.mut_schema_type_filters().push((*schemas.value_at(index)?.expect("nonnull schema producer")).clone());}
    result.set_use_read_only_search(use_read_only()?);
    if spec.term_match!=1 && spec.term_match!=2 {
        return Err(invalid_argument(&format!("Invalid term match type: {}",spec.term_match)));
    }
    result.set_term_match_type(enum_value(spec.term_match,"termMatchType")?);
    Ok(Some(result))
}

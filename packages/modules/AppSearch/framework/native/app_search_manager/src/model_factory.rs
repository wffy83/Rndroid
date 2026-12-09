// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppSearch model owner side of Frame's finite Shortcut converter
//! contract. Erasure and recovery keep the same Schema/Document Arc allocation.
use super::model::{Document, Property, PropertyConfig, Schema};
use native_appsearch_model_contract::{
    DocumentBuilder, DocumentObject, Factory, SchemaBuilder, SchemaObject,
};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Stateless original model producer; it owns no class cache or service state.
pub struct ShortcutModelFactory;
/// Real Module producer passed by the Shortcut service to the Frame converter.
pub static SHORTCUT_MODEL_FACTORY: ShortcutModelFactory = ShortcutModelFactory;

struct SchemaFields(Schema);
impl SchemaBuilder for SchemaFields {
    fn string(&mut self, name: Vec<u16>, cardinality: i32, tokenizer: i32, indexing: i32) {
        self.0.properties.push(PropertyConfig::String {
            name,
            cardinality,
            tokenizer,
            indexing,
            joinable: 0,
            propagate_delete: false,
        });
    }
    fn bytes(&mut self, name: Vec<u16>, cardinality: i32) {
        self.0
            .properties
            .push(PropertyConfig::Bytes { name, cardinality });
    }
    fn document(&mut self, name: Vec<u16>, cardinality: i32, schema_type: Vec<u16>) {
        self.0.properties.push(PropertyConfig::Document {
            name,
            cardinality,
            schema_type,
            index_nested: false,
        });
    }
    fn long(&mut self, name: Vec<u16>, cardinality: i32) {
        self.0.properties.push(PropertyConfig::Long {
            name,
            cardinality,
            indexing: 0,
        });
    }
    fn boolean(&mut self, name: Vec<u16>, cardinality: i32) {
        self.0
            .properties
            .push(PropertyConfig::Boolean { name, cardinality });
    }
    fn build(self: Box<Self>) -> SchemaObject {
        SchemaObject(Arc::new(self.0))
    }
}
struct DocumentFields(Document);
impl DocumentBuilder for DocumentFields {
    fn strings(&mut self, name: Vec<u16>, values: Vec<Vec<u16>>) {
        self.0.properties.insert(name, Property::Strings(values));
    }
    fn bytes(&mut self, name: Vec<u16>, values: Vec<Vec<u8>>) {
        self.0.properties.insert(name, Property::Bytes(values));
    }
    fn longs(&mut self, name: Vec<u16>, values: Vec<i64>) {
        self.0.properties.insert(name, Property::Longs(values));
    }
    fn creation_timestamp_ms(&mut self, value: i64) {
        self.0.creation_timestamp_ms = value;
    }
    fn ttl_ms(&mut self, value: i64) {
        self.0.ttl_ms = value;
    }
    fn build(self: Box<Self>) -> DocumentObject {
        DocumentObject(Arc::new(self.0))
    }
}
impl Factory for ShortcutModelFactory {
    fn schema(&self, schema_type: Vec<u16>) -> Box<dyn SchemaBuilder> {
        Box::new(SchemaFields(Schema {
            schema_type,
            properties: Vec::new(),
        }))
    }
    fn document(
        &self,
        namespace: Vec<u16>,
        id: Vec<u16>,
        schema_type: Vec<u16>,
    ) -> Box<dyn DocumentBuilder> {
        Box::new(DocumentFields(Document::new(namespace, id, schema_type)))
    }
}
fn different_owner() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "Native AppSearch Shortcut model object belongs to a different owner",
    ))
}
/// Recovers the exact original schema Arc. Neither fields nor allocation copy.
pub fn schema(object: SchemaObject) -> Result<Arc<Schema>, CallbackFailure> {
    object.0.downcast::<Schema>().map_err(|_| different_owner())
}
/// Recovers the exact original document Arc, without recreating immutable fields.
pub fn document(object: DocumentObject) -> Result<Arc<Document>, CallbackFailure> {
    object
        .0
        .downcast::<Document>()
        .map_err(|_| different_owner())
}

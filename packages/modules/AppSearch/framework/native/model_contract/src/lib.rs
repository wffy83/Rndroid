// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Finite same-platform type facet of the original AppSearchSchema and
//! GenericDocument builders used by Frame's AppSearchShortcutInfo class.
//! No model fields, converter implementation, cache, registry or C ABI live here.
use std::{any::Any, sync::Arc};

/// The original Module-owned AppSearchSchema allocation, not a schema snapshot.
#[derive(Clone)]
pub struct SchemaObject(
    /// Erasure retains the same Arc; only the real model owner recovers its type.
    pub Arc<dyn Any + Send + Sync>,
);

/// The original Module-owned GenericDocument allocation, not a document DTO.
#[derive(Clone)]
pub struct DocumentObject(
    /// Erasure retains the same Arc; only the real model owner recovers its type.
    pub Arc<dyn Any + Send + Sync>,
);

/// Reached constant property-builder operations. Arguments are the original
/// AppSearchShortcutInfo/Person schema constants, not arbitrary public builders.
pub trait SchemaBuilder {
    /// Adds the original StringPropertyConfig with default join/delete options.
    fn string(&mut self, name: Vec<u16>, cardinality: i32, tokenizer: i32, indexing: i32);
    /// Adds the original BytesPropertyConfig.
    fn bytes(&mut self, name: Vec<u16>, cardinality: i32);
    /// Adds the original DocumentPropertyConfig with default nested indexing.
    fn document(&mut self, name: Vec<u16>, cardinality: i32, schema_type: Vec<u16>);
    /// Adds the original LongPropertyConfig with default range indexing.
    fn long(&mut self, name: Vec<u16>, cardinality: i32);
    /// Adds the original BooleanPropertyConfig.
    fn boolean(&mut self, name: Vec<u16>, cardinality: i32);
    /// Builds and transfers the actual Module-owned schema allocation.
    fn build(self: Box<Self>) -> SchemaObject;
}

/// Reached GenericDocument builder operations. Frame owns all Shortcut-specific
/// getter, optional-property, flag, URI and setter ordering; Module owns fields.
pub trait DocumentBuilder {
    /// Sets the original String[] property, preserving UTF-16 and element order.
    fn strings(&mut self, name: Vec<u16>, values: Vec<Vec<u16>>);
    /// Sets the original byte[][] property, preserving independent array values.
    fn bytes(&mut self, name: Vec<u16>, values: Vec<Vec<u8>>);
    /// Sets the original long[] property.
    fn longs(&mut self, name: Vec<u16>, values: Vec<i64>);
    /// Sets the original creation time at the reached setter position.
    fn creation_timestamp_ms(&mut self, value: i64);
    /// Sets the original non-negative constant Shortcut TTL.
    fn ttl_ms(&mut self, value: i64);
    /// Builds and transfers the actual Module-owned document allocation.
    fn build(self: Box<Self>) -> DocumentObject;
}

/// Stateless producer of the original model builders, passed by the real caller.
/// Trait dispatch keeps the non-generic Frame converter compiled only in Frame.
pub trait Factory {
    /// Creates an original schema builder with the reached constant schema name.
    fn schema(&self, schema_type: Vec<u16>) -> Box<dyn SchemaBuilder>;
    /// Creates the original document builder before Frame evaluates its getters.
    fn document(
        &self,
        namespace: Vec<u16>,
        id: Vec<u16>,
        schema_type: Vec<u16>,
    ) -> Box<dyn DocumentBuilder>;
}

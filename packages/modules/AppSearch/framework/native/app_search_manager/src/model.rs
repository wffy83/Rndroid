// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original immutable Schema/GenericDocument/request fields for the reached
//! Shortcut and Contacts saves. Binder and Icing conversion are value snapshots;
//! local methods retain the original Arc objects until conversion completes.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::{collections::BTreeMap, sync::Arc};

/// Original AppSearch String, retaining the full UTF-16 value domain.
pub type Text = Vec<u16>;
/// Immutable AppSearchSchema property configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PropertyConfig {
    /// Original StringPropertyConfig defaults and selected indexing/join fields.
    String {
        /// Original property name, retaining exact UTF-16.
        name: Text,
        /// Original repeated/optional/required cardinality.
        cardinality: i32,
        /// Original string indexing type.
        indexing: i32,
        /// Original tokenization type.
        tokenizer: i32,
        /// Original joinable value type.
        joinable: i32,
        /// Original deletion-propagation flag.
        propagate_delete: bool,
    },
    /// Original LongPropertyConfig and optional range indexing.
    Long {
        /// Original property name, retaining exact UTF-16.
        name: Text,
        /// Original repeated/optional/required cardinality.
        cardinality: i32,
        /// Original range indexing type.
        indexing: i32,
    },
    /// Original DoublePropertyConfig.
    Double {
        /// Original property name, retaining exact UTF-16.
        name: Text,
        /// Original repeated/optional/required cardinality.
        cardinality: i32,
    },
    /// Original BooleanPropertyConfig.
    Boolean {
        /// Original property name, retaining exact UTF-16.
        name: Text,
        /// Original repeated/optional/required cardinality.
        cardinality: i32,
    },
    /// Original BytesPropertyConfig.
    Bytes {
        /// Original property name, retaining exact UTF-16.
        name: Text,
        /// Original repeated/optional/required cardinality.
        cardinality: i32,
    },
    /// Original DocumentPropertyConfig and actual nested schema/indexing.
    Document {
        /// Original property name, retaining exact UTF-16.
        name: Text,
        /// Original repeated/optional/required cardinality.
        cardinality: i32,
        /// Original nested document's unprefixed schema type.
        schema_type: Text,
        /// Original index-nested-properties flag.
        index_nested: bool,
    },
}
impl PropertyConfig {
    /// Same original configured property name, without resource/name lookup.
    pub fn name(&self) -> &[u16] {
        match self {
            Self::String { name, .. }
            | Self::Long { name, .. }
            | Self::Double { name, .. }
            | Self::Boolean { name, .. }
            | Self::Bytes { name, .. }
            | Self::Document { name, .. } => name,
        }
    }
    /// Original cardinality discriminant (REPEATED=1, OPTIONAL=2, REQUIRED=3).
    pub fn cardinality(&self) -> i32 {
        match self {
            Self::String { cardinality, .. }
            | Self::Long { cardinality, .. }
            | Self::Double { cardinality, .. }
            | Self::Boolean { cardinality, .. }
            | Self::Bytes { cardinality, .. }
            | Self::Document { cardinality, .. } => *cardinality,
        }
    }
    fn original_hash(&self) -> i32 {
        let data_type = match self {
            Self::String { .. } => 1,
            Self::Long { .. } => 2,
            Self::Double { .. } => 3,
            Self::Boolean { .. } => 4,
            Self::Bytes { .. } => 5,
            Self::Document { .. } => 6,
        };
        let mut fields = BTreeMap::from([
            ("name", string_hash(self.name())),
            ("dataType", data_type),
            ("cardinality", self.cardinality()),
        ]);
        match self {
            Self::String {
                indexing,
                tokenizer,
                joinable,
                propagate_delete,
                ..
            } => {
                fields.insert("indexingType", *indexing);
                fields.insert("tokenizerType", *tokenizer);
                fields.insert("joinableValueType", *joinable);
                fields.insert(
                    "deletionPropagation",
                    if *propagate_delete { 1231 } else { 1237 },
                );
            }
            Self::Long { indexing, .. } => {
                fields.insert("indexingType", *indexing);
            }
            Self::Document {
                schema_type,
                index_nested,
                ..
            } => {
                fields.insert("schemaType", string_hash(schema_type));
                fields.insert(
                    "indexNestedProperties",
                    if *index_nested { 1231 } else { 1237 },
                );
            }
            _ => (),
        }
        // Original AppSearch BundleUtil.deepHashCode sorts key Strings, hashes
        // that key array, then hashes [keyArrayHash, each same field hash].
        let keys_hash = array_hash(
            fields
                .keys()
                .map(|name| string_hash(&name.to_utf16_vec())),
        );
        array_hash(std::iter::once(keys_hash).chain(fields.values().copied()))
    }
}
/// One original immutable AppSearchSchema value; properties retain builder order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Schema {
    /// Original unprefixed schema type.
    pub schema_type: Text,
    /// Original property configurations.
    pub properties: Vec<PropertyConfig>,
}
impl Schema {
    /// Original Objects.hash(schemaType,getProperties()), including each
    /// PropertyConfig's BundleUtil field hash. It is not a Rust randomized hash.
    pub fn original_hash(&self) -> i32 {
        array_hash([
            string_hash(&self.schema_type),
            array_hash(self.properties.iter().map(PropertyConfig::original_hash)),
        ])
    }
}
fn array_hash(values: impl IntoIterator<Item = i32>) -> i32 {
    values.into_iter().fold(1i32, |hash, value| {
        hash.wrapping_mul(31).wrapping_add(value)
    })
}
fn string_hash(value: &[u16]) -> i32 {
    value.iter().fold(0i32, |hash, value| {
        hash.wrapping_mul(31).wrapping_add(i32::from(*value))
    })
}
/// Immutable property arrays, including a present zero-length array.
#[derive(Clone, Debug)]
pub enum Property {
    /// Original String[] array.
    Strings(Vec<Text>),
    /// Original long[] array.
    Longs(Vec<i64>),
    /// Original double[] array.
    Doubles(Vec<f64>),
    /// Original boolean[] array.
    Booleans(Vec<bool>),
    /// Original byte[][] array.
    Bytes(Vec<Vec<u8>>),
    /// Original immutable GenericDocument[] array.
    Documents(Vec<Arc<Document>>),
}
/// One original GenericDocument. The original converter sorts property names by
/// Java String.compareTo; the UTF-16 BTreeMap has that exact code-unit order.
#[derive(Clone, Debug)]
pub struct Document {
    /// Original unprefixed namespace.
    pub namespace: Text,
    /// Original document id.
    pub id: Text,
    /// Original unprefixed schema type.
    pub schema_type: Text,
    /// Original constructor/explicit creation time, in wall milliseconds.
    pub creation_timestamp_ms: i64,
    /// Original time-to-live, default zero.
    pub ttl_ms: i64,
    /// Original score, default zero.
    pub score: i32,
    /// Original typed property arrays.
    pub properties: BTreeMap<Text, Property>,
}
impl Document {
    /// Original builder initializes creation time before any setter overrides it.
    pub fn new(namespace: Text, id: Text, schema_type: Text) -> Self {
        Self {
            namespace,
            id,
            schema_type,
            creation_timestamp_ms: crate::native_system_time::current_time_millis(),
            ttl_ms: 0,
            score: 0,
            properties: BTreeMap::new(),
        }
    }
    fn field(&self, path: &str) -> Option<&Property> {
        self.properties
            .get(&path.to_utf16_vec())
    }
    fn cast_failure(
        &self,
        path: &str,
        value: &Property,
        target: &str,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        let source = match value {
            Property::Strings(_) => "[Ljava.lang.String;",
            Property::Longs(_) => "[J",
            Property::Doubles(_) => "[D",
            Property::Booleans(_) => "[Z",
            Property::Bytes(_) => "[[B",
            Property::Documents(_) => "[Landroid.app.appsearch.GenericDocument;",
        };
        let error = native_throwable_sdk::class_cast_message(Some(
            &format!("Cannot cast {source} to {target}")
                .to_utf16_vec(),
        ));
        let readout =
            native_throwable_sdk::borrowed_readout(&error).ok_or_else(|| error.clone())?;
        unsafe {
            crate::native_log_output::write_exception_callback_failure(
                0,
                5,
                &"AppSearchGenericDocumen".to_utf16_vec(),
                &format!("Error casting to requested type for path \"{path}\"")
                    .to_utf16_vec(),
                readout,
            )?;
        }
        Ok(())
    }
    /// Original direct-field getPropertyStringArray, including absent versus
    /// present-empty and its caught/logged original ClassCastException.
    pub fn strings(
        &self,
        path: &str,
    ) -> Result<Option<&[Text]>, native_handler_runtime::CallbackFailure> {
        match self.field(path) {
            None => Ok(None),
            Some(Property::Strings(value)) => Ok(Some(value)),
            Some(value) => {
                self.cast_failure(path, value, "[Ljava.lang.String;")?;
                Ok(None)
            }
        }
    }
    /// Original selected getPropertyString: null/empty differs from an empty
    /// first String and a repeated single-valued read logs its warning.
    pub fn string(
        &self,
        path: &str,
    ) -> Result<Option<&[u16]>, native_handler_runtime::CallbackFailure> {
        let values = self.strings(path)?;
        if let Some(values) = values {
            if values.len() > 1 {
                warn_single("String", path, values.len());
            }
        }
        Ok(values.and_then(|values| values.first()).map(Vec::as_slice))
    }
    /// Original selected direct-field getPropertyLongArray.
    pub fn longs(
        &self,
        path: &str,
    ) -> Result<Option<&[i64]>, native_handler_runtime::CallbackFailure> {
        match self.field(path) {
            None => Ok(None),
            Some(Property::Longs(value)) => Ok(Some(value)),
            Some(value) => {
                self.cast_failure(path, value, "[J")?;
                Ok(None)
            }
        }
    }
    /// Original selected direct-field getPropertyBytesArray.
    pub fn bytes(
        &self,
        path: &str,
    ) -> Result<Option<&[Vec<u8>]>, native_handler_runtime::CallbackFailure> {
        match self.field(path) {
            None => Ok(None),
            Some(Property::Bytes(value)) => Ok(Some(value)),
            Some(value) => {
                self.cast_failure(path, value, "[[B")?;
                Ok(None)
            }
        }
    }
    /// Original selected getPropertyBytes with the same nullable/empty rules.
    pub fn first_bytes(
        &self,
        path: &str,
    ) -> Result<Option<&[u8]>, native_handler_runtime::CallbackFailure> {
        let values = self.bytes(path)?;
        if let Some(values) = values {
            if values.len() > 1 {
                warn_single("ByteArray", path, values.len());
            }
        }
        Ok(values.and_then(|values| values.first()).map(Vec::as_slice))
    }
    /// Original selected direct-field getPropertyDocumentArray.
    pub fn documents(
        &self,
        path: &str,
    ) -> Result<Option<&[Arc<Document>]>, native_handler_runtime::CallbackFailure> {
        match self.field(path) {
            None => Ok(None),
            Some(Property::Documents(value)) => Ok(Some(value)),
            Some(value) => {
                self.cast_failure(path, value, "[Landroid.app.appsearch.GenericDocument;")?;
                Ok(None)
            }
        }
    }
    /// Original getPropertyBoolean: absent/empty/wrong type returns false;
    /// an actually repeated single-valued read logs before returning element 0.
    pub fn boolean(&self, path: &str) -> Result<bool, native_handler_runtime::CallbackFailure> {
        match self.field(path) {
            None => Ok(false),
            Some(Property::Booleans(value)) => {
                if value.len() > 1 {
                    warn_single("Boolean", path, value.len());
                }
                Ok(value.first().copied().unwrap_or(false))
            }
            Some(value) => {
                self.cast_failure(path, value, "[Z")?;
                Ok(false)
            }
        }
    }
}
fn warn_single(kind: &str, path: &str, length: usize) {
    crate::native_log_output::warning_record(0, "AppSearchGenericDocumen", &format!(
        "The value for \"{path}\" contains {length} elements. Only the first one will be returned from getProperty{kind}(). Try getProperty{kind}Array()."));
}
/// Original per-schema VisibilityDocument fields, not a private permissions map.
#[derive(Clone, Debug)]
pub struct Visibility {
    /// Original schema type associated with this visibility document.
    pub schema_type: Text,
    /// Original displayed-by-system setting, default true.
    pub displayed_by_system: bool,
    /// Original OR of permission sets, each set requiring every listed permission.
    pub permission_sets: Vec<Vec<i32>>,
    /// Original package/certificate pairs allowed to access the schema.
    pub packages: Vec<(Text, Vec<u8>)>,
}
/// Immutable selected SetSchemaRequest with no migration consumer.
#[derive(Clone, Debug)]
pub struct SetSchemaRequest {
    /// Same original schemas before Binder conversion.
    pub schemas: Vec<Arc<Schema>>,
    /// Same original visibility configuration before Binder conversion.
    pub visibility: Vec<Visibility>,
    /// Original force override setting, default false.
    pub force_override: bool,
    /// Original schema version, default one.
    pub version: i32,
}
impl Default for SetSchemaRequest {
    fn default() -> Self {
        Self {
            schemas: Vec::new(),
            visibility: Vec::new(),
            force_override: false,
            version: 1,
        }
    }
}
impl SetSchemaRequest {
    /// Original Builder.build validation and actual ArraySet schema order.
    /// Native immutable vectors replace only its VM collection representation;
    /// Arc values still retain the same original Schema allocations.
    pub fn build(mut self) -> Result<Self, native_handler_runtime::CallbackFailure> {
        let mut schemas: Vec<Arc<Schema>> = Vec::new();
        for schema in self.schemas {
            if schemas.iter().any(|existing| **existing == *schema) {
                continue;
            }
            let hash = schema.original_hash();
            let index = schemas
                .iter()
                .position(|existing| existing.original_hash() > hash)
                .unwrap_or(schemas.len());
            schemas.insert(index, schema);
        }
        self.schemas = schemas;
        let mut missing: Vec<Text> = Vec::new();
        for value in &self.visibility {
            if !self
                .schemas
                .iter()
                .any(|schema| schema.schema_type == value.schema_type)
                && !missing.contains(&value.schema_type)
            {
                missing.push(value.schema_type.clone());
            }
        }
        missing.sort_by_key(|value| string_hash(value));
        if !missing.is_empty() {
            let names = format!(
                "[{}]",
                missing
                    .iter()
                    .map(|value| String::from_utf16_lossy(value))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &format!("Schema types {names} referenced, but were not added.")
                    .to_utf16_vec(),
            )));
        }
        if self.schemas.is_empty() && self.version != 1 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Cannot set version to the request if schema is empty."
                    .to_utf16_vec(),
            )));
        }
        Ok(self)
    }
}
/// Original no-migration response sets, populated from actual engine results.
#[derive(Clone, Debug, Default)]
pub struct SetSchemaResponse {
    /// Original deleted schema types.
    pub deleted_types: Vec<Text>,
    /// Original incompatible schema types.
    pub incompatible_types: Vec<Text>,
}
/// Original immutable AppSearchResult code/message/value distinction.
pub struct AppSearchResult<T> {
    /// Original RESULT_OK=0, not a transport status.
    pub code: i32,
    /// Original nullable error message.
    pub error_message: Option<Text>,
    /// Original nullable result value, distinct from failure or incompletion.
    pub value: Option<Arc<T>>,
}
impl<T> Clone for AppSearchResult<T> {
    fn clone(&self) -> Self {
        Self {
            code: self.code,
            error_message: self.error_message.clone(),
            value: self.value.clone(),
        }
    }
}
impl<T> AppSearchResult<T> {
    /// Original newSuccessfulResult(value), including successful null.
    pub fn success(value: Option<Arc<T>>) -> Self {
        Self {
            code: 0,
            error_message: None,
            value,
        }
    }
    /// Original newFailedResult(code,message), without message normalization.
    pub fn failed(code: i32, error_message: Option<Text>) -> Self {
        Self {
            code,
            error_message,
            value: None,
        }
    }
    /// Original result code test.
    pub fn is_success(&self) -> bool {
        self.code == 0
    }
    /// Original newFailedResult(other), retaining code/message not its value.
    pub fn failed_as<U>(&self) -> AppSearchResult<U> {
        AppSearchResult::failed(self.code, self.error_message.clone())
    }
}
/// Same original per-document batch result, with Void or GenericDocument values.
pub struct BatchResult<T = ()> {
    /// Successful document ids and nullable original values, in ArrayMap order.
    pub successes: Vec<(Text, Option<Arc<T>>)>,
    /// Failed ids and their actual result code/message.
    pub failures: Vec<(Text, AppSearchResult<T>)>,
}
impl<T> Clone for BatchResult<T> {
    fn clone(&self) -> Self {
        Self {
            successes: self.successes.clone(),
            failures: self.failures.clone(),
        }
    }
}
impl<T> Default for BatchResult<T> {
    fn default() -> Self {
        Self {
            successes: Vec::new(),
            failures: Vec::new(),
        }
    }
}
impl<T> BatchResult<T> {
    /// Original isSuccess checks only whether its failure map is empty.
    pub fn is_success(&self) -> bool {
        self.failures.is_empty()
    }
}

/// Original immutable GetByDocumentIdRequest from the selected nonnull Builder inputs.
#[derive(Clone)]
pub struct GetByDocumentIdRequest {
    namespace: Text,
    ids: Vec<Text>,
    projections: Vec<(Text, Vec<Text>)>,
}
impl GetByDocumentIdRequest {
    /// Original constructor after the companion consumer's same shared ArraySet/ArrayMap
    /// builder operations. These are their valueAt snapshots, not raw unsorted Builder input.
    /// Native text values retain code units; selected elements are actual nonnull Strings.
    pub fn from_original_collections(
        namespace: Option<&[u16]>,
        ids: &[Text],
        projections: &[(Text, Vec<Text>)],
    ) -> Result<Self, native_handler_runtime::CallbackFailure> {
        let namespace = namespace
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .to_vec();
        Ok(Self {
            namespace,
            ids: ids.to_vec(),
            projections: projections.to_vec(),
        })
    }
    /// Original namespace getter, without normalization.
    pub fn namespace(&self) -> &[u16] {
        &self.namespace
    }
    /// Original immutable ArraySet iteration order, before Session's ArrayList snapshot.
    pub fn ids(&self) -> &[Text] {
        &self.ids
    }
    /// Original getProjectionsInternal ArrayMap iteration, keeping each list's order.
    pub fn projections(&self) -> &[(Text, Vec<Text>)] {
        &self.projections
    }
}
/// Original immutable RemoveByDocumentIdRequest built by Contacts' same namespace/id inputs.
#[derive(Clone)]
pub struct RemoveByDocumentIdRequest {
    namespace: Text,
    ids: Vec<Text>,
}
impl RemoveByDocumentIdRequest {
    /// Original constructor after the real companion Builder's shared ArraySet operations.
    /// The supplied ids are that set's immutable valueAt snapshot, not raw Builder input.
    pub fn from_original_collections(
        namespace: Option<&[u16]>,
        ids: &[Text],
    ) -> Result<Self, native_handler_runtime::CallbackFailure> {
        Ok(Self {
            namespace: namespace
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .to_vec(),
            ids: ids.to_vec(),
        })
    }
    /// Original namespace getter.
    pub fn namespace(&self) -> &[u16] {
        &self.namespace
    }
    /// Original immutable id set iteration order.
    pub fn ids(&self) -> &[Text] {
        &self.ids
    }
}

/// Java protobuf's fallback UTF-8 String encoding: a malformed surrogate is
/// replaced by '?' as String.getBytes(UTF_8), not U+FFFD or modified JNI UTF-8.
pub fn proto_text(value: &[u16]) -> String {
    char::decode_utf16(value.iter().copied())
        .map(|value| value.unwrap_or('?'))
        .collect()
}

/// Original immutable SearchSpec fields selected by Shortcut remove-by-query.
/// No JoinSpec is created by this constructor; schema/namespace/package filters
/// retain their input order until the original converter's ArraySet intersection.
#[derive(Clone)]
pub struct SearchSpec {
    /// Original getFilterSchemas.
    pub schemas: Vec<Text>,
    /// Original getFilterNamespaces.
    pub namespaces: Vec<Text>,
    /// Original getFilterPackageNames; an empty filter permits the calling package.
    pub packages: Vec<Text>,
    /// Original getTermMatch, with the Builder's1..2 validation.
    pub term_match: i32,
    /// Original getResultCountPerPage, retained even though deletion ignores it.
    pub result_count_per_page: i32,
}
impl SearchSpec {
    /// The original finite Builder setter/build path used by ShortcutPackage.
    pub fn new(schemas: Vec<Text>, namespaces: Vec<Text>, term_match: i32,
        result_count_per_page: i32) -> Result<Self, native_handler_runtime::CallbackFailure> {
        for (value, low, high, name) in [(term_match,1,2,"Term match type"),
            (result_count_per_page,0,10000,"resultCountPerPage")] {
            if value < low || value > high {
                return Err(native_throwable_sdk::illegal_argument_message(Some(
                    &format!("{name} is out of range of [{low}, {high}] ({})",
                        if value < low { "too low" } else { "too high" }).to_utf16_vec())));
            }
        }
        Ok(Self { schemas, namespaces, packages: Vec::new(), term_match, result_count_per_page })
    }
}

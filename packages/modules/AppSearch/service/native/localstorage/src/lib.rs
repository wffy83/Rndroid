// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppSearchImpl's actual shared Icing backend, derived caches and Visibility
//! store. The original service-appsearch artifact owns this class; libicing is
//! still the sole mature engine. No Shortcut-private index or storage authority.
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_core_oj::native_integer_hash_map::StringMap;
use native_framework::{
    native_array_map::ArrayMap, native_array_set::StringSet, ReadWriteLockGuard, ReentrantReadWriteLock,
};
use native_framework::native_app_search_manager::{
    model::{Document, SetSchemaRequest, SetSchemaResponse},
    service::InternalSetSchemaResponse,
};
use native_handler_runtime::CallbackFailure;
use native_icing_proto::{
    initialize::IcingSearchEngineOptions,
    schema::{SchemaProto, SchemaTypeConfigProto},
    status::{StatusProto, StatusProto_Code},
    storage::StorageInfoProto,
};
use native_icing_search_engine::IcingSearchEngine;
use protobuf::Message;
use std::{
    cell::UnsafeCell,
    sync::{Arc, Mutex, MutexGuard},
};
mod converter;
pub mod error;
mod observer;
pub mod prefix;
pub mod stats;
mod visibility;
use error::{Error, Result};
use visibility::VisibilityStore;

/// Original AppSearchConfig interfaces consumed by this backend. Implemented
/// by the same FrameworkAppSearchConfig, whose live fields remain in its owner.
pub trait Config: Send + Sync {
    /// Original IcingOptionsConfig getter sequence and Options builder.
    fn icing_options(
        &self,
        directory: &str,
    ) -> std::result::Result<IcingSearchEngineOptions, CallbackFailure>;
    /// Original max document bytes getter, including closed-config failure.
    fn max_document_size_bytes(&self) -> std::result::Result<i32, CallbackFailure>;
    /// Original max document count getter.
    fn max_document_count(&self) -> std::result::Result<i32, CallbackFailure>;
    /// Original IcingOptionsConfig.getUseReadOnlySearch live field read.
    fn use_read_only_search(&self) -> std::result::Result<bool, CallbackFailure>;
    /// Original FrameworkOptimizeStrategy, including its live threshold reads.
    fn should_optimize(
        &self,
        info: &native_icing_proto::optimize::GetOptimizeInfoResultProto,
    ) -> std::result::Result<bool, CallbackFailure>;
}
/// Original optional VisibilityChecker retained by AppSearchImpl. The selected
/// no-observer branch has no ACL operation; it must not manufacture its result.
pub trait VisibilityChecker: Send + Sync {}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
// Actual mutable namespace Set values stay the SAME original ArraySet object.
// Its owned valueAt loans allow the enclosing cache's data mutex to end first.
pub(crate) type StringElements=Arc<native_framework::native_array_set::ArraySet<String>>;
pub(crate) fn string_elements()->StringElements{Arc::new(native_framework::native_array_set::ArraySet::new(
    |value|Ok(native_core_oj::native_integer_hash_map::Key::class_hash(value)),
    |value,other|Ok(other==Some(value))))}
struct Fields {
    schemas: ArrayMap<String, ArrayMap<String, SchemaTypeConfigProto>>,
    // Both StringMap constructors bind the actual Set/array Arc as V; Clone
    // increments only its resident counter and cannot call an object method.
    namespaces: StringMap<StringElements>,
    document_counts: ArrayMap<String, i32>,
    next_page_tokens: StringMap<Arc<Vec<u64>>>,
    visibility: Option<Arc<VisibilityStore>>,
    optimize_interval_count: i32,
    closed: bool,
}
/// The actual original class allocation and read/write lock. Native short
/// field borrows are distinct from the original logical I/O lock.
pub struct AppSearchImpl {
    read_write_lock: ReentrantReadWriteLock,
    fields: Mutex<Fields>,
    engine: UnsafeCell<Option<IcingSearchEngine>>,
    config: Arc<dyn Config>,
    observers: observer::ObserverManager,
    _visibility_checker: Option<Arc<dyn VisibilityChecker>>,
}
// The original logical RW lock protects the engine lifetime and all CPP calls.
// Read-only engine calls may run concurrently as in Java; cache field borrows
// never serialize those calls or hold a native Mutex over I/O/config callbacks.
unsafe impl Sync for AppSearchImpl {}
impl AppSearchImpl {
    fn throw_if_closed(&self) -> Result<()> {
        let closed = lock(&self.fields).closed;
        if closed {
            Err(error::illegal_state(
                "Trying to use a closed AppSearchImpl instance.",
            ))
        } else {
            Ok(())
        }
    }
    fn engine(&self, _guard: &ReadWriteLockGuard<'_>) -> &IcingSearchEngine {
        unsafe {
            (*self.engine.get())
                .as_ref()
                .expect("engine assigned before original initialization calls")
        }
    }
    fn with_write_engine<T>(
        &self,
        _guard: &mut ReadWriteLockGuard<'_>,
        body: impl FnOnce(&mut IcingSearchEngine) -> T,
    ) -> T {
        unsafe {
            body(
                (*self.engine.get())
                    .as_mut()
                    .expect("same original engine under write hold"),
            )
        }
    }
    fn schema_proto(&self, guard: &ReadWriteLockGuard<'_>) -> Result<SchemaProto> {
        let result = self.engine(guard).get_schema()?;
        check_codes(
            result.get_status(),
            &[StatusProto_Code::OK, StatusProto_Code::NOT_FOUND],
        )?;
        Ok(result.get_schema().clone())
    }
    fn storage_info(&self, guard: &ReadWriteLockGuard<'_>) -> Result<StorageInfoProto> {
        self.throw_if_closed()?;
        let result = self.engine(guard).get_storage_info()?;
        check_success(result.get_status())?;
        Ok(result.get_storage_info().clone())
    }
    /// Original getRawStorageInfoProto for UserStorageInfo/pulled statistics;
    /// same read lock, closed check, native result and checked status.
    pub fn get_raw_storage_info(&self) -> Result<StorageInfoProto> {
        let _read = self.read_write_lock.read()?;
        self.storage_info(&_read)
    }
    /// Original getStorageInfoForPackage's namespace-based interpolation.
    /// Package/cache absence returns the real empty StorageInfo before Icing.
    pub fn storage_size_for_package(&self, package: &str) -> Result<i64> {
        let _read = self.read_write_lock.read()?;
        self.throw_if_closed()?;
        let databases = self.package_databases()?;
        let Some(databases) = databases.get(package) else { return Ok(0); };
        let mut wanted = StringSet::new();
        for database in databases.iter() {
            let prefix = prefix::create(package, database);
            let namespaces=lock(&self.fields).namespaces.get(&prefix);
            if let Some(namespaces)=namespaces{
                let size=namespaces.size();for index in 0..size{
                    let value=namespaces.value_at(index)?.expect("nonnull namespace producer");wanted.add((*value).clone());
                }
            }
        }
        if wanted.is_empty() {
            return Ok(0);
        }
        let storage = self.storage_info(&_read)?;
        if !storage.has_document_storage_info() {
            return Ok(0);
        }
        let document_storage = storage.get_document_storage_info();
        let total_documents = document_storage
            .get_num_alive_documents()
            .wrapping_add(document_storage.get_num_expired_documents());
        let total_size = storage.get_total_storage_size();
        if total_size == 0 || total_documents == 0 {
            return Ok(0);
        }
        let mut alive = 0i32;
        let mut expired = 0i32;
        for namespace in document_storage.get_namespace_storage_info() {
            if wanted.contains(namespace.get_namespace()) {
                if namespace.get_num_alive_documents() > 0 {
                    alive = alive.wrapping_add(namespace.get_num_alive_documents());
                }
                expired = expired.wrapping_add(namespace.get_num_expired_documents());
            }
        }
        Ok(
            (f64::from(alive.wrapping_add(expired)) / f64::from(total_documents)
                * total_size as f64) as i64,
        )
    }
    /// Original clearPackageData, using the actual schema-derived package map.
    pub fn clear_package_data(&self, package: &str) -> Result<()> {
        let _write = self.read_write_lock.write()?;
        self.throw_if_closed()?;
        let existing = self.package_databases()?;
        if !existing.contains_key(package) {
            return Ok(());
        }
        let mut wanted = StringSet::new();
        for name in existing.keys() {
            if name != package {
                wanted.add(name.to_owned());
            }
        }
        self.prune_package_data(&wanted)
    }
    /// Original unlock/removed-package prune. Native schema application must
    /// succeed before cache/Visibility partial removals; no separate engine.
    pub fn prune_package_data(&self, installed: &StringSet) -> Result<()> {
        let _write = self.read_write_lock.write()?;
        self.throw_if_closed()?;
        let packages = self.package_databases()?;
        if packages.keys().all(|package| installed.contains(package)) {
            return Ok(());
        }
        let existing = self.schema_proto(&_write)?;
        let mut schema = SchemaProto::new();
        for value in existing.get_types() {
            if installed.contains(prefix::package(value.get_schema_type())) {
                schema.mut_types().push(value.clone());
            }
        }
        let result = self.engine(&_write).set_schema(&schema, true)?;
        check_success(result.get_status())?;
        for (package, databases) in packages.iter() {
            if installed.contains(package) {
                continue;
            }
            {
                let mut fields = lock(&self.fields);
                fields.document_counts.remove(package);
                let tokens=fields.next_page_tokens.clone();drop(fields);tokens.remove(package)?;
            }
            for database in databases.iter() {
                let prefix = prefix::create(package, database);
                let (schemas, visibility) = {
                    let mut fields = lock(&self.fields);
                    let schemas = fields
                        .schemas
                        .remove(prefix.as_str())
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    (schemas, fields.visibility.clone())
                };
                if let Some(visibility) = visibility {
                    let mut names = StringSet::new();
                    for name in schemas.keys() {
                        names.add(name.to_owned());
                    }
                    visibility.remove_visibility(&names)?;
                }
                let namespaces=lock(&self.fields).namespaces.clone();namespaces.remove(&prefix)?;
            }
        }
        Ok(())
    }
    /// Original create/constructor: initialize the same engine and actual
    /// caches, reset only on checked AppSearchException, then VisibilityStore.
    /// No actual directory/schema recovery result is inferred from a probe.
    pub fn new(directory: &str, config: Arc<dyn Config>) -> Result<Arc<Self>> {
        Self::new_with_stats(directory, config, None, None)
    }
    /// Original nullable InitializeStats.Builder, shared with the actual
    /// per-user constructor and not synthesized from successful initialization.
    pub fn new_with_stats(
        directory: &str,
        config: Arc<dyn Config>,
        mut stats: Option<&mut stats::InitializeStats>,
        visibility_checker: Option<Arc<dyn VisibilityChecker>>,
    ) -> Result<Arc<Self>> {
        let owner = Arc::new(Self {
            read_write_lock: ReentrantReadWriteLock::new(),
            engine: UnsafeCell::new(None),
            fields: Mutex::new(Fields {
                schemas: ArrayMap::new(),
                namespaces: unsafe { StringMap::new() },
                document_counts: ArrayMap::new(),
                next_page_tokens: unsafe { StringMap::new() },
                visibility: None,
                optimize_interval_count: 0,
                closed: false,
            }),
            config,
            observers: observer::ObserverManager::new(),
            _visibility_checker: visibility_checker,
        });
        let _write = owner.read_write_lock.write()?;
        let options = owner.config.icing_options(directory)?;
        let engine = IcingSearchEngine::new(&options)?;
        unsafe {
            *owner.engine.get() = Some(engine);
        }
        let initialization = (|| {
            let initialized = owner.engine(&_write).initialize()?;
            if let Some(stats) = stats.as_deref_mut() {
                stats.status = status_result_code(initialized.get_status());
                stats.has_desync = false;
                stats.native = initialized.get_initialize_stats().clone();
            }
            check_success(initialized.get_status())?;
            let prepare_start = elapsed();
            let schema = owner.schema_proto(&_write)?;
            let namespaces = owner.engine(&_write).get_all_namespaces()?;
            let storage = owner.storage_info(&_write)?;
            if let Some(stats) = stats.as_deref_mut() {
                stats.status = status_result_code(namespaces.get_status());
                stats.prepare_cache = latency(prepare_start);
            }
            check_success(namespaces.get_status())?;
            for value in schema.get_types() {
                let prefix = prefix::get(value.get_schema_type())?.to_owned();
                lock(&owner.fields).add_schema(&prefix, value.clone());
            }
            for namespace in namespaces.get_namespaces() {
                let prefix = prefix::get(namespace)?.to_owned();
                let cache=lock(&owner.fields).namespaces.clone();
                Fields::add_namespace(&cache,&prefix,namespace.clone())?;
            }
            lock(&owner.fields).rebuild_document_counts(&storage);
            if let Some(stats) = stats.as_deref_mut() {
                stats.prepare_cache = latency(prepare_start);
            }
            Ok(())
        })();
        match initialization {
            Err(error @ Error::AppSearch(_)) => {
                log_exception(
                    6,
                    "Error initializing, resetting IcingSearchEngine.",
                    &error,
                )?;
                if let Some(stats) = stats.as_deref_mut() {
                    stats.status = error.result_code().expect("checked AppSearchException");
                }
                let result = owner.engine(&_write).reset()?;
                let mut fields = lock(&owner.fields);
                // Original reset commits these fields BEFORE status validation.
                fields.optimize_interval_count = 0;
                fields.schemas.clear();
                let namespaces=fields.namespaces.clone();drop(fields);namespaces.clear();
                let mut fields=lock(&owner.fields);fields.document_counts.clear();
                let tokens=fields.next_page_tokens.clone();drop(fields);tokens.clear();
                if let Some(stats) = stats.as_deref_mut() {
                    stats.has_reset = true;
                    stats.reset_status = status_result_code(result.get_status());
                }
                check_success(result.get_status())?;
            }
            Err(error) => return Err(error),
            Ok(()) => (),
        }
        let visibility_start = elapsed();
        let visibility = VisibilityStore::new(&owner)?;
        lock(&owner.fields).visibility = Some(visibility);
        if let Some(stats) = stats {
            stats.prepare_visibility = latency(visibility_start);
        }
        drop(_write);
        Ok(owner)
    }
    /// Original idempotent close. Checked persistence failure logs but skips
    /// nativeDestroy and mClosed commit; a foreign uncaught failure propagates.
    pub fn close(&self) -> Result<()> {
        let mut _write = self.read_write_lock.write()?;
        if lock(&self.fields).closed {
            return Ok(());
        }
        match self.persist(2) {
            Ok(()) => {
                self.with_write_engine(&mut _write, IcingSearchEngine::close);
                lock(&self.fields).closed = true;
                Ok(())
            }
            Err(error @ Error::AppSearch(_)) => {
                log_exception(5, "Error when closing AppSearchImpl.", &error)
            }
            Err(error) => Err(error),
        }
    }
    /// Original no-observer setSchema fast path. Current service has no
    /// registered AppSearch observer; its real empty constructor map is read.
    pub fn set_schema(
        &self,
        package: &str,
        database: &str,
        request: &SetSchemaRequest,
        visibility_documents: &[Arc<Document>],
    ) -> Result<InternalSetSchemaResponse> {
        self.set_schema_with_stats(package, database, request, visibility_documents, None)
    }
    /// Original nullable SetSchemaStats.Builder and its partial commit points.
    pub fn set_schema_with_stats(
        &self,
        package: &str,
        database: &str,
        request: &SetSchemaRequest,
        visibility_documents: &[Arc<Document>],
        mut stats: Option<&mut stats::SetSchemaStats>,
    ) -> Result<InternalSetSchemaResponse> {
        let lock_start = elapsed();
        let _write = self.read_write_lock.write()?;
        self.throw_if_closed()?;
        if let Some(stats) = stats.as_deref_mut() {
            stats.lock = latency(lock_start);
        }
        self.observers.require_no_observed_schema_change(package)?;
        let prefix = prefix::create(package, database);
        let rewrite_start = elapsed();
        let (rewritten, deleted, result) = {
            let mut existing = self.schema_proto(&_write)?;
            // SchemaTypeConfigProto is an owned immutable Native proto value;
            // Clone only copies its data and cannot call an Android callback.
            let incoming = unsafe { StringMap::new() };
            for schema in &request.schemas {
                let mut schema = converter::schema(schema, request.version)?;
                prefix::add_schema(&mut schema, &prefix);
                incoming
                    .put(schema.get_schema_type().to_owned(), schema)?;
            }
            let mut rewritten = ArrayMap::new();
            for entry in incoming.iter() {
                let (name, schema) = entry?;
                rewritten.insert(name, schema);
            }
            let mut deleted = StringSet::new();
            let mut index = 0;
            while index < existing.get_types().len() {
                let name = existing.get_types()[index].get_schema_type().to_owned();
                if let Some(replacement) = incoming.remove(&name)? {
                    existing.mut_types()[index] = replacement;
                } else if prefix::get(&name)? == prefix {
                    existing.mut_types().remove(index);
                    deleted.add(name);
                    continue;
                }
                index += 1;
            }
            for entry in incoming.iter() {
                let (_, schema) = entry?;
                existing.mut_types().push(schema);
            }
            if let Some(stats) = stats.as_deref_mut() {
                stats.rewrite = latency(rewrite_start);
            }
            let native_start = elapsed();
            let result = self
                .engine(&_write)
                .set_schema(&existing, request.force_override)?;
            if let Some(stats) = stats.as_deref_mut() {
                stats.native_latency = latency(native_start);
                stats.status = status_result_code(result.get_status());
                stats.native = result.clone();
            }
            (rewritten, deleted, result)
        };
        if let Err(error) = check_success(result.get_status()) {
            if error.result_code().is_some()
                && result.get_status().get_code() == StatusProto_Code::FAILED_PRECONDITION
                && !request.force_override
                && (!result.get_deleted_schema_types().is_empty()
                    || !result.get_incompatible_schema_types().is_empty())
            {
                let response = schema_response(&result, &prefix)?;
                let message = format!(
                    "Schema is incompatible.\n  Deleted types: {}\n  Incompatible types: {}",
                    java_set_string(&response.deleted_types),
                    java_set_string(&response.incompatible_types)
                );
                return Ok(InternalSetSchemaResponse {
                    success: false,
                    error_message: Some(message.to_utf16_vec()),
                    response: Arc::new(response),
                });
            }
            return Err(error);
        }
        let visibility_start = elapsed();
        let visibility = {
            let mut fields = lock(&self.fields);
            for (_, schema) in rewritten.iter() {
                fields.add_schema(&prefix, schema.clone());
            }
            if let Some(schemas) = fields.schemas.get_mut(prefix.as_str()) {
                for name in deleted.iter() {
                    schemas.remove(name);
                }
            }
            fields.visibility.clone()
        };
        if let Some(visibility) = visibility {
            let mut deprecated = StringSet::new();
            for name in rewritten.keys() {
                deprecated.add(name.clone());
            }
            let mut documents = Vec::with_capacity(visibility_documents.len());
            for document in visibility_documents {
                let name = format!(
                    "{prefix}{}",
                    native_framework::native_app_search_manager::model::proto_text(&document.id)
                );
                let mut prefixed_document = (**document).clone();
                prefixed_document.id = name.to_utf16_vec();
                documents.push(Arc::new(prefixed_document));
                deprecated.remove(&name);
            }
            for name in deleted.iter() {
                deprecated.add(name.to_owned());
            }
            visibility.remove_visibility(&deprecated)?;
            visibility.set_visibility(&documents)?;
        }
        if let Some(stats) = stats.as_deref_mut() {
            stats.visibility = latency(visibility_start);
        }
        let response_start = elapsed();
        let response = InternalSetSchemaResponse {
            success: true,
            error_message: None,
            response: Arc::new(schema_response(&result, &prefix)?),
        };
        if let Some(stats) = stats {
            stats.convert_response = latency(response_start);
        }
        Ok(response)
    }
    /// Original put: convert/prefix/check limits, engine put, commit derived
    /// count/namespace BEFORE checking status, then actual observer membership.
    pub fn put_document(
        &self,
        package: &str,
        database: &str,
        document: &Document,
        notify: bool,
    ) -> Result<()> {
        self.put_document_with_logger(package, database, document, notify, None)
    }
    /// Original nullable AppSearchLogger callback, evaluated after releasing the
    /// Icing write lock in the same putDocument finally, including body errors.
    pub fn put_document_with_logger(
        &self,
        package: &str,
        database: &str,
        document: &Document,
        notify: bool,
        logger: Option<&dyn stats::AppSearchLogger>,
    ) -> Result<()> {
        let mut stats = logger.map(|_| stats::PutDocumentStats {
            package: package.to_owned(),
            database: database.to_utf16_vec(),
            ..Default::default()
        });
        let total_start = elapsed();
        let result = self.put_document_inner(package, database, document, notify, stats.as_mut());
        // Inner's original write lock has been released before logStats,
        // including the throwIfClosed/limit/observer failure paths.
        if let (Some(stats), Some(logger)) = (stats.as_mut(), logger) {
            stats.total = latency(total_start);
            logger.log_put(stats)?;
        }
        result
    }
    fn put_document_inner(
        &self,
        package: &str,
        database: &str,
        document: &Document,
        notify: bool,
        stats: Option<&mut stats::PutDocumentStats>,
    ) -> Result<()> {
        let _write = self.read_write_lock.write()?;
        self.throw_if_closed()?;
        let generate_start = elapsed();
        let mut converted = converter::document(document);
        let generate_end = elapsed();
        let rewrite_start = elapsed();
        let prefix = prefix::create(package, database);
        prefix::add_document(&mut converted, &prefix);
        let rewrite_end = elapsed();
        let bytes = converted.compute_size();
        let max_bytes = self.config.max_document_size_bytes()?;
        if i64::from(bytes) > i64::from(max_bytes) {
            return Err(Error::app_search(5, Some(&format!("Document \"{}\" for package \"{package}\" serialized to {bytes} bytes, which exceeds limit of {} bytes",
                converted.get_uri(), self.config.max_document_size_bytes()?).to_utf16_vec())));
        }
        let mut count = lock(&self.fields)
            .document_counts
            .get(package)
            .copied()
            .unwrap_or(0)
            .wrapping_add(1);
        if count > self.config.max_document_count()? {
            let storage = self.storage_info(&_write)?;
            let mut fields = lock(&self.fields);
            fields.rebuild_document_counts(&storage);
            count = fields
                .document_counts
                .get(package)
                .copied()
                .unwrap_or(0)
                .wrapping_add(1);
        }
        if count > self.config.max_document_count()? {
            return Err(Error::app_search(5, Some(&format!("Package \"{package}\" exceeded limit of {} documents. Some documents must be removed to index additional ones.",
                self.config.max_document_count()?).to_utf16_vec())));
        }
        let result = self.engine(&_write).put(&converted)?;
        let cache=lock(&self.fields).namespaces.clone();
        Fields::add_namespace(&cache,&prefix,converted.get_namespace().to_owned())?;
        let mut fields = lock(&self.fields);
        fields.document_counts.insert(package.to_owned(), count);
        drop(fields);
        if let Some(stats) = stats {
            stats.status = status_result_code(result.get_status());
            stats.generate = generate_end.wrapping_sub(generate_start) as i32;
            stats.rewrite = rewrite_end.wrapping_sub(rewrite_start) as i32;
            stats.native = result.get_put_document_stats().clone();
        }
        check_success(result.get_status())?;
        if notify {
            self.observers
                .on_document_change(package, database, document)?;
        }
        Ok(())
    }
    /// Original getDocument with the actually selected empty projection map.
    /// Real native NOT_FOUND differs from a successful null/document absence.
    pub fn get_document(
        &self,
        package: &str,
        database: &str,
        namespace: &str,
        id: &str,
    ) -> Result<Arc<Document>> {
        let _read = self.read_write_lock.read()?;
        let prefix = prefix::create(package, database);
        self.throw_if_closed()?;
        let result = self.engine(&_read).get(
            &format!("{prefix}{namespace}"),
            id,
            &native_icing_proto::search::GetResultSpecProto::new(),
        )?;
        check_success(result.get_status())?;
        let mut document = result.get_document().clone();
        prefix::remove_document(&mut document)?;
        let schemas = lock(&self.fields)
            .schemas
            .get(prefix.as_str())
            .cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        converter::generic_document(&document, &prefix, |name| schemas.get(name).cloned())
    }
    /// Original getDocument with the selected request's actual projection map.
    /// Prefix wildcard remains unprefixed; each path list keeps builder order.
    pub fn get_document_with_projections(
        &self,
        package: &str,
        database: &str,
        namespace: &[u16],
        id: &[u16],
        projections: &[(Vec<u16>, Vec<Vec<u16>>)],
    ) -> Result<Arc<Document>> {
        let _read = self.read_write_lock.read()?;
        self.throw_if_closed()?;
        let prefix = prefix::create(package, database);
        let mut spec = native_icing_proto::search::GetResultSpecProto::new();
        for (schema, paths) in projections {
            let schema = native_framework::native_app_search_manager::model::proto_text(schema);
            let mut mask = native_icing_proto::search::TypePropertyMask::new();
            mask.set_schema_type(if schema == "*" {
                schema
            } else {
                format!("{prefix}{schema}")
            });
            for path in paths {
                mask.mut_paths()
                    .push(native_framework::native_app_search_manager::model::proto_text(path));
            }
            spec.mut_type_property_masks().push(mask);
        }
        let mut prefixed_namespace = prefix.to_utf16_vec();
        prefixed_namespace.extend_from_slice(namespace);
        let result = self
            .engine(&_read)
            .get_utf16(&prefixed_namespace, id, &spec)?;
        check_success(result.get_status())?;
        let mut document = result.get_document().clone();
        prefix::remove_document(&mut document)?;
        let schemas = lock(&self.fields)
            .schemas
            .get(prefix.as_str())
            .cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        converter::generic_document(&document, &prefix, |name| schemas.get(name).cloned())
    }
    /// Original remove-by-id from retained String units. Current real Contacts
    /// callers register no AppSearch document observer; positive observer support
    /// remains explicit in that same ObserverManager owner, not synthesized here.
    pub fn remove_document_utf16(
        &self,
        package: &str,
        database: &str,
        namespace: &[u16],
        id: &[u16],
    ) -> Result<()> {
        let _write = self.read_write_lock.write()?;
        self.throw_if_closed()?;
        self.observers.require_no_observed_removal(package)?;
        let mut prefixed_namespace = prefix::create(package, database)
            .to_utf16_vec();
        prefixed_namespace.extend_from_slice(namespace);
        let result = self.engine(&_write).delete_utf16(&prefixed_namespace, id)?;
        check_success(result.get_status())?;
        let mut fields = lock(&self.fields);
        if let Some(count) = fields.document_counts.get_mut(package) {
            *count = count.wrapping_sub(1).max(0);
        }
        Ok(())
    }
    /// Original explicit remove used by Visibility and Contacts reconciliation.
    pub fn remove_document(
        &self,
        package: &str,
        database: &str,
        namespace: &str,
        id: &str,
    ) -> Result<()> {
        let _write = self.read_write_lock.write()?;
        self.throw_if_closed()?;
        self.observers.require_no_observed_removal(package)?;
        let result = self.engine(&_write).delete(
            &format!("{}{namespace}", prefix::create(package, database)),
            id,
        )?;
        check_success(result.get_status())?;
        let mut fields = lock(&self.fields);
        if let Some(count) = fields.document_counts.get_mut(package) {
            *count = count.wrapping_sub(1).max(0);
        }
        Ok(())
    }
    /// Original removeByQuery for the immutable no-JoinSpec client path.
    /// Actual cached filters determine an empty database; otherwise only Icing
    /// executes deletion under this same original write lock.
    pub fn remove_by_query(&self, package: &str, database: &str, query: &[u16],
        spec: &native_framework::native_app_search_manager::model::SearchSpec) -> Result<()> {
        let _write=self.read_write_lock.write()?;
        self.throw_if_closed()?;
        let package_units=package.to_utf16_vec();
        if !spec.packages.is_empty() && !spec.packages.contains(&package_units) { return Ok(()); }
        let prefix=prefix::create(package,database);
        let (namespaces,schemas)={
            let fields=lock(&self.fields);
            let Some(namespaces)=fields.namespaces.get(&prefix) else{return Ok(())};
            let names=fields.schemas.get(&prefix).map(|values|values.keys().cloned().collect::<Vec<_>>());
            (namespaces,names)
        };
        let schema_names=schemas;
        let schemas=string_elements();
        if let Some(names)=schema_names{for name in names{schemas.add(Some(Arc::new(name)))?;}}
        let Some(search)=converter::search_spec(query,spec,&prefix,&namespaces,&schemas,
            ||self.config.use_read_only_search())? else { return Ok(()); };
        // Current actual service clients install no observer. A future observed
        // removal remains an explicit owner gap instead of false notification.
        self.observers.require_no_observed_removal(package)?;
        let result=self.engine(&_write).delete_by_query(&search,false)?;
        check_codes(result.get_status(),&[StatusProto_Code::OK,StatusProto_Code::NOT_FOUND])?;
        let deleted=result.get_delete_by_query_stats().get_num_documents_deleted();
        if deleted>0 {
            if let Some(count)=lock(&self.fields).document_counts.get_mut(package) {
                *count=count.wrapping_sub(deleted).max(0);
            }
        }
        Ok(())
    }
    /// Original persist LITE=1/FULL=2 invokes the sole CPP engine.
    pub fn persist(&self, persist_type: i32) -> Result<()> {
        let _write = self.read_write_lock.write()?;
        self.throw_if_closed()?;
        let result = self.engine(&_write).persist(persist_type)?;
        check_success(result.get_status())
    }
    /// Original schema cache traversal used to restore Visibility documents.
    pub fn all_prefixed_schema_types(&self) -> Result<Vec<String>> {
        let _read = self.read_write_lock.read()?;
        Ok(lock(&self.fields)
            .schemas
            .values()
            .flat_map(|schemas| schemas.keys().cloned())
            .collect())
    }
    pub(crate) fn own_schema(
        &self,
        package: &str,
        database: &str,
    ) -> Result<(i32, Vec<SchemaTypeConfigProto>)> {
        let _read = self.read_write_lock.read()?;
        self.throw_if_closed()?;
        let prefix = prefix::create(package, database);
        let schemas = self.schema_proto(&_read)?;
        let mut version = 0;
        let mut types = Vec::new();
        for schema in schemas.get_types() {
            if prefix::get(schema.get_schema_type())? == prefix {
                version = schema.get_version();
                types.push(schema.clone());
            }
        }
        Ok((version, types))
    }
    pub(crate) fn package_databases(&self) -> Result<ArrayMap<String, StringSet>> {
        let _read = self.read_write_lock.read()?;
        let mut result: ArrayMap<String, StringSet> = ArrayMap::new();
        let prefixes: Vec<_> = lock(&self.fields).schemas.keys().cloned().collect();
        for prefix in &prefixes {
            let package = prefix::package(prefix);
            let database = prefix::database(prefix)?;
            if !result.contains_key(package) {
                result.insert(package.to_owned(), StringSet::new());
            }
            result
                .get_mut(package)
                .expect("original inserted database set")
                .add(database.to_owned());
        }
        Ok(result)
    }
    /// Original accumulated mutation count. At 100, getOptimizeInfo status is
    /// checked BEFORE resetting count, then the original configured strategy.
    pub fn check_for_optimize(&self, mutation_size: i32) -> Result<()> {
        self.check_for_optimize_with_stats(mutation_size, None)
    }
    /// Original mutation-count overload with the same optional stats builder.
    pub fn check_for_optimize_with_stats(
        &self,
        mutation_size: i32,
        stats: Option<&mut stats::OptimizeStats>,
    ) -> Result<()> {
        let _write = self.read_write_lock.write()?;
        let mut fields = lock(&self.fields);
        fields.optimize_interval_count = fields.optimize_interval_count.wrapping_add(mutation_size);
        if fields.optimize_interval_count < 100 {
            return Ok(());
        }
        drop(fields);
        self.check_for_optimize_now_with_stats(stats)
    }
    /// Original immediate optimization check at instance initialization.
    pub fn check_for_optimize_now(&self) -> Result<()> {
        self.check_for_optimize_now_with_stats(None)
    }
    /// Original native optimize measurement commit before status checking.
    pub fn check_for_optimize_now_with_stats(
        &self,
        stats: Option<&mut stats::OptimizeStats>,
    ) -> Result<()> {
        let _write = self.read_write_lock.write()?;
        self.throw_if_closed()?;
        let info = self.engine(&_write).get_optimize_info()?;
        check_success(info.get_status())?;
        lock(&self.fields).optimize_interval_count = 0;
        if self.config.should_optimize(&info)? {
            let result = self.engine(&_write).optimize()?;
            if let Some(stats) = stats {
                stats.status = status_result_code(result.get_status());
                stats.native = result.get_optimize_stats().clone();
            }
            check_success(result.get_status())?;
        }
        Ok(())
    }
    /// Original observer dispatch is distinct from the I/O lock. No observer
    /// registration is manufactured for this actual Service method cohort.
    pub fn dispatch_change_notifications(&self) -> Result<()> {
        self.observers.dispatch()
    }
}
fn elapsed() -> i64 {
    native_framework::native_system_clock_client::elapsed_realtime()
}
fn latency(start: i64) -> i32 {
    elapsed().wrapping_sub(start) as i32
}
fn status_result_code(status: &StatusProto) -> i32 {
    match status.get_code() {
        StatusProto_Code::OK => 0,
        StatusProto_Code::OUT_OF_SPACE => 5,
        StatusProto_Code::INTERNAL => 2,
        StatusProto_Code::UNKNOWN => 1,
        StatusProto_Code::NOT_FOUND => 6,
        StatusProto_Code::INVALID_ARGUMENT => 3,
        other => {
            native_log_output::error_record(
                0,
                "AppSearchResultCodeToPr",
                &format!(
            "Cannot convert IcingSearchEngine status code: {other:?} to AppSearchResultCode."),
            );
            2
        }
    }
}
impl Fields {
    fn add_schema(&mut self, prefix: &str, schema: SchemaTypeConfigProto) {
        if !self.schemas.contains_key(prefix) {
            self.schemas.insert(prefix.to_owned(), ArrayMap::new());
        }
        self.schemas
            .get_mut(prefix)
            .expect("original inserted schema map")
            .insert(schema.get_schema_type().to_owned(), schema);
    }
    fn add_namespace(cache:&StringMap<StringElements>,prefix:&str,namespace:String)->std::result::Result<(),CallbackFailure>{
        if cache.get(prefix).is_none(){cache.put(prefix.to_owned(),string_elements())?;}
        cache.get(prefix).expect("original inserted namespace Set").add(Some(Arc::new(namespace)))?;Ok(())
    }
    fn rebuild_document_counts(&mut self, storage: &StorageInfoProto) {
        self.document_counts.clear();
        for namespace in storage
            .get_document_storage_info()
            .get_namespace_storage_info()
        {
            let package = prefix::package(namespace.get_namespace());
            let count = self
                .document_counts
                .get(package)
                .copied()
                .unwrap_or(0)
                .wrapping_add(namespace.get_num_alive_documents());
            self.document_counts.insert(package.to_owned(), count);
        }
    }
}
fn check_success(status: &StatusProto) -> Result<()> {
    check_codes(status, &[StatusProto_Code::OK])
}
fn check_codes(status: &StatusProto, codes: &[StatusProto_Code]) -> Result<()> {
    if codes.contains(&status.get_code()) {
        return Ok(());
    }
    if status.get_code() == StatusProto_Code::WARNING_DATA_LOSS {
        native_log_output::warning_record(
            0,
            "AppSearchImpl",
            &format!("Encountered WARNING_DATA_LOSS: {}", status.get_message()),
        );
        return Ok(());
    }
    let code = match status.get_code() {
        StatusProto_Code::OUT_OF_SPACE => 5,
        StatusProto_Code::INTERNAL => 2,
        StatusProto_Code::UNKNOWN => 1,
        StatusProto_Code::NOT_FOUND => 6,
        StatusProto_Code::INVALID_ARGUMENT => 3,
        other => {
            native_log_output::error_record(
                0,
                "AppSearchResultCodeToPr",
                &format!(
                "Cannot convert IcingSearchEngine status code: {other:?} to AppSearchResultCode."),
            );
            2
        }
    };
    Err(Error::app_search(
        code,
        Some(&status.get_message().to_utf16_vec()),
    ))
}
fn schema_response(
    result: &native_icing_proto::schema::SetSchemaResultProto,
    prefix: &str,
) -> Result<SetSchemaResponse> {
    let convert = |values: &[String]| -> Result<Vec<Vec<u16>>> {
        let mut result = StringSet::new();
        for value in values {
            let value = value.get(prefix.len()..).ok_or_else(|| Error::Other(CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::InvalidData,
                    "NativeBoundary: original engine returned a schema type shorter than the requested prefix"))))?;
            result.add(value.to_owned());
        }
        Ok(result
            .iter()
            .map(|value| value.to_utf16_vec())
            .collect())
    };
    Ok(SetSchemaResponse {
        deleted_types: convert(result.get_deleted_schema_types())?,
        incompatible_types: convert(result.get_incompatible_schema_types())?,
    })
}
fn java_set_string(values: &[Vec<u16>]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(|value| String::from_utf16_lossy(value))
            .collect::<Vec<_>>()
            .join(", ")
    )
}
fn log_exception(priority: i32, message: &str, error: &Error) -> Result<()> {
    let failure = error.failure();
    let readout = native_throwable_sdk::borrowed_readout(&failure)
        .ok_or_else(|| Error::Other(failure.clone()))?;
    unsafe {
        native_log_output::write_exception_utf16(
            0,
            priority,
            &"AppSearchImpl".to_utf16_vec(),
            &message.to_utf16_vec(),
            readout,
        )
        .map(|_| ())
        .map_err(Error::Other)
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/modules/AppSearch/service/java/com/android/server/appsearch/stats/PlatformLogger.java
// Copyright (C) 2021 The Android Open Source Project

//! Original PlatformLogger's per-user sampling, UID cache, API deque and atoms.
//! Icing's measured results are consumed directly. StatsEvent retains the
//! original framework-statsd owner; Conscrypt's mature libcrypto supplies MD5.
use crate::config::FrameworkAppSearchConfig;
use native_appsearch_localstorage::stats::{
    self, InitializeStats, OptimizeStats, PutDocumentStats, SetSchemaStats,
};
use native_framework::JavaRandom;
use native_framework::{
    native_array_map::ArrayMap, native_context_impl::NativeApplicationContext,
    native_monitor_client::Monitor,
};
use native_framework::native_stats_event_types::Builder;
use native_handler_runtime::CallbackFailure;
use protobuf::ProtobufEnum;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard},
};
type Result<T> = std::result::Result<T, CallbackFailure>;
fn lock<T>(v: &Mutex<T>) -> MutexGuard<'_, T> {
    v.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn elapsed() -> i64 {
    native_framework::native_system_clock_client::elapsed_realtime()
}
extern "C" {
    fn MD5(bytes: *const u8, size: usize, digest: *mut u8) -> *mut u8;
}
fn database_hash(database: Option<&[u16]>) -> i32 {
    let Some(database) = database else { return -1; };
    let bytes = native_framework::native_app_search_manager::model::proto_text(database);
    let mut digest = [0u8; 16];
    // Original platform Conscrypt MD5/UTF-8 are present, not a new algorithm
    // registry. Java's malformed-surrogate replacement is the same '?' here.
    unsafe {
        MD5(bytes.as_ptr(), bytes.len(), digest.as_mut_ptr());
    }
    i32::from_be_bytes([digest[12], digest[13], digest[14], digest[15]])
}
#[derive(Clone, Default)]
/// Original CallStats owner/value for the selected AppSearch path.
pub struct CallStats {
    /// Original package field.
    pub package: Option<String>,
    /// Original database field.
    pub database: Option<Vec<u16>>,
    /// Original status field.
    pub status: i32,
    /// Original total field.
    pub total: i32,
    /// Original kind field.
    pub kind: i32,
    /// Original binder latency field.
    pub binder_latency: i32,
    /// Original successes field.
    pub successes: i32,
    /// Original failures field.
    pub failures: i32,
}
#[derive(Clone)]
/// Original ApiCallRecord owner/value for the selected AppSearch path.
pub struct ApiCallRecord {
    /// Original time field.
    pub time: i64,
    /// Original kind field.
    pub kind: i32,
    /// Original package field.
    pub package: Option<String>,
    /// Original database field.
    pub database: Option<Vec<u16>>,
    /// Original status field.
    pub status: i32,
    /// Original total field.
    pub total: i32,
}
struct Fields {
    skipped: BTreeMap<i32, i32>,
    uids: ArrayMap<String, i32>,
    last_push: i64,
    calls: VecDeque<ApiCallRecord>,
}
/// Original PlatformLogger owner/value for the selected AppSearch path.
pub struct PlatformLogger {
    context: NativeApplicationContext,
    config: Arc<FrameworkAppSearchConfig>,
    rng: JavaRandom,
    monitor: Monitor,
    fields: Mutex<Fields>,
}
impl PlatformLogger {
    /// Original new operation on this owner's actual fields/objects.
    pub fn new(
        context: NativeApplicationContext,
        config: Arc<FrameworkAppSearchConfig>,
    ) -> Arc<Self> {
        // Original field initializers run before constructor's Context/config
        // assignment; this is the original CoreOj Random allocation/seed.
        let rng = JavaRandom::new_default();
        Arc::new(Self {
            context,
            config,
            rng,
            monitor: Monitor::new(),
            fields: Mutex::new(Fields {
                skipped: BTreeMap::new(),
                uids: ArrayMap::new(),
                last_push: 0,
                calls: VecDeque::new(),
            }),
        })
    }
    fn interval(&self, kind: i32) -> Result<i32> {
        match kind {
            3 | 4 | 5 | 13 => self
                .config
                .sampling_interval("sampling_interval_for_batch_call_stats"),
            6 => self
                .config
                .sampling_interval("sampling_interval_for_put_document_stats"),
            1 => self
                .config
                .sampling_interval("sampling_interval_for_initialize_stats"),
            9 => self
                .config
                .sampling_interval("sampling_interval_for_search_stats"),
            12 => self
                .config
                .sampling_interval("sampling_interval_for_global_search_stats"),
            10 => self
                .config
                .sampling_interval("sampling_interval_for_optimize_stats"),
            _ => self.config.int("sampling_interval_default", 10),
        }
    }
    fn should_log(&self, kind: i32) -> Result<bool> {
        let interval = self.interval(kind)?;
        if interval <= 0 || self.rng.next_int(interval)? != 0 {
            return Ok(false);
        }
        let now = elapsed();
        let minimum = self
            .config
            .long("min_time_interval_between_samples_millis", 50)?;
        let mut fields = lock(&self.fields);
        if fields.last_push > now.wrapping_sub(minimum) {
            let count = fields
                .skipped
                .get(&kind)
                .copied()
                .unwrap_or(0)
                .wrapping_add(1);
            fields.skipped.insert(kind, count);
            return Ok(false);
        }
        Ok(true)
    }
    fn extra(&self, package: Option<&str>, kind: i32) -> Result<(i32, i32, i32)> {
        let uid = match package {
            None => -1,
            Some(package) => {
                let cached = lock(&self.fields).uids.get(package).copied();
                match cached {
                    Some(uid) => uid,
                    None => {
                        let manager = self
                            .context
                            .package_manager()
                            .map_err(native_binder_failure_sdk::status_to_callback_failure)?
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        let uid = manager.appsearch_package_uid(package)?.unwrap_or(-1);
                        if uid != -1 {
                            lock(&self.fields).uids.insert(package.to_owned(), uid);
                        }
                        uid
                    }
                }
            }
        };
        let interval = self.interval(kind)?; // original live second read
        let mut fields = lock(&self.fields);
        let skipped = fields.skipped.get(&kind).copied().unwrap_or(0);
        fields.skipped.insert(kind, 0);
        Ok((interval, skipped, uid))
    }
    fn trim(&self) -> Result<()> {
        let capacity = self.config.int("api_call_stats_limit", 0)?;
        let mut fields = lock(&self.fields);
        if capacity <= 0 {
            fields.calls.clear();
        } else {
            while fields.calls.len() > capacity as usize {
                fields.calls.pop_front();
            }
        }
        Ok(())
    }
    fn record(
        &self,
        kind: i32,
        package: Option<&str>,
        database: Option<&[u16]>,
        status: i32,
        total: i32,
    ) -> Result<()> {
        if self.config.int("api_call_stats_limit", 0)? > 0 {
            let value = ApiCallRecord {
                time: elapsed(),
                kind,
                package: package.map(str::to_owned),
                database: database.map(<[u16]>::to_vec),
                status,
                total,
            };
            lock(&self.fields).calls.push_back(value);
            self.trim()?;
        } else {
            lock(&self.fields).calls.clear();
        }
        Ok(())
    }
    fn atom(&self, id: i32, kind: i32, package: Option<&str>, uid: bool) -> Result<Builder> {
        lock(&self.fields).last_push = elapsed();
        let (interval, skipped, package_uid) = self.extra(package, kind)?;
        let mut builder = Builder::new(id);
        builder.write_int(interval).write_int(skipped);
        if uid {
            builder.write_int(package_uid).add_bool_annotation(1, true);
        }
        Ok(builder)
    }
    /// Original log call operation on this owner's actual fields/objects.
    pub fn log_call(&self, stats: &CallStats) -> Result<()> {
        let _monitor = self.monitor.enter();
        self.record(
            stats.kind,
            stats.package.as_deref(),
            stats.database.as_deref(),
            stats.status,
            stats.total,
        )?;
        if !self.should_log(stats.kind)? {
            return Ok(());
        }
        let mut atom = self.atom(347, stats.kind, stats.package.as_deref(), true)?;
        for value in [
            database_hash(stats.database.as_deref()),
            stats.status,
            stats.total,
            stats.kind,
            stats.binder_latency,
            stats.successes,
            stats.failures,
            1,
        ] {
            atom.write_int(value);
        }
        atom.write();
        Ok(())
    }
    /// Original log initialize operation on this owner's actual fields/objects.
    pub fn log_initialize(&self, stats: &InitializeStats) -> Result<()> {
        let _monitor = self.monitor.enter();
        if !self.should_log(1)? {
            return Ok(());
        }
        let mut atom = self.atom(371, 1, None, true)?;
        atom.write_int(stats.status)
            .write_int(stats.total)
            .write_boolean(stats.has_desync)
            .write_int(stats.prepare_cache)
            .write_int(stats.prepare_visibility);
        let native = &stats.native;
        for value in [
            native.get_latency_ms(),
            native.get_document_store_recovery_cause().value(),
            native.get_index_restoration_cause().value(),
            native.get_schema_store_recovery_cause().value(),
            native.get_document_store_recovery_latency_ms(),
            native.get_index_restoration_latency_ms(),
            native.get_schema_store_recovery_latency_ms(),
            native.get_document_store_data_status().value(),
            native.get_num_documents(),
            native.get_num_schema_types(),
        ] {
            atom.write_int(value);
        }
        atom.write_boolean(stats.has_reset)
            .write_int(stats.reset_status);
        atom.write();
        Ok(())
    }
    /// Original log schema operation on this owner's actual fields/objects.
    pub fn log_schema(&self, stats: &SetSchemaStats) -> Result<()> {
        let _monitor = self.monitor.enter();
        if !self.should_log(2)? {
            return Ok(());
        }
        let mut atom = self.atom(385, 2, Some(&stats.package), true)?;
        let native = &stats.native;
        for value in [
            database_hash(Some(&stats.database)),
            stats.status,
            stats.total,
            native.get_new_schema_types().len() as i32,
            native.get_deleted_schema_types().len() as i32,
            native.get_fully_compatible_changed_schema_types().len() as i32,
            native.get_index_incompatible_changed_schema_types().len() as i32,
            native.get_incompatible_schema_types().len() as i32,
            stats.verify,
            stats.executor,
            stats.rebuild,
            stats.lock,
            stats.rewrite,
            stats.native_latency,
            stats.visibility,
            stats.dispatch,
            stats.optimize,
        ] {
            atom.write_int(value);
        }
        atom.write_boolean(stats.observed)
            .write_int(stats.old_schema)
            .write_int(stats.observers)
            .write_int(stats.notifications)
            .write_int(stats.migration_call_type);
        atom.write();
        Ok(())
    }
    /// Original log optimize operation on this owner's actual fields/objects.
    pub fn log_optimize(&self, stats: &OptimizeStats) -> Result<()> {
        let _monitor = self.monitor.enter();
        self.record(10, None, None, stats.status, stats.total)?;
        if !self.should_log(10)? {
            return Ok(());
        }
        let mut atom = self.atom(383, 10, None, false)?;
        let native = &stats.native;
        for value in [
            stats.status,
            stats.total,
            native.get_latency_ms(),
            native.get_document_store_optimize_latency_ms(),
            native.get_index_restoration_latency_ms(),
            native.get_num_original_documents(),
            native.get_num_deleted_documents(),
            native.get_num_expired_documents(),
        ] {
            atom.write_int(value);
        }
        atom.write_long(native.get_storage_size_before())
            .write_long(native.get_storage_size_after())
            .write_long(native.get_time_since_last_optimize_ms());
        atom.write();
        Ok(())
    }
    /// Original remove cached uid operation on this owner's actual fields/objects.
    pub fn remove_cached_uid(&self, package: &str) -> i32 {
        let _monitor = self.monitor.enter();
        lock(&self.fields).uids.remove(package).unwrap_or(-1)
    }
    /// Original last calls operation on this owner's actual fields/objects.
    pub fn last_calls(&self) -> Result<Vec<ApiCallRecord>> {
        let _monitor = self.monitor.enter();
        self.trim()?;
        Ok(lock(&self.fields).calls.iter().cloned().collect())
    }
}
impl stats::AppSearchLogger for PlatformLogger {
    fn log_put(&self, stats: &PutDocumentStats) -> Result<()> {
        let _monitor = self.monitor.enter();
        if !self.should_log(6)? {
            return Ok(());
        }
        let mut atom = self.atom(348, 6, Some(&stats.package), true)?;
        let native = &stats.native;
        for value in [
            database_hash(Some(&stats.database)),
            stats.status,
            stats.total,
            stats.generate,
            stats.rewrite,
            native.get_latency_ms(),
            native.get_document_store_latency_ms(),
            native.get_index_latency_ms(),
            native.get_index_merge_latency_ms(),
            native.get_document_size(),
            native.get_tokenization_stats().get_num_tokens_indexed(),
        ] {
            atom.write_int(value);
        }
        atom.write_boolean(false); // original deprecated exceeded-max-tokens field
        atom.write();
        Ok(())
    }
}

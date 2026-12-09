// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/modules/AppSearch/service/java/com/android/server/appsearch/stats/StatsCollector.java
// Copyright (C) 2021 The Android Open Source Project

//! Original StatsCollector class singleton, boot1000 registration and storage
//! pull callback. The same shared AppSearch executor and Framework StatsManager
//! perform scheduling, Binder identity, resultReceiver and encoder ownership.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{executors::ExecutorService, user_instance::AppSearchUserInstanceManager};
use native_framework::{
    native_context_impl::{NativeApplicationContext, NativeContextStatsManager},
    native_monitor_client::Monitor,
};
use native_handler_runtime::CallbackFailure;
use native_icing_proto::storage::{
    DocumentStorageInfoProto, IndexStorageInfoProto, SchemaStoreStorageInfoProto, StorageInfoProto,
};
use native_framework::native_stats_event_types::Builder;
use native_framework::native_stats_manager::{
    PullAtomWork, ScheduleOutcome, StatsEvent, StatsPullAtomCallback, StatsPullExecutor,
};
use once_cell::sync::OnceCell;
use protobuf::Message;
use std::sync::{Arc, Mutex, MutexGuard};
type Result<T> = std::result::Result<T, CallbackFailure>;
const ATOM: i32 = 10116;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// Original StatsCollector owner/value for the selected AppSearch path.
pub(crate) struct StatsCollector {
    manager: NativeContextStatsManager,
}
impl StatsCollector {
    /// Original get instance operation on this owner's actual fields/objects.
    pub(crate) fn get_instance(
        context: &NativeApplicationContext,
        executor: Arc<ExecutorService>,
    ) -> Result<Arc<Self>> {
        static MONITOR: OnceCell<Monitor> = OnceCell::new();
        static VALUE: Mutex<Option<Arc<StatsCollector>>> = Mutex::new(None);
        if let Some(value) = lock(&VALUE).clone() {
            return Ok(value);
        }
        let _monitor = MONITOR.get_or_init(Monitor::new).enter();
        if let Some(value) = lock(&VALUE).clone() {
            return Ok(value);
        }
        // This is the actual concrete System Context getter: its original
        // CachedServiceFetcher always constructs StatsManager, not null. It
        // performs no service lookup until the following registration call.
        let manager = context
            .stats_manager()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let value = Arc::new(Self { manager });
        value
            .manager
            .set_pull_atom_callback_queued(
                ATOM,
                None,
                Arc::new(PullExecutor(executor)),
                value.clone(),
            )
            .map_err(native_framework::native_stats_manager::Error::into_callback_failure)?;
        // A registration exception leaves a possibly escaped same callback,
        // but does not assign the class singleton or clear the cached proxy.
        *lock(&VALUE) = Some(value.clone());
        Ok(value)
    }
    fn pull(&self, atom: i32, events: &mut Vec<StatsEvent>) -> Result<i32> {
        if atom != ATOM {
            crate::config::log(
                6,
                "AppSearchStatsCollector",
                &format!("unexpected atom ID {atom}"),
            )?;
            return Ok(1);
        }
        let manager = AppSearchUserInstanceManager::get_instance();
        for user in manager.users() {
            let body = (|| {
                let instance = manager.get(user)?;
                let storage = instance
                    .backend
                    .get_raw_storage_info()
                    .map_err(|error| error.failure())?;
                events.push(event(user, &storage)?);
                Ok(())
            })();
            if let Err(error) = body {
                let view =
                    native_throwable_sdk::borrowed_readout(&error).ok_or_else(|| error.clone())?;
                unsafe {
                    native_log_output::write_exception_utf16(
                        0,
                        6,
                        &"AppSearchStatsCollector".to_utf16_vec(),
                        &format!("Failed to pull the storage info for user UserHandle{{{user}}}")
                            .to_utf16_vec(),
                        view,
                    )?;
                }
            }
        }
        Ok(if events.is_empty() { 1 } else { 0 })
    }
}
impl StatsPullAtomCallback for StatsCollector {
    fn on_pull_atom(&self, atom: i32, events: &mut Vec<StatsEvent>) -> binder::Result<i32> {
        self.pull(atom, events)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
}
struct PullExecutor(Arc<ExecutorService>);
impl StatsPullExecutor for PullExecutor {
    fn execute(&self, work: PullAtomWork) -> ScheduleOutcome {
        // Existing queued work is consumed once. Mutex is only its short
        // ownership transfer, never held over the actual callback/delivery.
        let work = Mutex::new(Some(work));
        match self.0.execute(Box::new(move || {
            let work = lock(&work)
                .take()
                .expect("same original pull Runnable executes once");
            let completed = work.run();
            if completed.is_normal() {
                Ok(())
            } else {
                Err(unsafe { CallbackFailure::from_uncaught(completed.clone_failure()) })
            }
        })) {
            Ok(()) => ScheduleOutcome::Accepted,
            Err(error) => ScheduleOutcome::Thrown(match error.uncaught() {
                Some(original) => original,
                None => error.into_future_completion().clone_failure(),
            }),
        }
    }
}
fn encode<T: Message>(proto: &T) -> Result<Vec<u8>> {
    // These original projected protos contain only known optional scalar
    // fields and a memory-only output, no InputStream/parser operation.
    proto.write_to_bytes().map_err(CallbackFailure::new)
}
fn event(user: i32, storage: &StorageInfoProto) -> Result<StatsEvent> {
    let source = storage.get_document_storage_info();
    let mut document = DocumentStorageInfoProto::new();
    document.set_num_alive_documents(source.get_num_alive_documents());
    document.set_num_deleted_documents(source.get_num_deleted_documents());
    document.set_num_expired_documents(source.get_num_expired_documents());
    document.set_document_store_size(source.get_document_store_size());
    document.set_document_log_size(source.get_document_log_size());
    document.set_key_mapper_size(source.get_key_mapper_size());
    document.set_document_id_mapper_size(source.get_document_id_mapper_size());
    document.set_score_cache_size(source.get_score_cache_size());
    document.set_filter_cache_size(source.get_filter_cache_size());
    document.set_corpus_mapper_size(source.get_corpus_mapper_size());
    document.set_corpus_score_cache_size(source.get_corpus_score_cache_size());
    document.set_namespace_id_mapper_size(source.get_namespace_id_mapper_size());
    document.set_num_namespaces(source.get_num_namespaces());
    let document = encode(&document)?;
    let source = storage.get_schema_store_storage_info();
    let mut schema = SchemaStoreStorageInfoProto::new();
    schema.set_schema_store_size(source.get_schema_store_size());
    schema.set_num_schema_types(source.get_num_schema_types());
    schema.set_num_total_sections(source.get_num_total_sections());
    schema
        .set_num_schema_types_sections_exhausted(source.get_num_schema_types_sections_exhausted());
    let schema = encode(&schema)?;
    let source = storage.get_index_storage_info();
    let mut index = IndexStorageInfoProto::new();
    index.set_index_size(source.get_index_size());
    index.set_lite_index_lexicon_size(source.get_lite_index_lexicon_size());
    index.set_lite_index_hit_buffer_size(source.get_lite_index_hit_buffer_size());
    index.set_main_index_lexicon_size(source.get_main_index_lexicon_size());
    index.set_main_index_storage_size(source.get_main_index_storage_size());
    index.set_main_index_block_size(source.get_main_index_block_size());
    index.set_num_blocks(source.get_num_blocks());
    index.set_min_free_fraction(source.get_min_free_fraction());
    let index = encode(&index)?;
    let mut event = Builder::new_builder();
    event
        .set_atom_id(ATOM)
        .write_int(user)
        .write_long(storage.get_total_storage_size())
        .write_byte_array(&document)
        .write_byte_array(&schema)
        .write_byte_array(&index);
    Ok(event.build())
}

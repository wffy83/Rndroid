// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/modules/AppSearch/service/java/com/android/server/appsearch/contactsindexer/AppSearchHelper.java
// Copyright (C) 2022 The Android Open Source Project

//! Original AppSearchHelper initializeAsync: same Session, original schema retry,
//! and data-likely-wiped future completes before the forced-schema call.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{
    config::ContactsIndexerConfig, executor::SingleThreadExecutor, schemas,
    update_stats::ContactsUpdateStats,
};
use native_framework::{Exceptional, Outcome, Stage};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_app_search_manager::{
    exception::AppSearchException,
    model::{
        AppSearchResult, BatchResult, Document, GetByDocumentIdRequest, RemoveByDocumentIdRequest,
        SetSchemaRequest, SetSchemaResponse, Visibility,
    },
    AppSearchSession, BatchCallback, Executor, ResultCallback, SearchContext,
};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};
type Result<T> = std::result::Result<T, CallbackFailure>;
const TAG: &str = "ContactsIndexerAppSearc";
struct Fields {
    context: NativeApplicationContext,
    executor: Arc<SingleThreadExecutor>,
    config: ContactsIndexerConfig,
    data_likely_wiped: Stage<bool>,
    startup_root: Option<Weak<super::startup::InitializationRoot>>,
}
/// Original helper allocation. Pending functions retain the exact immutable
/// fields rather than form a helper->sessionFuture->function->helper Arc ring.
pub struct AppSearchHelper {
    fields: Arc<Fields>,
    session: Mutex<Option<Stage<AppSearchSession>>>,
}
fn stage_failure(error: CallbackFailure) -> Exceptional {
    Exceptional::from_stage_failure(error.into_future_completion())
        .unwrap_or_else(|_| unreachable!("exceptional original callback completion"))
}
fn log_failure(priority: i32, message: &str, error: &Exceptional) -> Result<()> {
    unsafe {
        native_log_output::write_exception_utf16(
            0,
            priority,
            &TAG.to_utf16_vec(),
            &message.to_utf16_vec(),
            error.readout(),
        )
        .map(|_| ())
    }
}
fn failed<T>(result: &AppSearchResult<T>) -> Result<Exceptional> {
    Ok(AppSearchException::new(result.code, result.error_message.as_deref(), None)?.exceptional())
}
fn nullable_message(message: Option<&[u16]>) -> String {
    message.map_or_else(|| "null".to_owned(), String::from_utf16_lossy)
}
impl AppSearchHelper {
    /// Original constructor then initializeAsync; synchronous failure escapes.
    pub fn create(
        context: NativeApplicationContext,
        executor: Arc<SingleThreadExecutor>,
        config: ContactsIndexerConfig,
    ) -> Result<Arc<Self>> {
        Self::create_with_root(context, executor, config, None)
    }
    /// Same constructor called by the original per-user startup; only actual
    /// escaping initialization callbacks may retain the containing User root.
    pub(super) fn create_for_startup(
        context: NativeApplicationContext,
        executor: Arc<SingleThreadExecutor>,
        config: ContactsIndexerConfig,
        root: &Arc<super::startup::InitializationRoot>,
    ) -> Result<Arc<Self>> {
        Self::create_with_root(context, executor, config, Some(Arc::downgrade(root)))
    }
    fn create_with_root(
        context: NativeApplicationContext,
        executor: Arc<SingleThreadExecutor>,
        config: ContactsIndexerConfig,
        startup_root: Option<Weak<super::startup::InitializationRoot>>,
    ) -> Result<Arc<Self>> {
        let value = Arc::new(Self {
            fields: Arc::new(Fields {
                context,
                executor,
                config,
                data_likely_wiped: Stage::new(),
                startup_root,
            }),
            session: Mutex::new(None),
        });
        value.initialize()?;
        Ok(value)
    }
    fn initialize(&self) -> Result<()> {
        let manager = self.fields.context.app_search_manager()?.ok_or_else(|| {
            native_throwable_sdk::runtime_exception_declared_message(
                "android.util.AndroidRuntimeException",
                Some(
                    &"Can't get AppSearchManager to initialize AppSearchHelper."
                        .to_utf16_vec(),
                ),
            )
        })?;
        let future = Stage::<AppSearchSession>::new();
        let callback_future = future.clone();
        let startup_root = self.fields.startup_root.as_ref().and_then(Weak::upgrade);
        let callback: Arc<dyn ResultCallback<AppSearchSession>> =
            Arc::new(move |result: AppSearchResult<AppSearchSession>| {
                // This actual escaping callback, not the resident completion
                // stack, retains the source through complete/postComplete.
                let _startup_root = &startup_root;
                if result.is_success() {
                    callback_future.complete(result.value);
                } else {
                    crate::config::log(
                        6,
                        TAG,
                        &format!(
                            "Failed to create an AppSearchSession - code: {} errorMessage: {}",
                            result.code,
                            nullable_message(result.error_message.as_deref())
                        ),
                    )?;
                    callback_future.complete_exceptionally(failed(&result)?);
                }
                Ok(())
            });
        let context = SearchContext::new(Some(&"contacts".to_utf16_vec()))?;
        let executor: Arc<dyn Executor> = self.fields.executor.clone();
        manager.create_search_session(Some(&context), Some(executor), Some(callback))?;
        let fields = self.fields.clone();
        let session_future = future.then_compose(move |session| {
            let session = session
                .ok_or_else(|| stage_failure(native_throwable_sdk::null_pointer_failure()))?;
            let first = fields
                .set_schema(session.clone(), false)
                .map_err(stage_failure)?;
            let outcome = first.handle(move |result| {
                let failed = match result {
                    Outcome::Value(_) => false,
                    Outcome::Failure(error) => {
                        log_failure(
                            5,
                            "Error while setting schema with forceOverride false.",
                            &error,
                        )
                        .map_err(stage_failure)?;
                        true
                    }
                };
                Ok(Some(Arc::new(failed)))
            });
            Ok(outcome.then_compose(move |failed| {
                let failed = failed
                    .ok_or_else(|| stage_failure(native_throwable_sdk::null_pointer_failure()))?;
                fields.data_likely_wiped.complete(Some(failed.clone()));
                if *failed {
                    fields.set_schema(session, true).map_err(stage_failure)
                } else {
                    Ok(Stage::completed(Some(session)))
                }
            }))
        });
        *self
            .session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(session_future);
        Ok(())
    }
    /// Original blocking get observes the same session future, including
    /// interruption/ExecutionException and its original CompletionException cause.
    pub fn get_session(&self) -> std::result::Result<Option<Arc<AppSearchSession>>, Exceptional> {
        let future = self
            .session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
            .expect("original initialize assigned volatile future");
        future.get()
    }
    /// Same future used by startAsync, not a readiness flag or independent bool.
    pub fn data_likely_wiped(&self) -> Stage<bool> {
        self.fields.data_likely_wiped.clone()
    }
    fn session_future(&self) -> Stage<AppSearchSession> {
        self.session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
            .expect("create returned only after initialize assigned the original future")
    }
    /// Original indexContactsAsync snapshots the actual GenericDocument objects
    /// before its session stage, with per-result stats and first failure selection.
    pub fn index_contacts_async(
        &self,
        contacts: Option<&[Arc<Document>]>,
        stats: Option<Arc<Mutex<ContactsUpdateStats>>>,
    ) -> Result<Stage<()>> {
        let contacts = contacts.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let stats = stats.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let documents = contacts.to_vec();
        let executor: Arc<dyn Executor> = self.fields.executor.clone();
        Ok(self.session_future().then_compose(move |session| {
            let future = Stage::new();
            let callback: Arc<dyn BatchCallback> = Arc::new(IndexCallback {
                future: future.clone(),
                stats,
            });
            session
                .ok_or_else(|| stage_failure(native_throwable_sdk::null_pointer_failure()))?
                .put(Some(&documents), Some(executor), Some(callback))
                .map_err(stage_failure)?;
            Ok(future)
        }))
    }
    /// Original removeContactsByIdAsync creates its same shared ArraySet request
    /// before the session stage; NOT_FOUND is ignored only by this real consumer.
    pub fn remove_contacts_by_id_async(
        &self,
        ids: Option<&[Vec<u16>]>,
        stats: Option<Arc<Mutex<ContactsUpdateStats>>>,
    ) -> Result<Stage<()>> {
        let ids = ids.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let stats = stats.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let set = ids
            .iter()
            .cloned()
            .collect::<native_framework::native_array_set::Utf16StringSet>();
        let ordered = set.iter().map(<[u16]>::to_vec).collect::<Vec<_>>();
        let request = RemoveByDocumentIdRequest::from_original_collections(Some(&[]), &ordered)?;
        let executor: Arc<dyn Executor> = self.fields.executor.clone();
        Ok(self.session_future().then_compose(move |session| {
            let future = Stage::new();
            let callback: Arc<dyn BatchCallback> = Arc::new(RemoveCallback {
                future: future.clone(),
                stats,
            });
            session
                .ok_or_else(|| stage_failure(native_throwable_sdk::null_pointer_failure()))?
                .remove(Some(&request), Some(executor), Some(callback))
                .map_err(stage_failure)?;
            Ok(future)
        }))
    }
    fn get_contacts_by_id_async(
        &self,
        request: GetByDocumentIdRequest,
    ) -> Stage<BatchResult<Document>> {
        let executor: Arc<dyn Executor> = self.fields.executor.clone();
        self.session_future().then_compose(move |session| {
            let future = Stage::new();
            let callback: Arc<dyn BatchCallback<Document>> = Arc::new(GetCallback {
                future: future.clone(),
            });
            session
                .ok_or_else(|| stage_failure(native_throwable_sdk::null_pointer_failure()))?
                .get_by_document_id(Some(&request), Some(executor), Some(callback))
                .map_err(stage_failure)?;
            Ok(future)
        })
    }
    /// Original fingerprint request and ordered nullable result list. The actual
    /// ContactsIndexerImpl.performDiffAsync producer's freshly allocated ids list
    /// is never mutated after capture; duplicates are restored in this list view.
    pub fn get_contacts_with_fingerprints_async(
        &self,
        ids: Option<&[Vec<u16>]>,
    ) -> Result<Stage<Vec<Option<Arc<Document>>>>> {
        let ids = ids
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .to_vec();
        let set = ids
            .iter()
            .cloned()
            .collect::<native_framework::native_array_set::Utf16StringSet>();
        let ordered = set.iter().map(<[u16]>::to_vec).collect::<Vec<_>>();
        let mut projections = native_framework::native_array_map::ArrayMap::new();
        projections.insert(
            "builtin:Person".to_utf16_vec(),
            vec!["fingerprint".to_utf16_vec()],
        );
        let projections = projections
            .iter()
            .map(|(schema, paths)| (schema.clone(), paths.clone()))
            .collect::<Vec<_>>();
        let request =
            GetByDocumentIdRequest::from_original_collections(Some(&[]), &ordered, &projections)?;
        Ok(self
            .get_contacts_by_id_async(request)
            .then_compose(move |batch| {
                let batch = batch
                    .ok_or_else(|| stage_failure(native_throwable_sdk::null_pointer_failure()))?;
                let documents = ids
                    .iter()
                    .map(|id| {
                        batch
                            .successes
                            .iter()
                            .find(|(key, _)| key == id)
                            .and_then(|(_, document)| document.clone())
                    })
                    .collect::<Vec<_>>();
                Ok(Stage::completed(Some(Arc::new(documents))))
            }))
    }
}

struct IndexCallback {
    future: Stage<()>,
    stats: Arc<Mutex<ContactsUpdateStats>>,
}
impl BatchCallback for IndexCallback {
    fn on_result(&self, result: BatchResult) -> Result<()> {
        let succeeded = result.successes.len() as i32;
        let failures = result.failures.len() as i32;
        {
            let mut stats = self
                .stats
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            stats.update_succeeded = stats.update_succeeded.wrapping_add(succeeded);
            stats.update_failed = stats.update_failed.wrapping_add(failures);
        }
        if result.is_success() {
            self.future.complete(None);
        } else {
            let mut first = None;
            for (_, failure) in result.failures {
                self.stats
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .update_statuses
                    .insert(failure.code, ());
                if first.is_none() {
                    first = Some(failure);
                }
            }
            crate::config::log(
                5,
                TAG,
                &format!("{failures} documents failed to be added in AppSearch."),
            )?;
            self.future
                .complete_exceptionally(failed(&first.expect("a nonempty original failure map"))?);
        }
        Ok(())
    }
    fn on_system_error(&self, error: Exceptional) -> Result<()> {
        self.stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .update_statuses
            .insert(1, ());
        self.future.complete_exceptionally(error);
        Ok(())
    }
}
struct RemoveCallback {
    future: Stage<()>,
    stats: Arc<Mutex<ContactsUpdateStats>>,
}
impl BatchCallback for RemoveCallback {
    fn on_result(&self, result: BatchResult) -> Result<()> {
        let successes = result.successes.len() as i32;
        let mut failures = 0i32;
        let mut first = None;
        for (_, failure) in result.failures {
            if failure.code != 6 {
                failures = failures.wrapping_add(1);
                self.stats
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .delete_statuses
                    .insert(failure.code, ());
                if first.is_none() {
                    first = Some(failure);
                }
            }
        }
        {
            let mut stats = self
                .stats
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            stats.delete_succeeded = stats.delete_succeeded.wrapping_add(successes);
            stats.delete_failed = stats.delete_failed.wrapping_add(failures);
        }
        if let Some(first) = first {
            crate::config::log(
                5,
                TAG,
                &format!("Failed to delete {failures} contacts from AppSearch"),
            )?;
            self.future.complete_exceptionally(failed(&first)?);
        } else {
            self.future.complete(None);
        }
        Ok(())
    }
    fn on_system_error(&self, error: Exceptional) -> Result<()> {
        self.stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .delete_statuses
            .insert(1, ());
        self.future.complete_exceptionally(error);
        Ok(())
    }
}
struct GetCallback {
    future: Stage<BatchResult<Document>>,
}
impl BatchCallback<Document> for GetCallback {
    fn on_result(&self, result: BatchResult<Document>) -> Result<()> {
        self.future.complete(Some(Arc::new(result)));
        Ok(())
    }
    fn on_system_error(&self, error: Exceptional) -> Result<()> {
        self.future.complete_exceptionally(error);
        Ok(())
    }
}
impl Fields {
    fn set_schema(
        &self,
        session: Arc<AppSearchSession>,
        force_override: bool,
    ) -> Result<Stage<AppSearchSession>> {
        let future = Stage::new();
        let request = SetSchemaRequest {
            schemas: vec![schemas::contact_point(), schemas::person(&self.config)?],
            force_override,
            visibility: vec![Visibility {
                schema_type: "builtin:Person".to_utf16_vec(),
                displayed_by_system: true,
                permission_sets: vec![vec![3]],
                packages: Vec::new(),
            }],
            ..SetSchemaRequest::default()
        }
        .build()?;
        let ready = future.clone();
        let original = session.clone();
        let startup_root = self.startup_root.as_ref().and_then(Weak::upgrade);
        let callback: Arc<dyn ResultCallback<SetSchemaResponse>> =
            Arc::new(move |result: AppSearchResult<SetSchemaResponse>| {
                // Root through ready.complete, including nested continuation
                // execution and force-schema enqueue; then normal callback Drop.
                let _startup_root = &startup_root;
                if result.is_success() {
                    ready.complete(Some(original.clone()));
                } else {
                    crate::config::log(
                        6,
                        TAG,
                        &format!(
                            "SetSchema failed: code {} message:{}",
                            result.code,
                            nullable_message(result.error_message.as_deref())
                        ),
                    )?;
                    ready.complete_exceptionally(failed(&result)?);
                }
                Ok(())
            });
        let executor: Arc<dyn Executor> = self.executor.clone();
        session.set_schema(
            Some(&request),
            Some(executor.clone()),
            Some(executor),
            Some(callback),
        )?;
        Ok(future)
    }
}

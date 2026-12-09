// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IAppSearchManager's same-process asInterface facet for the reached
//! system_server Shortcut/Contacts calls. The original module owns this NDK
//! class singleton once; both Framework client and Service use its dylib type.
use super::model::*;
use binder::{
    binder_impl::{Binder, BorrowedParcel, Proxy, TransactionCode},
    declare_binder_interface, BinderFeatures, Interface, SpIBinder, StatusCode, Strong,
};
use framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original callback result's optional InternalSetSchemaResponse bundle.
pub struct InternalSetSchemaResponse {
    /// Original success/incompatible distinction, separate from outer result code.
    pub success: bool,
    /// Original incompatibility message, only on a failed internal response.
    pub error_message: Option<Text>,
    /// Original SetSchemaResponse value.
    pub response: Arc<SetSchemaResponse>,
}
/// Original initialize/setSchema result, preserving successful null for Void.
pub enum ResultValue {
    /// Original initialize Void result kind; successful null remains nullable.
    Void,
    /// Original internal setSchema response bundle value.
    SetSchema(InternalSetSchemaResponse),
}
/// Original IAppSearchResultCallback object, before Session's executor delivery.
pub trait ResultReceiver: Send + Sync {
    /// Actual onResult may throw on a local direct invocation.
    fn on_result(&self, result: AppSearchResult<ResultValue>) -> Result<(), CallbackFailure>;
}
/// Original IAppSearchBatchResultCallback, with a distinct system-error channel.
pub trait BatchReceiver<T = ()>: Send + Sync {
    /// Actual per-document success/failure result.
    fn on_result(&self, result: BatchResult<T>) -> Result<(), CallbackFailure>;
    /// Actual failed AppSearchResult, not a manufactured remote Throwable.
    fn on_system_error(&self, result: AppSearchResult<()>) -> Result<(), CallbackFailure>;
}
/// The reached original service methods. Local calls preserve object identity,
/// current Binder identity, direct callback throws and enqueue partial state.
pub trait SearchService: Interface {
    /// Original initialize, before any Schema/Document operation is accepted.
    fn initialize(
        &self,
        caller: &AttributionSourceState,
        user: i32,
        binder_start_ms: i64,
        callback: Arc<dyn ResultReceiver>,
    ) -> Result<(), CallbackFailure>;
    /// Original no-migration setSchema with the actual visibility request.
    #[allow(clippy::too_many_arguments)] // Original IAppSearchManager operation's distinct arguments.
    fn set_schema(
        &self,
        caller: &AttributionSourceState,
        database: &[u16],
        request: &SetSchemaRequest,
        visibility: &[Arc<Document>],
        user: i32,
        binder_start_ms: i64,
        migration_call_type: i32,
        callback: Arc<dyn ResultReceiver>,
    ) -> Result<(), CallbackFailure>;
    /// Original putDocuments, with actual immutable GenericDocument objects.
    fn put_documents(
        &self,
        caller: &AttributionSourceState,
        database: &[u16],
        documents: &[Arc<Document>],
        user: i32,
        binder_start_ms: i64,
        callback: Arc<dyn BatchReceiver>,
    ) -> Result<(), CallbackFailure>;
    /// Original getDocuments local Session branch: target package is that same attribution
    /// package, not GlobalSearchSession's separately authorized cross-package operation.
    fn get_documents(
        &self,
        caller: &AttributionSourceState,
        database: &[u16],
        request: &GetByDocumentIdRequest,
        user: i32,
        binder_start_ms: i64,
        callback: Arc<dyn BatchReceiver<Document>>,
    ) -> Result<(), CallbackFailure>;
    /// Original removeByDocumentId, with the Session's namespace and ArrayList id snapshot.
    fn remove_by_document_id(
        &self,
        caller: &AttributionSourceState,
        database: &[u16],
        request: &RemoveByDocumentIdRequest,
        user: i32,
        binder_start_ms: i64,
        callback: Arc<dyn BatchReceiver>,
    ) -> Result<(), CallbackFailure>;
    /// Original removeByQuery with its same immutable SearchSpec and result callback.
    fn remove_by_query(&self, caller: &AttributionSourceState, database: &[u16],
        query_spec: (&[u16], &SearchSpec), user: i32, binder_start_ms: i64,
        callback: Arc<dyn ResultReceiver>) -> Result<(), CallbackFailure>;
}
declare_binder_interface! {
    SearchService["android.app.appsearch.aidl.IAppSearchManager"] {
        native: BnSearchService(on_transact),
        proxy: BpSearchService {},
        stability: binder::binder_impl::Stability::default(),
    }
}
impl SearchService for Binder<BnSearchService> {
    fn initialize(
        &self,
        caller: &AttributionSourceState,
        user: i32,
        binder_start_ms: i64,
        callback: Arc<dyn ResultReceiver>,
    ) -> Result<(), CallbackFailure> {
        self.0.initialize(caller, user, binder_start_ms, callback)
    }
    fn set_schema(
        &self,
        caller: &AttributionSourceState,
        database: &[u16],
        request: &SetSchemaRequest,
        visibility: &[Arc<Document>],
        user: i32,
        binder_start_ms: i64,
        migration_call_type: i32,
        callback: Arc<dyn ResultReceiver>,
    ) -> Result<(), CallbackFailure> {
        self.0.set_schema(
            caller,
            database,
            request,
            visibility,
            user,
            binder_start_ms,
            migration_call_type,
            callback,
        )
    }
    fn put_documents(
        &self,
        caller: &AttributionSourceState,
        database: &[u16],
        documents: &[Arc<Document>],
        user: i32,
        binder_start_ms: i64,
        callback: Arc<dyn BatchReceiver>,
    ) -> Result<(), CallbackFailure> {
        self.0
            .put_documents(caller, database, documents, user, binder_start_ms, callback)
    }
    fn get_documents(
        &self,
        caller: &AttributionSourceState,
        database: &[u16],
        request: &GetByDocumentIdRequest,
        user: i32,
        binder_start_ms: i64,
        callback: Arc<dyn BatchReceiver<Document>>,
    ) -> Result<(), CallbackFailure> {
        self.0
            .get_documents(caller, database, request, user, binder_start_ms, callback)
    }
    fn remove_by_document_id(
        &self,
        caller: &AttributionSourceState,
        database: &[u16],
        request: &RemoveByDocumentIdRequest,
        user: i32,
        binder_start_ms: i64,
        callback: Arc<dyn BatchReceiver>,
    ) -> Result<(), CallbackFailure> {
        self.0
            .remove_by_document_id(caller, database, request, user, binder_start_ms, callback)
    }
    fn remove_by_query(&self, caller: &AttributionSourceState, database: &[u16],
        query_spec: (&[u16], &SearchSpec), user: i32, binder_start_ms: i64,
        callback: Arc<dyn ResultReceiver>) -> Result<(), CallbackFailure> {
        self.0.remove_by_query(caller,database,query_spec,user,binder_start_ms,callback)
    }
}
fn remote_boundary() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "NativeDiagnostic: AppSearch remote Parcelable/callback ingress is not paired",
    ))
}
impl SearchService for BpSearchService {
    fn initialize(
        &self,
        _: &AttributionSourceState,
        _: i32,
        _: i64,
        _: Arc<dyn ResultReceiver>,
    ) -> Result<(), CallbackFailure> {
        Err(remote_boundary())
    }
    fn set_schema(
        &self,
        _: &AttributionSourceState,
        _: &[u16],
        _: &SetSchemaRequest,
        _: &[Arc<Document>],
        _: i32,
        _: i64,
        _: i32,
        _: Arc<dyn ResultReceiver>,
    ) -> Result<(), CallbackFailure> {
        Err(remote_boundary())
    }
    fn put_documents(
        &self,
        _: &AttributionSourceState,
        _: &[u16],
        _: &[Arc<Document>],
        _: i32,
        _: i64,
        _: Arc<dyn BatchReceiver>,
    ) -> Result<(), CallbackFailure> {
        Err(remote_boundary())
    }
    fn get_documents(
        &self,
        _: &AttributionSourceState,
        _: &[u16],
        _: &GetByDocumentIdRequest,
        _: i32,
        _: i64,
        _: Arc<dyn BatchReceiver<Document>>,
    ) -> Result<(), CallbackFailure> {
        Err(remote_boundary())
    }
    fn remove_by_document_id(
        &self,
        _: &AttributionSourceState,
        _: &[u16],
        _: &RemoveByDocumentIdRequest,
        _: i32,
        _: i64,
        _: Arc<dyn BatchReceiver>,
    ) -> Result<(), CallbackFailure> {
        Err(remote_boundary())
    }
    fn remove_by_query(&self, _: &AttributionSourceState, _: &[u16],
        _: (&[u16], &SearchSpec), _: i32, _: i64,
        _: Arc<dyn ResultReceiver>) -> Result<(), CallbackFailure> { Err(remote_boundary()) }
}
fn on_transact(
    _: &dyn SearchService,
    _: TransactionCode,
    _: &BorrowedParcel<'_>,
    _: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    // No unrelated public/query method is represented as successful. This
    // actual cohort uses the same original module's direct local interface.
    Err(StatusCode::UNKNOWN_TRANSACTION)
}
/// Original Stub.asInterface on the real service Binder. A bad class is not a
/// successful empty manager and a remote Binder is not falsely cast as local.
pub fn from_binder(service: SpIBinder) -> Result<Strong<dyn SearchService>, CallbackFailure> {
    if !service.is_remote() {
        if let Ok(local) = service.clone().into_interface::<dyn SearchService>() {
            return Ok(local);
        }
    }
    // Java Stub.asInterface does not eagerly reject an unrelated local class:
    // queryLocalInterface misses and it creates the original Proxy instead.
    Ok(Strong::new(Box::new(
        BpSearchService::from_binder(service)
            .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?,
    ) as Box<dyn SearchService>))
}
/// The actual Service's original Binder object, not a central service registry.
pub fn new_binder(service: impl SearchService + Send + Sync + 'static) -> SpIBinder {
    BnSearchService::new_binder(service, BinderFeatures::default()).as_binder()
}

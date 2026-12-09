// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppSearchSession initialize/no-migration schema/put flow for the
//! same-process Shortcut/Contacts entry. Executor delivery is not completion.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{
    exception::AppSearchException,
    model::*,
    service::{self, ResultValue, SearchService},
};
use binder::Strong;
use framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState;
use native_handler_runtime::{CallbackFailure, HandlerExecutor};
use native_throwable_text_abi::CatchMembership;
use std::{
    fmt,
    sync::{Arc, Mutex},
};

type Result<T> = std::result::Result<T, CallbackFailure>;
/// Original Executor, preserving its real enqueue/direct/rejection behavior.
pub trait Executor: Send + Sync {
    /// Takes the same escaping Runnable; an execute throw leaves prior commits.
    fn execute(&self, task: Box<dyn FnOnce() -> Result<()> + Send>) -> Result<()>;
}
impl Executor for HandlerExecutor {
    fn execute(&self, task: Box<dyn FnOnce() -> Result<()> + Send>) -> Result<()> {
        self.execute_fallible_original(task)
    }
}
/// Original Consumer<AppSearchResult<T>>; errors on a local callback stay throws.
pub trait ResultCallback<T>: Send + Sync {
    /// Receives the same successful object or the original failed code/message.
    fn on_result(&self, result: AppSearchResult<T>) -> Result<()>;
}
impl<T, F: Fn(AppSearchResult<T>) -> Result<()> + Send + Sync> ResultCallback<T> for F {
    fn on_result(&self, result: AppSearchResult<T>) -> Result<()> {
        self(result)
    }
}
/// Original BatchResultCallback<String,T> used by Shortcut/Contacts operations.
pub trait BatchCallback<T = ()>: Send + Sync {
    /// Per-document result, including partial failures after earlier puts.
    fn on_result(&self, result: BatchResult<T>) -> Result<()>;
    /// Actual checked AppSearchException for a service failure or execute Throwable.
    fn on_system_error(
        &self,
        error: crate::Exceptional,
    ) -> Result<()>;
}
struct State {
    closed: bool,
    mutated: bool,
}
struct Fields {
    service: Strong<dyn SearchService>,
    user: i32,
    attribution: AttributionSourceState,
    database: Text,
    state: Mutex<State>,
}
/// One original initialized session allocation, shared by all callback/future uses.
#[derive(Clone)]
pub struct AppSearchSession {
    fields: Arc<Fields>,
}
impl fmt::Display for AppSearchSession {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Native identity hash replaces only the VM's arbitrary per-object hash.
        write!(
            out,
            "android.app.appsearch.AppSearchSession@{:x}",
            Arc::as_ptr(&self.fields) as usize as u32
        )
    }
}
fn lock<T>(fields: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    fields
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn rethrow(error: CallbackFailure) -> CallbackFailure {
    if native_binder_death::is_remote_callback_failure(&error) {
        native_binder_failure_sdk::rethrow_callback_failure_from_system_server(error)
    } else {
        error
    }
}
impl AppSearchSession {
    /// Original createSearchSession constructs fields first, then initialize.
    /// Only its callback returns the constructed SAME session to the consumer.
    pub(super) fn create(
        service: Strong<dyn SearchService>,
        user: i32,
        attribution: AttributionSourceState,
        database: Text,
        executor: Arc<dyn Executor>,
        callback: Arc<dyn ResultCallback<Self>>,
    ) -> Result<()> {
        let session = Arc::new(Self {
            fields: Arc::new(Fields {
                service,
                user,
                attribution,
                database,
                state: Mutex::new(State {
                    closed: false,
                    mutated: false,
                }),
            }),
        });
        let receiver = Arc::new(InitializeReceiver {
            session: Arc::clone(&session),
            executor,
            callback,
        });
        session
            .fields
            .service
            .initialize(
                &session.fields.attribution,
                session.fields.user,
                crate::native_system_clock_client::elapsed_realtime(),
                receiver,
            )
            .map_err(rethrow)
    }
    /// Original identity is the initialized Session itself, not its Binder.
    pub fn same_object(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.fields, &other.fields)
    }
    fn check_open(&self) -> Result<()> {
        if lock(&self.fields.state).closed {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"AppSearchSession has already been closed"
                    .to_utf16_vec(),
            )));
        }
        Ok(())
    }
    /// Original request/executor/callback requireNonNull order and no-migration
    /// dispatch. workExecutor is still checked even though not evaluated here.
    pub fn set_schema(
        &self,
        request: Option<&SetSchemaRequest>,
        work_executor: Option<Arc<dyn Executor>>,
        callback_executor: Option<Arc<dyn Executor>>,
        callback: Option<Arc<dyn ResultCallback<SetSchemaResponse>>>,
    ) -> Result<()> {
        let nn = native_throwable_sdk::null_pointer_failure;
        let request = request.ok_or_else(nn)?;
        let _work_executor = work_executor.ok_or_else(nn)?;
        let executor = callback_executor.ok_or_else(nn)?;
        let callback = callback.ok_or_else(nn)?;
        self.check_open()?;
        let visibility = super::visibility::documents(request)?;
        let receiver = Arc::new(SchemaReceiver { executor, callback });
        self.fields
            .service
            .set_schema(
                &self.fields.attribution,
                &self.fields.database,
                request,
                &visibility,
                self.fields.user,
                crate::native_system_clock_client::elapsed_realtime(),
                0,
                receiver,
            )
            .map_err(rethrow)?;
        // Original mIsMutated=true after the synchronous Binder/direct return,
        // not after callback success and not before a RemoteException.
        lock(&self.fields.state).mutated = true;
        Ok(())
    }
    /// Original getByDocumentId request/executor/callback/package/open ordering;
    /// a successful read does not change mIsMutated.
    pub fn get_by_document_id(
        &self,
        request: Option<&GetByDocumentIdRequest>,
        executor: Option<Arc<dyn Executor>>,
        callback: Option<Arc<dyn BatchCallback<Document>>>,
    ) -> Result<()> {
        let nn = native_throwable_sdk::null_pointer_failure;
        let request = request.ok_or_else(nn)?;
        let executor = executor.ok_or_else(nn)?;
        let callback = callback.ok_or_else(nn)?;
        let _target_package = self
            .fields
            .attribution
            .r#packageName
            .as_deref()
            .ok_or_else(nn)?;
        self.check_open()?;
        let request = request.clone();
        self.fields
            .service
            .get_documents(
                &self.fields.attribution,
                &self.fields.database,
                &request,
                self.fields.user,
                crate::native_system_clock_client::elapsed_realtime(),
                Arc::new(PutReceiver { executor, callback }),
            )
            .map_err(rethrow)
    }
    /// Original remove(request): same direct/queued batch channels and mutation
    /// commit only after the synchronous service return, not after its callback.
    pub fn remove(
        &self,
        request: Option<&RemoveByDocumentIdRequest>,
        executor: Option<Arc<dyn Executor>>,
        callback: Option<Arc<dyn BatchCallback>>,
    ) -> Result<()> {
        let nn = native_throwable_sdk::null_pointer_failure;
        let request = request.ok_or_else(nn)?;
        let executor = executor.ok_or_else(nn)?;
        let callback = callback.ok_or_else(nn)?;
        self.check_open()?;
        let request = request.clone();
        self.fields
            .service
            .remove_by_document_id(
                &self.fields.attribution,
                &self.fields.database,
                &request,
                self.fields.user,
                crate::native_system_clock_client::elapsed_realtime(),
                Arc::new(PutReceiver { executor, callback }),
            )
            .map_err(rethrow)?;
        lock(&self.fields.state).mutated = true;
        Ok(())
    }
    /// Original query-delete overload. This finite SearchSpec has no JoinSpec;
    /// mutation is published only after the actual service call returns normally.
    pub fn remove_by_query(&self, query: Option<&[u16]>, spec: Option<&SearchSpec>,
        executor: Option<Arc<dyn Executor>>, callback: Option<Arc<dyn ResultCallback<()>>>) -> Result<()> {
        let nn = native_throwable_sdk::null_pointer_failure;
        let query=query.ok_or_else(nn)?;
        let spec=spec.ok_or_else(nn)?;
        let executor=executor.ok_or_else(nn)?;
        let callback=callback.ok_or_else(nn)?;
        self.check_open()?;
        self.fields.service.remove_by_query(&self.fields.attribution, &self.fields.database,
            (query,spec), self.fields.user, crate::native_system_clock_client::elapsed_realtime(),
            Arc::new(RemoveQueryReceiver {executor,callback})).map_err(rethrow)?;
        lock(&self.fields.state).mutated=true;
        Ok(())
    }
    /// Original immutable DocumentsParcel snapshot and state commit after return.
    pub fn put(
        &self,
        documents: Option<&[Arc<Document>]>,
        executor: Option<Arc<dyn Executor>>,
        callback: Option<Arc<dyn BatchCallback>>,
    ) -> Result<()> {
        let nn = native_throwable_sdk::null_pointer_failure;
        let documents = documents.ok_or_else(nn)?;
        let executor = executor.ok_or_else(nn)?;
        let callback = callback.ok_or_else(nn)?;
        self.check_open()?;
        let documents = documents.to_vec();
        self.fields
            .service
            .put_documents(
                &self.fields.attribution,
                &self.fields.database,
                &documents,
                self.fields.user,
                crate::native_system_clock_client::elapsed_realtime(),
                Arc::new(PutReceiver { executor, callback }),
            )
            .map_err(rethrow)?;
        lock(&self.fields.state).mutated = true;
        Ok(())
    }
}
struct InitializeReceiver {
    session: Arc<AppSearchSession>,
    executor: Arc<dyn Executor>,
    callback: Arc<dyn ResultCallback<AppSearchSession>>,
}
impl service::ResultReceiver for InitializeReceiver {
    fn on_result(&self, result: AppSearchResult<ResultValue>) -> Result<()> {
        let session = Arc::clone(&self.session);
        let callback = Arc::clone(&self.callback);
        safe_execute(
            Arc::clone(&self.executor),
            Arc::clone(&self.callback),
            Box::new(move || {
                callback.on_result(if result.is_success() {
                    AppSearchResult::success(Some(session))
                } else {
                    result.failed_as()
                })
            }),
        )
    }
}
struct RemoveQueryReceiver { executor: Arc<dyn Executor>, callback: Arc<dyn ResultCallback<()>> }
impl service::ResultReceiver for RemoveQueryReceiver {
    fn on_result(&self, result: AppSearchResult<ResultValue>) -> Result<()> {
        let callback=self.callback.clone();
        safe_execute(self.executor.clone(),self.callback.clone(),Box::new(move || {
            callback.on_result(if result.is_success() { AppSearchResult::success(None) }
                else { result.failed_as() })
        }))
    }
}
struct SchemaReceiver {
    executor: Arc<dyn Executor>,
    callback: Arc<dyn ResultCallback<SetSchemaResponse>>,
}
impl service::ResultReceiver for SchemaReceiver {
    fn on_result(&self, result: AppSearchResult<ResultValue>) -> Result<()> {
        let callback = Arc::clone(&self.callback);
        safe_execute(
            Arc::clone(&self.executor),
            Arc::clone(&self.callback),
            Box::new(move || {
                if !result.is_success() {
                    return callback.on_result(result.failed_as());
                }
                // The original catch also covers Consumer.accept in this success
                // try, so a real callback Throwable causes a second failed callback.
                let delivered = (|| {
                    let value = result
                        .value
                        .as_ref()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let response = match &**value {
                        ResultValue::SetSchema(response) => response,
                        ResultValue::Void => {
                            return Err(CallbackFailure::new(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                "NativeBoundary: setSchema returned a Void result",
                            )))
                        }
                    };
                    if !response.success {
                        return callback
                            .on_result(AppSearchResult::failed(7, response.error_message.clone()));
                    }
                    callback.on_result(AppSearchResult::success(Some(Arc::clone(
                        &response.response,
                    ))))
                })();
                match delivered {
                    Ok(()) => Ok(()),
                    Err(error) => callback.on_result(throwable_to_result(&error)?),
                }
            }),
        )
    }
}
struct PutReceiver<T = ()> {
    executor: Arc<dyn Executor>,
    callback: Arc<dyn BatchCallback<T>>,
}
impl<T: Send + Sync + 'static> service::BatchReceiver<T> for PutReceiver<T> {
    fn on_result(&self, result: BatchResult<T>) -> Result<()> {
        let callback = Arc::clone(&self.callback);
        safe_execute_batch(
            Arc::clone(&self.executor),
            Arc::clone(&self.callback),
            Box::new(move || callback.on_result(result)),
        )
    }
    fn on_system_error(&self, result: AppSearchResult<()>) -> Result<()> {
        let callback = Arc::clone(&self.callback);
        safe_execute_batch(
            Arc::clone(&self.executor),
            Arc::clone(&self.callback),
            Box::new(move || {
                if result.is_success() {
                    return Err(native_throwable_sdk::illegal_argument_message(None));
                }
                let original =
                    AppSearchException::new(result.code, result.error_message.as_deref(), None)?;
                callback.on_system_error(original.exceptional())
            }),
        )
    }
}
fn log_execute(error: &CallbackFailure) -> Result<()> {
    let readout = native_throwable_sdk::borrowed_readout(error).ok_or_else(|| error.clone())?;
    unsafe {
        crate::native_log_output::write_exception_callback_failure(
            0,
            6,
            &"AppSearchSessionUtil".to_utf16_vec(),
            &"Failed to schedule runnable"
                .to_utf16_vec(),
            readout,
        )
        .map(|_| ())
    }
}
fn safe_execute<T: Send + Sync + 'static>(
    executor: Arc<dyn Executor>,
    callback: Arc<dyn ResultCallback<T>>,
    task: Box<dyn FnOnce() -> Result<()> + Send>,
) -> Result<()> {
    match executor.execute(task) {
        Ok(()) => Ok(()),
        Err(error) => {
            log_execute(&error)?;
            callback.on_result(throwable_to_result(&error)?)
        }
    }
}
fn safe_execute_batch<T: Send + Sync + 'static>(
    executor: Arc<dyn Executor>,
    callback: Arc<dyn BatchCallback<T>>,
    task: Box<dyn FnOnce() -> Result<()> + Send>,
) -> Result<()> {
    match executor.execute(task) {
        Ok(()) => Ok(()),
        Err(error) => {
            log_execute(&error)?;
            callback.on_system_error(super::exception::exceptional(&error)?)
        }
    }
}
/// Original Throwable conversion, including the actual checked AppSearch
/// subclass after callback/executor erasure and NOT_FOUND's DEBUG=false branch.
pub fn throwable_to_result<T>(error: &CallbackFailure) -> Result<AppSearchResult<T>> {
    let readout = native_throwable_sdk::borrowed_readout(error).ok_or_else(|| error.clone())?;
    let appsearch = unsafe { super::exception::projected_code(readout) };
    // Original LogUtil.DEBUG is false. NOT_FOUND does not emit a WARN or build
    // a diagnostic String; every other Throwable takes the same writer path.
    if appsearch != Some(6) {
        unsafe {
            crate::native_log_output::write_exception_callback_failure(
                0,
                5,
                &"AppSearchResult".to_utf16_vec(),
                &"Converting throwable to failed result."
                    .to_utf16_vec(),
                readout,
            )?;
        }
    }
    if appsearch.is_some() {
        return Ok(unsafe { super::exception::projected_result(readout) }
            .expect("same retained AppSearchException constructor"));
    }
    let root = unsafe { readout.root() }.ok_or_else(|| error.clone())?;
    let description = unsafe { root.description.as_ref() }.ok_or_else(|| error.clone())?;
    let code = match description.catch_membership() {
        Some(CatchMembership::IllegalState | CatchMembership::NullPointer) => 2,
        Some(CatchMembership::IllegalArgument | CatchMembership::NumberFormat) => 3,
        Some(CatchMembership::IOException | CatchMembership::EndOfFile) => 4,
        Some(CatchMembership::Security) => 8,
        Some(_) => 1,
        None => return Err(error.clone()),
    };
    // Class text is solely the original getSimpleName diagnostic, never type
    // classification. The catch code above uses constructor-issued membership.
    let class = description
        .resolved_class_name()
        .ok_or_else(|| error.clone())?;
    let simple = class
        .rsplit('.')
        .next()
        .unwrap_or(class)
        .rsplit('$')
        .next()
        .unwrap_or(class);
    let mut message = format!("{simple}: ").to_utf16_vec();
    match description.nullable_message().map_err(|_| error.clone())? {
        Some(value) => message.extend_from_slice(value),
        None => message.extend("null".encode_utf16()),
    }
    Ok(AppSearchResult::failed(code, Some(message)))
}

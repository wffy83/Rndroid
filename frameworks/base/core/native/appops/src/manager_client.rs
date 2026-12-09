// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless handle to a Context-cached shared AppOpsManager.
use binder::unstable_api::AIBinder;
use native_application_abi::{Reference, SharedReference};
use native_appops_raw_abi::{ModeWatchCallbacks, ModeWatchEvent, ResultCallback, StatusRef};
use std::ffi::c_void;
use std::sync::Arc;
use native_appops_raw_abi::{WatchCallback, WatchEvent};
extern "C" {
    fn native_appops_manager_note_op(manager: *const c_void, code: i32, uid: i32,
        package: *const u8, package_len: usize, has_package: bool,
        tag: *const u8, tag_len: usize, has_tag: bool,
        message: *const u8, message_len: usize, has_message: bool,
        output: *mut c_void, complete: ResultCallback);
    fn native_appops_manager_set_restriction(manager: *const c_void, code: i32, usage: i32,
        mode: i32, packages: *const native_appops_raw_abi::NullablePackage, length: usize,
        present: bool, output: *mut c_void, complete: ResultCallback);
    fn native_appops_manager_start_no_throw(manager: *const c_void, token: *mut AIBinder,
        code: i32, uid: i32, package: *const u8, package_len: usize,
        output: *mut c_void, complete: ResultCallback);
    fn native_appops_manager_finish(manager: *const c_void, token: *mut AIBinder, code: i32, uid: i32,
        package: *const u8, package_len: usize, has_package: bool,
        tag: *const u8, tag_len: usize, has_tag: bool, output: *mut c_void, complete: ResultCallback);
    fn native_appops_manager_check_package(manager: *const c_void, uid: i32,
        package: *const u8, length: usize, output: *mut c_void, complete: ResultCallback);
    fn native_appops_manager_watch(manager: *const c_void, action: u8,
        operations: *const i32, length: usize, listener: *const SharedReference,
        callback: WatchCallback, handler: *const c_void, output: *mut c_void, complete: ResultCallback);
    fn native_appops_manager_watch_mode(manager: *const c_void, action: u8, op: i32,
        package: *const u8, package_len: usize, has_package: bool, listener: *const SharedReference,
        callbacks: *const ModeWatchCallbacks, output: *mut c_void, complete: ResultCallback);
    fn native_appops_manager_finish_non_eng();
    fn native_appops_manager_new(
        context: *const Reference,
        service: *mut AIBinder,
        compat_change_enabled: extern "C" fn(i64) -> bool,
        output: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, *const Reference, StatusRef),
    );
    fn native_appops_manager_check_raw(
        manager: *const c_void,
        code: i32,
        uid: i32,
        package: *const u8,
        length: usize,
        output: *mut c_void,
        complete: ResultCallback,
    );
    fn native_appops_manager_check_ordinary(manager: *const c_void, code: i32, uid: i32,
        package: *const u8, length: usize, output: *mut c_void, complete: ResultCallback);
}

type InternalModeCallback = dyn Fn(i32, Option<&str>) -> binder::Result<()> + Send + Sync;
type PublicModeCallback = dyn Fn(&str, Option<&str>, i32) -> binder::Result<()> + Send + Sync;
struct ModeConsumer {
    internal: Box<InternalModeCallback>,
    public: Box<PublicModeCallback>,
}

/// One original `OnOpChangedInternalListener` identity; clones remain the same object.
#[derive(Clone)]
pub struct ModeChangeListener { reference: SharedReference }
impl ModeChangeListener {
    /// Retains both original callback methods in their order of dispatch.
    pub fn new(
        internal: impl Fn(i32, Option<&str>) -> binder::Result<()> + Send + Sync + 'static,
        public: impl Fn(&str, Option<&str>, i32) -> binder::Result<()> + Send + Sync + 'static,
    ) -> Self {
        unsafe extern "C" fn retain(data: *const c_void) {
            Arc::increment_strong_count(data.cast::<ModeConsumer>());
        }
        unsafe extern "C" fn release(data: *const c_void) {
            drop(Arc::from_raw(data.cast::<ModeConsumer>()));
        }
        Self { reference: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(Arc::new(ModeConsumer {
                internal: Box::new(internal), public: Box::new(public),
            })).cast(), retain, release,
        )) } }
    }

    /// Matches the Java subclass whose public string overload is inherited as a no-op.
    pub fn new_internal(
        internal: impl Fn(i32, Option<&str>) -> binder::Result<()> + Send + Sync + 'static,
    ) -> Self { Self::new(internal, |_, _, _| Ok(())) }
}

unsafe fn mode_text<'a>(bytes: *const u8, length: usize) -> &'a str {
    if length == 0 { "" } else {
        std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, length))
    }
}
unsafe extern "C" fn internal_mode_callback(data: *const c_void, event: *const ModeWatchEvent,
    complete: ResultCallback, output: *mut c_void) {
    let event = &*event;
    let package = event.has_package.then(|| mode_text(event.package, event.package_len));
    let result = ((*data.cast::<ModeConsumer>()).internal)(event.code, package);
    match result { Ok(()) => complete(output, 0, StatusRef::OK, 0),
        Err(error) => complete(output, 0, StatusRef::borrow(&error), 0) }
}
unsafe extern "C" fn public_mode_callback(data: *const c_void, event: *const ModeWatchEvent,
    complete: ResultCallback, output: *mut c_void) {
    let event = &*event;
    let package = event.has_package.then(|| mode_text(event.package, event.package_len));
    let name = mode_text(event.op_name, event.op_name_len);
    let result = ((*data.cast::<ModeConsumer>()).public)(name, package, event.user_id);
    match result { Ok(()) => complete(output, 0, StatusRef::OK, 0),
        Err(error) => complete(output, 0, StatusRef::borrow(&error), 0) }
}
static MODE_CALLBACKS: ModeWatchCallbacks = ModeWatchCallbacks {
    internal: internal_mode_callback,
    public: public_mode_callback,
};

/// Borrowed original callback arguments; noted callbacks have an op name, started callbacks
/// carry their original numeric code and all three additional attribution/start arguments.
#[allow(missing_docs)]
pub struct OperationEvent<'a> {
    pub code: i32, pub uid: i32, pub package: &'a str, pub attribution: Option<&'a str>,
    pub flags: i32, pub mode: i32, pub started_type: i32,
    pub attribution_flags: i32, pub attribution_chain_id: i32, pub op_name: Option<&'a str>,
}
type Callback = dyn Fn(&OperationEvent<'_>) -> binder::Result<()> + Send + Sync;
struct Consumer(Arc<Callback>);
/// Stable identity for duplicate registration/removal. Clones denote the same listener object.
#[derive(Clone)]
pub struct OperationListener { reference: SharedReference }
impl OperationListener {
    /// Retains the actual consumer callback; registration does not allocate another identity.
    pub fn new(callback: impl Fn(&OperationEvent<'_>) -> binder::Result<()> + Send + Sync + 'static) -> Self {
        unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Consumer>()); }
        unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Consumer>())); }
        Self { reference: unsafe { SharedReference::from_owned(Reference::from_raw_parts(Arc::into_raw(Arc::new(Consumer(Arc::new(callback)))).cast(), retain, release)) } }
    }
}
unsafe extern "C" fn operation_callback(data: *const c_void, event: *const WatchEvent,
    complete: ResultCallback, output: *mut c_void) {
    unsafe fn text<'a>(bytes: *const u8, length: usize) -> &'a str {
        std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, length))
    }
    let event = &*event;
    let result = ((*data.cast::<Consumer>()).0)(&OperationEvent {
        code: event.code, uid: event.uid, package: text(event.package, event.package_len),
        attribution: if event.has_attribution { Some(text(event.attribution, event.attribution_len)) } else { None },
        flags: event.flags, mode: event.mode, started_type: event.started_type,
        attribution_flags: event.attribution_flags, attribution_chain_id: event.attribution_chain_id,
        op_name: if event.op_name.is_null() { None } else { Some(text(event.op_name, event.op_name_len)) },
    });
    match result { Ok(()) => complete(output, 0, StatusRef::OK, 0),
        Err(status) => complete(output, 0, StatusRef::borrow(&status), 0) }
}
/// Retains original exception status and rethrowFromSystemServer distinction.
/// Full Throwable/stack materialization remains unverified, never a synthetic denied mode.
#[derive(Debug)]
pub enum QueryError {
    /// Unchecked exception thrown by the producer.
    Framework(binder::Status),
    /// DeadSystemRuntimeException classification with retained RemoteException cause status.
    DeadSystem(binder::Status),
    /// RuntimeException wrapping another RemoteException.
    RemoteFromSystemServer(binder::Status),
}
impl QueryError {
    /// Moves the original service or rethrowFromSystemServer failure to its consumer.
    /// No exception, message or stack is recreated at this boundary.
    pub fn into_status(self) -> binder::Status {
        match self {
            Self::Framework(status) | Self::DeadSystem(status)
                | Self::RemoteFromSystemServer(status) => status,
        }
    }
}
impl std::fmt::Display for QueryError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Framework(status) => write!(formatter, "{status}"),
            Self::DeadSystem(status) => write!(formatter, "AppOps dead-system failure: {status}"),
            Self::RemoteFromSystemServer(status) => write!(formatter, "AppOps system-server remote failure: {status}"),
        }
    }
}
impl std::error::Error for QueryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Framework(status) | Self::DeadSystem(status) | Self::RemoteFromSystemServer(status) => Some(status),
        }
    }
}
/// Handle only; all manager fields and static state reside in the shared Framework owner.
#[derive(Clone)]
pub struct AppOpsManager {
    pub(crate) owner: SharedReference,
}
impl AppOpsManager {
    /// Borrow this handle's actual shared-owner allocation for same-Framework Rust calls.
    /// No caller may interpret its opaque data except the issuing AppOpsManager owner.
    pub fn native_reference(&self) -> &Reference { self.owner.as_reference() }
    /// Original five-argument noteOp overload; null package, attribution and message remain
    /// distinct from empty strings. The shared Framework owner handles collection and policy.
    pub fn note_op(&self, code: i32, uid: i32, package: Option<&str>,
        tag: Option<&str>, message: Option<&str>) -> Result<i32, QueryError> {
        unsafe extern "C" fn complete(output: *mut c_void, mode: i32, status: StatusRef, kind: u8) {
            *output.cast::<Option<Result<i32, QueryError>>>() = Some(status.copy_result()
                .map(|()| mode).map_err(|status| match kind {
                    0 => QueryError::Framework(status), 1 => QueryError::DeadSystem(status),
                    _ => QueryError::RemoteFromSystemServer(status),
                }));
        }
        let package_bytes = package.unwrap_or("").as_bytes();
        let tag_bytes = tag.unwrap_or("").as_bytes();
        let message_bytes = message.unwrap_or("").as_bytes();
        let mut result = None;
        unsafe { native_appops_manager_note_op(self.owner.as_ptr(), code, uid,
            package_bytes.as_ptr(), package_bytes.len(), package.is_some(),
            tag_bytes.as_ptr(), tag_bytes.len(), tag.is_some(),
            message_bytes.as_ptr(), message_bytes.len(), message.is_some(),
            (&mut result as *mut Option<Result<i32, QueryError>>).cast(), complete); }
        result.expect("synchronous AppOps noteOp reply")
    }

    /// Three-argument Context overload, retaining its original attribution token.
    pub fn start_op_no_throw(&self, token: &binder::SpIBinder, code: i32, uid: i32,
        package: &str) -> Result<i32, QueryError> {
        unsafe extern "C" fn complete(output: *mut c_void, mode: i32, status: StatusRef, kind: u8) {
            *output.cast::<Option<Result<i32, QueryError>>>() = Some(status.copy_result()
                .map(|()| mode).map_err(|status| match kind {
                    0 => QueryError::Framework(status), 1 => QueryError::DeadSystem(status),
                    _ => QueryError::RemoteFromSystemServer(status),
                }));
        }
        let mut result: Option<Result<i32, QueryError>> = None;
        unsafe { native_appops_manager_start_no_throw(self.owner.as_ptr(), token.as_raw().cast(),
            code, uid, package.as_ptr(), package.len(),
            (&mut result as *mut Option<Result<i32, QueryError>>).cast(), complete); }
        result.expect("synchronous AppOps startOpNoThrow reply")
    }
    /// Registers the same listener identity for one mode/package, retaining the first
    /// registration if a later call fails. Compat is queried by the shared owner at this call.
    pub fn start_watching_mode(&self, op: i32, package: Option<&str>, listener: &ModeChangeListener)
        -> Result<(), QueryError> {
        self.watch_mode(0, op, package, listener)
    }

    /// Removes every mode registration associated with this exact listener identity.
    /// Removal from the local map precedes the service call and is not rolled back on failure.
    pub fn stop_watching_mode(&self, listener: &ModeChangeListener) -> Result<(), QueryError> {
        self.watch_mode(1, 0, None, listener)
    }

    fn watch_mode(&self, action: u8, op: i32, package: Option<&str>, listener: &ModeChangeListener)
        -> Result<(), QueryError> {
        unsafe extern "C" fn complete(output: *mut c_void, _: i32, status: StatusRef, kind: u8) {
            *output.cast::<Option<Result<(), QueryError>>>() = Some(status.copy_result().map_err(|status|
                match kind { 0 => QueryError::Framework(status), 1 => QueryError::DeadSystem(status),
                    _ => QueryError::RemoteFromSystemServer(status) }));
        }
        let package_bytes = package.unwrap_or("").as_bytes();
        let mut result = None;
        unsafe { native_appops_manager_watch_mode(self.owner.as_ptr(), action, op,
            package_bytes.as_ptr(), package_bytes.len(), package.is_some(),
            &listener.reference, &MODE_CALLBACKS,
            (&mut result as *mut Option<Result<(), QueryError>>).cast(), complete); }
        result.expect("synchronous AppOps mode watcher registration")
    }

    /// Temporary audio restriction through this Context's shared Manager and service.
    pub fn set_restriction(&self, code: i32, usage: i32, mode: i32,
        exceptions: Option<&[Option<String>]>) -> Result<(), QueryError> {
        unsafe extern "C" fn complete(output: *mut c_void, _: i32, status: StatusRef, kind: u8) {
            *output.cast::<Option<Result<(), QueryError>>>() = Some(status.copy_result().map_err(|status|
                match kind { 0 => QueryError::Framework(status), 1 => QueryError::DeadSystem(status),
                    _ => QueryError::RemoteFromSystemServer(status) }));
        }
        let packages: Vec<_> = exceptions.unwrap_or(&[]).iter()
            .map(native_appops_raw_abi::NullablePackage::borrow).collect();
        let mut result: Option<Result<(), QueryError>> = None;
        unsafe { native_appops_manager_set_restriction(self.owner.as_ptr(), code, usage, mode,
            packages.as_ptr(), packages.len(), exceptions.is_some(),
            (&mut result as *mut Option<Result<(), QueryError>>).cast(), complete); }
        result.expect("synchronous AppOps setRestriction reply")
    }
    /// Original explicit-token finishOp; this facade never creates a token or clears identity.
    /// Nullable package/tag remain distinct from empty. Context supplies its actual source token.
    pub fn finish_op(&self, token: &binder::SpIBinder, code: i32, uid: i32,
        package: Option<&str>, tag: Option<&str>) -> Result<(), QueryError> {
        unsafe extern "C" fn complete(output: *mut c_void, _: i32, status: StatusRef, kind: u8) {
            *output.cast::<Option<Result<(), QueryError>>>() = Some(status.copy_result().map_err(|status|
                match kind { 0 => QueryError::Framework(status), 1 => QueryError::DeadSystem(status),
                    _ => QueryError::RemoteFromSystemServer(status) }));
        }
        let package_bytes = package.unwrap_or("").as_bytes();
        let tag_bytes = tag.unwrap_or("").as_bytes();
        let mut result: Option<Result<(), QueryError>> = None;
        unsafe { native_appops_manager_finish(self.owner.as_ptr(), token.as_raw().cast(), code, uid,
            package_bytes.as_ptr(), package_bytes.len(), package.is_some(),
            tag_bytes.as_ptr(), tag_bytes.len(), tag.is_some(),
            (&mut result as *mut Option<Result<(), QueryError>>).cast(), complete); }
        result.expect("synchronous AppOps finishOp reply")
    }
    /// Original package/UID ownership check through this Context's retained AppOps service.
    /// Remote failure is not interpreted as MODE_ERRORED; non-allowed modes throw in the
    /// existing shared AppOpsManager owner, with its original captured SecurityException.
    pub fn check_package(&self, uid: i32, package: &str) -> Result<(), QueryError> {
        self.check_package_string(uid, Some(package))
    }
    /// Original nullable String reaches the SAME service first, before any
    /// Framework mode check. Null is not a preflight error or fake denied mode.
    pub fn check_package_string(&self, uid: i32, package: Option<&str>) -> Result<(), QueryError> {
        let query = || {
            unsafe extern "C" fn complete(output: *mut c_void, mode: i32, status: StatusRef, kind: u8) {
                *output.cast::<Option<Result<i32, QueryError>>>() = Some(status.copy_result()
                    .map(|()| mode).map_err(|status| match kind {
                        0 => QueryError::Framework(status),
                        1 => QueryError::DeadSystem(status),
                        2 => QueryError::RemoteFromSystemServer(status),
                        _ => unreachable!("AppOps exception classification"),
                    }));
            }
            let mut result = None;
            unsafe { native_appops_manager_check_package(self.owner.as_ptr(), uid,
                package.map_or(std::ptr::null(), str::as_ptr), package.map_or(0, str::len), (&mut result as *mut Option<Result<i32, QueryError>>).cast(),
                complete); }
            result.expect("synchronous AppOps checkPackage query")
        };
        super::check_package(uid, package.unwrap_or("null"), query).map_err(|error| match error {
            super::PackageCheckError::Service(error) => error,
            super::PackageCheckError::Denied(status) => QueryError::Framework(status),
        })
    }

    fn watch(&self, action: u8, operations: &[i32], listener: &OperationListener,
        handler: Option<&native_handler_runtime::Handler>) -> Result<(), QueryError> {
        unsafe extern "C" fn complete(output: *mut c_void, _: i32, status: StatusRef, kind: u8) {
            *output.cast::<Option<Result<(), QueryError>>>() = Some(status.copy_result().map_err(|status| match kind {
                0 => QueryError::Framework(status), 1 => QueryError::DeadSystem(status),
                2 => QueryError::RemoteFromSystemServer(status), _ => unreachable!("AppOps exception kind"),
            }));
        }
        let mut result: Option<Result<(), QueryError>> = None;
        unsafe { native_appops_manager_watch(self.owner.as_ptr(), action, operations.as_ptr(), operations.len(),
            &listener.reference, operation_callback,
            handler.map_or(std::ptr::null(), |handler| handler.clone().into_owned_native_handle()),
            (&mut result as *mut Option<Result<(), QueryError>>).cast(), complete); }
        result.expect("synchronous AppOps watch")
    }
    /// Registers the original direct callback, without an executor or identity change.
    pub fn start_watching_started(&self, operations: &[i32], listener: &OperationListener) -> Result<(), QueryError> {
        self.watch(0, operations, listener, None)
    }
    /// Removes the same listener identity; absence is a no-op.
    pub fn stop_watching_started(&self, listener: &OperationListener) -> Result<(), QueryError> {
        self.watch(1, &[], listener, None)
    }
    /// Context.mainExecutor path: supply that Context's actual existing main Handler.
    /// No main-Looper lookup or extra Handler/thread is created by this projection.
    pub fn start_watching_noted_on_handler(&self, operations: &[i32], handler: &native_handler_runtime::Handler,
        listener: &OperationListener) -> Result<(), QueryError> {
        self.watch(2, operations, listener, Some(handler))
    }
    /// Removes the same listener identity; already submitted Runnables retain their callback.
    pub fn stop_watching_noted(&self, listener: &OperationListener) -> Result<(), QueryError> {
        self.watch(3, &[], listener, None)
    }
    /// Assigns Context/service, evaluates the supplied original Context constructor work,
    /// then finishes the non-eng path. Failure drops retained inputs without publishing a cache.
    pub fn new<E: From<binder::Status>>(context: &Reference, service: &binder::SpIBinder,
        compat_change_enabled: extern "C" fn(i64) -> bool,
        initialize_context: impl FnOnce() -> Result<(), E>) -> Result<Self, E> {
        unsafe extern "C" fn complete(
            output: *mut c_void,
            owner: *const Reference,
            status: StatusRef,
        ) {
            *output.cast::<Option<binder::Result<Reference>>>() =
                Some(status.copy_result().map(|()| (*owner).clone()));
        }
        let mut result: Option<binder::Result<Reference>> = None;
        unsafe {
            native_appops_manager_new(
                context,
                service.as_raw().cast(),
                compat_change_enabled,
                (&mut result as *mut Option<binder::Result<Reference>>).cast(),
                complete,
            );
        }
        let owner = result.expect("synchronous AppOpsManager constructor").map_err(E::from)?;
        initialize_context()?;
        unsafe { native_appops_manager_finish_non_eng(); }
        Ok(Self { owner: unsafe { SharedReference::from_owned(owner) } })
    }
    /// Returns raw modes unchanged. Errors are not collapsed into MODE_ERRORED.
    pub fn unsafe_check_op_raw_no_throw(
        &self,
        code: i32,
        uid: i32,
        package: &str,
    ) -> Result<i32, QueryError> {
        unsafe extern "C" fn complete(output: *mut c_void, mode: i32, status: StatusRef, kind: u8) {
            *output.cast::<Option<Result<i32, QueryError>>>() = Some(
                status
                    .copy_result()
                    .map(|()| mode)
                    .map_err(|status| match kind {
                        0 => QueryError::Framework(status),
                        1 => QueryError::DeadSystem(status),
                        2 => QueryError::RemoteFromSystemServer(status),
                        _ => unreachable!("AppOps exception classification"),
                    }),
            );
        }
        let mut result = None;
        unsafe {
            native_appops_manager_check_raw(
                self.owner.as_ptr(),
                code,
                uid,
                package.as_ptr(),
                package.len(),
                (&mut result as *mut Option<Result<i32, QueryError>>).cast(),
                complete,
            );
        }
        result.expect("synchronous AppOps raw query")
    }
    /// Original numeric checkOpNoThrow: ordinary checkOperation, MODE_FOREGROUND
    /// to MODE_ALLOWED, and Remote-only rethrow supplied by the same owner.
    /// It is neither the raw-mode query nor unsafeCheckOp's MODE_ERRORED throw.
    pub fn unsafe_check_op_no_throw(&self, code: i32, uid: i32, package: &str)
        -> Result<i32, QueryError> {
        unsafe extern "C" fn complete(output: *mut c_void, mode: i32, status: StatusRef,
            kind: u8) {
            *output.cast::<Option<Result<i32, QueryError>>>() = Some(status.copy_result()
                .map(|()| if mode == 4 { 0 } else { mode })
                .map_err(|status| match kind {
                    0 => QueryError::Framework(status),
                    1 => QueryError::DeadSystem(status),
                    _ => QueryError::RemoteFromSystemServer(status),
                }));
        }
        let mut result: Option<Result<i32, QueryError>> = None;
        unsafe { native_appops_manager_check_ordinary(self.owner.as_ptr(), code, uid,
            package.as_ptr(), package.len(),
            (&mut result as *mut Option<Result<i32, QueryError>>).cast(), complete); }
        result.expect("synchronous AppOps ordinary no-throw query")
    }
    /// AppOpsManager.unsafeCheckOp(String) converts the name at its caller, queries the
    /// ordinary checkOperation Binder path, then throws on MODE_ERRORED in this Framework owner.
    pub fn unsafe_check_op(&self, code: i32, uid: i32, package: &str)
        -> Result<i32, QueryError> {
        unsafe extern "C" fn complete(output: *mut c_void, mode: i32, status: StatusRef,
            kind: u8) {
            *output.cast::<Option<Result<i32, QueryError>>>() = Some(status.copy_result()
                .map(|()| mode).map_err(|status| match kind {
                    0 => QueryError::Framework(status),
                    1 => QueryError::DeadSystem(status),
                    _ => QueryError::RemoteFromSystemServer(status),
                }));
        }
        let mut result: Option<Result<i32, QueryError>> = None;
        unsafe { native_appops_manager_check_ordinary(self.owner.as_ptr(), code, uid,
            package.as_ptr(), package.len(),
            (&mut result as *mut Option<Result<i32, QueryError>>).cast(), complete); }
        let mode = result.expect("synchronous AppOps ordinary query")?;
        unsafe extern "C" fn checked(output: *mut c_void, mode: i32, status: StatusRef,
            thrown: *const binder::LocalException) {
            *output.cast::<Option<binder::Result<i32>>>() = Some(status.copy_result()
                .map(|()| mode).map_err(|error| if thrown.is_null() { error }
                    else { error.with_local_exception((*thrown).clone()) }));
        }
        extern "C" { fn native_appops_framework_check_op_mode(code: i32, uid: i32,
            package: *const u8, length: usize, mode: i32, output: *mut c_void,
            callback: unsafe extern "C" fn(*mut c_void, i32, StatusRef,
                *const binder::LocalException)); }
        let mut checked_result: Option<binder::Result<i32>> = None;
        unsafe { native_appops_framework_check_op_mode(code, uid, package.as_ptr(),
            package.len(), mode, (&mut checked_result as *mut Option<binder::Result<i32>>).cast(),
            checked); }
        checked_result.expect("synchronous AppOps checkOp policy")
            .map_err(QueryError::Framework)
    }
}

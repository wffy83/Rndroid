// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 managed-crash ingress bridge for the one published `activity` Binder.
//!
//! `ApplicationErrorReport.ParcelableCrashInfo` is an unstructured Java Parcelable, so the Rust
//! AIDL backend cannot represent transaction 13 directly. The owner-local libbinder bridge
//! decodes its exact wire order and synchronously enters this module. This module intentionally
//! owns neither ProcessList state nor AppErrors crash state. Until the concrete, source-equivalent
//! AMS prelude and AppErrors route are composed by their owners, this carrier rejects transaction
//! 13 synchronously rather than accepting a partial crash path.

use binder::unstable_api::{new_spibinder, AIBinder};
use binder::{ExceptionCode, SpIBinder, Status};
use crate::native_activity_manager_runtime::app_errors::{
    AppErrorsAuthority, AppErrorsManagedCrashCaller, AppErrorsManagedCrashError,
    AppErrorsManagedCrashInfo,
};
use native_framework::native_handler_runtime::CallbackFailure;
use crate::native_activity_manager_runtime::process::{
    ProcessListAuthority, ProcessListManagedCrashReceipt, ProcessSnapshot,
};
use std::ffi::{c_char, c_void, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::slice;
use std::sync::{Arc, Mutex, MutexGuard};

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

// Only this ingress's old Native/Parcel diagnostics use Status. An original
// owner failure keeps its Throwable/readout/source and never becomes a message.
enum ManagedCrashIngressError {
    Native(Status),
    Original(CallbackFailure),
}
impl From<Status> for ManagedCrashIngressError {
    fn from(status: Status) -> Self { Self::Native(status) }
}

/// Exact API-34 `ApplicationErrorReport.ParcelableCrashInfo` fields after AIDL's nullable
/// typed-object presence word. No field is normalized, substituted, or retained as AMS state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManagedCrashInfo {
    /// Nullable API-34 `CrashInfo.exceptionHandlerClassName`, preserved after full Parcel decode.
    pub exception_handler_class_name: Option<String>,
    /// Nullable API-34 `CrashInfo.exceptionClassName`, preserved after full Parcel decode.
    pub exception_class_name: Option<String>,
    /// Nullable API-34 `CrashInfo.exceptionMessage`, preserved after full Parcel decode.
    pub exception_message: Option<String>,
    /// Nullable API-34 `CrashInfo.throwFileName`, preserved after full Parcel decode.
    pub throw_file_name: Option<String>,
    /// Nullable API-34 `CrashInfo.throwClassName`, preserved after full Parcel decode.
    pub throw_class_name: Option<String>,
    /// Nullable API-34 `CrashInfo.throwMethodName`, preserved after full Parcel decode.
    pub throw_method_name: Option<String>,
    /// Signed API-34 `CrashInfo.throwLineNumber`, preserved after full Parcel decode.
    pub throw_line_number: i32,
    /// Nullable API-34 `CrashInfo.stackTrace`, preserved after full Parcel decode.
    pub stack_trace: Option<String>,
    /// Nullable API-34 `CrashInfo.crashTag`, preserved after full Parcel decode.
    pub crash_tag: Option<String>,
}

/// Binder identity captured by the public `IActivityManager` transaction before the handoff.
///
/// API-34 has no `handleApplicationCrash` permission gate and does not require this UID to match
/// the supplied application-thread Binder. AppErrors owns the later capture/clear-identity
/// sequence, so the bridge passes the original caller unchanged rather than validating it here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ManagedCrashCaller {
    /// Original Binder caller PID captured by the C++ transaction-13 bridge before Rust entry.
    pub pid: i32,
    /// Original Binder caller UID captured by the C++ transaction-13 bridge before Rust entry.
    pub uid: u32,
}

/// Exact input to the external-owner portion of API-34
/// `ActivityManagerService.handleApplicationCrashInner("crash", ...)`.
///
/// D03 supplies the real ProcessList selection and retains its opaque receipt. Implementations
/// must perform the source prelude in order: Incremental facts/log, AM_CRASH EventLog,
/// APP_CRASH_OCCURRED stats, CriticalEventLog, D04 relaunch/crash-tag composition, and D04
/// DropBox. This carrier is deliberately not a callback for AppErrors and cannot mutate or
/// replace ProcessList state.
#[derive(Clone, Debug)]
pub struct ManagedCrashPreludeRequest {
    caller: ManagedCrashCaller,
    process: Option<ProcessSnapshot>,
    process_name: String,
    crash_info: ManagedCrashInfo,
}

impl ManagedCrashPreludeRequest {
    /// Returns the original Binder caller captured before AMS clears the calling identity.
    pub fn caller(&self) -> ManagedCrashCaller {
        self.caller
    }

    /// Returns the ProcessList snapshot selected by AMS, or `None` for an unknown app thread.
    pub fn process(&self) -> Option<&ProcessSnapshot> {
        self.process.as_ref()
    }

    /// Returns the process name supplied to `handleApplicationCrash` without normalization.
    pub fn process_name(&self) -> &str {
        &self.process_name
    }

    /// Returns the fully decoded API-34 crash payload.
    pub fn crash_info(&self) -> &ManagedCrashInfo {
        &self.crash_info
    }

    /// The sole CrashInfo mutation performed by the API-34 prelude is D04's relaunch-reason tag
    /// composition before DropBox. Other source fields remain the immutable ingress payload used
    /// by AppErrors classification.
    pub fn crash_tag_mut(&mut self) -> &mut Option<String> {
        &mut self.crash_info.crash_tag
    }
}

/// Typed cross-owner gate for the AMS prelude which precedes AppErrors.
///
/// There is no no-op/default implementation. The real host attaches one implementation after all
/// Package/Incremental/logging/D04 DropBox/WPC owners are live; until then transaction 13 fails
/// before the prelude or any AppExitInfo/AppErrors mutation.
pub trait ManagedCrashPreludeEffects: Send + Sync + 'static {
    /// Runs the source-ordered AMS crash prelude before AppErrors consumes the request.
    fn handle_managed_crash_prelude(
        &self,
        request: &mut ManagedCrashPreludeRequest,
    ) -> Result<(), String>;
}

struct ManagedCrashIngressInner {
    processes: ProcessListAuthority,
    app_errors: AppErrorsAuthority,
    prelude: Mutex<Option<Arc<dyn ManagedCrashPreludeEffects>>>,
}

/// Concrete transaction-13 terminus owned by the one published `activity` Binder.
///
/// This joins only the same AMS composition's ProcessList and AppErrors authorities. The sole
/// attachment is the typed external-owner prelude above; neither ProcessRecord lookup nor the
/// post-prelude AppErrors route is injectable.
#[derive(Clone)]
pub(crate) struct ManagedCrashIngressAttachment {
    inner: Arc<ManagedCrashIngressInner>,
}

impl ManagedCrashIngressAttachment {
    pub(crate) fn new(processes: ProcessListAuthority, app_errors: AppErrorsAuthority) -> Self {
        Self {
            inner: Arc::new(ManagedCrashIngressInner {
                processes,
                app_errors,
                prelude: Mutex::new(None),
            }),
        }
    }

    pub(crate) fn attach_prelude(
        &self,
        prelude: Arc<dyn ManagedCrashPreludeEffects>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.prelude);
        if slot.is_some() {
            return Err("ActivityManager managed-crash prelude is already attached".to_owned());
        }
        *slot = Some(prelude);
        Ok(())
    }

    fn deliver(
        &self,
        caller: ManagedCrashCaller,
        application_thread: Option<SpIBinder>,
        crash_info: Option<ManagedCrashInfo>,
    ) -> Result<(), ManagedCrashIngressError> {
        let crash_info = crash_info
            .ok_or_else(|| illegal_argument("managed crash CrashInfo must be non-null"))?;

        // API-34 `findAppProcess(app, "Crash")` runs before handleApplicationCrashInner. A null
        // Binder denotes system_server; a non-null Binder without a record retains `unknown`.
        let initial_receipt = application_thread.as_ref().and_then(|thread| {
            self.inner
                .processes
                .find_application_thread_process_for_managed_crash(thread)
        });
        let process_name = if application_thread.is_none() {
            "system_server".to_owned()
        } else {
            initial_receipt
                .as_ref()
                .map(|receipt| receipt.process().key.process_name.clone())
                .unwrap_or_else(|| "unknown".to_owned())
        };

        // AMS performs its event/stats/CriticalEventLog/DropBox work before AppErrors.
        // Do not let a later owner's construction slot suppress these earlier Android effects.
        // The real prelude is still required here; absence is not a successful crash report.
        let prelude = lock_unpoisoned(&self.inner.prelude)
            .clone()
            .ok_or_else(|| {
                illegal_state(
                    "ActivityManager managed-crash Package/Incremental/logging/D04 prelude is not attached",
                )
            })?;
        let mut request = ManagedCrashPreludeRequest {
            caller,
            process: initial_receipt
                .as_ref()
                .map(|receipt| receipt.process().clone()),
            process_name: process_name.clone(),
            crash_info,
        };
        prelude
            .handle_managed_crash_prelude(&mut request)
            .map_err(illegal_state)?;

        // The prelude may block in Package/DropBox owners. Revalidate the original opaque
        // receipt against the exact application-thread Binder immediately before AppExitInfo and
        // AppErrors can mutate state; never substitute a process with the same PID/name/UID.
        let receipt: Option<ProcessListManagedCrashReceipt> =
            match (initial_receipt.as_ref(), application_thread.as_ref()) {
                (Some(receipt), Some(thread)) => self
                    .inner
                    .processes
                    .revalidate_application_thread_process_for_managed_crash(receipt, thread),
                _ => None,
            };
        self.inner
            .app_errors
            .crash_application_after_receipt_revalidation(
                AppErrorsManagedCrashCaller {
                    pid: caller.pid,
                    uid: caller.uid,
                },
                receipt,
                &process_name,
                AppErrorsManagedCrashInfo {
                    exception_class_name: request.crash_info.exception_class_name,
                    exception_message: request.crash_info.exception_message,
                    stack_trace: request.crash_info.stack_trace,
                },
            )
            .map_err(|error| match error {
                AppErrorsManagedCrashError::Native(message) =>
                    ManagedCrashIngressError::Native(illegal_state(message)),
                AppErrorsManagedCrashError::Original(failure) =>
                    ManagedCrashIngressError::Original(failure),
            })
    }
}

/// C++ BBinder-owned context retained for the lifetime of the one published `activity` Binder.
pub(crate) struct ManagedCrashBridgeContext {
    ingress: ManagedCrashIngressAttachment,
    memory_trim_query: Arc<dyn Fn() -> i32 + Send + Sync>,
    incoming_users: Arc<crate::native_activity_manager_runtime::user_controller::UserControllerAuthority>,
    pub(super) processes: ProcessListAuthority,
    pub(super) oom_adjuster: Arc<crate::native_activity_manager_runtime::oom_adjuster::OomAdjusterAuthority>,
    pub(super) permissions: Arc<crate::native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority>,
}

impl ManagedCrashBridgeContext {
    pub(crate) fn new(ingress: ManagedCrashIngressAttachment,
        memory_trim_query: Arc<dyn Fn() -> i32 + Send + Sync>,
        incoming_users: Arc<crate::native_activity_manager_runtime::user_controller::UserControllerAuthority>,
        processes: ProcessListAuthority,
        permissions: Arc<crate::native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority>,
        oom_adjuster: Arc<crate::native_activity_manager_runtime::oom_adjuster::OomAdjusterAuthority>) -> Self {
        Self { ingress, memory_trim_query, incoming_users, processes, permissions, oom_adjuster }
    }
}

#[repr(C)]
#[doc(hidden)]
pub struct NativeActivityManagerManagedCrashString {
    chars: *const u16,
    length: usize,
    present: u8,
}

#[repr(C)]
#[doc(hidden)]
pub struct NativeActivityManagerManagedCrashInfo {
    exception_handler_class_name: NativeActivityManagerManagedCrashString,
    exception_class_name: NativeActivityManagerManagedCrashString,
    exception_message: NativeActivityManagerManagedCrashString,
    throw_file_name: NativeActivityManagerManagedCrashString,
    throw_class_name: NativeActivityManagerManagedCrashString,
    throw_method_name: NativeActivityManagerManagedCrashString,
    throw_line_number: i32,
    stack_trace: NativeActivityManagerManagedCrashString,
    crash_tag: NativeActivityManagerManagedCrashString,
}

#[repr(C)]
#[doc(hidden)]
pub struct NativeActivityManagerManagedCrashStatus {
    exception_code: i32,
    message: *mut c_char,
    // One owned Runtime handle on Original only. Code/message are then unused.
    original_failure: *mut c_void,
}

fn decode_optional_utf16(
    value: &NativeActivityManagerManagedCrashString,
    field: &str,
) -> Result<Option<String>, Status> {
    match value.present {
        0 => {
            if !value.chars.is_null() || value.length != 0 {
                return Err(illegal_argument(format!(
                    "managed crash {field} carries bytes while marked absent"
                )));
            }
            Ok(None)
        }
        1 => {
            if value.chars.is_null() && value.length != 0 {
                return Err(illegal_argument(format!(
                    "managed crash {field} has a null UTF-16 pointer with nonzero length"
                )));
            }
            let units = if value.length == 0 {
                &[]
            } else {
                // SAFETY: the C++ libbinder bridge owns this String16 through the synchronous
                // FFI call and supplies its complete length. This function copies it before the
                // call returns.
                unsafe { slice::from_raw_parts(value.chars, value.length) }
            };
            String::from_utf16(units)
                .map(Some)
                .map_err(|_| illegal_argument(format!("managed crash {field} is not valid UTF-16")))
        }
        _ => Err(illegal_argument(format!(
            "managed crash {field} has invalid optional-string presence"
        ))),
    }
}

fn decode_crash_info(
    wire: *const NativeActivityManagerManagedCrashInfo,
) -> Result<Option<ManagedCrashInfo>, Status> {
    if wire.is_null() {
        return Ok(None);
    }
    // SAFETY: the C++ bridge passes either null or a pointer to one stack-local value that stays
    // live for this synchronous call. Every field is copied into Rust-owned storage below.
    let wire = unsafe { &*wire };
    Ok(Some(ManagedCrashInfo {
        exception_handler_class_name: decode_optional_utf16(
            &wire.exception_handler_class_name,
            "exceptionHandlerClassName",
        )?,
        exception_class_name: decode_optional_utf16(
            &wire.exception_class_name,
            "exceptionClassName",
        )?,
        exception_message: decode_optional_utf16(&wire.exception_message, "exceptionMessage")?,
        throw_file_name: decode_optional_utf16(&wire.throw_file_name, "throwFileName")?,
        throw_class_name: decode_optional_utf16(&wire.throw_class_name, "throwClassName")?,
        throw_method_name: decode_optional_utf16(&wire.throw_method_name, "throwMethodName")?,
        throw_line_number: wire.throw_line_number,
        stack_trace: decode_optional_utf16(&wire.stack_trace, "stackTrace")?,
        crash_tag: decode_optional_utf16(&wire.crash_tag, "crashTag")?,
    }))
}

fn take_application_thread(application_thread: *mut AIBinder) -> Result<Option<SpIBinder>, Status> {
    if application_thread.is_null() {
        return Ok(None);
    }
    // SAFETY: C++ transfers exactly one owned AIBinder strong reference for a non-null app
    // Binder. `SpIBinder` takes that reference even when the later owner handoff is unready.
    unsafe { new_spibinder(application_thread) }
        .map(Some)
        .ok_or_else(|| illegal_state("managed crash application-thread Binder conversion failed"))
}

fn with_context<T>(
    context: *mut c_void,
    call: impl FnOnce(&ManagedCrashBridgeContext) -> Result<T, ManagedCrashIngressError>,
) -> Result<T, ManagedCrashIngressError> {
    if context.is_null() {
        return Err(illegal_state("managed crash Binder context is null").into());
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the C++ BBinder owns this allocation for every transaction dispatched through
        // it and destroys it only after the Binder is no longer reachable.
        call(unsafe { &*context.cast::<ManagedCrashBridgeContext>() })
    }))
    .unwrap_or_else(|_| Err(illegal_state("managed crash owner handoff panicked").into()))
}

/// Original public IActivityManager transaction197, on the same published Binder.
///
/// # Safety
/// The C++ Binder owns `context` for this call; `level` is a writable int32 output.
#[no_mangle]
pub unsafe extern "C" fn native_activity_manager_get_memory_trim_level(
    context: *mut c_void, calling_uid: u32, level: *mut i32,
) -> NativeActivityManagerManagedCrashStatus {
    let context = &*context.cast::<ManagedCrashBridgeContext>();
    match super::query_memory_trim_level(context.memory_trim_query.as_ref(), calling_uid) {
        Ok(value) => { *level = value; status_ok() },
        Err(error) => status_error(error),
    }
}

/// Original IActivityManager transaction95 on the same published activity Binder.
/// # Safety
/// The Binder retains context and the two borrowed UTF-16 strings; resolved is writable.
#[no_mangle]
pub unsafe extern "C" fn native_activity_manager_handle_incoming_user(
    context: *mut c_void, pid: i32, uid: i32, requested: i32,
    allow_all: bool, require_full: bool,
    name: *const NativeActivityManagerManagedCrashString,
    package: *const NativeActivityManagerManagedCrashString, resolved: *mut i32,
) -> NativeActivityManagerManagedCrashStatus {
    let context = &*context.cast::<ManagedCrashBridgeContext>();
    let result = (|| {
        let name = decode_optional_utf16(&*name, "incoming-user name")?;
        let package = decode_optional_utf16(&*package, "incoming-user package")?;
        super::incoming_user::resolve(&context.incoming_users, pid, uid, requested,
            allow_all, require_full, name.as_deref(), package.as_deref())
    })();
    match result {
        Ok(value) => { *resolved = value; status_ok() },
        Err(error) => NativeActivityManagerManagedCrashStatus {
            exception_code: error.exception_code() as i32,
            // Do not add the Status diagnostic prefix to UserController's denial message.
            message: CString::new(error.exception_message()).ok()
                .map(CString::into_raw).unwrap_or(ptr::null_mut()),
            original_failure: ptr::null_mut(),
        },
    }
}

fn status_ok() -> NativeActivityManagerManagedCrashStatus {
    NativeActivityManagerManagedCrashStatus {
        exception_code: ExceptionCode::NONE as i32,
        message: ptr::null_mut(),
        original_failure: ptr::null_mut(),
    }
}

fn status_error(status: Status) -> NativeActivityManagerManagedCrashStatus {
    let mut exception_code = status.exception_code() as i32;
    if exception_code == ExceptionCode::NONE as i32
        || exception_code == ExceptionCode::TRANSACTION_FAILED as i32
    {
        exception_code = ExceptionCode::ILLEGAL_STATE as i32;
    }
    let message = CString::new(status.get_description())
        .ok()
        .map(CString::into_raw)
        .unwrap_or(ptr::null_mut());
    NativeActivityManagerManagedCrashStatus {
        exception_code,
        message,
        original_failure: ptr::null_mut(),
    }
}

/// Releases the C++ BBinder-owned Rust context exactly once at Binder destruction.
#[no_mangle]
pub unsafe extern "C" fn native_activity_manager_managed_crash_context_destroy(
    context: *mut c_void,
) {
    if !context.is_null() {
        // SAFETY: C++ transfers the original Box allocation exactly once from its destructor.
        unsafe { drop(Box::from_raw(context.cast::<ManagedCrashBridgeContext>())) };
    }
}

/// Releases a message allocated for the C++ synchronous Binder exception reply.
#[no_mangle]
pub unsafe extern "C" fn native_activity_manager_managed_crash_status_message_destroy(
    message: *mut c_char,
) {
    if !message.is_null() {
        // SAFETY: `status_error` allocated this with `CString::into_raw`; C++ calls this once.
        unsafe { drop(CString::from_raw(message)) };
    }
}

/// Receives exactly one already-decoded API-34 `handleApplicationCrash` transaction.
///
/// This is synchronous and deliberately does not create a new Binder call, clear identity, or
/// post work. Until the concrete AMS prelude/AppErrors route is composed, it returns an ordinary
/// synchronous IllegalState exception; RuntimeInit catches reporting failures and performs its
/// original kill/exit in `finally`.
#[no_mangle]
pub unsafe extern "C" fn native_activity_manager_handle_managed_crash(
    context: *mut c_void,
    application_thread: *mut AIBinder,
    crash_info: *const NativeActivityManagerManagedCrashInfo,
    calling_pid: i32,
    calling_uid: i32,
) -> NativeActivityManagerManagedCrashStatus {
    let result = with_context(context, |context| {
        let caller = ManagedCrashCaller {
            pid: calling_pid,
            uid: u32::try_from(calling_uid).map_err(|_| {
                illegal_argument(format!(
                    "managed crash caller UID {calling_uid} is negative"
                ))
            })?,
        };
        let application_thread = take_application_thread(application_thread)?;
        let crash_info = decode_crash_info(crash_info)?;
        context
            .ingress
            .deliver(caller, application_thread, crash_info)
    });
    match result {
        Ok(()) => status_ok(),
        Err(ManagedCrashIngressError::Native(status)) => status_error(status),
        Err(ManagedCrashIngressError::Original(failure)) =>
            status_original(super::render_thread::on_transact_failure(failure, 13)),
    }
}

fn status_original(failure: CallbackFailure) -> NativeActivityManagerManagedCrashStatus {
    NativeActivityManagerManagedCrashStatus {
        exception_code: ExceptionCode::NONE as i32,
        message: ptr::null_mut(),
        original_failure: failure.into_owned_handle(),
    }
}

/// Takes the existing Framework entry failure before the transaction-13 decoder.
/// This is outside AMS.onTransact, so its failure bypasses AMS's RuntimeException hook.
/// # Safety
/// `session` is C++'s same live Framework platform scope. Any returned Original handle
/// transfers once to write_original_failure, including decoder/early-return completion.
// ABI-INTEROP: JavaBBinder, BBinder::onTransact
#[no_mangle]
pub unsafe extern "C" fn native_activity_manager_managed_crash_begin(
    session: *mut c_void,
) -> NativeActivityManagerManagedCrashStatus {
    match native_framework::native_framework_binder_dispatch_owner::begin_original_body(session) {
        Ok(()) => status_ok(),
        Err(failure) => status_original(failure),
    }
}

/// Completes only the Original branch through Binder's existing
/// catch/write/outer-report policy. C++ owns the enclosing finally.
/// # Safety
/// `failure` transfers one live owned CF; `session` is this transaction's live
/// platform scope. `reply` borrows its same AParcel, or null for release on a
/// rejected null reply. No error vtable, APP object or borrowed Parcel escapes.
// ABI-INTEROP: JavaBBinder, BBinder::onTransact
#[no_mangle]
pub unsafe extern "C" fn native_activity_manager_managed_crash_write_original_failure(
    failure: *mut c_void, session: *mut c_void, reply: *mut c_void,
) -> i32 {
    use native_framework::native_framework_binder_dispatch_owner::{self as recovery, OriginalSyncReply};
    let failure = CallbackFailure::from_owned_handle(failure);
    let Some(mut reply) = binder::binder_impl::BorrowedParcel::from_raw(reply.cast()) else {
        // The existing transaction-13 decoder rejects null reply before owner entry.
        // Retire any transferred handle even for a malformed language-boundary call.
        return binder::StatusCode::BAD_VALUE as i32;
    };
    if recovery::native_framework_binder_dispatch_owner_mode(session) == 2 {
        let remote = native_framework::native_binder_death::is_remote_callback_failure(&failure);
        let original = native_framework::native_binder_failure_sdk::callback_failure_local_exception(failure);
        let caught = recovery::native_framework_binder_dispatch_owner_report_oneway_exception(
            session, &original, remote);
        // Defer the original outer report until C++ has finished with the real Parcels.
        recovery::native_framework_binder_dispatch_owner_end(session);
        return if caught { 0 } else { binder::StatusCode::UNKNOWN_TRANSACTION as i32 };
    }
    let result = match recovery::recover_original_sync_failure(session, failure, &mut reply) {
        Ok(result) => Ok(result),
        Err(failure) => recovery::escape_original_sync_failure(session, failure),
    };
    match result {
        Ok(OriginalSyncReply::Written) => 0,
        Ok(OriginalSyncReply::Escaped(status)) => status as i32,
        Err(failure) => {
            // An out-of-contract non-inbound scope cannot encode this failure.
            // Keep the same lease for its original outer report, never a fake Status.
            let remote = native_framework::native_binder_death::is_remote_callback_failure(&failure);
            let original = native_framework::native_binder_failure_sdk::callback_failure_local_exception(failure);
            recovery::native_framework_binder_dispatch_owner_report_oneway_exception(session, &original, remote);
            recovery::native_framework_binder_dispatch_owner_end(session);
            binder::StatusCode::INVALID_OPERATION as i32
        }
    }
}

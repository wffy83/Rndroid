// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Framework Binder's marked remote-dispatch entry scope.
//!
//! This owner captures actual libbinder transaction facts at a selected NDK stub's pre-header
//! boundary so token-validation failures retain Binder.java's entry/catch/finally order. It does
//! not install a generic AIDL policy or change HAL endpoints. Its one-way warning preserves the
//! original Native status category/message and, when supplied, the original captured leaf.
//! It never manufactures a Java stack. Unencodable RuntimeException leaves escape Parcel
//! after its zero code, then reach JavaBinder's report after trace, observer and work-source
//! cleanup. Producer-declared true Error alone reaches the original current Thread uncaught path.
//! BinderCallsStats owns its observer/counters separately; this scope only calls that original
//! observer at the same entry, exception, and finally positions as Binder.java.
#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(not(native_framework_libcore))]
extern crate self as native_framework_binder_dispatch_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_binder_calls_stats;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_binder_process::BinderTransactionContext;
use native_throwable_print_abi::LocalExceptionReadout;
use std::{cell::RefCell, ffi::c_void};

#[repr(C)]
#[derive(Clone, Copy)]
struct Runtime {
    inbound: u8,
    oneway: u8,
    flags: u32,
}

#[repr(u8)]
#[derive(Clone, Copy)]
enum Mode {
    NotInbound = 0,
    InboundSynchronous = 1,
    InboundOneway = 2,
}

const EX_TRANSACTION_FAILED: i32 = -129;
const EX_SECURITY: i32 = -1;
const EX_BAD_PARCELABLE: i32 = -2;
const EX_ILLEGAL_ARGUMENT: i32 = -3;
const EX_NULL_POINTER: i32 = -4;
const EX_ILLEGAL_STATE: i32 = -5;
const EX_NETWORK_MAIN_THREAD: i32 = -6;
const EX_UNSUPPORTED_OPERATION: i32 = -7;
const EX_SERVICE_SPECIFIC: i32 = -8;

const FAILURE_ORIGIN_SERVICE: u8 = 1;
const FAILURE_ORIGIN_PARCEL_DECODE: u8 = 2;
const FAILURE_ORIGIN_INTERFACE_HEADER: u8 = 3;

#[derive(Eq, PartialEq)]
struct EndpointKey {
    binder_class: Vec<u8>,
    method_name: Vec<u8>,
    transaction_code: i32,
}

struct Session {
    // The option is intentionally empty for a local/direct generated-stub invocation. Java's
    // execTransact is not entered there, so creating/restoring a work-source scope would be a
    // new side effect.
    transaction: Option<BinderTransactionContext>,
    trace_started: bool,
    mode: Mode,
    transaction_flags: u32,
    #[cfg(target_os = "android")]
    noted_collection_started: bool,
    #[cfg(target_os = "android")]
    entry_failure: Option<native_handler_runtime::CallbackFailure>,
    // One snapshot returned by BinderCallsStats.callStarted. It stays attached to this exact
    // transaction even if Settings disables/replaces the process observer during the body.
    call_stats: Option<crate::native_binder_calls_stats::CallHandle>,
    // callStarted precedes Binder's inner catch/trace/AppOps scope; its failure escapes directly.
    observer_start_failed: bool,
    // A session exists on this stack only from the opt-in NDK pre-header callback until the
    // selected generated transaction claims it, the header fails, or the NDK completion fallback
    // releases it. It is never used to classify a different endpoint.
    endpoint: Option<EndpointKey>,
    body_claimed: bool,
    finished: bool,
    // Parcel.writeException rethrows an unencodable RuntimeException. Retain that exact
    // object until both Java finally scopes have ended, then run JavaBinder's outer report.
    uncaught: Option<binder::LocalException>,
    // A typed NDK callback has no parcels. Its original uncaught outcome waits for the same
    // hook's completion/finally; retaining this readout does not classify an opaque failure.
    fatal_after_finally: bool,
    uncaught_escape: bool,
    fatal_original: Option<binder::LocalException>,
}

impl Session {
    fn start_noted_collection(&mut self) {
        #[cfg(target_os = "android")]
        if self.transaction_flags & 2 != 0 {
            if let Some(uid) = self.transaction.as_ref().map(|transaction| transaction.calling_uid() as i32)
                .filter(|uid| *uid != -1) {
                match crate::native_appops_framework_noted::start_noted_appops_collection(uid) {
                    Ok(()) => self.noted_collection_started = true,
                    Err(failure) => self.entry_failure = Some(failure),
                }
            }
        }
    }

    #[cfg(target_os = "android")]
    fn finish_noted_collection(&mut self) -> Result<(), native_handler_runtime::CallbackFailure> {
        if !self.noted_collection_started { return Ok(()); }
        // The original inner finally executes once, including when remove itself fails.
        self.noted_collection_started = false;
        crate::native_appops_framework_noted::finish_noted_appops_collection()
    }

    unsafe fn finish(&mut self, parcel: *const c_void, request_size: i32, reply_size: i32) {
        if self.finished {
            return;
        }
        #[cfg(target_os = "android")]
        {
            // Selected typed bodies finish explicitly before handling their result. This
            // fallback also covers the pre-header/typed-no-parcel completion and unwinding.
            let failure = self.finish_noted_collection().err().or_else(|| self.entry_failure.take());
            if let Some(failure) = failure {
                self.uncaught = Some(native_binder_failure_sdk::callback_failure_local_exception(failure));
                self.uncaught_escape = true;
            }
        }
        // Binder.java's finally ends the AIDL trace before observer.callEnded.
        if self.trace_started {
            native_framework_binder_dispatch_trace_end();
            self.trace_started = false;
        }
        if let Some(call) = self.call_stats.take() {
            let work_source = native_framework_binder_dispatch_read_calling_work_source_uid(parcel);
            call.finish(request_size, reply_size, work_source);
        }
        self.finished = true;
    }
}

struct PreopenedSessions(Vec<*mut Session>);

impl Drop for PreopenedSessions {
    fn drop(&mut self) {
        // A normal NDK callback consumes every entry. This only covers thread teardown after an
        // abnormal escape between before-header and completion, where preserving an observer
        // lease/releasing the BinderTransactionContext is safer than leaking it indefinitely.
        for session in self.0.drain(..) {
            unsafe { drop(Box::from_raw(session)) };
        }
    }
}

thread_local! {
    static PREOPENED_SESSIONS: RefCell<PreopenedSessions> = RefCell::new(PreopenedSessions(Vec::new()));
}

impl Drop for Session {
    fn drop(&mut self) {
        if !self.finished {
            // Selected generated bodies always call finish with their original parcels. This is
            // only an unwind/misuse release backstop: it releases the snapshot rather than
            // leaking a pooled BinderCallsStats session, but has no fabricated Parcel contents.
            unsafe { self.finish(std::ptr::null(), 0, 0) };
        }
        let caller = self.transaction.as_ref().map(|value| (value.calling_pid(), value.calling_uid()));
        drop(self.transaction.take());
        #[cfg(target_os = "android")]
        if let (Some(original), Some((pid, uid))) =
            (self.uncaught.take().or_else(|| {
                if self.fatal_after_finally { self.fatal_original.take() } else { None }
            }), caller) {
            // JavaBBinder reports after Binder's finally and identity restoration. The same
            // retained original is kept through Log.e and, only for true Error, Thread dispatch.
            unsafe { report_java_binder_exception(&original, pid, uid, self.endpoint.as_ref()); }
        }
        #[cfg(not(target_os = "android"))]
        {
            if let (Some(original), Some((pid, uid))) = (self.uncaught.take(), caller) {
                let message = format!("*** Uncaught remote exception! Exceptions are not yet supported \
                    across processes. Client PID {pid} UID {uid}.");
                unsafe { log_runtime_exception(&original, 6, "JavaBinder", &message); }
            }
            if self.fatal_after_finally { std::process::abort(); }
        }
    }
}

#[cfg(target_os = "android")]
extern "C" {
    fn native_framework_binder_dispatch_clear_reply(parcel: *mut c_void);
}

/// Result of the selected platform Rust stub's original synchronous exception boundary.
/// An error return retains the caller's exact CallbackFailure: it is not an encoded reply.
#[cfg(target_os = "android")]
pub enum OriginalSyncReply {
    /// Original Parcel exception header/message written; caller completes its ordinary finally.
    Written,
    /// JavaBBinder's original report runs after NDK finally; return this actual outer status.
    Escaped(binder::StatusCode),
}

/// Takes an actual pre-header start failure before the selected Stub reads arguments or runs
/// its service. The same object then follows that Stub's ordinary Binder exception boundary.
/// # Safety
/// `session` is the current thread's live platform Transaction, borrowed only for this call.
#[cfg(target_os = "android")]
pub unsafe fn begin_original_body(session: *mut c_void)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    let session = &mut *session.cast::<Session>();
    match session.entry_failure.take() { Some(failure) => Err(failure), None => Ok(()) }
}

/// Original inner finally, before Binder's catch writes any exception reply. A failure here
/// replaces the pending body outcome, rather than being dropped or converted into success.
/// # Safety
/// `session` is the current thread's same unfinished platform Transaction.
#[cfg(target_os = "android")]
pub unsafe fn finish_original_body(session: *mut c_void)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    (*session.cast::<Session>()).finish_noted_collection()
}

/// Keeps a selected generated decoder's existing Native status representation. Its original
/// checked/unchecked Throwable is not invented from a collapsed StatusCode. AppOps' inner
/// finally still precedes report/clear/write, and its Parcel prefix precedes that status.
/// # Safety
/// `session` and `reply` belong to this thread's same unfinished platform Transaction.
#[cfg(target_os = "android")]
pub unsafe fn recover_native_decode_failure(session: *mut c_void, status: binder::StatusCode,
    reply: &mut binder::binder_impl::BorrowedParcel<'_>) -> Result<(), binder::StatusCode> {
    use binder::unstable_api::AsNative;
    if let Err(failure) = finish_original_body(session) {
        return complete_original_failure(session, failure, reply);
    }
    let state = &mut *session.cast::<Session>();
    report_failure(state, FAILURE_ORIGIN_PARCEL_DECODE, EX_TRANSACTION_FAILED,
        status as i32, 0, false, std::ptr::null(), 0, None);
    match state.mode {
        Mode::InboundOneway => Ok(()),
        Mode::NotInbound => Err(status),
        Mode::InboundSynchronous => {
            native_framework_binder_dispatch_clear_reply(reply.as_native_mut().cast());
            if let Err(failure) = crate::native_appops_framework_noted::prefix_parcel_with_appops_if_needed(reply) {
                return complete_original_failure(session, failure, reply);
            }
            reply.write(&binder::Status::from(status))
        }
    }
}

/// Completes the original typed selected-Stub failure without a Rust-owner C round trip.
/// An escaped failure leaves the session unfinished for the existing NDK completion/finally.
/// # Safety
/// `session` and `reply` belong to this thread's same unfinished platform Transaction.
#[cfg(target_os = "android")]
pub unsafe fn complete_original_failure(session: *mut c_void,
    failure: native_handler_runtime::CallbackFailure,
    reply: &mut binder::binder_impl::BorrowedParcel<'_>) -> Result<(), binder::StatusCode> {
    if (*session.cast::<Session>()).observer_start_failed {
        let state = &mut *session.cast::<Session>();
        state.uncaught = Some(native_binder_failure_sdk::callback_failure_local_exception(failure));
        state.uncaught_escape = true;
        return Err(binder::StatusCode::UNKNOWN_TRANSACTION);
    }
    let result = unsafe { recover_entered_failure(session, failure, Some(reply)) };
    match result {
        Ok(OriginalSyncReply::Written) => Ok(()),
        Ok(OriginalSyncReply::Escaped(status)) => Err(status),
        Err(failure) => {
            // A direct, non-ingress invocation has no Binder catch. Keep its exact failure
            // in the same owner for report/release; do not manufacture an exception reply.
            let state = &mut *session.cast::<Session>();
            state.uncaught = Some(native_binder_failure_sdk::callback_failure_local_exception(failure));
            state.uncaught_escape = true;
            Err(binder::StatusCode::UNKNOWN_TRANSACTION)
        }
    }
}

/// Original Binder.execTransact catch followed by Parcel.writeException.
/// Runtime and checked-Remote keep their original catch/write behavior. Unknown readout/encoding,
/// and non-sync mode keep the same owned failure in Err.
/// # Safety
/// session is this thread's unfinished Transaction; reply is its same borrowed live Parcel.
#[cfg(target_os = "android")]
pub unsafe fn recover_original_sync_failure(session: *mut c_void,
    failure: native_handler_runtime::CallbackFailure,
    reply: &mut binder::binder_impl::BorrowedParcel<'_>)
    -> Result<OriginalSyncReply, native_handler_runtime::CallbackFailure> {
    use binder::unstable_api::AsNative;
    let Some(session) = session.cast::<Session>().as_mut() else { return Err(failure); };
    if session.finished || !matches!(session.mode, Mode::InboundSynchronous) {
        return Err(failure);
    }
    if session.observer_start_failed {
        session.uncaught = Some(native_binder_failure_sdk::callback_failure_local_exception(failure));
        session.uncaught_escape = true;
        return Ok(OriginalSyncReply::Escaped(binder::StatusCode::UNKNOWN_TRANSACTION));
    }
    let failure = match session.finish_noted_collection() {
        Ok(()) => failure, Err(failure) => failure,
    };
    let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) else { return Err(failure); };
    let Some(root) = readout.root() else { return Err(failure); };
    let Some(description) = root.description.as_ref() else { return Err(failure); };
    let Some(name) = description.class_name() else { return Err(failure); };
    // Binder catches the producer's checked RemoteException too. Parcel.writeException
    // writes code zero, clears gathered violations, then throws RuntimeException(same cause).
    if native_binder_death::is_remote_callback_failure(&failure) {
        if let Some(call) = session.call_stats.as_mut() {
            call.threw(name);
        }
        native_framework_binder_dispatch_clear_reply(reply.as_native_mut().cast());
        return match crate::native_parcel_owner::write_scalar_exception(reply, &failure) {
            Ok(()) => Ok(OriginalSyncReply::Written),
            Err(failure) => defer_sync_callback_failure(session, failure),
        };
    }
    // True Error is never caught by Binder's RuntimeException catch. Known checked exceptions
    // other than Remote escape too; unavailable type facts do not become RuntimeException.
    if !readout.operations.runtime_exception {
        if !readout.operations.java_error && description.catch_membership().is_none() {
            return Err(failure);
        }
        let original = native_binder_failure_sdk::callback_failure_local_exception(failure);
        session.uncaught = Some(original);
        session.uncaught_escape = true;
        return Ok(OriginalSyncReply::Escaped(binder::StatusCode::UNKNOWN_TRANSACTION));
    }
    let Some(code) = description.parcel_exception_code() else { return Err(failure); };
    // Parcelable bodies still require their separate declaring-owner capability.
    if !(-8..=0).contains(&code)
        && !(code == -9 && native_throwable_sdk::has_catch_membership(
            &failure, native_throwable_sdk::CatchMembership::ParcelableException))
    {
        return Err(failure);
    }
    if let Some(call) = session.call_stats.as_mut() {
        call.threw(name);
    }
    native_framework_binder_dispatch_clear_reply(reply.as_native_mut().cast());
    match crate::native_parcel_owner::write_scalar_exception(reply, &failure) {
        Ok(()) => Ok(OriginalSyncReply::Written),
        Err(failure) => defer_sync_callback_failure(session, failure),
    }
}

/// Gives the same still-owned synchronous failure to JavaBBinder's outer report after NDK
/// finally. No fabricated Status, success reply, or classification is introduced for Unknown.
/// Direct selected ActivityClient calls instead return their original Result<_,CallbackFailure>.
/// # Safety
/// session is this thread's same unfinished inbound synchronous platform Transaction.
#[cfg(target_os = "android")]
pub unsafe fn escape_original_sync_failure(session: *mut c_void,
    failure: native_handler_runtime::CallbackFailure)
    -> Result<OriginalSyncReply, native_handler_runtime::CallbackFailure> {
    let Some(session) = session.cast::<Session>().as_mut() else { return Err(failure); };
    if session.finished || !matches!(session.mode, Mode::InboundSynchronous)
        || session.uncaught.is_some() {
        return Err(failure);
    }
    defer_sync_callback_failure(session, failure)
}

/// Recovers an attached Binder's failure in the same unfinished inbound scope.
#[cfg(target_os = "android")]
pub(crate) unsafe fn recover_attached_failure(
    session: *mut c_void,
    failure: native_handler_runtime::CallbackFailure,
    reply: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
) -> Result<OriginalSyncReply, native_handler_runtime::CallbackFailure> {
    let Some(state) = session.cast::<Session>().as_ref() else { return Err(failure); };
    if state.finished || matches!(state.mode, Mode::NotInbound) { return Err(failure); }
    unsafe { recover_entered_failure(session, failure, reply) }
}

#[cfg(target_os = "android")]
unsafe fn recover_entered_failure(
    session: *mut c_void,
    failure: native_handler_runtime::CallbackFailure,
    reply: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
) -> Result<OriginalSyncReply, native_handler_runtime::CallbackFailure> {
    // Binder's inner AppOps finally runs before either catch block. Its failure replaces
    // the service result inside the same scope.
    let failure = match finish_original_body(session) {
        Ok(()) => failure, Err(failure) => failure,
    };
    if matches!((*session.cast::<Session>()).mode, Mode::InboundOneway) {
        let remote = native_binder_death::is_remote_callback_failure(&failure);
        let original = native_binder_failure_sdk::callback_failure_local_exception(failure);
        let caught = native_framework_binder_dispatch_owner_report_oneway_exception(
            session, &original, remote);
        return Ok(if caught { OriginalSyncReply::Written }
            else { OriginalSyncReply::Escaped(binder::StatusCode::UNKNOWN_TRANSACTION) });
    }
    let Some(reply) = reply else { return Err(failure); };
    recover_original_sync_failure(session, failure, reply)
        .or_else(|failure| escape_original_sync_failure(session, failure))
}

/// C layout of the original Binder Stub exception completion. A failure outside a
/// live inbound scope is returned owned, not guessed, logged or silently dropped.
#[cfg(target_os = "android")]
#[repr(C)]
pub struct StubFailureResult {
    /// Whether ordinary Stub finally can run now.
    pub completed: bool,
    /// Original NDK outer status for an escaped failure.
    pub status: i32,
    /// Nullable original failure not admitted by this actual scope.
    pub failure: *mut c_void,
}

/// Completes an actual public Binder.onTransact subclass's exception boundary using
/// the sole Framework Binder/Parcel owners, including the original outer report.
/// # Safety
/// `session` is this thread's live SDK Transaction and `reply` its borrowed Parcel.
/// `failure` transfers one original owned CallbackFailure; the result transfers any
/// unhandled failure back to that same caller. No Rust owner layout crosses this ABI.
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_binder_sdk_on_transact_failure(
    session: *mut c_void, failure: *mut c_void, reply: *mut c_void,
) -> StubFailureResult {
    let failure = native_handler_runtime::CallbackFailure::from_owned_handle(failure);
    let mut reply = binder::binder_impl::BorrowedParcel::from_raw(reply.cast());
    let result = unsafe { recover_attached_failure(session, failure, reply.as_mut()) };
    match result {
        Ok(OriginalSyncReply::Written) => StubFailureResult {
            completed: true, status: 0, failure: std::ptr::null_mut(),
        },
        Ok(OriginalSyncReply::Escaped(status)) => StubFailureResult {
            completed: false, status: status as i32, failure: std::ptr::null_mut(),
        },
        Err(failure) => StubFailureResult {
            completed: false, status: binder::StatusCode::INVALID_OPERATION as i32,
            failure: failure.into_owned_handle(),
        },
    }
}

#[cfg(target_os = "android")]
unsafe fn defer_sync_callback_failure(session: &mut Session,
    failure: native_handler_runtime::CallbackFailure)
    -> Result<OriginalSyncReply, native_handler_runtime::CallbackFailure> {
    session.uncaught = Some(native_binder_failure_sdk::callback_failure_local_exception(failure));
    session.uncaught_escape = true;
    Ok(OriginalSyncReply::Escaped(binder::StatusCode::UNKNOWN_TRANSACTION))
}

#[cfg(target_os = "android")]
unsafe fn report_java_binder_exception(original: &binder::LocalException, pid: i32, uid: u32,
    endpoint: Option<&EndpointKey>) {
    let mut message = format!("*** Uncaught remote exception! Exceptions are not yet supported \
        across processes. Client PID {pid} UID {uid}.");
    // An opaque native Stub already retained this original method descriptor
    // for entry/completion pairing. Reuse it only on failure; no new registry,
    // per-call capture or request payload is added for diagnostics.
    if let Some(endpoint) = endpoint {
        message.push_str(&format!(" Endpoint {}#{} code={}.",
            String::from_utf8_lossy(&endpoint.binder_class),
            String::from_utf8_lossy(&endpoint.method_name), endpoint.transaction_code));
    }
    let Some(readout) = original.readout().cast::<LocalExceptionReadout>().as_ref() else {
        crate::native_log_output::error(crate::native_log_output::MAIN, "JavaBinder", &format!(
            "{message} Original Throwable readout unavailable: description unavailable"));
        return;
    };
    // Original binder_report_exception uses Log.e for every original Throwable, not only
    // RuntimeException. Unknown remains a Native diagnostic and is never classified as Error.
    log_original_exception(original, readout, 6, "JavaBinder", &message);
    if !readout.java_error { return; }
    let failure = native_thread_client::UncaughtFailure {
        error: native_thread_client::Failure { payload: original.object(),
            destroy: None, describe: readout.describe },
        thread_death: readout.thread_death, print_stack: readout.print_stack,
        readout: native_throwable_print_abi::BorrowedException {
            context: original.object(), operations: *readout },
    };
    // Same already-attached Thread and original process handlers. No new Thread/attach/owner.
    let secondary = native_thread_client::Thread::current().dispatch_uncaught(&failure);
    match secondary {
        native_thread_client::DispatchResult::Handler(error) => {
            if !error.payload.is_null() { error.destroy.expect("handler failure release")(error.payload); }
        }
        native_thread_client::DispatchResult::Output(native_thread_client::OutputResult::Format(error)) => {
            if !error.payload.is_null() { error.destroy.expect("format failure release")(error.payload); }
        }
        native_thread_client::DispatchResult::Output(native_thread_client::OutputResult::Print(result)) => {
            for error in [result.primary.output.failure, result.suppressed.output.failure] {
                if !error.payload.is_null() { error.destroy.expect("output failure release")(error.payload); }
            }
        }
        _ => {}
    }
    // Java's report_java_lang_error falls back to FatalError if dispatch returns. Only this
    // producer-declared true Error reaches fatal; non-Error/unknown do not.
    std::process::abort();
}

extern "C" {
    fn native_framework_binder_dispatch_runtime() -> Runtime;
    fn native_framework_binder_dispatch_runtime_for_flags(flags: u32) -> Runtime;
    fn native_framework_binder_dispatch_trace_begin(name: *const u8, name_length: usize) -> bool;
    fn native_framework_binder_dispatch_trace_end();
    fn native_framework_binder_dispatch_read_calling_work_source_uid(parcel: *const c_void) -> i32;

}

fn mode_for_runtime(runtime: Runtime) -> Mode {
    if runtime.inbound == 0 {
        Mode::NotInbound
    } else if runtime.oneway == 0 {
        Mode::InboundSynchronous
    } else {
        Mode::InboundOneway
    }
}

unsafe fn metadata_span<'a>(data: *const u8, size: usize) -> Option<&'a [u8]> {
    if size == 0 {
        Some(&[])
    } else if data.is_null() {
        None
    } else {
        Some(unsafe { std::slice::from_raw_parts(data, size) })
    }
}

unsafe fn endpoint_key(
    binder_class: *const u8,
    binder_class_length: usize,
    method_name: *const u8,
    method_name_length: usize,
    transaction_code: i32,
) -> Option<EndpointKey> {
    let binder_class = unsafe { metadata_span(binder_class, binder_class_length) }?.to_vec();
    let method_name = unsafe { metadata_span(method_name, method_name_length) }?.to_vec();
    (!binder_class.is_empty() && !method_name.is_empty()).then_some(EndpointKey {
        binder_class,
        method_name,
        transaction_code,
    })
}

#[allow(clippy::too_many_arguments)] // One scalar C-ABI ingress; no alternate ownership carrier.
unsafe fn new_session(
    runtime: Runtime,
    trace_name: *const u8,
    trace_name_length: usize,
    binder_class: *const u8,
    binder_class_length: usize,
    method_name: *const u8,
    method_name_length: usize,
    transaction_code: i32,
    endpoint: Option<EndpointKey>,
    body_claimed: bool,
) -> Box<Session> {
    let mode = mode_for_runtime(runtime);
    // A selected native onTransact hook establishes the original JavaBBinder entry even for
    // same-process C++ callers. Non-hooked calls keep the existing driver/direct distinction;
    // neither path guesses this call's flags from an unrelated earlier transaction.
    let transaction = (runtime.inbound != 0).then(BinderTransactionContext::capture);
    let calling_uid = transaction
        .as_ref()
        .map(|transaction| transaction.calling_uid() as i32)
        .unwrap_or(0);
    // Binder.java calls its observer before it begins the AIDL trace.
    let mut call_stats = None;
    let mut observer_failure = None;
    if runtime.inbound != 0 {
        let metadata = unsafe {
            metadata_span(binder_class, binder_class_length)
                .zip(metadata_span(method_name, method_name_length))
        };
        if let Some((binder_class, method_name)) = metadata {
            match crate::native_binder_calls_stats::start_call(
                binder_class, method_name, transaction_code, calling_uid,
            ) {
                Ok(call) => call_stats = call,
                Err(original) => observer_failure = Some(original),
            }
        }
    }
    let observer_start_failed = observer_failure.is_some();
    let trace_started = !observer_start_failed && runtime.inbound != 0
        && !trace_name.is_null()
        && trace_name_length != 0
        && native_framework_binder_dispatch_trace_begin(trace_name, trace_name_length);
    let mut session = Box::new(Session {
        transaction,
        trace_started,
        mode,
        transaction_flags: runtime.flags,
        #[cfg(target_os = "android")]
        noted_collection_started: false,
        #[cfg(target_os = "android")]
        entry_failure: observer_failure,
        call_stats,
        observer_start_failed,
        endpoint,
        body_claimed,
        finished: false,
        uncaught: None,
        fatal_after_finally: false,
        uncaught_escape: false,
        fatal_original: None,
    });
    if !observer_start_failed { session.start_noted_collection(); }
    session
}

fn take_matching_preopened(key: &EndpointKey) -> *mut Session {
    PREOPENED_SESSIONS.with(|sessions| {
        let sessions = sessions.borrow();
        let Some(session) = sessions.0.last().copied() else {
            return std::ptr::null_mut();
        };
        // Keep the original NDK completion's ownership until actual parcels are available.
        // Claim only the immediate endpoint once. Keep its existing descriptor
        // through completion so the actual failure can identify its method.
        if unsafe { !(*session).body_claimed && (*session).endpoint.as_ref() == Some(key) } {
            unsafe { (*session).body_claimed = true; }
            session
        } else {
            std::ptr::null_mut()
        }
    })
}

fn preopened_mode(session: *mut Session) -> Mode {
    PREOPENED_SESSIONS.with(|sessions| {
        let sessions = sessions.borrow();
        if sessions.0.last().copied() == Some(session) {
            // The equality check happens before dereference, so a session claimed and dropped by
            // generated Rust is never dereferenced by the later NDK completion callback.
            unsafe { (*session).mode }
        } else {
            Mode::NotInbound
        }
    })
}

fn take_preopened(session: *mut Session) -> Option<Box<Session>> {
    PREOPENED_SESSIONS.with(|sessions| {
        let mut sessions = sessions.borrow_mut();
        if sessions.0.last().copied() == Some(session) {
            Some(unsafe { Box::from_raw(sessions.0.pop().unwrap()) })
        } else {
            None
        }
    })
}

#[allow(clippy::too_many_arguments)] // Preserve the complete existing Binder status fields.
unsafe fn report_failure(
    session: &mut Session,
    origin: u8,
    exception: i32,
    transaction: i32,
    service_specific: i32,
    remote_transport: bool,
    message: *const u8,
    message_length: usize,
    original: Option<&binder::LocalException>,
) -> u8 {
    #[cfg(target_os = "android")]
    if let Err(failure) = session.finish_noted_collection() {
        session.uncaught = Some(native_binder_failure_sdk::callback_failure_local_exception(failure));
        session.uncaught_escape = true;
        return 1;
    }
    let readout = original.and_then(|value| value.readout().cast::<LocalExceptionReadout>().as_ref());
    let runtime = readout.map_or(false, |value| value.runtime_exception);
    let remote_transport = remote_transport && !runtime;
    let root_name = original.zip(readout).and_then(|(value, readout)| {
        let view = (readout.root_view.or(readout.leaf_view)?)(value.object());
        view.description.as_ref()?.class_name()
    });
    if let Some(call) = session.call_stats.as_mut() {
        let exception_name = if let Some(name) = root_name {
            name
        } else if origin == FAILURE_ORIGIN_PARCEL_DECODE {
            "Native Binder request parcel decode failure"
        } else if remote_transport {
            // Binder.java's RemoteException catch branch is selected from the
            // actual transport failure, not merely AStatus's collapsed code.
            "android.os.RemoteException"
        } else {
            exception_name(exception)
        };
        call.threw(exception_name);
    }
    if matches!(session.mode, Mode::InboundSynchronous) && runtime && exception == EX_TRANSACTION_FAILED {
        session.uncaught = original.cloned();
        return 1; // Clear reply, write Parcel's zero exception code, then rethrow.
    }
    // Direct Framework methods/onTransact do not enter execTransact. Same-process C++ Parcel
    // calls through the selected native bridge DO, just like JavaBBinder::onTransact.
    if !matches!(session.mode, Mode::InboundOneway) {
        return 0;
    }
    if runtime {
        if let Some(original) = original {
            if log_runtime_exception(original, 5, "Binder",
                "Caught a RuntimeException from the binder stub implementation.") {
                return 0;
            }
        }
    }
    let message = if message_length == 0 {
        ""
    } else if message.is_null() {
        "<missing Native status message buffer>"
    } else {
        std::str::from_utf8(std::slice::from_raw_parts(message, message_length))
            .unwrap_or("<invalid UTF-8 Native status message>")
    };
    crate::native_log_output::warning(
        crate::native_log_output::MAIN,
        "Binder",
        &warning_text(
            origin,
            exception,
            transaction,
            service_specific,
            remote_transport,
            message,
        ),
    );
    0
}

// Log owns original cause filtering and printing. Binder retains the same exception across
// that call; neither owner reconstructs a Throwable or a class from Status/text.
unsafe fn log_runtime_exception(original: &binder::LocalException, priority: i32, tag: &str, text: &str) -> bool {
    let Some(readout) = original.readout().cast::<LocalExceptionReadout>().as_ref() else { return false; };
    if !readout.runtime_exception { return false; }
    log_original_exception(original, readout, priority, tag, text)
}

unsafe fn log_original_exception(original: &binder::LocalException, readout: &LocalExceptionReadout,
    priority: i32, tag: &str, text: &str) -> bool {
    // A Native diagnostic descriptor is not Throwable readout. Only a producer with
    // no print/view/cause capabilities AND no class facts takes this diagnostic path;
    // partial readout and real printer failures keep the original Log/catch path below.
    if readout.print_stack.is_none() && readout.leaf_view.is_none()
        && readout.root_view.is_none() && readout.get_cause.is_none()
        && !readout.unknown_host && !readout.dead_system && !readout.thread_death
        && !readout.runtime_exception && !readout.java_error {
        let mut description = Vec::<u8>::new();
        let described = if let Some(describe) = readout.describe.filter(|_| !original.object().is_null()) {
            // API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
            unsafe extern "C" fn emit(context: *mut c_void, data: *const u8, length: usize) {
                if length != 0 {
                    (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(data, length));
                }
            }
            // The same LocalException/OriginalLease retains its CF and independent
            // sources through describe, emit and this synchronous log's RETURN.
            describe(original.object(), (&mut description as *mut Vec<u8>).cast(), emit);
            true
        } else { false };
        let diagnostic = if !described { "description unavailable".into() }
            else if description.is_empty() { "description empty".into() }
            else { String::from_utf8_lossy(&description) };
        crate::native_log_output::record_utf16(crate::native_log_output::MAIN, priority,
            &tag.to_utf16_vec(),
            &format!("{text} Original Throwable readout unavailable: {diagnostic}")
                .to_utf16_vec());
        return true;
    }
    if let Err(failure) = crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, priority,
        &tag.to_utf16_vec(), &text.to_utf16_vec(),
        native_throwable_print_abi::BorrowedException { context: original.object(), operations: *readout }) {
        crate::native_log_output::warning(crate::native_log_output::MAIN, "JavaBinder",
            &format!("Failed trying to log exception, msg='{text}'\n"));
        // The original logging catch consumes its secondary error, including both owned
        // stream failures. Do not leak them or turn their text into the original exception.
        use native_throwable_print_abi::CallResult;
        let failures = match failure {
            CallResult::Format(error) => [Some(error), None],
            CallResult::Print(result) => [Some(result.primary.output.failure), Some(result.suppressed.output.failure)],
            _ => [None, None],
        };
        for error in failures.into_iter().flatten() {
            if !error.payload.is_null() { error.destroy.expect("original output failure owner")(error.payload); }
        }
    }
    true
}

fn exception_name(exception: i32) -> &'static str {
    match exception {
        EX_SECURITY => "java.lang.SecurityException",
        EX_BAD_PARCELABLE => "android.os.BadParcelableException",
        EX_ILLEGAL_ARGUMENT => "java.lang.IllegalArgumentException",
        EX_NULL_POINTER => "java.lang.NullPointerException",
        EX_ILLEGAL_STATE => "java.lang.IllegalStateException",
        EX_NETWORK_MAIN_THREAD => "android.os.NetworkOnMainThreadException",
        EX_UNSUPPORTED_OPERATION => "java.lang.UnsupportedOperationException",
        EX_SERVICE_SPECIFIC => "android.os.ServiceSpecificException",
        // `AStatus` deliberately collapses many low-level causes into this code. Do not invent a
        // Java RemoteException subclass that the Native producer did not retain.
        EX_TRANSACTION_FAILED => "Native transaction failure",
        _ => "Native AStatus exception",
    }
}

fn warning_text(
    origin: u8,
    exception: i32,
    transaction: i32,
    service_specific: i32,
    remote_transport: bool,
    message: &str,
) -> String {
    let source = match origin {
        FAILURE_ORIGIN_SERVICE => "service body",
        FAILURE_ORIGIN_PARCEL_DECODE => "request parcel decode",
        FAILURE_ORIGIN_INTERFACE_HEADER => "interface token validation",
        _ => "unknown Native dispatch stage",
    };
    let heading = if remote_transport {
        // Binder.java chooses this text for a one-way RemoteException.
        "Binder call failed."
    } else {
        // Binder.java chooses this text for a one-way RuntimeException.
        "Caught a RuntimeException from the binder stub implementation."
    };
    let detail = if origin == FAILURE_ORIGIN_PARCEL_DECODE {
        format!("Native Binder {source} failed with status {transaction}")
    } else if exception == EX_TRANSACTION_FAILED {
        format!("Native Binder {source} returned transaction status {transaction}")
    } else if exception == EX_SERVICE_SPECIFIC {
        format!(
            "Native Binder {source} returned {} (service-specific code {service_specific})",
            exception_name(exception)
        )
    } else {
        format!(
            "Native Binder {source} returned {} (AStatus exception {exception})",
            exception_name(exception)
        )
    };
    if message.is_empty() {
        format!("{heading}\n{detail}")
    } else {
        format!("{heading}\n{detail}: {message}")
    }
}

/// # Safety
/// All metadata spans are null only with zero length or readable immutable endpoint spans for this
/// call. This is reached only from a selected NDK class's before-header callback with actual
/// transaction flags (driver or same-process C++); its result is retained by the preopened stack until that
/// class either rejects the header or enters its generated Rust body.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_dispatch_owner_preopen(
    trace_name: *const u8,
    trace_name_length: usize,
    binder_class: *const u8,
    binder_class_length: usize,
    method_name: *const u8,
    method_name_length: usize,
    transaction_code: i32,
    flags: u32,
) -> *mut c_void {
    let runtime = native_framework_binder_dispatch_runtime_for_flags(flags);
    if runtime.inbound == 0 {
        return std::ptr::null_mut();
    }
    let Some(key) = endpoint_key(
        binder_class,
        binder_class_length,
        method_name,
        method_name_length,
        transaction_code,
    ) else {
        return std::ptr::null_mut();
    };
    let session = Box::into_raw(new_session(
        runtime,
        trace_name,
        trace_name_length,
        binder_class,
        binder_class_length,
        method_name,
        method_name_length,
        transaction_code,
        Some(key),
        false,
    ));
    PREOPENED_SESSIONS.with(|sessions| sessions.borrow_mut().0.push(session));
    session.cast()
}

/// # Safety
/// All metadata spans are null only with zero length or readable immutable endpoint spans for this
/// call. A selected preopened session for this exact endpoint is claimed when present; otherwise a
/// direct/non-hooked invocation gets the existing ordinary generated-stub scope.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_dispatch_owner_begin(
    trace_name: *const u8,
    trace_name_length: usize,
    binder_class: *const u8,
    binder_class_length: usize,
    method_name: *const u8,
    method_name_length: usize,
    transaction_code: i32,
) -> *mut c_void {
    let key = endpoint_key(
        binder_class,
        binder_class_length,
        method_name,
        method_name_length,
        transaction_code,
    );
    if let Some(key) = key.as_ref() {
        let session = take_matching_preopened(key);
        if !session.is_null() {
            return session.cast();
        }
    }
    let runtime = native_framework_binder_dispatch_runtime();
    Box::into_raw(new_session(
        runtime,
        trace_name,
        trace_name_length,
        binder_class,
        binder_class_length,
        method_name,
        method_name_length,
        transaction_code,
        key,
        true,
    ))
    .cast()
}

/// # Safety
/// `session` is the still-preopened session passed back by the selected NDK class hook. The result
/// is zero if it is no longer the matching thread-local context, preserving NDK's default error.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_dispatch_owner_report_header_failure(
    session: *mut c_void,
    reply: *mut c_void,
    result: *mut i32,
) -> u8 {
    let session = session.cast::<Session>();
    let mode = preopened_mode(session);
    if matches!(mode, Mode::NotInbound) {
        return mode as u8;
    }
    #[cfg(target_os = "android")]
    {
        let failure = (*session).finish_noted_collection().err()
            .or_else(|| (*session).entry_failure.take());
        if let Some(failure) = failure {
            // start/inner-finally failure takes precedence over the later rejected header.
            // Borrow only this real reply; the pre-existing NDK completion owns finally.
            if let Some(mut reply) = binder::binder_impl::BorrowedParcel::from_raw(reply.cast()) {
                result.write(match complete_original_failure(session.cast(), failure, &mut reply) {
                    Ok(()) => 0, Err(status) => status as i32,
                });
            } else {
                let state = &mut *session;
                state.uncaught = Some(native_binder_failure_sdk::callback_failure_local_exception(failure));
                state.uncaught_escape = true;
                result.write(binder::StatusCode::UNKNOWN_TRANSACTION as i32);
            }
            return Mode::NotInbound as u8;
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = (reply, result);
    report_failure(
        &mut *session,
        FAILURE_ORIGIN_INTERFACE_HEADER,
        EX_SECURITY,
        0,
        0,
        false,
        std::ptr::null(),
        0,
        None,
    );
    #[cfg(target_os = "android")]
    if matches!(mode, Mode::InboundSynchronous) {
        native_framework_binder_dispatch_clear_reply(reply);
        if let Some(mut reply) = binder::binder_impl::BorrowedParcel::from_raw(reply.cast()) {
            if let Err(failure) = crate::native_appops_framework_noted::prefix_parcel_with_appops_if_needed(&mut reply) {
                let state = &mut *session;
                state.uncaught = Some(native_binder_failure_sdk::callback_failure_local_exception(failure));
                state.uncaught_escape = true;
                result.write(binder::StatusCode::UNKNOWN_TRANSACTION as i32);
                return Mode::NotInbound as u8;
            }
        }
    }
    mode as u8
}

/// # Safety
/// `session` is the current selected NDK pre-header scope. It is consumed exactly once after the
/// facade has written the synchronous security status (or selected the one-way log-and-return).
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_dispatch_owner_finish_preopened(
    session: *mut c_void,
    parcel: *const c_void,
    request_size: i32,
    reply_size: i32,
) {
    if let Some(mut session) = take_preopened(session.cast()) {
        session.finish(parcel, request_size, reply_size);
    }
}

/// # Safety
/// `session` is the NDK hook's raw pre-header context. Claimed typed callbacks leave this original
/// completion ownership intact until real parcels can complete finally and the uncaught escape.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_dispatch_owner_complete_preopened(
    session: *mut c_void,
    parcel: *const c_void,
    request_size: i32,
    reply_size: i32,
) {
    if let Some(mut session) = take_preopened(session.cast()) {
        session.finish(parcel, request_size, reply_size);
    }
}

/// # Safety
/// `session` came from `native_framework_binder_dispatch_owner_begin` and remains live.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_dispatch_owner_mode(session: *const c_void) -> u8 {
    debug_assert!(!session.is_null());
    let session = &*session.cast::<Session>();
    // Both observer.callStarted and AppOps' start occur before onTransact.
    // A failed Native TLS setup has an actual opaque producer, not a synthetic
    // RuntimeException. Keep that same failure for NDK completion/report and
    // reject the body before interface-header side effects or argument reads.
    #[cfg(target_os = "android")]
    if session.entry_failure.is_some() { return 3; }
    if session.observer_start_failed { 3 } else { session.mode as u8 }
}

/// # Safety
/// `session` is a live allocation from begin. `parcel` is the accepted generated-stub request
/// parcel and remains readable for this call; request/reply sizes are its original Parcel sizes.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_dispatch_owner_finish(
    session: *mut c_void,
    parcel: *const c_void,
    request_size: i32,
    reply_size: i32,
) {
    debug_assert!(!session.is_null());
    if let Some(session) = session.cast::<Session>().as_mut() {
        session.finish(parcel, request_size, reply_size);
    }
}

/// # Safety
/// `session` is a live allocation from `native_framework_binder_dispatch_owner_begin`. `message` is
/// null only when `message_length` is zero; otherwise it is a readable byte span for this call.
/// `original` is null or borrows the exact live repr(C) LocalException for this call. Its
/// producer-declared readout/lifetime operations follow Binder's LocalException contract.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_dispatch_owner_report_failure(
    session: *mut c_void,
    origin: u8,
    exception: i32,
    transaction: i32,
    service_specific: i32,
    remote_transport: bool,
    message: *const u8,
    message_length: usize,
    original: *const binder::LocalException,
) -> u8 {
    debug_assert!(!session.is_null());
    let session = &mut *session.cast::<Session>();
    report_failure(
        session,
        origin,
        exception,
        transaction,
        service_specific,
        remote_transport,
        message,
        message_length,
        original.as_ref(),
    )
}

/// Catches the original typed exception for a selected platform-C++ Framework oneway Stub.
/// Unknown readout and Error remain the caller's failure; neither is a RuntimeException.
/// # Safety
/// `session` is this thread's live Framework entry; `original` borrows a live repr(C)
/// LocalException and its producer-declared immutable operations. `remote_exception` must
/// come from the original error category, not a guessed name or collapsed transport status.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_dispatch_owner_report_oneway_exception(
    session: *mut c_void,
    original: *const binder::LocalException,
    remote_exception: bool,
) -> bool {
    let Some(session) = session.cast::<Session>().as_mut() else { return false; };
    let caught = (|| {
    if session.finished || !matches!(session.mode, Mode::InboundOneway) { return false; }
    let Some(original) = original.as_ref() else { return false; };
    let Some(readout) = original.readout().cast::<LocalExceptionReadout>().as_ref() else { return false; };
    if readout.java_error || readout.print_stack.is_none()
        || (!readout.runtime_exception && !remote_exception) {
        return false;
    }
    let Some(root) = readout.root_view.or(readout.leaf_view) else { return false; };
    let view = root(original.object());
    let Some(name) = view.description.as_ref().and_then(|value| value.class_name()) else { return false; };
    if let Some(call) = session.call_stats.as_mut() {
        call.threw(name);
    }
    let warning = if readout.runtime_exception {
        "Caught a RuntimeException from the binder stub implementation."
    } else {
        "Binder call failed."
    };
    log_original_exception(original, readout, 5, "Binder", warning)
    })();
    if !caught {
        session.uncaught_escape = true;
        session.fatal_original = original.as_ref().cloned();
    }
    caught
}

/// # Safety
/// Consumes exactly one session returned from `native_framework_binder_dispatch_owner_begin`.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_dispatch_owner_end(session: *mut c_void) {
    if !session.is_null() {
        let session = session.cast::<Session>();
        let deferred = PREOPENED_SESSIONS.with(|sessions| {
            sessions.borrow().0.last().copied() == Some(session) && !(*session).finished
        });
        if deferred {
            // Only the no-parcel typed callback hands its uncaught exit to NDK completion.
            // Existing CPP onTransact finished explicitly and retains its own error exit.
            (*session).fatal_after_finally = (*session).uncaught_escape;
            return;
        }
        if let Some(session) = take_preopened(session) { drop(session); }
        else { drop(Box::from_raw(session)); }
    }
}

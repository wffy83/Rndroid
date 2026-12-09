// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shared Native Binder/BinderProxy death-notification contract. The mature C++ proxy owns
//! registration wrappers; owner callbacks are shared and are never copied into per-owner maps.

use native_handler_failure_client::CallbackFailure;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::ffi::c_void;
use std::ptr::NonNull;
pub mod proxy;
pub mod failure;
pub use native_binder_failure_sdk::{BinderFailure, is_remote_aidl_exception_status};
pub mod remote_exception;

extern "C" {
    fn native_binder_object_identity(target: *mut c_void) -> u64;
    fn native_binder_object_identity_hash_code(target: *mut c_void) -> i32;
    fn native_binder_death_recipient_create(context: *mut c_void,
        invoke: unsafe extern "C" fn(*mut c_void, *mut c_void),
        destroy: unsafe extern "C" fn(*mut c_void)) -> *mut c_void;
    fn native_binder_death_recipient_release(handle: *mut c_void);
    fn native_binder_death_link(target: *mut c_void, handle: *const c_void,
        root: *const c_void, retain_root: Option<unsafe extern "C" fn(*const c_void)>,
        release_root: Option<unsafe extern "C" fn(*const c_void)>) -> i32;
    fn native_binder_death_unlink(target: *mut c_void, handle: *const c_void) -> i32;
    fn native_binder_death_retire(target: *mut c_void, handle: *const c_void);
    fn native_binder_death_link_remote_failure(status: i32) -> bool;
    fn native_binder_death_link_exception_code(status: i32) -> i32;
    fn native_binder_death_unlink_message(status: i32, context: *mut c_void,
        accept: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    fn native_binder_death_log_failure();
    fn native_binder_death_fatal(description: *const u8, length: usize) -> !;
}

/// In-process identity of the mature Binder object, matching SpIBinder equality.
/// The Binder must remain strongly retained wherever the key is stored. Do not persist or
/// transmit it. This allows MessageQueue matching without a second identity registry.
pub fn object_identity(target: &binder::SpIBinder) -> u64 {
    unsafe { native_binder_object_identity(target.as_raw().cast()) }
}

/// Object.hashCode for the retained Binder identity, shared across consumer maps and DSOs.
/// Neither a wire identifier nor a persistent key; collisions are valid and callers retain
/// the original collection's collision insertion order and Binder equality checks.
pub fn object_identity_hash_code(target: &binder::SpIBinder) -> i32 {
    unsafe { native_binder_object_identity_hash_code(target.as_raw().cast()) }
}

fn default_object_text(target: &binder::SpIBinder, class: &str) -> Vec<u16> {
    // Object.java298: same object's virtual hashCode, formatted by Integer.toHexString.
    // These two concrete classes inherit Object.hashCode and Object.toString.
    format!("{class}@{:x}", object_identity_hash_code(target) as u32).to_utf16_vec()
}

/// Original Object.toString for the actual remote Framework BinderProxy.
/// A local Binder subclass is not guessed from its descriptor or Native wrapper address.
pub fn binder_proxy_object_to_string_utf16(target: &binder::SpIBinder) -> Option<Vec<u16>> {
    target.is_remote().then(|| default_object_text(target, "android.os.BinderProxy"))
}

/// Object.toString for a concrete local Binder subclass whose original methods
/// inherit both Object.hashCode and Object.toString.
///
/// # Safety
/// The concrete producer's checked type establishes class_name and the absence
/// of either override. An interface descriptor alone does not establish this.
pub unsafe fn local_binder_default_object_to_string_utf16(
    target: &binder::SpIBinder, class_name: &str) -> Vec<u16> {
    default_object_text(target, class_name)
}

/// Original Object.toString for an untagged `new Binder()` lifetime token.
/// This does not claim a local subclass's virtual diagnostic or class identity.
///
/// # Safety
/// target is the same plain Binder() constructed by the original token producer,
/// not an ActivityRecord.Token, generated Stub, anonymous subclass, or remote proxy.
pub unsafe fn plain_binder_object_to_string_utf16(target: &binder::SpIBinder) -> Vec<u16> {
    default_object_text(target, "android.os.Binder")
}

/// Owner callback failures corresponding to BinderProxy.sendDeathNotice's caught failure.
pub type DeathCallbackResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

/// Original Binder failure status, without reproducing Java exception classes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeathLinkError(i32);

pub(crate) use failure::OriginalRemoteException;

/// Reads the actual shared Throwable root's type identity, never its virtual toString.
/// These are the RemoteException leaf types produced by the reached Native Binder paths.
/// An unavailable root or an unpaired custom subclass remains unclassified/P1; a wire code
/// must not override a retained local exception whose actual type is not available.
pub(crate) fn original_remote_exception(error: &binder::Status)
    -> Option<OriginalRemoteException> {
    original_remote_exception_local(error.local_exception()?)
}

/// The same producer-supplied type projection for a local exception, without a wire Status.
pub(crate) fn original_remote_exception_local(original: &binder::LocalException)
    -> Option<OriginalRemoteException> {
    failure::original_remote_exception_local(original)
}


/// Reads checked RemoteException membership from the same live callback failure.
/// The temporary LocalException roots the original producer readout; unavailable
/// or custom/unpaired types are not guessed from diagnostic text or wire codes.
pub fn is_remote_callback_failure(error: &CallbackFailure) -> bool {
    failure::is_remote_callback_failure(error)
}

/// Reads DeadObjectException membership from the retained original Throwable.
/// Unknown/custom types remain unclassified; no Status or diagnostic text is substituted.
pub fn is_dead_object_callback_failure(error: &CallbackFailure) -> bool {
    let original = failure::callback_failure_local_exception(error.clone());
    matches!(original_remote_exception_local(&original), Some(OriginalRemoteException::DeadObject))
}

impl DeathLinkError {
    /// Original linkToDeath exception with its local Throwable retained. The caller applies
    /// its original checked catch before asking for the escaping exception.
    pub fn original_link_exception_status(self) -> binder::Status {
        proxy::exception::signal_transaction_error(self.0, 0)
    }

    /// unlinkToDeath on a retained, non-null proxy/recipient throws NoSuchElementException
    /// for every failed unlink, irrespective of linkToDeath's status classification.
    pub fn unlink_exception_status(self) -> binder::Status {
        unsafe extern "C" fn accept(context: *mut c_void, data: *const u8, length: usize) {
            (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(data, length));
        }
        let mut message = Vec::<u8>::new();
        unsafe { native_binder_death_unlink_message(self.0,
            (&mut message as *mut Vec<u8>).cast(), accept); }
        proxy::exception::unlink_error(self.0, &String::from_utf8_lossy(&message))
    }

    /// Whether original linkToDeath would throw a checked RemoteException.
    pub fn is_remote_failure(self) -> bool {
        unsafe { native_binder_death_link_remote_failure(self.0) }
    }

    /// Framework Binder reply for a link failure escaping the owner's original catch.
    /// Apply checked RemoteException handling BEFORE this boundary; this is not unlink's
    /// NoSuchElementException boundary. Unencodable exceptions follow JavaBBinder's failed
    /// dispatch, not an invented IllegalState reply. Complete local Throwable/stack transport
    /// remains separate from this remote reply classification.
    pub fn link_exception_status(self) -> binder::Status {
        use binder::ExceptionCode;
        let code = unsafe { native_binder_death_link_exception_code(self.0) };
        let exception = match code {
            -1 => ExceptionCode::SECURITY,
            -3 => ExceptionCode::ILLEGAL_ARGUMENT,
            -4 => ExceptionCode::NULL_POINTER,
            -7 => ExceptionCode::UNSUPPORTED_OPERATION,
            0 => {
                native_log_output::error(native_log_output::MAIN, "JavaBinder", &format!(
                    "*** Uncaught remote exception! Exceptions are not yet supported across processes. Client PID {} UID {}. {self}",
                    binder::ThreadState::get_calling_pid(), binder::ThreadState::get_calling_uid()));
                return binder::StatusCode::UNKNOWN_TRANSACTION.into();
            }
            _ => unreachable!("shared Binder exception code"),
        };
        binder::Status::new_exception_str(exception, None::<&str>)
    }
}
impl std::fmt::Display for DeathLinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Binder death registration failed: {}", self.0)
    }
}
impl std::error::Error for DeathLinkError {}

/// One owner DeathRecipient, shared by all of that owner's links.
pub struct BinderDeathRecipient(NonNull<c_void>);

/// Original unlink result and the bridge's separate clearReference fact.
/// A dead Binder returns true without clearing its pending obituary's root.
pub struct DeathUnlinkResult {
    unlinked: bool,
    registration_cleared: bool,
}
impl DeathUnlinkResult {
    /// The original Binder.unlinkToDeath Boolean return value.
    pub fn unlinked(&self) -> bool { self.unlinked }
    /// True only when libbinder removed a nonnull death recipient with NO_ERROR.
    pub fn registration_cleared(&self) -> bool { self.registration_cleared }
}
// The shared bridge serializes list operations; callbacks must be Send + Sync.
unsafe impl Send for BinderDeathRecipient {}
unsafe impl Sync for BinderDeathRecipient {}

impl BinderDeathRecipient {
    /// Original BinderProxy.sendDeathNotice and JavaDeathRecipient reporting boundary.
    /// The owner supplies its retained producer failure; classification, cause and capture
    /// survive the callback. Older opaque callbacks remain on `new` until their producers
    /// supply this contract.
    pub fn new_fallible<F>(callback: F) -> Self
    where F: Fn(Option<binder::SpIBinder>) -> Result<(), CallbackFailure>
        + Send + Sync + 'static,
    {
        unsafe extern "C" fn invoke<F>(context: *mut c_void, who: *mut c_void)
        where F: Fn(Option<binder::SpIBinder>) -> Result<(), CallbackFailure>
            + Send + Sync + 'static,
        {
            let binder = binder::unstable_api::new_spibinder(who.cast());
            if let Err(error) = (*context.cast::<F>())(binder) {
                send_death_notice_failure(error);
            }
        }
        unsafe extern "C" fn destroy<F>(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<F>()));
        }
        let context = Box::into_raw(Box::new(callback)).cast();
        Self(NonNull::new(unsafe {
            native_binder_death_recipient_create(context, invoke::<F>, destroy::<F>)
        }).expect("Binder death recipient allocation"))
    }

    /// Creates the original callback identity. Capture weak owner backreferences where needed
    /// to avoid introducing reference-count cycles in the translated owner.
    pub fn new<F>(callback: F) -> Self
    where F: Fn(Option<binder::SpIBinder>) -> DeathCallbackResult + Send + Sync + 'static,
    {
        unsafe extern "C" fn invoke<F>(context: *mut c_void, who: *mut c_void)
        where F: Fn(Option<binder::SpIBinder>) -> DeathCallbackResult + Send + Sync + 'static,
        {
            // The bridge transfers the strong reference produced by fromPlatformBinder.
            let binder = binder::unstable_api::new_spibinder(who.cast());
            let callback = &*context.cast::<F>();
            if let Err(error) = callback(binder) {
                native_log_output::warning(native_log_output::MAIN, "BinderNative",
                    &format!("Uncaught exception from death notification: {error}\n{}",
                        std::backtrace::Backtrace::force_capture()));
            }
        }
        unsafe extern "C" fn destroy<F>(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<F>()));
        }
        let context = Box::into_raw(Box::new(callback)).cast();
        Self(NonNull::new(unsafe {
            native_binder_death_recipient_create(context, invoke::<F>, destroy::<F>)
        }).expect("Binder death recipient allocation"))
    }
    /// Registers one link; local Binder registration is the original successful no-op.
    pub fn link(&self, target: &binder::SpIBinder) -> Result<(), DeathLinkError> {
        let status = unsafe { native_binder_death_link(target.as_raw().cast(), self.0.as_ptr(),
            std::ptr::null(), None, None) };
        if status == 0 { Ok(()) } else { Err(DeathLinkError(status)) }
    }
    /// Original JavaDeathRecipient strong global-reference role for this one
    /// remote registration. The inward recipient identity remains unchanged;
    /// its enclosing allocation lives until clearReference or obituary return.
    /// Local Binder retains no root, and failed link transfers no reference.
    pub fn link_rooted<T: Send + Sync + 'static>(&self, target: &binder::SpIBinder,
        root: &std::sync::Arc<T>) -> Result<(), DeathLinkError> {
        // API: M:android.os.IBinder#linkToDeath(android.os.IBinder.DeathRecipient,int)
        unsafe extern "C" fn retain<T>(object: *const c_void) {
            std::sync::Arc::increment_strong_count(object.cast::<T>());
        }
        // API: M:android.os.IBinder#linkToDeath(android.os.IBinder.DeathRecipient,int)
        unsafe extern "C" fn release<T>(object: *const c_void) {
            drop(std::sync::Arc::from_raw(object.cast::<T>()));
        }
        let status = unsafe { native_binder_death_link(target.as_raw().cast(), self.0.as_ptr(),
            std::sync::Arc::as_ptr(root).cast(), Some(retain::<T>), Some(release::<T>)) };
        if status == 0 { Ok(()) } else { Err(DeathLinkError(status)) }
    }
    /// Final Native owner resource retirement, without public unlink exceptions, logging or
    /// callbacks. Explicit release must use unlink/unlink_registration and preserve its error.
    /// The same mature proxy clears the obituary and this wrapper's callback/root; a selected
    /// obituary's independent local lease remains valid through its existing callback return.
    pub fn retire_registration(&self, target: &binder::SpIBinder) {
        unsafe { native_binder_death_retire(target.as_raw().cast(), self.0.as_ptr()); }
    }
    /// Unlinks the first matching proxy registration. Dead-object completion is successful;
    /// a missing registration remains an error rather than silently succeeding.
    pub fn unlink(&self, target: &binder::SpIBinder) -> Result<bool, DeathLinkError> {
        self.unlink_registration(target).map(|outcome| outcome.unlinked())
    }
    /// Unlinks using the same registration and exposes the original clearReference
    /// decision separately from successful dead-object completion. Owner roots
    /// must remain registered when obituary dispatch still owns the recipient.
    pub fn unlink_registration(&self, target: &binder::SpIBinder)
        -> Result<DeathUnlinkResult, DeathLinkError> {
        let status = unsafe { native_binder_death_unlink(target.as_raw().cast(), self.0.as_ptr()) };
        if status >= 0 {
            Ok(DeathUnlinkResult { unlinked: status != 0, registration_cleared: status == 2 })
        } else { Err(DeathLinkError(status)) }
    }
}
impl Drop for BinderDeathRecipient {
    fn drop(&mut self) { unsafe { native_binder_death_recipient_release(self.0.as_ptr()) }; }
}

const DEATH_REPORT: &str = "*** Uncaught exception returned from death notification!";

struct ExceptionLease(native_thread_abi::UncaughtFailure);
impl Drop for ExceptionLease {
    fn drop(&mut self) { unsafe {
        self.0.error.destroy.expect("death callback original failure owner")(self.0.error.payload);
    } }
}

// The device uses the original e/w API in Frame. Host-only conformance builds
// retain their existing direct owner completion; neither carries Log into an APP.
#[cfg(target_os = "android")]
type LogFailure = CallbackFailure;
#[cfg(not(target_os = "android"))]
type LogFailure = native_throwable_print_abi::CallResult;
#[allow(clippy::result_large_err)]
unsafe fn log_exception(priority: i32, tag: &str, message: &str,
    readout: native_throwable_print_abi::BorrowedException)
    -> Result<i32, LogFailure> {
    native_log_output::write_exception_utf16(native_log_output::MAIN, priority,
        &tag.to_utf16_vec(), &message.to_utf16_vec(), readout)
}

unsafe fn discard_print_failure(result: native_throwable_print_abi::CallResult) {
    use native_throwable_print_abi::CallResult;
    let failures = match result {
        CallResult::Format(error) => [Some(error), None],
        CallResult::Print(result) => [Some(result.primary.output.failure), Some(result.suppressed.output.failure)],
        _ => [None, None],
    };
    for failure in failures.into_iter().flatten() {
        if !failure.payload.is_null() { failure.destroy.expect("original output failure owner")(failure.payload); }
    }
}

// The original Log.w failure replaces the callback exception before the JNI report. Its
// original primary and suppressed payloads stay retained throughout this synchronous report.
#[cfg(not(target_os = "android"))]
unsafe fn report_logging_failure(result: native_throwable_print_abi::CallResult) {
    use native_throwable_print_abi::{BorrowedException, CallResult};
    let failure = match &result {
        CallResult::Format(error) => Some(error),
        CallResult::Print(result) => Some(&result.primary.output.failure),
        _ => None,
    };
    let readout = failure.and_then(|error| error.readout.cast::<BorrowedException>().as_ref())
        .copied().unwrap_or(BorrowedException::UNAVAILABLE);
    binder_report_exception(readout, DEATH_REPORT);
    discard_print_failure(result);
}

#[cfg(target_os = "android")]
unsafe fn report_logging_failure(failure: CallbackFailure) {
    // The SDK's canonical failure owns the whole original completion, including
    // suppressed output errors. Readout is the primary producer's actual Throwable,
    // not a parsed description or a replacement exception. Both independent leases
    // remain held until the recursive original report has returned.
    let original = failure.uncaught().map(ExceptionLease);
    let readout = original.as_ref().map_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE,
        |original| original.0.readout);
    binder_report_exception(readout, DEATH_REPORT);
}

unsafe fn send_death_notice_failure(error: CallbackFailure) {
    let Some(original) = error.uncaught().map(ExceptionLease) else {
        // An opaque producer has no original class/stack contract. Keep that missing
        // capability visible; never infer RuntimeException or Error from its diagnostic.
        native_log_output::error(native_log_output::MAIN, "JavaBinder", &format!(
            "{DEATH_REPORT} Original Throwable readout unavailable: {error}"));
        return;
    };
    let readout = original.0.readout;
    if readout.operations.runtime_exception {
        if let Err(logging) = log_exception(5, "BinderNative",
            "Uncaught exception from death notification", readout) {
            report_logging_failure(logging);
        }
    } else {
        binder_report_exception(readout, DEATH_REPORT);
    }
}

// android_util_Binder::binder_report_exception clears its incoming exception, attempts
// Log.e, clears any logging failure with ALOGW, then tests java.lang.Error independently.
unsafe fn binder_report_exception(readout: native_throwable_print_abi::BorrowedException,
    report: &str) {
    if let Err(logging) = log_exception(6, "JavaBinder", report, readout) {
        native_binder_death_log_failure();
        #[cfg(target_os = "android")]
        drop(logging);
        #[cfg(not(target_os = "android"))]
        discard_print_failure(logging);
    }
    if readout.operations.java_error {
        report_java_error(readout);
    }
}

/// BinderInternal's original JNI callback reports through the same Binder exception owner.
/// The native callback supplies its actual failure; unavailable readout never guesses a class.
/// # Safety
/// Invoked on the original native Binder callback thread. Framework/provider code
/// and the immutable exception lease remain resident through reporting and the Error terminal.
pub unsafe fn report_proxy_limit_callback_failure(error: CallbackFailure) {
    const REPORT: &str = "*** Uncaught exception in binderProxyLimitCallbackFromNative";
    if let Some(original) = error.uncaught().map(ExceptionLease) {
        binder_report_exception(original.0.readout, REPORT);
    } else {
        native_log_output::error(native_log_output::MAIN, "JavaBinder", &format!(
            "{REPORT} Original Throwable readout unavailable: {error}"));
    }
}

unsafe fn report_java_error(readout: native_throwable_print_abi::BorrowedException) -> ! {
    use native_thread_abi::{DispatchResult, Failure, UncaughtFailure};
    // The real Binder thread reports this borrowed original error before its fatal fallback.
    let thread = native_thread_abi::native_thread_current_acquire();
    let borrowed = UncaughtFailure {
        error: Failure { payload: readout.context.cast_mut(), destroy: None,
            describe: readout.operations.describe },
        thread_death: readout.operations.thread_death,
        print_stack: readout.operations.print_stack,
        readout,
    };
    let result = native_thread_abi::native_thread_dispatch_uncaught(thread, &borrowed);
    native_thread_abi::native_thread_release(thread);
    match result {
        DispatchResult::Handler(error) => {
            if !error.payload.is_null() { error.destroy.expect("uncaught handler failure owner")(error.payload); }
        }
        DispatchResult::Output(error) => discard_print_failure(error),
        DispatchResult::PrefixAllocation => {},
    }
    // JavaDeathRecipient cannot continue after Error, even if a custom handler returns.
    // Reuse its actual producer description and captured stack for the fatal fallback.
    if let Err(logging) = log_exception(6, "JavaBinder",
        "java.lang.Error thrown during binder transaction (stack trace follows) : ", readout) {
        native_binder_death_log_failure();
        #[cfg(target_os = "android")]
        drop(logging);
        #[cfg(not(target_os = "android"))]
        discard_print_failure(logging);
    }
    let mut description = Vec::<u8>::new();
    if let Some(describe) = readout.operations.describe {
        unsafe extern "C" fn emit(context: *mut c_void, data: *const u8, length: usize) {
            if length != 0 {
                (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(data, length));
            }
        }
        describe(readout.context, (&mut description as *mut Vec<u8>).cast(), emit);
    } else {
        description.extend_from_slice(b"(Unknown exception message)");
    }
    native_binder_death_fatal(description.as_ptr(), description.len());
}

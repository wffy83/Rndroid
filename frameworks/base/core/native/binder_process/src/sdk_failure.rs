// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original callback failure transport through Framework Binder's local exception lease.
//! No exception class/stack is inferred from Status diagnostics; unavailable printing stays absent.
#![allow(missing_docs)]
use binder::Status;
use binder::unstable_api::AsNative;
use native_handler_failure_client::CallbackFailure;
use std::ffi::{c_char, c_void};

extern "C" {
    fn native_binder_death_link_remote_failure(status: i32) -> bool;
}

/// Original libbinder status fields retained without NDK enum pruning. This is an error value,
/// not another Binder/ServiceManager authority; each receiving image owns its own message.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BinderFailure {
    /// Original Status.exceptionCode, including unrecognized values.
    pub exception_code: i32,
    /// Original Status.transactionError, not a narrowed StatusCode enum.
    pub transaction_error: i32,
    /// Original service-specific code, separate from the transport error.
    pub service_specific_error: i32,
    /// Original exception message from the mature C++ status.
    pub message: String,
}
impl BinderFailure {
    /// Original generated AIDL proxy's checked-error boundary, before any NDK conversion.
    pub fn is_remote_aidl_exception(&self) -> bool {
        self.exception_code == binder::ExceptionCode::TRANSACTION_FAILED as i32
            && remote_aidl_transaction(self.transaction_error)
    }
}
impl std::fmt::Display for BinderFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Binder exception {} (transaction {}, service {}): {}",
            self.exception_code, self.transaction_error, self.service_specific_error, self.message)
    }
}
impl std::error::Error for BinderFailure {}

fn remote_aidl_transaction(status: i32) -> bool {
    status == binder::StatusCode::UNKNOWN_TRANSACTION as i32
        || unsafe { native_binder_death_link_remote_failure(status) }
}

/// Checked RemoteException membership for generated AIDL proxies that reject unimplemented
/// methods. UNKNOWN_TRANSACTION becomes transact's false return and the generated proxy's
/// RemoteException; it is NOT the raw linkToDeath exception for the same status. Other codes
/// reuse signalExceptionForError. A retained Throwable's actual type takes precedence over
/// transport diagnostics; status-only producers keep their original signalExceptionForError
/// mapping. Neither path restores a missing Throwable/readout for the catch/rethrow itself.
/// Unversioned AIDL without a default implementation must instead consume transact=false at
/// its original proxy and read the reply; UNKNOWN_TRANSACTION is not a universal checked error.
pub fn is_remote_aidl_exception_status(error: &binder::Status) -> bool {
    // A local interface retains the original exception even if Parcel cannot encode its
    // class. UNKNOWN_TRANSACTION in that carrier is not evidence of a remote transact.
    if let Some(original) = error.local_exception() {
        return original_remote_exception_local(original).is_some();
    }
    error.exception_code() == binder::ExceptionCode::TRANSACTION_FAILED
        && remote_aidl_transaction(error.raw_transaction_error())
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct StatusRef {
    pub exception: i32,
    pub transaction: i32,
    pub service: i32,
    pub message: *const c_char,
    pub request_size: i32,
    pub has_request_size: bool,
    // Borrowed C-layout original exception reference, never serialized or inferred from codes.
    pub local_exception: *const binder::LocalException,
    // Synchronously borrowed original mature C++ AStatus, not a Rust Status layout.
    pub native_status: *const c_void,
}
impl StatusRef {
    pub const OK: Self = Self { exception: 0, transaction: 0, service: 0, message: std::ptr::null(),
        request_size: 0, has_request_size: false, local_exception: std::ptr::null(),
        native_status: std::ptr::null() };

    /// The returned message borrows `status`; it must only be used while status is alive.
    pub fn borrow(status: &Status) -> Self {
        extern "C" { fn AStatus_getMessage(status: *const c_void) -> *const c_char; }
        Self { exception: status.exception_code() as i32,
            transaction: status.raw_transaction_error(), service: status.service_specific_error(),
            message: unsafe { AStatus_getMessage(status.as_native().cast()) },
            request_size: status.transaction_request_size().unwrap_or(0),
            has_request_size: status.transaction_request_size().is_some(),
            local_exception: status.local_exception().map_or(std::ptr::null(), |value| value),
            native_status: status.as_native().cast() }
    }

    /// # Safety
    /// All fields, native_status and local_exception borrow the SAME live original Status
    /// throughout this call. A non-success value must come from StatusRef::borrow.
    pub unsafe fn copy_result(self) -> binder::Result<()> {
        if self.exception == 0 { return Ok(()); }
        assert!(!self.native_status.is_null(), "original borrowed AStatus required");
        extern "C" { fn native_framework_binder_status_copy(status: *const c_void) -> *mut c_void; }
        let owned = native_framework_binder_status_copy(self.native_status);
        if owned.is_null() {
            return Err(callback_failure_to_status(native_throwable_sdk::out_of_memory_failure()));
        }
        // Adopt exactly once before any other fallible work. Native C++ value copying keeps
        // message and transport/service fields together, unlike canonical NDK constructors.
        let status = Status::from_owned_ndk_status(owned, self.transaction,
            self.has_request_size.then_some(self.request_size));
        Err(if self.local_exception.is_null() { status } else {
            status.with_local_exception((*self.local_exception).clone())
        })
    }
}

/// Concrete original producer facts. Unknown is represented by None, never by Other.
pub use native_throwable_text_abi::CatchMembership;

/// The same actual RemoteException leaf membership used by Framework Binder's
/// original catch/rethrow reader. Unknown/custom/unpaired roots stay unknown.
#[derive(Clone, Copy)]
pub enum OriginalRemoteException {
    /// Original RemoteException/TransactionTooLargeException leaf.
    Remote,
    /// Original DeadObjectException/DeadSystemException leaf.
    DeadObject,
}
/// Reads the actual producer's retained type, never diagnostic text or wire code.
pub fn original_remote_exception_local(original: &binder::LocalException)
    -> Option<OriginalRemoteException> {
    let readout = unsafe {
        original.readout().cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref()
    }?;
    if readout.runtime_exception || readout.java_error { return None; }
    let borrowed = native_throwable_print_abi::BorrowedException {
        context: original.object(), operations: *readout,
    };
    let root = unsafe { borrowed.root() }?;
    let description = unsafe { root.description.as_ref() }?;
    match description.class_name()? {
        "android.os.RemoteException" | "android.os.TransactionTooLargeException" => Some(OriginalRemoteException::Remote),
        "android.os.DeadObjectException" | "android.os.DeadSystemException" => Some(OriginalRemoteException::DeadObject),
        _ => None,
    }
}
/// Same stateless original Binder catch reader, available to the actual SDK
/// consumer without statically copying the Binder owner into its APP.
pub fn is_remote_callback_failure(error: &CallbackFailure) -> bool {
    let original = callback_failure_local_exception(error.clone());
    original_remote_exception_local(&original).is_some()
}

/// Original Throwable.getCause followed by the exact selected Binder leaf
/// membership. A missing Native readout is NOT a null cause or a false catch.
/// Each invocation performs that original getter again, rather than caching
/// its result across the caller's short-circuit expression.
pub fn original_cause_is_transaction_too_large(error: &CallbackFailure)
    -> Option<bool> {
    original_cause_kind(error, true)
}
/// Original DeadObjectException membership includes its actual DeadSystem
/// subclass. It does not widen the test to every RemoteException.
pub fn original_cause_is_dead_object(error: &CallbackFailure) -> Option<bool> {
    original_cause_kind(error, false)
}
fn original_cause_kind(error: &CallbackFailure, transaction_too_large: bool)
    -> Option<bool> {
    let readout = native_throwable_sdk::borrowed_readout(error)?;
    let Some(cause) = unsafe { readout.cause() }.ok()? else { return Some(false); };
    // These are actual retained Binder producer declarations, as above, not
    // Status messages or a guessed class from a Native transport failure.
    let root = unsafe { cause.root() }?;
    let description = unsafe { root.description.as_ref() }?;
    match description.class_name()? {
        "android.os.TransactionTooLargeException" => Some(transaction_too_large),
        "android.os.DeadObjectException" | "android.os.DeadSystemException" => Some(!transaction_too_large),
        "android.os.RemoteException" | "java.lang.Exception" => Some(false),
        _ if cause.operations.runtime_exception || cause.operations.java_error
            || description.catch_membership().is_some() => Some(false),
        _ => None,
    }
}

/// Reads a local original first; scalar Parcel categories never override its declaration.
/// Without a local object the caller must supply a genuine received Parcel exception, not a
/// synthetic callback Status. Only the two selected original Parcel catch classes are decoded
/// here; a Native service-specific diagnostic is not evidence for a known Other Throwable.
pub fn parcel_catch_membership(status: &Status) -> Option<CatchMembership> {
    if let Some(original) = status.local_exception() {
        let operations = unsafe {
            original.readout().cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref()
        }?;
        let root = unsafe { native_throwable_print_abi::BorrowedException {
            context: original.object(), operations: *operations,
        }.root() }?;
        // This reader answers Parcel's selected parent catch category. The exact
        // NumberFormat fact remains on the same Throwable for its narrower Java catch.
        return unsafe { root.description.as_ref() }?.catch_membership().map(|membership|
            if membership == CatchMembership::NumberFormat { CatchMembership::IllegalArgument }
            else { membership });
    }
    use binder::ExceptionCode as E;
    match status.exception_code() {
        E::SECURITY => Some(CatchMembership::Security),
        E::ILLEGAL_ARGUMENT => Some(CatchMembership::IllegalArgument),
        _ => None,
    }
}

/// Exact existing transact ABI. The SDK declaration and Frame export both check
/// against this one type; the synchronous writer/completion borrow the same call.
#[cfg(target_os = "android")]
pub type BinderTransactApi = unsafe extern "C" fn(
    *mut c_void, *const u16, usize, u32, u32, bool, *mut c_void, *mut c_void,
    unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void,
    unsafe extern "C" fn(*mut c_void, StatusRef),
) -> BinderTransactResult;

/// Exact existing readException ABI; completion may only borrow its live Status.
#[cfg(target_os = "android")]
pub type ParcelReadExceptionApi = unsafe extern "C" fn(
    *mut c_void, *mut bool, *mut c_void, unsafe extern "C" fn(*mut c_void, StatusRef),
) -> *mut c_void;

/// Exact existing writeNoException ABI, including its synchronous completion.
#[cfg(target_os = "android")]
pub type ParcelWriteNoExceptionApi = unsafe extern "C" fn(
    *mut c_void, *mut c_void, unsafe extern "C" fn(*mut c_void, StatusRef),
) -> *mut c_void;

#[cfg(target_os = "android")]
extern "C" {
    fn native_binder_sdk_transact(target: *mut std::ffi::c_void, descriptor: *const u16,
        length: usize, code: u32, flags: u32, wants_reply: bool,
        request: *mut std::ffi::c_void,
        context: *mut std::ffi::c_void,
        write: unsafe extern "C" fn(*mut std::ffi::c_void, *mut std::ffi::c_void)
            -> *mut std::ffi::c_void,
        complete: unsafe extern "C" fn(*mut std::ffi::c_void, StatusRef)) -> BinderTransactResult;
    fn native_parcel_sdk_write_string(parcel: *mut std::ffi::c_void,
        value: *const u16, length: usize) -> *mut std::ffi::c_void;
    fn native_parcel_sdk_write_int(parcel: *mut std::ffi::c_void, value: i32)
        -> *mut std::ffi::c_void;
    fn native_parcel_sdk_write_long(parcel: *mut std::ffi::c_void, value: i64)
        -> *mut std::ffi::c_void;
    fn native_parcel_sdk_write_strong_binder(parcel: *mut std::ffi::c_void,
        value: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn native_parcel_sdk_read_exception(parcel: *mut std::ffi::c_void,
        remote_exception: *mut bool, context: *mut std::ffi::c_void,
        complete: unsafe extern "C" fn(*mut std::ffi::c_void, StatusRef)) -> *mut std::ffi::c_void;
    fn native_framework_parcel_write_no_exception(parcel: *mut std::ffi::c_void,
        context: *mut std::ffi::c_void,
        complete: unsafe extern "C" fn(*mut std::ffi::c_void, StatusRef)) -> *mut std::ffi::c_void;
    fn native_remote_exception_sdk_rethrow_from_system_server(failure: *mut std::ffi::c_void)
        -> *mut std::ffi::c_void;
    fn native_framework_parcel_read_long(parcel: *const std::ffi::c_void) -> i64;
    fn native_parcel_sdk_enforce_no_data_avail(parcel: *const std::ffi::c_void)
        -> *mut std::ffi::c_void;
    fn native_binder_sdk_on_transact_failure(session: *mut std::ffi::c_void,
        failure: *mut std::ffi::c_void, reply: *mut std::ffi::c_void) -> StubFailureResult;
}

#[cfg(target_os = "android")]
const _: BinderTransactApi = native_binder_sdk_transact;
#[cfg(target_os = "android")]
const _: ParcelReadExceptionApi = native_parcel_sdk_read_exception;
#[cfg(target_os = "android")]
const _: ParcelWriteNoExceptionApi = native_framework_parcel_write_no_exception;

#[cfg(target_os = "android")]
#[repr(C)]
struct StubFailureResult {
    completed: bool,
    status: i32,
    failure: *mut std::ffi::c_void,
}

/// Completes the original typed Binder subclass failure in the shared Framework.
/// This stateless error adapter belongs with the existing Binder failure SDK; ordinary
/// AIDL clients do not acquire its Handler/Throwable type dependency without consuming it.
/// `Ok(Ok(()))` admits ordinary finally. An escaped status keeps the original outer
/// Error/report until NDK completion; a direct non-ingress call returns its original failure.
/// # Safety
/// session is borrowed from this thread's live Transaction::platform_session. The
/// caller keeps that Transaction and reply live, and calls its finish only on Ok(Ok(())).
#[cfg(target_os = "android")]
pub unsafe fn recover_callback_failure(session: *mut std::ffi::c_void,
    failure: CallbackFailure,
    reply: &mut binder::binder_impl::BorrowedParcel<'_>)
    -> Result<Result<(), binder::StatusCode>, CallbackFailure> {
    // The borrow of the thread-affine Transaction covers this synchronous call; no
    // session, Parcel, allocating error owner or callback code root is recreated here.
    let result = native_binder_sdk_on_transact_failure(session,
        failure.into_owned_handle(), reply.as_native_mut().cast());
    if !result.failure.is_null() {
        return Err(CallbackFailure::from_owned_handle(result.failure));
    }
    if result.completed {
        Ok(Ok(()))
    } else {
        // Reuse Binder's public original raw-status decoder. Completion remains
        // independent of status: an escaped scope never takes ordinary finish.
        let status = match binder::binder_impl::status_result(result.status) {
            Ok(()) => binder::StatusCode::OK,
            Err(status) => status,
        };
        Ok(Err(status))
    }
}

/// Fixed C-layout completion of the original IBinder.transact API. No Rust Status or
/// Parcel layout crosses the independently updated consumer boundary.
#[cfg(target_os = "android")]
#[repr(C)]
pub struct BinderTransactResult {
    pub handled: bool,
    pub reply: *mut std::ffi::c_void,
    pub failure: *mut std::ffi::c_void,
    pub remote_exception: bool,
}

/// The original producer's failure and checked-RemoteException catch membership.
#[cfg(target_os = "android")]
pub struct BinderTransactionFailure {
    pub failure: CallbackFailure,
    pub remote_exception: bool,
}

/// Original handled flag and owned, nullable reply. The mature NDK owner releases it.
#[cfg(target_os = "android")]
pub struct BinderReply {
    pub handled: bool,
    pub parcel: Option<binder::binder_impl::Parcel>,
}

/// Framework BinderProxy's same request/writer/transport path, with an API-only ABI.
#[cfg(target_os = "android")]
pub fn transact_with_descriptor<F>(target: &binder::SpIBinder, descriptor: &[u16],
    code: u32, flags: u32, wants_reply: bool, write: F)
    -> Result<BinderReply, BinderTransactionFailure>
where F: FnOnce(binder::binder_impl::BorrowedParcel<'_>)
    -> Result<(), CallbackFailure> {
    transact_api(target, Some(descriptor), None, code, flags, wants_reply, write)
        .map_err(|(failure, _)| failure)
}

/// The same existing IBinder.transact API, preserving a prepared Parcel and the exact
/// Status fields for platform Rust consumers. No request is copied or serialized again.
#[cfg(target_os = "android")]
pub fn transact_status<F>(target: &binder::SpIBinder, descriptor: Option<&[u16]>,
    prepared: Option<binder::binder_impl::Parcel>, code: u32, flags: u32,
    wants_reply: bool, write: F) -> binder::Result<BinderReply>
where F: FnOnce(binder::binder_impl::BorrowedParcel<'_>) -> binder::Result<()> {
    let mut writer_status = None;
    let result = transact_api(target, descriptor, prepared, code, flags, wants_reply, |parcel| {
        write(parcel).map_err(|status| {
            // Copy the existing C-safe Status carrier while its original is still live;
            // retain the SAME LocalException, not a synthetic scalar-only failure.
            writer_status = unsafe { StatusRef::borrow(&status).copy_result().err() };
            status_to_callback_failure(status)
        })
    });
    result.map_err(|(failure, original_status)| {
        original_status.or(writer_status)
            .unwrap_or_else(|| callback_failure_to_status(failure.failure))
    })
}

#[cfg(target_os = "android")]
fn transact_api<F>(target: &binder::SpIBinder, descriptor: Option<&[u16]>,
    prepared: Option<binder::binder_impl::Parcel>, code: u32, flags: u32,
    wants_reply: bool, write: F)
    -> Result<BinderReply, (BinderTransactionFailure, Option<Status>)>
where F: FnOnce(binder::binder_impl::BorrowedParcel<'_>)
    -> Result<(), CallbackFailure> {
    // The writer stays on this call's stack. Only the thin once adapter is
    // monomorphized; Parcel adoption and completion belong to one shared body.
    let mut write = Some(write);
    transact_api_with_writer(target, descriptor, prepared, code, flags, wants_reply,
        &mut |parcel| write.take().expect("synchronous original writer")(parcel))
}

#[cfg(target_os = "android")]
#[inline(never)]
fn transact_api_with_writer(target: &binder::SpIBinder, descriptor: Option<&[u16]>,
    prepared: Option<binder::binder_impl::Parcel>, code: u32, flags: u32,
    wants_reply: bool,
    write: &mut dyn FnMut(binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), CallbackFailure>)
    -> Result<BinderReply, (BinderTransactionFailure, Option<Status>)> {
    struct Call<'a> {
        write: &'a mut dyn FnMut(binder::binder_impl::BorrowedParcel<'_>)
            -> Result<(), CallbackFailure>,
        status: Option<Status>,
    }
    // API: M:android.os.IBinder#transact(int,android.os.Parcel,android.os.Parcel,int)
    unsafe extern "C" fn invoke(context: *mut std::ffi::c_void, parcel: *mut std::ffi::c_void)
        -> *mut std::ffi::c_void {
        let call = &mut *context.cast::<Call<'_>>();
        let parcel = binder::binder_impl::BorrowedParcel::from_raw(parcel.cast())
            .expect("producer-owned original request");
        match (call.write)(parcel) { Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle() }
    }
    // API: M:android.os.IBinder#transact(int,android.os.Parcel,android.os.Parcel,int)
    unsafe extern "C" fn complete(context: *mut std::ffi::c_void, status: StatusRef) {
        (*context.cast::<Call<'_>>()).status = status.copy_result().err();
    }
    let mut call = Call { write, status: None };
    let prepared = prepared.map_or(std::ptr::null_mut(), |mut parcel| {
        let raw = parcel.as_native_mut().cast();
        std::mem::forget(parcel);
        raw
    });
    let (descriptor, length) = descriptor.map_or((std::ptr::null(), 0), |value|
        (value.as_ptr(), value.len()));
    let result = unsafe { native_binder_sdk_transact(target.as_native().cast_mut().cast(),
        descriptor, length, code, flags, wants_reply, prepared,
        (&mut call as *mut Call<'_>).cast(), invoke, complete) };
    let parcel = unsafe { binder::binder_impl::Parcel::from_raw(result.reply.cast()) };
    if result.failure.is_null() { Ok(BinderReply { handled: result.handled, parcel }) }
    else { Err((BinderTransactionFailure {
        failure: unsafe { CallbackFailure::from_owned_handle(result.failure) },
        remote_exception: result.remote_exception,
    }, call.status)) }
}

/// Writes the same nullable strong Binder with the Framework Parcel error contract.
#[cfg(target_os = "android")]
pub fn write_strong_binder(parcel: &mut binder::binder_impl::BorrowedParcel<'_>,
    value: Option<&binder::SpIBinder>) -> Result<(), CallbackFailure> {
    let value = value.map_or(std::ptr::null_mut(), |value| value.as_native().cast_mut().cast());
    let failure = unsafe { native_parcel_sdk_write_strong_binder(parcel.as_native_mut().cast(), value) };
    if failure.is_null() { Ok(()) } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

/// Original Parcel.writeInt with the shared owner-declared unchecked write failure.
/// The stateless SDK does not convert a Parcel error into a checked RemoteException.
#[cfg(target_os = "android")]
pub fn write_int(parcel: &mut binder::binder_impl::BorrowedParcel<'_>, value: i32)
    -> Result<(), CallbackFailure> {
    let failure = unsafe { native_parcel_sdk_write_int(parcel.as_native_mut().cast(), value) };
    if failure.is_null() { Ok(()) } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

/// Original Parcel.writeLong through its shared Framework API owner, preserving
/// the actual unchecked write failure rather than a native scalar diagnostic.
#[cfg(target_os = "android")]
pub fn write_long(parcel: &mut binder::binder_impl::BorrowedParcel<'_>, value: i64)
    -> Result<(), CallbackFailure> {
    let failure = unsafe { native_parcel_sdk_write_long(parcel.as_native_mut().cast(), value) };
    if failure.is_null() { Ok(()) } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

/// Writes the same nullable UTF-16 String, without NDK UTF-8 conversion or Status projection.
#[cfg(target_os = "android")]
pub fn write_string(parcel: &mut binder::binder_impl::BorrowedParcel<'_>, value: Option<&[u16]>)
    -> Result<(), CallbackFailure> {
    let (value, length) = value.map_or((std::ptr::null(), 0), |units| (units.as_ptr(), units.len()));
    let failure = unsafe { native_parcel_sdk_write_string(parcel.as_native_mut().cast(), value, length) };
    if failure.is_null() { Ok(()) } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

/// Reads this same original Parcel once, preserving the producer's checked catch membership.
/// This finite consumer uses a C++ Native-AIDL reply, not dynamic Java Parcelable headers.
#[cfg(target_os = "android")]
pub fn read_exception(parcel: &binder::binder_impl::BorrowedParcel<'_>)
    -> Result<(), BinderTransactionFailure> {
    read_exception_api(parcel).map_err(|(failure, _)| failure)
}

/// Same original readException API with its exact Status fields retained for the
/// platform's existing Status-returning Rust callers, alongside the same Throwable.
#[cfg(target_os = "android")]
pub fn read_exception_status(parcel: &binder::binder_impl::BorrowedParcel<'_>) -> binder::Result<()> {
    read_exception_api(parcel).map_err(|(failure, status)|
        status.unwrap_or_else(|| callback_failure_to_status(failure.failure)))
}

#[cfg(target_os = "android")]
// API: M:android.os.Parcel#readException(), M:android.os.Parcel#writeNoException()
unsafe extern "C" fn receive_parcel_status(context: *mut std::ffi::c_void, status: StatusRef) {
    *context.cast::<Option<Status>>() = status.copy_result().err();
}

#[cfg(target_os = "android")]
fn read_exception_api(parcel: &binder::binder_impl::BorrowedParcel<'_>)
    -> Result<(), (BinderTransactionFailure, Option<Status>)> {
    let mut remote_exception = false;
    let mut status = None;
    let failure = unsafe { native_parcel_sdk_read_exception(
        parcel.as_native().cast_mut().cast(), &mut remote_exception,
        (&mut status as *mut Option<Status>).cast(), receive_parcel_status) };
    if failure.is_null() { Ok(()) } else {
        Err((BinderTransactionFailure {
            failure: unsafe { CallbackFailure::from_owned_handle(failure) },
            remote_exception,
        }, status))
    }
}

/// Original writeNoException API, including the sole Frame AppOps prefix and
/// mature StrictMode writer. The SDK owns no collection state or reply writer.
#[cfg(target_os = "android")]
pub fn write_no_exception_status(parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
    -> binder::Result<()> {
    let mut status = None;
    let failure = unsafe { native_framework_parcel_write_no_exception(parcel.as_native_mut().cast(),
        (&mut status as *mut Option<Status>).cast(), receive_parcel_status) };
    if failure.is_null() { Ok(()) } else {
        let failure = unsafe { CallbackFailure::from_owned_handle(failure) };
        Err(status.unwrap_or_else(|| callback_failure_to_status(failure)))
    }
}

/// Calls the real Framework RemoteException rethrow on this original owned receiver.
#[cfg(target_os = "android")]
pub fn rethrow_callback_failure_from_system_server(failure: CallbackFailure)
    -> CallbackFailure {
    unsafe { CallbackFailure::from_owned_handle(
        native_remote_exception_sdk_rethrow_from_system_server(failure.into_owned_handle())) }
}

/// Original Parcel.readLong value-returning primitive, including short-read zero/cursor.
#[cfg(target_os = "android")]
pub fn read_long(parcel: &binder::binder_impl::BorrowedParcel<'_>) -> i64 {
    unsafe { native_framework_parcel_read_long(parcel.as_native().cast()) }
}

/// Original public consumed-data check; no Parcel state or Throwable owner is copied here.
#[cfg(target_os = "android")]
pub fn enforce_no_data_avail(parcel: &binder::binder_impl::BorrowedParcel<'_>)
    -> Result<(), CallbackFailure> {
    let failure = unsafe { native_parcel_sdk_enforce_no_data_avail(parcel.as_native().cast()) };
    if failure.is_null() { Ok(()) } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

/// Reuses the original Status/LocalException producer when a callback crosses the client ABI.
#[cold]
#[inline(never)]
pub fn status_to_callback_failure(status: Status) -> CallbackFailure {
    // A callback/Binder catch needs the producer's actual facts even when it has
    // no printer. Thread's printable uncaught projection is a separate contract.
    match original_exception(&status, false) {
        Some(failure) => unsafe { CallbackFailure::from_uncaught(failure) },
        None => CallbackFailure::new(OpaqueStatusFailure(status)),
    }
}

// A producer may supply a description without a Throwable printer. Keep its actual Status and
// LocalException lease as the cause, while reading the existing description rather than replacing
// it with empty AStatus fields. This does not make an opaque failure usable as a Throwable.
struct OpaqueStatusFailure(Status);
impl std::fmt::Display for OpaqueStatusFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let original = self.0.local_exception();
        let describe = original.and_then(|value| unsafe {
            value.readout().cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref()
        }).and_then(|readout| readout.describe);
        if let (Some(original), Some(describe)) = (original, describe) {
            unsafe extern "C" fn emit(context: *mut std::ffi::c_void, bytes: *const u8, length: usize) {
                if length != 0 {
                    (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(bytes, length));
                }
            }
            let mut bytes = Vec::<u8>::new();
            unsafe { describe(original.object(), (&mut bytes as *mut Vec<u8>).cast(), emit); }
            output.write_str(&String::from_utf8_lossy(&bytes))
        } else {
            std::fmt::Display::fmt(&self.0, output)
        }
    }
}
impl std::fmt::Debug for OpaqueStatusFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}
impl std::error::Error for OpaqueStatusFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&self.0) }
}

// A transparent LocalException lifetime lease. Operations always receive the producer's
// original context; the adapter neither captures a stack nor substitutes a Throwable class.
struct OriginalLease {
    _failure: CallbackFailure,
    uncaught: Option<native_thread_abi::UncaughtFailure>,
    readout: native_throwable_print_abi::LocalExceptionReadout,
}
unsafe impl Send for OriginalLease {}
unsafe impl Sync for OriginalLease {}
impl Drop for OriginalLease {
    fn drop(&mut self) { if let Some(failure) = &self.uncaught { unsafe {
        failure.error.destroy.expect("original callback release")(failure.error.payload);
    } } }
}
unsafe extern "C" fn retain_original(context: *mut std::ffi::c_void) {
    std::sync::Arc::increment_strong_count(context.cast::<OriginalLease>());
}
unsafe extern "C" fn release_original(context: *mut std::ffi::c_void) {
    drop(std::sync::Arc::from_raw(context.cast::<OriginalLease>()));
}
unsafe fn original<'a>(context: *const std::ffi::c_void) -> &'a native_thread_abi::UncaughtFailure {
    (*context.cast::<OriginalLease>()).uncaught.as_ref().expect("producer readout lease")
}
unsafe extern "C" fn describe_original(context: *const std::ffi::c_void, output: *mut std::ffi::c_void,
    emit: unsafe extern "C" fn(*mut std::ffi::c_void, *const u8, usize)) {
    let lease = &*context.cast::<OriginalLease>();
    if let Some(failure) = &lease.uncaught {
        if let Some(describe) = failure.error.describe {
            describe(failure.error.payload, output, emit);
            return;
        }
    }
    let description = lease._failure.to_string();
    emit(output, description.as_ptr(), description.len());
}
unsafe extern "C" fn print_original(context: *const std::ffi::c_void,
    target: *const native_throwable_print_abi::PrintStreamOrWriter) -> native_throwable_print_abi::CallResult {
    let failure = original(context);
    failure.print_stack.expect("original printer")(failure.error.payload, target)
}
// Preserve the actual no-argument virtual operation's original context under
// this same local-exception lease. This is independent of explicit target IO.
// API: M:java.lang.Throwable#printStackTrace()
unsafe extern "C" fn print_no_args_original(context: *const std::ffi::c_void,
    target: *const native_throwable_print_abi::PrintStreamOrWriter) -> native_throwable_print_abi::CallResult {
    let readout=original(context).readout;
    readout.operations.print_no_args.expect("original no-argument printer")(readout.context, target)
}
unsafe extern "C" fn leaf_original(context: *const std::ffi::c_void) -> native_throwable_print_abi::leaf::View {
    let readout = original(context).readout;
    readout.operations.leaf_view.expect("original leaf readout")(readout.context)
}
unsafe extern "C" fn root_original(context: *const std::ffi::c_void) -> native_throwable_print_abi::leaf::View {
    let readout = original(context).readout;
    readout.operations.root_view.expect("original root readout")(readout.context)
}
unsafe extern "C" fn cause_original(context: *const std::ffi::c_void) -> native_throwable_print_abi::Cause {
    let readout = original(context).readout;
    readout.operations.get_cause.expect("original cause readout")(readout.context)
}
pub fn callback_failure_to_status(failure: CallbackFailure) -> Status {
    let status = Status::new_service_specific_error_str(0, Some(failure.to_string()));
    callback_failure_with_status(failure, status)
}

/// Consumes the same original callback failure into a retained local exception lease.
/// This does not construct a wire Status or infer any exception category; unavailable readout
/// stays unavailable, and the original failure/image remain retained through this lease.
pub fn callback_failure_local_exception(failure: CallbackFailure) -> binder::LocalException {
    let uncaught = failure.uncaught();
    let mut readout = native_throwable_print_abi::BorrowedException::UNAVAILABLE.operations;
    if let Some(original) = &uncaught {
        let operations = original.readout.operations;
        readout = native_throwable_print_abi::LocalExceptionReadout {
            describe: Some(describe_original),
            print_stack: original.print_stack.map(|_| print_original as _),
            print_no_args: operations.print_no_args.map(|_|print_no_args_original as _),
            leaf_view: operations.leaf_view.map(|_| leaf_original as _),
            root_view: operations.root_view.map(|_| root_original as _),
            get_cause: operations.get_cause.map(|_| cause_original as _),
            ..operations
        };
    }
    // A real opaque producer still has its existing CallbackFailure description. No flags,
    // class view, cause view or printer are invented when the producer has no Throwable readout.
    readout.describe = Some(describe_original);
    let lease = std::sync::Arc::new(OriginalLease { _failure: failure, uncaught, readout });
    let operations = (&lease.readout as *const native_throwable_print_abi::LocalExceptionReadout).cast();
    let object = std::sync::Arc::into_raw(lease).cast_mut().cast();
    unsafe {
        binder::LocalException::from_owned(object, operations, retain_original, release_original)
    }
}

/// Adds the original producer's local reference without changing an existing wire diagnostic.
pub fn callback_failure_with_status(failure: CallbackFailure, status: Status) -> Status {
    status.with_local_exception(callback_failure_local_exception(failure))
}

/// Transfers the original Framework exception's operations to a Thread uncaught boundary.
/// This does not reconstruct a Throwable from Status fields or capture a new stack. A status
/// without producer-supplied printing remains unchanged and explicitly incomplete.
pub fn into_uncaught_exception(status: Status) -> Result<native_thread_abi::UncaughtFailure, Status> {
    uncaught_exception(&status).ok_or(status)
}

/// Acquires an original exception lease while the caller retains its Status (for example an
/// Arc-held owner failure). This uses the same producer operations and does not copy a Throwable.
pub fn uncaught_exception(status: &Status) -> Option<native_thread_abi::UncaughtFailure> {
    original_exception(status, true)
}

fn original_exception(status: &Status, requires_printer: bool)
    -> Option<native_thread_abi::UncaughtFailure> {
    use native_throwable_print_abi::LocalExceptionReadout;
    let original = status.local_exception()?;
    // LocalException's constructor requires exactly this readout ABI (or null), not an
    // arbitrary erased type. The borrowed table stays live through the original reference.
    let readout = unsafe { original.readout().cast::<LocalExceptionReadout>().as_ref() }?;
    if requires_printer && readout.print_stack.is_none() { return None; }
    let print_stack = readout.print_stack;
    let describe = readout.describe;
    let thread_death = readout.thread_death;
    let (payload, _, _, release) = original.clone().into_raw_parts();
    Some(native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload, destroy: Some(release), describe },
        thread_death, print_stack,
        readout: native_thread_abi::BorrowedException { context: payload, operations: *readout },
    })
}

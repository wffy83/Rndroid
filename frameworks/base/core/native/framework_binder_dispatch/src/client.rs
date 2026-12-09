// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Safe entry-scope facade for selected Framework Binder dispatch bodies.
//!
//! This preserves the available Native error category/message for the original one-way Binder
//! warning. The platform Binder owner interprets retained local Throwable references and handles
//! unencodable RuntimeExceptions. BinderCallsStats is
//! invoked by the shared owner at Binder.java's entry, exception, and finally positions. Actual
//! AppOps collection flags enter the original AppOps owner through that same platform scope;
//! this stateless facade never stores a second callback/configuration or per-thread note map.
#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
use binder::binder_impl::BorrowedParcel;
use binder::{Status, StatusCode};
use binder::unstable_api::AsNative;
use std::{ffi::c_void, ptr::NonNull};

const NOT_INBOUND: u8 = 0;
const INBOUND_SYNCHRONOUS: u8 = 1;
const INBOUND_ONEWAY: u8 = 2;
const ENTRY_FAILED: u8 = 3;

#[derive(Clone, Copy, Eq, PartialEq)]
enum TransactionMode {
    Direct,
    InboundSynchronous,
    InboundOneway,
}

extern "C" {
    fn native_framework_binder_dispatch_install_header_hooks(
        interface_class: *const c_void,
        before_interface_header: BeforeInterfaceHeader,
        context_kind: u8,
    );
    fn native_framework_binder_dispatch_clear_reply(parcel: *mut c_void);
}

#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_owner::{
    native_framework_binder_dispatch_owner_preopen as native_framework_binder_dispatch_preopen,
    native_framework_binder_dispatch_owner_begin as native_framework_binder_dispatch_begin,
    native_framework_binder_dispatch_owner_mode as native_framework_binder_dispatch_mode,
    native_framework_binder_dispatch_owner_end as native_framework_binder_dispatch_end,
    native_framework_binder_dispatch_owner_finish as native_framework_binder_dispatch_finish,
    native_framework_binder_dispatch_owner_report_oneway_exception as native_framework_binder_dispatch_platform_report_exception,
    native_framework_binder_dispatch_owner_report_failure as native_framework_binder_dispatch_report_failure,
};

#[cfg(not(native_framework_libcore))]
extern "C" {
    fn native_framework_binder_dispatch_preopen(
        trace_name: *const u8,
        trace_name_length: usize,
        binder_class: *const u8,
        binder_class_length: usize,
        method_name: *const u8,
        method_name_length: usize,
        transaction_code: i32,
        flags: u32,
    ) -> *mut c_void;
    fn native_framework_binder_dispatch_begin(
        trace_name: *const u8,
        trace_name_length: usize,
        binder_class: *const u8,
        binder_class_length: usize,
        method_name: *const u8,
        method_name_length: usize,
        transaction_code: i32,
    ) -> *mut c_void;
    fn native_framework_binder_dispatch_mode(session: *const c_void) -> u8;
    fn native_framework_binder_dispatch_end(session: *mut c_void);
    fn native_framework_binder_dispatch_finish(
        session: *mut c_void,
        parcel: *const c_void,
        request_size: i32,
        reply_size: i32,
    );
    fn native_framework_binder_dispatch_platform_report_exception(
        session: *mut c_void,
        original: *const binder::LocalException,
        checked_remote: bool,
    ) -> bool;
    fn native_framework_binder_dispatch_report_failure(
        session: *mut c_void,
        origin: u8,
        exception: i32,
        transaction: i32,
        service_specific: i32,
        remote_transport: bool,
        message: *const u8,
        message_length: usize,
        original: *const binder::LocalException,
    ) -> u8;
}

const FAILURE_ORIGIN_SERVICE: u8 = 1;
const FAILURE_ORIGIN_PARCEL_DECODE: u8 = 2;
const EX_TRANSACTION_FAILED: i32 = -129;

/// C-compatible selected-class callback invoked by the platform NDK before it validates an
/// interface token. The generated callback treats the Parcel pointers as opaque and returns an
/// owner session only for a real selected inbound endpoint.
/// The ordinary installer supplies null context; explicit class/object installers
/// instead borrow their process-lifetime class or the actual live NDK userdata.
pub type BeforeInterfaceHeader = extern "C" fn(
    transaction_code: u32,
    in_parcel: *const c_void,
    out_parcel: *mut c_void,
    flags: u32,
    context: *mut c_void,
) -> *mut c_void;

/// Original Java Binder metadata for one selected generated Framework endpoint.
///
/// This is intentionally endpoint data supplied by the owning generated AIDL invocation, not a
/// reflection substitute or an annotation framework. It gives BinderCallsStats the same class,
/// transaction code, and resolved method name that the Java stub would observe.
#[derive(Clone, Copy)]
pub struct Endpoint {
    pub binder_class: &'static str,
    pub method_name: &'static str,
    pub transaction_code: i32,
    /// Binder.java's fully qualified AIDL trace name, or absent for the
    /// original stack-tracking-only branch that has no Native owner yet.
    pub trace_name: Option<&'static str>,
}

fn endpoint_spans(endpoint: Endpoint) -> (*const u8, usize) {
    endpoint
        .trace_name
        .map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()))
}

/// Installs the narrow pre-header hook while the generated local Binder class is initialized.
/// Only the selected class obtains it; normal Rust AIDL classes keep the ordinary NDK path.
/// Its callback context remains null, including when its receiver shares a callback
/// with a class-context installation.
pub fn install_header_hooks(
    class: binder::binder_impl::InterfaceClass,
    before_interface_header: BeforeInterfaceHeader,
) {
    unsafe {
        native_framework_binder_dispatch_install_header_hooks(
            class.as_raw(), before_interface_header, 0);
    }
}

/// Installs the same hook with the actual process-lifetime class identity as borrowed context.
/// Selected classes sharing a transaction number use that identity, not the number, to dispatch.
pub fn install_header_hooks_with_class_context(
    class: binder::binder_impl::InterfaceClass,
    before_interface_header: BeforeInterfaceHeader,
) {
    unsafe {
        native_framework_binder_dispatch_install_header_hooks(
            class.as_raw(), before_interface_header, 1);
    }
}

/// Installs the selected class's hook with its actual inbound NDK userdata.
/// The callback borrows the same object as this class's on_transact, only for this
/// transaction; it owns no reference and receives null if no inbound Binder exists.
pub fn install_header_hooks_with_object_context(
    class: binder::binder_impl::InterfaceClass,
    before_interface_header: BeforeInterfaceHeader,
) {
    unsafe {
        native_framework_binder_dispatch_install_header_hooks(
            class.as_raw(), before_interface_header, 2);
    }
}

/// Opens a selected Framework Binder scope before NDK interface-token validation. Only the
/// native class hook calls this, with the actual transaction flags. Same-process C++ Parcel
/// calls enter JavaBBinder/execTransact too; ordinary direct Framework methods must not call it.
pub fn preopen(endpoint: Endpoint, flags: u32) -> *mut c_void {
    let (trace_name, trace_name_length) = endpoint_spans(endpoint);
    unsafe {
        native_framework_binder_dispatch_preopen(
            trace_name,
            trace_name_length,
            endpoint.binder_class.as_ptr(),
            endpoint.binder_class.len(),
            endpoint.method_name.as_ptr(),
            endpoint.method_name.len(),
            endpoint.transaction_code,
            flags,
        )
    }
}

/// A single marked generated-stub body. It is neither Send nor Sync: libbinder ingress and the
/// matching BinderTransactionContext scope are thread-affine.
pub struct Transaction {
    session: NonNull<c_void>,
    mode: TransactionMode,
    finished: bool,
    // An original Error/unknown or unencodable RuntimeException belongs to NDK's
    // existing completion. Generated finally must not complete that scope early.
    deferred_completion: bool,
}

impl Transaction {
    /// Starts the original entry scope. Stack-tracking-only trace names are deliberately not
    /// synthesized while that original global Binder switch has no Native owner.
    #[inline(never)]
    pub fn enter(endpoint: Endpoint) -> Result<Self, StatusCode> {
        let (name, length) = endpoint_spans(endpoint);
        let session = unsafe {
            native_framework_binder_dispatch_begin(
                name,
                length,
                endpoint.binder_class.as_ptr(),
                endpoint.binder_class.len(),
                endpoint.method_name.as_ptr(),
                endpoint.method_name.len(),
                endpoint.transaction_code,
            )
        };
        let session = NonNull::new(session).expect("Framework Binder dispatch session allocation");
        let mode = match unsafe { native_framework_binder_dispatch_mode(session.as_ptr()) } {
            NOT_INBOUND => TransactionMode::Direct,
            INBOUND_SYNCHRONOUS => TransactionMode::InboundSynchronous,
            INBOUND_ONEWAY => TransactionMode::InboundOneway,
            ENTRY_FAILED => {
                // callStarted or AppOps start failed before the generated body. Keep its original
                // payload in the same owner until NDK completion restores identity and
                // reports it; no argument decoding, service call or exception reply occurs.
                unsafe { native_framework_binder_dispatch_end(session.as_ptr()) };
                return Err(StatusCode::UNKNOWN_TRANSACTION);
            }
            _ => panic!("invalid Framework Binder dispatch mode"),
        };
        Ok(Self { session, mode, finished: false, deferred_completion: false })
    }

    /// Reports an original exception only in an unfinished, actual inbound one-way body.
    /// None leaves direct/synchronous/completed transactions entirely untouched; it is not success.
    /// checked_remote is the producer's checked RemoteException fact, never transaction flags.
    /// Some(false) preserves the owner's fatal-after-NDK-finally exit; callers must not finish it
    /// early or treat it as handled. The original lease stays retained through that completion.
    pub fn report_original_oneway_exception(
        &self,
        original: &binder::LocalException,
        checked_remote: bool,
    ) -> Option<bool> {
        if self.finished || self.mode != TransactionMode::InboundOneway {
            return None;
        }
        Some(unsafe {
            native_framework_binder_dispatch_platform_report_exception(
                self.session.as_ptr(), original, checked_remote)
        })
    }

    /// Records a result returned by the actual Native service body. On a real one-way ingress it
    /// emits Binder.java's warning with the retained leaf, or the available Native status fields.
    /// The platform owner alone selects the synchronous unencodable RuntimeException branch.
    fn report_service_failure(&self, status: &Status) -> u8 {
        let message = status.exception_message();
        unsafe {
            native_framework_binder_dispatch_report_failure(
                self.session.as_ptr(),
                FAILURE_ORIGIN_SERVICE,
                status.exception_code() as i32,
                status.raw_transaction_error(),
                status.service_specific_error(),
                status.is_remote_transport_failure(),
                message.as_ptr(),
                message.len(),
                status.local_exception().map_or(std::ptr::null(), |value| value),
            )
        }
    }

    /// Records an argument-unmarshalling failure. A Rust `StatusCode` has no Java Throwable
    /// object or message, so the owner labels its actual Native decode stage instead of claiming a
    /// fabricated Java exception class.
    fn report_parcel_decode_failure(&self, status: StatusCode) {
        unsafe {
            native_framework_binder_dispatch_report_failure(
                self.session.as_ptr(),
                FAILURE_ORIGIN_PARCEL_DECODE,
                EX_TRANSACTION_FAILED,
                status as i32,
                0,
                false,
                std::ptr::null(),
                0,
                std::ptr::null(),
            );
        }
    }

    /// Handles the selected body result after the real transaction flags have been captured.
    /// A driver one-way call receives the Java catch/log/finally outcome (`Ok(())` after logging).
    /// A synchronous ingress writes the exception or follows Parcel's original unencodable
    /// RuntimeException rethrow. Direct calls do not acquire that ingress logging policy.
    #[cold]
    #[inline(never)]
    pub fn recover_service_failure(
        &self,
        status: &Status,
        reply: &mut BorrowedParcel<'_>,
    ) -> std::result::Result<(), StatusCode> {
        let unencodable = self.report_service_failure(status) == 1;
        if self.mode == TransactionMode::InboundOneway {
            return Ok(());
        }
        unsafe { native_framework_binder_dispatch_clear_reply(reply.as_native_mut().cast()) };
        if unencodable {
            // Parcel.writeException writes code 0 BEFORE rethrowing the original unchecked
            // exception. The finally observer sees this four-byte reply, not an empty one.
            reply.write(&0i32)?;
            return Err(StatusCode::UNKNOWN_TRANSACTION);
        }
        reply.write(status)
    }

    /// Consumes a marked generated service result. A retained local exception is
    /// authoritative; its AStatus is only a diagnostic and cannot encode its UTF-16,
    /// producer catch facts, stack or original unencodable/outer-thread exit.
    /// The existing Binder failure SDK preserves that same producer lease while
    /// the sole Framework Binder/Parcel owners perform the catch and reply.
    #[cfg(target_os = "android")]
    #[cold]
    #[inline(never)]
    pub fn recover_owned_service_failure(
        &mut self,
        status: Status,
        reply: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        if status.local_exception().is_none() || self.mode == TransactionMode::Direct {
            return self.recover_service_failure(&status, reply);
        }
        let failure = native_binder_failure_sdk::status_to_callback_failure(status);
        #[cfg(native_framework_libcore)]
        {
            // This is an unfinished, actual ingress. Enter Binder's original inner
            // finally and catch directly with the same borrowed reply and failure.
            let result = unsafe {
                crate::native_framework_binder_dispatch_owner::complete_original_failure(
                    self.session.as_ptr(), failure, reply)
            };
            self.deferred_completion = result.is_err();
            result
        }
        #[cfg(not(native_framework_libcore))]
        match unsafe { native_binder_failure_sdk::recover_callback_failure(
            self.session.as_ptr(), failure, reply) } {
            Ok(Ok(())) => Ok(()),
            Ok(Err(status)) => {
                self.deferred_completion = true;
                Err(status)
            },
            Err(failure) => {
                // Direct calls were excluded above. A live actual ingress always
                // accepts even an unknown producer through its original outer
                // report; this branch means the Native session contract was lost.
                // Keep the original lease through the existing diagnostic before
                // terminating, rather than returning a fabricated Android reply.
                eprintln!("Native Binder ingress contract lost: {failure}");
                std::process::abort();
            },
        }
    }

    /// Reads a marked Framework reply through its original Parcel exception
    /// consumer, including arbitrary UTF-16 and retained producer error data.
    #[cfg(target_os = "android")]
    #[inline(never)]
    pub fn read_service_reply(reply: &BorrowedParcel<'_>) -> binder::Result<()> {
        native_binder_failure_sdk::read_exception_status(reply)
    }

    /// Handles a generated argument decode failure. A real synchronous ingress clears and writes
    /// the exact Native status representation; a real one-way ingress follows Binder.java's
    /// log-and-return behavior. A non-ingress direct invocation keeps its raw `StatusCode` rather
    /// than acquiring Java catch behavior or silently converting it into success.
    #[cold]
    #[inline(never)]
    pub fn recover_parcel_decode_failure(
        &self,
        status: StatusCode,
        reply: &mut BorrowedParcel<'_>,
    ) -> std::result::Result<(), StatusCode> {
        self.report_parcel_decode_failure(status);
        match self.mode {
            TransactionMode::InboundOneway => Ok(()),
            TransactionMode::InboundSynchronous => {
                // Unlike a Java Throwable, the Rust decoder retains a raw Native status code.
                // Serialize that exact status shape instead of inventing an exception class or
                // changing it to a transport success/failure surrogate.
                let native_status = Status::from(status);
                unsafe { native_framework_binder_dispatch_clear_reply(reply.as_native_mut().cast()) };
                reply.write(&native_status)
            }
            TransactionMode::Direct => Err(status),
        }
    }

    /// Borrows the same thread-affine platform session for its original Rust owner. This is
    /// not a cross-APP/foreign ABI or a new state owner; it must not outlive this Transaction.
    /// # Safety
    /// Only the resident platform owner may use this pointer, synchronously on this thread.
    pub unsafe fn platform_session(&self) -> *mut c_void { self.session.as_ptr() }

    /// Runs Binder.java's trace/observer finally work after generated unmarshalling and body
    /// execution, after AppOps' inner finally. The raw Parcel request-header work source is deliberately read by the shared
    /// Framework libbinder bridge here, after the interface header has been accepted.
    #[inline(never)]
    pub fn finish(&mut self, data: &BorrowedParcel<'_>, reply: &BorrowedParcel<'_>) {
        if self.deferred_completion { return; }
        unsafe {
            native_framework_binder_dispatch_finish(
                self.session.as_ptr(),
                data.as_native().cast(),
                data.get_data_size(),
                reply.get_data_size(),
            );
        }
        self.finished = true;
    }
}

impl Drop for Transaction {
    fn drop(&mut self) {
        unsafe { native_framework_binder_dispatch_end(self.session.as_ptr()) };
    }
}

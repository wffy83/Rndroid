// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original StatsManager pull registration state and lock/lookup/error ordering.
//! The callback Binder factory is supplied by the Framework wrapper, not run on another thread.
#![allow(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_future_task_abi as result_types;
// The same stateless contract Frame re-exports. It contains no Context authority or cache;
// importing its declaring crate does not require the entire Frame implementation.
use native_context_abi as context_types;
mod abi;
mod pull_callback;
mod result;
pub use abi::ScheduleOutcome;
pub use pull_callback::{PullAtomWork, StatsPullAtomCallback, StatsPullExecutor};
pub use result::{CallFailure, Error, PullAtomMetadata, Result};
pub use result_types::Completion;
pub use native_stats_event::StatsEvent;
use abi::{Complete, MakeCallback, Outcome};
use binder::unstable_api::AsNative;
use binder::{Status, Strong, SpIBinder};
use native_binder_failure_sdk::{is_remote_aidl_exception_status, BinderFailure};
use crate::native_framework_binder_client::LocalInterface;
use native_monitor_client::Monitor;
use native_stats_manager_aidl::aidl::android::os::IStatsManagerService::transactions;
use native_handler_runtime::CallbackFailure;
use native_stats_manager_local_abi::{
    Complete as LocalComplete, StatsManagerServiceTable, StatusView, DESCRIPTOR,
};
use once_cell::sync::Lazy;
use std::{
    ffi::{c_char, c_void, CStr},
    sync::{Arc, Mutex},
};

static LOCK: Lazy<Monitor> = Lazy::new(Monitor::new);
enum Service {
    // The lease and original Binder are cached together, exactly as Stub.asInterface's local
    // result. Calls use only the attached owner-specific C table, never a cross-image vtable.
    Local(LocalInterface),
    // queryLocalInterface miss selects the generated Proxy. Its oneway transact(false) behavior
    // applies even when the underlying Binder happens to be hosted in this process.
    Proxy(SpIBinder),
}
pub struct StatsManager {
    service: Mutex<Option<Arc<Service>>>,
}
struct Failure {
    kind: u32,
    status: BinderFailure,
    request_size: i32,
    original: Option<CallbackFailure>,
}
type OwnerResult<T> = std::result::Result<T, Failure>;
extern "C" {
    fn AStatus_getMessage(status: *const c_void) -> *const c_char;
}
impl From<BinderFailure> for Failure {
    fn from(status: BinderFailure) -> Self {
        Self {
            kind: 1,
            status,
            request_size: -1,
            original: None,
        }
    }
}
impl From<Status> for Failure {
    fn from(status: Status) -> Self {
        let raw = unsafe { AStatus_getMessage(status.as_native().cast()) };
        let message = if raw.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(raw) }.to_string_lossy().into_owned()
        };
        let request_size = status.transaction_request_size().unwrap_or(-1);
        let diagnostics = BinderFailure {
            exception_code: status.exception_code() as i32,
            transaction_error: status.transaction_error() as i32,
            service_specific_error: status.service_specific_error(),
            message,
        };
        Self {
            kind: 1,
            request_size,
            original: Some(native_binder_failure_sdk::status_to_callback_failure(status)),
            status: diagnostics,
        }
    }
}
fn null(message: &str) -> Failure {
    Failure::from_original(native_throwable_sdk::null_pointer_message(
        Some(&message.to_utf16_vec())), 1)
}
impl Failure {
    fn into_api_error(self) -> Error {
        if self.kind == 3 { return Error::Unregistration; }
        let cause = CallFailure {
            status: self.status,
            request_size: (self.request_size >= 0).then_some(self.request_size),
            original: self.original,
        };
        match self.kind {
            1 => Error::Call(cause),
            2 => Error::Registration(cause),
            _ => unreachable!("invalid StatsManager owner result"),
        }
    }

    fn from_original(original: CallbackFailure, kind: u32) -> Self {
        Self { kind, status: BinderFailure { exception_code: 0, transaction_error: 0,
            service_specific_error: 0, message: String::new() }, request_size: -1,
            original: Some(original) }
    }
}
impl StatsManager {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { service: Mutex::new(None) })
    }

    pub fn reference(self: &Arc<Self>) -> native_application_abi::Reference {
        let handle = Arc::into_raw(Arc::clone(self)).cast();
        unsafe { native_application_abi::Reference::from_raw_parts(
            handle, native_stats_manager_retain, native_stats_manager_release) }
    }

    pub fn set_pull_atom_callback_queued(
        &self, atom: i32, metadata: Option<&PullAtomMetadata>,
        executor: Arc<dyn StatsPullExecutor>, callback: Arc<dyn StatsPullAtomCallback>,
    ) -> Result<()> {
        self.register_platform(atom, metadata, Some(executor), callback)
    }

    pub fn set_pull_atom_callback_direct(
        &self, atom: i32, metadata: Option<&PullAtomMetadata>,
        callback: Arc<dyn StatsPullAtomCallback>,
    ) -> Result<()> {
        self.register_platform(atom, metadata, None, callback)
    }

    pub fn clear_pull_atom_callback(&self, atom: i32) -> Result<()> {
        self.unregister(atom).map_err(Failure::into_api_error)
    }

    fn register_platform(
        &self, atom: i32, metadata: Option<&PullAtomMetadata>,
        executor: Option<Arc<dyn StatsPullExecutor>>, callback: Arc<dyn StatsPullAtomCallback>,
    ) -> Result<()> {
        let default = PullAtomMetadata::default();
        let metadata = metadata.unwrap_or(&default);
        self.register(atom, metadata.cooldown_ms, metadata.timeout_ms,
            || metadata.additive_fields.as_deref().unwrap_or(&[]),
            || pull_callback::new_platform(atom, callback, executor))
            .map_err(Failure::into_api_error)
    }

    fn register<'a>(
        &self, atom: i32, cooldown_ms: i64, timeout_ms: i64,
        additive: impl FnOnce() -> &'a [i32],
        make_callback: impl FnOnce() -> Strong<dyn statsd_aidl::aidl::android::os::IPullAtomCallback::IPullAtomCallback>,
    ) -> OwnerResult<()> {
        let _guard = LOCK.enter();
        let service = self.service()?;
        let puller = make_callback();
        // The original wrapper is constructed after lookup, even for a null
        // service. The actual call is the point that dereferences the service.
        service.ok_or_else(|| null("StatsManagerService is null"))?
            .register_pull_atom_callback(atom, cooldown_ms, timeout_ms, additive(), &puller)
    }

    fn unregister(&self, atom: i32) -> OwnerResult<()> {
        let _guard = LOCK.enter();
        self.service()?.ok_or_else(|| null("StatsManagerService is null"))?
            .unregister_pull_atom_callback(atom)
    }

    // sLock is held. The field mutex only protects Rust access, never spans a Binder call or
    // factory callback; original recursive sLock reentry must not deadlock on a second mutex.
    fn service(&self) -> OwnerResult<Option<Arc<Service>>> {
        if let Some(service) = self
            .service
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            return Ok(Some(service));
        }
        // StatsServiceManager's stateless registerer delegates to THIS shared Framework owner.
        // No statsd lookup, wait loop, death reset or successful-lookup bootstrap-cache insertion.
        let service = crate::native_framework_service_manager::get_service_original("statsmanager")
            .map_err(|original| Failure::from_original(original, 1))?
            .map(|binder| {
                if let Some(local) = LocalInterface::query(&binder, DESCRIPTOR) {
                    Service::Local(local)
                } else {
                    Service::Proxy(binder)
                }
            })
            .map(Arc::new);
        *self.service.lock().unwrap_or_else(|e| e.into_inner()) = service.clone();
        Ok(service)
    }
}
unsafe extern "C" fn receive_local(context: *mut c_void, status: *const StatusView) {
    let status = &*status;
    let result = if status.exception == binder::ExceptionCode::NONE as i32
        && status.transport == binder::StatusCode::OK as i32
    {
        Ok(())
    } else {
        let bytes = if status.message_length == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(status.message, status.message_length)
        };
        let message = String::from_utf8_lossy(bytes);
        let original = Status::from_ndk_fields(
            status.exception,
            status.transport,
            status.service_specific,
            Some(&message),
            (status.request_size >= 0).then_some(status.request_size),
        );
        Err(if status.local_exception.is_null() { original } else {
            original.with_local_exception((*status.local_exception).clone())
        })
    };
    *context.cast::<Option<binder::Result<()>>>() = Some(result);
}
impl Service {
    fn register_pull_atom_callback(
        &self,
        atom: i32,
        cooldown_ms: i64,
        timeout_ms: i64,
        additive: &[i32],
        puller: &Strong<dyn statsd_aidl::aidl::android::os::IPullAtomCallback::IPullAtomCallback>,
    ) -> OwnerResult<()> {
        match self {
            Self::Local(local) => {
                let callback = puller.as_binder();
                let mut result = None;
                let table = unsafe { local.table::<StatsManagerServiceTable>() };
                unsafe {
                    (table.register_pull_atom_callback)(
                        local.context(),
                        atom,
                        cooldown_ms,
                        timeout_ms,
                        additive.as_ptr(),
                        additive.len(),
                        callback.as_native().cast_mut().cast(),
                        receive_local as LocalComplete,
                        (&mut result as *mut Option<binder::Result<()>>).cast(),
                    )
                };
                call_result(result.expect("synchronous local StatsManagerService registration"), true)
            }
            Self::Proxy(service) => transaction_result(
                native_binder_failure_sdk::transact_with_descriptor(service,
                    &DESCRIPTOR.to_utf16_vec(),
                    transactions::registerPullAtomCallback, binder::binder_impl::FLAG_ONEWAY,
                    false, |mut data| {
                        native_binder_failure_sdk::write_int(&mut data, atom)?;
                        native_binder_failure_sdk::write_long(&mut data, cooldown_ms)?;
                        native_binder_failure_sdk::write_long(&mut data, timeout_ms)?;
                        // Original Parcel.writeIntArray: length before elements.
                        native_binder_failure_sdk::write_int(&mut data, additive.len() as i32)?;
                        for value in additive { native_binder_failure_sdk::write_int(&mut data, *value)?; }
                        native_binder_failure_sdk::write_strong_binder(&mut data, Some(&puller.as_binder()))
                    }), true),
        }
    }
    fn unregister_pull_atom_callback(&self, atom: i32) -> OwnerResult<()> {
        match self {
            Self::Local(local) => {
                let mut result = None;
                let table = unsafe { local.table::<StatsManagerServiceTable>() };
                unsafe {
                    (table.unregister_pull_atom_callback)(
                        local.context(),
                        atom,
                        receive_local as LocalComplete,
                        (&mut result as *mut Option<binder::Result<()>>).cast(),
                    )
                };
                call_result(result.expect("synchronous local StatsManagerService unregistration"), false)
            }
            Self::Proxy(service) => transaction_result(
                native_binder_failure_sdk::transact_with_descriptor(service,
                    &DESCRIPTOR.to_utf16_vec(),
                    transactions::unregisterPullAtomCallback, binder::binder_impl::FLAG_ONEWAY,
                    false, |mut data| native_binder_failure_sdk::write_int(&mut data, atom)), false),
        }
    }
}
fn wrap_remote(original: CallbackFailure, registering: bool) -> Failure {
    let result = if registering {
        // Original RuntimeException(String,Throwable) does not evaluate cause.toString.
        match native_throwable_sdk::retained_cause(&original) {
            Some(cause) => native_throwable_sdk::runtime_exception_message_cause(
                Some(&"Unable to register pull callback".to_utf16_vec()), cause),
            // A producer without Throwable capability stays explicit, never
            // guessed from its enum or scalar message.
            None => original,
        }
    } else {
        // Original unregister catch deliberately drops the RemoteException cause.
        native_throwable_sdk::runtime_exception_message(
            Some(&"Unable to unregister pull atom callback".to_utf16_vec()))
    };
    Failure::from_original(result, 1)
}
fn transaction_result(result: std::result::Result<native_binder_failure_sdk::BinderReply,
    native_binder_failure_sdk::BinderTransactionFailure>, registering: bool) -> OwnerResult<()> {
    match result {
        // Java's original unversioned oneway proxy ignores transact(false).
        Ok(_) => Ok(()),
        Err(error) if error.remote_exception => Err(wrap_remote(error.failure, registering)),
        Err(error) => Err(Failure::from_original(error.failure, 1)),
    }
}
fn call_result(result: binder::Result<()>, registering: bool) -> OwnerResult<()> {
    match result {
        Err(error) if is_remote_aidl_exception_status(&error) => {
            Err(wrap_remote(native_binder_failure_sdk::status_to_callback_failure(error), registering))
        }
        result => result.map_err(Failure::from),
    }
}
unsafe fn complete(result: OwnerResult<()>, callback: Complete, context: *mut c_void) {
    let failure = result.err();
    let status = failure.as_ref().map(|value| &value.status);
    let outcome = Outcome {
        kind: failure.as_ref().map_or(0, |v| v.kind),
        exception: status.map_or(0, |v| v.exception_code),
        transport: status.map_or(0, |v| v.transaction_error),
        service_specific: status.map_or(0, |v| v.service_specific_error),
        request_size: failure.as_ref().map_or(-1, |v| v.request_size),
        message: status.map_or(std::ptr::null(), |v| v.message.as_ptr()),
        message_length: status.map_or(0, |v| v.message.len()),
        original_failure: failure.as_ref().and_then(|value| value.original.as_ref())
            .map_or(std::ptr::null_mut(), |value| value.clone().into_owned_handle()),
    };
    callback(context, &outcome);
}

#[no_mangle]
pub extern "C" fn native_stats_manager_create() -> *const c_void {
    // Original Context constructor does not query Binder. Context owns this instance identity.
    Arc::into_raw(StatsManager::new()).cast()
}
/// # Safety
/// Handle is a live instance from create/retain; each retained reference is released once.
#[no_mangle]
pub unsafe extern "C" fn native_stats_manager_retain(handle: *const c_void) {
    Arc::increment_strong_count(handle.cast::<StatsManager>());
}
/// # Safety
/// Consumes one owned reference and must not race a call lacking its own retained reference.
#[no_mangle]
pub unsafe extern "C" fn native_stats_manager_release(handle: *const c_void) {
    Arc::decrement_strong_count(handle.cast::<StatsManager>());
}
/// # Safety
/// All pointers are borrowed synchronously. The factory transfers one owned callback context;
/// complete copies any retained status data. Neither callback may unwind across the C ABI.
#[no_mangle]
pub unsafe extern "C" fn native_stats_manager_register(
    handle: *const c_void,
    atom: i32,
    cooldown_ms: i64,
    timeout_ms: i64,
    additive: *const i32,
    count: usize,
    make: MakeCallback,
    factory_context: *mut c_void,
    callback: Complete,
    context: *mut c_void,
) {
    let manager = &*handle.cast::<StatsManager>();
    complete(manager.register(atom, cooldown_ms, timeout_ms,
        || if count == 0 { &[] } else { std::slice::from_raw_parts(additive, count) },
        || pull_callback::new_foreign(atom, make(factory_context))), callback, context);
}
/// # Safety
/// Same handle and synchronous result callback contract as register; no callback is cancelled.
#[no_mangle]
pub unsafe extern "C" fn native_stats_manager_unregister(
    handle: *const c_void,
    atom: i32,
    callback: Complete,
    context: *mut c_void,
) {
    complete((&*handle.cast::<StatsManager>()).unregister(atom), callback, context);
}

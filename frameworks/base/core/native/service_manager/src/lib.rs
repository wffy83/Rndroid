// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/ServiceManager.java
//   Copyright (C) 2007 The Android Open Source Project

//! Framework ServiceManager shared state, not the native servicemanager authority.

#[cfg(not(native_framework_libcore))]
extern crate self as native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_stat_logger;

#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
use native_utf16::EncodeUtf16 as _;
mod abi;
use abi::{DeclarationResult, LookupResult, StatusResult, StatusView};
pub use native_binder_failure_sdk::BinderFailure;
use native_handler_runtime::CallbackFailure;
mod types;
pub use types::{GetServiceError, ServiceNotFoundException,
    DUMP_FLAG_PRIORITY_CRITICAL, DUMP_FLAG_PRIORITY_DEFAULT, DUMP_FLAG_PRIORITY_HIGH,
    DUMP_FLAG_PRIORITY_NORMAL, DUMP_FLAG_PROTO};
use binder::unstable_api::{new_spibinder, AIBinder, AsNative};
use binder::SpIBinder;
use crate::native_stat_logger::{get_time, StatLogger};
use once_cell::sync::Lazy;
use std::collections::BTreeMap;
use std::ffi::{c_char, c_void, CStr};
use std::sync::{Arc, Mutex, MutexGuard};

extern "C" {
    #[cfg(target_os = "android")]
    fn native_service_manager_wait(name: *const u16, length: usize) -> *mut AIBinder;
    fn native_service_manager_context() -> *mut c_void;
    fn native_service_manager_release_context(context: *mut c_void);
    fn native_service_manager_as_binder(context: *mut c_void) -> *mut AIBinder;
    fn native_service_manager_add(manager: *mut c_void, name: *const u8, length: usize,
        service: *mut AIBinder, allow_isolated: bool, dump_priority: i32,
        callback: StatusResult, context: *mut c_void);
    fn native_service_manager_check(manager: *mut c_void, name: *const u8,
        length: usize, callback: LookupResult, context: *mut c_void);
    fn native_service_manager_is_declared(manager: *mut c_void, name: *const u8,
        length: usize, callback: DeclarationResult, context: *mut c_void);
    fn native_service_manager_property(name: *const c_char, fallback: i32) -> i32;
    fn native_service_manager_slow(duration: i32, name: *const c_char, length: usize);
    fn native_service_manager_stats(count: i32, duration: i32, interval: i32);
    fn AIBinder_incStrong(binder: *mut AIBinder);
    fn getuid() -> u32;
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}
#[derive(Default)]
struct Logs { accumulated_us: i32, count: i32, last_stats: i64, last_slow: i64, last_slow_time: i64 }
// Opaque ownership of the existing generated C++ IServiceManager proxy; no Rust ABI crosses.
struct Manager(*mut c_void);
unsafe impl Send for Manager {}
unsafe impl Sync for Manager {}
impl Drop for Manager {
    fn drop(&mut self) { unsafe { native_service_manager_release_context(self.0) }; }
}
struct Shared {
    cache: Mutex<BTreeMap<Vec<u8>, Option<SpIBinder>>>,
    manager: Mutex<Option<Arc<Manager>>>,
    stat_logger: StatLogger<1>,
    logs: Mutex<Logs>,
    slow_core: i64,
    slow_other: i64,
    calls_core: i32,
    calls_other: i32,
}
fn property(name: &[u8], fallback: i32) -> i32 {
    unsafe { native_service_manager_property(name.as_ptr().cast(), fallback) }
}
static SHARED: Lazy<Shared> = Lazy::new(|| {
    // Original static property values are captured once; multiplication is Java int before long.
    let slow_core = property(b"debug.servicemanager.slow_call_core_ms\0", 10).wrapping_mul(1000) as i64;
    let slow_other = property(b"debug.servicemanager.slow_call_ms\0", 50).wrapping_mul(1000) as i64;
    let calls_core = property(b"debug.servicemanager.log_calls_core\0", 100);
    let calls_other = property(b"debug.servicemanager.log_calls\0", 200);
    Shared { cache: Mutex::new(BTreeMap::new()), manager: Mutex::new(None),
        stat_logger: StatLogger::new(&["getService()"]), logs: Mutex::new(Logs::default()),
        slow_core, slow_other, calls_core, calls_other }
});

/// Original ApplicationThread.bindApplication installs the AMS-provided map
/// before posting core settings or starting the application's main callbacks.
pub(crate) fn init_application_service_cache(
    services: impl IntoIterator<Item = (Vec<u8>, Option<SpIBinder>)>,
) -> Result<(), CallbackFailure> {
    let mut cache = lock(&SHARED.cache);
    if !cache.is_empty() {
        return Err(native_throwable_sdk::illegal_state_message(Some(
            &"setServiceCache may only be called once".to_utf16_vec())));
    }
    cache.extend(services);
    Ok(())
}

fn manager() -> Arc<Manager> {
    let absent = lock(&SHARED.manager).is_none();
    if absent {
        let resolved = Arc::new(Manager(unsafe { native_service_manager_context() }));
        *lock(&SHARED.manager) = Some(resolved);
    }
    lock(&SHARED.manager).clone().expect("Binder context object missing")
}

/// Original ServiceManager.getDeclaredInstances, using the Binder of the same
/// cached IServiceManager. Nullable array/elements remain Java wire values;
/// neither the HAL interface's annotations nor C++ UTF-8 vectors prevalidate them.
#[cfg(target_os = "android")]
pub fn get_declared_instances(interface: &[u16])
    -> Result<Option<Vec<Option<Vec<u16>>>>, native_handler_runtime::CallbackFailure> {
    use binder::binder_impl::FIRST_CALL_TRANSACTION;
    use native_binder_failure_sdk::{read_exception, status_to_callback_failure,
        transact_with_descriptor, rethrow_callback_failure_from_system_server};
    let manager = manager();
    let binder = unsafe { new_spibinder(native_service_manager_as_binder(manager.0)) }
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    // Unversioned Java proxy does not reject transact(false) or invoke a HAL
    // default implementation. readException/createStringArray see its empty reply.
    let result = (|| {
        let reply = transact_with_descriptor(&binder,
            &"android.os.IServiceManager".to_utf16_vec(),
            FIRST_CALL_TRANSACTION + 7, 0, true, |mut data|
                native_binder_death::proxy::write_string16(&mut data, Some(interface))
                    .map_err(status_to_callback_failure))?;
        let parcel = reply.parcel.as_ref().ok_or_else(||
            native_binder_failure_sdk::BinderTransactionFailure {
                failure: native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData, "IServiceManager reply is absent")),
                remote_exception: false,
            })?;
        read_exception(parcel.borrowed_ref())?;
        crate::native_parcel_owner::value::create_string16_array(parcel.borrowed_ref())
            .map_err(|failure| native_binder_failure_sdk::BinderTransactionFailure {
                failure, remote_exception: false,
            })
    })();
    match result {
        Ok(instances) => Ok(instances),
        Err(error) if error.remote_exception => {
            let readout = native_throwable_sdk::borrowed_readout(&error.failure)
                .ok_or_else(|| error.failure.clone())?;
            unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
                &"ServiceManager".to_utf16_vec(),
                &"error in getDeclaredInstances".to_utf16_vec(), readout) }
                .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
            Err(rethrow_callback_failure_from_system_server(error.failure))
        },
        Err(error) => Err(error.failure),
    }
}

/// Original two-argument ServiceManager.addService for a same-platform owner.
/// Uses this class's cached IServiceManager Binder and Java proxy's request/reply
/// operations, retaining the actual write/transport/readException Throwable.
/// RemoteException alone is logged and caught; registration is not readiness.
#[cfg(target_os = "android")]
pub fn add_service_original(name: &[u16], service: &SpIBinder)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    use binder::binder_impl::FIRST_CALL_TRANSACTION;
    use native_binder_failure_sdk::{read_exception, status_to_callback_failure,
        transact_with_descriptor, BinderTransactionFailure};
    let manager = manager();
    let binder = unsafe { new_spibinder(native_service_manager_as_binder(manager.0)) }
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let result = (|| {
        // The original unversioned Java proxy continues to readException after
        // transact(false); no NDK default-priority policy or local cache insert.
        let reply = transact_with_descriptor(&binder,
            &"android.os.IServiceManager".to_utf16_vec(),
            FIRST_CALL_TRANSACTION + 2, 0, true, |mut data| {
                native_binder_death::proxy::write_string16(&mut data, Some(name))
                    .map_err(status_to_callback_failure)?;
                native_binder_death::proxy::write_strong_binder(&mut data, Some(service))
                    .map_err(status_to_callback_failure)?;
                native_binder_death::proxy::write_int(&mut data, 0)
                    .map_err(status_to_callback_failure)?;
                native_binder_death::proxy::write_int(&mut data, 1 << 3)
                    .map_err(status_to_callback_failure)
            })?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
            failure: native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, "IServiceManager publication reply is absent")),
            remote_exception: false,
        })?;
        read_exception(parcel.borrowed_ref())
    })();
    match result {
        Ok(()) => Ok(()),
        Err(error) if error.remote_exception => {
            let readout = native_throwable_sdk::borrowed_readout(&error.failure)
                .ok_or_else(|| error.failure.clone())?;
            unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
                &"ServiceManager".to_utf16_vec(),
                &"error in addService".to_utf16_vec(), readout) }
                .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
            Ok(())
        },
        Err(error) => Err(error.failure),
    }
}

/// Forces the original class state at Zygote preload, without looking up any Binder service.
pub fn initialize() { Lazy::force(&SHARED); }

/// Original ServiceManager.addService with default dump priority.
pub fn add_service(name: &str, service: SpIBinder) -> Result<(), BinderFailure> {
    add_service_with_options(name, service, false, DUMP_FLAG_PRIORITY_DEFAULT)
}

/// Publishes with the exact ServiceManager options and RemoteException catch.
pub fn add_service_with_options(name: &str, mut service: SpIBinder,
    allow_isolated: bool, dump_priority: i32) -> Result<(), BinderFailure> {
    unsafe { add_service_raw(name.as_bytes(), service.as_native_mut(), allow_isolated, dump_priority) }
}

unsafe fn add_service_raw(name: &[u8], service: *mut AIBinder, allow_isolated: bool,
    dump_priority: i32) -> Result<(), BinderFailure> {
    // ABI-INTEROP: android::IServiceManager::addService
    unsafe extern "C" fn receive(context: *mut c_void, status: *const StatusView) {
        let result = status_result(&*status, ());
        *context.cast::<Option<Result<(), BinderFailure>>>() = Some(result);
    }
    let manager = manager();
    let mut output: Option<Result<(), BinderFailure>> = None;
    native_service_manager_add(manager.0, name.as_ptr(), name.len(), service, allow_isolated,
        dump_priority, receive, (&mut output as *mut Option<Result<(), BinderFailure>>).cast());
    match output.expect("synchronous ServiceManager publication result") {
        Err(error) if error.is_remote_aidl_exception() => {
            log_remote_failure("addService", &error);
            Ok(())
        }
        result => result,
    }
}

/// Original ServiceManager.isDeclared, including its RemoteException-to-false path.
pub fn is_declared(name: &str) -> Result<bool, BinderFailure> {
    is_declared_bytes(name.as_bytes())
}

fn is_declared_bytes(name: &[u8]) -> Result<bool, BinderFailure> {
    // ABI-INTEROP: android::IServiceManager::isDeclared
    unsafe extern "C" fn receive(context: *mut c_void, status: *const StatusView, declared: bool) {
        let result = status_result(&*status, declared);
        *context.cast::<Option<Result<bool, BinderFailure>>>() = Some(result);
    }
    let manager = manager();
    let mut output: Option<Result<bool, BinderFailure>> = None;
    unsafe {
        native_service_manager_is_declared(manager.0, name.as_ptr(), name.len(),
            receive, (&mut output as *mut Option<Result<bool, BinderFailure>>).cast());
    }
    match output.expect("synchronous ServiceManager declaration result") {
        Err(error) if error.is_remote_aidl_exception() => {
            log_remote_failure("isDeclared", &error);
            Ok(false)
        }
        result => result,
    }
}

unsafe fn status_result<T>(status: &StatusView, value: T) -> Result<T, BinderFailure> {
    if status.exception_code == 0 { Ok(value) } else { Err(status.failure()) }
}

fn log_remote_failure(operation: &str, error: &BinderFailure) {
    // The unversioned Java proxy reads an empty transact(false) reply as success
    // or false, with no RemoteException log.
    if error.transaction_error != binder::StatusCode::UNKNOWN_TRANSACTION as i32 {
        crate::native_log_output::error(crate::native_log_output::MAIN, "ServiceManager",
            &format!("error in {operation}: {error}\n{}", std::backtrace::Backtrace::force_capture()));
    }
}

fn status_view(error: Option<&BinderFailure>) -> StatusView {
    match error {
        Some(error) => StatusView { exception_code: error.exception_code,
            transaction_error: error.transaction_error, service_specific_error: error.service_specific_error,
            message: error.message.as_ptr(), message_length: error.message.len() },
        None => StatusView { exception_code: 0, transaction_error: 0,
            service_specific_error: 0, message: std::ptr::null(), message_length: 0 },
    }
}

/// Original ServiceManager.addService with its synchronous ABI completion.
/// # Safety
/// Name and service are borrowed for the call. The callback must copy retained status data.
#[no_mangle]
pub unsafe extern "C" fn native_framework_service_manager_add_service(name: *const u8,
    length: usize, service: *mut AIBinder, allow_isolated: bool, dump_priority: i32,
    callback: StatusResult, context: *mut c_void) {
    let name = if length == 0 { &[] } else { std::slice::from_raw_parts(name, length) };
    let result = add_service_raw(name, service, allow_isolated, dump_priority);
    callback(context, &status_view(result.as_ref().err()));
}

/// Original ServiceManager.isDeclared with its synchronous ABI completion.
/// # Safety
/// Name is borrowed for length bytes. The callback must copy retained status data.
#[no_mangle]
pub unsafe extern "C" fn native_framework_service_manager_is_declared(name: *const u8,
    length: usize, callback: DeclarationResult, context: *mut c_void) {
    let name = if length == 0 { &[] } else { std::slice::from_raw_parts(name, length) };
    let result = is_declared_bytes(name);
    callback(context, &status_view(result.as_ref().err()), result.unwrap_or(false));
}

/// Original waitForDeclaredService, with the existing libbinder waiter and allowBlocking.
#[cfg(target_os = "android")]
pub fn wait_for_declared_service(name: &str) -> Result<Option<SpIBinder>, BinderFailure> {
    if !is_declared(name)? { return Ok(None); }
    let name = name.to_utf16_vec();
    let service = unsafe { new_spibinder(native_service_manager_wait(name.as_ptr(), name.len())) };
    if let Some(service) = &service { native_framework_binder_client::allow_blocking(service); }
    Ok(service)
}

/// Original getServiceOrThrow on this same cache and producer exception.
pub fn get_service_or_throw(name: &str) -> Result<SpIBinder, GetServiceError> {
    match get_service(name).map_err(GetServiceError::Lookup)? {
        Some(service) => Ok(service),
        None => Err(GetServiceError::NotFound(ServiceNotFoundException::new(name))),
    }
}

/// Original getService for same-Framework Rust owners, entering this same cache/proxy and
/// timing/catch state directly. Non-remote bridge failures retain their actual status fields.
pub fn get_service(name: &str) -> Result<Option<SpIBinder>, BinderFailure> {
    get_service_bytes(name.as_bytes())
}

fn get_service_bytes(name: &[u8]) -> Result<Option<SpIBinder>, BinderFailure> {
    if let Some(Some(service)) = lock(&SHARED.cache).get(name) { return Ok(Some(service.clone())); }
    let start = get_time();
    let manager = manager();
    unsafe extern "C" fn receive(context: *mut c_void, status: *const StatusView, raw: *mut AIBinder) {
        let service = new_spibinder(raw);
        let value = if (*status).exception_code == 0 { Ok(service) }
            else { Err((*status).failure()) };
        *context.cast::<Option<Result<Option<SpIBinder>, BinderFailure>>>() = Some(value);
    }
    let mut result: Option<Result<Option<SpIBinder>, BinderFailure>> = None;
    unsafe { native_service_manager_check(manager.0, name.as_ptr(), name.len(), receive,
        (&mut result as *mut Option<Result<Option<SpIBinder>, BinderFailure>>).cast()); }
    let result = match result.expect("synchronous IServiceManager reply") {
        Ok(service) => service,
        // The unversioned Java proxy does not reject transact(false): its empty reply reads
        // as null and rawGetService still records a successful lookup duration.
        Err(error) if error.exception_code == binder::ExceptionCode::TRANSACTION_FAILED as i32
            && error.transaction_error == binder::StatusCode::UNKNOWN_TRANSACTION as i32 => None,
        Err(error) if error.is_remote_aidl_exception() => {
            crate::native_log_output::error(crate::native_log_output::MAIN, "ServiceManager",
                &format!("error in getService: {error}\n{}", std::backtrace::Backtrace::force_capture()));
            return Ok(None); // Original catch is outside rawGetService's timing/counters.
        }
        Err(error) => return Err(error),
    };
    record_lookup(name, start);
    // Original outer getService allowBlocking, after rawGetService's timing/logging. Cache hits
    // return as-is above; they must not undo a caller's later defaultBlocking on a cached proxy.
    if let Some(service) = &result { native_framework_binder_client::allow_blocking(service); }
    Ok(result)
}

/// Same Framework getService cache, manager and statistics, retaining the original
/// request/readException failure for real Android consumers. Only RemoteException
/// is logged and caught by the original outer getService; null is not cached here.
#[cfg(target_os = "android")]
pub fn get_service_original(name: &str)
    -> Result<Option<SpIBinder>, native_handler_runtime::CallbackFailure> {
    lookup_service_original(name, true)
}

/// Original checkService: the same cache/proxy and allowBlocking, without
/// rawGetService's duration counters or slow-call logging. No separate cache.
#[cfg(target_os = "android")]
pub fn check_service_original(name: &str)
    -> Result<Option<SpIBinder>, native_handler_runtime::CallbackFailure> {
    lookup_service_original(name, false)
}

#[cfg(target_os = "android")]
fn lookup_service_original(name: &str, timed: bool)
    -> Result<Option<SpIBinder>, native_handler_runtime::CallbackFailure> {
    use binder::binder_impl::FIRST_CALL_TRANSACTION;
    use native_binder_failure_sdk::{read_exception, status_to_callback_failure,
        transact_with_descriptor, BinderTransactionFailure};
    if let Some(Some(service)) = lock(&SHARED.cache).get(name.as_bytes()) {
        return Ok(Some(service.clone()));
    }
    let start = timed.then(get_time);
    let manager = manager();
    let binder = unsafe { new_spibinder(native_service_manager_as_binder(manager.0)) }
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let result: Result<Option<SpIBinder>, BinderTransactionFailure> = (|| {
        // API 34 ServiceManagerProxy.getService calls checkService. The original
        // unversioned Java proxy ignores transact(false), then reads its reply.
        let reply = transact_with_descriptor(&binder,
            &"android.os.IServiceManager".to_utf16_vec(),
            FIRST_CALL_TRANSACTION + 1, 0, true, |mut data|
                native_binder_death::proxy::write_string16(&mut data,
                    Some(&name.to_utf16_vec()))
                    .map_err(status_to_callback_failure))?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
            failure: native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, "IServiceManager lookup reply is absent")),
            remote_exception: false,
        })?;
        read_exception(parcel.borrowed_ref())?;
        Ok(native_binder_death::proxy::read_strong_binder(parcel.borrowed_ref()))
    })();
    let result = match result {
        Ok(service) => service,
        Err(error) if error.remote_exception => {
            let readout = native_throwable_sdk::borrowed_readout(&error.failure)
                .ok_or_else(|| error.failure.clone())?;
            unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
                &"ServiceManager".to_utf16_vec(),
                &if timed { "error in getService" } else { "error in checkService" }
                    .to_utf16_vec(), readout) }
                .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
            return Ok(None); // Catch outside rawGetService: no timing/counter update.
        },
        Err(error) => return Err(error.failure),
    };
    if let Some(start) = start { record_lookup(name.as_bytes(), start); }
    if let Some(service) = &result { native_framework_binder_client::allow_blocking(service); }
    Ok(result)
}

// Both selected representations share the original rawGetService state and
// commit point. Failed lookups do not update these counters or slow-call logs.
fn record_lookup(name: &[u8], start: i64) {
    let duration = SHARED.stat_logger.log_duration_stat(0, start)
        .expect("fixed ServiceManager statistic zero exists") as i32;
    let core = unsafe { getuid() } % 100_000 < 10_000;
    let threshold = if core { SHARED.slow_core } else { SHARED.slow_other };
    let mut logs = lock(&SHARED.logs);
    logs.accumulated_us = logs.accumulated_us.wrapping_add(duration);
    logs.count = logs.count.wrapping_add(1);
    let now = get_time() / 1000;
    if duration as i64 >= threshold
        && (now > logs.last_slow.wrapping_add(5000) || logs.last_slow_time < duration as i64) {
        unsafe { native_service_manager_slow(duration / 1000, name.as_ptr().cast(), name.len()) };
        logs.last_slow = now;
        logs.last_slow_time = duration as i64;
    }
    let interval = if core { SHARED.calls_core } else { SHARED.calls_other };
    if logs.count >= interval && now >= logs.last_stats.wrapping_add(5000) {
        unsafe { native_service_manager_stats(logs.count, logs.accumulated_us / 1000,
            now.wrapping_sub(logs.last_stats) as i32) };
        logs.count = 0;
        logs.accumulated_us = 0;
        logs.last_stats = now;
    }
    drop(logs);
}

/// Shared getService with lossless status fields and exactly one transferred Binder reference.
/// # Safety
/// Name is borrowed for length bytes; callback/context are live synchronously. The callback
/// must adopt/release the Binder and copy any retained status message before returning.
#[no_mangle]
pub unsafe extern "C" fn native_framework_service_manager_get_service_result(name: *const u8,
    length: usize, callback: LookupResult, context: *mut c_void) {
    let name = if length == 0 { &[] } else { std::slice::from_raw_parts(name, length) };
    match get_service_bytes(name) {
        Ok(service) => {
            let raw = service.map_or(std::ptr::null_mut(), |mut service| {
                let raw = service.as_native_mut();
                AIBinder_incStrong(raw);
                raw
            });
            let status = StatusView { exception_code: 0, transaction_error: 0,
                service_specific_error: 0, message: std::ptr::null(), message_length: 0 };
            callback(context, &status, raw);
        }
        Err(error) => {
            let status = StatusView { exception_code: error.exception_code,
                transaction_error: error.transaction_error, service_specific_error: error.service_specific_error,
                message: error.message.as_ptr(), message_length: error.message.len() };
            callback(context, &status, std::ptr::null_mut());
        }
    }
}

/// One borrowed bootstrap map entry. Null Binder values are distinct from absent entries.
/// Original typed getService for APP callers. Success transfers the same nullable
/// Binder; failure transfers one original Throwable from this shared owner.
/// # Safety
/// Name is admitted non-null UTF-8. Output is writable for a nullable owned
/// Binder; a non-null failure owns exactly one CallbackFailure reference.
// API: M:android.os.ServiceManager#getService(java.lang.String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_framework_service_manager_get_service_original(
    name: *const u8, length: usize, output: *mut *mut AIBinder) -> *mut c_void {
    let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(name, length) };
    match get_service_original(std::str::from_utf8_unchecked(bytes)) {
        Ok(value) => {
            output.write(value.map_or(std::ptr::null_mut(), |mut value| {
                let raw = value.as_native_mut();
                AIBinder_incStrong(raw);
                raw
            }));
            std::ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}

/// One borrowed bootstrap map entry. Null Binder values are distinct from absent entries.
#[repr(C)]
pub struct CacheEntry {
    /// Terminated service name.
    pub name: *const c_char,
    /// Borrowed nullable Binder.
    pub binder: *mut AIBinder,
}
/// Original initServiceCache: rejects only an already nonempty cache, so empty initialization
/// may be repeated. No discovery call populates this bootstrap map.
/// # Safety
/// Entries/names/Binder references must remain valid through the call; no references are consumed.
/// Returns 0, -1 for the original already-initialized condition, or -22 for invalid C input.
#[no_mangle]
pub unsafe extern "C" fn native_framework_service_manager_init_cache(entries: *const CacheEntry,
    count: usize) -> i32 {
    let entries = if count == 0 { &[] } else {
        if entries.is_null() { return -22; }
        std::slice::from_raw_parts(entries, count)
    };
    let mut cache = lock(&SHARED.cache);
    if !cache.is_empty() { return -1; }
    if entries.iter().any(|entry| entry.name.is_null()) { return -22; }
    for entry in entries {
        if !entry.binder.is_null() { AIBinder_incStrong(entry.binder); }
        cache.insert(CStr::from_ptr(entry.name).to_bytes().to_vec(), new_spibinder(entry.binder));
    }
    0
}

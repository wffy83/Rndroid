// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Trust's SystemServiceRegistry StaticServiceFetcher and cached Framework manager.
//! The cache/monitor and manager live once in this shared product, across Framework images.
//! No TrustManagerService authority, listeners, policy or extra thread is introduced here.
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use native_application_abi::Reference;
use native_handler_runtime::{Handler, Looper};
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::{ffi::c_void, sync::{Arc, Mutex}};

struct TrustManager { _handler: Handler, _service: binder::SpIBinder }
struct StaticFetcher { monitor: Monitor, cached: Mutex<Option<Arc<TrustManager>>> }
static FETCHER: Lazy<StaticFetcher> = Lazy::new(|| StaticFetcher {
    monitor: Monitor::new(), cached: Mutex::new(None),
});
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<TrustManager>());
}
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<TrustManager>()));
}
type Receive = unsafe extern "C" fn(*mut c_void, Reference);
type Failure = unsafe extern "C" fn(*mut c_void, i32, i32, i32, *const u8, usize);

/// The callbacks are synchronous. `missing` invokes the original SystemServiceRegistry
/// onServiceNotFound while its STATIC fetcher monitor is held, including reentrant calls.
/// A missing result is not cached. Failure likewise leaves the cached instance unchanged.
/// # Safety
/// Context/callbacks must remain valid until return; receive consumes its original owner ref.
#[no_mangle]
pub unsafe extern "C" fn native_trust_manager_get(context: *mut c_void,
    missing: unsafe extern "C" fn(*mut c_void), receive: Receive, failure: Failure) {
    let _monitor = FETCHER.monitor.enter();
    let cached = FETCHER.cached.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let manager = if let Some(manager) = cached { manager } else {
        let service = match native_framework_service_manager::get_service("trust") {
            Ok(Some(service)) => service,
            Ok(None) => {
                missing(context);
                // Original returns mCachedInstance AFTER onServiceNotFound: its WTF callback
                // may reenter the same fetcher and publish an instance. Do not overwrite that
                // instance with a cached miss or return an earlier snapshot.
                let current = FETCHER.cached.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(manager) = current {
                    receive(context, unsafe { Reference::from_raw_parts(Arc::into_raw(manager).cast(), retain, release) });
                }
                return;
            },
            Err(error) => {
                failure(context, error.exception_code, error.transaction_error,
                    error.service_specific_error, error.message.as_ptr(), error.message.len());
                return;
            }
        };
        // TrustManager's field initializer runs on the ORIGINAL main Looper before the
        // constructor assigns mService. No Context-local Handler, Executor or service query.
        let Some(handler) = Looper::main_handler() else {
            let message = b"TrustManager main Looper is null";
            failure(context, binder::ExceptionCode::NULL_POINTER as i32, 0, 0,
                message.as_ptr(), message.len());
            return;
        };
        // The empty listener map needs no allocation until a real registration is admitted.
        // This constructor view exposes no listener/lock operation or surrogate success.
        let manager = Arc::new(TrustManager { _handler: handler, _service: service });
        *FETCHER.cached.lock().unwrap_or_else(|e| e.into_inner()) = Some(manager.clone());
        manager
    };
    receive(context, unsafe { Reference::from_raw_parts(Arc::into_raw(manager).cast(), retain, release) });
}

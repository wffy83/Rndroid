// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SystemServiceRegistry NETD_SERVICE StaticServiceFetcher.
//! Only its cache/monitor are shared here; netd remains the original native Binder authority.
use binder::{
    unstable_api::{new_spibinder, AIBinder, AsNative},
    SpIBinder,
};
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::{ffi::c_void, sync::Mutex};

struct StaticFetcher {
    monitor: Monitor,
    cached: Mutex<Option<SpIBinder>>,
}
static NETD: Lazy<StaticFetcher> = Lazy::new(|| StaticFetcher {
    monitor: Monitor::new(),
    cached: Mutex::new(None),
});
type Create = unsafe extern "C" fn(*mut c_void, *mut *mut AIBinder) -> *mut c_void;

/// Returns one owned Binder reference, or the original owned failure carrier.
/// # Safety
/// `create` synchronously performs original createService/onServiceNotFound, returning an
/// owned Binder or error. `output` is writable and callbacks remain resident until return.
#[no_mangle]
pub unsafe extern "C" fn native_system_service_registry_netd(
    context: *mut c_void,
    create: Create,
    output: *mut *mut AIBinder,
) -> *mut c_void {
    *output = std::ptr::null_mut();
    let _monitor = NETD.monitor.enter();
    let cached = NETD.cached.lock().expect("NETD fetcher field").clone();
    if cached.is_none() {
        let mut created = std::ptr::null_mut();
        let error = create(context, &mut created);
        if !error.is_null() {
            return error;
        }
        if let Some(service) = new_spibinder(created) {
            let old = NETD
                .cached
                .lock()
                .expect("NETD fetcher field")
                .replace(service);
            drop(old);
        }
        // A miss is not cached. onServiceNotFound can reenter and fill mCachedInstance:
        // always read the field after the callback rather than returning the old snapshot.
    }
    let current = NETD.cached.lock().expect("NETD fetcher field").clone();
    if let Some(mut service) = current {
        extern "C" {
            fn AIBinder_incStrong(binder: *mut AIBinder);
        }
        let raw = service.as_native_mut();
        AIBinder_incStrong(raw);
        *output = raw;
    }
    std::ptr::null_mut()
}

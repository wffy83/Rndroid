// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/compat/CompatChanges.java
// Copyright (C) 2020 The Android Open Source Project

//! CompatChanges.QUERY_CACHE and ChangeIdStateCache's original cached service reference.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

pub(crate) mod abi;
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[cfg(native_framework_libcore)]
use crate::native_property_invalidated_cache as property_cache;
#[cfg(not(native_framework_libcore))]
use native_property_invalidated_cache_client as property_cache;
use abi::{Complete, DESCRIPTOR, LocalCompat, Query, StatusRef};
use binder::{FromIBinder, Status, StatusCode};
use native_framework_binder_client::LocalInterface;
use native_platform_compat_aidl::aidl::com::android::server::compat::nativecompat::INativePlatformCompat::INativePlatformCompat;
use property_cache::{PropertyInvalidatedCache, QueryError};
#[cfg(not(native_framework_libcore))]
use property_cache::WriteResult;
use once_cell::sync::Lazy;
use parking_lot::{Mutex, ReentrantMutex};
use std::{ffi::c_void, sync::{Arc, atomic::{AtomicBool, Ordering}}};
const KEY: &str = "cache_key.is_compat_change_enabled";
static DISABLED: AtomicBool = AtomicBool::new(false);
struct Cache {
    values: PropertyInvalidatedCache,
    service: Mutex<Option<Arc<Service>>>,
    service_monitor: ReentrantMutex<()>,
}
static CACHE: Lazy<Cache> = Lazy::new(|| Cache {
    values: PropertyInvalidatedCache::new(KEY, KEY, 64).expect("literal ChangeIdStateCache key"),
    service: Mutex::new(None), service_monitor: ReentrantMutex::new(()),
});
enum Service { Local(LocalInterface), Remote(binder::Strong<dyn INativePlatformCompat>) }

/// Direct original IPlatformCompat.Stub.asInterface, without CompatChanges' query cache,
/// cached service, identity clearing or missing-service substitution. The caller owns its
/// original per-instance reference (e.g. ImePlatformCompatUtils.mPlatformCompat).
pub struct PlatformCompatConnection(Service);
impl PlatformCompatConnection {
    pub fn from_service_manager() -> binder::Result<Option<Self>> {
        let binder = native_framework_service_manager::get_service("platform_compat")
            .map_err(|error| Status::from_ndk_fields(error.exception_code, error.transaction_error,
                error.service_specific_error, Some(&error.message), None))?;
        binder.map(|binder| match LocalInterface::query(&binder, DESCRIPTOR) {
            Some(local) => Ok(Self(Service::Local(local))),
            None => FromIBinder::try_from(binder).map(|remote| Self(Service::Remote(remote)))
                .map_err(Status::from),
        }).transpose()
    }

    /// Original direct UID query: no PIC state, caller identity or Remote-only catch is
    /// changed here. Those policies remain in the class that owns this connection.
    pub fn is_change_enabled_by_uid(&self, change_id: i64, uid: i32) -> binder::Result<bool> {
        match &self.0 {
            Service::Local(local) => {
                unsafe extern "C" fn receive(output: *mut c_void, value: bool, status: StatusRef) {
                    *output.cast::<Option<binder::Result<bool>>>() = Some(status.copy_result().map(|()| value));
                }
                let query = Query { by_uid: true, change_id, package: std::ptr::null(),
                    package_len: 0, uid, user_id: 0 };
                let mut result = None;
                unsafe { (local.table::<LocalCompat>().query)(local.context(), &query, receive,
                    (&mut result as *mut Option<binder::Result<bool>>).cast()) };
                result.expect("synchronous local PlatformCompat query")
            },
            Service::Remote(service) => {
                let reply = native_binder_death::proxy::transact(&service.as_binder(), 4, 0, true, |mut data| {
                    data.write(&change_id)?; data.write(&uid)
                })?.parcel.expect("synchronous PlatformCompat query reply");
                native_binder_death::proxy::read_exception(reply.borrowed_ref())?;
                Ok(native_binder_death::proxy::read_int(reply.borrowed_ref()) != 0)
            },
        }
    }
}
fn missing_service() -> Status {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    static READOUT: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8), print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        java_error: false, thread_death: false, runtime_exception: true, unknown_host: false, dead_system: false,
    };
    static INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout { describe: None, ..READOUT };
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    let trace = unsafe { native_stack_trace_capture() };
    let description = native_throwable_text_abi::Description::utf8("java.lang.RuntimeException",
        Some("Could not get PlatformCompatService instance!"));
    let readout = if description.code() == 0 { &READOUT } else { &INCOMPLETE };
    let original = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, trace), (readout as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    // RuntimeException has no dedicated Parcel exception code. Keep its actual producer.
    Status::from(StatusCode::UNKNOWN_ERROR).with_local_exception(original)
}
impl Cache {
    fn service(&self) -> binder::Result<Arc<Service>> {
        if let Some(service) = self.service.lock().clone() { return Ok(service); }
        let _monitor = self.service_monitor.lock();
        if let Some(service) = self.service.lock().clone() { return Ok(service); }
        let binder = native_framework_service_manager::get_service("platform_compat")
            .map_err(|error| Status::from_ndk_fields(error.exception_code, error.transaction_error,
                error.service_specific_error, Some(&error.message), None))?.ok_or_else(missing_service)?;
        let service = Arc::new(match LocalInterface::query(&binder, DESCRIPTOR) {
            Some(local) => Service::Local(local),
            None => Service::Remote(FromIBinder::try_from(binder)?),
        });
        *self.service.lock() = Some(service.clone());
        // Original ChangeIdStateCache has no death recipient and never clears this reference.
        Ok(service)
    }
    unsafe fn recompute(&self, query: &Query) -> binder::Result<bool> {
        let _identity = native_binder_process::BinderCallingIdentity::clear();
        let result = (|| match &*self.service()? {
            Service::Local(local) => {
                unsafe extern "C" fn receive(output: *mut c_void, value: bool, status: StatusRef) {
                    *output.cast::<Option<binder::Result<bool>>>() = Some(status.copy_result().map(|()| value));
                }
                let mut result = None;
                (local.table::<LocalCompat>().query)(local.context(), query, receive,
                    (&mut result as *mut Option<binder::Result<bool>>).cast());
                result.expect("synchronous local PlatformCompat query")
            },
            Service::Remote(service) => {
                // Native owner-specific interface folds only the Java carrier, not permissions,
                // reporting or authority. Use the shared Framework transport/exception path.
                let code = if query.by_uid { 4 } else { 3 };
                let reply = native_binder_death::proxy::transact(&service.as_binder(), code, 0, true, |mut data| {
                    data.write(&query.change_id)?;
                    if query.by_uid { data.write(&query.uid) } else {
                        let package = if query.package.is_null() { None } else {
                            Some(std::slice::from_raw_parts(query.package, query.package_len))
                        };
                        data.write(&package)?;
                        data.write(&query.user_id)
                    }
                })?.parcel.expect("synchronous PlatformCompat query reply");
                native_binder_death::proxy::read_exception(reply.borrowed_ref())?;
                Ok(native_binder_death::proxy::read_int(reply.borrowed_ref()) != 0)
            },
        })();
        result.map_err(|error| if native_binder_death::is_remote_aidl_exception_status(&error) {
            native_binder_death::remote_exception::rethrow_from_system_server(error)
        } else { error })
    }
}
/// # Safety
/// Arguments are well-formed synchronous borrows supplied by the paired client.
#[no_mangle]
pub unsafe extern "C" fn native_compat_changes_query(query: *const Query, complete: Complete, output: *mut c_void) {
    let query = &*query;
    let mut key = vec![u8::from(query.by_uid)];
    key.extend_from_slice(&query.change_id.to_le_bytes());
    key.extend_from_slice(&query.uid.to_le_bytes());
    key.extend_from_slice(&query.user_id.to_le_bytes());
    if !query.by_uid {
        key.push(u8::from(query.package.is_null()));
        if !query.package.is_null() {
            for unit in std::slice::from_raw_parts(query.package, query.package_len) {
                key.extend_from_slice(&unit.to_le_bytes());
            }
        }
    }
    let result = match CACHE.values.query(&key, false, || CACHE.recompute(query).map(|value| Some(vec![u8::from(value)]))) {
        Ok(Some(value)) if value.len() == 1 => Ok(value[0] != 0),
        Err(QueryError::Recompute(error)) => Err(error),
        _ => Err(Status::from(StatusCode::UNKNOWN_ERROR)),
    };
    match result { Ok(value) => complete(output, value, StatusRef::OK),
        Err(error) => complete(output, false, StatusRef::borrow(&error)) }
}
/// Invalidate ChangeIdStateCache without initializing CompatChanges.QUERY_CACHE.
pub(crate) fn invalidate_cache() -> Result<(), property_cache::PropertyWriteError> {
    if DISABLED.load(Ordering::Relaxed) {
        Ok(())
    } else {
        property_cache::invalidate(c"cache_key.is_compat_change_enabled")
    }
}
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub extern "C" fn native_compat_changes_invalidate() -> WriteResult {
    WriteResult::from_result(invalidate_cache())
}
/// Original test-only ChangeIdStateCache.disable: disables invalidation, not query caching.
#[no_mangle]
pub extern "C" fn native_compat_changes_disable() { DISABLED.store(true, Ordering::Relaxed); }

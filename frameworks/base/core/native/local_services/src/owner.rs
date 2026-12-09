// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original LocalServices static registry and synchronized add/get operations.
//! A key names an original built-in Android LocalService interface, not a Java Class mechanism.
//! Services retain their own authority; this owner holds only references, never service state.

#[cfg(not(native_framework_libcore))]
extern crate self as native_local_services;

#[cfg(native_framework_libcore)]
use crate::native_device_policy_cache;

mod abi;
use abi::Release;
#[cfg(not(native_framework_libcore))]
use abi::View;
use std::{
    any::Any,
    ffi::c_void,
    ptr,
    sync::{Arc, Mutex},
};

struct Service {
    name: Vec<u8>,
    context: *mut c_void,
    table: *const c_void,
    // Only the original DPMI service has this same-platform projection. No policy state lives
    // in LocalServices; the one DPMS cache Arc is retained with the original service Record.
    device_policy_cache: Option<Arc<dyn native_device_policy_cache::DevicePolicyCacheReader>>,
    // Same-platform providers retain their actual allocation in this same registry Record.
    // This last field outlives the table/context and other projections during final release.
    ownership: ServiceOwnership,
}
enum ServiceOwnership {
    Foreign(Release),
    Platform { _root: Arc<dyn Send + Sync> },
    Typed(Arc<dyn Any + Send + Sync>),
}
// addService requires the providing image to keep this reference and its C table thread-safe
// and alive. Only that image interprets/releases its context. APP-facing references keep the
// stable C contract; the DPMI cache projection below is confined to same-platform Framework/SS.
unsafe impl Send for Service {}
unsafe impl Sync for Service {}
impl Drop for Service {
    fn drop(&mut self) {
        if let ServiceOwnership::Foreign(release) = self.ownership {
            unsafe { release(self.context) };
        }
    }
}

// AOSP retains every registration for the process lifetime. There is no production removal,
// replacement, owner-specific registry, Binder lookup, lifecycle dispatch or extra thread here.
static SERVICES: Mutex<Vec<Arc<Service>>> = Mutex::new(Vec::new());

fn service_record(name: &[u8]) -> Option<Arc<Service>> {
    let services = SERVICES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    services.iter().find(|entry| entry.name == name).cloned()
}

/// Original IllegalStateException raised by duplicate LocalServices registration.
#[derive(Debug, Eq, PartialEq)]
pub struct DuplicateService;

impl std::fmt::Display for DuplicateService {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Overriding service registration")
    }
}
impl std::error::Error for DuplicateService {}

/// Registers the original opaque service in this process's shared map.
///
/// # Safety
/// Context, table and release are paired and thread-safe through final release.
pub unsafe fn add_service(name: &str, context: *mut c_void, table: *const c_void,
    release: Release) -> Result<(), DuplicateService> {
    match add_service_record(name.as_bytes().to_vec(), context, table, release, None) {
        0 => Ok(()),
        _ => Err(DuplicateService),
    }
}

/// An independent lease of the actual registered LocalService.
pub struct LocalService(Arc<Service>);

impl LocalService {
    /// Acquires the original local service. Typed publication has no opaque table.
    pub fn get(name: &str) -> Option<Self> {
        service_record(name.as_bytes())
            .filter(|entry| !matches!(entry.ownership, ServiceOwnership::Typed(_)))
            .map(Self)
    }

    /// Borrows the provider's context through the current lease.
    pub fn context(&self) -> *mut c_void { self.0.context }

    /// Borrows the original service's method table.
    ///
    /// # Safety
    /// T must match the table registered under the original key.
    pub unsafe fn table<T>(&self) -> &T { &*self.0.table.cast::<T>() }
}

/// Retains a platform Rust owner in the original LocalServices registry. The result
/// uses the same duplicate-registration status as the existing addService entry.
pub fn add_typed_service(name: &str, owner: Arc<dyn Any + Send + Sync>) -> i32 {
    insert_service_record(name.as_bytes().to_vec(), ptr::null_mut(), ptr::null(),
        ServiceOwnership::Typed(owner), None)
}

/// Acquires the owner under its original key for a same-platform Rust caller.
pub fn get_typed_service(name: &str) -> Option<Arc<dyn Any + Send + Sync>> {
    service_record(name.as_bytes()).map(|service| match &service.ownership {
        ServiceOwnership::Typed(owner) => Arc::clone(owner),
        _ => panic!("LocalServices provider {name} has no typed owner"),
    })
}

/// Returns 1 for the original duplicate-registration IllegalStateException, otherwise 0.
/// # Safety
/// Name is borrowed UTF-8. Context/table are thread-safe and valid until release, which consumes
/// context exactly once even on rejection. Release must not unwind; the provider image remains
/// loaded for the lifetime of this registration and any acquired reference.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_local_services_add(
    name: *const u8,
    length: usize,
    context: *mut c_void,
    table: *const c_void,
    release: Release,
) -> i32 {
    let name = std::slice::from_raw_parts(name, length).to_vec();
    add_service_record(name, context, table, release, None)
}

fn add_service_record(name: Vec<u8>, context: *mut c_void, table: *const c_void,
    release: Release,
    device_policy_cache: Option<Arc<dyn native_device_policy_cache::DevicePolicyCacheReader>>)
    -> i32 {
    insert_service_record(name, context, table, ServiceOwnership::Foreign(release),
        device_policy_cache)
}

fn insert_service_record(name: Vec<u8>, context: *mut c_void, table: *const c_void,
    ownership: ServiceOwnership,
    device_policy_cache: Option<Arc<dyn native_device_policy_cache::DevicePolicyCacheReader>>)
    -> i32 {
    let service = Arc::new(Service {
        name,
        context,
        table,
        device_policy_cache,
        ownership,
    });
    let inserted = {
        let mut services = SERVICES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if services.iter().any(|entry| entry.name == service.name) {
            false
        } else {
            services.push(Arc::clone(&service));
            true
        }
    };
    // In particular, rejected provider references are released outside the original map lock.
    drop(service);
    if inserted {
        0
    } else {
        1
    }
}

/// Original addService for a same-platform provider. The existing registry and acquired
/// LocalService leases retain this exact allocation; duplicate rejection drops it outside
/// the original registry monitor. No provider C release trampoline is required.
///
/// # Safety
/// Table must be a resident, thread-safe static method table whose context parameter expects
/// a borrowed pointer to this exact T allocation. Provider code remains loaded for every
/// registration/reader lease. Only the providing owner interprets the context and table.
pub unsafe fn add_service_owned<T: Send + Sync + 'static>(name: &str, root: Arc<T>,
    table: *const c_void) -> i32 {
    let context = Arc::as_ptr(&root).cast_mut().cast();
    let ownership = ServiceOwnership::Platform { _root: root };
    insert_service_record(name.as_bytes().to_vec(), context, table, ownership, None)
}

/// Original DPMI publication with its own getDevicePolicyCache projection, in the same Record.
/// No new C table, registration map or DPMS authority is introduced.
///
/// # Safety
/// Context/table/release obey the existing addService contract; cache is the published DPMS
/// instance's actual cache and both providing Framework/system_server images remain loaded.
pub unsafe fn add_device_policy_manager_internal(context: *mut c_void,
    table: *const c_void, release: Release,
    cache: Arc<dyn native_device_policy_cache::DevicePolicyCacheReader>) -> i32 {
    add_service_record(b"android.app.admin.DevicePolicyManagerInternal".to_vec(),
        context, table, release, Some(cache))
}

/// An existing DPMI without its real cache projection is not an absent service/default cache.
#[derive(Debug)]
pub struct DevicePolicyCacheProjectionError;
impl std::fmt::Display for DevicePolicyCacheProjectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DevicePolicyManagerInternal has no DevicePolicyCache projection")
    }
}
impl std::error::Error for DevicePolicyCacheProjectionError {}

/// Retains both the original LocalServices Record and its same DPMS-owned cache instance.
pub struct DevicePolicyCacheLease {
    _service: Arc<Service>,
    cache: Arc<dyn native_device_policy_cache::DevicePolicyCacheReader>,
}
impl std::ops::Deref for DevicePolicyCacheLease {
    type Target = dyn native_device_policy_cache::DevicePolicyCacheReader;
    fn deref(&self) -> &Self::Target { &*self.cache }
}

/// DevicePolicyCache.getInstance's original nullable DPMI lookup. Only actual service absence
/// returns None, allowing its original EmptyDevicePolicyCache zero/zero/false getters.
pub fn device_policy_cache()
    -> Result<Option<DevicePolicyCacheLease>, DevicePolicyCacheProjectionError> {
    let service = service_record(b"android.app.admin.DevicePolicyManagerInternal");
    match service {
        None => Ok(None),
        Some(service) => {
            let cache = service.device_policy_cache.as_ref().cloned()
                .ok_or(DevicePolicyCacheProjectionError)?;
            Ok(Some(DevicePolicyCacheLease { _service: service, cache }))
        }
    }
}

/// # Safety
/// Name is a borrowed UTF-8 key. A non-null returned lease owns one reference and is released
/// exactly once with native_local_services_release; context/table are borrowed until then.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_local_services_get(name: *const u8, length: usize) -> View {
    let name = std::slice::from_raw_parts(name, length);
    let service = service_record(name).filter(|entry|
        !matches!(entry.ownership, ServiceOwnership::Typed(_)));
    match service {
        Some(service) => View {
            context: service.context,
            table: service.table,
            lease: Arc::into_raw(service).cast(),
        },
        None => View {
            lease: ptr::null(),
            context: ptr::null_mut(),
            table: ptr::null(),
        },
    }
}

/// # Safety
/// Consumes one reference returned by get, never the registry's process-lifetime reference.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_local_services_release(lease: *const c_void) {
    Arc::decrement_strong_count(lease.cast::<Service>());
}

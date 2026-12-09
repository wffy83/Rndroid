// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original selected ConnectivityFrameworkInitializer DNS wrapper factory.
use super::DnsResolverServiceManager;
use native_context_sdk_abi::{Complete, Reference, ReferenceResult, ServiceFactory, ServiceFactoryArgs, StatusRef, Text};
use std::{ffi::c_void, sync::Arc};
extern "C" {
    fn native_system_service_registry_register_context_aware_service(name: Text,
        with_binder: bool, factory: ServiceFactory, result: Complete, out: *mut c_void);
}
// API: M:android.net.ConnectivityFrameworkInitializer#registerServiceWrappers()
unsafe extern "C" fn retain(raw: *const c_void) { Arc::increment_strong_count(raw.cast::<DnsResolverServiceManager>()); }
// API: M:android.net.ConnectivityFrameworkInitializer#registerServiceWrappers()
unsafe extern "C" fn release(raw: *const c_void) { drop(Arc::from_raw(raw.cast::<DnsResolverServiceManager>())); }
// API: M:android.net.ConnectivityFrameworkInitializer#registerServiceWrappers()
unsafe extern "C" fn create(_context: *const ServiceFactoryArgs,
    service: *mut binder::unstable_api::AIBinder, result: ReferenceResult, out: *mut c_void) {
    extern "C" { fn AIBinder_incStrong(service: *mut binder::unstable_api::AIBinder); }
    AIBinder_incStrong(service);
    let service = binder::unstable_api::new_spibinder(service).expect("registry getServiceOrThrow resolver");
    let object = unsafe { Reference::from_raw_parts(
        Arc::into_raw(Arc::new(DnsResolverServiceManager::new(service))).cast(), retain, release,
    ) };
    result(out, &object, StatusRef::OK, std::ptr::null_mut());
}
/// Original module's registration sub-step; this Rust call stays inside framework-connectivity.
/// # Safety
/// Caller is the original FrameworkInitializer during SystemServiceRegistry initialization.
pub unsafe fn register(result: Complete, out: *mut c_void) {
    native_system_service_registry_register_context_aware_service(Text::required(super::DNS_RESOLVER_SERVICE),
        true, ServiceFactory { create: Some(create) }, result, out);
}

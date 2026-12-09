// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ConnectivityFrameworkInitializer's currently selected wrapper registrations.
use native_context_sdk_abi::{Complete, Reference, ReferenceResult, ServiceFactory, ServiceFactoryArgs, StatusRef, Text};
use std::ffi::c_void;
extern "C" {
    fn native_system_service_registry_register_context_aware_service(name: Text,
        with_binder: bool, factory: ServiceFactory, result: Complete, out: *mut c_void);
}
// API: M:android.net.ConnectivityFrameworkInitializer#registerServiceWrappers()
unsafe extern "C" fn create(args: *const ServiceFactoryArgs,
    service: *mut binder::unstable_api::AIBinder, result: ReferenceResult, out: *mut c_void) {
    // The original constructor's Context operations and sInstance assignment remain in this
    // APEX owner. No NativeApplicationContext/Rust object layout is passed across this boundary.
    let object = unsafe { Reference::from_raw_parts(
        super::native_connectivity_manager_new((*args).connectivity, service),
        super::native_connectivity_manager_retain, super::native_connectivity_manager_release,
    ) };
    result(out, &object, StatusRef::OK, std::ptr::null_mut());
}
/// Original module-library initializer entry, not either hidden SystemService constructor.
/// # Safety
/// The synchronous result sink remains live; only SystemServiceRegistry initialization may
/// register a wrapper. Deferred Diagnostics/TestNetwork are not falsely registered as empty.
// API: M:android.net.ConnectivityFrameworkInitializer#registerServiceWrappers()
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_framework_register_service_wrappers(
    result: Complete, out: *mut c_void) {
    // API: M:android.net.ConnectivityFrameworkInitializer#registerServiceWrappers()
    unsafe extern "C" fn receive(out: *mut c_void, status: StatusRef, failure: *mut c_void) {
        *out.cast::<Option<Result<(), native_handler_runtime::CallbackFailure>>>() = Some(
            if !failure.is_null() { Err(native_handler_runtime::CallbackFailure::from_owned_handle(failure)) }
            else { status.copy_result().map_err(native_binder_failure_sdk::status_to_callback_failure) });
    }
    let mut registered: Option<Result<(), native_handler_runtime::CallbackFailure>> = None;
    native_system_service_registry_register_context_aware_service(Text::required("connectivity"),
        true, ServiceFactory { create: Some(create) }, receive,
        (&mut registered as *mut Option<Result<(), native_handler_runtime::CallbackFailure>>).cast());
    match registered.expect("Context-aware ConnectivityManager registration") {
        Err(error) => result(out, StatusRef::OK, error.into_owned_handle()),
        Ok(()) => crate::native_dns_resolver_service_manager::register_service_wrapper(result, out),
    }
}

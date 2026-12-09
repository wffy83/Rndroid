// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless C client of SystemServiceRegistry's shared static fetchers.
use binder::{
    unstable_api::{new_spibinder, AIBinder, AsNative},
    SpIBinder,
};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
type Factory = fn() -> Result<Option<SpIBinder>, CallbackFailure>;
extern "C" {
    fn native_system_service_registry_netd(
        context: *mut c_void,
        create: unsafe extern "C" fn(*mut c_void, *mut *mut AIBinder) -> *mut c_void,
        output: *mut *mut AIBinder,
    ) -> *mut c_void;
}
unsafe extern "C" fn create(context: *mut c_void, output: *mut *mut AIBinder) -> *mut c_void {
    *output = std::ptr::null_mut();
    match (*context.cast::<Factory>())() {
        Ok(Some(mut service)) => {
            extern "C" {
                fn AIBinder_incStrong(binder: *mut AIBinder);
            }
            let raw = service.as_native_mut();
            AIBinder_incStrong(raw);
            *output = raw;
            std::ptr::null_mut()
        }
        Ok(None) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}
/// Original static fetch: retries absence, retaining one successful Binder process-wide.
/// The supplied function is the registry's original lookup/catch, not a consumer fallback.
pub fn netd(mut factory: Factory) -> Result<Option<SpIBinder>, CallbackFailure> {
    let mut service = std::ptr::null_mut();
    let error = unsafe {
        native_system_service_registry_netd(
            (&mut factory as *mut Factory).cast(),
            create,
            &mut service,
        )
    };
    if error.is_null() {
        Ok(unsafe { new_spibinder(service) })
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}

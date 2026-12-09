// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SliceManager methods over the actual Context-selected instance.
use super::super::system_service_registry::NativeContextSliceManager;
use native_bundle_object_client::{ParcelableList, ParcelableReference};
use native_handler_runtime::CallbackFailure;
use crate::native_slice_manager::SpecArray;
use native_throwable_sdk::null_pointer_failure;
use crate::native_uri::Uri;
use native_uri_abi::UriReference;
use std::{ffi::c_void, ptr, sync::Arc};

unsafe fn manager<'a>(value: *const c_void) -> Result<&'a NativeContextSliceManager, CallbackFailure> {
    value.cast::<NativeContextSliceManager>().as_ref().ok_or_else(null_pointer_failure)
}

unsafe fn uri(value: *const UriReference) -> Result<Arc<Uri>, CallbackFailure> {
    value.as_ref().map(|value| crate::native_uri::retain_reference(value)).ok_or_else(null_pointer_failure)
}

unsafe fn specs(value: *const c_void) -> Result<SpecArray, CallbackFailure> {
    if value.is_null() { return Err(null_pointer_failure()); }
    SpecArray::from_list(&ParcelableList::from_borrowed(value))
}

fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original pin on the real manager's Binder token and package.
/// # Safety
/// Manager, Uri and Parcelable list are synchronous loans from their issuers.
// API: M:android.app.slice.SliceManager#pinSlice(android.net.Uri,java.util.Set<android.app.slice.SliceSpec>)
#[no_mangle]
pub unsafe extern "C" fn native_slice_manager_sdk_pin(value: *const c_void, address: *const UriReference,
    supported: *const c_void) -> *mut c_void {
    complete((|| {
        let manager = manager(value)?;
        manager.manager().pin_slice(&manager.caller_package(), uri(address)?, &specs(supported)?)
    })())
}

/// Unpins using the same manager token.
/// # Safety
/// Manager and Uri are synchronous loans from their issuers.
// API: M:android.app.slice.SliceManager#unpinSlice(android.net.Uri)
#[no_mangle]
pub unsafe extern "C" fn native_slice_manager_sdk_unpin(value: *const c_void,
    address: *const UriReference) -> *mut c_void {
    complete((|| {
        let manager = manager(value)?;
        manager.manager().unpin_slice(&manager.caller_package(), uri(address)?)
    })())
}

/// Retrieves the service's negotiated specs and retains the same spec references.
/// # Safety
/// Issuer references must remain live. The receiver must retain what it needs before return.
// API: M:android.app.slice.SliceManager#getPinnedSpecs(android.net.Uri)
#[no_mangle]
pub unsafe extern "C" fn native_slice_manager_sdk_pinned_specs(value: *const c_void,
    address: *const UriReference, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const c_void)) -> *mut c_void {
    complete((|| {
        let manager = manager(value)?;
        let specs = manager.manager().pinned_specs(&manager.caller_package(), uri(address)?)?.to_list()?;
        receive(output, specs.as_raw());
        Ok(())
    })())
}

/// Returns the original service's pinned Uri array with a loan of each original Uri.
/// # Safety
/// Manager and receiver state must remain live through return. The receiver must retain
/// each Uri it uses after the callback.
// API: M:android.app.slice.SliceManager#getPinnedSlices()
#[no_mangle]
pub unsafe extern "C" fn native_slice_manager_sdk_pinned_slices(value: *const c_void,
    output: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const *const UriReference, usize))
    -> *mut c_void {
    complete((|| {
        let manager = manager(value)?;
        let slices = manager.manager().pinned_slices(&manager.caller_package())?;
        let leases: Vec<_> = slices.0.into_iter().map(|uri| uri.map(crate::native_uri::sdk_reference)).collect();
        let borrowed: Vec<_> = leases.iter().map(|uri| uri.as_ref().map_or(ptr::null(), |uri| uri)).collect();
        receive(output, borrowed.as_ptr(), borrowed.len());
        Ok(())
    })())
}

/// Original bindSlice on the issuing Context's resolver, returning its typed platform result.
/// # Safety
/// References are original issuer loans. A successful call writes one nullable owned output.
// API: M:android.app.slice.SliceManager#bindSlice(android.net.Uri,java.util.Set<android.app.slice.SliceSpec>)
#[no_mangle]
pub unsafe extern "C" fn native_slice_manager_sdk_bind(value: *const c_void, address: *const UriReference,
    supported: *const c_void, output: *mut ParcelableReference) -> *mut c_void {
    complete((|| {
        let manager = manager(value)?;
        let address = uri(address)?;
        let resolver = manager.context().content_resolver().map_err(|error|
            CallbackFailure::new(std::io::Error::other(error)))?;
        let slice = manager.manager().bind_slice(&resolver, address, &specs(supported)?)?;
        output.write(slice.map_or(ParcelableReference {
            object: ptr::null(), operations: ptr::null(),
        }, |slice| slice.into_parcelable().into_owned()));
        Ok(())
    })())
}

/// Original checkSlicePermission using the caller PID and UID supplied by the API.
/// # Safety
/// Manager and Uri are synchronous loans; the result slot must be writable.
// API: M:android.app.slice.SliceManager#checkSlicePermission(android.net.Uri,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_slice_manager_sdk_check_permission(value: *const c_void,
    address: *const UriReference, pid: i32, uid: i32, output: *mut i32) -> *mut c_void {
    complete((|| {
        let manager = manager(value)?;
        output.write(manager.manager().check_slice_permission(&manager.caller_package(),
            Some(uri(address)?), pid, uid, None)?);
        Ok(())
    })())
}

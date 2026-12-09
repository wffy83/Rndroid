// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Context.bindService through the SAME constructor-issued virtual Context.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// # Safety
/// Inputs borrow the same original Context, Intent and declared connection.
// API: M:android.content.Context#bindService(android.content.Intent,android.content.ServiceConnection,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_context_sdk_bind_service(context: *const crate::native_view::object_abi::ConstructorContext,
    intent: *const Reference, connection: *const native_context_sdk::ServiceConnection,
    flags: i32, output: *mut bool) -> *mut c_void {
    let result = (|| {
        let active = crate::native_view::constructor_context::arguments(context.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let result = active.context.bind_service(intent.as_ref(), connection.as_ref(), flags)?;
        output.write(result); Ok::<_, CallbackFailure>(())
    })(); result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original connection/Context through local forget and Binder return.
// API: M:android.content.Context#unbindService(android.content.ServiceConnection)
#[no_mangle]
pub unsafe extern "C" fn native_view_context_sdk_unbind_service(context: *const crate::native_view::object_abi::ConstructorContext,
    connection: *const native_context_sdk::ServiceConnection) -> *mut c_void {
    let result = (|| {
        let active = crate::native_view::constructor_context::arguments(context.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        active.context.unbind_service(connection.as_ref())
    })(); result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

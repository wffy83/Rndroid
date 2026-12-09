// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual Android object APIs in their one resident Framework owner.
use super::*;

fn completion(result: Result<(), CallbackFailure>) -> *mut c_void {
    match result { Ok(()) => std::ptr::null_mut(), Err(original) => original.into_owned_handle() }
}
/// Original concrete controller's Binder superclass construction.
/// # Safety
/// All pointers are synchronous same-version typed loans; output is writable.
// API: C:android.os.Binder#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_display_change_controller_sdk_new(callbacks: *const ControllerCallbacks,
    source: *const SourceBinding, output: *mut Reference) -> *mut c_void {
    completion((|| {
        let callbacks = callbacks.as_ref().ok_or_else(|| boundary("DisplayChange callbacks are absent"))?;
        let source = source.as_ref().ok_or_else(|| boundary("DisplayChange source is absent"))?;
        if output.is_null() { return Err(boundary("DisplayChange result is absent")); }
        // This output slot is uninitialized: write must not drop old bytes.
        std::ptr::write(output, ControllerObject::new(callbacks, source)?.as_reference());
        Ok(())
    })())
}
/// Original callback's synchronous continuation with the same nullable transaction.
/// # Safety
/// References remain live synchronous loans from their exact issuing owners.
// API: M:android.view.IDisplayChangeWindowCallback#continueDisplayChange(android.window.WindowContainerTransaction)
#[no_mangle]
pub unsafe extern "C" fn native_display_change_callback_sdk_continue(object: *const Reference,
    transaction: *const Reference, remote_exception: *mut bool) -> *mut c_void {
    if remote_exception.is_null() { return boundary("DisplayChange checked fact output is absent").into_owned_handle(); }
    remote_exception.write(false);
    completion((|| {
        let object = object.as_ref().ok_or_else(|| boundary("DisplayChange callback receiver is absent"))?;
        let callback = Callback::from_borrowed_reference(object)?;
        let transaction = transaction.as_ref()
            .map(|value| WindowContainerTransaction::from_borrowed_reference(value)).transpose()?;
        callback.continue_display_change(transaction).map_err(|failure| {
            remote_exception.write(failure.remote_exception);
            failure.original
        })
    })())
}
/// Original actual constructor at Shell onDisplayChange, before listener traversal.
/// # Safety
/// output is one writable uninitialized Reference slot.
// API: C:android.window.WindowContainerTransaction#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_window_container_transaction_sdk_new(output: *mut Reference) -> *mut c_void {
    if output.is_null() { return boundary("WindowContainerTransaction constructor output is absent").into_owned_handle(); }
    output.write(WindowContainerTransaction::new().as_reference());
    std::ptr::null_mut()
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ViewRootImpl.java
// Copyright (C) 2006 The Android Open Source Project

//! Actual ViewRootImpl.getSurfaceControl API, never a copied or validity-filtered node.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// # Safety
/// Same owner-issued Root API object/source and writable uninitialized output.
// API: M:android.view.ViewRootImpl#getSurfaceControl()
#[no_mangle]
pub unsafe extern "C" fn native_view_root_impl_sdk_surface_control(input:*const Reference,
    output:*mut Reference)->*mut c_void{
    let result=(||{
        let root=crate::native_view_root_impl::ViewRootReference::from_api_reference(
            input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(root.surface_control().as_reference());Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
const _: native_surface_control_sdk::SurfaceControlGetter = native_view_root_impl_sdk_surface_control;

/// # Safety
/// The caller lends the original Root reference and its source until enqueue completes.
// API: M:android.view.ViewRootImpl#touchModeChanged(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_root_impl_sdk_touch_mode_changed(input: *const Reference,
    in_touch_mode: bool) -> *mut c_void {
    let result = (|| {
        let input = input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root = crate::native_view_root_impl::ViewRootReference::from_api_reference(input)?;
        root.notify_touch_mode_changed(in_touch_mode)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Actual Root/Transaction API references on UI and writable boolean output.
// API: M:android.view.AttachedSurfaceControl#applyTransactionOnDraw(android.view.SurfaceControl.Transaction)
#[no_mangle]
pub unsafe extern "C" fn native_attached_surface_control_sdk_apply_transaction_on_draw(
    input:*const Reference,transaction:*const Reference,applied:*mut bool)->*mut c_void{
    let result=(||{
        let root=crate::native_view_root_impl::ViewRootReference::from_api_reference(
            input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let transaction=crate::native_surface_control_client::sdk_transaction::TransactionObject::from_borrowed_reference(
            transaction.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        applied.write(root.apply_transaction_on_draw(&transaction)?);Ok::<_,CallbackFailure>(())
    })();
    result
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

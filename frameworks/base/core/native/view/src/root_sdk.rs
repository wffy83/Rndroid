// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Actual View.getViewRootImpl nullable API and its SAME Root member.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// # Safety
/// Original serialized View/source and writable uninitialized result.
// API: M:android.view.View#getViewRootImpl()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_view_root(input:*const Reference,present:*mut bool,
    output:*mut crate::native_view_root_impl::root_abi::Object)->*mut c_void{
    let result=(||{
        let view=crate::native_view::sdk::receiver(input)?;
        let root=view.view().get_view_root_impl()?;
        present.write(root.is_some());if let Some(root)=root{output.write(root.api_object());}
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Original UI receiver and writable same-Root API/member output.
// API: M:android.view.View#getRootSurfaceControl()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_root_surface_control(input:*const Reference,present:*mut bool,
    output:*mut crate::native_view_root_impl::root_abi::Object)->*mut c_void{
    let result=(||{
        let view=crate::native_view::sdk::receiver(input)?;
        // AttachInfo's original AttachedSurfaceControl is this same ViewRootImpl.
        let root=view.view().get_view_root_impl()?;
        present.write(root.is_some());if let Some(root)=root{output.write(root.api_object());}
        Ok::<_,CallbackFailure>(())
    })();
    result
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

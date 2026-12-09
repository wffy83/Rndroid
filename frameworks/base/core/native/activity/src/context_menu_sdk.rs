// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Activity registers its original creation callback on the supplied View.
use super::receiver;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr, sync::{Arc, PoisonError}};

// API: M:android.app.Activity#registerForContextMenu(android.view.View), M:android.app.Activity#unregisterForContextMenu(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_context_menu_registration(
    activity: &Reference, view: &Reference, register: bool,
) -> *mut c_void {
    let result = (|| {
        let activity = unsafe { receiver(activity)? };
        let listener: Option<Arc<crate::native_view::ContextMenuListener>> = if register {
            // The listener is an inward Activity backedge. Dispatch roots the actual component and image.
            let binding = activity.paired_callback()?.inward_binding();
            Some(Arc::new(move |menu, source, info| {
                binding.retain()?.create_registered_context_menu(menu, source, info)
            }))
        } else {
            None
        };
        let view = unsafe { crate::native_view::acquire_view_reference(view)? };
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        unsafe { view.view().set_context_menu_listener(listener) }
    })();
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.app.Activity#closeContextMenu()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_close_context_menu(activity: &Reference) -> *mut c_void {
    let result = (|| {
        let activity = unsafe { receiver(activity)? };
        let source = activity.0.window.lock().unwrap_or_else(PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let phone = unsafe { source.borrow_on_owner() };
        if phone.window().has_feature(6) {
            phone.close_context_menu()?;
        }
        Ok(())
    })();
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

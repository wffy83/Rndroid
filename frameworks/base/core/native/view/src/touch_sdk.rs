// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View input APIs; every call resolves the same concrete widget allocation.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// # Safety
/// Same original UI receiver/source and writable output through callback/failure RETURN.
// API: M:android.view.View#isPressed()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_is_pressed(input:*const Reference,out:*mut bool)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input, |read| {
        out.write(read.view().is_pressed());
        Ok(())
    })
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same original UI receiver/source and writable output through callback/failure RETURN.
// API: M:android.view.View#isLongClickable()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_is_long_clickable(input:*const Reference,out:*mut bool)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input, |read| {
        out.write(read.view().is_long_clickable());
        Ok(())
    })
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same original UI receiver/source and writable output through callback/failure RETURN.
// API: M:android.view.View#performLongClick()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_perform_long_click(input:*const Reference,out:*mut bool)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input,|read|{out.write(read.receiver.allocation()?.perform_long_click()?);Ok(())})
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same complete View/native superclass and UI owner through cancellation and release RETURN.
// API: M:android.view.View#cancelLongPress()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_cancel_long_press(input:*const Reference)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input,|read|read.receiver.allocation()?.cancel_long_press())
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same complete View/native superclass and UI owner through cancellation and release RETURN.
// API: M:android.view.View#cancelLongPress()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_cancel_long_press(input:*const Reference)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input,|read|read.receiver.allocation()?.cancel_long_press_super())
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same actual View/component on its UI owner through state/drawable callbacks.
// API: M:android.view.View#setPressed(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_pressed(input:*const Reference,pressed:bool)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input,|read|read.receiver.allocation()?.set_pressed(pressed))
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original View and exclusively writable result; ownership transfers only on success.
// API: M:android.view.View#getHandler()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_handler(input:*const Reference,out:*mut *const c_void)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input,|read|{
        out.write(read.view().handler()?.map_or(std::ptr::null(),|handler|handler.into_owned_native_handle()));Ok(())
    }).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original UI receiver and writable result through scrollbar/queue work.
// API: M:android.view.View#awakenScrollBars(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_awaken_scroll_bars_after(input:*const Reference,delay:i32,out:*mut bool)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input,|read|{out.write(read.view().awaken_scroll_bars_after(delay)?);Ok(())})
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

// API: M:android.view.View#sendAccessibilityEvent(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_send_accessibility_event(input: *const Reference, event: i32)
    -> *mut c_void {
    crate::native_view::object_owner::with_receiver_read(input, |read| {
        read.receiver.allocation()?.send_accessibility_event(event)
    }).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The caller retains the original View and optional Bundle for the full call on the View owner.
/// Output points to one writable bool.
// API: M:android.view.View#performAccessibilityAction(int,android.os.Bundle)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_perform_accessibility_action(input: *const Reference,
    action: i32, arguments: *const Reference, output: *mut bool,
) -> *mut c_void {
    crate::native_view::object_owner::with_receiver_read(input, |read| {
        let arguments = unsafe { arguments.as_ref() }.map(|reference| {
            crate::native_bundle_object::BundleReference::from_borrowed_reference(reference)
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
        }).transpose()?;
        let result = unsafe { read.rooted()?.perform_accessibility_action(action, arguments.as_ref())? };
        unsafe { output.write(result); }
        Ok(())
    }).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

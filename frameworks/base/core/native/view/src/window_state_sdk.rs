// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View queries used by the AndroidX ViewTree lifecycle caller.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// # Safety
/// Same live View allocation and writable scalar output.
// API: M:android.view.View#getId()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_get_id(input:*const Reference,out:*mut i32)->*mut c_void{
    let result=(||{let view=crate::native_view::sdk::receiver(input)?;
        out.write(view.allocation()?.get_id()?);Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same complete attached/detached View; no attached state is invented.
// API: M:android.view.View#hasWindowFocus()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_has_window_focus(input:*const Reference,out:*mut bool)->*mut c_void{
    let result=(||{let view=crate::native_view::sdk::receiver(input)?;
        out.write(view.allocation()?.has_window_focus()?);Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Live View reference and writable result storage on the View's owner thread.
// API: M:android.view.View#getStateDescription()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_get_state_description(
    input: *const Reference, present: *mut bool, output: *mut Reference,
) -> *mut c_void {
    let result = (|| {
        let receiver = unsafe { super::sdk::receiver(input)? };
        super::object_owner::check_ui_owner(receiver.view())?;
        let text = receiver.view().state_description();
        unsafe { present.write(text.is_some()) };
        if let Some(text) = text {
            unsafe { output.write(crate::native_spannable::sdk::reference(text)) };
        }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// Live View and nullable CharSequence references on the View's owner thread.
// API: M:android.view.View#setStateDescription(CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_state_description(
    input: *const Reference, description: *const Reference,
) -> *mut c_void {
    let result = (|| {
        let receiver = unsafe { super::sdk::receiver(input)? };
        super::object_owner::check_ui_owner(receiver.view())?;
        let value = unsafe { description.as_ref() }
            .map(|reference| unsafe { crate::native_spannable::sdk::acquire(reference) }).transpose()?;
        unsafe { receiver.allocation()?.set_state_description(value) }
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// Callback synchronously copies the original formatter's UTF-16 result.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_to_string(input:*const Reference,context:*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,*const u16,usize)->bool)->*mut c_void{
    let result=(||{let view=crate::native_view::sdk::receiver(input)?;
        let text=view.allocation()?.to_string_utf16()?;
        if !receive(context,text.as_ptr(),text.len()){
            return Err(native_throwable_sdk::out_of_memory_failure());
        }Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same original View and nullable mutable Rect API object, kept through RETURN.
// API: M:android.view.View#getLocalVisibleRect(android.graphics.Rect)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_get_local_visible_rect(input:*const Reference,rect:*const Reference,out:*mut bool)->*mut c_void{
    let result=(||{
        let view=crate::native_view::sdk::receiver(input)?;
        let rect=rect.as_ref().map(|value|crate::native_rect_sdk_owner::acquire(value)).transpose()?;
        let mut bounds = rect.as_ref().map(|rect| *rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        let result = view.view().local_visible_rect(bounds.as_mut());
        if let (Some(rect), Some(bounds)) = (rect, bounds) {
            *rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = bounds;
        }
        out.write(result?);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

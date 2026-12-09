// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SystemUI getInstance API on the same process-static Frame owner.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

unsafe fn monitor(value: *const Reference) -> Result<Arc<super::InteractionJankMonitor>, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    let pointer = value.as_ptr().cast::<super::InteractionJankMonitor>();
    Arc::increment_strong_count(pointer);
    Ok(Arc::from_raw(pointer))
}

/// Same constructor-issued monitor, original cancel request before tracker lookup.
/// # Safety
/// Canonical monitor and writable scalar output remain live through the original call.
// API: M:com.android.internal.jank.InteractionJankMonitor#cancel(int)
#[no_mangle]
pub unsafe extern "C" fn native_interaction_jank_monitor_sdk_cancel(value:*const Reference,cuj:i32,out:*mut bool)->*mut c_void{
    let result=(||{
        out.write(monitor(value)?.cancel(cuj)?);
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

// API: M:com.android.internal.jank.InteractionJankMonitor#begin(android.view.View,int)
#[no_mangle]
pub unsafe extern "C" fn native_interaction_jank_monitor_sdk_begin_view(value: *const Reference,
    view: *const Reference, cuj: i32, out: *mut bool) -> *mut c_void {
    let result = (|| {
        let monitor = monitor(value)?;
        let view = view.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view = crate::native_view::ViewReference::acquire_from_reference(view)?
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        out.write(monitor.begin_view(view, cuj)?);
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:com.android.internal.jank.InteractionJankMonitor#end(int)
#[no_mangle]
pub unsafe extern "C" fn native_interaction_jank_monitor_sdk_end(value: *const Reference,
    cuj: i32, out: *mut bool) -> *mut c_void {
    let result = (|| {
        out.write(monitor(value)?.end(cuj)?);
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:com.android.internal.jank.InteractionJankMonitor#getInstance()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<super::InteractionJankMonitor>());
}
// API: M:com.android.internal.jank.InteractionJankMonitor#getInstance()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<super::InteractionJankMonitor>()));
}
/// Original getter, including its actual first worker, display-listener and
/// currentApplication/permission/configuration constructor prefix.
/// # Safety
/// output has writable Reference storage and is initialized only on success.
// API: M:com.android.internal.jank.InteractionJankMonitor#getInstance()
#[no_mangle]
pub unsafe extern "C" fn native_interaction_jank_monitor_sdk_get_instance(output: *mut Reference)
    -> *mut c_void {
    match super::get_instance() {
        Ok(value) => { output.write(unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain, release, REFERENCE_CLASS.identity()) }); std::ptr::null_mut() }
        Err(failure) => CallbackFailure::into_owned_handle(failure),
    }
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

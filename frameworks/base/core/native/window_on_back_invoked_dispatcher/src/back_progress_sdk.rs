// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Thin API over the existing Frame BackProgressAnimator/SpringAnimation owner.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
// API: C:android.window.BackProgressAnimator#<init>()
unsafe extern "C" fn retain(data:*const c_void){Arc::<crate::native_window_on_back_invoked_dispatcher::BackProgressAnimator>::increment_strong_count(data.cast());}
// API: C:android.window.BackProgressAnimator#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::<crate::native_window_on_back_invoked_dispatcher::BackProgressAnimator>::from_raw(data.cast()));}
/// # Safety
/// Writable owned API result. This is a new instance of the SAME Frame class,
/// not the dispatcher class's separate original static animator instance.
// API: C:android.window.BackProgressAnimator#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_back_progress_animator_sdk_new(out:*mut Reference)->*mut c_void{
    match crate::native_window_on_back_invoked_dispatcher::BackProgressAnimator::new(){
        Ok(value)=>{out.write(unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(),retain,release, REFERENCE_CLASS.identity()) });std::ptr::null_mut()},
        Err(error)=>error.into_owned_handle(),
    }
}
/// # Safety
/// Original operation runs on its original Looper; input is this ctor's object.
// API: M:android.window.BackProgressAnimator#reset()
#[no_mangle]
pub unsafe extern "C" fn native_back_progress_animator_sdk_reset(value:*const Reference)->*mut c_void{
    let result=(||{
        let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !value.has_class(REFERENCE_CLASS.identity()){
            return Err(native_throwable_sdk::class_cast_message(None));}
        (*value.as_ptr().cast::<crate::native_window_on_back_invoked_dispatcher::BackProgressAnimator>()).reset()
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

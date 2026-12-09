// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/transition/Transition.java
// Copyright (C) 2013 The Android Open Source Project

//! Public TransitionInflater resource results and original Transition ownership.
use crate::native_view::{constructor_context, object_abi::ConstructorContext};
use native_application_abi::{DeclaredReferenceClass, Reference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr, sync::Arc};

static TRANSITION: DeclaredReferenceClass = DeclaredReferenceClass::new();

// API: M:android.transition.TransitionInflater#inflateTransition(int), M:android.widget.PopupWindow#getEnterTransition(), M:android.widget.PopupWindow#getExitTransition()
unsafe extern "C" fn retain(value: *const c_void) {
    unsafe { Arc::increment_strong_count(value.cast::<super::Transition>()) };
}

// API: M:android.transition.TransitionInflater#inflateTransition(int), M:android.widget.PopupWindow#getEnterTransition(), M:android.widget.PopupWindow#getExitTransition()
unsafe extern "C" fn release(value: *const c_void) {
    drop(unsafe { Arc::from_raw(value.cast::<super::Transition>()) });
}

pub(crate) fn reference(transition: Arc<super::Transition>) -> Reference {
    unsafe {
        Reference::from_class_parts(
            Arc::into_raw(transition).cast(),
            retain,
            release,
            TRANSITION.identity(),
        )
    }
}

pub(crate) unsafe fn acquire(value: &Reference) -> Result<Arc<super::Transition>, CallbackFailure> {
    if !value.has_class(TRANSITION.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    let raw = value.as_ptr().cast::<super::Transition>();
    unsafe { Arc::increment_strong_count(raw) };
    Ok(unsafe { Arc::from_raw(raw) })
}

/// # Safety
/// The Context is the original owner's synchronous constructor loan and both result slots are writable.
// API: M:android.transition.TransitionInflater#inflateTransition(int)
#[no_mangle]
pub unsafe extern "C" fn native_transition_sdk_inflate(
    context: &ConstructorContext,
    resource: u32,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    let result = (|| {
        let context = unsafe { constructor_context::arguments(context)? };
        let transition = unsafe { super::inflate_transition(context.context.as_ref(), resource)? };
        unsafe {
            present.write(transition.is_some());
            if let Some(transition) = transition {
                output.write(reference(transition));
            }
        }
        Ok::<(), CallbackFailure>(())
    })();
    result
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

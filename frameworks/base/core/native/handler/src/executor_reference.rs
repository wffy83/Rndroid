// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SDK transport for the existing ActivityThread.mExecutor allocation.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::{CallbackFailure, HandlerExecutor};
use native_utf16::EncodeUtf16 as _;
use std::{ffi::c_void, sync::Arc};

/// Issues a lease for the SDK's transparent ContextMainExecutor.
pub(super) fn sdk_reference(executor: Arc<HandlerExecutor>) -> SharedReference {
    // The Arc permits both retain and the last release on any thread.
    let reference = unsafe {
        Reference::from_class_parts(Arc::into_raw(executor).cast(), retain, release,
            REFERENCE_CLASS.identity())
    };
    unsafe { SharedReference::from_owned(reference) }
}

pub(super) fn acquire(value: &SharedReference) -> Result<Arc<HandlerExecutor>, CallbackFailure> {
    let value = value.as_reference();
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(Some(
            &"Object cannot be cast to android.os.HandlerExecutor".to_utf16_vec())));
    }
    let executor = value.as_ptr().cast::<HandlerExecutor>();
    // The class certifies the allocation and the lease covers the increment.
    unsafe {
        Arc::increment_strong_count(executor);
        Ok(Arc::from_raw(executor))
    }
}
// API: M:android.content.Context#getMainExecutor()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<HandlerExecutor>());}
// API: M:android.content.Context#getMainExecutor()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<HandlerExecutor>()));}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

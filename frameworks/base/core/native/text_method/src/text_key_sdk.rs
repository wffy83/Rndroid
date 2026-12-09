// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API references of the original eight-slot TextKeyListener singleton family.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::TextKeyListener;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
// API: M:android.text.method.TextKeyListener#getInstance()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<TextKeyListener>());}
// API: M:android.text.method.TextKeyListener#getInstance()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<TextKeyListener>()));}
/// # Safety
/// Writable output receives the SAME original static default instance.
// API: M:android.text.method.TextKeyListener#getInstance()
#[no_mangle]
pub unsafe extern "C" fn native_text_key_listener_default(out:*mut Reference)->*mut c_void{
    out.write(unsafe { Reference::from_class_parts(Arc::into_raw(TextKeyListener::default_instance()).cast(),retain,release, REFERENCE_CLASS.identity()) });std::ptr::null_mut()
}
/// # Safety
/// Same original TextKeyListener API loan remains retained until RETURN.
// API: M:android.text.method.TextKeyListener#release()
#[no_mangle]
pub unsafe extern "C" fn native_text_key_listener_release(value:*const Reference)->*mut c_void{
    let result=(||{
        let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !value.has_class(REFERENCE_CLASS.identity()){
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"same original TextKeyListener reference required".to_utf16_vec())));
        }
        (*value.as_ptr().cast::<TextKeyListener>()).release()
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

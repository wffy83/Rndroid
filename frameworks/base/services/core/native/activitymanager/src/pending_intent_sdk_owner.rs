// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android PendingIntent API projection over the existing Framework client.
//! Sender authority, Binder identity and death/cancel state remain untouched.
use native_application_abi::{Context,Reference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};

// API: M:android.app.PendingIntent#getActivity(android.content.Context,int,android.content.Intent,int)
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<super::NativePendingIntent>());}
// API: M:android.app.PendingIntent#getActivity(android.content.Context,int,android.content.Intent,int)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<super::NativePendingIntent>()));}
/// Retains the same original PendingIntent state from its constructor lease.
pub fn retain_reference(value: &Reference) -> Result<super::NativePendingIntent, CallbackFailure> {
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(native_throwable_sdk::illegal_argument_message(None));
    }
    Ok(unsafe { (*value.as_ptr().cast::<super::NativePendingIntent>()).clone() })
}
/// Transfers a PendingIntent through the original Framework SDK issuer.
pub fn issue_reference(value: super::NativePendingIntent) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(value)).cast(), retain, release, REFERENCE_CLASS.identity()) }
}

/// Original PendingIntent writeToParcel for the Quickstep IPC path.
/// # Safety
/// The sender and writable Parcel must be valid through the call.
// API: M:android.app.PendingIntent#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_pending_intent_sdk_write_to_parcel(sender: *const Reference,
    parcel: *mut c_void) -> *mut c_void {
    let result = (|| {
        let sender = retain_reference(sender.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let mut parcel = binder::binder_impl::BorrowedParcel::from_raw(parcel.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        parcel.write(&sender.as_binder()).map_err(CallbackFailure::new)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original getActivity for a caller's explicit target on the actual Context/Intent.
/// # Safety
/// Same original Context and canonical Intent remain rooted through Binder,
/// owned failure readout and result/release RETURN. Outputs are writable slots.
// API: M:android.app.PendingIntent#getActivity(android.content.Context,int,android.content.Intent,int)
#[no_mangle]
pub unsafe extern "C" fn native_pending_intent_sdk_get_activity(context:*const Context,request:i32,
    intent:*const Reference,flags:u32,present:*mut bool,output:*mut Reference)->*mut c_void{
    let result=(||{
        let context=context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value=super::context::get_activity_explicit_target(context,request,intent.as_ref(),flags)?;
        present.write(value.is_some());
        if let Some(value) = value { output.write(issue_reference(value)); }
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

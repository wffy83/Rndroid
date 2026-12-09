// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless selected PendingIntent SDK. APP does not link its Framework Binder
//! implementation or maintain a sender/Intent copy beside the real owner.
use native_application_abi::{Context,Reference,SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative};
#[derive(Clone)]
/// Owned SDK reference to the same original PendingIntent, not a copied sender.
pub struct PendingIntent{_object:SharedReference}
impl PendingIntent{
    /// Writes the original sender Binder after the caller's typed-object marker.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_pending_intent_sdk_write_to_parcel(sender: *const Reference,
                parcel: *mut c_void) -> *mut c_void;
        }
        let failure = unsafe { native_pending_intent_sdk_write_to_parcel(self._object.as_reference(),
            parcel.as_native_mut().cast()) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Same original object for APIs that retain a PendingIntent action.
    pub fn as_reference(&self) -> &Reference { self._object.as_reference() }

    /// Adopts an original Framework-issued PendingIntent reference.
    /// # Safety
    /// The argument carries an owned lease from the original PendingIntent issuer.
    pub unsafe fn from_owned_reference(reference: Reference) -> Self {
        Self { _object: unsafe { SharedReference::from_owned(reference) } }
    }

    /// Original static getActivity(Context,int,Intent,int) for the explicit-target Intent.
    /// # Safety
    /// Same complete Context/image and canonical Intent through invocation.
    pub unsafe fn get_activity(context:&Context,request:i32,intent:Option<&native_intent_sdk::Intent>,flags:u32)
        ->Result<Option<Self>,CallbackFailure>{
        extern "C"{fn native_pending_intent_sdk_get_activity(context:*const Context,request:i32,
            intent:*const Reference,flags:u32,present:*mut bool,output:*mut Reference)->*mut c_void;}
        let mut present=false;let mut output=MaybeUninit::uninit();
        let failure=native_pending_intent_sdk_get_activity(context,request,intent.map_or(std::ptr::null(),|intent|intent.as_reference()),flags,&mut present,output.as_mut_ptr());
        if !failure.is_null(){return Err(CallbackFailure::from_owned_handle(failure));}
        Ok(if present{Some(Self::from_owned_reference(output.assume_init()))}else{None})
    }
}

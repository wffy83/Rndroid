// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Two original Context receiver API calls on either the existing Context SDK
//! or a same-object XML/View constructor facet. No Context is reconstructed.
use super::{Context,Intent,NativeBroadcastReceiverObject,ReceiverRegistrationSpec};
use native_handler_runtime::{CallbackFailure,Handler};
use native_view_client::ConstructorContext;
use std::ffi::c_void;
/// Original receiver calls shared by an existing Context and its constructor facet.
pub trait ContextReceiverCalls {
    /// Registers the same receiver/Handler and returns the original nullable sticky Intent.
    fn register_original_receiver(&self, receiver:&NativeBroadcastReceiverObject,
        registration:ReceiverRegistrationSpec,handler:Option<&Handler>)->Result<Option<Intent>,CallbackFailure>;
    /// Unregisters that same original receiver through this same Context.
    fn unregister_original_receiver(&self, receiver:&NativeBroadcastReceiverObject)->Result<(),CallbackFailure>;
}
impl ContextReceiverCalls for Context {
    fn register_original_receiver(&self, receiver:&NativeBroadcastReceiverObject,
        registration:ReceiverRegistrationSpec,handler:Option<&Handler>)->Result<Option<Intent>,CallbackFailure>{
        self.register_receiver(receiver,registration,handler).map_err(super::Error::into_callback_failure)
    }
    fn unregister_original_receiver(&self, receiver:&NativeBroadcastReceiverObject)->Result<(),CallbackFailure>{
        self.unregister_receiver(receiver).map_err(super::Error::into_callback_failure)
    }
}
impl ContextReceiverCalls for ConstructorContext {
    fn register_original_receiver(&self, receiver:&NativeBroadcastReceiverObject,
        registration:ReceiverRegistrationSpec,handler:Option<&Handler>)->Result<Option<Intent>,CallbackFailure>{
        use binder::unstable_api::AsNative;
        extern "C"{fn native_view_context_sdk_register_receiver(context:*const ConstructorContext,
            receiver:*const native_application_abi::Reference,input:*mut c_void,handler:*const c_void)->*mut c_void;}
        let mut parcel=binder::binder_impl::Parcel::new();
        registration.write_to(&mut parcel.borrowed()).map_err(|error|
            native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let failure=unsafe{native_view_context_sdk_register_receiver(self,receiver.as_reference(),
            parcel.as_native_mut().cast(),handler.map_or(std::ptr::null(),|handler|handler.clone().into_owned_native_handle()))};
        if !failure.is_null(){return Err(unsafe{CallbackFailure::from_owned_handle(failure)});}
        // SAFETY: the successful constructor-facet call wrote the original
        // sticky-result boolean at offset zero in this same owned Parcel.
        // Rewind within that initialized buffer before reading its reply.
        unsafe { parcel.set_data_position(0) }.map_err(|error|native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        if parcel.read::<bool>().map_err(|error|native_binder_failure_sdk::status_to_callback_failure(error.into()))?{
            Intent::read_from(&parcel.borrowed()).map(Some).map_err(|error|
                native_binder_failure_sdk::status_to_callback_failure(error.into()))
        }else{Ok(None)}
    }
    fn unregister_original_receiver(&self, receiver:&NativeBroadcastReceiverObject)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_context_sdk_unregister_receiver(context:*const ConstructorContext,
            receiver:*const native_application_abi::Reference)->*mut c_void;}
        let failure=unsafe{native_view_context_sdk_unregister_receiver(self,receiver.as_reference())};
        if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
}

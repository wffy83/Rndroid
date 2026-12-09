// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original two IWindowManager methods on the SAME selected cached service.
//! No blur enabled bit, listener list or service selection is mirrored here.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Service,get_service};
use binder::SpIBinder;
use native_handler_runtime::CallbackFailure;
use native_binder_death::proxy;
use std::sync::Arc;
pub struct BlurCallFailure{pub original:CallbackFailure,pub remote_exception:bool}
impl BlurCallFailure{
    fn local(original:CallbackFailure)->Self{Self{original,remote_exception:false}}
    fn status(status:binder::Status)->Self{
        Self{remote_exception:native_binder_death::is_remote_aidl_exception_status(&status),
            original:native_binder_failure_sdk::status_to_callback_failure(status)}
    }
}
fn service()->Result<Arc<Service>,BlurCallFailure>{
    get_service().map_err(|error|BlurCallFailure::local(error.into_callback_failure()))?
        .ok_or_else(||BlurCallFailure::local(native_throwable_sdk::null_pointer_failure()))
}
pub fn register_cross_window_blur_listener(listener:Option<SpIBinder>)->Result<bool,BlurCallFailure>{
    let service=service()?;
    if let Some(local)=&service.local{return unsafe{
        (local.table::<super::LocalWindowManager>().register_cross_window_blur_listener)(local.context(),listener)
            .map_err(BlurCallFailure::status)};}
    let reply=proxy::transact_with_descriptor_typed(&service.binder,
        &super::DESCRIPTOR.to_utf16_vec(),127,0,true,|mut data|
            proxy::write_strong_binder(&mut data,listener.as_ref())).map_err(BlurCallFailure::status)?;
    let reply=reply.parcel.ok_or_else(||BlurCallFailure::status(binder::StatusCode::FAILED_TRANSACTION.into()))?;
    proxy::read_exception(reply.borrowed_ref()).map_err(BlurCallFailure::status)?;
    Ok(proxy::read_int(reply.borrowed_ref())!=0)
}
pub fn unregister_cross_window_blur_listener(listener:Option<&SpIBinder>)->Result<(),BlurCallFailure>{
    let service=service()?;
    if let Some(local)=&service.local{return unsafe{
        (local.table::<super::LocalWindowManager>().unregister_cross_window_blur_listener)(local.context(),listener)
            .map_err(BlurCallFailure::status)};}
    let reply=proxy::transact_with_descriptor_typed(&service.binder,
        &super::DESCRIPTOR.to_utf16_vec(),128,0,true,|mut data|
            proxy::write_strong_binder(&mut data,listener)).map_err(BlurCallFailure::status)?;
    let reply=reply.parcel.ok_or_else(||BlurCallFailure::status(binder::StatusCode::FAILED_TRANSACTION.into()))?;
    proxy::read_exception(reply.borrowed_ref()).map_err(BlurCallFailure::status)
}

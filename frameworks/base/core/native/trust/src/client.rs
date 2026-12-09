// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless Context client of the original shared Trust StaticServiceFetcher.
use native_application_abi::{Reference, SharedReference};
use native_binder_death::BinderFailure;
use std::ffi::c_void;
extern "C" {
    fn native_trust_manager_get(context: *mut c_void,
        missing: unsafe extern "C" fn(*mut c_void),
        receive: unsafe extern "C" fn(*mut c_void, Reference),
        failure: unsafe extern "C" fn(*mut c_void, i32, i32, i32, *const u8, usize));
}
/// One shared cached manager identity. Business operations are not yet exposed.
#[derive(Clone)]
pub struct TrustManager { _owner: SharedReference }
struct Call { missing: fn(), result: Result<Option<TrustManager>, BinderFailure> }
unsafe extern "C" fn missing(context: *mut c_void) { ((*context.cast::<Call>()).missing)(); }
unsafe extern "C" fn receive(context: *mut c_void, owner: Reference) {
    (*context.cast::<Call>()).result = Ok(Some(TrustManager { _owner: SharedReference::from_owned(owner) }));
}
unsafe extern "C" fn failure(context: *mut c_void, exception_code: i32, transaction_error: i32,
    service_specific_error: i32, message: *const u8, length: usize) {
    let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(message, length) };
    (*context.cast::<Call>()).result = Err(BinderFailure {
        exception_code, transaction_error, service_specific_error,
        message: String::from_utf8_lossy(bytes).into_owned(),
    });
}
/// `on_missing` is SystemServiceRegistry.onServiceNotFound, not a client policy fallback.
pub fn get_service(on_missing: fn()) -> Result<Option<TrustManager>, BinderFailure> {
    let mut call = Call { missing: on_missing, result: Ok(None) };
    unsafe { native_trust_manager_get((&mut call as *mut Call).cast(), missing, receive, failure); }
    call.result
}

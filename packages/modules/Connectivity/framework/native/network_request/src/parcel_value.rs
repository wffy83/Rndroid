// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same declaring NetworkRequest/NetworkCapabilities CREATOR and formatter.
//! Ordinary Framework Rust projections reuse the existing actual producers;
//! no ClassLoader registry, extra value allocation or copied callback table.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use binder::unstable_api::AsNative;
use native_bundle_object_client::Parcelable;

fn original_failure(error:Failure)->CallbackFailure{
    match error.kind{
        0=>native_binder_failure_sdk::status_to_callback_failure(binder::Status::from(error.status)),
        1=>native_throwable_sdk::illegal_argument_message(Some(&error.message.to_utf16_vec())),
        2=>native_throwable_sdk::null_pointer_message((!error.message.is_empty())
            .then(||error.message.to_utf16_vec()).as_deref()),
        // The original owner explicitly distinguishes an unavailable bearer
        // CREATOR. It is not converted into an Android exception by its text.
        _=>CallbackFailure::new(error),
    }
}

fn create(input:&BorrowedParcel<'_>,capabilities:bool)->std::result::Result<Parcelable,CallbackFailure>{
    let mut output=std::mem::MaybeUninit::<*const c_void>::uninit();
    let error=unsafe{if capabilities{
        native_network_capabilities_read(input.as_native().cast_mut().cast(),output.as_mut_ptr())
    }else{native_network_request_read(input.as_native().cast_mut().cast(),output.as_mut_ptr())}};
    if !error.is_null(){return Err(original_failure(unsafe{*Box::from_raw(error.cast::<Failure>())}));}
    let output=unsafe{output.assume_init()};
    // Both successful C entries transfer exactly one actual original object.
    // Adopt that reference with its SAME declaring operations, without another
    // allocation/retain or a class-name-authorized typed cast.
    Ok(unsafe{Parcelable::from_owned(ParcelableReference{object:output,
        operations:if capabilities{&CAPABILITIES_PARCELABLE_OPS}else{&REQUEST_PARCELABLE_OPS}})})
}
/// Original NetworkRequest.CREATOR at the actual Bundle declaring-class lookup.
pub fn read_request_parcelable(input:&BorrowedParcel<'_>)->std::result::Result<Parcelable,CallbackFailure>{create(input,false)}
/// Original NetworkCapabilities.CREATOR at the same finite declaring lookup.
pub fn read_capabilities_parcelable(input:&BorrowedParcel<'_>)->std::result::Result<Parcelable,CallbackFailure>{create(input,true)}
/// Original same-value toString used by Parcel's post-read length diagnostic.
/// The actual issuer must match before interpreting either owner's allocation.
pub fn original_parcelable_text(value:&Parcelable)->std::result::Result<Vec<u16>,CallbackFailure>{
    let value=value.as_borrowed();
    if std::ptr::eq(value.operations,&CAPABILITIES_PARCELABLE_OPS){
        let current=unsafe{&*value.object.cast::<Mutex<Capabilities>>()}.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        return capabilities_display(&current).map(|text|text.to_utf16_vec()).map_err(original_failure);
    }
    if std::ptr::eq(value.operations,&REQUEST_PARCELABLE_OPS){
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn emit(data:*mut c_void,text:*const u8,length:usize){
            *data.cast::<Vec<u16>>() = std::str::from_utf8_unchecked(std::slice::from_raw_parts(text,length))
                .to_utf16_vec();
        }
        let mut text=Vec::new();let error=unsafe{native_network_request_to_string(value.object,
            (&mut text as *mut Vec<u16>).cast(),emit)};
        if !error.is_null(){return Err(original_failure(unsafe{*Box::from_raw(error.cast::<Failure>())}));}
        return Ok(text);
    }
    Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        "Network original formatter received a different declaring Parcelable issuer")))
}

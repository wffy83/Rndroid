// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual four declaring Parcelable suppliers reached by CallbackHandler.
//! Bundle owns its same LazyValue/map/monitor; payload fields remain in each
//! original Network, NetworkRequest, NetworkCapabilities or LinkProperties owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Parcelable,CallbackFailure,Network};
use binder::binder_impl::BorrowedParcel;
use std::sync::Arc;
type Result<T>=std::result::Result<T,CallbackFailure>;

pub(super) fn create(name:&[u16],input:&BorrowedParcel<'_>)
    ->Result<crate::native_bundle_object::Parcelable>{
    let named=|class:&str|name.iter().copied().eq(class.encode_utf16());
    let value=if named("android.net.Network"){
        Network::read_from_parcel(input).map(|value|value.as_parcelable())
            .map_err(|status|native_binder_failure_sdk::status_to_callback_failure(status.into()))?
    }else if named("android.net.NetworkRequest"){
        crate::native_network_request::read_request_parcelable(input)?
    }else if named("android.net.NetworkCapabilities"){
        crate::native_network_request::read_capabilities_parcelable(input)?
    }else if named("android.net.LinkProperties"){
        crate::native_connectivity_network_values::LinkProperties::create_from_parcel(input)
            .map(|value|value.parcelable())?
    }else{return Err(super::unpaired_callback("Connectivity Bundle wire class has no paired declaring CREATOR"));};
    // Each declaring producer supplied one owned live object/operations pair.
    // Move that same reference to the canonical Frame Bundle carrier exactly
    // once; no new Parcelable allocation, retain or class-name-authorized cast.
    Ok(unsafe{crate::native_bundle_object::Parcelable::from_owned(value.into_owned())})
}

pub(super) fn object_text(value:&crate::native_bundle_object::Parcelable)->Result<Arc<Vec<u16>>>{
    // This is an owned clone of the SAME original reference, including any
    // distinct handle returned by its issuer. The borrowed canonical value
    // remains live throughout this diagnostic and its temporary SDK release.
    let value=unsafe{Parcelable::from_owned(value.clone().into_owned())};
    if let Some(network)=Network::from_parcelable(&value){return Ok(Arc::new(network.net_id().to_string().to_utf16_vec()));}
    if let Some(value)=crate::native_connectivity_network_values::LinkProperties::from_parcelable(&value){return value.object_text();}
    crate::native_network_request::original_parcelable_text(&value).map(Arc::new)
}

pub(super) fn class_cast(value:&Parcelable,target:&str)->CallbackFailure{
    native_throwable_sdk::class_cast_message(Some(&format!("{} cannot be cast to {target}",value.class_name())
        .to_utf16_vec()))
}

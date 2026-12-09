// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Uses original declaring CREATORs for the Parcelables carried by Content.
//! A name is wire metadata. A local capability must still match its class issuer.
use binder::{binder_impl::BorrowedParcel, StatusCode};
use native_binder_death::{failure::status_to_callback_failure, proxy};
use native_bundle_object_client::{Parcelable, ParcelableList};
use native_handler_runtime::CallbackFailure;
use crate::native_slice::{Slice, CLASS_NAME as SLICE};
use crate::native_slice_spec::{SliceSpec, CLASS_NAME as SLICE_SPEC};
use std::sync::Arc;

const STRING_URI: &str = "android.net.Uri$StringUri";
const HIERARCHICAL_URI: &str = "android.net.Uri$HierarchicalUri";

pub(super) fn read(parcel: &BorrowedParcel<'_>) -> Result<Option<Parcelable>, StatusCode> {
    proxy::read_string16_original(parcel)
        .and_then(|class| class.map(|class| create(&class, parcel)).transpose())
        .map_err(parcelable_status)
}

pub(super) fn read_list(parcel: &BorrowedParcel<'_>) -> Result<Option<ParcelableList>, StatusCode> {
    crate::native_bundle_object::read_parcelable_list(parcel, create_list_item, diagnostic_text)
        .map_err(parcelable_status)
}

fn create_list_item(
    class: &[u16],
    parcel: &BorrowedParcel<'_>,
) -> Result<crate::native_bundle_object::Parcelable, CallbackFailure> {
    // Both callers use the declaring object's same existing Parcelable capability.
    let value = create(class, parcel)?;
    Ok(unsafe { crate::native_bundle_object::Parcelable::from_owned(value.into_owned()) })
}

fn create(class: &[u16], parcel: &BorrowedParcel<'_>) -> Result<Parcelable, CallbackFailure> {
    if class.iter().copied().eq(SLICE.encode_utf16()) {
        return Ok(Slice::read_from_parcel(parcel)?.into_parcelable());
    }
    if class.iter().copied().eq(SLICE_SPEC.encode_utf16()) {
        return Ok(Arc::new(SliceSpec::read_from_parcel(parcel)?).into_parcelable());
    }
    let uri_kind = if class.iter().copied().eq(STRING_URI.encode_utf16()) {
        1
    } else if class.iter().copied().eq(HIERARCHICAL_URI.encode_utf16()) {
        3
    } else {
        return Err(unsupported_parcelable(class));
    };
    let uri = crate::native_uri::Uri::read_from_parcel(parcel)
        .map_err(status_to_callback_failure)?
        .filter(|uri| uri.parcel_kind() == uri_kind)
        .ok_or_else(|| unsupported_parcelable(class))?;
    let capability = crate::native_uri::parcelable_reference(Arc::new(uri));
    Ok(unsafe { Parcelable::from_owned(capability) })
}

fn diagnostic_text(value: &crate::native_bundle_object::Parcelable)
    -> Result<Arc<Vec<u16>>, CallbackFailure> {
    let reference = value.as_borrowed();
    if let Some(uri) = unsafe { crate::native_uri::retain_parcelable(&reference) } {
        return Ok(Arc::new(uri.spelling()));
    }
    if let Some(slice) = Slice::retain_parcelable(&reference) {
        return slice.diagnostic_text().map(Arc::new);
    }
    let value = unsafe { Parcelable::retain(&reference) };
    let spec = SliceSpec::from_parcelable(&value)
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut text = "SliceSpec{".encode_utf16().collect::<Vec<_>>();
    match spec.kind() {
        Some(kind) => text.extend_from_slice(kind),
        None => text.extend("null".encode_utf16()),
    }
    text.extend(format!(",{}}}", spec.revision()).encode_utf16());
    Ok(Arc::new(text))
}

fn unsupported_parcelable(class: &[u16]) -> CallbackFailure {
    let message = format!(
        "Content Parcel has no declaring CREATOR for {}",
        String::from_utf16_lossy(class),
    );
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, message))
}

fn parcelable_status(original: CallbackFailure) -> StatusCode {
    // Binder's ParcelableHolder returns a native status. A failing CREATOR
    // aborts the transfer and drops all objects already retained in this Parcel.
    drop(original);
    StatusCode::BAD_VALUE
}

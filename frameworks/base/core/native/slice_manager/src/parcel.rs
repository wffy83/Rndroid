// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Uri and SliceSpec parcelable bodies used by the ISliceManager declaration.

#[cfg(not(native_framework_libcore))]
extern crate self as native_slice_manager_parcel;

use binder::binder_impl::BorrowedParcel;
use native_binder_death::{failure::status_to_callback_failure, proxy};
use native_handler_runtime::CallbackFailure;
use crate::native_slice_spec::SliceSpec;
use crate::native_uri::Uri;
use std::sync::Arc;

type Result<T> = std::result::Result<T, CallbackFailure>;

/// The original Uri instance, including a null result returned by its CREATOR.
#[derive(Clone)]
pub struct UriValue(pub Option<Arc<Uri>>);

impl UriValue {
    /// Runs the original Uri.CREATOR after the AIDL presence word.
    pub fn from_parcel(source: &BorrowedParcel<'_>) -> Result<Self> {
        Uri::read_from_parcel(source).map(|uri| Self(uri.map(Arc::new)))
            .map_err(status_to_callback_failure)
    }

    /// The Uri body uses no Parcelable flag bits.
    pub fn write_to_parcel(&self, destination: &mut BorrowedParcel<'_>, _: i32) -> Result<()> {
        match &self.0 {
            Some(uri) => uri.write_to_parcel(destination),
            None => proxy::write_int(destination, 0),
        }.map_err(status_to_callback_failure)
    }
}

/// Original createTypedArray result for getPinnedSlices, including nullable members.
#[derive(Clone)]
pub struct UriArray(pub Vec<Option<Arc<Uri>>>);

impl UriArray {
    /// Reads the original Uri typed array, keeping null list and null entries distinct.
    pub fn from_parcel(source: &BorrowedParcel<'_>) -> Result<Option<Self>> {
        read_array(source, |source| Ok(UriValue::from_parcel(source)?.0)).map(|value| value.map(Self))
    }

    /// Writes the original Uri typed array with count and per-element presence.
    pub fn write_optional_to_parcel(value: Option<&Self>, destination: &mut BorrowedParcel<'_>,
        flags: i32) -> Result<()> {
        write_array(value.map(|value| value.0.as_slice()), destination, flags, |uri, out, _| {
            uri.write_to_parcel(out).map_err(status_to_callback_failure)
        })
    }
}

/// Original typed array of SliceSpec objects shared by the pin state and its callers.
#[derive(Clone)]
pub struct SpecArray(pub Vec<Option<Arc<SliceSpec>>>);

impl SpecArray {
    /// Reads with the original spec type, revision and nullable element markers.
    pub fn from_parcel(source: &BorrowedParcel<'_>) -> Result<Option<Self>> {
        read_array(source, |source| SliceSpec::read_from_parcel(source).map(|spec| Some(Arc::new(spec))))
            .map(|value| value.map(Self))
    }

    /// Writes the same array and delegates each body to the declaring SliceSpec owner.
    pub fn write_optional_to_parcel(value: Option<&Self>, destination: &mut BorrowedParcel<'_>,
        flags: i32) -> Result<()> {
        write_array(value.map(|value| value.0.as_slice()), destination, flags,
            |spec, out, _| spec.write_to_parcel(out))
    }

    /// The same platform SliceSpec objects supplied by a Bundle typed list.
    pub fn from_list(list: &native_bundle_object_client::ParcelableList) -> Result<Self> {
        let mut specs = Vec::new();
        specs.try_reserve_exact(list.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for index in 0..list.len() {
            let item = list.get(i32::try_from(index)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?)?;
            specs.push(item.as_ref().map(|item| SliceSpec::from_parcelable(item)
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))).transpose()?);
        }
        Ok(Self(specs))
    }

    /// Original ArrayList retaining the framework-issued spec objects.
    pub fn to_list(&self) -> Result<native_bundle_object_client::ParcelableList> {
        let specs = self.0.iter().map(|spec| spec.clone().map(|spec| spec.into_parcelable()))
            .collect::<Vec<_>>();
        let slots = specs.iter().map(Option::as_ref).collect::<Vec<_>>();
        let bundle = native_bundle_object_client::Bundle::new();
        bundle.put_parcelable_list(Some("supported_specs"), Some(&slots))?;
        bundle.get_parcelable_array_list(Some("supported_specs"))?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}

fn read_array<T>(source: &BorrowedParcel<'_>, mut read: impl FnMut(&BorrowedParcel<'_>) -> Result<Option<T>>)
    -> Result<Option<Vec<Option<T>>>> {
    let count = proxy::read_int(source);
    if count < 0 { return Ok(None); }
    let remaining = source.get_data_size().saturating_sub(source.get_data_position());
    if count > remaining / 4 {
        return Err(proxy::bad_parcelable_message(Some(
            &"Slice typed array exceeds Parcel data".encode_utf16().collect::<Vec<_>>())));
    }
    let mut values = Vec::new();
    values.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..count {
        values.push(if proxy::read_int(source) == 0 { None } else { read(source)? });
    }
    Ok(Some(values))
}

fn write_array<T>(values: Option<&[Option<T>]>, destination: &mut BorrowedParcel<'_>,
    flags: i32, mut write: impl FnMut(&T, &mut BorrowedParcel<'_>, i32) -> Result<()>) -> Result<()> {
    let Some(values) = values else {
        return proxy::write_int(destination, -1).map_err(status_to_callback_failure);
    };
    let count = i32::try_from(values.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    proxy::write_int(destination, count).map_err(status_to_callback_failure)?;
    for value in values {
        proxy::write_int(destination, i32::from(value.is_some())).map_err(status_to_callback_failure)?;
        if let Some(value) = value { write(value, destination, flags)?; }
    }
    Ok(())
}

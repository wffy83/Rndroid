// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LocaleList Parcelable: cached String8 body, exact class-name header.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{from_tags, retain, LocaleList};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr::NonNull, sync::Arc};
const CLASS_NAME: &[u16] = &[97, 110, 100, 114, 111, 105, 100, 46, 111, 115, 46,
    76, 111, 99, 97, 108, 101, 76, 105, 115, 116];

/// Original no-file-descriptor contents; no value or Parcel dereference.
pub fn describe_contents() -> i32 { 0 }

/// Original CREATOR.newArray: same nullable elements and negative-size error.
pub fn new_array(size: i32) -> Result<Box<[Option<native_locale_list_client::LocaleList>]>, CallbackFailure> {
    if size < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
        &size.to_string().to_utf16_vec()))); }
    let mut values = Vec::new();
    values.try_reserve_exact(size as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    values.resize_with(size as usize, || None);
    Ok(values.into_boxed_slice())
}

/// Original CREATOR readString8 -> forLanguageTags. Null/empty tags produce
/// the original EMPTY singleton; a nonempty zero-token input is a new list.
/// # Safety
/// Source is the original borrowed Parcel. Returned raw handle is one owned
/// owner retention, adopted by existing client::from_owned_handle or released.
pub unsafe fn create_from_parcel(source: Option<&BorrowedParcel<'_>>) -> Result<*mut c_void, CallbackFailure> {
    let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let tags = proxy::read_string8_original(source)?;
    Ok(retain(from_tags(tags.as_deref())?))
}

/// Original writeToParcel uses ONLY cached mStringRepresentation. In particular
/// duplicate last locales may leave a comma; no serialization-time re-render.
/// # Safety
/// Value is a live borrowed same-owner handle; Parcel and handle live through
/// the synchronous write. No raw peer/borrow is retained after return.
pub unsafe fn write_to_parcel(value: *const c_void, destination: Option<&mut BorrowedParcel<'_>>,
    _flags: i32) -> Result<(), CallbackFailure> {
    let value = &*value.cast::<Arc<LocaleList>>();
    let destination = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    proxy::write_string8_utf16(destination, Some(&value.1))
        .map_err(native_binder_failure_sdk::status_to_callback_failure)
}

/// Original readParcelable typed LocaleList header and same Parcelable body.
/// This actual consumer does not emulate VM class-loading or other parcelables.
/// Unknown original class remains explicitly unpaired, not fake ClassNotFound.
pub fn read_typed(source: Option<&BorrowedParcel<'_>>)
    -> Result<Option<native_locale_list_client::LocaleList>, CallbackFailure> {
    let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let class = proxy::read_string16_original(source)?;
    let class = match class { None => return Ok(None), Some(class) => class };
    if class.as_slice() != CLASS_NAME {
        return Err(CallbackFailure::new(UnknownClass(class)));
    }
    let value = unsafe { create_from_parcel(Some(source))? };
    // SAFETY: This successful original creator transfers one nonnull handle.
    Ok(Some(unsafe { native_locale_list_client::LocaleList::from_owned_handle(NonNull::new_unchecked(value)) }))
}

/// Original nullable writeParcelable header precedes the same cached String8
/// body; each failure preserves completed header/previous bytes without rewind.
pub fn write_typed(value: Option<&native_locale_list_client::LocaleList>,
    destination: Option<&mut BorrowedParcel<'_>>, flags: i32) -> Result<(), CallbackFailure> {
    let destination = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    proxy::write_string16(destination, value.map(|_| CLASS_NAME))
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    if let Some(value) = value { unsafe { write_to_parcel(value.borrow_owner(), Some(destination), flags)?; } }
    Ok(())
}
#[derive(Debug)]
struct UnknownClass(Vec<u16>);
impl std::fmt::Display for UnknownClass {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "original typed LocaleList Parcel class is not paired: {}", String::from_utf16_lossy(&self.0))
    }
}
impl std::error::Error for UnknownClass {}

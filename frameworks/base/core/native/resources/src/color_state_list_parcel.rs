// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ColorStateList Parcelable body, same borrowed mature Parcel.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{ColorStateList, retain};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

/// Original CREATOR reads N, all nullable state rows, nullable colours and then
/// performs the real constructor's ordered onColorsChanged reads.
/// # Safety
/// Result transfers one original ColorStateList owner retention, adopted exactly
/// once through existing ColorStateList::from_native_handle or release operation.
pub unsafe fn create_from_parcel(source: Option<&BorrowedParcel<'_>>) -> Result<*mut c_void, CallbackFailure> {
    read_fields_from_parcel(source).map(retain)
}
/// Same original creator for Rust owners in the Framework compilation boundary.
/// The C adapter above projects this exact allocation, without a duplicate codec.
pub fn read_fields_from_parcel(source: Option<&BorrowedParcel<'_>>)
    -> Result<Arc<ColorStateList>, CallbackFailure> {
    let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let count = proxy::read_int(source);
    if count < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
        &count.to_string().to_utf16_vec()))); }
    let mut states = Vec::new();
    states.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..count { states.push(proxy::create_int_array_classified(source)?); }
    let colors = proxy::create_int_array_classified(source)?.map(|colors| {
        // Same original int[] allocation, only its language bit interpretation
        // changes. All u32 patterns are valid and size/alignment equal i32.
        let mut colors = std::mem::ManuallyDrop::new(colors);
        unsafe { Vec::from_raw_parts(colors.as_mut_ptr().cast::<u32>(), colors.len(), colors.capacity()) }
    });
    Ok(Arc::new(ColorStateList::new_original(states.into(), colors)?))
}
/// Original writeToParcel: unresolved-theme warning FIRST, then N/rows/colours.
/// Nullable arrays and partial writes keep the original order and distinction.
/// # Safety
/// value is this same original retained list; destination is the original
/// nullable borrowed Parcel. The list and all language storage survive return.
pub unsafe fn write_to_parcel(value: *const c_void, destination: Option<&mut BorrowedParcel<'_>>,
    flags: i32) -> Result<(), CallbackFailure> {
    let value = &*value.cast::<Arc<ColorStateList>>();
    write_fields_to_parcel(value, destination, flags)
}
/// Same original writer for in-platform Rust consumers, borrowing the actual list.
pub fn write_fields_to_parcel(value: &ColorStateList, destination: Option<&mut BorrowedParcel<'_>>,
    _flags: i32) -> Result<(), CallbackFailure> {
    if value.theme_attrs.is_some() {
        crate::native_log_output::warning_nullable(0, Some(&"ColorStateList".to_utf16_vec()),
            Some(&"Wrote partially-resolved ColorStateList to parcel!".to_utf16_vec()))?;
    }
    let destination = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    proxy::write_int(destination, value.states.len() as i32)
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    for row in value.states.iter() { proxy::write_int_array(destination, row.as_deref())?; }
    // int[] stores identical ARGB bits; this borrow creates no second array.
    let colors = value.colors.as_ref().map(|colors| unsafe { std::slice::from_raw_parts(
        colors.as_ptr().cast::<i32>(), colors.len()) });
    proxy::write_int_array(destination, colors)
}

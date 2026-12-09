// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SDK access to the original arrays and appearance/letterbox objects. No array
//! is mirrored in an APP; every reference below retains its actual Frame owner.
use super::{arrays::{AppearanceRegions, Letterboxes}, register_result::ReferenceArray};
use binder::binder_impl::BorrowedParcel;
use native_application_abi::{Reference, ReferenceClass};
use crate::native_appearance_region::AppearanceRegion;
use native_handler_runtime::CallbackFailure;
use crate::native_letterbox_details::LetterboxDetails;
use std::{ffi::c_void, sync::{Arc, Mutex}};
#[path = "array_abi.rs"] mod abi;

pub(super) trait ReferenceType {
    const CLASS: ReferenceClass;
}

impl ReferenceType for AppearanceRegion {
    const CLASS: ReferenceClass = ReferenceClass::APPEARANCE_REGION;
}
impl ReferenceType for LetterboxDetails {
    const CLASS: ReferenceClass = ReferenceClass::LETTERBOX_DETAILS_ELEMENT;
}
impl ReferenceType for Mutex<Box<[Option<Arc<AppearanceRegion>>]>> {
    const CLASS: ReferenceClass = ReferenceClass::APPEARANCE_REGION_ARRAY;
}
impl ReferenceType for Mutex<Box<[Option<Arc<LetterboxDetails>>]>> {
    const CLASS: ReferenceClass = ReferenceClass::LETTERBOX_DETAILS_ARRAY;
}

// API: F:com.android.internal.statusbar.RegisterStatusBarResult#mAppearanceRegions, F:com.android.internal.statusbar.RegisterStatusBarResult#mLetterboxDetails
unsafe extern "C" fn retain<T>(value: *const c_void) { Arc::increment_strong_count(value.cast::<T>()); }
// API: F:com.android.internal.statusbar.RegisterStatusBarResult#mAppearanceRegions, F:com.android.internal.statusbar.RegisterStatusBarResult#mLetterboxDetails
unsafe extern "C" fn release<T>(value: *const c_void) { drop(Arc::from_raw(value.cast::<T>())); }
pub(super) fn reference<T: ReferenceType>(value: Arc<T>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain::<T>, release::<T>, T::CLASS) }
}

pub(super) fn package_reference(value: Arc<Vec<u16>>) -> Reference {
    // The receiver borrows the UTF-16 slice separately and only retains this lease.
    unsafe { Reference::from_raw_parts(Arc::into_raw(value).cast(), retain::<Vec<u16>>, release::<Vec<u16>>) }
}

pub(super) unsafe fn original<T: ReferenceType>(value: *const Reference) -> Result<Arc<T>, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(T::CLASS) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
            "NativeBoundary: status-bar array/element has another owner")));
    }
    Arc::increment_strong_count(value.as_ptr().cast::<T>());
    Ok(Arc::from_raw(value.as_ptr().cast::<T>()))
}
fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe fn parcel<'a>(value: *mut c_void) -> Result<BorrowedParcel<'a>, CallbackFailure> {
    BorrowedParcel::from_raw(value.cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)
}
unsafe fn return_array<T: ReferenceType>(value: Option<ReferenceArray<T>>, output: *mut Reference, present: *mut bool)
where Mutex<Box<[Option<Arc<T>>]>>: ReferenceType
{
    present.write(value.is_some());
    if let Some(value) = value { output.write(reference(value)); }
}
unsafe fn length<T: ReferenceType>(value: *const Reference, output: *mut usize) -> Result<(), CallbackFailure>
where Mutex<Box<[Option<Arc<T>>]>>: ReferenceType
{
    let array = original::<Mutex<Box<[Option<Arc<T>>]>>>(value)?;
    let count = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
    output.write(count); Ok(())
}
unsafe fn access<T: ReferenceType>(value: *const Reference, index: i32, write: bool, replacement: *const Reference,
    output: *mut Reference, present: *mut bool) -> Result<(), CallbackFailure>
where Mutex<Box<[Option<Arc<T>>]>>: ReferenceType
{
    let array = original::<Mutex<Box<[Option<Arc<T>>]>>>(value)?;
    let count = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
    if index < 0 || index as usize >= count {
        return Err(native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("length={count}; index={index}").encode_utf16().collect::<Vec<_>>())));
    }
    if write {
        let value = if replacement.is_null() { None } else { Some(original::<T>(replacement)?) };
        let retired = std::mem::replace(&mut array.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            [index as usize], value);
        drop(retired);
    } else {
        let value = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index as usize].clone();
        present.write(value.is_some());
        if let Some(value) = value { output.write(reference(value)); }
    }
    Ok(())
}

// API: M:android.os.Parcel#createTypedArray(android.os.Parcelable.Creator<T>)
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_regions_read(source: *mut c_void, output: *mut Reference, present: *mut bool) -> *mut c_void {
    complete((|| { let value = AppearanceRegions::from_parcel(&parcel(source)?)?;
        return_array(value.map(|value| value.0), output, present); Ok(()) })())
}

// API: M:android.os.Parcelable.Creator#newArray(int)
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_regions_new(size: i32, output: *mut Reference) -> *mut c_void {
    complete(AppearanceRegions::new_array(size).map(|value| output.write(reference(value.0))))
}
// API: M:android.os.Parcelable.Creator#newArray(int)
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_letterboxes_new(size: i32, output: *mut Reference) -> *mut c_void {
    complete(Letterboxes::new_array(size).map(|value| output.write(reference(value.0))))
}
// API: C:com.android.internal.view.AppearanceRegion#<init>(int,android.graphics.Rect)
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_region_new(appearance: i32, bounds: *const Reference, output: *mut Reference) -> *mut c_void {
    complete((|| {
        let bounds = bounds.as_ref().map(|value| crate::native_rect_sdk_owner::acquire(value)).transpose()?;
        output.write(reference(Arc::new(AppearanceRegion::new(appearance, bounds)?))); Ok(())
    })())
}
// API: C:com.android.internal.statusbar.LetterboxDetails#<init>(android.graphics.Rect,android.graphics.Rect,int)
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_letterbox_new(inner: *const Reference, full: *const Reference,
    appearance: i32, output: *mut Reference) -> *mut c_void {
    complete((|| {
        let inner = inner.as_ref().map(|value| crate::native_rect_sdk_owner::acquire(value)).transpose()?;
        let full = full.as_ref().map(|value| crate::native_rect_sdk_owner::acquire(value)).transpose()?;
        output.write(reference(Arc::new(LetterboxDetails::new(inner, full, appearance)?))); Ok(())
    })())
}
// API: M:android.os.Parcel#writeTypedArray(T[],int)
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_regions_write(value: *const Reference, destination: *mut c_void, flags: i32) -> *mut c_void {
    complete((|| { let value = if value.is_null() { None } else { Some(AppearanceRegions(original(value)?)) };
        AppearanceRegions::write_optional_to_parcel(value.as_ref(), &mut parcel(destination)?, flags) })())
}
// API: F:com.android.internal.statusbar.RegisterStatusBarResult#mAppearanceRegions
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_regions_length(value: *const Reference, output: *mut usize) -> *mut c_void {
    complete(length::<AppearanceRegion>(value, output))
}
// API: F:com.android.internal.statusbar.RegisterStatusBarResult#mAppearanceRegions
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_regions_access(value: *const Reference, index: i32, write: bool,
    replacement: *const Reference, output: *mut Reference, present: *mut bool) -> *mut c_void {
    complete(access::<AppearanceRegion>(value, index, write, replacement, output, present))
}
// API: M:android.os.Parcel#createTypedArray(android.os.Parcelable.Creator<T>)
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_letterboxes_read(source: *mut c_void, output: *mut Reference, present: *mut bool) -> *mut c_void {
    complete((|| { let value = Letterboxes::from_parcel(&parcel(source)?)?;
        return_array(value.map(|value| value.0), output, present); Ok(()) })())
}
// API: M:android.os.Parcel#writeTypedArray(T[],int)
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_letterboxes_write(value: *const Reference, destination: *mut c_void, flags: i32) -> *mut c_void {
    complete((|| { let value = if value.is_null() { None } else { Some(Letterboxes(original(value)?)) };
        Letterboxes::write_optional_to_parcel(value.as_ref(), &mut parcel(destination)?, flags) })())
}
// API: F:com.android.internal.statusbar.RegisterStatusBarResult#mLetterboxDetails
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_letterboxes_length(value: *const Reference, output: *mut usize) -> *mut c_void {
    complete(length::<LetterboxDetails>(value, output))
}
// API: F:com.android.internal.statusbar.RegisterStatusBarResult#mLetterboxDetails
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_letterboxes_access(value: *const Reference, index: i32, write: bool,
    replacement: *const Reference, output: *mut Reference, present: *mut bool) -> *mut c_void {
    complete(access::<LetterboxDetails>(value, index, write, replacement, output, present))
}
// API: M:com.android.internal.view.AppearanceRegion#getAppearance(), M:com.android.internal.view.AppearanceRegion#getBounds()
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_region_fields(value: *const Reference, output: *mut abi::RegionFields) -> *mut c_void {
    complete((|| { let value = original::<AppearanceRegion>(value)?;
        output.write(abi::RegionFields { appearance: value.appearance(), bounds: crate::native_rect_sdk_owner::reference(value.bounds()) }); Ok(()) })())
}
// API: M:com.android.internal.statusbar.LetterboxDetails#getAppAppearance(), M:com.android.internal.statusbar.LetterboxDetails#getLetterboxInnerBounds(), M:com.android.internal.statusbar.LetterboxDetails#getLetterboxFullBounds()
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_letterbox_fields(value: *const Reference, output: *mut abi::LetterboxFields) -> *mut c_void {
    complete((|| { let value = original::<LetterboxDetails>(value)?;
        output.write(abi::LetterboxFields { appearance: value.appearance(),
            inner: crate::native_rect_sdk_owner::reference(value.inner_bounds()), full: crate::native_rect_sdk_owner::reference(value.full_bounds()) }); Ok(()) })())
}

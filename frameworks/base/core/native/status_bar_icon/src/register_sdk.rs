// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RegisterStatusBarResult fields/Parcelable SDK implementation.
use super::{array_sdk, register_result::RegisterStatusBarResult};
use binder::binder_impl::BorrowedParcel;
use native_application_abi::Reference;
use native_array_map_sdk::MapData;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};
#[path = "register_abi.rs"] mod abi;

// API: F:com.android.internal.statusbar.RegisterStatusBarResult#mIcons
unsafe extern "C" fn retain(value: *const c_void) { Arc::increment_strong_count(value.cast::<RegisterStatusBarResult>()); }
// API: F:com.android.internal.statusbar.RegisterStatusBarResult#mIcons
unsafe extern "C" fn release(value: *const c_void) { drop(Arc::from_raw(value.cast::<RegisterStatusBarResult>())); }
pub(super) fn reference(value: Arc<RegisterStatusBarResult>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain, release, REFERENCE_CLASS.identity()) }
}
unsafe fn original(value: *const Reference) -> Result<Arc<RegisterStatusBarResult>, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
            "NativeBoundary: registration result has another owner")));
    }
    Arc::increment_strong_count(value.as_ptr().cast::<RegisterStatusBarResult>());
    Ok(Arc::from_raw(value.as_ptr().cast::<RegisterStatusBarResult>()))
}
fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_result_read(source: *mut c_void, output: *mut Reference) -> *mut c_void {
    complete((|| {
        let source = BorrowedParcel::from_raw(source.cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(reference(Arc::new(RegisterStatusBarResult::from_parcel(&source)?))); Ok(())
    })())
}
// API: M:android.os.Parcelable#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_result_write(value: *const Reference, destination: *mut c_void, flags: i32) -> *mut c_void {
    complete((|| {
        let value = original(value)?;
        let mut destination = BorrowedParcel::from_raw(destination.cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        value.write_to_parcel(&mut destination, flags)
    })())
}
// API: F:com.android.internal.statusbar.RegisterStatusBarResult#mIcons, F:com.android.internal.statusbar.RegisterStatusBarResult#mDisabledFlags1, F:com.android.internal.statusbar.RegisterStatusBarResult#mAppearance, F:com.android.internal.statusbar.RegisterStatusBarResult#mAppearanceRegions, F:com.android.internal.statusbar.RegisterStatusBarResult#mImeWindowVis, F:com.android.internal.statusbar.RegisterStatusBarResult#mImeBackDisposition, F:com.android.internal.statusbar.RegisterStatusBarResult#mShowImeSwitcher, F:com.android.internal.statusbar.RegisterStatusBarResult#mDisabledFlags2, F:com.android.internal.statusbar.RegisterStatusBarResult#mImeToken, F:com.android.internal.statusbar.RegisterStatusBarResult#mNavbarColorManagedByIme, F:com.android.internal.statusbar.RegisterStatusBarResult#mBehavior, F:com.android.internal.statusbar.RegisterStatusBarResult#mRequestedVisibleTypes, F:com.android.internal.statusbar.RegisterStatusBarResult#mPackageName, F:com.android.internal.statusbar.RegisterStatusBarResult#mTransientBarTypes, F:com.android.internal.statusbar.RegisterStatusBarResult#mLetterboxDetails
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_result_fields(value: *const Reference, context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const abi::FieldsView) -> *mut c_void) -> *mut c_void {
    complete((|| {
        let value = original(value)?;
        let regions = value.appearance_regions.as_ref().map(|value| array_sdk::reference(value.clone()));
        let letterboxes = value.letterbox_details.as_ref().map(|value| array_sdk::reference(value.clone()));
        value.icons.with_input(|icons| {
            let fields = abi::FieldsView {
                icons: icons.resident_owner().expect("original typed icon map"),
                disabled1: value.disabled_flags1, appearance: value.appearance,
                regions: regions.as_ref().map_or(std::ptr::null(), |value| value),
                ime_vis: value.ime_window_vis, ime_back: value.ime_back_disposition,
                show_switcher: value.show_ime_switcher, disabled2: value.disabled_flags2,
                ime_token: value.ime_token.as_ref().map_or(std::ptr::null_mut(), |value| value.as_raw().cast()),
                ime_color: value.navbar_color_managed_by_ime, behavior: value.behavior,
                requested: value.requested_visible_types,
                package: value.package_name.as_ref().map_or(std::ptr::null(), |value| value.as_ptr()),
                package_length: value.package_name.as_ref().map_or(0, |value| value.len()),
                package_present: value.package_name.is_some(), transient: value.transient_bar_types,
                letterboxes: letterboxes.as_ref().map_or(std::ptr::null(), |value| value),
            };
            let error = receive(context, &fields);
            if error.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(error)) }
        })
    })())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/statusbar/StatusBarIcon.java
// Copyright (C) 2010 The Android Open Source Project

//! StatusBarIcon Android API implementation. No service or SystemUI state lives here.
use super::{Fields, StatusBarIcon};
#[path = "abi.rs"] mod abi;
use abi::FieldsView;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

// API: C:com.android.internal.statusbar.StatusBarIcon#<init>(android.os.UserHandle,String,android.graphics.drawable.Icon,int,int,CharSequence)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<StatusBarIcon>()); }
// API: C:com.android.internal.statusbar.StatusBarIcon#<init>(android.os.UserHandle,String,android.graphics.drawable.Icon,int,int,CharSequence)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<StatusBarIcon>())); }

pub(super) fn reference(icon: Arc<StatusBarIcon>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(icon).cast(), retain, release, REFERENCE_CLASS.identity()) }
}
pub(super) fn original(value: &Reference) -> Result<Arc<StatusBarIcon>, CallbackFailure> {
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Reference is not the allocating StatusBarIcon owner".encode_utf16().collect::<Vec<_>>())));
    }
    unsafe { Arc::increment_strong_count(value.as_ptr().cast::<StatusBarIcon>());
        Ok(Arc::from_raw(value.as_ptr().cast::<StatusBarIcon>())) }
}

/// Original CREATOR body on a borrowed native Parcel with its default Binder helper.
/// # Safety
/// The nullable AParcel is exclusively borrowed for this call; output receives one
/// class-owned descriptor only after all original field reads succeed.
// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
#[no_mangle]
pub unsafe extern "C" fn native_status_bar_icon_sdk_from_parcel(source: *mut c_void,
    output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let source = binder::binder_impl::BorrowedParcel::from_raw(source.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        StatusBarIcon::from_parcel(&source)
    })();
    match result {
        Ok(value) => { output.write(reference(value)); std::ptr::null_mut() },
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Original Parcelable body for the same descriptor, not a copied data transfer object.
/// # Safety
/// Value borrows its actual class; destination is an exclusive nullable native Parcel.
// API: M:android.os.Parcelable#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_status_bar_icon_sdk_write_to_parcel(value: *const Reference,
    destination: *mut c_void, flags: i32) -> *mut c_void {
    let result = (|| {
        let value = original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let mut destination = binder::binder_impl::BorrowedParcel::from_raw(destination.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        value.write_to_parcel(&mut destination, flags)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original StatusBarIcon constructor, preserving its canonical argument objects.
/// # Safety
/// Inputs borrow their declared API owners; output receives one owned result on success.
// API: C:com.android.internal.statusbar.StatusBarIcon#<init>(android.os.UserHandle,String,android.graphics.drawable.Icon,int,int,CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_status_bar_icon_sdk_new(user: *const Reference,
    package: *const u16, package_length: usize, package_present: bool, icon: *const Reference,
    level: i32, number: i32, description: *const Reference, output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let user = user.as_ref().map(crate::native_user_handle_object::from_reference).transpose()?;
        let package: Option<Arc<[u16]>> = package_present.then(|| {
            if package_length == 0 { Arc::from(&[][..]) }
            else { Arc::from(std::slice::from_raw_parts(package, package_length)) }
        });
        let icon = icon.as_ref().map(crate::native_icon_owner::Icon::from_reference).transpose()?;
        let description = description.as_ref().map(crate::native_spannable::sdk::resident_from_reference).transpose()?;
        StatusBarIcon::new(user, package, icon, level, number, description)
    })();
    match result {
        Ok(icon) => { output.write(reference(icon)); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}

/// Original public-field reads on the allocating object, with owned field objects
/// held outside its short lock through the complete synchronous SDK receive.
/// # Safety
/// value is a live StatusBarIcon; receive borrows FieldsView and every pointer only during the call.
// API: F:com.android.internal.statusbar.StatusBarIcon#user, F:com.android.internal.statusbar.StatusBarIcon#pkg, F:com.android.internal.statusbar.StatusBarIcon#icon, F:com.android.internal.statusbar.StatusBarIcon#iconLevel, F:com.android.internal.statusbar.StatusBarIcon#visible, F:com.android.internal.statusbar.StatusBarIcon#number, F:com.android.internal.statusbar.StatusBarIcon#contentDescription
#[no_mangle]
pub unsafe extern "C" fn native_status_bar_icon_sdk_fields(value: *const Reference,
    context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const FieldsView) -> *mut c_void)
    -> *mut c_void {
    let result = (|| {
        let owner = original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let Fields { user, package, icon, icon_level, visible, number, content_description } = owner.fields();
        let user = user.map(crate::native_user_handle_object::reference);
        let icon = icon.as_ref().map(crate::native_icon_owner::Icon::as_reference);
        let description = content_description.as_ref().map(|text| crate::native_spannable::sdk::reference(text.rooted()));
        let view = FieldsView { user: user.as_ref().map_or(std::ptr::null(), |value| value),
            package: package.as_ref().map_or(std::ptr::null(), |value| value.as_ptr()),
            package_length: package.as_ref().map_or(0, |value| value.len()), package_present: package.is_some(),
            icon: icon.as_ref().map_or(std::ptr::null(), |value| value), icon_level, visible, number,
            content_description: description.as_ref().map_or(std::ptr::null(), |value| value) };
        let failure = receive(context, &view);
        if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original visible field write, without changing the Icon or reconstructing the descriptor.
/// # Safety
/// value is a live original StatusBarIcon.
// API: F:com.android.internal.statusbar.StatusBarIcon#visible
#[no_mangle]
pub unsafe extern "C" fn native_status_bar_icon_sdk_set_visible(value: *const Reference, visible: bool)
    -> *mut c_void {
    value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure).and_then(original)
        .map(|value| value.set_visible(visible)).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original visible field read; no other field is copied or dereferenced.
/// # Safety
/// value is live and output is aligned writable bool storage.
// API: F:com.android.internal.statusbar.StatusBarIcon#visible
#[no_mangle]
pub unsafe extern "C" fn native_status_bar_icon_sdk_visible(value: *const Reference, output: *mut bool)
    -> *mut c_void {
    match value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure).and_then(original) {
        Ok(value) => { output.write(value.visible()); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}

/// Original descriptor clone, with a new allocation and constructor repair semantics.
/// # Safety
/// value and output are live for this synchronous call.
// API: M:com.android.internal.statusbar.StatusBarIcon#clone()
#[no_mangle]
pub unsafe extern "C" fn native_status_bar_icon_sdk_copy(value: *const Reference, output: *mut Reference)
    -> *mut c_void {
    let result = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(original).and_then(|value| value.copy());
    match result {
        Ok(value) => { output.write(reference(value)); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}

/// Original toString, including null-user failure and the Icon's actual description.
/// # Safety
/// value and receive remain live; text is borrowed during receive only.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_status_bar_icon_sdk_description(value: *const Reference,
    context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void)
    -> *mut c_void {
    let result = (|| {
        let value = original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let text = value.description()?;
        let failure = receive(context, text.as_ptr(), text.len());
        if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

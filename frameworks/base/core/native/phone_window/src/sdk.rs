// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/policy/PhoneWindow.java
// Copyright (C) 2006 The Android Open Source Project

//! Public Window API transport for this original PhoneWindow, with main-local retirement.
use super::{PhoneWindow, SystemBackCallbackReference};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::{MainQueueLocalBinding, MainQueueLocalLease};
use std::{ffi::c_void, sync::Arc};
mod launcher;

struct SdkLease {
    phone: MainQueueLocalLease<PhoneWindow>,
    _window: crate::native_window::WindowReference,
    _back_callbacks: Vec<SystemBackCallbackReference>,
}
impl PhoneWindow {
    /// Paired metadata at the original getWindow return. The member is an inward
    /// weak edge to this exact PhoneWindow, like every other inward binding: an APP
    /// field (e.g. SystemUiController.mWindow) may sit anywhere in this Window's own
    /// View tree without retaining it. Active use roots it through `root_member`.
    /// # Safety
    /// Same published main owner and actual Activity component through the return.
    pub unsafe fn sdk_view(phone: &MainQueueLocalLease<Self>)
        -> Result<crate::native_window::sdk_abi::WindowSdkView, CallbackFailure> {
        let object = Self::sdk_reference(phone)?;
        let member = unsafe { Reference::from_raw_parts(
            Arc::into_raw(Arc::new(phone.inward_binding())).cast(),
            retain_member, release_member,
        ) };
        Ok(unsafe { crate::native_window::sdk_abi::WindowSdkView::from_owner_parts(
            member, root_member, object) })
    }
    /// Record's original inward Window member aliases the same allocation without
    /// retaining the escaping Window lease's Context/ActivityConfigCallback roots.
    /// An active call must separately keep `sdk_reference(&binding)` alive.
    /// # Safety
    /// reference is a live, owner-issued Window SDK lease on its original main queue.
    /// The returned member may only be accessed on that owner; it is not an outward
    /// lifetime for a Window or permission to release its Activity before active use.
    pub unsafe fn binding_from_sdk_reference(reference: &Reference)
        -> Result<MainQueueLocalLease<Self>, CallbackFailure> {
        Ok(lease(reference)?.phone.clone())
    }

    /// Escaping getWindow result roots the original Window/Context/component/image.
    /// # Safety
    /// Called on this actual Activity's published main queue; later reads remain there.
    pub unsafe fn sdk_reference(phone: &MainQueueLocalLease<Self>) -> Result<Reference, CallbackFailure> {
        let owner = phone.borrow_on_owner();
        let window = owner.retained_window()?;
        let callbacks = owner.back_dispatcher.retained_callbacks()?;
        let lease = Arc::new(SdkLease { phone: phone.clone(), _window: window, _back_callbacks: callbacks });
        Ok(unsafe { Reference::from_class_parts(Arc::into_raw(lease).cast(), retain, release, REFERENCE_CLASS.identity()) })
    }
}

// API: M:android.app.Activity#getWindow()
unsafe extern "C" fn retain_member(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<MainQueueLocalBinding<PhoneWindow>>());
}
// API: M:android.app.Activity#getWindow()
unsafe extern "C" fn release_member(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<MainQueueLocalBinding<PhoneWindow>>()));
}
// API: M:android.app.Activity#getWindow()
unsafe extern "C" fn root_member(data: *const c_void, output: *mut Reference) -> *mut c_void {
    let phone = (*data.cast::<MainQueueLocalBinding<PhoneWindow>>()).rooted()
        .ok_or_else(|| CallbackFailure::new(super::ReleasedPhoneWindowOwner));
    match phone.and_then(|phone| PhoneWindow::sdk_reference(&phone)) {
        Ok(window) => { output.write(window); std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

// API: M:android.app.Activity#getWindow()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<SdkLease>());
}
// API: M:android.app.Activity#getWindow()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<SdkLease>()));
}
unsafe fn receiver<'a>(reference: *const Reference) -> Result<&'a PhoneWindow, CallbackFailure> {
    let reference = reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Ok(lease(reference)?.phone.borrow_on_owner())
}

unsafe fn lease(reference: &Reference) -> Result<&SdkLease, CallbackFailure> {
    // Only original owner-issued valid SDK data can carry these resident operations.
    if !reference.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(InvalidWindowReference));
    }
    Ok(&*reference.as_ptr().cast::<SdkLease>())
}

/// Same actual PhoneWindow virtual, using the original uninitialized-field default.
/// # Safety
/// Same original Window/main owner and writable output through return.
// API: M:android.view.Window#getTransitionBackgroundFadeDuration()
#[no_mangle]
pub unsafe extern "C" fn native_window_sdk_transition_background_fade_duration(
    reference:*const Reference,output:*mut i64)->*mut c_void{
    let result=(||{
        let window=receiver(reference)?;
        let value=window.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .background_fade_duration_millis;
        output.write(if value<0{300}else{value});
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Same PhoneWindow.getDecorView, not a second Decor or a foreign Rust layout.
/// # Safety
/// reference is this getter's live SDK lease on its original main owner; output is
/// writable uninitialized storage. Only success transfers the owned View result.
// API: M:android.view.Window#getDecorView()
#[no_mangle]
pub unsafe extern "C" fn native_window_sdk_get_decor_view(reference: *const Reference,
    output: *mut crate::native_view::object_abi::Object) -> *mut c_void {
    match receiver(reference).and_then(|window| window.get_decor_view()) {
        Ok(view) => {
            output.write(crate::native_view::object_owner::result(view));
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Original flags mutation and synchronous Window.Callback over the same attributes.
/// # Safety
/// reference remains live on its actual main owner through the installed APP callback.
// API: M:android.view.Window#addFlags(int)
#[no_mangle]
pub unsafe extern "C" fn native_window_sdk_add_flags(reference: *const Reference, flags: i32)
    -> *mut c_void {
    receiver(reference).and_then(|window| window.window().add_flags(flags))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The Window and its actual MAIN owner remain live throughout the callback.
// API: M:android.view.Window#clearFlags(int)
#[no_mangle]
pub unsafe extern "C" fn native_window_sdk_clear_flags(reference: *const Reference, flags: i32)
    -> *mut c_void {
    receiver(reference).and_then(|window| window.window().set_flags(0, flags))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original Window.setDecorFitsSystemWindows on this same PhoneWindow.
/// # Safety
/// reference remains live on its actual main owner through any insets-listener update.
// API: M:android.view.Window#setDecorFitsSystemWindows(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_window_sdk_set_decor_fits_system_windows(
    reference: *const Reference, decor_fits: bool,
) -> *mut c_void {
    receiver(reference).and_then(|window| window.set_decor_fits_system_windows(decor_fits))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original Window.setStatusBarColor on this same PhoneWindow.
/// # Safety
/// reference remains live on its actual main owner through decor and task-description updates.
// API: M:android.view.Window#setStatusBarColor(int)
#[no_mangle]
pub unsafe extern "C" fn native_window_sdk_set_status_bar_color(
    reference: *const Reference, color: i32,
) -> *mut c_void {
    receiver(reference).and_then(|window| window.set_status_bar_color(color))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original Window.setNavigationBarColor on this same PhoneWindow.
/// # Safety
/// reference remains live on its actual main owner through decor and task-description updates.
// API: M:android.view.Window#setNavigationBarColor(int)
#[no_mangle]
pub unsafe extern "C" fn native_window_sdk_set_navigation_bar_color(
    reference: *const Reference, color: i32,
) -> *mut c_void {
    receiver(reference).and_then(|window| window.set_navigation_bar_color(color))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

#[derive(Debug)]
struct InvalidWindowReference;
impl std::fmt::Display for InvalidWindowReference {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Window API received a foreign SDK object")
    }
}
impl std::error::Error for InvalidWindowReference {}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/Window.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless public Window SDK; no PhoneWindow, Context or main queue state is linked here.

#[cfg(not(native_framework_libcore))]
extern crate self as native_window_client;

use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
#[cfg(not(native_framework_libcore))]
#[path = "sdk_abi.rs"]
mod abi;
#[cfg(native_framework_libcore)]
use crate::native_window::sdk_abi as abi;
pub use abi::WindowSdkView;
#[path="launcher_client.rs"]
mod launcher;

extern "C" {
    fn native_window_sdk_get_decor_view(window: *const Reference,
        output: *mut native_view_client::ViewObjectResult) -> *mut c_void;
    fn native_window_sdk_add_flags(window: *const Reference, flags: i32) -> *mut c_void;
    fn native_window_sdk_clear_flags(window: *const Reference, flags: i32) -> *mut c_void;
    fn native_window_sdk_set_decor_fits_system_windows(window: *const Reference, decor_fits: bool) -> *mut c_void;
    fn native_window_sdk_set_status_bar_color(window: *const Reference, color: i32) -> *mut c_void;
    fn native_window_sdk_set_navigation_bar_color(window: *const Reference, color: i32) -> *mut c_void;
}

/// The actual SDK Window object returned by Activity.getWindow.
#[derive(Clone)]
pub struct Window { member: Option<WindowMember>, object: Reference }
impl Window {
    /// Reads the original transition fade duration.
    pub fn transition_background_fade_duration(&self)->Result<i64,CallbackFailure> {
        extern "C"{fn native_window_sdk_transition_background_fade_duration(
            reference:*const Reference,output:*mut i64)->*mut c_void;}
        unsafe {
            let mut output=0;
            let failure=native_window_sdk_transition_background_fade_duration(&self.object,&mut output);
            if failure.is_null(){Ok(output)}else{Err(CallbackFailure::from_owned_handle(failure))}
        }
    }
    /// # Safety
    /// reference owns the paired original Activity.getWindow SDK result.
    unsafe fn from_owned(reference: Reference) -> Self { Self { member: None, object: reference } }
    /// Retains the original Window returned by Activity.getWindow.
    pub fn from_sdk_view(view: WindowSdkView) -> Self {
        let (member, root, object) = view.into_parts();
        Self { member: Some(WindowMember { object: member, root }), object }
    }
    /// Fold this original Window into its enclosing APP object's actual member.
    /// A later API call reacquires an independent Window through the member.
    pub fn into_member(self) -> Result<WindowMember, CallbackFailure> {
        self.member.ok_or_else(|| CallbackFailure::new(MissingWindowMember))
    }
    /// Borrows the same paired Window lease; this does not create another Window.
    pub fn as_reference(&self) -> &Reference { &self.object }
    /// Retrieves the original DecorView, realizing it when necessary.
    pub fn decor_view(&self) -> Result<native_view_client::View<'static>, CallbackFailure> {
        self.decor_view_result().map(native_view_client::ViewResult::into_view)
    }
    /// Retrieves the original DecorView and its declaring class.
    pub fn decor_view_result(&self)->Result<native_view_client::ViewResult,CallbackFailure> {
        unsafe {
            let mut output=MaybeUninit::uninit();
            let failure=native_window_sdk_get_decor_view(&self.object,output.as_mut_ptr());
            if failure.is_null(){Ok(native_view_client::ViewResult::from_owned(output.assume_init()))}
            else{Err(CallbackFailure::from_owned_handle(failure))}
        }
    }
    /// Adds the original flags and dispatches window attribute changes.
    pub fn add_flags(&self, flags: i32) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_window_sdk_add_flags(&self.object, flags);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
    /// Clears the requested flags and dispatches the original window attribute change.
    pub fn clear_flags(&self, flags: i32) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_window_sdk_clear_flags(&self.object, flags);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
    /// Updates how the original decor fits its system insets.
    pub fn set_decor_fits_system_windows(&self, decor_fits: bool) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_window_sdk_set_decor_fits_system_windows(&self.object, decor_fits);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
    /// Updates the original status bar color.
    pub fn set_status_bar_color(&self, color: i32) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_window_sdk_set_status_bar_color(&self.object, color);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
    /// Updates the original navigation bar color.
    pub fn set_navigation_bar_color(&self, color: i32) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_window_sdk_set_navigation_bar_color(&self.object, color);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
}

/// Inward original Window member. No externally held Window is weakened.
#[derive(Clone)]
pub struct WindowMember {
    object: Reference,
    root: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void,
}
impl WindowMember {
    /// Same Window and its original Context/component/image for an active API use.
    pub fn rooted(&self) -> Result<Window, CallbackFailure> {
        if !native_handler_runtime::Looper::is_current_main_thread() {
            return Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread));
        }
        let mut output = MaybeUninit::uninit();
        unsafe {
            let failure = (self.root)(self.object.as_ptr(), output.as_mut_ptr());
            if failure.is_null() { Ok(Window::from_owned(output.assume_init())) }
            else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
}
#[derive(Debug)]
struct MissingWindowMember;
impl std::fmt::Display for MissingWindowMember {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Window was not returned with its original allocating-owner member metadata")
    }
}
impl std::error::Error for MissingWindowMember {}

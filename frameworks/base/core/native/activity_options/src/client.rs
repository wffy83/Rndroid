// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityOptions.java
// Copyright (C) 2012 The Android Open Source Project

//! Stateless APP client for the original shared ActivityOptions owner.
use std::{ffi::c_void, ptr::NonNull};

extern "C" {
    fn native_activity_options_new() -> *mut c_void;
    fn native_activity_options_set_splash_screen_style(handle: *mut c_void, style: i32);
    fn native_activity_options_set_launch_display_id(handle: *mut c_void, display_id: i32);
    fn native_activity_options_release(handle: *mut c_void);
}

/// Owns one original ActivityOptions; future setters belong in that shared owner.
pub struct ActivityOptions(NonNull<c_void>);
unsafe impl Send for ActivityOptions {}
impl ActivityOptions {
    /// Original factory; no Alarm-specific defaults.
    pub fn make_basic() -> Self {
        Self(NonNull::new(unsafe { native_activity_options_new() }).expect("ActivityOptions"))
    }
    /// Original ActivityOptions.setSplashScreenStyle on the same options object.
    pub fn set_splash_screen_style(&mut self, style: i32) -> &mut Self {
        unsafe { native_activity_options_set_splash_screen_style(self.0.as_ptr(), style); }
        self
    }
    /// Stores the selected WMS Display ID on the same options instance.
    pub fn set_launch_display_id(&mut self, display_id: i32) {
        unsafe { native_activity_options_set_launch_display_id(self.0.as_ptr(), display_id) };
    }
}

impl Drop for ActivityOptions {
    fn drop(&mut self) {
        unsafe {
            native_activity_options_release(self.0.as_ptr());
        }
    }
}

#[cfg(target_os = "android")]
impl ActivityOptions {
    /// Original two-argument constructor, retaining both actual animation endpoints.
    pub fn make_remote_animation(adapter: Option<&native_remote_animation_client::RemoteAnimationAdapter>,
        transition: Option<&native_remote_transition_client::RemoteTransition>)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        use native_application_abi::Reference;
        extern "C" {
            fn native_activity_options_make_remote_animation(adapter: *const Reference,
                transition: *const Reference, output: *mut *mut c_void) -> *mut c_void;
        }
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_activity_options_make_remote_animation(
            adapter.map_or(std::ptr::null(), |adapter| adapter.as_reference()),
            transition.map_or(std::ptr::null(), |transition| transition.as_reference()),
            output.as_mut_ptr()) };
        if !failure.is_null() {
            return Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) });
        }
        Ok(Self(NonNull::new(unsafe { output.assume_init() }).expect("ActivityOptions")))
    }

    /// Writes the original ActivityOptions fields into one new Bundle per invocation.
    pub fn to_bundle(&self) -> Result<native_bundle_object_client::Bundle, native_handler_runtime::CallbackFailure> {
        extern "C" {
            fn native_activity_options_to_bundle(handle: *const c_void, output: *mut *const c_void) -> *mut c_void;
        }
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_activity_options_to_bundle(self.0.as_ptr(), output.as_mut_ptr()) };
        if !failure.is_null() {
            return Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) });
        }
        Ok(unsafe { native_bundle_object_client::Bundle::from_owned(output.assume_init()) })
    }
}

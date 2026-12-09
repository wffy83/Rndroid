// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/ViewGroupOverlay.java
//   Copyright (C) 2013 The Android Open Source Project
// frameworks/base/core/java/android/view/ViewOverlay.java
//   Copyright (C) 2013 The Android Open Source Project

//! Safe owner-local references to the Framework's overlay objects.
#![deny(unsafe_op_in_unsafe_fn)]

use crate::View;
use native_application_abi::Reference;
use native_drawable_client::Drawable;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};

/// Owned reference to the actual host's ViewOverlay, on the host's Looper.
pub struct ViewOverlay {
    original: Reference,
    group: bool,
}

/// ViewGroupOverlay class capability borrowed from the original overlay.
pub struct ViewGroupOverlay<'a>(&'a ViewOverlay);

impl View<'_> {
    /// Returns this View's original overlay, creating it on its Looper as needed.
    pub fn overlay(&self) -> Result<ViewOverlay, CallbackFailure> {
        let mut group = false;
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_view_sdk_get_overlay(
                self.as_reference(),
                &mut group,
                output.as_mut_ptr(),
            ))?;
            Ok(ViewOverlay {
                original: output.assume_init(),
                group,
            })
        }
    }
}

impl ViewOverlay {
    /// Borrows the group operation when this overlay belongs to a ViewGroup.
    pub fn as_group(&self) -> Option<ViewGroupOverlay<'_>> {
        self.group.then_some(ViewGroupOverlay(self))
    }

    /// Adds a Drawable whose bounds are relative to this overlay's host.
    pub fn add_drawable(&self, drawable: &Drawable) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_view_overlay_sdk_drawable(&self.original, drawable.as_reference(), true)
        })
    }

    /// Removes a Drawable from the same overlay.
    pub fn remove_drawable(&self, drawable: &Drawable) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_view_overlay_sdk_drawable(&self.original, drawable.as_reference(), false)
        })
    }

    /// Clears all Views and Drawables in this overlay.
    pub fn clear(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_view_overlay_sdk_clear(&self.original) })
    }
}

impl ViewGroupOverlay<'_> {
    /// Moves the child into the original overlay with its absolute bounds.
    pub fn add_view(&self, child: &View<'_>) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_view_group_overlay_sdk_child(&self.0.original, child.as_reference(), true)
        })
    }

    /// Removes a child from the same overlay and releases its parent relation.
    pub fn remove_view(&self, child: &View<'_>) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_view_group_overlay_sdk_child(&self.0.original, child.as_reference(), false)
        })
    }
}

fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}

extern "C" {
    fn native_view_sdk_get_overlay(
        view: *const Reference,
        group: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_view_overlay_sdk_drawable(
        overlay: &Reference,
        drawable: *const Reference,
        add: bool,
    ) -> *mut c_void;
    fn native_view_group_overlay_sdk_child(
        overlay: &Reference,
        child: *const Reference,
        add: bool,
    ) -> *mut c_void;
    fn native_view_overlay_sdk_clear(overlay: &Reference) -> *mut c_void;
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Icon.java
// Copyright (C) 2015 The Android Open Source Project

//! Stateless Icon SDK. Allocation and fields remain in the Framework Icon owner.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_icon_sdk;

use native_application_abi::{Context, Reference};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C" {
    fn native_icon_sdk_create_resource(
        context: *const Context,
        id: i32,
        output: *mut Reference,
    ) -> *mut c_void;
}
/// Original Framework Icon allocation with its resource, Bitmap or encoded image.
#[derive(Clone)]
pub struct Icon(Reference);
impl Icon {
    /// Creates an Icon from an encoded byte range. Validation of the offset and length happens when the Icon loads or parcels the data.
    pub fn create_data(bytes: Option<&[u8]>, offset: i32, length: i32) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_icon_sdk_create_data(bytes: *const u8, size: usize, offset: i32,
            length: i32, output: *mut Reference) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        let (bytes, size) = bytes.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
        result(unsafe { native_icon_sdk_create_data(bytes, size, offset, length, output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }

    /// Creates a regular Icon whose source is opened through its uri when loaded.
    pub fn create_content_uri(uri: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        Self::create_uri(uri, false)
    }

    /// Creates an adaptive Bitmap Icon whose source is opened through its uri when loaded.
    pub fn create_adaptive_bitmap_content_uri(uri: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        Self::create_uri(uri, true)
    }

    fn create_uri(uri: Option<&[u16]>, adaptive: bool) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_icon_sdk_create_uri(uri: *const u16, size: usize,
            adaptive: bool, output: *mut Reference) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        let (uri, size) = uri.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
        result(unsafe { native_icon_sdk_create_uri(uri, size, adaptive, output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }

    /// Loads a fresh Drawable through the Icon user's actual PackageManager and Resources.
    pub fn load_drawable_as_user(&self, context: &Context, user: i32)
        -> Result<Option<native_drawable_client::Drawable>, CallbackFailure> {
        extern "C" {
            fn native_icon_sdk_load_drawable_as_user(icon: *const Reference, context: *const c_void,
                user: i32, present: *mut bool, output: *mut native_drawable_client::class_abi::DrawableValue) -> *mut c_void;
        }
        self.receive_drawable(|present, output| unsafe {
            native_icon_sdk_load_drawable_as_user(&self.0, context.object.as_ptr(), user, present, output)
        })
    }

    /// Loads the original Icon on the given Context, preserving the owner's nullable result.
    pub fn load_drawable(&self, context: &Context)
        -> Result<Option<native_drawable_client::Drawable>, CallbackFailure> {
        extern "C" {
            fn native_icon_sdk_load_drawable(icon: *const Reference, context: *const c_void,
                present: *mut bool, output: *mut native_drawable_client::class_abi::DrawableValue) -> *mut c_void;
        }
        self.receive_drawable(|present, output| unsafe {
            native_icon_sdk_load_drawable(&self.0, context.object.as_ptr(), present, output)
        })
    }

    fn receive_drawable(&self, load: impl FnOnce(*mut bool, *mut native_drawable_client::class_abi::DrawableValue) -> *mut c_void)
        -> Result<Option<native_drawable_client::Drawable>, CallbackFailure> {
        let mut present = false;
        let mut output = std::mem::MaybeUninit::uninit();
        result(load(&mut present, output.as_mut_ptr()))?;
        Ok(present.then(|| unsafe { native_drawable_client::Drawable::from_value(output.assume_init()) }))
    }

    /// Original package-name overload. An empty package is preserved for the
    /// StatusBarIcon constructor's original resource-package repair.
    pub fn create_resource_package(package: Option<&[u16]>, id: i32) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_icon_sdk_create_resource_package(package: *const u16,
            length: usize, present: bool, id: i32, output: *mut Reference) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe { native_icon_sdk_create_resource_package(
            package.map_or(std::ptr::null(), <[u16]>::as_ptr), package.map_or(0, <[u16]>::len),
            package.is_some(), id, output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Original getType, read from this same allocating Icon.
    pub fn kind(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_icon_sdk_type(value: *const Reference, output: *mut i32) -> *mut c_void; }
        let mut output = 0;
        result(unsafe { native_icon_sdk_type(&self.0, &mut output) })?;
        Ok(output)
    }
    /// Original getResId, preserving the owner's type check and error.
    pub fn resource_id(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_icon_sdk_resource_id(value: *const Reference, output: *mut i32) -> *mut c_void; }
        let mut output = 0;
        result(unsafe { native_icon_sdk_resource_id(&self.0, &mut output) })?;
        Ok(output)
    }
    /// Original resource-package contents, preserving even a null value read from Parcel.
    pub fn resource_package(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        extern "C" { fn native_icon_sdk_resource_package(value: *const Reference,
            present: *mut bool, context: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void) -> *mut c_void; }
        let mut output = Vec::new();
        let mut present = false;
        result(unsafe { native_icon_sdk_resource_package(&self.0, &mut present,
            (&mut output as *mut Vec<u16>).cast(), receive_text) })?;
        Ok(present.then_some(output))
    }
    /// Original Icon.toString, evaluated in the allocating Framework owner.
    pub fn description(&self) -> Result<Vec<u16>, CallbackFailure> {
        extern "C" { fn native_icon_sdk_description(value: *const Reference, context: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void) -> *mut c_void; }
        let mut output = Vec::new();
        result(unsafe { native_icon_sdk_description(&self.0,
            (&mut output as *mut Vec<u16>).cast(), receive_text) })?;
        Ok(output)
    }
    /// Adopts one original Icon reference returned by another Framework API.
    /// # Safety
    /// reference is constructor-issued by the actual same-version Icon owner.
    pub unsafe fn from_owned_reference(reference: Reference) -> Self { Self(reference) }
    /// Original nullable Context overload; no Resources lookup or Drawable inflation.
    pub fn create_resource(context: Option<&Context>, id: i32) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe {
            native_icon_sdk_create_resource(
                context.map_or(std::ptr::null(), |context| context),
                id,
                output.as_mut_ptr(),
            )
        };
        if failure.is_null() {
            Ok(Self(unsafe { output.assume_init() }))
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Borrows this producer-issued original API object for RemoteAction construction.
    pub fn as_reference(&self) -> &Reference {
        &self.0
    }
}

fn result(original: *mut c_void) -> Result<(), CallbackFailure> {
    if original.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
}
// API: M:android.graphics.drawable.Icon#getResPackage(), M:java.lang.Object#toString()
unsafe extern "C" fn receive_text(context: *mut c_void, text: *const u16, length: usize) -> *mut c_void {
    let output = &mut *context.cast::<Vec<u16>>();
    if output.try_reserve_exact(length).is_err() {
        return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
    }
    if length != 0 { output.extend_from_slice(std::slice::from_raw_parts(text, length)); }
    std::ptr::null_mut()
}

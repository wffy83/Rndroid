// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Typeface.java
// Copyright (C) 2006 The Android Open Source Project

//! Typeface SDK leases to the original process-shared Framework Typeface owner.
#![deny(warnings)]
#![deny(missing_docs)]

use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::mem::MaybeUninit;

extern "C" {
    fn native_graphics_typeface_create_named(
        family: *const u16,
        length: usize,
        present: bool,
        style: i32,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_graphics_typeface_create_relative(
        base: *const Reference,
        style: i32,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_graphics_typeface_create_weighted(
        base: *const Reference,
        weight: i32,
        italic: bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_graphics_typeface_default_from_style(
        style: i32,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_graphics_typeface_get_style(typeface: *const Reference) -> i32;
    fn native_graphics_typeface_get_weight(typeface: *const Reference) -> i32;
    fn native_graphics_typeface_is_italic(typeface: *const Reference) -> bool;
}

/// One retained reference to the original immutable Typeface object, not a font-name
/// surrogate or a new Skia default. Clones preserve that object's identity and native face.
#[derive(Clone)]
pub struct Typeface {
    object: SharedReference,
}

impl Typeface {
    /// Adopts exactly one owned reference emitted by the true Typeface/getFont/Paint API.
    /// # Safety
    /// This must be an owned reference to the original Framework Typeface allocator,
    /// not another class's reference or a raw HWUI Typeface pointer. Its resident
    /// retain/release callbacks must remain callable for the reference's entire lifetime.
    pub unsafe fn from_owned_reference(object: Reference) -> Self {
        Self { object: SharedReference::from_owned(object) }
    }

    /// Borrows the same opaque API object synchronously; no owner layout is exposed.
    pub fn as_reference(&self) -> &Reference {
        self.object.as_reference()
    }

    /// Original Typeface.create(family, style), preserving null versus empty UTF-16.
    pub fn create(family: Option<&[u16]>, style: i32) -> Result<Self, CallbackFailure> {
        let (pointer, length, present) = family.map_or((std::ptr::null(), 0, false), |value| {
            (value.as_ptr(), value.len(), true)
        });
        let mut output = MaybeUninit::uninit();
        // SAFETY: The name is borrowed synchronously; success emits one owned Typeface.
        let failure = unsafe {
            native_graphics_typeface_create_named(
                pointer,
                length,
                present,
                style,
                output.as_mut_ptr(),
            )
        };
        unsafe { Self::receive(failure, output) }
    }

    /// Original Typeface.create(Typeface, style), including the real owner style cache.
    pub fn create_from_typeface(base: Option<&Self>, style: i32) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let pointer = base.map_or(std::ptr::null(), |value| value.as_reference());
        // SAFETY: The nullable original base is retained for the whole synchronous call.
        let failure = unsafe {
            native_graphics_typeface_create_relative(pointer, style, output.as_mut_ptr())
        };
        unsafe { Self::receive(failure, output) }
    }

    /// Original exact-weight/italic overload; the original owner validates and caches it.
    pub fn create_with_weight(
        base: Option<&Self>,
        weight: i32,
        italic: bool,
    ) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let pointer = base.map_or(std::ptr::null(), |value| value.as_reference());
        // SAFETY: The original base is retained and output is written only on success.
        let failure = unsafe {
            native_graphics_typeface_create_weighted(pointer, weight, italic, output.as_mut_ptr())
        };
        unsafe { Self::receive(failure, output) }
    }

    /// Reads the original shared sDefaults entry through Typeface.defaultFromStyle.
    pub fn default_from_style(style: i32) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        // SAFETY: Success transfers one original shared-owner reference; errors write none.
        let failure =
            unsafe { native_graphics_typeface_default_from_style(style, output.as_mut_ptr()) };
        unsafe { Self::receive(failure, output) }
    }

    /// Reads the same object's original mStyle, not a style guessed from its family name.
    pub fn style(&self) -> i32 {
        // SAFETY: This original immutable Typeface lease lives throughout the call.
        unsafe { native_graphics_typeface_get_style(self.as_reference()) }
    }

    /// Reads the same object's actual weight captured from its original native face.
    pub fn weight(&self) -> i32 {
        // SAFETY: This original immutable Typeface lease lives throughout the call.
        unsafe { native_graphics_typeface_get_weight(self.as_reference()) }
    }

    /// Original Typeface.isItalic on this same object.
    pub fn is_italic(&self) -> bool {
        // SAFETY: This original immutable Typeface lease lives throughout the call.
        unsafe { native_graphics_typeface_is_italic(self.as_reference()) }
    }

    /// Java object identity for Paint/TextView's original `!=` guard, not Typeface.equals.
    /// Both references originate from this class's unique allocating owner.
    pub fn same_instance(&self, other: &Self) -> bool {
        std::ptr::eq(self.object.as_ptr(), other.object.as_ptr())
    }

    unsafe fn receive(
        failure: *mut c_void,
        output: MaybeUninit<Reference>,
    ) -> Result<Self, CallbackFailure> {
        if failure.is_null() {
            // The API's successful result is non-null and transfers one owned reference.
            Ok(Self::from_owned_reference(output.assume_init()))
        } else {
            // The same failure transfers to the caller; unwritten output is never inspected.
            Err(CallbackFailure::from_owned_handle(failure))
        }
    }
}

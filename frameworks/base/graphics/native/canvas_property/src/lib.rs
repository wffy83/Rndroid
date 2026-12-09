// Copyright (C) 2014 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original CanvasProperty: a retained HWUI VirtualLightRefBase container.
//! The property stores the native copied value, not another Paint or animation.

#[cfg(not(native_framework_libcore))]
extern crate self as native_canvas_property;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_paint;

use crate::native_graphics_paint::Paint;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, marker::PhantomData, ptr::NonNull};

extern "C" {
    // ABI-INTEROP: CanvasPropertyPrimitive
    fn native_hwui_canvas_property_create_float(value: f32) -> *mut c_void;
    // ABI-INTEROP: CanvasPropertyPaint
    fn native_hwui_canvas_property_create_paint(paint: *const c_void) -> *mut c_void;
    // ABI-INTEROP: VirtualLightRefBase
    fn native_hwui_canvas_property_release(property: *mut c_void);
}

/// The same original CanvasProperty<T> native container. Its Rust type marker
/// preserves Float/Paint argument distinctions without retaining the source value.
pub struct CanvasProperty<T> {
    native: NonNull<c_void>,
    kind: PhantomData<fn() -> T>,
}
// Original VirtualLightRefBase refcount crosses renderer threads. This type
// exposes no Rust alias of its mutable value; native consumers retain it there.
unsafe impl<T> Send for CanvasProperty<T> {}
unsafe impl<T> Sync for CanvasProperty<T> {}
impl<T> Drop for CanvasProperty<T> {
    fn drop(&mut self) {
        // One native strong reference was acquired by the allocating language
        // edge, exactly like the original VirtualRefBasePtr constructor.
        unsafe { native_hwui_canvas_property_release(self.native.as_ptr()); }
    }
}
impl CanvasProperty<f32> {
    /// Original createFloat, with a fresh mature primitive container.
    pub fn create_float(value: f32) -> Self {
        let native = unsafe { native_hwui_canvas_property_create_float(value) };
        Self { native: NonNull::new(native).expect("original CanvasPropertyPrimitive new"),
            kind: PhantomData }
    }
}
impl PaintProperty {
    /// Original createPaint evaluates the SAME Paint.getNativeInstance before
    /// allocating the native copied SkPaint value. A null Paint dereferences here.
    /// # Safety
    /// The original Paint/source is retained and serialized through its native borrow.
    pub unsafe fn create_paint(paint: Option<&mut Paint>) -> Result<Self, CallbackFailure> {
        let paint = paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let native_paint = crate::native_graphics_paint::borrow_native(paint.as_native_handle())?;
        let native = native_hwui_canvas_property_create_paint(native_paint.as_ptr());
        Ok(Self {
            property: CanvasProperty {
                native: NonNull::new(native).expect("original CanvasPropertyPaint new"),
                kind: PhantomData,
            },
            #[cfg(native_framework_libcore)]
            bitmaps: native_paint.shader_bitmaps().to_vec(),
        })
    }

    /// Borrows the native container retained by the recording command.
    /// # Safety
    /// The renderer must retain the property if the pointer escapes.
    pub unsafe fn native_handle(&self) -> *mut c_void { self.property.native_handle() }

    #[cfg(native_framework_libcore)]
    pub(crate) fn bitmap_inputs(&self) -> &[std::sync::Arc<crate::native_bitmap::Bitmap>] {
        &self.bitmaps
    }
}
impl<T> CanvasProperty<T> {
    /// Original getNativeContainer, borrowed under this actual property lease.
    /// # Safety
    /// The renderer must retain the original VirtualLightRefBase if this pointer escapes.
    pub unsafe fn native_handle(&self) -> *mut c_void { self.native.as_ptr() }
}

/// Original Float CanvasProperty parameter type.
pub type FloatProperty = CanvasProperty<f32>;
/// Original Paint CanvasProperty and the bitmap sources sampled by its captured Paint.
pub struct PaintProperty {
    property: CanvasProperty<Paint>,
    #[cfg(native_framework_libcore)]
    bitmaps: Vec<std::sync::Arc<crate::native_bitmap::Bitmap>>,
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Canvas.java
// Copyright (C) 2006 The Android Open Source Project

//! Same Canvas API receiver and its original concrete-class method table.
//! No Canvas/SkCanvas state, engine, code owner or class registry is placed here.
use native_application_abi::Reference;
use std::ffi::c_void;

/// Original actual Canvas argument. Its reference keeps the SAME raster or pooled
/// recording object alive; this is never a wrapped pointer to a stack borrow.
#[repr(C)]
#[derive(Clone)]
pub struct Canvas {
    object: Reference,
    operations: &'static Operations,
}

impl Canvas {
    /// Transfers the real Canvas owner lease and its concrete dispatch.
    ///
    /// # Safety
    /// The reference and operations must belong to the same original Canvas
    /// issuer. Both must remain valid through the final reference release.
    pub unsafe fn from_owner_parts(object: Reference, operations: &'static Operations) -> Self {
        Self { object, operations }
    }

    /// The original Canvas/code lease, borrowed through this SDK handle.
    pub fn as_reference(&self) -> &Reference {
        &self.object
    }

    /// The dispatch table supplied by this same Canvas issuer.
    pub fn operations(&self) -> &'static Operations {
        self.operations
    }

    /// Transfers the existing lease and its dispatch without retaining again.
    pub fn into_parts(self) -> (Reference, &'static Operations) {
        (self.object, self.operations)
    }
}

/// Only methods reached by the Home View/Drawable drawing component.
/// Every slot is an original Android API, not a generic owner RPC or raw-peer getter.
#[repr(C)]
pub struct Operations {
    /// Canvas.save returns the original stack count.
    pub save: unsafe extern "C" fn(*const Reference, *mut i32) -> *mut c_void,
    /// Canvas.restoreToCount uses this same stack and compatibility policy.
    pub restore_to_count: unsafe extern "C" fn(*const Reference, i32) -> *mut c_void,
    /// Canvas.translate on the current original device/recording stack.
    pub translate: unsafe extern "C" fn(*const Reference, f32, f32) -> *mut c_void,
    /// Canvas.scale on that same stack.
    pub scale: unsafe extern "C" fn(*const Reference, f32, f32) -> *mut c_void,
    /// Original Canvas.drawColor(int), with SRC_OVER and original pending failure.
    pub draw_color: unsafe extern "C" fn(*const Reference, u32) -> *mut c_void,
    /// Canvas.isHardwareAccelerated, using the actual concrete receiver.
    pub hardware: unsafe extern "C" fn(*const Reference, *mut bool) -> *mut c_void,
    /// Canvas.setDrawFilter, preserving its same nullable original argument.
    pub set_draw_filter: unsafe extern "C" fn(*const Reference, *const Reference) -> *mut c_void,
}

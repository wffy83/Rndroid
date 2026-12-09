// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/ColorFilter.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ColorFilter lazy native realization in the shared graphics owner.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_color_filter;

use std::{ffi::c_void, ptr::NonNull, sync::{Arc, Mutex}};
/// Original API capability issuance; immutable object fields remain here.
pub mod sdk;

#[derive(Debug)]
struct NativeFilter(NonNull<c_void>);
// The immutable original SkColorFilter uses atomic native reference counting.
unsafe impl Send for NativeFilter {}
impl Drop for NativeFilter {
    fn drop(&mut self) { unsafe { native_hwui_color_filter_release(self.0.as_ptr()); } }
}
#[derive(Debug)]
enum Kind { Blend { color:u32,mode:i32 }, PorterDuff { color:u32,mode:i32 } }
#[derive(Debug)]
struct LazyFilter { kind:Kind,native:Mutex<Option<NativeFilter>> }
impl LazyFilter {
    fn native_instance(&self) -> *mut c_void {
        let mut native = self.native.lock().unwrap_or_else(|e| e.into_inner());
        // Original null/no-op create results are NOT memoized as initialized:
        // getNativeInstance retries whenever mNativeInstance is still zero.
        if native.is_none() {
            let (Kind::Blend{color,mode}|Kind::PorterDuff{color,mode})=&self.kind;
            *native = NonNull::new(unsafe { native_hwui_color_filter_create_blend(*color, *mode) })
                .map(NativeFilter);
        }
        native.as_ref().map_or(std::ptr::null_mut(), |filter| filter.0.as_ptr())
    }
}

/// Immutable blend-filter parameters; clones retain the same original filter allocation.
/// Construction alone does not allocate its lazy SkColorFilter.
#[derive(Clone, Debug)]
pub struct BlendModeColorFilter {
    native: Arc<LazyFilter>,
}

/// PorterDuffColorFilter's independent constructor state, before lazy native realization.
#[derive(Clone, Debug)]
pub struct PorterDuffColorFilter {
    native: Arc<LazyFilter>,
}
impl PorterDuffColorFilter {
    /// Retains ARGB and the original PorterDuff mode without creating a SkColorFilter.
    pub fn new(color: u32, mode: i32) -> Self {
        Self { native: Arc::new(LazyFilter { kind:Kind::PorterDuff{color,mode},native:Mutex::new(None) }) }
    }
    /// Retained tint color.
    pub fn color(&self) -> u32 {
        match self.native.kind {Kind::PorterDuff{color,..}=>color,_=>unreachable!("original subtype")}
    }
    /// Original PorterDuff mode value.
    pub fn mode(&self) -> i32 {
        match self.native.kind {Kind::PorterDuff{mode,..}=>mode,_=>unreachable!("original subtype")}
    }
    /// Lazily realizes the original native filter; the returned pointer is borrowed.
    pub fn native_instance(&self) -> *mut c_void {
        self.native.native_instance()
    }
}

impl BlendModeColorFilter {
    /// Retains an ARGB color and an Android BlendMode value (not an XML tintMode value).
    pub fn new(color: u32, mode: i32) -> Self {
        Self { native: Arc::new(LazyFilter { kind:Kind::Blend{color,mode},native:Mutex::new(None) }) }
    }

    /// The retained ARGB color, without premultiplication or conversion.
    pub fn color(&self) -> u32 {
        match self.native.kind {Kind::Blend{color,..}=>color,_=>unreachable!("original subtype")}
    }

    /// The retained BlendMode value, as used by its original Xfermode.
    pub fn mode(&self) -> i32 {
        match self.native.kind {Kind::Blend{mode,..}=>mode,_=>unreachable!("original subtype")}
    }
    /// Lazily realizes the original native filter; the returned pointer is borrowed.
    pub fn native_instance(&self) -> *mut c_void {
        self.native.native_instance()
    }
}

/// A retained original ColorFilter object, not a native Paint/renderer-owned substitute.
#[derive(Clone, Debug)]
pub enum ColorFilter {
    /// Original BlendModeColorFilter reference.
    Blend(BlendModeColorFilter),
    /// Original PorterDuffColorFilter reference.
    PorterDuff(PorterDuffColorFilter),
}
impl ColorFilter {
    /// Queries the same filter's synchronized lazy native instance.
    pub fn native_instance(&self) -> *mut c_void {
        match self { Self::Blend(filter) => filter.native_instance(),
            Self::PorterDuff(filter) => filter.native_instance() }
    }
    /// Original reference equality, independent of equal color/mode parameters.
    pub fn same_instance(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Blend(a), Self::Blend(b)) => Arc::ptr_eq(&a.native, &b.native),
            (Self::PorterDuff(a), Self::PorterDuff(b)) => Arc::ptr_eq(&a.native, &b.native),
            _ => false,
        }
    }
}
extern "C" {
    fn native_hwui_color_filter_create_blend(color: u32, mode: i32) -> *mut c_void;
    fn native_hwui_color_filter_release(filter: *mut c_void);
}

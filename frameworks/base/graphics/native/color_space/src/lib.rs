// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/ColorSpace.java
// Copyright (C) 2016 The Android Open Source Project

//! Handle to the single shared ColorSpace named palette; no client-side palette.
mod error;
pub use error::{Error, ErrorWire, Kind};
use std::ffi::c_void;

extern "C" {
    fn native_color_space_get_named(id: i32, out: *mut *const c_void) -> ErrorWire;
    fn native_color_space_from_dataspace(data: i32, out: *mut *const c_void) -> ErrorWire;
    fn native_color_space_named_id(value: *const c_void) -> i32;
}

#[derive(Clone, Copy, Debug)]
/// Immutable named value retained by the shared process palette, including its native RGB object.
pub struct NamedColorSpace {
    _value: *const c_void,
}
// The shared owner retains immutable named objects for the process lifetime.
unsafe impl Send for NamedColorSpace {}
unsafe impl Sync for NamedColorSpace {}

impl NamedColorSpace {
    /// Borrow the process-lifetime named object for a paired synchronous C ABI.
    pub fn as_raw(&self) -> *const c_void { self._value }

    /// # Safety
    /// `value` must be a named object returned by this process's shared ColorSpace owner.
    /// That owner retains the immutable object for the process lifetime.
    pub unsafe fn from_raw(value: *const c_void) -> Self {
        assert!(!value.is_null(), "non-null named ColorSpace");
        Self { _value: value }
    }

    /// Original getFromDataSpace, including null for an unknown mapping.
    pub fn from_dataspace(data: i32) -> Result<Option<Self>, Error> {
        let mut value = std::ptr::null();
        let status = unsafe { native_color_space_from_dataspace(data, &mut value) };
        unsafe { status.into_result()?; }
        Ok(if value.is_null() { None } else { Some(Self { _value: value }) })
    }

    /// Original ColorSpace.getId, read from the same retained shared value.
    pub fn id(&self) -> i32 { unsafe { native_color_space_named_id(self._value) } }

    /// Resolves an original Named ordinal after constructing the shared native palette.
    /// Retains the actual invalid-ordinal or Native-allocation exception, not an integer code.
    pub fn from_ordinal(id: i32) -> Result<Self, Error> {
        let mut value = std::ptr::null();
        let status = unsafe { native_color_space_get_named(id, &mut value) };
        unsafe { status.into_result()?; }
        Ok(Self { _value: value })
    }
}

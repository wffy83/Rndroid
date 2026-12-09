// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RegionIterator over HWUI's RgnIterPair and its private SkRegion copy.#[allow(unused_imports)] // Some consumers are feature/test gated.

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_region_iterator;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;

use native_utf16::EncodeUtf16 as _;

/// Original public API endpoints over this same iterator allocation.
pub mod sdk;
use crate::native_graphics_region_client::Region;
use native_handler_runtime::CallbackFailure;
use crate::native_rect::Rect;
use std::{ffi::c_void, ptr::NonNull};

extern "C" {
    fn native_graphics_region_iterator_create(region: *const c_void) -> *mut c_void;
    fn native_graphics_region_iterator_destroy(iterator: *mut c_void);
    fn native_graphics_region_iterator_next(iterator: *mut c_void, out_rect4: *mut i32) -> bool;
}

/// One original iterator allocation; its mature private region copy outlives the source.
pub struct RegionIterator(NonNull<c_void>);
impl RegionIterator {
    /// Original constructor with the live Region receiver used by InputWindowHandle.
    pub fn new(region: &Region) -> Self {
        Self(NonNull::new(unsafe { native_graphics_region_iterator_create(
            region.borrowed_native_handle()) }).expect("original RegionIterator allocation"))
    }
    /// Original next: reject a null Rect before visiting, and leave it unchanged at end.
    pub fn next(&mut self, output: Option<&mut Rect>) -> Result<bool, CallbackFailure> {
        let output = output.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(&
            "The Rect must be provided".to_utf16_vec())))?;
        let mut fields = [0i32; 4];
        let present = unsafe { native_graphics_region_iterator_next(self.0.as_ptr(), fields.as_mut_ptr()) };
        if present {
            output.left = fields[0]; output.top = fields[1];
            output.right = fields[2]; output.bottom = fields[3];
        }
        Ok(present)
    }
}
impl Drop for RegionIterator {
    fn drop(&mut self) { unsafe { native_graphics_region_iterator_destroy(self.0.as_ptr()); } }
}

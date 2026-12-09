// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NumberingSystem's original immutable factory result in the shared ICU module.
#![allow(missing_docs)]
pub use native_icu_resource_bundle_abi::{Failure, Span};
use std::ffi::c_void;
#[repr(C)]
pub struct View {
    /// 0 success (object null is original getInstanceByName absence);
    /// 1 original Bundle outcome, 2 original value query, 3 allocation,
    /// 4 invalid radix, 5 invalid digit string, 6 null CacheValue reset.
    pub code: i32,
    pub detail: i32,
    pub query_code: i32,
    pub source: *const c_void,
    pub object: *const c_void,
    pub name: Span,
    pub description: Span,
    pub radix: i32,
    pub algorithmic: bool,
}
extern "C" {
    /// locale is the original ULocale name, not a lossy language-tag rendering.
    pub fn native_icu_numbering_get(locale: *const u16, length: usize) -> *mut c_void;
    pub fn native_icu_numbering_by_name(name: *const u16, length: usize) -> *mut c_void;
    /// All fields/object are borrowed from the retained result until its release.
    pub fn native_icu_numbering_view(result: *const c_void, output: *mut View);
    pub fn native_icu_numbering_take_data_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_numbering_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool;
    pub fn native_icu_numbering_result_drained(result: *const c_void) -> bool;
    pub fn native_icu_numbering_result_release(result: *mut c_void) -> bool;
}

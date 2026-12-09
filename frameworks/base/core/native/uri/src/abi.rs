// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/net/Uri.java
// Copyright (C) 2007 The Android Open Source Project

//! Pure Uri reference leaf. Application/Context/Resolver/Handler Rust layouts
//! and their dependencies never occur in these capability declarations.
use std::ffi::c_void;

/// One owned lease in the allocating Android owner's reference operations.
#[repr(C)]
pub struct Reference {
    /// Same original object, never an APP-readable private Rust layout.
    pub data: *const c_void,
    /// Retains that same allocation.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Releases one lease in its allocating owner.
    pub release: unsafe extern "C" fn(*const c_void),
}
impl Clone for Reference {
    fn clone(&self) -> Self {
        unsafe { (self.retain)(self.data) };
        Self { data: self.data, retain: self.retain, release: self.release }
    }
}
impl Drop for Reference { fn drop(&mut self) { unsafe { (self.release)(self.data) } } }
/// Synchronous nullable Java String argument; null differs from present empty.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    /// Borrowed UTF-16 units, readable only during the call.
    pub data: *const u16,
    /// Number of units when present.
    pub length: usize,
    /// Original nullable argument's presence.
    pub present: bool,
}
impl Text {
    /// Borrows the original nullable UTF-16 input.
    pub fn new(value: Option<&[u16]>) -> Self {
        value.map_or(Self { data: std::ptr::null(), length: 0, present: false },
            |value| Self { data: value.as_ptr(), length: value.len(), present: true })
    }
    /// # Safety
    /// Every present span is readable for the synchronous operation.
    pub unsafe fn borrowed<'a>(&self) -> Option<&'a [u16]> {
        self.present.then(|| if self.length == 0 { &[] }
            else { std::slice::from_raw_parts(self.data, self.length) })
    }
}
/// Returned immutable String held by the same allocating owner's reference.
#[repr(C)]
pub struct TextValue {
    /// Retention of the returned String's allocation.
    pub object: Reference,
    /// Units borrowed while this returned reference is live.
    pub text: Text,
}
/// Immutable original path-segment String values, retained by their owner.
#[repr(C)]
pub struct TextList {
    /// Roots the pointer table and every segment's UTF-16 backing.
    pub object: Reference,
    /// Borrowed non-null segment spans while object remains retained.
    pub items: *const Text,
    /// Original number of nonempty path segments.
    pub length: usize,
}
/// Owner-issued Uri operations, with no private implementation-kind layout.
#[repr(C)]
#[derive(Clone)]
pub struct UriReference {
    /// One owned same-Uri reference.
    pub object: native_binder_constructor_abi::Reference,
    /// Original toString/authority/lastPathSegment/queryParameter operations.
    pub text: unsafe extern "C" fn(*const c_void, u32, Text, *mut TextValue) -> *mut c_void,
    /// Original getPathSegments, splitting before decoding.
    pub segments: unsafe extern "C" fn(*const c_void, *mut TextList) -> *mut c_void,
    /// Borrowed Parcelable view of this same original Uri. Cloning the containing
    /// reference retains only `object`; an escaping Parcelable must call its clone operation.
    pub parcelable: native_bundle_object_abi::ParcelableReference,
}
// Issued Uri and returned Strings are immutable Arc allocations. Operations
// use call-local decoder state; retaining/releasing uses the same atomic owner.
unsafe impl Send for UriReference {}
unsafe impl Sync for UriReference {}
/// One uniquely owned Builder lease. No retain operation can alias mutation.
#[repr(C)]
pub struct BuilderReference {
    /// The original Framework Builder instance.
    pub data: *mut c_void,
    /// Releases that instance in the allocating owner.
    pub release: unsafe extern "C" fn(*mut c_void),
    /// Original nullable scheme and authority assignments.
    pub set: unsafe extern "C" fn(*mut c_void, u32, Text),
    /// Original appendPath operation.
    pub append_path: unsafe extern "C" fn(*mut c_void, Text),
    /// Original appendQueryParameter operation.
    pub append_query: unsafe extern "C" fn(*mut c_void, Text, Text),
    /// Builds one actual HierarchicalUri reference.
    pub build: unsafe extern "C" fn(*const c_void) -> UriReference,
}
impl Drop for BuilderReference { fn drop(&mut self) { unsafe { (self.release)(self.data) } } }
/// Original UriMatcher tree's unique lease and public operations.
#[repr(C)]
pub struct MatcherReference {
    /// The allocating Framework's original tree.
    pub data: *mut c_void,
    /// Releases that same tree after every child is released.
    pub release: unsafe extern "C" fn(*mut c_void),
    /// Original addURI mutation; callers exclusively borrow this matcher.
    pub add: unsafe extern "C" fn(*mut c_void, Text, Text, i32) -> *mut c_void,
    /// Original match against a borrowed same-owner Uri reference.
    pub matches: unsafe extern "C" fn(*const c_void, *const UriReference, *mut i32) -> *mut c_void,
}
impl Drop for MatcherReference { fn drop(&mut self) { unsafe { (self.release)(self.data) } } }
// The matcher tree contains only Rust owned integers/Strings/children. add
// requires &mut the unique SDK lease; matches performs immutable reads only.
unsafe impl Send for MatcherReference {}
unsafe impl Sync for MatcherReference {}

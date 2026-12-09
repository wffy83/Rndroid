// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Constructor-issued metadata of the SAME View.AccessibilityDelegate API object.
//! The APP declaration stays on its allocating Looper; no foreign Rust layout or object table is shared.
use native_application_abi::{Reference, SharedReference};
use std::ffi::c_void;

/// Same delegate constructor's borrowed allocation and immutable declaration facts.
#[repr(C)]
pub struct Declaration {
    /// Original opaque delegate allocation retained by its own issuer.
    pub instance: Reference,
    /// Borrowed UTF-16 binary name of the actual declaring class.
    pub class_name: *const u16,
    /// Number of UTF-16 units in the borrowed class name.
    pub class_name_length: usize,
    /// Constructor-issued inward Activity, not a full self-root or View substitute.
    pub enclosing_activity: *const Reference,
    /// Same constructor's original enclosing View; never substituted by Activity.
    pub enclosing_view: *const super::object_abi::Weak,
}
/// Same actual delegate data for storage, without a field-support graph.
#[repr(C)]
#[derive(Clone)]
pub struct Member {
    /// Resident same-delegate member reference, without an outward self-root.
    pub object: SharedReference,
    /// Acquires the same delegate's outward source; nonnull result is owned CF.
    pub root: unsafe extern "C" fn(*const c_void,*mut Reference)->*mut c_void,
}
/// Original outward delegate API result plus its same-object inward member.
#[repr(C)]
pub struct Object {
    /// Same delegate's inward field projection.
    pub member: Member,
    /// Outward reference retaining the actual object and complete source.
    pub object: Reference }
/// Immutable metadata at Reference.data, issued only by this API's resident owner.
#[repr(C)]
pub struct Metadata {
    /// Byte size of this same-cohort metadata layout.
    pub struct_size:u32,
    /// Version of the paired metadata producer and readers.
    pub version:u32,
    /// Borrowed UTF-16 binary name of the same declaration.
    pub class_name:*const u16,
    /// Number of units in that binary-name span.
    pub class_name_length:usize,
    /// Synchronous same-declaration loan; the outer API root covers release RETURN.
    pub declaring_class:Option<unsafe extern "C" fn(*const c_void,*mut Reference)->*mut c_void>,
}

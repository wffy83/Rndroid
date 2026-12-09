// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ViewRootImpl.java
// Copyright (C) 2006 The Android Open Source Project

//! Same ViewRootImpl API result and its constructor-issued inward field metadata.
use native_application_abi::{Reference, SharedReference};
use std::ffi::c_void;
/// Constructor-issued inward metadata for the SAME original Root allocation.
#[repr(C)]
#[derive(Clone)]
pub struct Member{
    /// Resident inward Source metadata, not the public Root wrapper identity.
    pub object:SharedReference,
    /// Real Root allocation identity used by the field graph ancestry.
    pub identity:usize,
    /// Roots that same Root/Context/fields; success transfers an outward lease,
    /// failure an owned CF. The input metadata stays live through RETURN.
    pub root:unsafe extern "C" fn(*const c_void,*mut Reference)->*mut c_void,
}
/// Paired API result: the outward Root lease and its same-allocation member.
#[repr(C)]
pub struct Object{
    /// Same Root's constructor-issued inward metadata for an original field.
    pub member:Member,
    /// Complete outward Root/Context/fields lease for this API result.
    pub object:Reference,
}

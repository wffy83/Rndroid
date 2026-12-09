// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/slice/Slice.java
// Copyright (C) 2017 The Android Open Source Project

//! Original Slice.Builder image boundary. Children, Icons and actions remain owner-issued.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_slice_abi;

use native_application_abi::Reference;
use native_bundle_object_abi::ParcelableReference;
use native_uri_abi::{Text, UriReference};
use std::ffi::c_void;

pub const TEXT: u32 = 0;
pub const IMAGE: u32 = 1;
pub const SLICE: u32 = 2;
pub const ACTION: u32 = 3;
pub const LONG: u32 = 4;

#[repr(C)]
pub struct Item {
    pub kind: u32,
    pub reference: *const Reference,
    pub child: *const ParcelableReference,
    pub subtype: Text,
    pub text: Text,
    pub hints: *const Text,
    pub hint_count: usize,
    pub number: i64,
}

#[repr(C)]
pub struct BuilderReference {
    pub data: *mut c_void,
    pub release: unsafe extern "C" fn(*mut c_void),
    pub add: unsafe extern "C" fn(*mut c_void, *const Item) -> *mut c_void,
    pub build: unsafe extern "C" fn(*const c_void, *const Text, usize, *mut ParcelableReference) -> *mut c_void,
}

extern "C" {
    pub fn native_slice_builder_sdk_new(uri: *const UriReference, spec: Text, revision: i32,
        output: *mut BuilderReference) -> *mut c_void;
}

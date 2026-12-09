// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/StateSet.java
//   Copyright (C) 2007 The Android Open Source Project

//! Original StateSet algorithm and its one Framework-owned class array cache.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_state_set;

mod resource_ids {
    include!(concat!(env!("OUT_DIR"), "/native_view_drawable_states.rs"));
}
mod state_set;
pub use state_set::*;
#[cfg(target_os = "android")]
mod sdk_owner;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
pub use sdk_owner::array_reference;

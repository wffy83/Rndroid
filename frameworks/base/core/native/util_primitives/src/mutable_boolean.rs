// Copyright (C) 2015 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/util/MutableBoolean.java.
/// Original unsynchronized mutable value. No reference fields or GC dependencies.
pub struct MutableBoolean {
    /// Original public field.
    pub value:bool,
}
impl MutableBoolean {
    /// Stores the supplied value, without another state or singleton.
    pub fn new(value:bool)->Self{Self{value}}
}

// Copyright (C) 2015 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/util/MutableInt.java.
/// Original unsynchronized mutable int. No reference fields or GC dependencies.
pub struct MutableInt {
    /// Original public field.
    pub value:i32,
}
impl MutableInt {
    /// Stores the original signed int.
    pub fn new(value:i32)->Self{Self{value}}
}

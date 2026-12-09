// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/MutableFloat.java
//   Copyright (C) 2011 The Android Open Source Project

//! frameworks/base/core/java/android/util/MutableFloat.java.
/// Original unsynchronized public scalar holder. No reference fields or GC dependencies.
pub struct MutableFloat {
    /// Original public field; char retains an arbitrary UTF-16 code unit.
    pub value: f32,
}
impl MutableFloat {
    /// Original constructor copies the primitive without validation or canonicalization.
    pub fn new(value: f32) -> Self { Self { value } }
}

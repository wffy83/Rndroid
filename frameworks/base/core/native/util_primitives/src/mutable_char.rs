// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/MutableChar.java
//   Copyright (C) 2011 The Android Open Source Project

//! frameworks/base/core/java/android/util/MutableChar.java.
/// Original unsynchronized public scalar holder. No reference fields or GC dependencies.
pub struct MutableChar {
    /// Original public field; char retains an arbitrary UTF-16 code unit.
    pub value: u16,
}
impl MutableChar {
    /// Original constructor copies the primitive without validation or canonicalization.
    pub fn new(value: u16) -> Self { Self { value } }
}

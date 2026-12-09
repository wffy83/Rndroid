// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/LayoutDirection.java
//   Copyright (C) 2013 The Android Open Source Project

//! frameworks/base/core/java/android/util/LayoutDirection.java.
//! Original static values; private constructor, no runtime state or GC dependence.
/// Original undefined direction.
pub const UNDEFINED: i32 = -1;
/// Original left-to-right direction.
pub const LTR: i32 = 0;
/// Original right-to-left direction.
pub const RTL: i32 = 1;
/// Original inherited direction.
pub const INHERIT: i32 = 2;
/// Original direction selected from locale.
pub const LOCALE: i32 = 3;

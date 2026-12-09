// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/IntPair.java
//   Copyright (C) 2017 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/util/IntPair.java.
/// Packs two original signed ints without sign-extending the lower word.
pub fn of(first: i32, second: i32) -> i64 { ((first as i64) << 32) | (second as u32 as i64) }
/// Reads the sign-preserving upper word.
pub fn first(pair: i64) -> i32 { (pair >> 32) as i32 }
/// Reads the original signed lower word.
pub fn second(pair: i64) -> i32 { pair as i32 }

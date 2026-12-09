// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/TextUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! Original TextUtils character predicate, shared by MeasuredParagraph and
//! BoringLayout. No second Unicode table or copied text/paragraph authority.

#[cfg(not(native_framework_libcore))]
extern crate self as native_text_utils_characters;

/// Original intentionally conservative couldAffectRtl UTF-16 predicate.
pub fn could_affect_rtl(ch: u16) -> bool {
    (0x0590..=0x08ff).contains(&ch) || ch == 0x200e || ch == 0x200f
        || (0x202a..=0x202e).contains(&ch) || (0x2066..=0x2069).contains(&ch)
        || (0xd800..=0xdfff).contains(&ch) || (0xfb1d..=0xfdff).contains(&ch)
        || (0xfe70..=0xfefe).contains(&ch)
}

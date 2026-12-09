// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/TextUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! Original TextUtils live transformations, String operations and ellipsize.
//! Primitive search/copy/offset retain their one shared android.text owner.
//! Higher Parcelable/other TextUtils operations remain a separate WIP cohort;
//! this is not complete TextUtils/TextView/SDK or an original boot PASS.

#[cfg(not(native_framework_libcore))]
extern crate self as native_text_utils;
#[cfg(not(native_framework_libcore))]
extern crate native_measured_text;
#[cfg(not(native_framework_libcore))]
extern crate native_text_measured_paragraph;
#[cfg(not(native_framework_libcore))]
extern crate native_text_utils_characters;

pub use crate::native_spannable::text_utils::{index_of, index_of_from, index_of_range,
    last_index_of_from, last_index_of_range, copy_spans_from, offset_before, offset_after};
pub use crate::native_spannable::TruncateAt;
pub use crate::native_text_utils_characters::could_affect_rtl;
mod appendable;
mod iterable_join;
pub use iterable_join::{join_iterable,JoinIterator};
pub mod drop_target_sdk;
mod upper;
pub use upper::to_upper_case;
mod strings;
pub use strings::{equals, substring, substring_borrowed, ellipsis_string};
pub(crate) use strings::caps_mode;
pub mod parcel;
mod ellipsize;
pub use ellipsize::{ellipsize, ellipsize_with, Ellipsize, EllipsizeCallback};

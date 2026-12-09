// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.text paragraph measurement and its necessary direction/
//! primitive-array classes. Each body/constant/pool is compiled exactly once;
//! Layout and TextUtils share these same objects within the Framework artifact.

#[cfg(not(native_framework_libcore))]
extern crate self as native_text_measured_paragraph;
#[cfg(not(native_framework_libcore))]
extern crate native_line_break_config;
#[cfg(not(native_framework_libcore))]
extern crate native_measured_text;
#[cfg(not(native_framework_libcore))]
extern crate native_text_utils_characters;

mod direction;
pub mod android_bidi;
pub mod auto_grow;
pub mod measured_paragraph;
pub use direction::TextDirection;

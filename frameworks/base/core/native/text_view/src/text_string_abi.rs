// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Paired immutable String result of this selected getText().toString() use.
//! Its source is the SAME original String allocation, not a cached APP label.
use native_application_abi::Reference;
/// Original immutable getText().toString() result with its independent String lifetime.
#[repr(C)]
#[derive(Clone)]
pub struct TextString {
    /// Borrowed UTF-16 backing, valid for length units while source remains retained.
    pub data:*const u16,
    /// UTF-16 code-unit count; zero denotes an empty String.
    pub length:usize,
    /// Owned reference whose clone and release retain and release this same String allocation.
    pub source:Reference
}

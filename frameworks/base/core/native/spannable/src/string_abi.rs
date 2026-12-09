// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original immutable String result retained independently of its source buffer.
use native_application_abi::Reference;
#[repr(C)]
#[derive(Clone)]
/// Same original immutable String result and its independent allocation lifetime.
pub struct TextString {
    /// Borrowed original UTF-16 backing, valid while source remains retained.
    pub data: *const u16,
    /// Original UTF-16 unit count, including a genuine empty String.
    pub length: usize,
    /// Owned reference to this same immutable String allocation, not a copied source buffer.
    pub source: Reference,
}

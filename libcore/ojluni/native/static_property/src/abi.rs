// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original StaticProperty's permanent immutable property references; no caller-side cache.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_static_property_abi;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// 0 success; 1 null System properties; 2 missing required directory property.
    pub code: u32,
    /// Original user.dir index (2) on failure; zero on success.
    pub index: u32,
    /// Borrowed UTF16, valid for process lifetime after successful initialization.
    pub units: *const u16,
    pub length: usize,
}
impl View {
    pub fn failure(code: u32, index: u32) -> Self {
        Self {
            code,
            index,
            units: std::ptr::null(),
            length: 0,
        }
    }
}
extern "C" {
    /// Retained shared user.dir value only; unrelated Java class fields are not initialized.
    pub fn native_static_property_user_dir() -> View;
}

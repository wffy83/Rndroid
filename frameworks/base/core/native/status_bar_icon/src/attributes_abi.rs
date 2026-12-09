// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Loans of the original CommandQueue system-bar SomeArgs fields.
use native_application_abi::Reference;
#[repr(C)]
pub struct FieldsView {
    pub display: i32,
    pub appearance: i32,
    pub regions: *const Reference,
    pub ime_color: bool,
    pub behavior: i32,
    pub requested: i32,
    pub package: *const u16,
    pub package_length: usize,
    pub package_present: bool,
    pub package_owner: *const Reference,
    pub letterboxes: *const Reference,
}

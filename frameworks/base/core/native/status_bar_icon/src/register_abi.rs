// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Synchronous loans of the original RegisterStatusBarResult public fields.
use native_application_abi::Reference;
use std::ffi::c_void;

#[repr(C)]
pub struct FieldsView {
    pub icons: *const Reference,
    pub disabled1: i32,
    pub appearance: i32,
    pub regions: *const Reference,
    pub ime_vis: i32,
    pub ime_back: i32,
    pub show_switcher: bool,
    pub disabled2: i32,
    pub ime_token: *mut c_void,
    pub ime_color: bool,
    pub behavior: i32,
    pub requested: i32,
    pub package: *const u16,
    pub package_length: usize,
    pub package_present: bool,
    pub transient: i32,
    pub letterboxes: *const Reference,
}

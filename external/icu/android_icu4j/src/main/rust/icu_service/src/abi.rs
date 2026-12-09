// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ICUService's original factory/key/cache boundary, not a process service registry.
#![allow(missing_docs)]
use std::ffi::c_void;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Span {
    pub data: *const u16,
    pub length: usize,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Key {
    pub context: *mut c_void,
    /// Borrow until the next key mutation. False means null descriptor.
    pub descriptor: unsafe extern "C" fn(*mut c_void, *mut Span) -> bool,
    pub fallback: unsafe extern "C" fn(*mut c_void) -> bool,
}
#[repr(C)]
pub struct FactoryReply {
    /// One owned immutable/prototype reference, or null for original not-handled.
    pub value: *const c_void,
    /// The original factory result, including cleanup even on successful construction.
    /// The calling owner must take and drain it through its own ABI.
    pub result: *mut c_void,
    pub failed: bool,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Factory {
    /// Factory storage must outlive the service and any in-flight queries.
    pub context: *const c_void,
    pub create: unsafe extern "C" fn(*const c_void, *const Key, *const c_void) -> FactoryReply,
    /// Only non-fallible owned heap-value release; no resource close in this callback.
    pub release_value: unsafe extern "C" fn(*const c_void),
}
#[repr(C)]
pub struct View {
    pub failed: bool,
    /// Borrowed while this result lives. The caller clones the original formatter.
    pub value: *const c_void,
    pub actual_descriptor: Span,
}
extern "C" {
    /// Reached subclass constructor: register its one builtin factory, no listeners,
    /// then markDefault. No dynamic registration or alternative-factory entry here.
    pub fn native_icu_service_create(factory: Factory) -> *mut c_void;
    pub fn native_icu_service_release(service: *mut c_void);
    pub fn native_icu_service_clear_cache(service: *const c_void);
    pub fn native_icu_service_get_key(service: *const c_void, key: *const Key) -> *mut c_void;
    pub fn native_icu_service_view(result: *const c_void, output: *mut View);
    pub fn native_icu_service_take_factory_result(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_service_result_drained(result: *const c_void) -> bool;
    pub fn native_icu_service_result_release(result: *mut c_void) -> bool;
}

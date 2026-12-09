// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! POD request/result layouts shared by the native image host and its loaded components.
use super::{Context, Reference, ReferenceTransfer, SourceBinding};
use std::{ffi::c_void, ptr};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Utf8View { pub data: *const u8, pub size: usize }

impl Utf8View {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self { data: if bytes.is_empty() { ptr::null() } else { bytes.as_ptr() }, size: bytes.len() }
    }
}

#[repr(C)]
pub struct FactoryRequest {
    pub struct_size: u32,
    pub reserved: u32,
    pub class_name: Utf8View,
    pub payload: *const u8,
    pub payload_size: u64,
    pub host_context: *const c_void,
    pub host_dispatch: Option<HostDispatch>,
    pub original_failure: *mut *mut c_void,
}

#[repr(C)]
pub struct Component {
    pub struct_size: u32,
    pub interface_abi_version: u32,
    pub interface_struct_size: u32,
    pub reserved: u32,
    pub instance: *mut c_void,
    pub operations: *const c_void,
    pub destroy_instance: Option<unsafe extern "C" fn(*mut c_void)>,
    pub application_base: ReferenceTransfer,
}

pub fn empty_component() -> Component {
    Component {
        struct_size: 0, interface_abi_version: 0, interface_struct_size: 0, reserved: 0,
        instance: ptr::null_mut(), operations: ptr::null(), destroy_instance: None,
        application_base: ReferenceTransfer::empty(),
    }
}

pub type HostDispatch = unsafe extern "C" fn(*const c_void, *const LifecycleRequest,
    *mut LifecycleResponse) -> i32;

#[repr(C)]
pub struct LifecycleRequest {
    pub struct_size: u32,
    pub operation: u32,
    pub payload: *const u8,
    pub payload_size: u64,
    pub host_context: *const c_void,
    pub host_dispatch: Option<HostDispatch>,
    pub outer_application_reference: *const Reference,
    pub receiver_context: *const Context,
    pub source_binding: *const SourceBinding,
}

#[repr(C)]
pub struct LifecycleResponse {
    pub struct_size: u32,
    pub reserved: u32,
    pub payload: *mut u8,
    pub payload_capacity: u64,
    pub payload_size: u64,
    pub error_buffer: *mut u8,
    pub error_capacity: u32,
    pub error_size: u32,
    pub binder: *mut c_void,
}

pub type LifecycleDispatch = unsafe extern "C" fn(*mut c_void, *const LifecycleRequest,
    *mut LifecycleResponse) -> i32;
pub type TypedLifecycleDispatch = unsafe extern "C" fn(*mut c_void, *const LifecycleRequest,
    *mut LifecycleResponse, *mut i32) -> *mut c_void;

#[repr(C)]
pub struct LifecycleOperations {
    pub struct_size: u32,
    pub reserved: u32,
    pub domain: u64,
    pub dispatch: Option<LifecycleDispatch>,
}

#[repr(C)]
pub struct ServiceOperations {
    pub lifecycle: LifecycleOperations,
    pub dispatch_typed: Option<TypedLifecycleDispatch>,
}

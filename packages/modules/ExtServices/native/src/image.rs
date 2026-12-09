// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ExtServices' independently loaded API-34 application image.
//!
//! The descriptor and these callbacks are linked into one DSO. Component construction is
//! enabled only when its original lifecycle and callers are connected end to end.

use std::ffi::c_void;

mod application;
mod cache_quota_service;
mod explicit_health_check_service;
mod notification_assistant;
mod notification_entry;
mod service_image;

pub(crate) const IMAGE_OK: i32 = 0;
pub(crate) const IMAGE_INVALID_ARGUMENT: i32 = 1;
pub(crate) const IMAGE_CONSTRUCTION_FAILED: i32 = 3;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Utf8View {
    pub data: *const u8,
    pub size: usize,
}

#[repr(C)]
pub(crate) struct FactoryRequest {
    pub struct_size: u32,
    pub reserved: u32,
    pub class_name: Utf8View,
    pub payload: *const u8,
    pub payload_size: u64,
    pub host_context: *const c_void,
    pub host_dispatch: Option<
        unsafe extern "C" fn(*const c_void, *const LifecycleRequest, *mut LifecycleResponse) -> i32,
    >,
    pub original_failure: *mut *mut c_void,
}

pub(crate) use native_application_abi::image::Component;

#[repr(C)]
pub(crate) struct LifecycleRequest {
    pub struct_size: u32,
    pub operation: u32,
    pub payload: *const u8,
    pub payload_size: u64,
    pub host_context: *const c_void,
    pub host_dispatch: Option<
        unsafe extern "C" fn(*const c_void, *const LifecycleRequest, *mut LifecycleResponse) -> i32,
    >,
    pub outer_application_reference: *const native_application_abi::Reference,
    pub receiver_context: *const native_application_abi::Context,
    pub source_binding: *const native_application_abi::SourceBinding,
}

#[repr(C)]
pub(crate) struct LifecycleResponse {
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

/// Descriptor-owned image identity; it is not an Application or service authority.
#[allow(non_upper_case_globals)]
pub static native_extservices_image_context_v2: u8 = 0;

/// Constructs the original ExtServicesApplication over the shared Framework Application base.
///
/// # Safety
/// The image loader supplies live V2 factory and output pointers. The request and its borrowed
/// byte slices remain valid until this call returns, and the output is exclusively writable.
#[no_mangle]
unsafe extern "C" fn native_extservices_instantiate_application_v2(
    request: *const FactoryRequest,
    out_component: *mut Component,
) -> i32 {
    let image_context = std::ptr::addr_of!(native_extservices_image_context_v2).cast_mut().cast();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        application::instantiate(image_context, request, out_component)
    }))
    .unwrap_or(IMAGE_CONSTRUCTION_FAILED)
}

/// Constructs the original CacheQuotaServiceImpl with its separate Service base Context.
///
/// # Safety
/// The image loader supplies live V2 factory and output pointers. The request and its borrowed
/// byte slices remain valid until this call returns, and the output is exclusively writable.
#[no_mangle]
unsafe extern "C" fn native_extservices_instantiate_service_v2(
    request: *const FactoryRequest,
    out_component: *mut Component,
) -> i32 {
    let image_context = std::ptr::addr_of!(native_extservices_image_context_v2).cast_mut().cast();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        service_image::instantiate(image_context, request, out_component)
    }))
    .unwrap_or(IMAGE_CONSTRUCTION_FAILED)
}

/// Manifest receiver construction remains an explicit gate.
#[no_mangle]
pub extern "C" fn native_extservices_instantiate_receiver_v2(
    _request: *const c_void,
    _out_component: *mut c_void,
) -> i32 {
    IMAGE_CONSTRUCTION_FAILED
}

/// Manifest provider construction remains an explicit gate.
#[no_mangle]
pub extern "C" fn native_extservices_instantiate_provider_v1(
    _request: *const c_void,
    _out_component: *mut c_void,
) -> i32 {
    IMAGE_CONSTRUCTION_FAILED
}

/// ExtServices has no reached backup-agent consumer in this path.
#[no_mangle]
pub extern "C" fn native_extservices_instantiate_backup_agent_v1(
    _request: *const c_void,
    _out_component: *mut c_void,
) -> i32 {
    IMAGE_CONSTRUCTION_FAILED
}

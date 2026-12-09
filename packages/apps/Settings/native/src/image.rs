// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Settings' actual selected Application and stateless SettingsInitialize receiver image.
//! Artifact identity is standard ELF metadata; no APP metadata getter or exported data exists.
#![deny(unsafe_op_in_unsafe_fn)]

use native_application_client::image_factory::{
    self, empty_component, Component, FactoryRequest, LifecycleRequest, LifecycleResponse,
};
use native_handler_runtime::CallbackFailure;
use native_initialize_sdk_client::ReceiverContext;
use std::{ffi::c_void, mem::size_of, ptr};

mod application;
mod activity;
mod fallback_home;
mod homepage_activity;
mod homepage_views;
mod top_level_controllers;
mod top_level_settings;
mod preference_screen;
mod sub_controllers;
mod firmware_version;
mod fuelgauge;
mod sub_setting_launcher;
mod sub_settings;
pub(crate) use native_settings_homepage_resources as homepage_resources;
mod activity_embedding;
mod embedding_rules;
mod device_provisioned_observer;
mod feature_factory;
mod elapsed_time;
mod initialize;
mod spa_environment;
mod provider_classes;
mod provider_image;
mod provider_startup;

const RECEIVER_DOMAIN: u64 = 0x5245_4345_4956_4552;

#[repr(C)]
struct Operations {
    struct_size: u32, reserved: u32, domain: u64,
    dispatch: unsafe extern "C" fn(*mut c_void, *const LifecycleRequest,
        *mut LifecycleResponse, *mut i32) -> *mut c_void,
}
static RECEIVER_OPERATIONS: Operations = Operations {
    struct_size: size_of::<Operations>() as u32, reserved: 0, domain: RECEIVER_DOMAIN,
    dispatch: native_settings_initialize_on_receive,
};
#[derive(Debug)]
struct Boundary(&'static str);
impl std::fmt::Display for Boundary {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "NativeBoundary: Settings image {}", self.0)
    }
}
impl std::error::Error for Boundary {}
fn boundary(message: &'static str) -> CallbackFailure { CallbackFailure::new(Boundary(message)) }

unsafe fn class_matches(request: *const FactoryRequest, class: &[u8]) -> bool {
    let Some(request) = (unsafe { request.as_ref() }) else { return false; };
    if request.struct_size != size_of::<FactoryRequest>() as u32 || request.reserved != 0
        || request.original_failure.is_null() { return false; }
    unsafe { *request.original_failure = ptr::null_mut() };
    request.class_name.size == class.len() && !request.class_name.data.is_null()
        && unsafe { std::slice::from_raw_parts(request.class_name.data, class.len()) } == class
}
/// Actual AppComponentFactory selection of the manifest SettingsApplication.
///
/// # Safety
/// Request views are borrowed and output is exclusively writable for the synchronous call.
// API: M:android.app.AppComponentFactory#instantiateApplication(ClassLoader,String)
#[no_mangle]
pub unsafe extern "C" fn native_settings_instantiate_application_v2(
    request: *const FactoryRequest, output: *mut Component,
) -> i32 {
    unsafe { image_factory::instantiate(request, output, |base| Ok(application::SettingsApplication::new(base))) }
}

/// Actual AppComponentFactory selection of a distinct delivery's SettingsInitialize.
/// No APP payload is owned; each PendingResult and component/image lease stays in Framework.
///
/// # Safety
/// Request and output obey the same synchronous constructor borrowing contract.
// API: M:android.app.AppComponentFactory#instantiateReceiver(ClassLoader,String,android.content.Intent)
#[no_mangle]
pub unsafe extern "C" fn native_settings_instantiate_receiver_v2(
    request: *const FactoryRequest, output: *mut Component,
) -> i32 {
    let Some(output) = (unsafe { output.as_mut() }) else { return 1; };
    *output = empty_component();
    if !unsafe { class_matches(request, b"com.android.settings.SettingsInitialize") } { return 2; }
    *output = Component { struct_size: size_of::<Component>() as u32, interface_abi_version: 2,
        interface_struct_size: size_of::<Operations>() as u32, reserved: 0,
        instance: ptr::null_mut(), operations: (&RECEIVER_OPERATIONS as *const Operations).cast(),
        destroy_instance: None, application_base: native_application_abi::ReferenceTransfer::empty() };
    0
}

unsafe fn callback_request<'a>(request: *const LifecycleRequest,
    response: *mut LifecycleResponse, status: *mut i32)
    -> Result<&'a LifecycleRequest, CallbackFailure> {
    let Some(status) = (unsafe { status.as_mut() }) else { return Err(boundary("null callback status")); };
    *status = 1;
    let Some(response) = (unsafe { response.as_mut() }) else { return Err(boundary("null callback response")); };
    if response.struct_size != size_of::<LifecycleResponse>() as u32 || response.reserved != 0 {
        return Err(boundary("callback response layout mismatch"));
    }
    response.payload_size = 0; response.error_size = 0; response.binder = ptr::null_mut();
    let Some(request) = (unsafe { request.as_ref() }) else { return Err(boundary("null callback request")); };
    if request.struct_size != size_of::<LifecycleRequest>() as u32 ||
        request.payload_size > 1024 * 1024 ||
        (request.payload_size != 0 && request.payload.is_null()) {
        return Err(boundary("callback request layout mismatch"));
    }
    Ok(request)
}

/// Original SettingsInitialize.onReceive, including synchronous failure and ignored Future.
///
/// # Safety
/// Borrowed Reference/Context come from this delivery's actual selected Application.
// API: M:android.content.BroadcastReceiver#onReceive(android.content.Context,android.content.Intent)
#[no_mangle]
pub unsafe extern "C" fn native_settings_initialize_on_receive(
    _instance: *mut c_void, request: *const LifecycleRequest,
    response: *mut LifecycleResponse, status: *mut i32,
) -> *mut c_void {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let request = unsafe { callback_request(request, response, status) }?;
        if request.operation != 1 { return Err(boundary("unsupported receiver operation")); }
        let outer = unsafe { request.outer_application_reference.as_ref() }
            .ok_or_else(|| boundary("selected outer Application is absent"))?;
        let context = unsafe { request.receiver_context.as_ref() }
            .ok_or_else(|| boundary("selected receiver Context is absent"))?;
        initialize::on_receive(unsafe { ReceiverContext::from_borrowed(outer, context) })?;
        unsafe { *status = 0 };
        Ok::<(), CallbackFailure>(())
    })).unwrap_or_else(|_| Err(boundary("receiver callback panic")));
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

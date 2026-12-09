// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual SystemUI package image and its original component factory.
use crate::{system_ui_app_component_factory::{SystemUIAppComponentFactory, SystemUIClassFieldsPublication},
    system_ui_initializer::SystemUIInitializerImpl};
use native_application_client::image_factory::{Component, FactoryRequest};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

static CLASSES: SystemUIClassFieldsPublication<SystemUIInitializerImpl> =
    SystemUIClassFieldsPublication::new();

pub(super) fn status_bar_view_bindings()
    -> Result<crate::phone_status_bar_view::Bindings, CallbackFailure> {
    let fields = CLASSES.retain_existing().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let dependencies = fields.dependency();
    Ok(crate::phone_status_bar_view::Bindings {
        insets: dependencies.status_bar_content_insets()?,
        component: Arc::downgrade(&dependencies.sys_ui_component()?),
    })
}

pub(crate) fn dependency_component()
    -> Result<Arc<crate::reference_component_providers::ReferenceSysUIProviders>, CallbackFailure> {
    let fields = CLASSES.retain_existing().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    fields.dependency().sys_ui_component()
}

/// Original AppComponentFactory instantiateApplication followed by the actual
/// superclass receipt/attach/onCreate. The diagnostic branch runs only if real
/// immutable core bootconfig selected it; other boots use the reference initializer.
/// # Safety
/// Same standard image factory views and independent host image lease until return.
// API: M:android.app.AppComponentFactory#instantiateApplication(ClassLoader,String)
#[no_mangle]
pub unsafe extern "C" fn native_systemui_instantiate_application_v2(request: *const FactoryRequest,
    output: *mut Component) -> i32 {
    let factory = SystemUIAppComponentFactory::new(CLASSES.for_application_constructor());
    unsafe { crate::image_application::instantiate_application(&factory, request, output) }
}
/// Original SystemUI image Service factory. Each provider get or superclass
/// constructor allocates its own Service within this Application cohort.
/// # Safety
/// Paired standard Service receipt and independent source/code host guard.
// API: M:android.app.AppComponentFactory#instantiateService(ClassLoader,String,android.content.Intent)
#[no_mangle]
pub unsafe extern "C" fn native_systemui_instantiate_service_v2(request: *const FactoryRequest,
    output: *mut Component) -> i32 {
    let Some(fields) = CLASSES.retain_existing() else {
        return unsafe { failure(request, output, "SystemUI Service before the actual Application class cohort") };
    };
    let factory = SystemUIAppComponentFactory::new(fields);
    unsafe { crate::image_service::instantiate_service(&factory, request, output) }
}
/// Actual manifest-selected providers are constructed independently; Startup
/// does not implement ContextInitializer and never manufactures a SysUI graph.
/// # Safety
/// Original PM-selected class and writable result/failure slots survive until return.
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
#[no_mangle]
pub unsafe extern "C" fn native_systemui_instantiate_provider_v2(
    request: *const native_content_provider_image_abi::FactoryRequest, output: *mut Component) -> i32 {
    let Some(fields) = CLASSES.retain_existing() else { return unsafe { provider_failure(request, output) }; };
    let factory = SystemUIAppComponentFactory::new(fields);
    let startup = unsafe { crate::image_startup_provider::instantiate(&factory, request, output) };
    if startup != 2 { return startup; }
    unsafe { crate::image_file_provider::instantiate(request, output) }
}
unsafe fn clear(output: *mut Component) -> bool {
    let Some(output) = (unsafe { output.as_mut() }) else { return false; };
    *output = Component { struct_size: 0, interface_abi_version: 0, interface_struct_size: 0,
        reserved: 0, instance: std::ptr::null_mut(), operations: std::ptr::null(),
        destroy_instance: None, application_base: native_application_abi::ReferenceTransfer::empty() };
    true
}
unsafe fn failure(request: *const FactoryRequest, output: *mut Component, message: &'static str) -> i32 {
    if !unsafe { clear(output) } { return 1; }
    let Some(request) = (unsafe { request.as_ref() }) else { return 1; };
    if request.struct_size != std::mem::size_of::<FactoryRequest>() as u32
        || request.reserved != 0 || request.original_failure.is_null() { return 1; }
    unsafe { request.original_failure.write(CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData, message)).into_owned_handle()) };
    3
}
unsafe fn provider_failure(request: *const native_content_provider_image_abi::FactoryRequest,
    output: *mut Component) -> i32 {
    if !unsafe { clear(output) } { return 1; }
    let Some(request) = (unsafe { request.as_ref() }) else { return 1; };
    if request.struct_size != std::mem::size_of::<native_content_provider_image_abi::FactoryRequest>() as u32
        || request.reserved != 0 || request.original_failure.is_null() { return 1; }
    unsafe { request.original_failure.write(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
        "SystemUI Provider before the actual Application class cohort")).into_owned_handle()) };
    3
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual Startup Provider factory/image receipt, called by the same SystemUI image factory.
//! The host retains this allocation's independent image lease through callback and release.
use crate::{startup_provider::InitializationProvider,
    system_ui_app_component_factory::{InitializerImplementation, SystemUIAppComponentFactory}};
use native_application_client::image_factory::Component;
use native_content_provider_image_abi as image;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::size_of, panic::{catch_unwind, AssertUnwindSafe}, ptr};
const CLASS: &str = "androidx.startup.InitializationProvider";
const MAX_PAYLOAD: u64 = 1024 * 1024;

static OPERATIONS: image::OperationsV3 = image::OperationsV3 {
    legacy: image::OperationsV1 { struct_size: size_of::<image::OperationsV3>() as u32,
        reserved: 0, domain: image::DOMAIN, dispatch: Some(dispatch) },
    attach, provider_name, query, get_type, insert, delete, superclass, call, provider_simple_name,
};

/// Original instantiateProviderCompat mapping; no initializer callback is installed here.
/// # Safety
/// Paired constructor request/output/failure slot are exclusive borrows until return. This
/// complete SystemUI image factory's class fields belong to the same published Application.
pub unsafe fn instantiate<I: InitializerImplementation>(factory: &SystemUIAppComponentFactory<I>,
    request: *const image::FactoryRequest, output: *mut Component) -> i32 {
    let Some(output) = (unsafe { output.as_mut() }) else { return 1; };
    *output = Component { struct_size: 0, interface_abi_version: 0, interface_struct_size: 0,
        reserved: 0, instance: ptr::null_mut(), operations: ptr::null(), destroy_instance: None,
        application_base: native_application_abi::ReferenceTransfer::empty() };
    let Some(request) = (unsafe { request.as_ref() }) else { return 1; };
    if request.struct_size != size_of::<image::FactoryRequest>() as u32 || request.reserved != 0
        || request.original_failure.is_null() { return 1; }
    unsafe { *request.original_failure = ptr::null_mut() };
    let class = match unsafe { image::string(request.class_name) } { Ok(class) => class, Err(_) => return 1 };
    if class != CLASS { return 2; }
    let result = catch_unwind(AssertUnwindSafe(|| factory.instantiate_initialization_provider()
        .map(|provider| {
            let provider = Box::new(provider);
            Component { struct_size: size_of::<Component>() as u32,
                interface_abi_version: image::VERSION,
                interface_struct_size: size_of::<image::OperationsV3>() as u32, reserved: 0,
                instance: Box::into_raw(provider).cast(), operations: ptr::addr_of!(OPERATIONS).cast(),
                destroy_instance: Some(destroy), application_base: native_application_abi::ReferenceTransfer::empty() }
        }))).unwrap_or_else(|_| Err(boundary("Startup Provider constructor panic")));
    match result {
        Ok(component) => { *output = component; 0 },
        Err(original) => { unsafe { *request.original_failure = original.into_owned_handle() }; 3 },
    }
}
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn destroy(instance: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !instance.is_null() { drop(unsafe { Box::from_raw(instance.cast::<InitializationProvider>()) }); }
    }));
}
unsafe fn provider<'a>(instance: *mut c_void) -> Result<&'a InitializationProvider, CallbackFailure> {
    unsafe { instance.cast::<InitializationProvider>().as_ref() }.ok_or_else(|| boundary("null Startup Provider"))
}
fn finish(body: impl FnOnce() -> Result<(), CallbackFailure>) -> image::Failure {
    let result = catch_unwind(AssertUnwindSafe(body))
        .unwrap_or_else(|_| Err(boundary("Startup Provider API panic")));
    match result {
        Ok(()) => image::Failure::success(),
        // The same canonical APP issuer used by the other Provider images transfers
        // one actual CF. The resident reader adds the image root, then reads that
        // CF's original producer facts; this APP does not invent SQL/Remote classes.
        Err(original) => native_database_cursor_client::dispatch_failure(original),
    }
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo), M:android.content.ContentProvider#onCreate()
unsafe extern "C" fn attach(instance: *mut c_void, attachment: *const image::Attachment) -> image::Failure {
    finish(|| unsafe { provider(instance)?.attach_info(attachment.as_ref()
        .ok_or_else(|| boundary("null Startup Provider attachment"))?) })
}
// API: C:android.content.ContentProvider#<init>()
unsafe extern "C" fn superclass(instance: *mut c_void) -> native_content_provider_abi::Reference {
    unsafe { (*instance.cast::<InitializationProvider>()).superclass_reference() }
}
// API: M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn query(_: *mut c_void, _: *const image::Attribution, _: *const image::CursorQuery,
    _: *mut c_void, _: image::CursorReceiver) -> image::Failure {
    finish(|| Err(InitializationProvider::disallowed_request()))
}
// API: M:android.content.ContentProvider#getType(android.net.Uri)
unsafe extern "C" fn get_type(_: *mut c_void, _: *const image::Attribution, _: *const image::UriReference,
    _: *mut c_void, _: image::TextReceiver) -> image::Failure {
    finish(|| Err(InitializationProvider::disallowed_request()))
}
// API: M:android.content.ContentProvider#insert(android.net.Uri,android.content.ContentValues)
unsafe extern "C" fn insert(_: *mut c_void, _: *const image::Attribution, _: *const image::UriReference,
    _: *const native_content_values_abi::Reference, _: *mut c_void, _: image::UriReceiver) -> image::Failure {
    finish(|| Err(InitializationProvider::disallowed_request()))
}
// API: M:android.content.ContentProvider#delete(android.net.Uri,String,String[])
unsafe extern "C" fn delete(_: *mut c_void, _: *const image::Attribution, _: *const image::Delete,
    _: *mut i32) -> image::Failure {
    finish(|| Err(InitializationProvider::disallowed_request()))
}
// API: M:android.content.ContentProvider#call(String,String,String,android.os.Bundle)
unsafe extern "C" fn call(_: *mut c_void, _: *const image::Attribution, _: *const image::Call,
    output: *mut c_void, receive: image::CallReceiver) -> image::Failure {
    // Actual inherited ContentProvider.call body returns null; there is no APP callback/state.
    unsafe { receive(output, ptr::null()) };
    image::Failure::success()
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo), M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn provider_name(_: *mut c_void, output: *mut c_void,
    receive: image::TextReceiver) -> image::Failure {
    let units: Vec<u16> = CLASS.encode_utf16().collect();
    unsafe { receive(output, image::Text { data: units.as_ptr(), length: units.len() }) };
    image::Failure::success()
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo)
unsafe extern "C" fn provider_simple_name(_: *mut c_void, output: *mut c_void,
    receive: image::TextReceiver) -> image::Failure {
    let units: Vec<u16> = "InitializationProvider".encode_utf16().collect();
    unsafe { receive(output, image::Text { data: units.as_ptr(), length: units.len() }) };
    image::Failure::success()
}
// API: M:android.content.ContentProvider#onLowMemory(), M:android.content.ContentProvider#onTrimMemory(int), M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn dispatch(instance: *mut c_void, request: *const image::DomainRequest,
    response: *mut image::DomainResponse, status: *mut i32) -> *mut c_void {
    let Some(status) = (unsafe { status.as_mut() }) else { return boundary("null Startup Provider status").into_owned_handle(); };
    *status = 1;
    let result = catch_unwind(AssertUnwindSafe(|| {
        let request = unsafe { request.as_ref() }.ok_or_else(|| boundary("null Startup Provider request"))?;
        let response = unsafe { response.as_mut() }.ok_or_else(|| boundary("null Startup Provider response"))?;
        if request.struct_size != size_of::<image::DomainRequest>() as u32 || request.reserved != 0
            || request.handle_count != 0 || !request.handles.is_null() || request.payload_size > MAX_PAYLOAD
            || (request.payload_size != 0 && request.payload.is_null())
            || response.struct_size != size_of::<image::DomainResponse>() as u32 || response.reserved != 0
            || response.payload_capacity > MAX_PAYLOAD
            || (response.payload_capacity != 0 && response.payload.is_null()) {
            return Err(boundary("unpaired Startup Provider domain receipt"));
        }
        let _live = unsafe { provider(instance) }?;
        response.payload_size = 0; response.handle_count = 0; response.error_size = 0;
        let reply = match (request.operation, request.payload_size) {
            (3, 0) | (4, 4) => Vec::new(), // original inherited empty ComponentCallbacks bodies.
            (5, 0) => (instance as usize as u64).to_le_bytes().to_vec(),
            (6, 0) => vec![1], // same live host-owned allocation, not initialization readiness.
            _ => return Err(boundary("unpaired Startup Provider lifecycle operation")),
        };
        if reply.len() > response.payload_capacity as usize {
            return Err(boundary("Startup Provider response capacity omitted its live receipt"));
        }
        if !reply.is_empty() { unsafe { ptr::copy_nonoverlapping(reply.as_ptr(), response.payload, reply.len()) }; }
        response.payload_size = reply.len() as u64;
        Ok(())
    })).unwrap_or_else(|_| Err(boundary("Startup Provider lifecycle panic")));
    match result {
        Ok(()) => { *status = 0; ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
        format!("NativeBoundary: {message}")))
}

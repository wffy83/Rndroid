// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same original manifest FileProvider's image receipt and startup attach prefix.
//! URI/file requests remain explicit unpaired operations in its shared owner,
//! not fake empty Cursor/false success or an APP-private path/authority implementation.
use crate::file_provider::SystemUIFileProvider;
use native_application_client::image_factory::Component;
use native_content_provider_image_abi as image;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::size_of, panic::{catch_unwind, AssertUnwindSafe}, ptr};
const CLASS: &str = "androidx.core.content.FileProvider";
static OPERATIONS: image::OperationsV3 = image::OperationsV3 {
    legacy: image::OperationsV1 { struct_size: size_of::<image::OperationsV3>() as u32,
        reserved: 0, domain: image::DOMAIN, dispatch: Some(dispatch) },
    attach, provider_name, query, get_type, insert, delete, superclass, call, provider_simple_name,
};
/// This actual PM-selected original class is constructed, not an empty provider
/// replacing any other SystemUI class. Its real shared owner performs attach.
/// # Safety
/// Same standard factory views and independent image guard survive return.
pub(super) unsafe fn instantiate(request: *const image::FactoryRequest, output: *mut Component) -> i32 {
    let Some(output) = (unsafe { output.as_mut() }) else { return 1; };
    *output = Component { struct_size: 0, interface_abi_version: 0, interface_struct_size: 0,
        reserved: 0, instance: ptr::null_mut(), operations: ptr::null(),
        destroy_instance: None, application_base: native_application_abi::ReferenceTransfer::empty() };
    let Some(request) = (unsafe { request.as_ref() }) else { return 1; };
    if request.struct_size != size_of::<image::FactoryRequest>() as u32 || request.reserved != 0
        || request.original_failure.is_null() { return 1; }
    unsafe { request.original_failure.write(ptr::null_mut()) };
    let class = match unsafe { image::string(request.class_name) } { Ok(class) => class, Err(_) => return 1 };
    if class != CLASS { return 2; }
    let result = catch_unwind(AssertUnwindSafe(|| SystemUIFileProvider::new().map(|provider| {
        Component { struct_size: size_of::<Component>() as u32, interface_abi_version: image::VERSION,
            interface_struct_size: size_of::<image::OperationsV3>() as u32, reserved: 0,
            instance: Box::into_raw(Box::new(provider)).cast(), operations: ptr::addr_of!(OPERATIONS).cast(),
            destroy_instance: Some(destroy), application_base: native_application_abi::ReferenceTransfer::empty() }
    }))).unwrap_or_else(|_| Err(boundary("FileProvider constructor panic")));
    match result {
        Ok(component) => { *output = component; 0 },
        Err(original) => { unsafe { request.original_failure.write(original.into_owned_handle()) }; 3 },
    }
}
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn destroy(instance: *mut c_void) {
    // The host independently retains the image/code through this final release.
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !instance.is_null() { drop(unsafe { Box::from_raw(instance.cast::<SystemUIFileProvider>()) }); }
    }));
}
unsafe fn provider<'a>(instance: *mut c_void) -> Result<&'a SystemUIFileProvider, CallbackFailure> {
    unsafe { instance.cast::<SystemUIFileProvider>().as_ref() }.ok_or_else(|| boundary("null FileProvider"))
}
fn finish(body: impl FnOnce() -> Result<(), CallbackFailure>) -> image::Failure {
    let result = catch_unwind(AssertUnwindSafe(body))
        .unwrap_or_else(|_| Err(boundary("FileProvider callback panic")));
    match result { Ok(()) => image::Failure::success(),
        Err(original) => native_database_cursor_client::dispatch_failure(original) }
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo), M:android.content.ContentProvider#onCreate()
unsafe extern "C" fn attach(instance: *mut c_void, attachment: *const image::Attachment) -> image::Failure {
    finish(|| {
        // Only the Frame host's actual exclusive attach lifecycle mutates this
        // original subclass. No new Provider monitor or service cache is added.
        unsafe { instance.cast::<SystemUIFileProvider>().as_mut().ok_or_else(|| boundary("null FileProvider attach"))?
            .attach_info(attachment.as_ref().ok_or_else(|| boundary("null FileProvider attachment"))?) }
    })
}
// API: C:android.content.ContentProvider#<init>()
unsafe extern "C" fn superclass(instance: *mut c_void) -> native_content_provider_abi::Reference {
    unsafe { (*instance.cast::<SystemUIFileProvider>()).superclass_reference() }
}
// API: M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn query(_: *mut c_void, _: *const image::Attribution, _: *const image::CursorQuery,
    _: *mut c_void, _: image::CursorReceiver) -> image::Failure {
    finish(|| Err(unpaired("FileProvider query")))
}
// API: M:android.content.ContentProvider#getType(android.net.Uri)
unsafe extern "C" fn get_type(_: *mut c_void, _: *const image::Attribution, _: *const image::UriReference,
    _: *mut c_void, _: image::TextReceiver) -> image::Failure {
    finish(|| Err(unpaired("FileProvider getType")))
}
// API: M:android.content.ContentProvider#insert(android.net.Uri,android.content.ContentValues)
unsafe extern "C" fn insert(_: *mut c_void, _: *const image::Attribution, _: *const image::UriReference,
    _: *const native_content_values_abi::Reference, _: *mut c_void, _: image::UriReceiver) -> image::Failure {
    // Original AndroidX core1.12.0-alpha02 FileProvider.java587–590 body.
    finish(|| Err(native_throwable_sdk::unsupported_operation_message(Some(
        &"No external inserts".encode_utf16().collect::<Vec<_>>()))))
}
// API: M:android.content.ContentProvider#delete(android.net.Uri,String,String[])
unsafe extern "C" fn delete(_: *mut c_void, _: *const image::Attribution, _: *const image::Delete,
    _: *mut i32) -> image::Failure { finish(|| Err(unpaired("FileProvider delete"))) }
// API: M:android.content.ContentProvider#call(String,String,String,android.os.Bundle)
unsafe extern "C" fn call(_: *mut c_void, _: *const image::Attribution, _: *const image::Call,
    output: *mut c_void, receive: image::CallReceiver) -> image::Failure {
    // Actual FileProvider inherits this original nullable call implementation.
    unsafe { receive(output, ptr::null()) }; image::Failure::success()
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo)
unsafe extern "C" fn provider_name(_: *mut c_void, output: *mut c_void,
    receive: image::TextReceiver) -> image::Failure {
    let name: Vec<u16> = CLASS.encode_utf16().collect();
    unsafe { receive(output, image::Text { data: name.as_ptr(), length: name.len() }) }; image::Failure::success()
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo)
unsafe extern "C" fn provider_simple_name(_: *mut c_void, output: *mut c_void,
    receive: image::TextReceiver) -> image::Failure {
    let name: Vec<u16> = "FileProvider".encode_utf16().collect();
    unsafe { receive(output, image::Text { data: name.as_ptr(), length: name.len() }) }; image::Failure::success()
}
// API: M:android.content.ContentProvider#onLowMemory(), M:android.content.ContentProvider#onTrimMemory(int), M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn dispatch(instance: *mut c_void, request: *const image::DomainRequest,
    response: *mut image::DomainResponse, status: *mut i32) -> *mut c_void {
    let Some(status) = (unsafe { status.as_mut() }) else { return boundary("null FileProvider status").into_owned_handle(); };
    *status = 1;
    let result = catch_unwind(AssertUnwindSafe(|| {
        let request = unsafe { request.as_ref() }.ok_or_else(|| boundary("null FileProvider lifecycle"))?;
        let response = unsafe { response.as_mut() }.ok_or_else(|| boundary("null FileProvider response"))?;
        if request.struct_size != size_of::<image::DomainRequest>() as u32 || request.reserved != 0
            || request.handle_count != 0 || !request.handles.is_null()
            || request.payload_size > 1024 * 1024 || (request.payload_size != 0 && request.payload.is_null())
            || response.struct_size != size_of::<image::DomainResponse>() as u32 || response.reserved != 0
            || response.payload_capacity > 1024 * 1024 || (response.payload_capacity != 0 && response.payload.is_null()) {
            return Err(boundary("unpaired FileProvider lifecycle receipt"));
        }
        let _actual = unsafe { provider(instance) }?;
        response.payload_size = 0; response.handle_count = 0; response.error_size = 0;
        let payload = match (request.operation, request.payload_size) {
            (3, 0) | (4, 4) => Vec::new(), // Actual inherited empty ComponentCallbacks bodies.
            (5, 0) => (instance as usize as u64).to_le_bytes().to_vec(),
            (6, 0) => vec![1], // Same live object query, NOT init/readiness or authority success.
            _ => return Err(boundary("unpaired FileProvider lifecycle operation")),
        };
        if payload.len() > response.payload_capacity as usize { return Err(boundary("FileProvider output omitted")); }
        if !payload.is_empty() { unsafe { ptr::copy_nonoverlapping(payload.as_ptr(), response.payload, payload.len()) }; }
        response.payload_size = payload.len() as u64; Ok(())
    })).unwrap_or_else(|_| Err(boundary("FileProvider lifecycle panic")));
    match result { Ok(()) => { *status = 0; ptr::null_mut() }, Err(original) => original.into_owned_handle() }
}
fn boundary(message: &'static str) -> CallbackFailure { CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::InvalidData, format!("NativeBoundary: {message}"))) }
fn unpaired(path: &'static str) -> CallbackFailure { CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::Unsupported, format!("NativeDiagnostic: original {path} outside paired startup path"))) }

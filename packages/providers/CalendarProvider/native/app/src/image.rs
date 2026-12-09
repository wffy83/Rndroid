// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The actual CalendarProvider2 allocation in its original independent APP image.
//! All public arguments are owner-issued capabilities. The framework owns the
//! superclass, transport, attribution, Cursor window and the outer image root.
use super::{provider::{CalendarProvider2, CLASS}, Component};
use std::sync::Arc;
use native_content_provider_image_abi as image;
use native_database_cursor_client::{dispatch_failure, Failure};
use native_handler_runtime::CallbackFailure;
use native_uri_client::Uri;
use std::{ffi::c_void, mem::size_of, ptr};

static OPERATIONS: image::OperationsV3 = image::OperationsV3 {
    legacy: image::OperationsV1 { struct_size: size_of::<image::OperationsV3>() as u32,
        reserved: 0, domain: image::DOMAIN, dispatch: Some(dispatch) },
    attach, provider_name, query, get_type, insert, delete, superclass, call, provider_simple_name,
};

// API: M:android.content.ContentProvider#call(String,String,String,android.os.Bundle), M:android.content.ContentProvider#call(String,String,android.os.Bundle)
unsafe extern "C" fn call(instance: *mut c_void, _attribution: *const image::Attribution,
    _input: *const image::Call, output: *mut c_void, receive: image::CallReceiver) -> Failure {
    finish((|| {
        provider(instance)?;
        // The actual class inherits ContentProvider.call(method,arg,extras), whose
        // original body returns null; no manufactured empty Bundle or APP authority.
        receive(output, ptr::null());
        Ok(())
    })())
}

// The constructor and its result ownership implement the existing factory API;
// no second Provider or delayed superclass construction is created at attach.
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
#[no_mangle]
unsafe extern "C" fn native_calendar_provider_instantiate_provider_v2(
    request: *const image::FactoryRequest, output: *mut Component) -> i32 {
    let Some(output) = output.as_mut() else { return 1; };
    *output = Component { struct_size: 0, interface_abi_version: 0, interface_struct_size: 0,
        reserved: 0, instance: ptr::null_mut(), operations: ptr::null(), destroy_instance: None,
        application_base: native_application_abi::ReferenceTransfer::empty() };
    let Some(request) = request.as_ref() else { return 1; };
    if request.struct_size != size_of::<image::FactoryRequest>() as u32 || request.reserved != 0
        || request.original_failure.is_null() || request.class_name.data.is_null()
        || request.class_name.len != CLASS.len()
        || (request.split_name.len != 0 && request.split_name.data.is_null()) {
        return 1;
    }
    if std::slice::from_raw_parts(request.class_name.data, request.class_name.len) != CLASS.as_bytes() {
        return 2;
    }
    // The host supplies a null-initialized, synchronously borrowed slot. Transfer
    // the actual constructor Throwable; C++ never destroys or rewrites this CF.
    let provider = match CalendarProvider2::new() {
        Ok(provider) => provider,
        Err(original) => { *request.original_failure = original.into_callback_failure().into_owned_handle(); return 3; }
    };
    *output = Component { struct_size: size_of::<Component>() as u32,
        interface_abi_version: image::VERSION, interface_struct_size: size_of::<image::OperationsV3>() as u32,
        reserved: 0, instance: Box::into_raw(Box::new(provider)).cast(),
        operations: ptr::addr_of!(OPERATIONS).cast(), destroy_instance: Some(destroy),
        application_base: native_application_abi::ReferenceTransfer::empty() };
    0
}

// Final instance retirement is not an Android onDestroy callback. The resident
// component/image root remains outside this allocation until release returns.
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn destroy(instance: *mut c_void) {
    if !instance.is_null() { drop(Box::from_raw(instance.cast::<Arc<CalendarProvider2>>())); }
}
unsafe fn provider<'a>(instance: *mut c_void) -> Result<&'a Arc<CalendarProvider2>, CallbackFailure> {
    instance.cast::<Arc<CalendarProvider2>>().as_ref()
        .ok_or_else(|| boundary("CalendarProvider2 allocation is absent"))
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
fn finish(result: Result<(), CallbackFailure>) -> Failure {
    match result { Ok(()) => Failure::success(), Err(original) => dispatch_failure(original) }
}

// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo), M:android.content.ContentProvider#onCreate()
unsafe extern "C" fn attach(instance: *mut c_void, attachment: *const image::Attachment) -> Failure {
    finish((|| {
        let attachment = attachment.as_ref().ok_or_else(|| boundary("missing Provider attachment"))?;
        attachment.validate()?;
        let context = attachment.context.as_ref().ok_or_else(|| boundary("missing actual Provider Context"))?;
        let source = attachment.source_binding()?;
        let provider = provider(instance)?;
        let simple: Vec<u16> = "CalendarProvider2".encode_utf16().collect();
        if image::attach_superclass(attachment, provider.superclass_reference(), &simple)? {
            provider.attach(context, source).map_err(crate::error::Error::into_callback_failure)?;
        }
        Ok(())
    })())
}
// Reference readout of the original constructor result, not another superclass.
// API: C:android.content.ContentProvider#<init>()
unsafe extern "C" fn superclass(instance: *mut c_void) -> native_content_provider_abi::Reference {
    // The verified factory/OperationsV3 contract supplies this live allocation.
    (*instance.cast::<Arc<CalendarProvider2>>()).superclass_reference()
}
// Original concrete class readout used by ContentProvider's query transport.
// API: M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn provider_name(instance: *mut c_void, output: *mut c_void,
    receive: image::TextReceiver) -> Failure {
    finish((|| {
        provider(instance)?;
        let name: Vec<u16> = CLASS.encode_utf16().collect();
        receive(output, native_database_cursor_client::Text { data: name.as_ptr(), length: name.len() });
        Ok(())
    })())
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo)
unsafe extern "C" fn provider_simple_name(instance: *mut c_void, output: *mut c_void,
    receive: image::TextReceiver) -> Failure {
    finish((|| {
        provider(instance)?;
        let name: Vec<u16> = "CalendarProvider2".encode_utf16().collect();
        receive(output, image::Text { data: name.as_ptr(), length: name.len() });
        Ok(())
    })())
}
// API: M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn query(instance: *mut c_void, _attribution: *const image::Attribution,
    input: *const image::CursorQuery, output: *mut c_void, receive: image::CursorReceiver) -> Failure {
    let result: crate::error::Result<()> = (|| {
        let input = input.as_ref().ok_or_else(|| boundary("missing Provider query"))?;
        let uri = input.uri.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let projection = string_array(input.projection, input.projection_len, input.has_projection);
        let arguments = string_array(input.selection_args, input.selection_args_len, input.has_selection_args);
        let cursor = provider(instance)?.query(&Uri::from_reference(uri), projection.as_deref(),
            text(&input.selection), arguments.as_deref(), text(&input.sort_order))?;
        let reference = cursor.as_ref().map(|cursor| cursor.as_c_reference());
        receive(output, reference.as_ref().map_or(ptr::null(), |reference| reference), ptr::null());
        // The synchronous resident receiver retained the same original Cursor
        // before this local lease retires; no close or rows copy is inserted.
        Ok(())
    })();
    result.map_or_else(crate::error::Error::into_provider_failure, |_| Failure::success())
}
// API: M:android.content.ContentProvider#getType(android.net.Uri)
unsafe extern "C" fn get_type(instance: *mut c_void, _attribution: *const image::Attribution,
    uri: *const image::UriReference, output: *mut c_void, receive: image::TextReceiver) -> Failure {
    finish((|| {
        let uri = uri.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let text = provider(instance)?.get_type(&Uri::from_reference(uri))
            .map_err(crate::error::Error::into_callback_failure)?;
        receive(output, native_database_cursor_client::Text {
            data: text.as_ref().map_or(ptr::null(), Vec::as_ptr),
            length: text.as_ref().map_or(0, Vec::len) });
        Ok(())
    })())
}
// API: M:android.content.ContentProvider#insert(android.net.Uri,android.content.ContentValues)
unsafe extern "C" fn insert(instance: *mut c_void, _attribution: *const image::Attribution,
    _uri: *const image::UriReference, _values: *const native_content_values_abi::Reference,
    _output: *mut c_void, _receive: image::UriReceiver) -> Failure {
    finish(provider(instance).and_then(|_| Err(boundary("CalendarProvider2 insert has no reached consumer"))))
}

// API: M:android.content.ContentProvider#delete(android.net.Uri,String,String[])
unsafe extern "C" fn delete(instance: *mut c_void, _attribution: *const image::Attribution,
    _input: *const image::Delete, _output: *mut i32) -> Failure {
    finish(provider(instance).and_then(|_| Err(boundary("CalendarProvider2 delete has no reached consumer"))))
}

// CalendarProvider2 inherits the original empty memory callbacks. The other
// two operations expose the lifetime/identity of this same factory result.
// API: M:android.content.ContentProvider#onLowMemory(), M:android.content.ContentProvider#onTrimMemory(int), M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn dispatch(instance: *mut c_void, input: *const image::DomainRequest,
    output: *mut image::DomainResponse, status: *mut i32) -> *mut c_void {
    let Some(status) = status.as_mut() else {
        return boundary("missing Provider lifecycle status").into_owned_handle();
    };
    *status = 1;
    let result = (|| {
        provider(instance)?;
        let input = input.as_ref().ok_or_else(|| boundary("missing Provider lifecycle request"))?;
        let output = output.as_mut().ok_or_else(|| boundary("missing Provider lifecycle response"))?;
        if input.struct_size != size_of::<image::DomainRequest>() as u32 || input.reserved != 0
            || input.handle_count != 0 || output.struct_size != size_of::<image::DomainResponse>() as u32
            || output.reserved != 0 {
            return Err(boundary("invalid Provider lifecycle carrier"));
        }
        output.payload_size = 0; output.handle_count = 0; output.error_size = 0;
        let bytes: Vec<u8> = match input.operation {
            3 if input.payload_size == 0 => Vec::new(),
            4 if input.payload_size == 4 && !input.payload.is_null() => Vec::new(),
            5 if input.payload_size == 0 => (instance as usize as u64).to_le_bytes().to_vec(),
            6 if input.payload_size == 0 => vec![1],
            _ => return Err(boundary("CalendarProvider2 legacy operation is not paired")),
        };
        if bytes.len() as u64 > output.payload_capacity || (!bytes.is_empty() && output.payload.is_null()) {
            return Err(boundary("Provider lifecycle output is too small"));
        }
        if !bytes.is_empty() { ptr::copy_nonoverlapping(bytes.as_ptr(), output.payload, bytes.len()); }
        output.payload_size = bytes.len() as u64;
        Ok(())
    })();
    match result { Ok(()) => { *status = 0; ptr::null_mut() }, Err(error) => error.into_owned_handle() }
}

unsafe fn text(value: &native_content_resolver_abi::Utf16String) -> Option<&[u16]> {
    if value.is_null { None } else if value.len == 0 { Some(&[]) }
    else { Some(std::slice::from_raw_parts(value.data, value.len)) }
}
unsafe fn string_array(values: *const native_content_resolver_abi::Utf16String,
    length: usize, present: bool) -> Option<Vec<Option<Vec<u16>>>> {
    if !present { return None; }
    let values = if length == 0 { &[] } else { std::slice::from_raw_parts(values, length) };
    Some(values.iter().map(|value| text(value).map(<[u16]>::to_vec)).collect())
}


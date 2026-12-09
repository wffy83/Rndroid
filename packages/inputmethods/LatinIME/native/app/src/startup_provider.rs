// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LatinIME's manifest-selected Startup provider and its same-APK class cohort.
//! AndroidX initialization stays in the original APK-bundled startup-runtime crate.
use super::Component;
use native_content_provider_client::ContentProvider;
use native_content_provider_image_abi as image;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::size_of, panic::{catch_unwind, AssertUnwindSafe},
    ptr, sync::{Arc, Mutex, Weak}};

mod resources { include!(concat!(env!("OUT_DIR"), "/native_latinime_startup_resource_ids.rs")); }
const CLASS: &str = "androidx.startup.InitializationProvider";
const MAX_PAYLOAD: u64 = 1024 * 1024;

// ClassLoader-only static publication is weak. Actual Application/Provider
// allocations own the same fields; no process-global strong image/Context root.
static CLASSES: Mutex<Option<Weak<ClassFields>>> = Mutex::new(None);
pub(super) struct ClassFields {
    startup: native_androidx_startup_runtime::ClassFields,
}
pub(super) fn class_fields() -> Arc<ClassFields> {
    let mut published = CLASSES.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(fields) = published.as_ref().and_then(Weak::upgrade) { return fields; }
    let fields = Arc::new(ClassFields { startup: native_androidx_startup_runtime::ClassFields::new() });
    *published = Some(Arc::downgrade(&fields));
    fields
}
impl Drop for ClassFields {
    fn drop(&mut self) {
        let retired = {
            let mut published = CLASSES.lock().unwrap_or_else(|error| error.into_inner());
            if published.as_ref().map_or(false, |fields| std::ptr::eq(fields.as_ptr(), self)) {
                published.take()
            } else { None }
        };
        drop(retired); // no final foreign release while the publication storage is locked.
    }
}

struct InitializationProvider {
    superclass: ContentProvider,
    classes: Arc<ClassFields>,
}
impl InitializationProvider {
    fn new() -> Result<Self, CallbackFailure> {
        // Original inherited constructor first. Class-field publication does not
        // require an attached Context/Application or run the initializer early.
        let superclass = ContentProvider::new()?;
        Ok(Self { superclass, classes: class_fields() })
    }
    unsafe fn attach_info(&self, attachment: &image::Attachment) -> Result<(), CallbackFailure> {
        attachment.validate()?;
        let source = attachment.source_binding()?;
        let _root = source.rooted().ok_or_else(|| boundary("Startup Provider Application retired"))?;
        if image::attach_superclass(attachment, self.superclass.as_reference(),
            &"InitializationProvider".encode_utf16().collect::<Vec<_>>())? {
            let context = attachment.context.as_ref().map(native_context_sdk::Context::from_borrowed);
            // Real PM GET_META_DATA and same-APK marker reads are mandatory,
            // even though this APK's actual merged provider has no metadata.
            // Never substitute a local empty list or pretend an initializer ran.
            native_androidx_startup_runtime::provider_on_create(&self.classes.startup,
                context.as_ref(), &source, resources::ANDROIDX_STARTUP,
                |_, _, _| Err(boundary("LatinIME metadata-selected initializer is not paired")))?;
        }
        Ok(())
    }
}

static OPERATIONS: image::OperationsV3 = image::OperationsV3 {
    legacy: image::OperationsV1 { struct_size: size_of::<image::OperationsV3>() as u32,
        reserved: 0, domain: image::DOMAIN, dispatch: Some(dispatch) },
    attach, provider_name, query, get_type, insert, delete, superclass, call, provider_simple_name,
};

pub(super) unsafe fn instantiate(request: *const image::FactoryRequest, output: *mut Component) -> i32 {
    let Some(output) = output.as_mut() else { return 1; };
    *output = Component { struct_size: 0, interface_abi_version: 0, interface_struct_size: 0,
        reserved: 0, instance: ptr::null_mut(), operations: ptr::null(), destroy_instance: None,
        application_base: native_application_abi::ReferenceTransfer::empty() };
    let Some(request) = request.as_ref() else { return 1; };
    if request.struct_size != size_of::<image::FactoryRequest>() as u32 || request.reserved != 0
        || request.original_failure.is_null()
        || (request.split_name.len != 0 && request.split_name.data.is_null()) { return 1; }
    *request.original_failure = ptr::null_mut();
    let class = match image::string(request.class_name) { Ok(class) => class, Err(_) => return 1 };
    if class != CLASS { return 2; }
    let result = catch_unwind(AssertUnwindSafe(|| InitializationProvider::new().map(|provider| {
        Component { struct_size: size_of::<Component>() as u32, interface_abi_version: image::VERSION,
            interface_struct_size: size_of::<image::OperationsV3>() as u32, reserved: 0,
            instance: Box::into_raw(Box::new(provider)).cast(), operations: ptr::addr_of!(OPERATIONS).cast(),
            destroy_instance: Some(destroy), application_base: native_application_abi::ReferenceTransfer::empty() }
    }))).unwrap_or_else(|_| Err(boundary("Startup Provider constructor panic")));
    match result {
        Ok(component) => { *output = component; 0 },
        Err(original) => { *request.original_failure = original.into_owned_handle(); 3 },
    }
}

// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn destroy(instance: *mut c_void) {
    if !instance.is_null() { drop(Box::from_raw(instance.cast::<InitializationProvider>())); }
}
unsafe fn provider<'a>(instance: *mut c_void) -> Result<&'a InitializationProvider, CallbackFailure> {
    instance.cast::<InitializationProvider>().as_ref().ok_or_else(|| boundary("null Startup Provider"))
}
fn finish(body: impl FnOnce() -> Result<(), CallbackFailure>) -> image::Failure {
    let result = catch_unwind(AssertUnwindSafe(body))
        .unwrap_or_else(|_| Err(boundary("Startup Provider API panic")));
    match result {
        Ok(()) => image::Failure::success(),
        Err(original) => native_database_cursor_client::dispatch_failure(original),
    }
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo), M:android.content.ContentProvider#onCreate()
unsafe extern "C" fn attach(instance: *mut c_void, attachment: *const image::Attachment) -> image::Failure {
    finish(|| provider(instance)?.attach_info(attachment.as_ref()
        .ok_or_else(|| boundary("null Startup Provider attachment"))?))
}
// API: C:android.content.ContentProvider#<init>()
unsafe extern "C" fn superclass(instance: *mut c_void) -> native_content_provider_abi::Reference {
    (*instance.cast::<InitializationProvider>()).superclass.as_reference()
}
// API: M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn query(_: *mut c_void, _: *const image::Attribution, _: *const image::CursorQuery,
    _: *mut c_void, _: image::CursorReceiver) -> image::Failure {
    finish(|| Err(native_androidx_startup_runtime::provider_disallowed_request()))
}
// API: M:android.content.ContentProvider#getType(android.net.Uri)
unsafe extern "C" fn get_type(_: *mut c_void, _: *const image::Attribution, _: *const image::UriReference,
    _: *mut c_void, _: image::TextReceiver) -> image::Failure {
    finish(|| Err(native_androidx_startup_runtime::provider_disallowed_request()))
}
// API: M:android.content.ContentProvider#insert(android.net.Uri,android.content.ContentValues)
unsafe extern "C" fn insert(_: *mut c_void, _: *const image::Attribution, _: *const image::UriReference,
    _: *const native_content_values_abi::Reference, _: *mut c_void, _: image::UriReceiver) -> image::Failure {
    finish(|| Err(native_androidx_startup_runtime::provider_disallowed_request()))
}
// API: M:android.content.ContentProvider#delete(android.net.Uri,String,String[])
unsafe extern "C" fn delete(_: *mut c_void, _: *const image::Attribution, _: *const image::Delete,
    _: *mut i32) -> image::Failure {
    finish(|| Err(native_androidx_startup_runtime::provider_disallowed_request()))
}
// API: M:android.content.ContentProvider#call(String,String,String,android.os.Bundle)
unsafe extern "C" fn call(_: *mut c_void, _: *const image::Attribution, _: *const image::Call,
    output: *mut c_void, receive: image::CallReceiver) -> image::Failure {
    // Original inherited ContentProvider.call returns actual null, not an empty Bundle.
    receive(output, ptr::null());
    image::Failure::success()
}
// API: M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn provider_name(_: *mut c_void, output: *mut c_void,
    receive: image::TextReceiver) -> image::Failure {
    let name: Vec<u16> = CLASS.encode_utf16().collect();
    receive(output, image::Text { data: name.as_ptr(), length: name.len() });
    image::Failure::success()
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo)
unsafe extern "C" fn provider_simple_name(_: *mut c_void, output: *mut c_void,
    receive: image::TextReceiver) -> image::Failure {
    let name: Vec<u16> = "InitializationProvider".encode_utf16().collect();
    receive(output, image::Text { data: name.as_ptr(), length: name.len() });
    image::Failure::success()
}
// API: M:android.content.ContentProvider#onLowMemory(), M:android.content.ContentProvider#onTrimMemory(int), M:android.content.ContentProvider#update(android.net.Uri,android.content.ContentValues,String,String[]), M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn dispatch(instance: *mut c_void, request: *const image::DomainRequest,
    response: *mut image::DomainResponse, status: *mut i32) -> *mut c_void {
    let Some(status) = status.as_mut() else { return boundary("null Startup Provider status").into_owned_handle(); };
    *status = 1;
    let result = catch_unwind(AssertUnwindSafe(|| {
        let request = request.as_ref().ok_or_else(|| boundary("null Startup Provider request"))?;
        let response = response.as_mut().ok_or_else(|| boundary("null Startup Provider response"))?;
        if request.struct_size != size_of::<image::DomainRequest>() as u32 || request.reserved != 0
            || request.handle_count != 0 || !request.handles.is_null() || request.payload_size > MAX_PAYLOAD
            || (request.payload_size != 0 && request.payload.is_null())
            || response.struct_size != size_of::<image::DomainResponse>() as u32 || response.reserved != 0
            || response.payload_capacity > MAX_PAYLOAD
            || (response.payload_capacity != 0 && response.payload.is_null()) {
            return Err(boundary("unpaired Startup Provider domain receipt"));
        }
        provider(instance)?;
        response.payload_size = 0; response.handle_count = 0; response.error_size = 0;
        let reply = match (request.operation, request.payload_size) {
            (3, 0) | (4, 4) => Vec::new(), // original empty inherited memory callbacks.
            (5, 0) => (instance as usize as u64).to_le_bytes().to_vec(),
            (6, 0) => vec![1], // same live allocation, not initializer readiness.
            (7, _) | (9, _) => return Err(native_androidx_startup_runtime::provider_disallowed_request()),
            _ => return Err(boundary("unpaired Startup Provider lifecycle operation")),
        };
        if reply.len() > response.payload_capacity as usize {
            return Err(boundary("Startup Provider response capacity is insufficient"));
        }
        if !reply.is_empty() { ptr::copy_nonoverlapping(reply.as_ptr(), response.payload, reply.len()); }
        response.payload_size = reply.len() as u64;
        Ok(())
    })).unwrap_or_else(|_| Err(boundary("Startup Provider lifecycle panic")));
    match result {
        Ok(()) => { *status = 0; ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
fn boundary(message: &'static str) -> CallbackFailure { super::latin_ime::invariant(message) }

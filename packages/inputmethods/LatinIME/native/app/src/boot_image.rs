// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LatinIME's original merged CoreComponentFactory/default Application and
//! SystemBroadcastReceiver over ActivityThread's existing typed image contracts.
use super::{Component, Decoder, FactoryRequest, LifecycleRequest, LifecycleResponse, PACKAGE};
use native_application_client::Application;
use native_handler_runtime::CallbackFailure;
use native_view_client::{DeclaredViewConstructor, DeclaredViewFactory};
use std::{ffi::c_void, mem::size_of, ptr, sync::Arc};

const RECEIVER: &str = "com.android.inputmethod.latin.SystemBroadcastReceiver";
#[repr(C)]
struct Operations {
    struct_size: u32, reserved: u32, domain: u64,
    dispatch: unsafe extern "C" fn(*mut c_void, *const LifecycleRequest,
        *mut LifecycleResponse, *mut i32) -> *mut c_void,
}
use native_system_resources_client::ImageResourcesResult as ResourceResult;
#[repr(C)]
struct ApplicationOperations {
    prefix: Operations,
    get_resources: unsafe extern "C" fn(*mut c_void, *mut ResourceResult) -> *mut c_void,
    // Original nullable drawable constructor and LoadedApk view constructor.
    create_declared_drawable: Option<unsafe extern "C" fn(*const u16, usize, *mut bool,
        *mut native_application_abi::Reference) -> *mut c_void>,
    create_declared_view: Option<DeclaredViewConstructor>,
}
static APPLICATION: ApplicationOperations = ApplicationOperations {
    prefix: Operations { struct_size: size_of::<ApplicationOperations>() as u32,
        reserved: 0, domain: 0x4150_504c_4943_4154, dispatch: application_dispatch },
    get_resources: application_resources,
    create_declared_drawable: None,
    create_declared_view: Some(super::keyboard_view::KeyboardViewFactory::CREATE),
};
static RECEIVER_OPERATIONS: Operations = Operations {
    struct_size: size_of::<Operations>() as u32, reserved: 0,
    domain: 0x5245_4345_4956_4552, dispatch: receiver_dispatch,
};
// The Android object is still the SAME default Application base. This opaque
// image allocation additionally owns only its original APK class-cohort fields.
// No class/cache holds a strong Application or a self-unmapping image lease.
struct ApplicationInstance {
    _classes: Arc<super::startup_provider::ClassFields>,
    base: Application,
}
fn boundary(message: &'static str) -> CallbackFailure { super::latin_ime::invariant(message) }
fn empty_component() -> Component {
    Component { struct_size: 0, interface_abi_version: 0, interface_struct_size: 0,
        reserved: 0, instance: ptr::null_mut(), operations: ptr::null(),
        destroy_instance: None, application_base: native_application_abi::ReferenceTransfer::empty() }
}

// The merged AndroidX factory delegates to AppComponentFactory's actual Application
// constructor. This default class does not implement CompatWrapped and is unchanged.
// No APP-owned Application state or attach substitute is introduced.
// API: M:android.app.AppComponentFactory#instantiateApplication(ClassLoader,String)
#[no_mangle]
unsafe extern "C" fn native_latinime_instantiate_application_v2(
    request: *const FactoryRequest, output: *mut Component) -> i32 {
    let Some(output) = output.as_mut() else { return 1; };
    *output = empty_component();
    let Some(request) = request.as_ref() else { return 1; };
    if request.struct_size != size_of::<FactoryRequest>() as u32 || request.reserved != 0
        || request.original_failure.is_null() || request.class_name.size != 0
        || !request.host_context.is_null() || request.host_dispatch.is_some() { return 1; }
    *request.original_failure = ptr::null_mut();
    let Ok(payload) = super::payload(request.payload, request.payload_size) else { return 1; };
    let Ok(facts) = native_application_client::image_facts::ApplicationFacts::decode(payload)
        else { return 1; };
    if facts.package_name != PACKAGE || facts.process_name != PACKAGE
        || facts.application_class_name != "android.app.Application"
        || facts.app_component_factory != Some("androidx.core.app.CoreComponentFactory") {
        return 2;
    }
    match std::panic::catch_unwind(|| {
        let base = Application::new();
        let instance = Box::new(ApplicationInstance {
            _classes: super::startup_provider::class_fields(), base,
        });
        // Allocate the holder before transferring the extra same-base lease.
        let application_base = instance.base.owner_reference().clone().into_image_transfer();
        Component { struct_size: size_of::<Component>() as u32, interface_abi_version: 7,
            interface_struct_size: size_of::<ApplicationOperations>() as u32, reserved: 0,
            instance: Box::into_raw(instance).cast(), operations: ptr::addr_of!(APPLICATION).cast(),
            destroy_instance: Some(destroy_application), application_base }
    }) {
        Ok(component) => { *output = component; 0 },
        Err(_) => {
            *request.original_failure = boundary("LatinIME Application constructor panic").into_owned_handle();
            3
        }
    }
}

// This is the image allocation's final release, not Application.onTerminate.
// The resident host retains its separate image root until this call RETURNS.
// API: M:android.app.AppComponentFactory#instantiateApplication(ClassLoader,String)
unsafe extern "C" fn destroy_application(instance: *mut c_void) {
    if !instance.is_null() { drop(Box::from_raw(instance.cast::<ApplicationInstance>())); }
}

// The original receiver has no independent instance fields. Its real pending result,
// Object identity, selected image and receiver allocation remain in Framework's
// NativeImageReceiver/NativeBroadcastReceiverObject, as for the existing Settings receipt.
// No dynamic receiver registration or invented Service instance occurs here.
// API: M:android.app.AppComponentFactory#instantiateReceiver(ClassLoader,String,android.content.Intent)
#[no_mangle]
unsafe extern "C" fn native_latinime_instantiate_receiver_v2(
    request: *const FactoryRequest, output: *mut Component) -> i32 {
    let Some(output) = output.as_mut() else { return 1; };
    *output = empty_component();
    let Some(request) = request.as_ref() else { return 1; };
    if request.struct_size != size_of::<FactoryRequest>() as u32 || request.reserved != 0
        || request.original_failure.is_null() || !request.host_context.is_null()
        || request.host_dispatch.is_some() || request.class_name.data.is_null() { return 1; }
    *request.original_failure = ptr::null_mut();
    if request.class_name.size != RECEIVER.len() || std::slice::from_raw_parts(
        request.class_name.data, request.class_name.size) != RECEIVER.as_bytes() { return 2; }
    let Ok(payload) = super::payload(request.payload, request.payload_size) else { return 1; };
    if validate_receiver_facts(payload).is_err() { return 1; }
    *output = Component { struct_size: size_of::<Component>() as u32, interface_abi_version: 2,
        interface_struct_size: size_of::<Operations>() as u32, reserved: 0,
        instance: ptr::null_mut(), operations: ptr::addr_of!(RECEIVER_OPERATIONS).cast(),
        destroy_instance: None, application_base: native_application_abi::ReferenceTransfer::empty() };
    0
}

fn validate_receiver_facts(payload: &[u8]) -> Result<(), ()> {
    let mut reader = Decoder { bytes: payload, offset: 0 };
    if reader.u32()? != 2 { return Err(()); }
    let component_package = reader.string()?;
    let class = reader.string()?;
    let package = reader.string()?;
    reader.u32()?; // Real PMS/AT defining uid is validated by the host, never fabricated here.
    let process = reader.string()?;
    let target = reader.u32()?;
    let permission = reader.optional_string()?;
    let exported = reader.bool()?;
    reader.bool()?; reader.bool()?; reader.u32()?; reader.bool()?;
    if reader.offset != payload.len() || component_package != PACKAGE || package != PACKAGE
        || process != PACKAGE || class != RECEIVER || target != 30 || permission.is_some()
        || !exported { return Err(()); }
    Ok(())
}

unsafe fn request<'a>(input: *const LifecycleRequest, output: *mut LifecycleResponse,
    status: *mut i32) -> Result<(&'a LifecycleRequest, &'a [u8]), CallbackFailure> {
    let status = status.as_mut().ok_or_else(|| boundary("LatinIME image lacks callback status"))?;
    *status = 1;
    let output = output.as_mut().ok_or_else(|| boundary("LatinIME image lacks callback response"))?;
    if output.struct_size != size_of::<LifecycleResponse>() as u32 || output.reserved != 0 {
        return Err(boundary("LatinIME callback response layout mismatch"));
    }
    output.payload_size = 0; output.error_size = 0; output.binder = ptr::null_mut();
    let input = input.as_ref().ok_or_else(|| boundary("LatinIME image lacks callback request"))?;
    if input.struct_size != size_of::<LifecycleRequest>() as u32 {
        return Err(boundary("LatinIME callback request layout mismatch"));
    }
    Ok((input, super::payload(input.payload, input.payload_size)
        .map_err(|_| boundary("LatinIME callback payload is malformed"))?))
}
fn finish(result: Result<Result<(), CallbackFailure>, Box<dyn std::any::Any + Send>>,
    status: *mut i32) -> *mut c_void {
    match result.unwrap_or_else(|_| Err(boundary("LatinIME image callback panic"))) {
        Ok(()) => { unsafe { *status = 0; } ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}

// API: M:android.app.Application#onCreate(), M:android.app.Application#onTerminate(), M:android.app.Application#onLowMemory(), M:android.app.Application#onTrimMemory(int)
unsafe extern "C" fn application_dispatch(instance: *mut c_void, input: *const LifecycleRequest,
    output: *mut LifecycleResponse, status: *mut i32) -> *mut c_void {
    finish(std::panic::catch_unwind(|| {
        let (input, payload) = request(input, output, status)?;
        let instance = instance.cast::<ApplicationInstance>().as_ref()
            .ok_or_else(|| boundary("LatinIME Application allocation is absent"))?;
        let base = instance.base.clone();
        match input.operation {
            2 if payload.is_empty() => base.on_create(),
            4 if payload.is_empty() => base.on_terminate(),
            6 if payload.is_empty() => base.on_low_memory()?,
            7 if payload.len() == 4 => base.on_trim_memory(i32::from_le_bytes(payload.try_into().unwrap()))?,
            _ => return Err(boundary("LatinIME Application lifecycle is not paired")),
        }
        Ok(())
    }), status)
}

// API: M:android.content.ContextWrapper#getResources()
unsafe extern "C" fn application_resources(instance: *mut c_void,
    output: *mut ResourceResult) -> *mut c_void {
    let result = std::panic::catch_unwind(|| {
        let output = output.as_mut().ok_or_else(|| boundary("LatinIME resources result is absent"))?;
        *output = ResourceResult::new(None);
        let instance = instance.cast::<ApplicationInstance>().as_ref()
            .ok_or_else(|| boundary("LatinIME resources Application is absent"))?;
        let base = instance.base.clone();
        *output = ResourceResult::new(base.resources_sdk_view()?);
        Ok::<(), CallbackFailure>(())
    }).unwrap_or_else(|_| Err(boundary("LatinIME resources callback panic")));
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.content.BroadcastReceiver#onReceive(android.content.Context,android.content.Intent)
unsafe extern "C" fn receiver_dispatch(_instance: *mut c_void, input: *const LifecycleRequest,
    output: *mut LifecycleResponse, status: *mut i32) -> *mut c_void {
    finish(std::panic::catch_unwind(|| {
        let (input, payload) = request(input, output, status)?;
        if input.operation != 1 { return Err(boundary("LatinIME receiver operation is unpaired")); }
        let outer = input.outer_application_reference.as_ref()
            .ok_or_else(|| boundary("LatinIME receiver selected Application is absent"))?;
        let context = input.receiver_context.as_ref()
            .ok_or_else(|| boundary("LatinIME selected receiver Context is absent"))?;
        // This method only reads Intent.getAction. Decode that actual prefix of
        // encode_delivery V2; do not read, flatten or reconstruct the unused extras,
        // sender/result fields or original PendingResult, which stay with Framework.
        let mut reader = Decoder { bytes: payload, offset: 0 };
        if reader.u32().map_err(|_| boundary("LatinIME receiver delivery lacks schema"))? != 2 {
            return Err(boundary("LatinIME receiver delivery schema mismatch"));
        }
        let action = reader.optional_string().map_err(|_| boundary("LatinIME receiver action is malformed"))?;
        let context = native_context_sdk::Context::from_borrowed(context);
        super::system_broadcast_receiver::on_receive(action, &context, outer)
    }), status)
}

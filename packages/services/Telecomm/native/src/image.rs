// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Telecom's independently loadable Native application image.
//!
//! The image owns the Telecom package process and the exact component Binder endpoint.  The
//! endpoint currently exposes the phase-550 loader handshake. The reached getDefaultPhoneApp
//! transaction reports its missing owner explicitly, never a successful null result.

#![allow(missing_docs)]
#![allow(clippy::missing_safety_doc)]

use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode};
use binder::unstable_api::AIBinder;
use binder::{declare_binder_interface, BinderFeatures, Interface, SpIBinder, StatusCode, Strong};
use native_telecom_loader_aidl::aidl::com::android::internal::telecom::ITelecomLoader::ITelecomLoader;
use std::ffi::c_void;
use std::ptr;

const SERVICE_CLASS: &str = "com.android.server.telecom.components.TelecomService";
const SERVICE_ABI: u32 = 4;
const SERVICE_DOMAIN: u64 = 0x5345_5256_4943_4520;
const SERVICE_ON_CREATE: u32 = 1;
const SERVICE_ON_BIND: u32 = 4;
const SERVICE_ON_UNBIND: u32 = 6;
const SERVICE_ON_DESTROY: u32 = 7;
const SERVICE_CONSTRUCTOR_FIELDS: u32 = 13;
const SERVICE_CONFIGURATION_CHANGED: u32 = 14;

// Existing SDK object reference layout. Borrowed synchronously only: Telecom
// inherits Service's empty callback and never interprets Configuration fields.
#[repr(C)]
struct ConfigurationReference {
    data: *const c_void,
    retain: unsafe extern "C" fn(*const c_void),
    release: unsafe extern "C" fn(*const c_void),
}

// The same SDK C-layout constructor view. This image owns no Framework Rust
// superclass, so its nullable constructor capability is genuinely absent.
#[repr(C)]
struct ServiceConstructorFields {
    struct_size: u32,
    reserved: u32,
    class_name: *const u16,
    class_name_size: usize,
    simple_class_name: *const u16,
    simple_class_name_size: usize,
    abstract_input_method_service: *const c_void,
    wallpaper_service: *const c_void,
    wallpaper_virtual: *const c_void,
    identity_hash_code: i32,
}
#[repr(C)]
struct ServiceConstructorRequest {
    output: *mut c_void,
    receive: Option<unsafe extern "C" fn(*mut c_void, *const ServiceConstructorFields)>,
}
const STATUS_OK: i32 = 0;
const STATUS_ERROR: i32 = 1;
const STATUS_COMPONENT_NOT_FOUND: i32 = 2;
const STATUS_CONSTRUCTION_FAILED: i32 = 3;

#[repr(C)]
pub struct FfiFactoryRequestV2 {
    struct_size: u32,
    reserved: u32,
    class_name: Utf8View,
    payload: *const u8,
    payload_size: u64,
    host_context: *const c_void,
    host_dispatch: Option<unsafe extern "C" fn(
        *const c_void,
        *const FfiLifecycleRequestV2,
        *mut FfiLifecycleResponseV2,
    ) -> i32>,
    original_failure: *mut *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Utf8View {
    data: *const u8,
    size: usize,
}

pub use native_application_abi::image::Component as FfiComponent;

#[repr(C)]
struct FfiLifecycleRequestV2 {
    struct_size: u32,
    operation: u32,
    payload: *const u8,
    payload_size: u64,
    host_context: *const c_void,
    host_dispatch: Option<unsafe extern "C" fn(
        *const c_void,
        *const FfiLifecycleRequestV2,
        *mut FfiLifecycleResponseV2,
    ) -> i32>,
    outer_application_reference: *const c_void,
    receiver_context: *const c_void,
    source_binding: *const c_void,
}

#[repr(C)]
struct FfiLifecycleResponseV2 {
    struct_size: u32,
    reserved: u32,
    payload: *mut u8,
    payload_capacity: u64,
    payload_size: u64,
    error_buffer: *mut u8,
    error_capacity: u32,
    error_size: u32,
    binder: *mut AIBinder,
}

#[repr(C)]
struct LifecycleOperationsV2 {
    struct_size: u32,
    reserved: u32,
    domain: u64,
    dispatch: Option<unsafe extern "C" fn(
        *mut c_void,
        *const FfiLifecycleRequestV2,
        *mut FfiLifecycleResponseV2,
    ) -> i32>,
}
#[repr(C)]
struct ServiceOperationsV3 {
    lifecycle: LifecycleOperationsV2,
    dispatch_typed: Option<unsafe extern "C" fn(*mut c_void, *const FfiLifecycleRequestV2,
        *mut FfiLifecycleResponseV2, *mut i32) -> *mut c_void>,
}

declare_binder_interface! {
    ITelecomServiceMinimal["com.android.internal.telecom.ITelecomService"] {
        native: BnTelecomService(on_transact_telecom_service),
        proxy: BpTelecomService,
    }
}

/// Minimal endpoint used to complete the real phase-550 loader handshake. Known, reached
/// unimplemented APIs must send an unchecked failure; genuine unknown transactions retain
/// Binder's UNKNOWN_TRANSACTION protocol rather than being rewritten as service failures.
pub trait ITelecomServiceMinimal: Interface + Send {}

struct TelecomServiceEndpoint;
impl Interface for TelecomServiceEndpoint {
    fn as_binder(&self) -> SpIBinder {
        unreachable!("Telecom service endpoint is always wrapped by its generated Binder")
    }
}
impl ITelecomServiceMinimal for TelecomServiceEndpoint {}
impl ITelecomServiceMinimal for BpTelecomService {}
impl ITelecomServiceMinimal for Binder<BnTelecomService> {}

fn on_transact_telecom_service(
    _service: &dyn ITelecomServiceMinimal,
    code: TransactionCode,
    _data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    if code == binder::binder_impl::FIRST_CALL_TRANSACTION + 21 {
        // ITelecomService.getDefaultPhoneApp has no arguments. Its original authority is
        // DefaultDialerCache.getDialtactsSystemDialerComponent, using the retained Telecom
        // Context Resources and system/override component. Those producers and Telecom Log
        // sessions remain P1; do not let an empty UNKNOWN_TRANSACTION reply decode as null.
        reply.write(&binder::Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
            Some("Native Telecom DefaultDialerCache.getDialtactsSystemDialerComponent is not implemented")))?;
        return Ok(());
    }
    Err(StatusCode::UNKNOWN_TRANSACTION)
}

struct TelecomLoader {
    service: Strong<dyn ITelecomServiceMinimal>,
}

impl Interface for TelecomLoader {
    fn as_binder(&self) -> SpIBinder {
        // This implementation is wrapped by the generated BnTelecomLoader below; it is never
        // called directly by the image host.
        unreachable!("TelecomLoader::as_binder is provided by the generated Binder wrapper")
    }
}

impl ITelecomLoader for TelecomLoader {
    fn r#createTelecomService(&self, _retriever: &SpIBinder) -> binder::Result<SpIBinder> {
        Ok(self.service.as_binder())
    }
}

// The generated ITelecomLoader implementation supplies the actual Interface implementation for
// the local Binder wrapper.  This helper is kept separate so no Binder object crosses the image
// C ABI except as an owned AIBinder strong reference.
fn make_loader(service: Strong<dyn ITelecomServiceMinimal>) -> Strong<dyn ITelecomLoader> {
    native_telecom_loader_aidl::aidl::com::android::internal::telecom::ITelecomLoader::BnTelecomLoader::new_binder(
        TelecomLoader { service }, BinderFeatures::default())
}

struct TelecomServiceInstance {
    loader: Strong<dyn ITelecomLoader>,
    _service: Strong<dyn ITelecomServiceMinimal>,
}


static SERVICE_OPERATIONS: ServiceOperationsV3 = ServiceOperationsV3 {
    lifecycle: LifecycleOperationsV2 {
        struct_size: std::mem::size_of::<ServiceOperationsV3>() as u32,
        reserved: 0, domain: SERVICE_DOMAIN, dispatch: Some(native_telecom_service_dispatch),
    },
    dispatch_typed: Some(native_telecom_service_dispatch_typed),
};
unsafe extern "C" fn native_telecom_service_dispatch_typed(instance: *mut c_void,
    request: *const FfiLifecycleRequestV2, response: *mut FfiLifecycleResponseV2, status: *mut i32) -> *mut c_void {
    *status = native_telecom_service_dispatch(instance, request, response);
    std::ptr::null_mut()
}

unsafe fn view_bytes(view: Utf8View) -> Option<&'static [u8]> {
    if view.size == 0 {
        return Some(&[]);
    }
    if view.data.is_null() {
        return None;
    }
    Some(std::slice::from_raw_parts(view.data, view.size))
}

unsafe fn init_response(response: *mut FfiLifecycleResponseV2) -> Result<&'static mut FfiLifecycleResponseV2, i32> {
    let response = response.as_mut().ok_or(STATUS_ERROR)?;
    if response.struct_size != std::mem::size_of::<FfiLifecycleResponseV2>() as u32
        || response.reserved != 0
        || response.payload.is_null()
        || response.error_buffer.is_null()
    {
        return Err(STATUS_ERROR);
    }
    response.payload_size = 0;
    response.error_size = 0;
    response.binder = ptr::null_mut();
    Ok(response)
}

unsafe fn write_error(response: &mut FfiLifecycleResponseV2, message: &str) -> i32 {
    let bytes = message.as_bytes();
    if bytes.len() > response.error_capacity as usize {
        return STATUS_ERROR;
    }
    ptr::copy_nonoverlapping(bytes.as_ptr(), response.error_buffer, bytes.len());
    response.error_size = bytes.len() as u32;
    STATUS_ERROR
}

unsafe extern "C" fn native_telecom_service_dispatch(
    instance: *mut c_void,
    request: *const FfiLifecycleRequestV2,
    response: *mut FfiLifecycleResponseV2,
) -> i32 {
    let response = match init_response(response) {
        Ok(value) => value,
        Err(status) => return status,
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let instance = (instance as *mut TelecomServiceInstance)
            .as_mut()
            .ok_or_else(|| "missing Telecom service instance".to_owned())?;
        let request = request
            .as_ref()
            .ok_or_else(|| "missing Telecom lifecycle request".to_owned())?;
        if request.struct_size != std::mem::size_of::<FfiLifecycleRequestV2>() as u32
            || request.payload_size > 1024 * 1024
            || (request.payload_size != 0 && request.payload.is_null())
        {
            return Err("malformed Telecom lifecycle request".to_owned());
        }
        match request.operation {
            SERVICE_CONFIGURATION_CHANGED => {
                if request.payload_size != std::mem::size_of::<ConfigurationReference>() as u64
                    || request.payload.is_null() {
                    return Err("invalid Service Configuration reference".into());
                }
                if (*request.payload.cast::<ConfigurationReference>()).data.is_null() {
                    return Err("null Service Configuration object".into());
                }
                // Actual TelecomService has no onConfigurationChanged override.
                Ok(())
            }
            SERVICE_CONSTRUCTOR_FIELDS => {
                if request.payload_size != std::mem::size_of::<ServiceConstructorRequest>() as u64 {
                    return Err("invalid Service constructor request".into());
                }
                let query = &*request.payload.cast::<ServiceConstructorRequest>();
                let receive = query.receive.ok_or_else(|| "Service constructor receiver is absent".to_owned())?;
                let name: Vec<u16> = SERVICE_CLASS.encode_utf16().collect();
                let simple: Vec<u16> = "TelecomService".encode_utf16().collect();
                let fields = ServiceConstructorFields {
                    struct_size: std::mem::size_of::<ServiceConstructorFields>() as u32, reserved: 0,
                    class_name: name.as_ptr(), class_name_size: name.len(),
                    simple_class_name: simple.as_ptr(), simple_class_name_size: simple.len(),
                    abstract_input_method_service: ptr::null(), wallpaper_service: ptr::null(),
                    wallpaper_virtual: ptr::null(),
                    identity_hash_code: instance as *const TelecomServiceInstance as usize as u32 as i32,
                };
                receive(query.output, &fields);
                Ok(())
            }
            SERVICE_ON_CREATE | SERVICE_ON_DESTROY => Ok(()),
            SERVICE_ON_BIND => {
                let raw = instance.loader.as_binder().as_raw();
                AIBinder_incStrong(raw);
                response.binder = raw;
                Ok(())
            }
            SERVICE_ON_UNBIND => {
                if response.payload_capacity < 1 {
                    return Err("Telecom unbind response buffer is too small".to_owned());
                }
                *response.payload = 0;
                response.payload_size = 1;
                Ok(())
            }
            _ => Err(format!(
                "Telecom Native service lifecycle operation {} is not implemented",
                request.operation
            )),
        }
    }));
    match result {
        Ok(Ok(())) => STATUS_OK,
        Ok(Err(error)) => write_error(response, &error),
        Err(_) => write_error(response, "Telecom Native service lifecycle panicked"),
    }
}

unsafe extern "C" fn destroy_instance(instance: *mut c_void) {
    if !instance.is_null() {
        drop(Box::from_raw(instance.cast::<TelecomServiceInstance>()));
    }
}

unsafe fn instantiate_service(
    request: *const FfiFactoryRequestV2,
    output: *mut FfiComponent,
) -> i32 {
    let Some(request) = request.as_ref() else { return STATUS_CONSTRUCTION_FAILED };
    let Some(output) = output.as_mut() else { return STATUS_CONSTRUCTION_FAILED };
    if request.struct_size != std::mem::size_of::<FfiFactoryRequestV2>() as u32
        || request.reserved != 0
        || request.original_failure.is_null()
    {
        return STATUS_CONSTRUCTION_FAILED;
    }
    *request.original_failure = ptr::null_mut();
    let Some(class) = view_bytes(request.class_name) else { return STATUS_CONSTRUCTION_FAILED };
    if class != SERVICE_CLASS.as_bytes() {
        return STATUS_COMPONENT_NOT_FOUND;
    }
    let service = BnTelecomService::new_binder(TelecomServiceEndpoint, BinderFeatures::default());
    let loader = make_loader(service.clone());
    let instance = Box::new(TelecomServiceInstance { loader, _service: service });
    output.struct_size = std::mem::size_of::<FfiComponent>() as u32;
    output.interface_abi_version = SERVICE_ABI;
    output.interface_struct_size = std::mem::size_of::<ServiceOperationsV3>() as u32;
    output.reserved = 0;
    output.instance = Box::into_raw(instance).cast();
    output.operations = (&SERVICE_OPERATIONS as *const ServiceOperationsV3).cast();
    output.destroy_instance = Some(destroy_instance);
    output.application_base = native_application_abi::ReferenceTransfer::empty();
    STATUS_OK
}

#[no_mangle]
pub unsafe extern "C" fn native_telecom_instantiate_service_v2(
    request: *const FfiFactoryRequestV2,
    output: *mut FfiComponent,
) -> i32 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| instantiate_service(request, output)))
        .unwrap_or(STATUS_CONSTRUCTION_FAILED)
}

#[no_mangle]
pub unsafe extern "C" fn native_telecom_instantiate_application_v2(
    _request: *const FfiFactoryRequestV2,
    _output: *mut FfiComponent,
) -> i32 {
    STATUS_COMPONENT_NOT_FOUND
}

#[no_mangle]
pub unsafe extern "C" fn native_telecom_instantiate_receiver_v2(
    _request: *const FfiFactoryRequestV2,
    _output: *mut FfiComponent,
) -> i32 {
    STATUS_COMPONENT_NOT_FOUND
}

#[no_mangle]
pub unsafe extern "C" fn native_telecom_instantiate_provider_v1(
    _request: *const c_void,
    _output: *mut FfiComponent,
) -> i32 {
    STATUS_COMPONENT_NOT_FOUND
}

#[no_mangle]
pub unsafe extern "C" fn native_telecom_instantiate_backup_agent_v1(
    _request: *const c_void,
    _output: *mut FfiComponent,
) -> i32 {
    STATUS_COMPONENT_NOT_FOUND
}

extern "C" {
    fn AIBinder_incStrong(binder: *mut AIBinder);
}

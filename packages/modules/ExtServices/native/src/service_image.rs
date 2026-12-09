// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The selected CacheQuotaServiceImpl image factory and ActivityThread lifecycle adapter.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::Arc;

use binder::SpIBinder;
use native_service_context_client::{
    BaseContextRequest, ServiceContext, SERVICE_HOST_BASE_CONTEXT,
};

use super::application::{self, Decoder, ExtServicesApplication};
use super::cache_quota_service::CacheQuotaService;
use super::explicit_health_check_service::ExplicitHealthCheckService;
use super::notification_assistant::NotificationAssistant;
use super::{
    Component, FactoryRequest, LifecycleRequest, LifecycleResponse, IMAGE_CONSTRUCTION_FAILED,
    IMAGE_INVALID_ARGUMENT, IMAGE_OK,
};
use native_handler_runtime::CallbackFailure;

const PACKAGE: &str = "android.ext.services";
const SERVICE_CLASS: &str = "android.ext.services.storage.CacheQuotaServiceImpl";
const SERVICE_PERMISSION: &str = "android.permission.BIND_CACHE_QUOTA_SERVICE";
const HEALTH_SERVICE_CLASS: &str = "android.ext.services.watchdog.ExplicitHealthCheckServiceImpl";
const HEALTH_SERVICE_PERMISSION: &str = "android.permission.BIND_EXPLICIT_HEALTH_CHECK_SERVICE";
const ASSISTANT_CLASS: &str = "android.ext.services.notification.Assistant";
const ASSISTANT_PERMISSION: &str = "android.permission.BIND_NOTIFICATION_ASSISTANT_SERVICE";
const SERVICE_ABI: u32 = 4;
const SERVICE_DOMAIN: u64 = 0x5345_5256_4943_4520;
const HOST_DISPATCH_OK: i32 = 0;
const ON_CREATE: u32 = 1;
const ON_START_COMMAND: u32 = 2;
const ON_TASK_REMOVED: u32 = 3;
const ON_BIND: u32 = 4;
const ON_REBIND: u32 = 5;
const ON_UNBIND: u32 = 6;
const ON_DESTROY: u32 = 7;
const ON_TIMEOUT: u32 = 8;
const ON_LOW_MEMORY: u32 = 9;
const ON_TRIM_MEMORY: u32 = 10;

#[repr(C)]
struct ServiceOperations {
    struct_size: u32,
    reserved: u32,
    domain: u64,
    dispatch: Option<
        unsafe extern "C" fn(*mut c_void, *const LifecycleRequest, *mut LifecycleResponse) -> i32,
    >,
    dispatch_typed: Option<
        unsafe extern "C" fn(
            *mut c_void,
            *const LifecycleRequest,
            *mut LifecycleResponse,
            *mut i32,
        ) -> *mut c_void,
    >,
}

static OPERATIONS: ServiceOperations = ServiceOperations {
    struct_size: size_of::<ServiceOperations>() as u32,
    reserved: 0,
    domain: SERVICE_DOMAIN,
    dispatch: Some(dispatch),
    dispatch_typed: Some(dispatch_typed),
};

struct Instance {
    // The Service and its queued messages retain the same selected Application, never a second
    // Framework base or a process-wide ExtServices singleton.
    _application: Arc<ExtServicesApplication>,
    service: Service,
}
enum Service {
    CacheQuota(CacheQuotaService),
    ExplicitHealth(ExplicitHealthCheckService),
    NotificationAssistant(NotificationAssistant),
}
fn diagnostic(message: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
impl Service {
    fn on_create(&mut self, context: ServiceContext) -> Result<(), CallbackFailure> {
        match self {
            Self::CacheQuota(service) => service.on_create(context).map_err(diagnostic),
            Self::ExplicitHealth(service) => service.on_create(context),
            Self::NotificationAssistant(service) => service.on_create(context),
        }
    }
    fn on_bind(&self, request: &LifecycleRequest) -> Result<Option<SpIBinder>, CallbackFailure> {
        match self {
            Self::CacheQuota(service) => Ok(service.on_bind()),
            Self::ExplicitHealth(service) => {
                // NativeImageService supplies this actual Application/code binding on
                // the original onBind call, before its wrapper escapes to Binder/queue.
                let source = unsafe { request.source_binding.as_ref() }.ok_or_else(||
                    diagnostic("ExplicitHealthCheckService.onBind has no original source binding".into()))?;
                service.on_bind(source).map(Some)
            }
            Self::NotificationAssistant(service) => service.on_bind().map(Some),
        }
    }
    fn on_destroy(&mut self) -> Result<(), CallbackFailure> {
        match self {
            Self::CacheQuota(service) => {
                service.on_destroy();
                Ok(())
            }
            Self::ExplicitHealth(service) => {
                service.on_destroy();
                Ok(())
            }
            Self::NotificationAssistant(service) => service.on_destroy(),
        }
    }
}

pub(super) unsafe fn instantiate(
    image_context: *mut c_void,
    request: *const FactoryRequest,
    out_component: *mut Component,
) -> i32 {
    let Some(output) = (unsafe { out_component.as_mut() }) else {
        return IMAGE_INVALID_ARGUMENT;
    };
    *output = Component {
        struct_size: 0,
        interface_abi_version: 0,
        interface_struct_size: 0,
        reserved: 0,
        instance: ptr::null_mut(),
        operations: ptr::null(),
        destroy_instance: None,
        application_base: native_application_abi::ReferenceTransfer::empty(),
    };
    if image_context
        != ptr::addr_of!(super::native_extservices_image_context_v2)
            .cast_mut()
            .cast()
    {
        return IMAGE_INVALID_ARGUMENT;
    }
    let Some(request) = (unsafe { request.as_ref() }) else {
        return IMAGE_INVALID_ARGUMENT;
    };
    if request.struct_size != size_of::<FactoryRequest>() as u32
        || request.reserved != 0
        || request.original_failure.is_null()
        || request.host_context.is_null()
        || request.host_dispatch.is_none()
    {
        return IMAGE_INVALID_ARGUMENT;
    }
    unsafe { *request.original_failure = ptr::null_mut(); }
    let (class, permission) = match unsafe { application::view(request.class_name) } {
        Ok(SERVICE_CLASS) => (SERVICE_CLASS, SERVICE_PERMISSION),
        Ok(HEALTH_SERVICE_CLASS) => (HEALTH_SERVICE_CLASS, HEALTH_SERVICE_PERMISSION),
        Ok(ASSISTANT_CLASS) => (ASSISTANT_CLASS, ASSISTANT_PERMISSION),
        _ => return IMAGE_INVALID_ARGUMENT,
    };
    let Ok(payload) = (unsafe { application::bytes(request.payload, request.payload_size) }) else {
        return IMAGE_INVALID_ARGUMENT;
    };
    if validate_service_facts(payload, class, permission).is_err() {
        return IMAGE_INVALID_ARGUMENT;
    }
    let Ok(application) = application::current() else { return IMAGE_CONSTRUCTION_FAILED; };
    let service = if class == SERVICE_CLASS {
        Service::CacheQuota(CacheQuotaService::new(
            application::base(&application),
            application::user_id(&application),
        ))
    } else if class == HEALTH_SERVICE_CLASS {
        let service = match ExplicitHealthCheckService::new(
            application::base(&application), application::user_id(&application)) {
            Ok(service) => service,
            Err(original) => {
                unsafe { *request.original_failure = original.into_owned_handle(); }
                return IMAGE_CONSTRUCTION_FAILED;
            }
        };
        Service::ExplicitHealth(service)
    } else {
        Service::NotificationAssistant(NotificationAssistant::new(
            application::base(&application),
            application::user_id(&application),
        ))
    };
    *output = Component {
        struct_size: size_of::<Component>() as u32,
        interface_abi_version: SERVICE_ABI,
        interface_struct_size: size_of::<ServiceOperations>() as u32,
        reserved: 0,
        instance: Box::into_raw(Box::new(Instance {
            _application: application,
            service,
        }))
        .cast(),
        operations: ptr::addr_of!(OPERATIONS).cast(),
        destroy_instance: Some(destroy),
        application_base: native_application_abi::ReferenceTransfer::empty(),
    };
    IMAGE_OK
}

fn validate_service_facts(
    payload: &[u8],
    expected_class: &str,
    expected_permission: &str,
) -> Result<(), ()> {
    let mut decoder = Decoder::new(payload);
    if decoder.u32()? != 2 {
        return Err(());
    }
    let component_package = decoder.string()?;
    let class = decoder.string()?;
    let package = decoder.string()?;
    let _defining_uid = decoder.u32()?;
    let process = decoder.string()?;
    let target_sdk = decoder.i32()?;
    let _flags = decoder.u32()?;
    let _foreground_type = decoder.u32()?;
    let permission = decoder.optional_string()?;
    let exported = decoder.bool()?;
    let _instant_app = decoder.bool()?;
    let _persistent = decoder.bool()?;
    decoder.finish()?;
    if component_package != PACKAGE
        || package != PACKAGE
        || process != PACKAGE
        || class != expected_class
        || target_sdk != 34
        || permission.as_deref() != Some(expected_permission)
        || !exported
    {
        return Err(());
    }
    Ok(())
}

unsafe extern "C" fn destroy(instance: *mut c_void) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if !instance.is_null() {
            drop(unsafe { Box::from_raw(instance.cast::<Instance>()) });
        }
    }));
}

unsafe extern "C" fn dispatch(
    instance: *mut c_void,
    request: *const LifecycleRequest,
    response: *mut LifecycleResponse,
) -> i32 {
    let mut status = 1;
    let failure = unsafe { dispatch_typed(instance, request, response, &mut status) };
    if !failure.is_null() {
        let failure = unsafe { CallbackFailure::from_owned_handle(failure) };
        if let Some(response) = unsafe { response.as_mut() } {
            if response.struct_size == size_of::<LifecycleResponse>() as u32
                && response.reserved == 0
            {
                write_error(response, &failure.to_string());
            }
        }
    }
    status
}

unsafe extern "C" fn dispatch_typed(
    instance: *mut c_void,
    request: *const LifecycleRequest,
    response: *mut LifecycleResponse,
    status: *mut i32,
) -> *mut c_void {
    let Some(response) = (unsafe { response.as_mut() }) else {
        *status = 1;
        return diagnostic("missing Service lifecycle response".to_owned()).into_owned_handle();
    };
    if response.struct_size != size_of::<LifecycleResponse>() as u32 || response.reserved != 0 {
        *status = 1;
        return diagnostic("invalid Service lifecycle response".to_owned()).into_owned_handle();
    }
    response.payload_size = 0;
    response.error_size = 0;
    response.binder = ptr::null_mut();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let instance = unsafe { instance.cast::<Instance>().as_mut() }
            .ok_or_else(|| diagnostic("null ExtServices Service instance".to_owned()))?;
        let request = unsafe { request.as_ref() }
            .ok_or_else(|| diagnostic("missing Service lifecycle request".to_owned()))?;
        if request.struct_size != size_of::<LifecycleRequest>() as u32
            || request.host_context.is_null()
            || request.host_dispatch.is_none()
        {
            return Err(diagnostic("invalid Service lifecycle host ABI".to_owned()));
        }
        let payload = unsafe { application::bytes(request.payload, request.payload_size) }
            .map_err(|_| diagnostic("invalid Service lifecycle payload".to_owned()))?;
        match request.operation {
            native_service_context_client::SERVICE_CONFIGURATION_CHANGED => {
                use native_service_context_client::Configuration;
                if payload.len() != size_of::<Configuration>() {
                    return Err(diagnostic("invalid Service Configuration reference".into()));
                }
                let configuration = unsafe { &*payload.as_ptr().cast::<Configuration>() };
                if !configuration.has_original_owner() {
                    return Err(diagnostic("invalid Service Configuration object".into()));
                }
                // These three concrete Services inherit Service's empty
                // ComponentCallbacks implementation. Their actual constructor
                // result supplies no WindowProvider superclass capability.
            }
            native_service_context_client::SERVICE_CONSTRUCTOR_FIELDS => {
                use native_service_context_client::{ServiceConstructorFields, ServiceConstructorRequest};
                if payload.len() != size_of::<ServiceConstructorRequest>() {
                    return Err(diagnostic("invalid Service constructor request".into()));
                }
                let query = unsafe { &*payload.as_ptr().cast::<ServiceConstructorRequest>() };
                let receive = query.receive.ok_or_else(|| diagnostic("Service constructor receiver is absent".into()))?;
                // Constructor discriminant of this same allocation, never the
                // incoming factory request/manifest as a class-identity substitute.
                let (name, simple, identity_hash_code) = match &instance.service {
                    Service::CacheQuota(service) => (SERVICE_CLASS, "CacheQuotaServiceImpl",
                        service as *const CacheQuotaService as usize as u32 as i32),
                    Service::ExplicitHealth(service) => (HEALTH_SERVICE_CLASS, "ExplicitHealthCheckServiceImpl",
                        service as *const ExplicitHealthCheckService as usize as u32 as i32),
                    Service::NotificationAssistant(service) => (ASSISTANT_CLASS, "Assistant",
                        service as *const NotificationAssistant as usize as u32 as i32),
                };
                let name: Vec<u16> = name.encode_utf16().collect();
                let simple: Vec<u16> = simple.encode_utf16().collect();
                let fields = ServiceConstructorFields {
                    struct_size: size_of::<ServiceConstructorFields>() as u32, reserved: 0,
                    class_name: name.as_ptr(), class_name_size: name.len(),
                    simple_class_name: simple.as_ptr(), simple_class_name_size: simple.len(),
                    abstract_input_method_service: ptr::null(), wallpaper_service: ptr::null(),
                    wallpaper_virtual: ptr::null(), identity_hash_code };
                unsafe { receive(query.output, &fields); }
            }
            ON_CREATE => {
                require_empty(payload).map_err(diagnostic)?;
                let base_context = unsafe { service_base_context(request) }.map_err(diagnostic)?;
                instance.service.on_create(base_context)?;
            }
            ON_START_COMMAND => {
                decode_start_args(payload).map_err(diagnostic)?;
                // API-34 Service's inherited onStartCommand calls no-op onStart and returns
                // START_STICKY for this manifest's targetSdkVersion 34.
                write_payload(response, &1i32.to_le_bytes()).map_err(diagnostic)?;
            }
            ON_TASK_REMOVED => {
                decode_start_args(payload).map_err(diagnostic)?;
            }
            ON_BIND | ON_REBIND | ON_UNBIND => {
                decode_one_intent(payload).map_err(diagnostic)?;
                if request.operation == ON_BIND {
                    let binder = instance.service.on_bind(request)?;
                    write_bind(response, binder.as_ref()).map_err(diagnostic)?;
                } else if request.operation == ON_UNBIND {
                    write_payload(response, &[0]).map_err(diagnostic)?;
                }
            }
            ON_DESTROY => {
                require_empty(payload).map_err(diagnostic)?;
                instance.service.on_destroy()?;
            }
            ON_TIMEOUT | ON_TRIM_MEMORY => {
                decode_i32(payload).map_err(diagnostic)?;
            }
            ON_LOW_MEMORY => {
                require_empty(payload).map_err(diagnostic)?;
            }
            _ => {
                return Err(diagnostic(
                    "unknown ExtServices Service lifecycle operation".to_owned(),
                ))
            }
        }
        Ok(())
    }));
    match result {
        Ok(Ok(())) => {
            *status = 0;
            std::ptr::null_mut()
        }
        Ok(Err(error)) => {
            *status = 1;
            error.into_owned_handle()
        }
        Err(_) => {
            *status = 1;
            diagnostic("ExtServices Service callback panicked".to_owned()).into_owned_handle()
        }
    }
}

fn require_empty(payload: &[u8]) -> Result<(), String> {
    if payload.is_empty() {
        Ok(())
    } else {
        Err("unexpected Service lifecycle payload".to_owned())
    }
}

fn decode_i32(payload: &[u8]) -> Result<i32, String> {
    if payload.len() != 4 {
        return Err("invalid Service integer payload".to_owned());
    }
    Ok(i32::from_le_bytes(
        payload.try_into().expect("four-byte payload"),
    ))
}

fn decode_start_args(payload: &[u8]) -> Result<(), String> {
    let mut decoder = Decoder::new(payload);
    if decoder.u32().map_err(|_| "truncated Service args")? != 2 {
        return Err("invalid Service args schema".to_owned());
    }
    decoder.bool().map_err(|_| "invalid taskRemoved")?;
    decoder.i32().map_err(|_| "invalid startId")?;
    decoder.u32().map_err(|_| "invalid Service flags")?;
    if decoder.bool().map_err(|_| "invalid optional Intent")? {
        skip_intent(&mut decoder).map_err(|_| "invalid Service Intent")?;
    }
    let owner_length = decoder.u32().map_err(|_| "invalid Service owner payload")? as usize;
    decoder
        .take(owner_length)
        .map_err(|_| "truncated Service owner payload")?;
    decoder
        .finish()
        .map_err(|_| "trailing Service args bytes".to_owned())
}

fn decode_one_intent(payload: &[u8]) -> Result<(), String> {
    let mut decoder = Decoder::new(payload);
    if decoder.u32().map_err(|_| "truncated Service Intent")? != 2 {
        return Err("invalid Service Intent schema".to_owned());
    }
    skip_intent(&mut decoder).map_err(|_| "invalid Service Intent")?;
    decoder
        .finish()
        .map_err(|_| "trailing Service Intent bytes".to_owned())
}

fn skip_intent(decoder: &mut Decoder<'_>) -> Result<(), ()> {
    for _ in 0..5 {
        decoder.optional_string()?;
    }
    if decoder.bool()? {
        decoder.string()?;
        decoder.string()?;
    }
    let categories = decoder.u32()? as usize;
    if categories > 1024 * 1024 / 4 {
        return Err(());
    }
    for _ in 0..categories {
        decoder.string()?;
    }
    decoder.u32()?;
    decoder.optional_string()?;
    decoder.optional_string()?;
    if decoder.bool()? {
        decoder.i32()?;
    }
    decoder.optional_string()?;
    decoder.optional_string()?;
    decoder.bool()?;
    decoder.optional_string()?;
    if decoder.bool()? {
        decoder.i32()?;
    }
    decoder.optional_string()?; // input method ID
    if decoder.bool()? {
        decoder.i32()?; // UID
    }
    if decoder.bool()? {
        decoder.i32()?; // user handle
    }
    if decoder.bool()? {
        decoder.optional_string()?; // present, possibly null changed component name
    }
    if decoder.bool()? && decoder.bool()? {
        let count = decoder.u32()? as usize;
        // Each nullable name needs at least its presence byte within the existing
        // one-MiB payload bound; unlike categories, a null name has no length word.
        if count > 1024 * 1024 {
            return Err(());
        }
        for _ in 0..count {
            decoder.optional_string()?;
        }
    }
    if decoder.bool()? {
        decoder.bool()?; // don't kill app
    }
    if decoder.bool()? {
        decoder.optional_string()?; // present, possibly null reason
    }
    Ok(())
}

unsafe fn service_base_context(request: &LifecycleRequest) -> Result<ServiceContext, String> {
    unsafe extern "C" fn receive(output: *mut c_void, base: *const ServiceContext) {
        *unsafe {
            output
                .cast::<Option<Option<ServiceContext>>>()
                .as_mut()
                .expect("live output")
        } = Some(unsafe { base.as_ref().cloned() });
    }
    let mut base: Option<Option<ServiceContext>> = None;
    let query = BaseContextRequest {
        output: (&mut base as *mut Option<Option<ServiceContext>>).cast(),
        receive: Some(receive),
    };
    let call = LifecycleRequest {
        struct_size: size_of::<LifecycleRequest>() as u32,
        operation: SERVICE_HOST_BASE_CONTEXT,
        payload: (&query as *const BaseContextRequest).cast(),
        payload_size: size_of::<BaseContextRequest>() as u64,
        host_context: ptr::null(),
        host_dispatch: None,
        outer_application_reference: ptr::null(),
        receiver_context: ptr::null(),
        source_binding: ptr::null(),
    };
    let mut payload = [0u8; 1];
    let mut error = [0u8; 256];
    let mut reply = LifecycleResponse {
        struct_size: size_of::<LifecycleResponse>() as u32,
        reserved: 0,
        payload: payload.as_mut_ptr(),
        payload_capacity: payload.len() as u64,
        payload_size: 0,
        error_buffer: error.as_mut_ptr(),
        error_capacity: error.len() as u32,
        error_size: 0,
        binder: ptr::null_mut(),
    };
    let callback = request
        .host_dispatch
        .ok_or("missing Service host dispatch")?;
    let status = unsafe { callback(request.host_context, &call, &mut reply) };
    if !reply.binder.is_null() {
        unsafe { aibinder_dec_strong(reply.binder) };
        return Err("Service base Context returned unexpected Binder".to_owned());
    }
    if status != HOST_DISPATCH_OK || reply.payload_size != 0 {
        return Err(format!("Service base Context transfer failed: {status}"));
    }
    base.flatten()
        .ok_or("Service base Context absent before onCreate".to_owned())
}

fn write_payload(response: &mut LifecycleResponse, payload: &[u8]) -> Result<(), String> {
    if payload.len() > response.payload_capacity as usize
        || (!payload.is_empty() && response.payload.is_null())
    {
        return Err("Service lifecycle response buffer is too small".to_owned());
    }
    if !payload.is_empty() {
        unsafe { ptr::copy_nonoverlapping(payload.as_ptr(), response.payload, payload.len()) };
    }
    response.payload_size = payload.len() as u64;
    Ok(())
}

fn write_bind(response: &mut LifecycleResponse, binder: Option<&SpIBinder>) -> Result<(), String> {
    if response.payload_size != 0 || !response.binder.is_null() {
        return Err("Service bind response already populated".to_owned());
    }
    if let Some(binder) = binder {
        let raw: *mut c_void = unsafe { binder.as_raw() }.cast();
        if raw.is_null() {
            return Err("Service returned null Binder".to_owned());
        }
        unsafe { aibinder_inc_strong(raw) };
        response.binder = raw;
    }
    Ok(())
}

fn write_error(response: &mut LifecycleResponse, error: &str) {
    response.payload_size = 0;
    if !response.binder.is_null() {
        unsafe { aibinder_dec_strong(response.binder) };
        response.binder = ptr::null_mut();
    }
    let count = error.len().min(response.error_capacity as usize);
    if count > 0 && !response.error_buffer.is_null() {
        unsafe { ptr::copy_nonoverlapping(error.as_ptr(), response.error_buffer, count) };
        response.error_size = count as u32;
    }
}

extern "C" {
    #[link_name = "AIBinder_incStrong"]
    fn aibinder_inc_strong(binder: *mut c_void);
    #[link_name = "AIBinder_decStrong"]
    fn aibinder_dec_strong(binder: *mut c_void);
}

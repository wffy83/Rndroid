// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Service.java
// Copyright (C) 2006 The Android Open Source Project

//! Typed Service callbacks at the existing native package image boundary.
use super::{ServiceConstructorFields, ServiceConstructorRequest, SERVICE_CONFIGURATION_CHANGED,
    SERVICE_CONSTRUCTOR_FIELDS};
use binder::{unstable_api::AsNative, SpIBinder};
use native_application_abi::{image::{empty_component, Component, FactoryRequest, LifecycleRequest,
    LifecycleOperations, LifecycleResponse, ServiceOperations}, Context, Reference, SourceBinding};
use native_configuration_client::Configuration;
use native_handler_runtime::CallbackFailure;
use native_wallpaper_service_sdk::ServiceVirtualReference;
use std::{ffi::c_void, mem::{size_of, ManuallyDrop}, panic::{catch_unwind, AssertUnwindSafe},
    ptr, sync::atomic::AtomicI32};

/// The attached Context and Application capability loans for one Service callback.
pub struct ServiceCall<'a> {
    /// The original Service's nullable attached base.
    pub base: Option<&'a Context>,
    /// The same actual Application supplied by ActivityThread.
    pub application: Option<&'a Reference>,
    /// Its inward metadata for acquisitions by an actual retained consumer.
    pub source: Option<&'a SourceBinding>,
}

/// The actual Service override receiving the borrowed Configuration.
pub type ConfigurationChange<S> = fn(&S, &Configuration) -> Result<(), CallbackFailure>;

/// The original concrete Service behind the common constructor and lifecycle envelope.
pub trait ServiceComponent: Sized + 'static {
    /// Selected package from ServiceInfo.
    const PACKAGE: &'static str;
    /// Original classes the package factory constructs.
    const CLASSES: &'static [&'static str];
    /// Legacy scalar failure status for this image's existing host entry.
    const SCALAR_FAILURE: i32 = 1;
    /// The declared subclass configuration override, when it has one.
    const CONFIGURATION_CHANGED: Option<ConfigurationChange<Self>> = None;

    /// The actual constructed object's binary and simple class names.
    fn class(&self) -> (&'static str, &'static str);
    /// The original Object identity. Special superclass peers can supply their existing identity.
    fn identity(&self, hash: &AtomicI32) -> i32 { native_object_sdk::hash_code(hash) }
    /// Original object text for the same instance.
    fn object_text(&self, hash: i32) -> Result<Vec<u16>, CallbackFailure> {
        native_object_sdk::default_to_string(self.class().0, hash)
    }
    /// Constructor-issued WallpaperService base and its matching subclass virtuals.
    fn wallpaper(&self) -> Option<(&Reference, &ServiceVirtualReference)> { None }
    /// Original onCreate on the Service's owner after attach.
    fn on_create(&self, call: &ServiceCall<'_>) -> Result<(), CallbackFailure>;
    /// Original nullable onBind result, transferring one owned Binder.
    fn on_bind(&self, call: &ServiceCall<'_>) -> Result<Option<SpIBinder>, CallbackFailure>;
    /// Original onDestroy. The inherited implementation is empty.
    fn on_destroy(&self) -> Result<(), CallbackFailure> { Ok(()) }
}

struct Instance<T> {
    service: T,
    target_sdk: i32,
    identity: AtomicI32,
}

fn operations<T: ServiceComponent>() -> &'static ServiceOperations {
    const { &ServiceOperations {
        lifecycle: LifecycleOperations {
            struct_size: size_of::<ServiceOperations>() as u32,
            reserved: 0,
            domain: 0x5345_5256_4943_4520,
            dispatch: Some(dispatch::<T>),
        },
        dispatch_typed: Some(dispatch_typed::<T>),
    } }
}

/// Uses the package's original factory to construct the exact selected Service.
///
/// # Safety
/// The loaded image host lends a live request and exclusive output and failure slots.
pub unsafe fn instantiate<T: ServiceComponent>(
    request: *const FactoryRequest, output: *mut Component,
    construct: impl FnOnce(&'static str) -> Result<T, CallbackFailure>,
) -> i32 {
    let Some(output) = (unsafe { output.as_mut() }) else { return 1; };
    *output = empty_component();
    let Some(request) = (unsafe { request.as_ref() }) else { return 1; };
    if request.struct_size != size_of::<FactoryRequest>() as u32 || request.reserved != 0
        || request.original_failure.is_null() || request.class_name.data.is_null()
        || request.class_name.size > 1024 * 1024
        || request.host_context.is_null() || request.host_dispatch.is_none() {
        return 1;
    }
    unsafe { request.original_failure.write(ptr::null_mut()) };
    let name = unsafe { std::slice::from_raw_parts(request.class_name.data, request.class_name.size) };
    let Some(class) = T::CLASSES.iter().copied().find(|class| name == class.as_bytes()) else { return 2; };
    let Ok(payload) = (unsafe { payload(request.payload, request.payload_size) }) else { return 1; };
    let Some(target_sdk) = Facts::target_sdk(payload, T::PACKAGE, class) else { return 1; };
    let result = catch_unwind(AssertUnwindSafe(|| {
        let instance = Box::new(Instance {
            service: construct(class)?, target_sdk, identity: AtomicI32::new(0),
        });
        Ok::<_, CallbackFailure>(Component {
            struct_size: size_of::<Component>() as u32,
            interface_abi_version: 4,
            interface_struct_size: size_of::<ServiceOperations>() as u32,
            reserved: 0,
            instance: Box::into_raw(instance).cast(),
            operations: ptr::from_ref(operations::<T>()).cast(),
            destroy_instance: Some(destroy::<T>),
            application_base: native_application_abi::ReferenceTransfer::empty(),
        })
    })).unwrap_or_else(|_| Err(boundary("Service constructor panicked")));
    match result {
        Ok(component) => { *output = component; 0 }
        Err(failure) => { unsafe { request.original_failure.write(failure.into_owned_handle()) }; 3 }
    }
}

// API: M:android.app.AppComponentFactory#instantiateService(ClassLoader,String,android.content.Intent)
unsafe extern "C" fn destroy<T: ServiceComponent>(instance: *mut c_void) {
    if !instance.is_null() { drop(unsafe { Box::from_raw(instance.cast::<Instance<T>>()) }); }
}

// API: M:android.app.Service#onCreate(), M:android.app.Service#onBind(android.content.Intent), M:android.app.Service#onDestroy()
unsafe extern "C" fn dispatch<T: ServiceComponent>(instance: *mut c_void, request: *const LifecycleRequest,
    response: *mut LifecycleResponse) -> i32 {
    let mut status = 1;
    let original = unsafe { dispatch_typed::<T>(instance, request, response, &mut status) };
    if !original.is_null() {
        drop(unsafe { CallbackFailure::from_owned_handle(original) });
        return T::SCALAR_FAILURE;
    }
    status
}

// API: M:android.app.Service#onCreate(), M:android.app.Service#onBind(android.content.Intent), M:android.app.Service#onDestroy()
unsafe extern "C" fn dispatch_typed<T: ServiceComponent>(instance: *mut c_void,
    request: *const LifecycleRequest, response: *mut LifecycleResponse, status: *mut i32) -> *mut c_void {
    let Some(status) = (unsafe { status.as_mut() }) else {
        return boundary("Service callback lacks status output").into_owned_handle();
    };
    *status = 1;
    let result = catch_unwind(AssertUnwindSafe(|| {
        let response = unsafe { response.as_mut() }.ok_or_else(|| boundary("null Service response"))?;
        if response.struct_size != size_of::<LifecycleResponse>() as u32 || response.reserved != 0 {
            return Err(boundary("Service response layout mismatch"));
        }
        response.payload_size = 0;
        response.binder = ptr::null_mut();
        response.error_size = 0;
        let request = unsafe { request.as_ref() }.ok_or_else(|| boundary("null Service request"))?;
        if request.struct_size != size_of::<LifecycleRequest>() as u32
            || request.host_context.is_null() || request.host_dispatch.is_none() {
            return Err(boundary("Service request layout mismatch"));
        }
        let payload = unsafe { payload(request.payload, request.payload_size) }?;
        // Shared because onBind may reenter through this same object's wallpaper virtuals.
        let instance = unsafe { instance.cast::<Instance<T>>().as_ref() }
            .ok_or_else(|| boundary("null Service instance"))?;
        let call = ServiceCall {
            base: unsafe { request.receiver_context.as_ref() },
            application: unsafe { request.outer_application_reference.as_ref() },
            source: unsafe { request.source_binding.as_ref() },
        };
        unsafe { instance.dispatch(request.operation, payload, &call, response) }
    })).unwrap_or_else(|_| Err(boundary("Service lifecycle callback panicked")));
    match result {
        Ok(()) => { *status = 0; ptr::null_mut() }
        Err(original) => original.into_owned_handle(),
    }
}

impl<T: ServiceComponent> Instance<T> {
    unsafe fn dispatch(&self, operation: u32, payload: &[u8], call: &ServiceCall<'_>,
        response: &mut LifecycleResponse) -> Result<(), CallbackFailure> {
        match operation {
            1 => { require_empty(payload)?; self.service.on_create(call)?; }
            2 => {
                if payload.len() < 18 || payload[..4] != 2_u32.to_le_bytes() {
                    return Err(boundary("invalid Service start payload"));
                }
                // Inherited onStart is empty; the compatibility result uses ServiceInfo's SDK.
                write(response, &i32::from(self.target_sdk >= 5).to_le_bytes())?;
            }
            3 | 5 => {} // Inherited onTaskRemoved and onRebind.
            4 => {
                if let Some(mut binder) = self.service.on_bind(call)? {
                    response.binder = binder.as_native_mut().cast();
                    std::mem::forget(binder); // ActivityThread adopts this existing strong count.
                }
            }
            6 => write(response, &[0])?, // Inherited false onUnbind.
            7 => { require_empty(payload)?; self.service.on_destroy()?; }
            9 => require_empty(payload)?, // Inherited onLowMemory.
            10 if payload.len() == size_of::<i32>() => {} // Inherited onTrimMemory.
            11 => {
                require_empty(payload)?;
                let text = self.service.object_text(self.service.identity(&self.identity))?;
                let mut bytes = Vec::with_capacity(4 + text.len() * 2);
                bytes.extend_from_slice(&(text.len() as u32).to_le_bytes());
                for unit in text { bytes.extend_from_slice(&unit.to_le_bytes()); }
                write(response, &bytes)?;
            }
            12 => {
                require_empty(payload)?;
                write(response, &self.service.identity(&self.identity).to_le_bytes())?;
            }
            SERVICE_CONSTRUCTOR_FIELDS => unsafe { self.constructor_fields(payload) }?,
            SERVICE_CONFIGURATION_CHANGED => {
                if payload.len() != size_of::<Configuration>() {
                    return Err(boundary("invalid Service Configuration payload"));
                }
                if let Some(notify) = T::CONFIGURATION_CHANGED {
                    // The host retains the original Configuration through this synchronous loan.
                    let configuration = unsafe {
                        ptr::read_unaligned(payload.as_ptr().cast::<ManuallyDrop<Configuration>>())
                    };
                    if !configuration.has_original_owner() {
                        return Err(boundary("invalid Service Configuration owner"));
                    }
                    notify(&self.service, &configuration)?;
                }
            }
            _ => return Err(boundary("invalid Service lifecycle operation")),
        }
        Ok(())
    }

    unsafe fn constructor_fields(&self, payload: &[u8]) -> Result<(), CallbackFailure> {
        if payload.len() != size_of::<ServiceConstructorRequest>() {
            return Err(boundary("invalid Service constructor receiver"));
        }
        let query = unsafe { ptr::read_unaligned(payload.as_ptr().cast::<ServiceConstructorRequest>()) };
        let receive = query.receive.ok_or_else(|| boundary("missing Service constructor receiver"))?;
        let (class, simple) = self.service.class();
        let class: Vec<u16> = class.encode_utf16().collect();
        let simple: Vec<u16> = simple.encode_utf16().collect();
        let (wallpaper_service, wallpaper_virtual) = self.service.wallpaper().map_or(
            (ptr::null(), ptr::null()), |(base, virtuals)| (ptr::from_ref(base), ptr::from_ref(virtuals)));
        unsafe { receive(query.output, &ServiceConstructorFields {
            struct_size: size_of::<ServiceConstructorFields>() as u32,
            reserved: 0,
            class_name: class.as_ptr(),
            class_name_size: class.len(),
            simple_class_name: simple.as_ptr(),
            simple_class_name_size: simple.len(),
            abstract_input_method_service: ptr::null(),
            wallpaper_service,
            wallpaper_virtual,
            identity_hash_code: self.service.identity(&self.identity),
        }) };
        Ok(())
    }
}

unsafe fn payload<'a>(data: *const u8, size: u64) -> Result<&'a [u8], CallbackFailure> {
    match size {
        0 => Ok(&[]),
        1..=1_048_576 if !data.is_null() => Ok(unsafe { std::slice::from_raw_parts(data, size as usize) }),
        _ => Err(boundary("invalid Service payload")),
    }
}

fn require_empty(payload: &[u8]) -> Result<(), CallbackFailure> {
    if payload.is_empty() { Ok(()) } else { Err(boundary("unexpected Service payload")) }
}

fn write(response: &mut LifecycleResponse, bytes: &[u8]) -> Result<(), CallbackFailure> {
    if bytes.len() as u64 > response.payload_capacity || response.payload.is_null() {
        return Err(boundary("insufficient Service response storage"));
    }
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), response.payload, bytes.len()) };
    response.payload_size = bytes.len() as u64;
    Ok(())
}

struct Facts<'a>(&'a [u8]);

impl<'a> Facts<'a> {
    fn target_sdk(bytes: &'a [u8], package: &str, class: &str) -> Option<i32> {
        let mut facts = Self(bytes);
        if facts.int()? != 2 || facts.text()? != package || facts.text()? != class
            || facts.text()? != package {
            return None;
        }
        let _uid = facts.int()?;
        let _process = facts.text()?;
        let target = facts.int()? as i32;
        let _flags = facts.int()?;
        let _foreground_service_type = facts.int()?;
        if facts.boolean()? { let _permission = facts.text()?; }
        let _exported = facts.boolean()?;
        let _enabled = facts.boolean()?;
        let _direct_boot_aware = facts.boolean()?;
        facts.0.is_empty().then_some(target)
    }

    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (value, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(value)
    }

    fn int(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn boolean(&mut self) -> Option<bool> {
        match self.take(1)?[0] { 0 => Some(false), 1 => Some(true), _ => None }
    }

    fn text(&mut self) -> Option<&'a str> {
        let length = self.int()? as usize;
        let value = self.take(length)?;
        if value.contains(&0) { return None; }
        std::str::from_utf8(value).ok()
    }
}

fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, message))
}

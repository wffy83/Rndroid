// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Application.java
// Copyright (C) 2006 The Android Open Source Project

//! Application factory and callbacks for the original native package image.
#![allow(missing_docs)] // Exact carrier fields also serve the other image component declarations.
use super::{image_facts::ApplicationFacts, Application};
use native_application_abi::{Reference, SourceBinding};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::ImageResourcesResult;
use native_view_client::DeclaredViewConstructor;
use std::{ffi::c_void, mem::size_of, panic::{catch_unwind, AssertUnwindSafe}, ptr};

pub use native_application_abi::image::{empty_component, Component, FactoryRequest, LifecycleRequest,
    LifecycleResponse, Utf8View};

/// The package supplies its selected Application subclass and the actual factory identity.
pub trait ApplicationComponent: Send + Sync + 'static {
    const PACKAGE: &'static str;
    const CLASS: &'static str;
    const FACTORY: &'static str;
    const DECLARED_DRAWABLE: Option<fn(&[u16]) -> Result<Option<Reference>, CallbackFailure>> = None;
    const DECLARED_VIEW: Option<DeclaredViewConstructor> = None;

    fn base(&self) -> &Application;
    fn on_create(&self, source: Option<&SourceBinding>) -> Result<(), CallbackFailure>;
}

#[repr(C)]
struct ApplicationOperations {
    struct_size: u32,
    reserved: u32,
    domain: u64,
    dispatch: unsafe extern "C" fn(*mut c_void, *const LifecycleRequest, *mut LifecycleResponse,
        *mut i32) -> *mut c_void,
    get_resources: unsafe extern "C" fn(*mut c_void, *mut ImageResourcesResult) -> *mut c_void,
    create_declared_drawable: Option<unsafe extern "C" fn(*const u16, usize, *mut bool,
        *mut Reference) -> *mut c_void>,
    create_declared_view: Option<DeclaredViewConstructor>,
}

fn operations<T: ApplicationComponent>() -> &'static ApplicationOperations {
    const { &ApplicationOperations {
        struct_size: size_of::<ApplicationOperations>() as u32,
        reserved: 0,
        domain: 0x4150_504c_4943_4154,
        dispatch: dispatch::<T>,
        get_resources: resources::<T>,
        create_declared_drawable: match T::DECLARED_DRAWABLE {
            Some(_) => Some(drawable::<T>),
            None => None,
        },
        create_declared_view: T::DECLARED_VIEW,
    } }
}

/// Instantiates the selected original Application and transfers its base to ActivityThread.
///
/// # Safety
/// The loaded image host lends a live request and exclusive writable output and failure
/// slots. This entry is the package's actual selected constructor.
pub unsafe fn instantiate<T: ApplicationComponent>(request: *const FactoryRequest,
    output: *mut Component, construct: impl FnOnce(Application) -> Result<T, CallbackFailure>) -> i32 {
    const MAX_PAYLOAD: u64 = 1024 * 1024;
    let Some(output) = (unsafe { output.as_mut() }) else { return 1; };
    *output = empty_component();
    let Some(request) = (unsafe { request.as_ref() }) else { return 1; };
    if request.struct_size != size_of::<FactoryRequest>() as u32 || request.reserved != 0
        || request.original_failure.is_null() || request.class_name.size != 0
        || !request.host_context.is_null() || request.host_dispatch.is_some()
        || request.payload_size > MAX_PAYLOAD || (request.payload_size != 0 && request.payload.is_null()) {
        return 1;
    }

    unsafe { *request.original_failure = ptr::null_mut() };
    let payload = if request.payload_size == 0 { &[] } else {
        unsafe { std::slice::from_raw_parts(request.payload, request.payload_size as usize) }
    };
    let Ok(facts) = ApplicationFacts::decode(payload) else { return 1; };
    if facts.package_name != T::PACKAGE || facts.application_class_name != T::CLASS
        || facts.app_component_factory != Some(T::FACTORY) {
        return 2;
    }

    let result = catch_unwind(AssertUnwindSafe(|| {
        // Finish allocating the subclass before transferring another original base lease.
        let application = Box::new(construct(Application::new())?);
        let base = application.base().owner_reference().clone().into_image_transfer();
        Ok::<_, CallbackFailure>(Component {
            struct_size: size_of::<Component>() as u32,
            interface_abi_version: 7,
            interface_struct_size: size_of::<ApplicationOperations>() as u32,
            reserved: 0,
            instance: Box::into_raw(application).cast(),
            operations: ptr::from_ref(operations::<T>()).cast(),
            destroy_instance: Some(destroy::<T>),
            application_base: base,
        })
    })).unwrap_or_else(|_| Err(boundary("Application constructor panic")));
    match result {
        Ok(component) => { *output = component; 0 }
        Err(failure) => { unsafe { *request.original_failure = failure.into_owned_handle() }; 3 }
    }
}

// API: M:android.app.AppComponentFactory#instantiateApplication(ClassLoader,String)
unsafe extern "C" fn destroy<T: ApplicationComponent>(instance: *mut c_void) {
    if !instance.is_null() {
        drop(unsafe { Box::from_raw(instance.cast::<T>()) });
    }
}

// API: M:android.app.Application#onCreate(), M:android.app.Application#onTerminate(), M:android.app.Application#onLowMemory(), M:android.app.Application#onTrimMemory(int)
unsafe extern "C" fn dispatch<T: ApplicationComponent>(instance: *mut c_void,
    request: *const LifecycleRequest, response: *mut LifecycleResponse, status: *mut i32) -> *mut c_void {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let status = unsafe { status.as_mut() }.ok_or_else(|| boundary("null lifecycle status"))?;
        *status = 1;
        let response = unsafe { response.as_mut() }.ok_or_else(|| boundary("null lifecycle response"))?;
        if response.struct_size != size_of::<LifecycleResponse>() as u32 || response.reserved != 0 {
            return Err(boundary("Application response layout mismatch"));
        }
        response.payload_size = 0;
        response.error_size = 0;
        response.binder = ptr::null_mut();
        let request = unsafe { request.as_ref() }.ok_or_else(|| boundary("null lifecycle request"))?;
        if request.struct_size != size_of::<LifecycleRequest>() as u32
            || (request.payload_size != 0 && request.payload.is_null()) {
            return Err(boundary("Application request layout mismatch"));
        }
        let application = unsafe { instance.cast::<T>().as_ref() }
            .ok_or_else(|| boundary("null Application instance"))?;
        match (request.operation, request.payload_size) {
            (2, 0) => application.on_create(unsafe { request.source_binding.as_ref() })?,
            (4, 0) => application.base().on_terminate(),
            (6, 0) => application.base().on_low_memory()?,
            (7, 4) => {
                // The host owns the synchronous four-byte trim-level field.
                let bytes = unsafe { request.payload.cast::<[u8; 4]>().read() };
                application.base().on_trim_memory(i32::from_le_bytes(bytes))?;
            }
            _ => return Err(boundary("unsupported Application lifecycle request")),
        }
        *status = 0;
        Ok(())
    })).unwrap_or_else(|_| Err(boundary("Application lifecycle panic")));
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.content.ContextWrapper#getResources()
unsafe extern "C" fn resources<T: ApplicationComponent>(instance: *mut c_void,
    output: *mut ImageResourcesResult) -> *mut c_void {
    let result = (|| {
        let output = unsafe { output.as_mut() }.ok_or_else(|| boundary("null Resources result"))?;
        *output = ImageResourcesResult::new(None);
        let application = unsafe { instance.cast::<T>().as_ref() }
            .ok_or_else(|| boundary("null Application instance"))?;
        *output = ImageResourcesResult::new(application.base().resources_sdk_view()?);
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: C:android.graphics.drawable.DrawableWrapper#<init>(android.graphics.drawable.Drawable)
unsafe extern "C" fn drawable<T: ApplicationComponent>(name: *const u16, len: usize,
    present: *mut bool, output: *mut Reference) -> *mut c_void {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let name = if len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(name, len) } };
        let constructor = T::DECLARED_DRAWABLE.expect("the published drawable has a constructor");
        let value = constructor(name)?;
        let has_value = value.is_some();
        if let Some(value) = value { unsafe { output.write(value) }; }
        unsafe { present.write(has_value) };
        Ok::<_, CallbackFailure>(())
    })).unwrap_or_else(|_| Err(boundary("Application drawable constructor panic")));
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, message))
}

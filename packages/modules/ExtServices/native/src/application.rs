// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The manifest-selected ExtServicesApplication and its Framework Application base.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::slice;
use std::str;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, Weak};

use super::{
    Component, FactoryRequest, LifecycleRequest, LifecycleResponse, Utf8View,
    IMAGE_CONSTRUCTION_FAILED, IMAGE_INVALID_ARGUMENT, IMAGE_OK,
};

const PACKAGE: &str = "android.ext.services";
const APPLICATION_CLASS: &str = "android.ext.services.ExtServicesApplication";
const FACTORY_CLASS: &str = "androidx.core.app.CoreComponentFactory";
const APPLICATION_ABI: u32 = 7;
const APPLICATION_DOMAIN: u64 = 0x4150_504c_4943_4154;
const MAX_PAYLOAD: usize = 1024 * 1024;
const ON_CREATE: u32 = 2;
const ON_TERMINATE: u32 = 4;
const ON_LOW_MEMORY: u32 = 6;
const ON_TRIM_MEMORY: u32 = 7;

// This is the one Application constructed by ActivityThread for this loaded image. The
// Service factory will take a strong reference from the same slot, not construct a second one.
static APPLICATION: Mutex<Option<Weak<ExtServicesApplication>>> = Mutex::new(None);

pub(super) struct ExtServicesApplication {
    base: native_application_client::Application,
    user_id: i32,
    // 0 = constructed, 1 = onCreate entered, 2 = created, 3 = terminated.
    state: AtomicU8,
}

#[repr(C)]
struct LifecycleOperations {
    struct_size: u32,
    reserved: u32,
    domain: u64,
    dispatch: Option<
        unsafe extern "C" fn(*mut c_void, *const LifecycleRequest, *mut LifecycleResponse,
            *mut i32) -> *mut c_void,
    >,
}

#[repr(C)]
struct ApplicationOperations {
    lifecycle: LifecycleOperations,
    get_resources: unsafe extern "C" fn(*mut c_void, *mut ResourcesResult) -> *mut c_void,
    // Existing Application V5 nullable constructor table; this image declares none.
    create_declared_drawable: Option<unsafe extern "C" fn(*const u16, usize, *mut bool,
        *mut native_application_abi::Reference) -> *mut c_void>,
    create_declared_view: Option<unsafe extern "C" fn(*const u16, usize,
        *const c_void, *const c_void, *mut bool, *mut native_application_abi::Reference) -> *mut c_void>,
}

use native_system_resources_client::ImageResourcesResult as ResourcesResult;

static OPERATIONS: ApplicationOperations = ApplicationOperations {
    lifecycle: LifecycleOperations {
        struct_size: size_of::<ApplicationOperations>() as u32,
        reserved: 0,
        domain: APPLICATION_DOMAIN,
        dispatch: Some(dispatch),
    },
    get_resources: application_resources,
    create_declared_drawable: None,
    create_declared_view: None,
};

// API: M:android.content.ContextWrapper#getResources()
unsafe extern "C" fn application_resources(instance: *mut c_void,
    output: *mut ResourcesResult) -> *mut c_void {
    let boundary = |detail: &'static str| native_handler_runtime::CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::InvalidInput, detail)).into_owned_handle();
    let Some(output) = output.as_mut() else {
        return boundary("null ExtServices Application.getResources result");
    };
    *output = ResourcesResult::new(None);
    let Some(application) = instance.cast::<Arc<ExtServicesApplication>>().as_ref() else {
        return boundary("null ExtServices Application.getResources instance");
    };
    // The real image component roots this original Application across its inherited getter.
    match application.base.resources_sdk_view() {
        Ok(view) => {
            *output = ResourcesResult::new(view);
            ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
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
        || !request.host_context.is_null()
        || request.host_dispatch.is_some()
        || !matches!(unsafe { view(request.class_name) }, Ok(""))
    {
        return IMAGE_INVALID_ARGUMENT;
    }
    unsafe { *request.original_failure = ptr::null_mut(); }
    let Ok(payload) = (unsafe { bytes(request.payload, request.payload_size) }) else {
        return IMAGE_INVALID_ARGUMENT;
    };
    let Ok(user_id) = validate_bind_facts(payload) else { return IMAGE_INVALID_ARGUMENT; };
    let application = Arc::new(ExtServicesApplication {
        base: native_application_client::Application::new(),
        user_id,
        state: AtomicU8::new(0),
    });
    let mut slot = APPLICATION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if slot.as_ref().and_then(Weak::upgrade).is_some() {
        return IMAGE_CONSTRUCTION_FAILED;
    }
    *slot = Some(Arc::downgrade(&application));
    let application_base = application.base.owner_reference().clone().into_image_transfer();
    *output = Component {
        struct_size: size_of::<Component>() as u32,
        interface_abi_version: APPLICATION_ABI,
        interface_struct_size: size_of::<ApplicationOperations>() as u32,
        reserved: 0,
        instance: Box::into_raw(Box::new(application)).cast(),
        operations: ptr::addr_of!(OPERATIONS).cast(),
        destroy_instance: Some(destroy),
        application_base,
    };
    IMAGE_OK
}

pub(super) fn current() -> Result<Arc<ExtServicesApplication>, String> {
    let mut slot = APPLICATION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match slot.as_ref().and_then(Weak::upgrade) {
        Some(application) if application.state.load(Ordering::Acquire) == 2 => Ok(application),
        Some(_) => Err("ExtServices Service requested before Application.onCreate".to_owned()),
        None => {
            *slot = None;
            Err("ExtServices Service requested without a live Application".to_owned())
        }
    }
}

pub(super) fn base(application: &ExtServicesApplication) -> native_application_client::Application {
    application.base.clone()
}

pub(super) fn user_id(application: &ExtServicesApplication) -> i32 {
    application.user_id
}

unsafe extern "C" fn destroy(instance: *mut c_void) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if instance.is_null() {
            return;
        }
        let application = unsafe { Box::from_raw(instance.cast::<Arc<ExtServicesApplication>>()) };
        let mut slot = APPLICATION
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot
            .as_ref()
            .and_then(Weak::upgrade)
            .map_or(true, |active| Arc::ptr_eq(&active, &application))
        {
            *slot = None;
        }
    }));
}

unsafe extern "C" fn dispatch(
    instance: *mut c_void,
    request: *const LifecycleRequest,
    response: *mut LifecycleResponse,
    status: *mut i32,
) -> *mut c_void {
    let boundary = |detail: &str| native_handler_runtime::CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Other, detail.to_owned())).into_owned_handle();
    let Some(status) = status.as_mut() else { return boundary("null Application status output"); };
    *status = 1;
    let Some(response) = (unsafe { response.as_mut() }) else {
        return boundary("null Application lifecycle response");
    };
    if response.struct_size != size_of::<LifecycleResponse>() as u32 || response.reserved != 0 {
        return boundary("invalid Application lifecycle response");
    }
    response.payload_size = 0;
    response.error_size = 0;
    response.binder = ptr::null_mut();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let application = unsafe { instance.cast::<Arc<ExtServicesApplication>>().as_ref() }
            .ok_or("null ExtServices Application instance")?;
        let request = unsafe { request.as_ref() }.ok_or("missing lifecycle request")?;
        if request.struct_size != size_of::<LifecycleRequest>() as u32
            || !request.host_context.is_null()
            || request.host_dispatch.is_some()
        {
            return Err("invalid Application lifecycle ABI");
        }
        let payload = unsafe { bytes(request.payload, request.payload_size) }
            .map_err(|_| "invalid Application lifecycle payload")?;
        match request.operation {
            ON_CREATE if payload.is_empty() => {
                application
                    .state
                    .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
                    .map_err(|_| "invalid Application.onCreate transition")?;
                application.base.on_create();
                application.state.store(2, Ordering::Release);
            }
            ON_TERMINATE if payload.is_empty() => {
                application
                    .state
                    .compare_exchange(2, 3, Ordering::AcqRel, Ordering::Acquire)
                    .map_err(|_| "invalid Application.onTerminate transition")?;
                application.base.on_terminate();
            }
            ON_LOW_MEMORY if payload.is_empty() => {
                if application.state.load(Ordering::Acquire) != 2 {
                    return Err("Application.onLowMemory before onCreate");
                }
                application
                    .base
                    .on_low_memory()
                    .map_err(|_| "Application.onLowMemory callback failed")?;
            }
            ON_TRIM_MEMORY if payload.len() == 4 => {
                if application.state.load(Ordering::Acquire) != 2 {
                    return Err("Application.onTrimMemory before onCreate");
                }
                let level = i32::from_le_bytes(payload.try_into().expect("four-byte payload"));
                application
                    .base
                    .on_trim_memory(level)
                    .map_err(|_| "Application.onTrimMemory callback failed")?;
            }
            _ => return Err("unknown ExtServices Application lifecycle operation"),
        }
        Ok(())
    }));
    match result {
        Ok(Ok(())) => { *status = 0; ptr::null_mut() },
        Ok(Err(error)) => boundary(error),
        Err(_) => boundary("ExtServices Application callback panicked"),
    }
}

pub(super) unsafe fn bytes<'a>(data: *const u8, size: u64) -> Result<&'a [u8], ()> {
    let size = usize::try_from(size).map_err(|_| ())?;
    if size > MAX_PAYLOAD || (size > 0 && data.is_null()) {
        return Err(());
    }
    if size == 0 {
        Ok(&[])
    } else {
        Ok(unsafe { slice::from_raw_parts(data, size) })
    }
}

pub(super) unsafe fn view<'a>(value: Utf8View) -> Result<&'a str, ()> {
    if value.size > MAX_PAYLOAD || (value.size > 0 && value.data.is_null()) {
        return Err(());
    }
    let bytes = if value.size == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(value.data, value.size) }
    };
    if bytes.contains(&0) {
        return Err(());
    }
    str::from_utf8(bytes).map_err(|_| ())
}

pub(super) struct Decoder<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Decoder<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }
    pub(super) fn take(&mut self, size: usize) -> Result<&'a [u8], ()> {
        let end = self.offset.checked_add(size).ok_or(())?;
        let value = self.bytes.get(self.offset..end).ok_or(())?;
        self.offset = end;
        Ok(value)
    }
    fn u8(&mut self) -> Result<u8, ()> {
        Ok(self.take(1)?[0])
    }
    pub(super) fn bool(&mut self) -> Result<bool, ()> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(()),
        }
    }
    pub(super) fn u32(&mut self) -> Result<u32, ()> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().map_err(|_| ())?,
        ))
    }
    pub(super) fn i32(&mut self) -> Result<i32, ()> {
        Ok(i32::from_le_bytes(
            self.take(4)?.try_into().map_err(|_| ())?,
        ))
    }
    fn u64(&mut self) -> Result<u64, ()> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().map_err(|_| ())?,
        ))
    }
    pub(super) fn string(&mut self) -> Result<String, ()> {
        let length = self.u32()? as usize;
        let bytes = self.take(length)?;
        if bytes.contains(&0) {
            return Err(());
        }
        String::from_utf8(bytes.to_vec()).map_err(|_| ())
    }
    pub(super) fn optional_string(&mut self) -> Result<Option<String>, ()> {
        if self.bool()? {
            Ok(Some(self.string()?))
        } else {
            Ok(None)
        }
    }
    fn path(&mut self) -> Result<Option<Vec<u8>>, ()> {
        if !self.bool()? {
            return Ok(None);
        }
        let length = self.u32()? as usize;
        let path = self.take(length)?.to_vec();
        if path.first() != Some(&b'/') || path.contains(&0) {
            return Err(());
        }
        Ok(Some(path))
    }
    pub(super) fn finish(self) -> Result<(), ()> {
        if self.offset == self.bytes.len() {
            Ok(())
        } else {
            Err(())
        }
    }
}

fn validate_bind_facts(payload: &[u8]) -> Result<i32, ()> {
    let mut decoder = Decoder::new(payload);
    if decoder.u32()? != 5 {
        return Err(());
    }
    let process = decoder.string()?;
    let package = decoder.string()?;
    let uid = decoder.u32()?;
    let user = decoder.u32()?;
    let target_sdk = decoder.i32()?;
    let _system = decoder.bool()?;
    let _debuggable = decoder.bool()?;
    let _persistent = decoder.bool()?;
    let _isolated = decoder.bool()?;
    let _sdk_sandbox = decoder.bool()?;
    let _restricted_backup = decoder.bool()?;
    let disabled_count = decoder.u32()? as usize;
    if disabled_count > payload.len() / 8 {
        return Err(());
    }
    for _ in 0..disabled_count {
        decoder.take(8)?;
    }
    let path_package = decoder.string()?;
    let path_uid = decoder.u32()?;
    let path_user = decoder.u32()?;
    let _generation = decoder.u64()?;
    let _data = decoder.path()?;
    let _ce = decoder.path()?;
    let _de = decoder.path()?;
    let _default_de = decoder.bool()?;
    let class = decoder.string()?;
    let factory = decoder.optional_string()?;
    decoder.finish()?;
    if process != PACKAGE
        || package != PACKAGE
        || class != APPLICATION_CLASS
        || factory.as_deref() != Some(FACTORY_CLASS)
        || target_sdk != 34
        || path_package != package
        || path_uid != uid
        || path_user != user
    {
        return Err(());
    }
    i32::try_from(user).map_err(|_| ())
}

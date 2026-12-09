// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StatsD-APEX-owned StatsCompanion Lifecycle image entry.

use crate::companion::{compose_stats_companion_services, log, UnpublishedStatsCompanionServices};
use crate::host::{HostOperations, StatsHost};
use std::ffi::c_void;
use std::sync::{Mutex, MutexGuard};

const ABI_VERSION: u32 = 1;
const OK: i32 = 0;
const INVALID_ARGUMENT: i32 = 1;
const LIFECYCLE_FAILURE: i32 = 3;
const PHASE_THIRD_PARTY_APPS_CAN_START: i32 = 600;
const PHASE_BOOT_COMPLETED: i32 = 1000;

#[repr(C)]
struct Utf8View { data: *const u8, size: usize }
#[repr(C)]
struct ErrorBuffer { data: *mut u8, capacity: usize, size: usize }
#[repr(C)]
struct ImageOperations {
    struct_size: u32,
    abi_version: u32,
    apex_name: Utf8View,
    lifecycle_class_name: Utf8View,
    construct: Option<unsafe extern "C" fn(
        *const HostOperations, *mut *mut c_void, *mut ErrorBuffer) -> i32>,
    on_start: Option<unsafe extern "C" fn(*mut c_void, *mut ErrorBuffer, *mut *mut c_void) -> i32>,
    on_boot_phase: Option<unsafe extern "C" fn(*mut c_void, i32, *mut ErrorBuffer, *mut *mut c_void) -> i32>,
    destroy: Option<unsafe extern "C" fn(*mut c_void)>,
}
unsafe impl Sync for ImageOperations {}

struct Instance {
    host: StatsHost,
    services: Mutex<Option<UnpublishedStatsCompanionServices>>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

unsafe fn write_error(error: *mut ErrorBuffer, message: &str) {
    let Some(error) = error.as_mut() else { return; };
    let size = message.len().min(error.capacity);
    if size != 0 && !error.data.is_null() {
        std::ptr::copy_nonoverlapping(message.as_ptr(), error.data, size);
    }
    error.size = size;
}

unsafe extern "C" fn construct(host: *const HostOperations, instance: *mut *mut c_void,
    error: *mut ErrorBuffer) -> i32 {
    if instance.is_null() { write_error(error, "null StatsCompanion image instance output"); return INVALID_ARGUMENT; }
    *instance = std::ptr::null_mut();
    let host = match crate::host::StatsHost::adopt(host) {
        Ok(host) => host,
        Err(message) => { write_error(error, &message); return INVALID_ARGUMENT; }
    };
    *instance = Box::into_raw(Box::new(Instance {
        host, services: Mutex::new(None),
    })).cast();
    OK
}

unsafe extern "C" fn on_start(instance: *mut c_void, error: *mut ErrorBuffer, failure: *mut *mut c_void) -> i32 {
    if failure.is_null() { write_error(error, "null StatsCompanion start failure output"); return INVALID_ARGUMENT; }
    *failure = std::ptr::null_mut();
    let Some(instance) = instance.cast::<Instance>().as_ref() else {
        write_error(error, "null StatsCompanion image instance");
        return INVALID_ARGUMENT;
    };
    let mut services = lock(&instance.services);
    if services.is_some() { return OK; }
    // API-34 creates both concrete services at the start of Lifecycle.onStart, before its
    // publication try/catch. Constructor failures therefore remain lifecycle failures.
    *services = match compose_stats_companion_services(instance.host.clone()) {
        Ok(services) => Some(services),
        Err(status) => {
            write_error(error, &format!("construct StatsCompanion services in onStart: {status}"));
            *failure = instance.host.capture_failure(status);
            return LIFECYCLE_FAILURE;
        }
    };
    let services = services.as_ref().expect("stored StatsCompanion services");
    // API-34 Lifecycle.onStart publishes both names in one try block, companion first. A second
    // publication failure deliberately leaves the already-published companion service visible.
    if let Err(status) = binder::add_service(
        "statscompanion", services.companion_binder().as_binder()) {
        log(6, &format!("Failed to publishBinderService statscompanion: {status:?}"));
        return OK;
    }
    if let Err(status) = binder::add_service(
        "statsmanager", services.manager_binder().as_binder()) {
        log(6, &format!("Failed to publishBinderService statsmanager after statscompanion: {status:?}"));
        return OK;
    }
    OK
}

unsafe extern "C" fn on_boot_phase(instance: *mut c_void, phase: i32,
    error: *mut ErrorBuffer, failure: *mut *mut c_void) -> i32 {
    if failure.is_null() {
        write_error(error, "null StatsCompanion phase failure output");
        return INVALID_ARGUMENT;
    }
    *failure = std::ptr::null_mut();
    let Some(instance) = instance.cast::<Instance>().as_ref() else {
        write_error(error, "null StatsCompanion image instance");
        return INVALID_ARGUMENT;
    };
    let services = lock(&instance.services);
    let Some(services) = services.as_ref() else {
        write_error(error, "StatsCompanion boot phase preceded onStart");
        return LIFECYCLE_FAILURE;
    };
    let result = if phase == PHASE_THIRD_PARTY_APPS_CAN_START {
        services.system_ready()
    } else {
        if phase == PHASE_BOOT_COMPLETED { services.boot_completed(); }
        Ok(())
    };
    match result {
        Ok(()) => OK,
        Err(status) => {
            write_error(error, &format!("StatsCompanion boot phase {phase}: {status}"));
            *failure = instance.host.capture_failure(status);
            LIFECYCLE_FAILURE
        }
    }
}

unsafe extern "C" fn destroy(instance: *mut c_void) {
    if !instance.is_null() { drop(Box::from_raw(instance.cast::<Instance>())); }
}

static IMAGE_OPERATIONS: ImageOperations = ImageOperations {
    struct_size: std::mem::size_of::<ImageOperations>() as u32,
    abi_version: ABI_VERSION,
    apex_name: Utf8View { data: b"com.android.os.statsd".as_ptr(), size: 21 },
    lifecycle_class_name: Utf8View {
        data: b"com.android.server.stats.StatsCompanion$Lifecycle".as_ptr(), size: 49,
    },
    construct: Some(construct),
    on_start: Some(on_start),
    on_boot_phase: Some(on_boot_phase),
    destroy: Some(destroy),
};

#[no_mangle]
unsafe extern "C" fn native_stats_companion_service_image_get_v1() -> *const ImageOperations {
    &IMAGE_OPERATIONS
}

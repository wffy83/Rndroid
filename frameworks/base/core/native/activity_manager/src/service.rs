// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManager's process-shared service Singleton and low-RAM static fields.
//!
//! This retains the existing activity Binder and Framework properties, not AMS state. It never publishes
//! a service, starts a thread, watches death, or resets an already resolved service reference.

#[cfg(not(native_framework_libcore))]
extern crate self as native_activity_manager_framework;
#[cfg(not(native_framework_libcore))]
extern crate native_activity_manager_platform_client;
#[cfg(not(native_framework_libcore))]
extern crate native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
extern crate native_ro_system_properties;

#[cfg(target_os = "android")]
mod graphics_sdk;
#[cfg(native_framework_libcore)]
use crate::native_build_time;

use binder::unstable_api::{AIBinder, AsNative};
use binder::SpIBinder;
use once_cell::sync::Lazy;
use std::sync::Mutex;
use native_application_abi::Reference;
use native_context_abi::StatusRef;
use std::{ffi::c_void, sync::Arc};

/// Original ActivityManager.procStateToString, also used by ProcessList's log adapter.
pub fn proc_state_to_string(state: i32) -> &'static str {
    match state {
        0 => "PER ", 1 => "PERU", 2 => "TOP ", 3 => "BTOP", 4 => "FGS ",
        5 => "BFGS", 6 => "IMPF", 7 => "IMPB", 8 => "TRNB", 9 => "BKUP",
        10 => "SVC ", 11 => "RCVR", 12 => "TPSL", 13 => "HVY ", 14 => "HOME",
        15 => "LAST", 16 => "CAC ", 17 => "CACC", 18 => "CRE ", 19 => "CEM ",
        20 => "NONE", _ => "??",
    }
}

/// Original getCapabilitiesSummary emits all six public capability columns.
pub fn capabilities_summary(capability: i32) -> String {
    [(1, 'L'), (2, 'C'), (4, 'M'), (8, 'N'), (16, 'F'), (32, 'U')]
        .into_iter().map(|(bit, label)| if capability & bit != 0 { label } else { '-' })
        .collect()
}

// Original Context-owned manager, distinct from the static Binder Singleton below. The
// constructor's Handler argument is unused. Listener registration is not exposed by this
// constructor-only surface, so neither empty listener tables nor their unpublished callback
// carriers create an external registration, Binder lookup, or scheduling side effect.
struct ActivityManager { _context: Reference }
unsafe extern "C" fn retain_manager(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<ActivityManager>());
}
unsafe extern "C" fn release_manager(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<ActivityManager>()));
}
/// Constructs the original Context-owned ActivityManager without looking up AMS.
/// # Safety
/// context is a live original Context reference, with its cache backedge weakened by Context.
#[no_mangle]
pub unsafe extern "C" fn native_activity_manager_framework_new(context: *const Reference) -> Reference {
    native_activity_manager_framework_initialize();
    unsafe { Reference::from_raw_parts( Arc::into_raw(Arc::new(ActivityManager { _context: (*context).clone() })).cast(),
        retain_manager, release_manager ) }
}

static ACTIVITY: Lazy<Mutex<Option<SpIBinder>>> = Lazy::new(|| Mutex::new(None));
static ACTIVITY_MONITOR: parking_lot::ReentrantMutex<()> = parking_lot::ReentrantMutex::new(());
// ActivityManager class initialization runs before either static method, even if a caller
// only asks for getService. Reading the mutable debug property per low-RAM query is wrong.
static DEVELOPMENT_FORCE_LOW_RAM: Lazy<bool> = Lazy::new(|| {
    rustutils::system_properties::read_bool("debug.force_low_ram", false)
        .expect("ActivityManager fixed property access failed")
});

/// Runs ActivityManager's current static initialization without looking up the activity Binder.
#[no_mangle]
pub extern "C" fn native_activity_manager_framework_initialize() {
    Lazy::force(&DEVELOPMENT_FORCE_LOW_RAM);
}

extern "C" {
    #[link_name = "AIBinder_incStrong"]
    fn inc_strong(binder: *mut AIBinder);
}

/// Returns the original Singleton result, keeping lookup errors distinct from a null service.
/// # Safety
/// Synchronous result sink adopts the returned Binder strong reference and copies StatusRef.
#[no_mangle]
pub unsafe extern "C" fn native_activity_manager_framework_get_service(
    complete: unsafe extern "C" fn(*mut c_void, StatusRef, *mut AIBinder), output: *mut c_void) {
    native_activity_manager_framework_initialize();
    let monitor = ACTIVITY_MONITOR.lock();
    let mut activity = ACTIVITY.lock().unwrap_or_else(|poison| poison.into_inner()).clone();
    if activity.is_none() {
        // Singleton.get holds its monitor during create. Null is not a remembered failure:
        // another get retries. ServiceManagerProxy.getService is checkService in API 34;
        // binder::get_service instead uses the mature C++ retrying getService and is not equal.
        #[cfg(target_os = "android")]
        let resolved = crate::native_framework_service_manager::get_service_original("activity")
            .map_err(native_binder_failure_sdk::callback_failure_to_status);
        #[cfg(not(target_os = "android"))]
        let resolved = native_framework_service_manager_client::get_service("activity")
            .map_err(|error| binder::Status::from_ndk_fields(error.exception_code,
                error.transaction_error, error.service_specific_error, Some(&error.message), None));
        activity = match resolved {
            Ok(activity) => activity,
            Err(status) => {
                // Same original failure/readout crosses the existing StatusRef
                // local-exception lease. Its scalar fields are only diagnostics.
                drop(monitor);
                complete(output, StatusRef::borrow(&status), std::ptr::null_mut());
                return;
            }
        };
        let previous = std::mem::replace(&mut *ACTIVITY.lock().unwrap_or_else(|poison| poison.into_inner()),
            activity.clone());
        drop(previous);
    }
    // Read the field as Singleton.get does, after any reentrant release of an overwritten
    // Binder. The lookup's temporary result is not necessarily the final cached instance.
    activity = ACTIVITY.lock().unwrap_or_else(|poison| poison.into_inner()).clone();
    drop(monitor);
    let raw = activity.as_mut().map_or(std::ptr::null_mut(), |activity| {
        let raw = activity.as_native_mut();
        inc_strong(raw);
        raw
    });
    complete(output, StatusRef::OK, raw);
}

/// Original ActivityManager.isLowRamDeviceStatic, with the shared Build snapshot's real error.
/// CONFIG_LOW_RAM short-circuits Build.IS_DEBUGGABLE, as in the original expression.
pub fn is_low_ram_device_static() -> Result<bool, native_handler_runtime::CallbackFailure> {
    let force = *DEVELOPMENT_FORCE_LOW_RAM;
    if crate::native_ro_system_properties::fields()?.config_low_ram { return Ok(true); }
    native_build_time::is_debuggable().map(|debuggable| debuggable && force)
        .map_err(native_handler_runtime::CallbackFailure::new)
}

/// Original ActivityManager.isHighEndGfx short circuit on this same shared owner.
/// It neither resolves AMS nor installs a graphics-specific cache or state copy.
#[cfg(target_os = "android")]
pub fn is_high_end_gfx() -> Result<bool, native_handler_runtime::CallbackFailure> {
    use native_handler_runtime::CallbackFailure;
    if is_low_ram_device_static()? { return Ok(false); }
    if crate::native_ro_system_properties::fields()?.config_avoid_gfx_accel { return Ok(false); }
    let id = native_system_resources_client::styleables::CONFIG_AVOIDGFXACCEL;
    native_system_resources_client::system_boolean_classified(id)
        .map(|avoid| !avoid).map_err(|mut error| {
            match error.original.take() {
                Some(original) => native_binder_failure_sdk::status_to_callback_failure(
                    binder::Status::from(binder::StatusCode::UNKNOWN_ERROR)
                        .with_local_exception(original)),
                None => CallbackFailure::new(error),
            }
        })
}

/// Existing SDK integer projection of the same ActivityManager decision.
/// Its negative error signal cannot carry the original Build failure; platform callers use
/// the Rust method above rather than manufacture a Throwable from this legacy signal.
#[no_mangle]
pub extern "C" fn native_activity_manager_framework_is_low_ram_device_static() -> i32 {
    match is_low_ram_device_static() {
        Ok(value) => i32::from(value),
        Err(_) => -1,
    }
}

/// Original static query, retaining the shared Build producer's error rather
/// than the legacy integer signal/string projection.
/// # Safety
/// output is writable for a bool only when the returned failure is null.
// API: M:android.app.ActivityManager#isLowRamDeviceStatic()
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_activity_manager_framework_is_low_ram_device_static_original(
    output: *mut bool) -> *mut c_void {
    match is_low_ram_device_static() {
        Ok(value) => { output.write(value); std::ptr::null_mut() }
        Err(original) => original.into_owned_handle(),
    }
}

/// Android 14 ActivityManager.processStateAmToProto, including unknown-to-proto fallback.
#[no_mangle]
pub extern "C" fn native_activity_manager_process_state_am_to_proto(state: i32) -> i32 {
    match state {
        -1 => 999,
        0..=2 => 1000 + state,
        3 => 1020, // BOUND_TOP was added without renumbering the protobuf values.
        4..=20 => 999 + state,
        _ => 998,
    }
}

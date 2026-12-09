// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkStatsManager's original Context/Binder/flags instance, not NetworkStatsService.
//! Statistics sessions remain service operations; construction performs no statistics RPC.
use binder::unstable_api::{new_spibinder, AIBinder};
use binder::SpIBinder;
use native_application_abi::Reference;
use std::ffi::c_void;
use std::sync::{Arc, atomic::{AtomicI32, Ordering}};

#[path = "usage_abi.rs"]
mod usage_abi;
#[path = "usage_owner.rs"]
mod usage_owner;

const FLAG_POLL_ON_OPEN: i32 = 1;
const FLAG_AUGMENT_WITH_SUBSCRIPTION_PLAN: i32 = 4;

struct NetworkStatsManager {
    _context: Reference,
    service: Option<SpIBinder>,
    flags: AtomicI32,
}

/// # Safety
/// The Context and nullable Binder are borrowed for this synchronous construction.
pub unsafe fn new(
    context: *const Reference, service: *mut AIBinder,
) -> *const c_void {
    extern "C" { fn AIBinder_incStrong(binder: *mut AIBinder); }
    if !service.is_null() { AIBinder_incStrong(service); }
    // Original constructor: mContext, mService, setPollOnOpen(true),
    // setAugmentWithSubscriptionPlan(true). No callback can observe the intermediate flags.
    Arc::into_raw(Arc::new(NetworkStatsManager {
        _context: (*context).clone(), service: new_spibinder(service),
        flags: AtomicI32::new(FLAG_POLL_ON_OPEN | FLAG_AUGMENT_WITH_SUBSCRIPTION_PLAN),
    })).cast()
}

/// # Safety
/// Retains one live manager allocated by this owner.
#[no_mangle]
pub unsafe extern "C" fn native_network_stats_manager_retain(manager: *const c_void) {
    Arc::increment_strong_count(manager.cast::<NetworkStatsManager>());
}

/// # Safety
/// Consumes one reference allocated by this owner.
#[no_mangle]
pub unsafe extern "C" fn native_network_stats_manager_release(manager: *const c_void) {
    Arc::decrement_strong_count(manager.cast::<NetworkStatsManager>());
}

/// # Safety
/// Manager is live for this call. The original setter performs no permission check or IPC.
#[no_mangle]
pub unsafe extern "C" fn native_network_stats_manager_set_poll_on_open(
    manager: *const c_void, enabled: bool,
) {
    let manager = &*manager.cast::<NetworkStatsManager>();
    // Original plain int read/write, not a monitor or atomic compound update.
    let flags = manager.flags.load(Ordering::Relaxed);
    manager.flags.store(if enabled { flags | FLAG_POLL_ON_OPEN }
        else { flags & !FLAG_POLL_ON_OPEN }, Ordering::Relaxed);
}

/// # Safety
/// Reference is this same owner's live manager. This private method is a same-APEX Rust call;
/// result retains the original Binder or null mService, without lookup or descriptor probe.
pub unsafe fn get_binder(manager: &Reference) -> Option<SpIBinder> {
    (*manager.as_ptr().cast::<NetworkStatsManager>()).service.clone()
}

// The original public Tiramisu initializer provides the selected NetworkStatsManager factory;
// NSD/IpSec/Ethernet/MDNS remain their explicitly deferred original paths, not empty wrappers.
// API: M:android.net.ConnectivityFrameworkInitializerTiramisu#registerServiceWrappers()
unsafe extern "C" fn factory_create(args: *const native_context_sdk_abi::ServiceFactoryArgs,
    service: *mut AIBinder, result: native_context_sdk_abi::ReferenceResult, out: *mut c_void) {
    let object = unsafe { Reference::from_raw_parts( new(&(*args).outer, service),
        native_network_stats_manager_retain, native_network_stats_manager_release ) };
    result(out, &object, native_context_sdk_abi::StatusRef::OK, std::ptr::null_mut());
}
/// Original module-library registration, not a hidden NetworkStatsService constructor.
/// # Safety
/// Called at original SystemServiceRegistry initialization; output is a synchronous callback.
// API: M:android.net.ConnectivityFrameworkInitializerTiramisu#registerServiceWrappers()
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_framework_tiramisu_register_service_wrappers(
    result: native_context_sdk_abi::Complete, out: *mut c_void) {
    extern "C" {
        fn native_system_service_registry_register_context_aware_service(name: native_context_sdk_abi::Text,
            with_binder: bool, factory: native_context_sdk_abi::ServiceFactory,
            result: native_context_sdk_abi::Complete, out: *mut c_void);
    }
    native_system_service_registry_register_context_aware_service(
        native_context_sdk_abi::Text::required("netstats"), true,
        native_context_sdk_abi::ServiceFactory { create: Some(factory_create) }, result, out);
}

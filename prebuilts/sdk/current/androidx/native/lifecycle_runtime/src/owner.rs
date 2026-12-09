// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pre-existing LifecycleRegistry C adapter. All actual state/observer handling
//! now belongs to the same original pure Rust Registry engine used by APK-local
//! AndroidX Lifecycle/SavedState. This adapter does not construct a second map.
use native_androidx_lifecycle_engine::Registry;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};

#[no_mangle]
pub extern "C" fn native_androidx_lifecycle_registry_create()->*const c_void{
    Arc::into_raw(Registry::legacy_observer_free()).cast()
}
/// # Safety
/// registry is a live shared-owner Registry handle from this factory.
#[no_mangle]
pub unsafe extern "C" fn native_androidx_lifecycle_registry_retain(registry:*const c_void){
    Arc::increment_strong_count(registry.cast::<Registry>());
}
/// # Safety
/// registry transfers one original shared-owner reference.
#[no_mangle]
pub unsafe extern "C" fn native_androidx_lifecycle_registry_release(registry:*const c_void){
    drop(Arc::from_raw(registry.cast::<Registry>()));
}
/// # Safety
/// registry is live. getCurrentState has no main-thread assertion.
#[no_mangle]
pub unsafe extern "C" fn native_androidx_lifecycle_registry_state(registry:*const c_void)->u32{
    (*registry.cast::<Registry>()).current_state() as u32
}
/// # Safety
/// Same original Registry handle; event is the pre-existing Event discriminant.
#[no_mangle]
pub unsafe extern "C" fn native_androidx_lifecycle_registry_event(registry:*const c_void,event:u32)->*mut c_void{
    (*registry.cast::<Registry>()).handle_event_code(event).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native counterpart of the original independently installed androidx.window.extensions jar.
//! Framework owners remain in libnative_framework; APPs use only the authorized OEM C surface.
#![deny(missing_docs)]
mod abi;
mod data_producer;
mod folding;
mod layout;
mod owner;
mod predicate;
mod split;
#[allow(missing_docs)]
mod resource_ids { include!(concat!(env!("OUT_DIR"), "/window_resource_ids.rs")); }
use std::{ffi::c_void, sync::Arc};
use owner::WindowExtensions;
use split::SplitController;
pub use abi::{Rule, SplitCallback, SplitInfo};

/// Original WindowExtensionsProvider.getWindowExtensions returns its singleton.
// ABI-WINDOW: androidx.window.extensions.WindowExtensionsProvider#getWindowExtensions()
#[no_mangle]
pub extern "C" fn native_window_extensions_get_extensions() -> *const c_void {
    Arc::into_raw(owner::extensions()).cast()
}
/// Adds an object lease; this is not another WindowExtensionsImpl constructor.
/// # Safety
/// handle is a live OEM-issued original WindowExtensions reference.
// ABI-WINDOW: androidx.window.extensions.WindowExtensionsProvider#getWindowExtensions():retain
#[no_mangle]
pub unsafe extern "C" fn native_window_extensions_retain_extensions(handle: *const c_void) {
    Arc::increment_strong_count(handle.cast::<WindowExtensions>());
}
/// Releases exactly one object lease in its allocating OEM artifact.
/// # Safety
/// handle transfers one live OEM-issued reference.
// ABI-WINDOW: androidx.window.extensions.WindowExtensionsProvider#getWindowExtensions():release
#[no_mangle]
pub unsafe extern "C" fn native_window_extensions_release_extensions(handle: *const c_void) {
    drop(Arc::from_raw(handle.cast::<WindowExtensions>()));
}
/// Original vendor API level of this same implementation.
/// # Safety
/// handle borrows a live retained WindowExtensions object.
// ABI-WINDOW: androidx.window.extensions.WindowExtensions#getVendorApiLevel()
#[no_mangle]
pub unsafe extern "C" fn native_window_extensions_vendor_api_level(handle: *const c_void) -> i32 {
    (*handle.cast::<WindowExtensions>()).vendor_api_level()
}
/// Original lazy embedding getter. Failure transfers one owned original CF, never null-as-absence.
/// # Safety
/// handle remains retained and output is writable; call on the original APP main owner.
// ABI-WINDOW: androidx.window.extensions.WindowExtensions#getActivityEmbeddingComponent()
#[no_mangle]
pub unsafe extern "C" fn native_window_extensions_embedding_component(handle: *const c_void,
    output: *mut *const c_void) -> *mut c_void {
    match (*handle.cast::<WindowExtensions>()).activity_embedding_component() {
        Ok(component) => { *output = Arc::into_raw(component).cast(); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}
/// Adds a lease to the same component and its same organizer Binder.
/// # Safety
/// handle is a live original OEM-issued component reference.
// ABI-WINDOW: androidx.window.extensions.WindowExtensions#getActivityEmbeddingComponent():retain
#[no_mangle]
pub unsafe extern "C" fn native_window_extensions_retain_component(handle: *const c_void) {
    Arc::increment_strong_count(handle.cast::<SplitController>());
}
/// Releases one original component lease without invoking unregister as compensation.
/// # Safety
/// handle transfers one OEM-issued owned reference.
// ABI-WINDOW: androidx.window.extensions.WindowExtensions#getActivityEmbeddingComponent():release
#[no_mangle]
pub unsafe extern "C" fn native_window_extensions_release_component(handle: *const c_void) {
    drop(Arc::from_raw(handle.cast::<SplitController>()));
}
/// Installs the actual consumer, preserving set-before-update and failure partial state.
/// # Safety
/// callback transfers its same consumer/code reference even on failure; handle is retained.
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityEmbeddingComponent#setSplitInfoCallback(Consumer)
#[no_mangle]
pub unsafe extern "C" fn native_window_extensions_component_set_split_callback(handle: *const c_void,
    callback: SplitCallback) -> *mut c_void {
    (*handle.cast::<SplitController>()).set_callback(callback).err()
        .map_or(std::ptr::null_mut(), native_framework::native_handler_runtime::CallbackFailure::into_owned_handle)
}
/// Applies the translated rule set to the actual component, retaining original SDK predicates.
/// # Safety
/// rules borrows length initialized Rule entries synchronously (null is permitted at length zero).
/// Each object's allocating code remains resident through all retained callbacks/releases.
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityEmbeddingComponent#setEmbeddingRules(Set)
#[no_mangle]
pub unsafe extern "C" fn native_window_extensions_component_set_rules(handle: *const c_void,
    rules: *const Rule, length: usize) -> *mut c_void {
    let rules = if length == 0 { &[] } else { std::slice::from_raw_parts(rules, length) };
    (*handle.cast::<SplitController>()).set_rules(rules);
    std::ptr::null_mut()
}

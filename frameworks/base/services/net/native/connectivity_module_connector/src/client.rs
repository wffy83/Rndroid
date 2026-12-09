// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/net/java/android/net/ConnectivityModuleConnector.java
// Copyright (C) 2019 The Android Open Source Project

//! Stateless access to the original shared ConnectivityModuleConnector singleton.
#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_connectivity_module_connector_client;

#[cfg(not(native_services_image))]
mod abi;
#[cfg(not(native_services_image))]
use std::{ffi::c_void, ptr::NonNull};
use std::sync::Arc;
#[cfg(native_services_image)]
use crate::native_connectivity_module_connector as owner;
use native_handler_runtime::CallbackFailure;
#[cfg(not(native_services_image))]
extern "C" {
    fn native_connectivity_module_connector_get_instance() -> *const c_void;
    fn native_connectivity_module_connector_release(connector: *const c_void);
    fn native_connectivity_module_connector_register_health_listener(connector: *const c_void, listener: *const abi::Listener);
}
pub trait ConnectivityModuleHealthListener: Send + Sync + 'static {
    fn on_network_stack_failure(&self, package: &str) -> Result<(), CallbackFailure>;
}
#[cfg(native_services_image)]
pub struct ConnectivityModuleConnector(Arc<owner::Connector>);

#[cfg(native_services_image)]
impl ConnectivityModuleConnector {
    pub fn get_instance() -> Self {
        Self(owner::get_instance())
    }

    pub fn register_health_listener(&self, listener: Arc<dyn ConnectivityModuleHealthListener>) {
        self.0.register_health_listener(listener);
    }
}

#[cfg(not(native_services_image))]
struct Delivery(Arc<dyn ConnectivityModuleHealthListener>);
#[cfg(not(native_services_image))]
pub struct ConnectivityModuleConnector(NonNull<c_void>);
#[cfg(not(native_services_image))]
unsafe impl Send for ConnectivityModuleConnector {}
#[cfg(not(native_services_image))]
unsafe impl Sync for ConnectivityModuleConnector {}
#[cfg(not(native_services_image))]
impl ConnectivityModuleConnector {
    pub fn get_instance() -> Self {
        Self(NonNull::new(unsafe { native_connectivity_module_connector_get_instance() }.cast_mut())
            .expect("original shared ConnectivityModuleConnector singleton"))
    }
    pub fn register_health_listener(&self, listener: Arc<dyn ConnectivityModuleHealthListener>) {
        unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Delivery>()); }
        unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Delivery>())); }
        unsafe extern "C" fn failure(data: *const c_void, name: *const u8, length: usize) -> *mut c_void {
            let name = std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, length));
            (*data.cast::<Delivery>()).0.on_network_stack_failure(name)
                .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        let identity = Arc::as_ptr(&listener) as *const () as *const c_void;
        let data = Arc::into_raw(Arc::new(Delivery(listener))).cast();
        let reference = abi::Listener { identity, data, retain, release, on_failure: failure };
        unsafe { native_connectivity_module_connector_register_health_listener(self.0.as_ptr(), &reference); release(data); }
    }
}
#[cfg(not(native_services_image))]
impl Drop for ConnectivityModuleConnector {
    fn drop(&mut self) { unsafe { native_connectivity_module_connector_release(self.0.as_ptr()) } }
}

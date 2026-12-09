// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/net/java/android/net/ConnectivityModuleConnector.java
// Copyright (C) 2019 The Android Open Source Project

//! Original lazily constructed ConnectivityModuleConnector and its health-listener set.
//! No Context/network module connection is initialized by getInstance/registerHealthListener.
#![allow(missing_docs)]
#[cfg(not(native_services_image))]
mod abi;
#[cfg(not(native_services_image))]
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
#[cfg(not(native_services_image))]
struct OwnedListener(abi::Listener);
#[cfg(not(native_services_image))]
impl Drop for OwnedListener { fn drop(&mut self) { unsafe { (self.0.release)(self.0.data) } } }
pub(crate) struct Connector {
    #[cfg(not(native_services_image))]
    health_listeners: Mutex<Vec<OwnedListener>>,
    #[cfg(native_services_image)]
    health_listeners: Mutex<Vec<Arc<dyn crate::native_connectivity_module_connector_client::ConnectivityModuleHealthListener>>>,
}
static INSTANCE: Mutex<Option<Arc<Connector>>> = Mutex::new(None);
pub(crate) fn get_instance() -> Arc<Connector> {
    let mut instance = INSTANCE.lock().unwrap_or_else(|error| error.into_inner());
    instance.get_or_insert_with(|| Arc::new(Connector {
        health_listeners: Mutex::new(Vec::new()),
    })).clone()
}

#[cfg(native_services_image)]
impl Connector {
    pub(super) fn register_health_listener(
        &self,
        listener: Arc<dyn crate::native_connectivity_module_connector_client::ConnectivityModuleHealthListener>,
    ) {
        let mut listeners = self.health_listeners.lock().unwrap_or_else(|error| error.into_inner());
        if !listeners.iter().any(|entry| Arc::ptr_eq(entry, &listener)) {
            listeners.push(listener);
        }
    }
}

#[cfg(not(native_services_image))]
#[no_mangle]
pub extern "C" fn native_connectivity_module_connector_get_instance() -> *const c_void {
    Arc::into_raw(get_instance()).cast()
}
#[cfg(not(native_services_image))]
#[no_mangle]
/// # Safety
/// `connector` is one live owned reference returned by get_instance, released exactly once.
pub unsafe extern "C" fn native_connectivity_module_connector_release(connector: *const c_void) {
    drop(Arc::from_raw(connector.cast::<Connector>()));
}
#[cfg(not(native_services_image))]
#[no_mangle]
/// # Safety
/// `connector` borrows a live owner reference; `listener` points to a valid callback table.
/// Its retain/release protect data and resident callback code for the retained listener lifetime.
pub unsafe extern "C" fn native_connectivity_module_connector_register_health_listener(
    connector: *const c_void, listener: *const abi::Listener) {
    let listener = *listener;
    let mut listeners = (*connector.cast::<Connector>()).health_listeners.lock().unwrap_or_else(|e| e.into_inner());
    if listeners.iter().any(|entry| entry.0.identity == listener.identity) { return; }
    (listener.retain)(listener.data);
    listeners.push(OwnedListener(listener));
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/debug/AdbManagerInternal.java
// Copyright (C) 2018 The Android Open Source Project

//! Cross-image client for the original process-local `android.debug.AdbManagerInternal`.

#[cfg(native_framework_libcore)]
use crate::native_local_services;
#[cfg(not(native_framework_libcore))]
use native_local_services_client as native_local_services;
use native_local_services::{add_service, LocalService};
use std::{ffi::c_void, sync::Arc};

const SERVICE_NAME: &str = "android.debug.AdbManagerInternal";
const OK: i32 = 0;

/// API-34 `AdbTransportType` values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum AdbTransportType {
    /// USB gadget transport.
    Usb = 0,
    /// Secure ADB over Wi-Fi or Ethernet.
    Wifi = 1,
}

/// One transport registered with AdbService's original local service.
pub trait AdbTransport: Send + Sync + 'static {
    /// Delivers an effective enabled-state transition for one transport type.
    fn on_adb_enabled(
        &self,
        enabled: bool,
        transport_type: AdbTransportType,
    ) -> Result<(), String>;
}

/// Transport callback and release hook crossing the AdbService C boundary.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TransportCallback {
    /// Opaque callback instance owned by AdbService after successful registration.
    pub context: *mut c_void,
    /// Synchronously delivers enabled and transport-type byte values.
    pub on_adb_enabled: unsafe extern "C" fn(*mut c_void, u8, u8) -> i32,
    /// Releases `context` exactly once after unregister or owner teardown.
    pub destroy: unsafe extern "C" fn(*mut c_void),
}

struct TransportHolder(Arc<dyn AdbTransport>);

/// C table owned by AdbService and borrowed under one LocalServices lease.
#[repr(C)]
pub struct AdbManagerInternalTable {
    /// Reads one transport's effective state into a non-null output byte.
    pub is_adb_enabled:
        unsafe extern "C" fn(*mut c_void, u8, *mut u8) -> i32,
    /// On success consumes callback and returns one registration; on failure consumes neither.
    pub register_transport: unsafe extern "C" fn(
        *mut c_void,
        TransportCallback,
        *mut *mut c_void,
    ) -> i32,
    /// Removes and releases one registration exactly once.
    pub unregister_transport: unsafe extern "C" fn(*mut c_void, *mut c_void),
    /// Posts the transport-scoped daemon state transition to AdbService's android.fg Handler.
    pub set_adbd_enabled_for_transport:
        unsafe extern "C" fn(*mut c_void, u8, u8) -> i32,
}

/// Publishes the sole AdbService owner under its original LocalServices class key.
///
/// # Safety
/// The provider must keep `table` live and make `context` thread-safe until `release` consumes it.
pub unsafe fn publish(
    context: *mut c_void,
    table: &'static AdbManagerInternalTable,
    release: unsafe extern "C" fn(*mut c_void),
) -> Result<(), native_local_services::DuplicateService> {
    add_service(
        SERVICE_NAME,
        context,
        table as *const _ as *const c_void,
        release,
    )
}

/// Acquired view of the single AdbManagerInternal LocalService.
#[derive(Clone)]
pub struct AdbManagerInternal {
    service: Arc<LocalService>,
}

impl AdbManagerInternal {
    /// Original nullable `LocalServices.getService(AdbManagerInternal.class)` lookup.
    pub fn get() -> Option<Self> {
        LocalService::get(SERVICE_NAME).map(|service| Self {
            service: Arc::new(service),
        })
    }

    /// Reads AdbService's current effective transport state.
    pub fn is_adb_enabled(&self, transport_type: AdbTransportType) -> Result<bool, String> {
        let mut enabled = 0_u8;
        let status = unsafe {
            (self.table().is_adb_enabled)(
                self.service.context(),
                transport_type as u8,
                &mut enabled,
            )
        };
        if status == OK {
            Ok(enabled != 0)
        } else {
            Err(format!("AdbManagerInternal.isAdbEnabled failed: {status}"))
        }
    }

    /// Registers one original transport and returns its unregister-on-drop lease.
    pub fn register_transport(
        &self,
        transport: Arc<dyn AdbTransport>,
    ) -> Result<AdbTransportRegistration, String> {
        let callback = TransportCallback {
            context: Box::into_raw(Box::new(TransportHolder(transport))).cast(),
            on_adb_enabled: transport_enabled,
            destroy: destroy_transport,
        };
        let mut registration = std::ptr::null_mut();
        let status = unsafe {
            (self.table().register_transport)(
                self.service.context(),
                callback,
                &mut registration,
            )
        };
        if status != OK || registration.is_null() {
            unsafe { (callback.destroy)(callback.context) };
            return Err(format!(
                "AdbManagerInternal.registerTransport failed: {status}"
            ));
        }
        Ok(AdbTransportRegistration {
            service: Arc::clone(&self.service),
            registration,
        })
    }

    /// Posts the original start-adbd-for-transport work to android.fg.
    pub fn start_adbd_for_transport(
        &self,
        transport_type: AdbTransportType,
    ) -> Result<(), String> {
        self.set_adbd_enabled_for_transport(true, transport_type)
    }

    /// Posts the original stop-adbd-for-transport work to android.fg.
    pub fn stop_adbd_for_transport(
        &self,
        transport_type: AdbTransportType,
    ) -> Result<(), String> {
        self.set_adbd_enabled_for_transport(false, transport_type)
    }

    fn set_adbd_enabled_for_transport(
        &self,
        enabled: bool,
        transport_type: AdbTransportType,
    ) -> Result<(), String> {
        let status = unsafe {
            (self.table().set_adbd_enabled_for_transport)(
                self.service.context(),
                u8::from(enabled),
                transport_type as u8,
            )
        };
        if status == OK {
            Ok(())
        } else {
            Err(format!(
                "AdbManagerInternal adbd transport transition failed: {status}"
            ))
        }
    }

    fn table(&self) -> &AdbManagerInternalTable {
        unsafe { self.service.table::<AdbManagerInternalTable>() }
    }
}

/// Registration identity retained by AdbService until explicit unregister or drop.
pub struct AdbTransportRegistration {
    service: Arc<LocalService>,
    registration: *mut c_void,
}

unsafe impl Send for AdbTransportRegistration {}
unsafe impl Sync for AdbTransportRegistration {}

impl Drop for AdbTransportRegistration {
    fn drop(&mut self) {
        unsafe {
            let table = self.service.table::<AdbManagerInternalTable>();
            (table.unregister_transport)(self.service.context(), self.registration);
        }
    }
}

unsafe extern "C" fn transport_enabled(context: *mut c_void, enabled: u8, kind: u8) -> i32 {
    let transport = &*context.cast::<TransportHolder>();
    let kind = match kind {
        0 => AdbTransportType::Usb,
        1 => AdbTransportType::Wifi,
        _ => return 1,
    };
    let result = transport.0.on_adb_enabled(enabled != 0, kind);
    if result.is_ok() { OK } else { 1 }
}

unsafe extern "C" fn destroy_transport(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<TransportHolder>()));
}

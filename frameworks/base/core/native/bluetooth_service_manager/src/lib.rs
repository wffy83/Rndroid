// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/BluetoothServiceManager.java
//   Copyright (C) 2019 The Android Open Source Project

//! Original android.os.BluetoothServiceManager's manager service registerer.
//! Service lookup remains in the shared Framework ServiceManager, under the caller's identity.

use binder::SpIBinder;
use native_handler_runtime::CallbackFailure;

/// Original service name; not the Bluetooth stack's separate "bluetooth" Binder.
pub const BLUETOOTH_MANAGER_SERVICE: &str = "bluetooth_manager";

/// Original stateless framework object published by ActivityThread's per-process initialization.
#[derive(Default)]
pub struct BluetoothServiceManager;

impl BluetoothServiceManager {
    /// Original empty constructor; it does not look up or publish a Bluetooth service.
    pub fn new() -> Self { Self }

    /// Original new ServiceRegisterer at each getBluetoothManagerServiceRegisterer call.
    pub fn bluetooth_manager_service_registerer(&self) -> ServiceRegisterer {
        ServiceRegisterer { service_name: BLUETOOTH_MANAGER_SERVICE.to_owned() }
    }
}

/// A registerer's original service-name member; this is not another service cache.
pub struct ServiceRegisterer {
    service_name: String,
}
impl ServiceRegisterer {
    /// Original get(), not checkService or a direct NDK lookup. Framework's cache,
    /// proxy, timing and RemoteException catch execute at this call site. Existing
    /// non-remote bridge failures escape with their actual status fields intact.
    pub fn get(&self) -> Result<Option<SpIBinder>, CallbackFailure> {
        crate::native_framework_service_manager::get_service(&self.service_name)
            .map_err(CallbackFailure::new)
    }
}

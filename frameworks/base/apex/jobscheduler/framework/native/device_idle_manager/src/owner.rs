// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/framework/java/android/os/DeviceIdleManager.java
// Copyright (C) 2018 The Android Open Source Project

//! Original DeviceIdleManager instance and its IDeviceIdleController client.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
use crate::native_context_impl::ManagerOuterContext;
use crate::native_framework_binder_client::LocalInterface;
use binder::SpIBinder;
use native_binder_death::proxy;
use native_utf16::EncodeUtf16 as _;
use std::{ffi::c_void, sync::Arc};

pub(crate) struct DeviceIdleManager {
    _context: Arc<ManagerOuterContext>,
    service: SpIBinder,
}

impl DeviceIdleManager {
    pub(crate) fn new(context: Arc<ManagerOuterContext>, service: SpIBinder) -> Arc<Self> {
        Arc::new(Self { _context: context, service })
    }

    /// Original package-private getService on this cached manager.
    pub(crate) fn service(&self) -> SpIBinder {
        self.service.clone()
    }
}

/// Original IDeviceIdleController Stub descriptor, shared with its local service table.
pub const CONTROLLER_DESCRIPTOR: &str = "android.os.IDeviceIdleController";
/// The two local Stub queries used by PowerExemptionManager.
#[repr(C)]
pub struct DeviceIdleArrayLocal {
    /// The context must come from the Binder owner that installed this table.
    pub app_ids: unsafe fn(*mut c_void, bool) -> binder::Result<Vec<i32>>,
}

/// Constructor-selected original Stub local interface or remote proxy. Its local lease is
/// retained with PowerExemptionManager's `mService`, not looked up again on every query.
pub(crate) struct DeviceIdleControllerWire {
    service: SpIBinder,
    local: Option<LocalInterface>,
}
impl DeviceIdleControllerWire {
    /// Original `IDeviceIdleController.Stub.asInterface`: local lookup or proxy construction,
    /// with no remote descriptor probe or service-manager query.
    pub(crate) fn new(service: SpIBinder) -> Self {
        let local = LocalInterface::query(&service, CONTROLLER_DESCRIPTOR);
        Self { service, local }
    }

    /// One of the two original no-argument app-ID queries on the selected same interface.
    pub(crate) fn app_id_whitelist(&self, including_idle: bool) -> binder::Result<Vec<i32>> {
        if let Some(local) = &self.local {
            // This Stub's descriptor selects its table, and the lease keeps the context alive.
            return unsafe {
                (local.table::<DeviceIdleArrayLocal>().app_ids)(local.context(), including_idle)
            };
        }
        // AIDL declaration indices 13/12, respectively; Java Stub constants are +12/+11.
        let code = if including_idle { 13 } else { 12 };
        let descriptor: Vec<u16> = CONTROLLER_DESCRIPTOR.to_utf16_vec();
        let reply = proxy::transact_with_descriptor(&self.service, &descriptor, code, 0, true,
            |_data| Ok(()))?.parcel.expect("synchronous DeviceIdle app-ID reply");
        proxy::read_exception(reply.borrowed_ref())?;
        reply.read::<Vec<i32>>().map_err(binder::Status::from)
    }
}

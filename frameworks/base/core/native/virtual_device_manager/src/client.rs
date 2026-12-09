// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/companion/virtual/VirtualDeviceManager.java
// Copyright (C) 2021 The Android Open Source Project

//! VirtualDeviceManager's original reached IVirtualDeviceManager query client.
//! No virtual-device authority, creation operation or process-global cache lives here.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{binder_impl::FIRST_CALL_TRANSACTION, SpIBinder, Status};
use native_binder_death::{proxy, remote_exception};
use native_handler_runtime::CallbackFailure;

const DESCRIPTOR: &str = "android.companion.virtual.IVirtualDeviceManager";
// API-34 IVirtualDeviceManager.aidl: createVirtualDevice, getVirtualDevices, this query.
const GET_DEVICE_ID_FOR_DISPLAY_ID: u32 = FIRST_CALL_TRANSACTION + 2;
const IS_VALID_VIRTUAL_DEVICE_ID: u32 = FIRST_CALL_TRANSACTION + 3;

/// The same Context-cached Framework manager's service field. Its only current consumer
/// runs synchronously from the owning Context; no outward manager/Context API is supplied.
pub struct VirtualDeviceManager { service: Option<SpIBinder> }

fn failure(status: Status) -> CallbackFailure {
    let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
        remote_exception::rethrow_from_system_server(status)
    } else { status };
    native_binder_failure_sdk::status_to_callback_failure(status)
}

impl VirtualDeviceManager {
    /// Original constructor's nullable mService assignment, without another lookup.
    pub fn from_nullable(service: Option<SpIBinder>) -> Self { Self { service } }

    /// Original isValidVirtualDeviceId over this manager's same nullable service.
    /// The null-service warning/false is a real constructor field read, not a
    /// substitute for a failed transaction or permission/Remote exception.
    pub fn is_valid_virtual_device_id(&self, device_id: i32) -> Result<bool, CallbackFailure> {
        let Some(service) = &self.service else {
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "VirtualDeviceManager",
                "Failed to retrieve virtual devices; no virtual device manager service.");
            return Ok(false);
        };
        let reply = proxy::transact_with_descriptor(service,
            &DESCRIPTOR.to_utf16_vec(), IS_VALID_VIRTUAL_DEVICE_ID,
            0, true, |mut data| data.write(&device_id)).map_err(failure)?
            .parcel.expect("synchronous IVirtualDeviceManager reply");
        proxy::read_exception(reply.borrowed_ref()).map_err(failure)?;
        Ok(proxy::read_int(reply.borrowed_ref()) != 0)
    }

    /// Original getDeviceIdForDisplayId: null warns and returns DEVICE_ID_DEFAULT;
    /// otherwise the same synchronous Binder reply and Remote-only rethrow are used.
    pub fn get_device_id_for_display_id(&self, display_id: i32) -> Result<i32, CallbackFailure> {
        let Some(service) = &self.service else {
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "VirtualDeviceManager",
                "Failed to retrieve virtual devices; no virtual device manager service.");
            return Ok(0);
        };
        let reply = proxy::transact_with_descriptor(service,
            &DESCRIPTOR.to_utf16_vec(), GET_DEVICE_ID_FOR_DISPLAY_ID,
            0, true, |mut data| data.write(&display_id)).map_err(failure)?
            .parcel.expect("synchronous IVirtualDeviceManager reply");
        proxy::read_exception(reply.borrowed_ref()).map_err(failure)?;
        // Parcel.readInt returns zero on short input; it is not a substitute for
        // readException or a failed transaction, both of which completed above.
        Ok(proxy::read_int(reply.borrowed_ref()))
    }
}

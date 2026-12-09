// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BluetoothFrameworkInitializer's original per-process volatile manager field.
//! Bluetooth service registration and BinderCallsStats initialization are separate consumers.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_bluetooth_service_manager::BluetoothServiceManager;
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk::{illegal_argument_message, illegal_state_message};
use std::sync::{Arc, Mutex};

static SERVICE_MANAGER: Mutex<Option<Arc<BluetoothServiceManager>>> = Mutex::new(None);

/// Original setter's separate volatile read, duplicate check, null check, then publish.
/// Neither check holds the field lock across Throwable construction or the final write.
pub fn set_bluetooth_service_manager(manager: Option<Arc<BluetoothServiceManager>>)
    -> Result<(), CallbackFailure> {
    if SERVICE_MANAGER.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
        return Err(illegal_state_message(
            Some(&"setBluetoothServiceManager called twice!".to_utf16_vec())));
    }
    let manager = manager.ok_or_else(|| illegal_argument_message(
        Some(&"bluetoothServiceManager must not be null".to_utf16_vec())))?;
    let previous = std::mem::replace(
        &mut *SERVICE_MANAGER.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
        Some(manager));
    drop(previous);
    Ok(())
}

/// Original live nullable volatile read; it never manufactures a manager or a service.
pub fn bluetooth_service_manager() -> Option<Arc<BluetoothServiceManager>> {
    SERVICE_MANAGER.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

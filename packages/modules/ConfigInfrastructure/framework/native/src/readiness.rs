// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.provider.UpdatableDeviceConfigServiceReadiness owner.
//! API-34's implementation is a constant, not a Native service readiness gate.

/// Original API-34 module readiness result. No provider, Binder or process state is consulted.
// API: M:android.provider.UpdatableDeviceConfigServiceReadiness#shouldStartUpdatableService()
#[no_mangle]
pub extern "C" fn native_updatable_device_config_service_readiness_sdk_should_start() -> bool {
    false
}

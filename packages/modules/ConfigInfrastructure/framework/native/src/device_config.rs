// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DeviceConfig and its listener table share the original Framework process.

#[path = "listener_owner.rs"]
mod listener_owner;
#[path = "properties.rs"]
mod properties;
#[path = "read.rs"]
mod read;
#[path = "readiness.rs"]
mod readiness;
#[path = "sdk_owner.rs"]
mod sdk_owner;
#[path = "system_server.rs"]
mod system_server;

pub use read::set_monitor_callback;
pub use native_device_config_values::MonitorCallback;

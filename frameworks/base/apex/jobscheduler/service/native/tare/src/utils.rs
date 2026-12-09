// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TareUtils.getCurrentTimeMillis's production Clock.systemUTC().millis() path.
//! The immutable system-UTC clock delegates to the shared java.lang.System time owner.
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

pub(crate) fn current_time_millis() -> i64 {
    native_system_time::current_time_millis()
}

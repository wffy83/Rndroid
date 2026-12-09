// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/BatteryManager.java
//   Copyright (C) 2008 The Android Open Source Project

//! Context-cached Framework BatteryManager constructor state.
//!
//! SystemServiceRegistry obtains `batterystats` then `batteryproperties` in that order.
//! This client retains those original service proxies. Charging is queried from BatteryStats,
//! never inferred from a Health or BatteryProperties snapshot.

#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::SpIBinder;
use native_framework_binder_client::LocalInterface;
use native_binder_death::proxy;
use std::{ffi::c_void, sync::Arc};

/// Original IBatteryStats descriptor shared by its Binder and local-interface view.
pub const BATTERY_STATS_DESCRIPTOR: &str = "com.android.internal.app.IBatteryStats";

#[repr(C)]
/// Current admitted IBatteryStats local method, provided by the original BatteryStatsService.
pub struct BatteryStatsIsChargingTable {
    /// Synchronous read under the original BatteryStatsImpl monitor; no identity/dispatch change.
    pub is_charging: unsafe extern "C" fn(*mut c_void) -> bool,
}

/// The two Binder references held by one original BatteryManager instance.
#[derive(Clone)]
pub struct BatteryManager {
    _stats: SpIBinder,
    _properties: SpIBinder,
    local_stats: Option<Arc<LocalInterface>>,
}

impl BatteryManager {
    /// Constructs only after both original `getServiceOrThrow` lookups succeeded. The Context
    /// owner retains the corresponding outer Context and fetcher cache identity.
    pub fn new(stats: SpIBinder, properties: SpIBinder) -> Self {
        Self {
            local_stats: LocalInterface::query(&stats, BATTERY_STATS_DESCRIPTOR).map(Arc::new),
            _stats: stats,
            _properties: properties,
        }
    }

    /// BatteryManager.isCharging delegates to the retained IBatteryStats interface. Local
    /// asInterface calls preserve caller identity; remote calls preserve the original wire.
    pub fn is_charging(&self) -> binder::Result<bool> {
        if let Some(local) = &self.local_stats {
            // SAFETY: the IBatteryStats attaching owner provides this same descriptor/table ABI.
            return Ok(unsafe {
                (local.table::<BatteryStatsIsChargingTable>().is_charging)(local.context())
            });
        }
        // API-34 IBatteryStats declaration 17, after getBatteryUsageStats; no arguments.
        let descriptor: Vec<u16> = BATTERY_STATS_DESCRIPTOR.to_utf16_vec();
        let reply = proxy::transact_with_descriptor(&self._stats, &descriptor, 17, 0, true,
            |_| Ok(()))?.parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(proxy::read_int(reply.borrowed_ref()) != 0)
    }
}

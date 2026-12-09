// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Framework StorageStatsManager's retained original Binder reference.
//! ContextImpl owns the CachedServiceFetcher; StorageStatsService owns the original
//! `android.app.usage.IStorageStatsManager` descriptor and transaction order.

#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use binder::SpIBinder;

/// The one `storagestats` Binder obtained at the original Context fetcher point.
#[derive(Clone)]
pub struct StorageStatsManager {
    // Retained even though the current AppHibernation constructor does not invoke any method.
    _service: SpIBinder,
}

impl StorageStatsManager {
    /// Original getServiceOrThrow lookup. The caller records a missing service as a nullable
    /// Context cache result. Original Stub.asInterface retains this Binder without executing a
    /// query or enforcing the descriptor during the constructor.
    pub fn find() -> Result<Option<Self>, String> {
        let Some(binder) = native_framework_service_manager::get_service("storagestats")
            .map_err(|error| format!("StorageStatsManager getServiceOrThrow: {error:?}"))? else {
            return Ok(None);
        };
        Ok(Some(Self { _service: binder }))
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DeviceIdleController's published `int[]` identities, distinct from its mutable package maps.

use std::sync::{Arc, Mutex, MutexGuard};

/// One original published app-ID array. A LocalService lease retains this exact allocation.
pub(crate) struct PublishedAppIdArray(Mutex<Vec<i32>>);

impl PublishedAppIdArray {
    pub(in crate::native_device_idle) fn new(values: Vec<i32>) -> Arc<Self> { Arc::new(Self(Mutex::new(values))) }

    fn values(&self) -> MutexGuard<'_, Vec<i32>> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn snapshot(&self) -> Vec<i32> { self.values().clone() }

    pub(crate) fn contains_sorted(&self, app_id: i32) -> bool {
        self.values().binary_search(&app_id).is_ok()
    }

    pub(crate) fn contains(&self, app_id: i32) -> bool {
        self.values().contains(&app_id)
    }

    /// Java reuses mTempWhitelistAppIdArray only if its length is unchanged. This mutation is
    /// observable through an older JobScheduler lease before its refresh broadcast is delivered.
    pub(in crate::native_device_idle) fn rewrite_if_same_len(&self, values: &[i32]) -> bool {
        let mut current = self.values();
        if current.len() != values.len() { return false; }
        current.copy_from_slice(values);
        true
    }
}

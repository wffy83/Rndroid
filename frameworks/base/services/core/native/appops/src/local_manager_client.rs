// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOpsManagerLocal: the original LocalManagerRegistry lookup and sole foreground query.

#[cfg(not(native_services_image))]
extern crate self as native_appops_manager_local_client;

use native_local_manager_registry::{DuplicateManager, LocalManager};
use std::{ffi::c_void, sync::Arc};
const NAME: &str = "com.android.server.appop.AppOpsManagerLocal";
/// Original local-manager operation; the provider owns the AppOps monitor and UID state.
#[repr(C)]
pub struct AppOpsManagerLocalTable {
    /// isUidInForeground with the original signed UID input.
    pub is_uid_in_foreground: unsafe extern "C" fn(*mut c_void, i32) -> bool,
}
/// Registers the original manager and consumes context also on duplicate rejection.
/// # Safety
/// Context/table must be paired, thread-safe and resident until the provider releases context.
/// Callbacks must not unwind; no Rust object representation crosses the image boundary.
pub unsafe fn publish(context: *mut c_void, table: &'static AppOpsManagerLocalTable,
    release: unsafe extern "C" fn(*mut c_void)) -> Result<(), DuplicateManager> {
    native_local_manager_registry::add_manager(NAME, context,
        (table as *const AppOpsManagerLocalTable).cast(), release)
}
/// Selected original manager reference, without an AppOps cache or readiness flag.
#[derive(Clone)]
pub struct AppOpsManagerLocal(Arc<LocalManager>);
impl AppOpsManagerLocal {
    /// Original nullable registry lookup.
    pub fn get() -> Option<Self> { LocalManager::get(NAME).map(|value| Self(Arc::new(value))) }
    /// Reads the provider's live UID state under the original AppOps monitor.
    pub fn is_uid_in_foreground(&self, uid: i32) -> bool {
        unsafe { (self.0.table::<AppOpsManagerLocalTable>().is_uid_in_foreground)(self.0.context(), uid) }
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NetworkManagementInternal LocalServices slot; NMS retains all rule authority.
#[cfg(native_framework_libcore)]
use crate::native_local_services;
#[cfg(not(native_framework_libcore))]
use native_local_services_client as native_local_services;
use native_local_services::{DuplicateService, LocalService};
use std::ffi::c_void;
use std::sync::Arc;

const NAME: &str = "com.android.server.net.NetworkManagementInternal";

/// One original LocalService method, reading NMS's live mRulesLock state.
#[repr(C)]
pub struct NetworkManagementInternalTable {
    /// Returns the original synchronous isNetworkRestrictedForUid result.
    pub is_network_restricted_for_uid: unsafe extern "C" fn(*mut c_void, i32) -> bool,
}

/// Constructor-time LocalServices.addService with a strong reference to the same NMS owner.
/// # Safety
/// `context`, table and release must refer to one live owner until LocalServices releases it.
pub unsafe fn publish_network_management_internal(
    context: *mut c_void,
    table: &'static NetworkManagementInternalTable,
    release: unsafe extern "C" fn(*mut c_void),
) -> Result<(), DuplicateService> {
    native_local_services::add_service(
        NAME,
        context,
        (table as *const NetworkManagementInternalTable).cast(),
        release,
    )
}

/// Retained original LocalService identity; no separate policy snapshot or rule cache.
#[derive(Clone)]
pub struct NetworkManagementInternal(Arc<LocalService>);
impl NetworkManagementInternal {
    /// Nullable lookup remains nullable before NMS constructor publication.
    pub fn get() -> Option<Self> {
        LocalService::get(NAME).map(|service| Self(Arc::new(service)))
    }
    /// Reads NMS's live rule state under its original mRulesLock.
    pub fn is_network_restricted_for_uid(&self, uid: i32) -> bool {
        let table = unsafe { self.0.table::<NetworkManagementInternalTable>() };
        unsafe { (table.is_network_restricted_for_uid)(self.0.context(), uid) }
    }
}

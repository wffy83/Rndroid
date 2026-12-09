// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NetworkPolicyManagerInternal LocalServices capability. Its state remains inside
//! NetworkPolicyManagerService; this module only preserves the one process-local identity.

#[cfg(native_services_image)]
use native_framework::native_local_services;
#[cfg(not(native_services_image))]
use native_local_services_client as native_local_services;
use native_local_services::{DuplicateService, LocalService};
use native_handler_runtime::CallbackFailure;
use std::collections::BTreeSet;
use std::ffi::c_void;
use std::sync::Arc;

const NAME: &str = "com.android.server.net.NetworkPolicyManagerInternal";

/// Borrowed UTF-8 package name for the synchronous LocalServices call.
#[repr(C)]
pub struct PolicyPackageName {
    /// Borrowed UTF-8 bytes; valid only for the synchronous call.
    pub data: *const u8,
    /// Number of bytes at `data`, including zero for an empty package name.
    pub len: usize,
}

/// Owner-specific operations used by the reached DeviceIdle and Job network paths.
#[repr(C)]
pub struct NetworkPolicyManagerInternalTable {
    /// DPMS's one-shot signal to the constructor-owned admin-data CountDownLatch.
    pub on_admin_data_available: unsafe extern "C" fn(*mut c_void),
    /// DPMS's original Handler message, retaining this NPMS owner and package-set snapshot.
    pub set_metered_restricted_packages_async:
        unsafe extern "C" fn(*mut c_void, *const PolicyPackageName, usize, i32) -> *mut c_void,
    /// Synchronous Job app-idle allowlist mutation; returns owned CallbackFailure or null.
    pub set_app_idle_whitelist: unsafe extern "C" fn(*mut c_void, i32, bool) -> *mut c_void,
    /// Current Network identity is its original netId; quota kind is JOBS or MULTIPATH.
    /// Returns an owned CallbackFailure or writes the signed quota to `output`.
    pub get_subscription_opportunistic_quota:
        unsafe extern "C" fn(*mut c_void, i32, i32, *mut i64) -> *mut c_void,
}

/// Publishes the one NPMS LocalService at the end of its original constructor.
/// # Safety
/// Context/table must match and remain live until LocalServices releases the retained lease.
pub unsafe fn publish(
    context: *mut c_void,
    table: &'static NetworkPolicyManagerInternalTable,
    release: unsafe extern "C" fn(*mut c_void),
) -> Result<(), DuplicateService> {
    native_local_services::add_service(
        NAME,
        context,
        (table as *const NetworkPolicyManagerInternalTable).cast(),
        release,
    )
}

/// Retained view of the original NetworkPolicyManagerInternal service.
#[derive(Clone)]
pub struct NetworkPolicyManagerInternal(Arc<LocalService>);
impl NetworkPolicyManagerInternal {
    /// Original nullable LocalServices lookup, including before NPMS constructor publication.
    pub fn get() -> Option<Self> {
        LocalService::get(NAME).map(|service| Self(Arc::new(service)))
    }

    /// Original NetworkPolicyManagerInternal.onAdminDataAvailable; duplicate signals are
    /// harmless on the same one-shot AQS latch and no new callback queue is introduced.
    pub fn on_admin_data_available(&self) {
        let table = unsafe { self.0.table::<NetworkPolicyManagerInternalTable>() };
        unsafe { (table.on_admin_data_available)(self.0.context()) };
    }

    /// Original DPMS `getNetworkPolicyManagerInternal()` lookup followed by one asynchronous
    /// `MSG_METERED_RESTRICTED_PACKAGES_CHANGED` send on this same NPMS Handler.
    pub fn set_metered_restricted_packages_async(
        &self,
        package_names: &BTreeSet<String>,
        user_id: i32,
    ) -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<NetworkPolicyManagerInternalTable>() };
        let borrowed: Vec<_> = package_names.iter().map(|name| PolicyPackageName {
            data: name.as_ptr(), len: name.len(),
        }).collect();
        let failure = unsafe { (table.set_metered_restricted_packages_async)(
            self.0.context(), borrowed.as_ptr(), borrowed.len(), user_id,
        ) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Job's original synchronous allowlist update.
    pub fn set_app_idle_whitelist(
        &self,
        uid: i32,
        enabled: bool,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        let table = unsafe { self.0.table::<NetworkPolicyManagerInternalTable>() };
        let failure = unsafe { (table.set_app_idle_whitelist)(self.0.context(), uid, enabled) };
        if failure.is_null() {
            Ok(())
        } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
        }
    }

    /// Job/Multipath's original quota query; no local cached quota copy.
    pub fn get_subscription_opportunistic_quota(
        &self,
        net_id: i32,
        quota_type: i32,
    ) -> Result<i64, native_handler_runtime::CallbackFailure> {
        let table = unsafe { self.0.table::<NetworkPolicyManagerInternalTable>() };
        let mut value = 0;
        let failure = unsafe {
            (table.get_subscription_opportunistic_quota)(
                self.0.context(),
                net_id,
                quota_type,
                &mut value,
            )
        };
        if failure.is_null() {
            Ok(value)
        } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
        }
    }
}

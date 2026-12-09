// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-local API-34 DevicePolicyManagerInternal queries.
//!
//! LocalServices owns only the reference and same-platform table. DPMS retains the sole policy/owner state;
//! UsageStats performs the original nullable lookup and caches only an accepted service lease.

#[cfg(not(native_services_image))]
extern crate self as native_device_policy_internal_client;

use native_framework::native_local_services::LocalService;
use std::ffi::c_void;
use std::sync::Arc;

const NAME: &str = "android.app.admin.DevicePolicyManagerInternal";

/// Original listener identity and callback owned by DPMS's LocalService list.
pub trait CrossProfileWidgetProvidersChangeListener: Send + Sync {
    /// Same original user/list notification. Registration performs no replay.
    fn on_cross_profile_widget_providers_changed(&self, user: i32, packages: &[String])
        -> Result<(), native_handler_runtime::CallbackFailure>;
}
/// Inward view of the same DPMS instance. It does not strongly retain the
/// LocalService's callback list, avoiding a service -> policy -> listener cycle.
pub trait WidgetPolicyView: Send + Sync {
    /// Original immediate getCrossProfileWidgetProviders(profile).contains(package).
    /// Read the same admin list; do not substitute a snapshot or an empty table.
    fn provider_allowed(&self, profile: i32, package: &str)
        -> Result<bool, native_handler_runtime::CallbackFailure>;
    /// The listener is strongly owned before acceptance by the original list.
    fn add_listener(&self, listener: Arc<dyn CrossProfileWidgetProvidersChangeListener>)
        -> Result<(), native_handler_runtime::CallbackFailure>;
}

#[repr(C)]
/// Same-platform owner-specific table; neither registry nor client stores policy state.
pub struct DevicePolicyManagerInternalTable {
    /// Same-platform synchronous query; errors keep the producer's original Throwable.
    pub has_supervision_component: unsafe fn(*mut c_void, i32)
        -> Result<bool, native_handler_runtime::CallbackFailure>,
    /// Same-platform original DO-then-PO query on this DPMS instance. It is
    /// neither a new Android C API nor a public package/UID preflight.
    pub is_device_or_profile_owner_in_calling_user: unsafe fn(*mut c_void, Option<&str>)
        -> Result<bool, native_handler_runtime::CallbackFailure>,
    /// Same-platform owner view, not a C API or another LocalService allocation.
    pub widget_policy: unsafe fn(*mut c_void) -> Arc<dyn WidgetPolicyView>,
    /// Original target-UID PO query, preserving the owner's lock/identity scopes.
    pub is_active_profile_owner: unsafe fn(*mut c_void, i32)
        -> Result<bool, native_handler_runtime::CallbackFailure>,
    /// Original default-DO query, separate from PO to preserve caller short circuit.
    pub is_active_device_owner: unsafe fn(*mut c_void, i32)
        -> Result<bool, native_handler_runtime::CallbackFailure>,
}

/// One acquired process-local DPMS LocalService lease.
pub struct DevicePolicyManagerInternal(LocalService);

impl DevicePolicyManagerInternal {
    /// Original `LocalServices.getService`: absence is nullable, not a false policy decision.
    pub fn get_service() -> Option<Self> { LocalService::get(NAME).map(Self) }

    /// Original isActiveProfileOwner(uid) on the same recovered DPMS instance.
    pub fn is_active_profile_owner(&self, uid: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let table = unsafe { self.0.table::<DevicePolicyManagerInternalTable>() };
        unsafe { (table.is_active_profile_owner)(self.0.context(), uid) }
    }

    /// Original isActiveDeviceOwner(uid), including the default owner-type check.
    pub fn is_active_device_owner(&self, uid: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let table = unsafe { self.0.table::<DevicePolicyManagerInternalTable>() };
        unsafe { (table.is_active_device_owner)(self.0.context(), uid) }
    }

    /// Captures the original owner's inward view while the nullable lookup lease
    /// is still live. The Widget service caches this view, not a strong list root.
    pub fn widget_policy(&self) -> Arc<dyn WidgetPolicyView> {
        let table = unsafe { self.0.table::<DevicePolicyManagerInternalTable>() };
        unsafe { (table.widget_policy)(self.0.context()) }
    }

    /// Original nullable LocalServices consumer keeps this lease live through
    /// both DPMS owner queries and their real error/identity boundaries.
    pub fn is_device_or_profile_owner_in_calling_user(&self, package: Option<&str>)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let table = unsafe { self.0.table::<DevicePolicyManagerInternalTable>() };
        unsafe { (table.is_device_or_profile_owner_in_calling_user)(self.0.context(), package) }
    }

    /// Whether DPMS returned a non-null PO/DO supervision component for this UserHandle.
    pub fn has_supervision_component(&self, user_id: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let table = unsafe { self.0.table::<DevicePolicyManagerInternalTable>() };
        unsafe { (table.has_supervision_component)(self.0.context(), user_id) }
    }
}

/// Publish the one DPMS LocalService after its constructor's three receiver registrations.
/// # Safety
/// `context`/`table` obey the process-shared LocalServices lifetime and thread-safety contract.
pub unsafe fn publish_device_policy_manager_internal(context: *mut c_void,
    table: &'static DevicePolicyManagerInternalTable,
    release: unsafe extern "C" fn(*mut c_void))
    -> Result<(), native_framework::native_local_services::DuplicateService> {
    native_framework::native_local_services::add_service(NAME, context,
        (table as *const DevicePolicyManagerInternalTable).cast(), release)
}

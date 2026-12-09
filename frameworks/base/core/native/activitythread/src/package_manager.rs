// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityThread.getPackageManager's shared volatile Binder reference, not Package authority.

#[cfg(not(native_framework_libcore))]
extern crate self as native_activity_thread_package_manager;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle_object;
#[cfg(not(native_framework_libcore))]
extern crate native_log_wtf;

mod initial_application;
pub use initial_application::{current_application_lease, CurrentApplicationLease,
    application_object, ApplicationObjectLease};
pub use initial_application::{application_source_binding, application_source_owner_handle};
pub(crate) use initial_application::{application_base_context, application_source_reference};
mod loaded_apk_application;
pub(crate) use initial_application::{
    create_application, for_each_application, register_application, select_initial_application,
    ApplicationReaders,
    native_activity_thread_application_context,
    native_activity_thread_application_package_manager,
    native_activity_thread_application_telephony_registry_manager,
    native_activity_thread_application_user_manager,
    native_activity_thread_current_application,
    native_activity_thread_release_application,
};
pub(crate) use loaded_apk_application::{
    native_loaded_apk_application_cached, native_loaded_apk_application_get,
    native_loaded_apk_application_new, native_loaded_apk_application_release,
    native_loaded_apk_application_set,
};
mod current_owner;
pub use current_owner::{current_activity_thread, get_int_core_setting, get_float_core_setting,
    is_system, publish_current_activity_thread, CoreSettingsState, CurrentActivityThreadLease};

#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use binder::unstable_api::{AIBinder, AsNative};
use binder::SpIBinder;
use once_cell::sync::Lazy;
use std::sync::Mutex;

static PACKAGE_MANAGER: Lazy<Mutex<Option<SpIBinder>>> = Lazy::new(|| Mutex::new(None));
static PERMISSION_MANAGER: Lazy<Mutex<Option<SpIBinder>>> = Lazy::new(|| Mutex::new(None));
extern "C" {
    #[link_name = "AIBinder_incStrong"]
    fn inc_strong(binder: *mut AIBinder);
}

/// Returns null or one owned strong reference, to be adopted with Binder's existing API.
/// Lookup is not serialized: unlike ActivityManager's Singleton, ActivityThread uses a volatile
/// field, allows concurrent misses, and lets the last lookup (including null) overwrite it.
pub fn get_package_manager() -> Option<SpIBinder> {
    let present = PACKAGE_MANAGER.lock().unwrap_or_else(|error| error.into_inner()).is_some();
    if !present {
        let resolved = native_framework_service_manager::get_service("package").ok().flatten();
        *PACKAGE_MANAGER.lock().unwrap_or_else(|error| error.into_inner()) = resolved;
    }
    // This is a separate volatile read, as in both original return statements.
    PACKAGE_MANAGER.lock().unwrap_or_else(|error| error.into_inner()).clone()
}

/// ActivityThread.currentAttributionSource reads the same current ActivityThread
/// and its actual initial Application. The allocating Application reads its own
/// attached base; no opaque SDK payload is cast by this field owner.
pub fn current_attribution_source()
    -> Result<Option<framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState>,
        native_handler_runtime::CallbackFailure> {
    let Some(_thread) = current_activity_thread() else { return Ok(None); };
    if current_application_lease().is_none() { return Ok(None); }
    // Original ternary calls getApplication again for its successful branch.
    let application = current_application_lease()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    application.attribution_source().map(Some)
}

/// The Bluetooth registration in ActivityThread.initializeMainlineModules.
/// Other original mainline registrations are not implemented by this narrow
/// entry. Every process constructs its original manager at the original call.
#[cfg(native_framework_libcore)]
pub fn initialize_bluetooth_mainline_module()
    -> Result<(), native_handler_runtime::CallbackFailure> {
    crate::native_framework_bluetooth::native_bluetooth_framework_initializer::set_bluetooth_service_manager(Some(
        std::sync::Arc::new(crate::native_bluetooth_service_manager::BluetoothServiceManager::new())))
}

/// ActivityThread.getPermissionManager's distinct process field. Absence is retried, while a
/// non-null reference remains cached, including after service death; lookup holds no field lock.
#[no_mangle]
pub extern "C" fn native_activity_thread_get_permission_manager() -> *mut AIBinder {
    let present = PERMISSION_MANAGER.lock().unwrap_or_else(|error| error.into_inner()).is_some();
    if !present {
        let resolved = native_framework_service_manager::get_service("permissionmgr").ok().flatten();
        *PERMISSION_MANAGER.lock().unwrap_or_else(|error| error.into_inner()) = resolved;
    }
    let mut field = PERMISSION_MANAGER.lock().unwrap_or_else(|error| error.into_inner());
    match field.as_mut() {
        None => std::ptr::null_mut(),
        Some(binder) => {
            let raw = binder.as_native_mut();
            unsafe { inc_strong(raw) };
            raw
        }
    }
}

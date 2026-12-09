// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppHibernationManagerInternal's original process-local LocalServices edge.
//!
//! The service owns all hibernation state. PackageManagerService looks up this nullable handle
//! from its own Handler runnable; this client has no cache, queue or fallback state.

#[cfg(not(native_services_image))]
extern crate self as native_app_hibernation_internal_client;

use native_framework::native_context_abi::StatusRef;
use native_framework::native_local_services::LocalService;
use std::{ffi::c_void, sync::Arc};

const NAME: &str = "com.android.server.apphibernation.AppHibernationManagerInternal";

/// One synchronous LocalService result; the status retains the original exception category.
pub type HibernationResult = unsafe extern "C" fn(*mut c_void, bool, StatusRef);

/// Process-local C ABI for the reached PMS Handler consumer and the later ActivityMetricsLogger
/// global-state consumer. All methods target the one published AppHibernationService instance.
#[repr(C)]
pub struct AppHibernationManagerInternalTable {
    /// AppHibernationService.isHibernatingForUser, including its enabled/user-state gates.
    pub is_hibernating_for_user: unsafe extern "C" fn(*mut c_void, *const u8, usize, i32,
        HibernationResult, *mut c_void),
    /// AppHibernationService.setHibernatingForUser(false), including async unhibernate work.
    pub set_hibernating_for_user: unsafe extern "C" fn(*mut c_void, *const u8, usize, i32, bool,
        HibernationResult, *mut c_void),
    /// AppHibernationService.setHibernatingGlobally(false) after the per-user transition.
    pub set_hibernating_globally: unsafe extern "C" fn(*mut c_void, *const u8, usize, bool,
        HibernationResult, *mut c_void),
    /// ActivityMetricsLogger's live global-state query when Home/APP reaches that path.
    pub is_hibernating_globally: unsafe extern "C" fn(*mut c_void, *const u8, usize,
        HibernationResult, *mut c_void),
}

/// Publishes the original LocalService during AppHibernationService construction, not onStart.
/// # Safety
/// The table and context must be paired, thread-safe and live until `release`; callbacks must
/// not unwind. The registry consumes the supplied reference on success or duplicate rejection.
pub unsafe fn publish(context: *mut c_void, table: &'static AppHibernationManagerInternalTable,
    release: unsafe extern "C" fn(*mut c_void))
    -> Result<(), native_framework::native_local_services::DuplicateService> {
    native_framework::native_local_services::add_service(NAME, context,
        (table as *const AppHibernationManagerInternalTable).cast(), release)
}

/// Retained reference to the one AppHibernationService LocalService; not an owner copy.
#[derive(Clone)]
pub struct AppHibernationManagerInternal(Arc<LocalService>);

impl AppHibernationManagerInternal {
    /// Original nullable LocalServices.getService call at the PackageHandler execution point.
    pub fn get() -> Option<Self> { LocalService::get(NAME).map(|service| Self(Arc::new(service))) }

    /// Queries the live per-user hibernation state with the caller's current Binder identity.
    pub fn is_hibernating_for_user(&self, package: &str, user: i32) -> binder::Result<bool> {
        self.call(package, |table, context, bytes, length, result, output| unsafe {
            (table.is_hibernating_for_user)(context, bytes, length, user, result, output)
        })
    }

    /// Clears one user's hibernation state and schedules its original asynchronous effects.
    pub fn set_hibernating_for_user(&self, package: &str, user: i32,
        hibernating: bool) -> binder::Result<()> {
        self.call(package, |table, context, bytes, length, result, output| unsafe {
            (table.set_hibernating_for_user)(context, bytes, length, user, hibernating,
                result, output)
        }).map(|_| ())
    }

    /// Clears global hibernation after the original per-user call returns.
    pub fn set_hibernating_globally(&self, package: &str, hibernating: bool)
        -> binder::Result<()> {
        self.call(package, |table, context, bytes, length, result, output| unsafe {
            (table.set_hibernating_globally)(context, bytes, length, hibernating, result, output)
        }).map(|_| ())
    }

    /// Reads the same live global state as AppHibernationManagerInternal, not a Package cache.
    pub fn is_hibernating_globally(&self, package: &str) -> binder::Result<bool> {
        self.call(package, |table, context, bytes, length, result, output| unsafe {
            (table.is_hibernating_globally)(context, bytes, length, result, output)
        })
    }

    fn call(&self, package: &str, invoke: impl FnOnce(&AppHibernationManagerInternalTable,
        *mut c_void, *const u8, usize, HibernationResult, *mut c_void))
        -> binder::Result<bool> {
        unsafe extern "C" fn receive(output: *mut c_void, value: bool, status: StatusRef) {
            *output.cast::<Option<binder::Result<bool>>>() =
                Some(status.copy_result().map(|()| value));
        }
        let mut answer = None;
        let table = unsafe { self.0.table::<AppHibernationManagerInternalTable>() };
        invoke(table, self.0.context(), package.as_ptr(), package.len(), receive,
            (&mut answer as *mut Option<binder::Result<bool>>).cast());
        answer.expect("paired AppHibernation LocalService reply")
    }
}

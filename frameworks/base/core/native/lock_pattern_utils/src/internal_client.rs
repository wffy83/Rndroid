// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original com.android.internal.widget.LockSettingsInternal, via the shared LocalServices
//! registry, plus the credential value transported to that same service.
#[path = "credential.rs"]
mod credential;
pub use credential::LockscreenCredential;
#[cfg(native_framework_libcore)]
use crate::native_local_services;
#[cfg(not(native_framework_libcore))]
use native_local_services_client as native_local_services;
use native_local_services::{add_service, LocalService};
pub use native_local_services::DuplicateService;
pub use native_context_abi::StatusRef;
use std::ffi::c_void;
use std::sync::Arc;

/// Original LockSettingsInternal.RebootEscrowListener, only within system_server.
/// This is a same-platform Rust relationship, not an APP/C API or a new registry.
pub trait RebootEscrowListener: Send + Sync + 'static {
    /// Invoked on the original RebootEscrowManager Handler when readiness changes.
    fn on_prepared_for_reboot(&self, ready: bool)
        -> Result<(), native_handler_runtime::CallbackFailure>;
}

const SERVICE: &str = "com.android.internal.widget.LockSettingsInternal";
/// Synchronous borrowed result; the client copies it before the owner's stack returns.
pub type StatusCallback = unsafe extern "C" fn(*mut c_void, StatusRef);

/// Only the current User consumer operations; other original operations remain unimplemented,
/// not successful empty entries. Extend this same owner table when their callers are admitted.
#[repr(C)]
pub struct LockSettingsInternalTable {
    /// Original createNewUser, including early-boot deferral in the service.
    pub create_new_user: unsafe extern "C" fn(*mut c_void, i32, i32, StatusCallback, *mut c_void),
    /// Original removeUser, on the same service and calling thread.
    pub remove_user: unsafe extern "C" fn(*mut c_void, i32, StatusCallback, *mut c_void),
    /// Original opportunistic CE unlock for an unsecured user; null is success.
    pub unlock_user_key_if_unsecured: unsafe extern "C" fn(*mut c_void, i32) -> *mut c_void,
    /// Same-platform typed original setter; all table readers/providers must be rebuilt.
    /// Deliberately ordinary Rust ABI: this hidden system_server-only method is not a C API.
    pub set_reboot_escrow_listener: unsafe fn(*mut c_void, Arc<dyn RebootEscrowListener>),
}

/// Original constructor's last LocalServices.addService; consumes context on success/rejection.
/// # Safety
/// The provider keeps this C table and its image loaded for every registry/consumer lease.
/// Context is thread-safe, interpreted/released only by its allocating owner; no C call unwinds.
pub unsafe fn publish(context: *mut c_void, table: &'static LockSettingsInternalTable,
    release: unsafe extern "C" fn(*mut c_void)) -> Result<(), DuplicateService> {
    add_service(SERVICE, context, table as *const _ as *const c_void, release)
}

/// Lease on the original process-lifetime LocalService, not a copy of its state.
pub struct LockSettingsInternal { service: LocalService }
unsafe extern "C" fn result(output: *mut c_void, status: StatusRef) {
    *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
}
fn missing_result() -> binder::Result<()> {
    Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
        Some("LockSettingsInternal owner did not return a result")))
}
impl LockSettingsInternal {
    /// Original nullable lookup. The Framework caller owns any absent-service exception.
    pub fn get() -> Option<Self> { LocalService::get(SERVICE).map(|service| Self { service }) }
    /// Assigns the same listener to the same LSS/RebootEscrowManager on the caller thread.
    pub fn set_reboot_escrow_listener(&self, listener: Arc<dyn RebootEscrowListener>) {
        let table = unsafe { self.service.table::<LockSettingsInternalTable>() };
        unsafe { (table.set_reboot_escrow_listener)(self.service.context(), listener); }
    }
    /// Calls the allocating owner without changing Binder identity or dispatch thread.
    pub fn create_new_user(&self, user: i32, serial: i32) -> binder::Result<()> {
        let table = unsafe { self.service.table::<LockSettingsInternalTable>() };
        let mut output = None;
        unsafe { (table.create_new_user)(self.service.context(), user, serial, result,
            (&mut output as *mut Option<binder::Result<()>>).cast()); }
        output.unwrap_or_else(missing_result)
    }
    /// Removes or defers removal in the same original owner.
    pub fn remove_user(&self, user: i32) -> binder::Result<()> {
        let table = unsafe { self.service.table::<LockSettingsInternalTable>() };
        let mut output = None;
        unsafe { (table.remove_user)(self.service.context(), user, result,
            (&mut output as *mut Option<binder::Result<()>>).cast()); }
        output.unwrap_or_else(missing_result)
    }
    /// Calls the same LockSettingsService instance on the caller thread and preserves its
    /// owner-produced failure lease, including a nested original Binder exception if present.
    pub fn unlock_user_key_if_unsecured(&self, user: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let table = unsafe { self.service.table::<LockSettingsInternalTable>() };
        let failure = unsafe { (table.unlock_user_key_if_unsecured)(self.service.context(), user) };
        if failure.is_null() { Ok(()) } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
        }
    }
}

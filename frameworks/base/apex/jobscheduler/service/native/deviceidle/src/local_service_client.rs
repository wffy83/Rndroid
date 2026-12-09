// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DeviceIdleInternal's reached temporary-allowlist operation, through shared LocalServices.
//! No DeviceIdle state or implementation is linked into this stateless client.

extern crate self as native_device_idle_internal_client;

use native_framework::native_local_services::{add_service, LocalService};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
pub use native_framework::native_local_services::DuplicateService;
pub use native_context_abi::StatusRef;
use std::ffi::c_void;
use std::sync::Arc;

const SERVICE: &str = "com.android.server.DeviceIdleInternal";
const POWER_SERVICE: &str = "com.android.server.PowerAllowlistInternal";
/// Borrowed synchronous completion; copied by the client before the owner returns.
pub type StatusCallback = unsafe extern "C" fn(*mut c_void, StatusRef);
/// Borrowed synchronous boolean completion for DeviceIdleInternal's permanent allowlist query.
pub type BoolCallback = unsafe extern "C" fn(*mut c_void, StatusRef, bool);
/// Synchronously borrowed array lease; the consumer clones it before the owner returns.
pub type AppIdArrayCallback = unsafe extern "C" fn(*mut c_void, StatusRef,
    *const AppIdArrayLease);
/// Borrowed IDs emitted while the original array allocation is locked for a diagnostic copy.
pub type AppIdItems = unsafe extern "C" fn(*mut c_void, *const i32, usize);

/// Producer-owned reference to one original DeviceIdleController `int[]` allocation.
/// User-array rebuilds replace this identity; equal-length temp updates rewrite it in place.
#[repr(C)]
#[derive(Clone)]
pub struct AppIdArrayLease {
    object: SharedReference,
    contains_sorted: unsafe extern "C" fn(*const c_void, i32) -> bool,
    contains_linear: unsafe extern "C" fn(*const c_void, i32) -> bool,
    copy: unsafe extern "C" fn(*const c_void, AppIdItems, *mut c_void),
}
impl AppIdArrayLease {
    /// Constructs a wire lease from functions supplied by the allocating DeviceIdle owner.
    ///
    /// # Safety
    /// `data` must own the allocation expected by every callback for its entire lease life.
    pub unsafe fn from_owner(data: *const c_void,
        retain: unsafe extern "C" fn(*const c_void),
        release: unsafe extern "C" fn(*const c_void),
        contains_sorted: unsafe extern "C" fn(*const c_void, i32) -> bool,
        contains_linear: unsafe extern "C" fn(*const c_void, i32) -> bool,
        copy: unsafe extern "C" fn(*const c_void, AppIdItems, *mut c_void)) -> Self {
        Self { object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(data, retain, release)) },
            contains_sorted, contains_linear, copy }
    }

    /// Original Job user-whitelist `Arrays.binarySearch` on the retained sorted allocation.
    pub fn contains_sorted(&self, app_id: i32) -> bool {
        unsafe { (self.contains_sorted)(self.object.as_ptr(), app_id) }
    }

    /// Original Job temporary-whitelist `ArrayUtils.contains` on the retained allocation.
    pub fn contains(&self, app_id: i32) -> bool {
        unsafe { (self.contains_linear)(self.object.as_ptr(), app_id) }
    }

    /// Copies current values only for the original debug `Arrays.toString` observation.
    pub fn snapshot(&self) -> Vec<i32> {
        unsafe extern "C" fn items(output: *mut c_void, values: *const i32, length: usize) {
            let ids = if length == 0 { &[] } else { std::slice::from_raw_parts(values, length) };
            *output.cast::<Vec<i32>>() = ids.to_vec();
        }
        let mut values = Vec::new();
        unsafe { (self.copy)(self.object.as_ptr(), items, (&mut values as *mut Vec<i32>).cast()); }
        values
    }
}

/// Synchronously borrowed UTF-8 inputs from the current Native consumer, never retained.
#[repr(C)]
pub struct TempAllowlistRequest {
    /// Original explicit callingUid, not replaced with the callee process identity.
    pub calling_uid: i32,
    /// Non-null borrowed package UTF-8.
    pub package: *const u8,
    /// Package byte length.
    pub package_len: usize,
    /// Requested duration in milliseconds; owner performs original clamping.
    pub duration: i64,
    /// Original user ID.
    pub user: i32,
    /// Original synchronous notification choice.
    pub sync: bool,
    /// Original PowerExemptionManager reason code.
    pub reason_code: i32,
    /// Nullable borrowed UTF-8 reason; non-null zero length means empty.
    pub reason: *const u8,
    /// Reason byte length, zero when absent.
    pub reason_len: usize,
    /// Original temporary allowlist type.
    pub allowlist_type: i32,
}
/// Narrow original owner interface; no registry or allowlist state is copied.
#[repr(C)]
pub struct DeviceIdleInternalTable {
    /// Synchronous addPowerSaveTempWhitelistApp on the original owner and calling thread.
    pub add_temp: unsafe extern "C" fn(*mut c_void, *const TempAllowlistRequest,
        StatusCallback, *mut c_void),
    /// Synchronous isAppOnWhitelist under the original DeviceIdle owner monitor.
    pub is_app_on_whitelist: unsafe extern "C" fn(*mut c_void, i32, BoolCallback, *mut c_void),
    /// Synchronous AlarmManagerInternal up-call under DeviceIdle's original owner monitor.
    pub set_alarms_active: unsafe extern "C" fn(*mut c_void, bool, StatusCallback, *mut c_void),
    /// Returns the original user-only permanent array allocation under DeviceIdle's monitor.
    pub get_power_save_whitelist_user_app_ids: unsafe extern "C" fn(*mut c_void,
        AppIdArrayCallback, *mut c_void),
    /// Returns the original temporary array allocation under DeviceIdle's monitor.
    pub get_power_save_temp_whitelist_app_ids: unsafe extern "C" fn(*mut c_void,
        AppIdArrayCallback, *mut c_void),
    /// Reports JobScheduler's original active/pending work to the same owner.
    pub set_jobs_active: unsafe extern "C" fn(*mut c_void, bool, StatusCallback, *mut c_void),
}
/// # Safety
/// The allocating owner keeps the table/image alive for every lease and owns context release.
/// Calls and release may not unwind across this C ABI.
pub unsafe fn publish(context: *mut c_void, table: &'static DeviceIdleInternalTable,
    release: unsafe extern "C" fn(*mut c_void)) -> Result<(), DuplicateService> {
    add_service(SERVICE, context, table as *const _ as *const c_void, release)
}

/// Lease on the process's original DeviceIdleInternal registration.
pub struct DeviceIdleInternal { service: LocalService }
unsafe extern "C" fn result(output: *mut c_void, status: StatusRef) {
    *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
}
unsafe extern "C" fn bool_result(output: *mut c_void, status: StatusRef, value: bool) {
    *output.cast::<Option<binder::Result<bool>>>() = Some(status.copy_result().map(|()| value));
}
unsafe extern "C" fn array_result(output: *mut c_void, status: StatusRef,
    lease: *const AppIdArrayLease) {
    let result = status.copy_result().map(|()| {
        assert!(!lease.is_null(), "successful DeviceIdle array query omitted its lease");
        (*lease).clone()
    });
    *output.cast::<Option<binder::Result<AppIdArrayLease>>>() = Some(result);
}
impl DeviceIdleInternal {
    /// Original nullable LocalServices.getService; no cache or eager resolution.
    pub fn get() -> Option<Self> { LocalService::get(SERVICE).map(|service| Self { service }) }
    /// Reads the original complete permanent app-id array; temporary exemptions are excluded.
    pub fn is_app_on_whitelist(&self, app_id: i32) -> binder::Result<bool> {
        let mut output = None;
        unsafe { (self.service.table::<DeviceIdleInternalTable>().is_app_on_whitelist)(
            self.service.context(), app_id, bool_result,
            (&mut output as *mut Option<binder::Result<bool>>).cast()); }
        output.expect("DeviceIdleInternal allowlist callback omitted")
    }
    /// Borrows the current user-only permanent array without replacing a prior lease.
    pub fn get_power_save_whitelist_user_app_ids(&self)
        -> binder::Result<AppIdArrayLease> {
        let mut output = None;
        unsafe { (self.service.table::<DeviceIdleInternalTable>()
            .get_power_save_whitelist_user_app_ids)(self.service.context(), array_result,
            (&mut output as *mut Option<binder::Result<AppIdArrayLease>>).cast()); }
        output.expect("DeviceIdleInternal user array callback omitted")
    }
    /// Borrows the current temporary array; same-length updates remain visible on this lease.
    pub fn get_power_save_temp_whitelist_app_ids(&self)
        -> binder::Result<AppIdArrayLease> {
        let mut output = None;
        unsafe { (self.service.table::<DeviceIdleInternalTable>()
            .get_power_save_temp_whitelist_app_ids)(self.service.context(), array_result,
            (&mut output as *mut Option<binder::Result<AppIdArrayLease>>).cast()); }
        output.expect("DeviceIdleInternal temp array callback omitted")
    }
    /// Reports JobScheduler's pending/running activity to the one DeviceIdle owner.
    pub fn set_jobs_active(&self, active: bool) -> binder::Result<()> {
        let mut output = None;
        unsafe { (self.service.table::<DeviceIdleInternalTable>().set_jobs_active)(
            self.service.context(), active, result,
            (&mut output as *mut Option<binder::Result<()>>).cast()); }
        output.expect("DeviceIdleInternal job-state callback omitted")
    }
    /// Reports AlarmManager's active-alarm state to the one DeviceIdle owner.
    pub fn set_alarms_active(&self, active: bool) -> binder::Result<()> {
        let mut output = None;
        unsafe { (self.service.table::<DeviceIdleInternalTable>().set_alarms_active)(
            self.service.context(), active, result,
            (&mut output as *mut Option<binder::Result<()>>).cast()); }
        output.expect("DeviceIdleInternal alarm-state callback omitted")
    }
    /// Calls the original owner without clearing Binder identity or dispatching another task.
    #[allow(clippy::too_many_arguments)]
    pub fn add_power_save_temp_allowlist_app(&self, calling_uid: i32, package: &str,
        duration: i64, user: i32, sync: bool, reason_code: i32, reason: Option<&str>,
        allowlist_type: i32) -> binder::Result<()> {
        let request = TempAllowlistRequest {
            calling_uid, package: package.as_ptr(), package_len: package.len(), duration, user,
            sync, reason_code, reason: reason.map_or(std::ptr::null(), str::as_ptr),
            reason_len: reason.map_or(0, str::len), allowlist_type,
        };
        let mut output = None;
        unsafe { (self.service.table::<DeviceIdleInternalTable>().add_temp)(
            self.service.context(), &request, result,
            (&mut output as *mut Option<binder::Result<()>>).cast()); }
        output.expect("DeviceIdleInternal synchronous callback omitted")
    }
}

/// Original PowerExemptionManager.REASON_UNKNOWN.
pub const REASON_UNKNOWN: i32 = 0;
/// Original PowerExemptionManager temporary allowlist type permitting foreground services.
pub const TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED: i32 = 0;

/// API-34 PowerAllowlistInternal.TempAllowlistChangeListener, delivered on DeviceIdle's Handler.
pub trait TempAllowlistChangeListener: Send + Sync + 'static {
    /// A full UID was first added to the temporary exemption array.
    fn on_app_added(&self, uid: i32) -> Result<(), CallbackFailure>;
    /// A full UID was removed from the temporary exemption array.
    fn on_app_removed(&self, uid: i32) -> Result<(), CallbackFailure>;
}

struct Listener(Arc<dyn TempAllowlistChangeListener>);
unsafe extern "C" fn retain_listener(context: *const c_void) {
    Arc::increment_strong_count(context.cast::<Listener>());
}
unsafe extern "C" fn release_listener(context: *const c_void) {
    Arc::decrement_strong_count(context.cast::<Listener>());
}
unsafe extern "C" fn listener_added(context: *const c_void, uid: i32) -> *mut c_void {
    callback_result((*context.cast::<Listener>()).0.on_app_added(uid))
}
unsafe extern "C" fn listener_removed(context: *const c_void, uid: i32) -> *mut c_void {
    callback_result((*context.cast::<Listener>()).0.on_app_removed(uid))
}
fn callback_result(result: Result<(), CallbackFailure>) -> *mut c_void {
    match result {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}

/// One stable listener object across registration, duplicate registration and removal.
/// Only a narrow C reference crosses product boundaries; the Rust trait stays in its consumer.
#[repr(C)]
#[derive(Clone)]
pub struct TempAllowlistListenerHandle {
    reference: Reference,
    // ArraySet uses the listener object's identity (the current concrete consumers do not
    // override equals). A new ABI handle for the same Arc must not become a second listener.
    identity: *const c_void,
    added: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
    removed: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
}
// The identity pointer is comparison-only and always backed by the retained, thread-safe Arc.
// Callback invocation uses the Reference's separately retained object, not that identity pointer.
unsafe impl Send for TempAllowlistListenerHandle {}
unsafe impl Sync for TempAllowlistListenerHandle {}
impl TempAllowlistListenerHandle {
    /// Creates a listener handle; clones of the same underlying listener retain one identity.
    pub fn new(listener: Arc<dyn TempAllowlistChangeListener>) -> Self {
        let identity = Arc::as_ptr(&listener) as *const c_void;
        Self {
            reference: unsafe { Reference::from_raw_parts(
                Arc::into_raw(Arc::new(Listener(listener))).cast(),
                retain_listener,
                release_listener,
            ) },
            identity,
            added: listener_added,
            removed: listener_removed,
        }
    }

    /// Compares the original object reference, never callback or trait-vtable addresses.
    pub fn same_listener(&self, other: &Self) -> bool {
        self.identity == other.identity
    }

    fn call(&self, callback: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
        uid: i32) -> Result<(), CallbackFailure> {
        let error = unsafe { callback(self.reference.as_ptr(), uid) };
        if error.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
    }

    /// Calls onAppAdded on DeviceIdle's original Handler thread.
    pub fn on_app_added(&self, uid: i32) -> Result<(), CallbackFailure> {
        self.call(self.added, uid)
    }
    /// Calls onAppRemoved on DeviceIdle's original Handler thread.
    pub fn on_app_removed(&self, uid: i32) -> Result<(), CallbackFailure> {
        self.call(self.removed, uid)
    }
}

/// The original PowerAllowlistInternal LocalService has only listener registration operations.
#[repr(C)]
pub struct PowerAllowlistInternalTable {
    /// Registers the same object identity; duplicate registration is a no-op.
    pub register: unsafe extern "C" fn(*mut c_void, *const TempAllowlistListenerHandle,
        StatusCallback, *mut c_void),
    /// Removes the same object identity, preserving already queued Handler snapshots.
    pub unregister: unsafe extern "C" fn(*mut c_void, *const TempAllowlistListenerHandle,
        StatusCallback, *mut c_void),
}

/// # Safety
/// The DeviceIdle owner retains its context and table for every LocalServices lease.
pub unsafe fn publish_power_allowlist_internal(context: *mut c_void,
    table: &'static PowerAllowlistInternalTable,
    release: unsafe extern "C" fn(*mut c_void)) -> Result<(), DuplicateService> {
    add_service(POWER_SERVICE, context, table as *const _ as *const c_void, release)
}

/// Stateless lease on the original PowerAllowlistInternal registration.
pub struct PowerAllowlistInternal(LocalService);
impl PowerAllowlistInternal {
    /// Original nullable LocalServices lookup.
    pub fn get() -> Option<Self> { LocalService::get(POWER_SERVICE).map(Self) }

    /// Registers this listener object without changing its identity or callback thread.
    pub fn register_temp_allowlist_change_listener(
        &self, listener: &TempAllowlistListenerHandle) -> binder::Result<()> {
        let mut output = None;
        unsafe { (self.0.table::<PowerAllowlistInternalTable>().register)(
            self.0.context(), listener, result,
            (&mut output as *mut Option<binder::Result<()>>).cast()); }
        output.expect("PowerAllowlistInternal register callback omitted")
    }

    /// Removes this same listener object; a queued snapshot may still deliver afterward.
    pub fn unregister_temp_allowlist_change_listener(
        &self, listener: &TempAllowlistListenerHandle) -> binder::Result<()> {
        let mut output = None;
        unsafe { (self.0.table::<PowerAllowlistInternalTable>().unregister)(
            self.0.context(), listener, result,
            (&mut output as *mut Option<binder::Result<()>>).cast()); }
        output.expect("PowerAllowlistInternal unregister callback omitted")
    }
}

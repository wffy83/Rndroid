// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless cross-image client of the original PowerManagerInternal LocalService.
//! Calls retain the original PMS authority and provider-owned listener lifetime.

#[cfg(not(native_services_image))]
extern crate self as native_power_manager_internal_client;

use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_local_services::{add_service, DuplicateService, LocalService};
use std::ffi::c_void;
use std::sync::Arc;
#[path = "manager_internal_types.rs"]
mod internal_types;
pub use internal_types::{LowPowerModeListener, LowPowerState, SleepData, WakeData};

/// Owned registration transferred once to the provider's ordered listener list.
#[repr(C)]
pub struct LowPowerListenerRegistration {
    context: *mut c_void,
    service_type: i32,
    changed: unsafe extern "C" fn(*mut c_void, LowPowerState) -> *mut c_void,
    release: unsafe extern "C" fn(*mut c_void),
}

/// Provider-side ownership of the original listener, without a cross-image Rust trait object.
pub struct RetainedLowPowerListener(LowPowerListenerRegistration);
// Context is an owned Send+Sync consumer; all calls cross its original image's C functions.
unsafe impl Send for RetainedLowPowerListener {}
unsafe impl Sync for RetainedLowPowerListener {}
impl RetainedLowPowerListener {
    /// Consumes the registration exactly once.
    /// # Safety
    /// The registration must originate in register_low_power_mode_observer and be unconsumed.
    pub unsafe fn from_owned(value: LowPowerListenerRegistration) -> Self { Self(value) }
    /// Original getServiceType used when constructing a callback's policy payload.
    pub fn service_type(&self) -> i32 { self.0.service_type }
    /// Invokes the retained consumer on the controller's current thread.
    pub fn on_changed(&self, state: LowPowerState) -> Result<(), CallbackFailure> {
        outcome(unsafe { (self.0.changed)(self.0.context, state) })
    }
}
impl Drop for RetainedLowPowerListener {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.context) }; }
}

unsafe extern "C" fn listener_changed(context: *mut c_void, state: LowPowerState) -> *mut c_void {
    let listener = &*context.cast::<Arc<dyn LowPowerModeListener>>();
    match listener.on_low_power_mode_changed(state) {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}
unsafe extern "C" fn listener_release(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<dyn LowPowerModeListener>>()));
}

const SERVICE_NAME: &str = "android.os.PowerManagerInternal";

/// Provider-owned LocalService table; internal slots use same-build Rust contracts.
#[repr(C)]
pub struct PowerManagerInternalTable {
    // Original LocalService methods on the same platform Rust build. These are
    // direct Rust callbacks, not additional C ABI or an APP-visible function table.
    /// Begins the original PMS batch of UID-state changes.
    pub start_uid_changes: unsafe fn(*mut c_void) -> Result<(), CallbackFailure>,
    /// Completes that same PMS UID batch.
    pub finish_uid_changes: unsafe fn(*mut c_void) -> Result<(), CallbackFailure>,
    /// Marks the original UID active under PMS's own lock.
    pub uid_active: unsafe fn(*mut c_void, u32) -> Result<(), CallbackFailure>,
    /// Marks the original UID idle under PMS's own lock.
    pub uid_idle: unsafe fn(*mut c_void, u32) -> Result<(), CallbackFailure>,
    /// Removes the original UID's PMS state.
    pub uid_gone: unsafe fn(*mut c_void, u32) -> Result<(), CallbackFailure>,
    /// Updates the same UID's original process-state field.
    pub update_uid_proc_state: unsafe fn(*mut c_void, u32, i32) -> Result<(), CallbackFailure>,
    /// Reads the original global sleep fields under PMS.mLock, not display-group state.
    pub get_last_go_to_sleep: unsafe extern "C" fn(*mut c_void, *mut SleepData) -> *mut c_void,
    /// Reads the original global wake fields under PMS.mLock.
    pub get_last_wakeup: unsafe fn(*mut c_void) -> Result<WakeData, CallbackFailure>,
    /// Returns whether the existing PMS proximity path consumed a power key.
    pub intercept_power_key_down: unsafe fn(*mut c_void) -> Result<bool, CallbackFailure>,
    /// Returns the policy from the one BatterySaverPolicy owner.
    pub get_low_power_state: unsafe extern "C" fn(*mut c_void, i32, *mut LowPowerState) -> *mut c_void,
    /// Consumes one listener reference on both success and failure.
    pub register_low_power_mode_observer:
        unsafe extern "C" fn(*mut c_void, LowPowerListenerRegistration) -> *mut c_void,
    /// Calls PMS.setLowPowerStandbyActiveInternal on the registered authority.
    pub set_low_power_standby_active: unsafe extern "C" fn(*mut c_void, bool) -> *mut c_void,
    /// Borrows the original ordered UID payload for the duration of this call.
    pub set_low_power_standby_allowlist:
        unsafe extern "C" fn(*mut c_void, *const u32, usize) -> *mut c_void,
    /// PowerManagerInternal.setPowerBoost reaches PMS's internal native-wrapper path directly.
    pub set_power_boost: unsafe extern "C" fn(*mut c_void, i32, i32) -> *mut c_void,
    /// PowerManagerInternal.setPowerMode enters PMS's internal HAL path without Binder gates.
    pub set_power_mode: unsafe extern "C" fn(*mut c_void, i32, bool) -> *mut c_void,
    /// WMS Root Handler's original local (not Binder) brightness/timeout delivery.
    pub set_screen_brightness_override_from_window_manager:
        unsafe extern "C" fn(*mut c_void, f32) -> *mut c_void,
    /// WMS Root Handler's original local user-activity timeout delivery.
    pub set_user_activity_timeout_override_from_window_manager:
        unsafe extern "C" fn(*mut c_void, i64) -> *mut c_void,
    /// Reads the same AmbientDisplaySuppressionController state as the original LocalService.
    pub is_ambient_display_suppressed:
        unsafe extern "C" fn(*mut c_void, *mut bool) -> *mut c_void,
    /// Original device-admin timeout setter; direct same-build Rust, not another C ABI.
    pub set_maximum_screen_off_timeout_from_device_admin:
        unsafe fn(*mut c_void, i32, i64) -> Result<(), CallbackFailure>,
}

/// Registers the original LocalService. The registry consumes the reference on rejection too.
/// # Safety
/// The context/table/release obey LocalServices' provider-image lifetime and thread-safety
/// contract. A null returned failure denotes success; a non-null handle owns one Runtime ref.
pub unsafe fn publish(context: *mut c_void, table: &'static PowerManagerInternalTable,
    release: unsafe extern "C" fn(*mut c_void)) -> Result<(), DuplicateService> {
    add_service(SERVICE_NAME, context, (table as *const PowerManagerInternalTable).cast(), release)
}

/// Lease of the registered service, with no copied state or client-side singleton cache.
#[derive(Clone)]
pub struct PowerManagerInternal(Arc<LocalService>);

fn outcome(pointer: *mut c_void) -> Result<(), CallbackFailure> {
    if pointer.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(pointer) }) }
}

impl PowerManagerInternal {
    /// Original nullable LocalServices.getService lookup, performed on each request.
    pub fn get() -> Option<Self> {
        LocalService::get(SERVICE_NAME).map(|service| Self(Arc::new(service)))
    }

    /// Original PMS LocalService methods, called synchronously under AMS's locks.
    pub fn start_uid_changes(&self) -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        unsafe { (table.start_uid_changes)(self.0.context()) }
    }
    /// Completes the original UID-change batch on the same PMS instance.
    pub fn finish_uid_changes(&self) -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        unsafe { (table.finish_uid_changes)(self.0.context()) }
    }
    /// Reports that UID active through the actual PMS LocalService.
    pub fn uid_active(&self, uid: u32) -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        unsafe { (table.uid_active)(self.0.context(), uid) }
    }
    /// Reports that UID idle through the actual PMS LocalService.
    pub fn uid_idle(&self, uid: u32) -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        unsafe { (table.uid_idle)(self.0.context(), uid) }
    }
    /// Removes that UID's state through the actual PMS LocalService.
    pub fn uid_gone(&self, uid: u32) -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        unsafe { (table.uid_gone)(self.0.context(), uid) }
    }
    /// Commits the original UID process-state notification to PMS.
    pub fn update_uid_proc_state(&self, uid: u32, state: i32) -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        unsafe { (table.update_uid_proc_state)(self.0.context(), uid, state) }
    }

    /// Original LocalService.getLastGoToSleep; no identity changes or client-side cache.
    pub fn get_last_go_to_sleep(&self) -> Result<SleepData, CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        let mut value = std::mem::MaybeUninit::<SleepData>::uninit();
        outcome(unsafe { (table.get_last_go_to_sleep)(self.0.context(), value.as_mut_ptr()) })?;
        Ok(unsafe { value.assume_init() })
    }

    /// Original LocalService.getLastWakeup under the same PMS lock.
    pub fn get_last_wakeup(&self) -> Result<WakeData, CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        unsafe { (table.get_last_wakeup)(self.0.context()) }
    }

    /// Original power-key proximity check. PMS owns both the flag and DisplayManager call.
    pub fn intercept_power_key_down(&self) -> Result<bool, CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        unsafe { (table.intercept_power_key_down)(self.0.context()) }
    }

    /// Reads the original effective policy; no client-side default or cache.
    pub fn get_low_power_state(&self, service_type: i32) -> Result<LowPowerState, CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        let mut state = LowPowerState::default();
        outcome(unsafe { (table.get_low_power_state)(self.0.context(), service_type, &mut state) })?;
        Ok(state)
    }

    /// Registers in original order, allowing duplicates, with no immediate callback/replay.
    pub fn register_low_power_mode_observer(&self, service_type: i32,
        listener: Arc<dyn LowPowerModeListener>) -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        let registration = LowPowerListenerRegistration {
            context: Box::into_raw(Box::new(listener)).cast(), service_type,
            changed: listener_changed, release: listener_release,
        };
        outcome(unsafe { (table.register_low_power_mode_observer)(self.0.context(), registration) })
    }

    /// Delivers a Controller active-state notification to PMS's original consumer lock.
    pub fn set_low_power_standby_active(&self, active: bool) -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        outcome(unsafe { (table.set_low_power_standby_active)(self.0.context(), active) })
    }

    /// Delivers the ordered UID notification without sorting or deduplicating it.
    pub fn set_low_power_standby_allowlist(&self, uids: &[u32]) -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        outcome(unsafe { (table.set_low_power_standby_allowlist)(
            self.0.context(), uids.as_ptr(), uids.len()) })
    }

    /// `PowerManagerInternal.setPowerBoost`; no Binder permission or readiness gate is added.
    pub fn set_power_boost(&self, boost: i32, duration_millis: i32)
        -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        outcome(unsafe { (table.set_power_boost)(self.0.context(), boost, duration_millis) })
    }

    /// `PowerManagerInternal.setPowerMode` calls the existing PMS HAL path directly.
    pub fn set_power_mode(&self, mode: i32, enabled: bool) -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        outcome(unsafe { (table.set_power_mode)(self.0.context(), mode, enabled) })
    }
    /// Original LocalService clamps out-of-range values to NaN before PMS comparison.
    pub fn set_screen_brightness_override_from_window_manager(&self, brightness: f32)
        -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        outcome(unsafe { (table.set_screen_brightness_override_from_window_manager)(
            self.0.context(), brightness) })
    }
    /// Original LocalService timeout override, including the -1 reset value.
    pub fn set_user_activity_timeout_override_from_window_manager(&self, timeout: i64)
        -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        outcome(unsafe { (table.set_user_activity_timeout_override_from_window_manager)(
            self.0.context(), timeout) })
    }

    /// `PowerManagerInternal.isAmbientDisplaySuppressed`; no Binder or copied state.
    pub fn is_ambient_display_suppressed(&self) -> Result<bool, CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        let mut suppressed = false;
        outcome(unsafe { (table.is_ambient_display_suppressed)(
            self.0.context(), &mut suppressed) })?;
        Ok(suppressed)
    }

    /// Calls the same PMS authority's LocalService without Binder permission/identity gates.
    pub fn set_maximum_screen_off_timeout_from_device_admin(&self, user: i32, timeout: i64)
        -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<PowerManagerInternalTable>() };
        unsafe { (table.set_maximum_screen_off_timeout_from_device_admin)(
            self.0.context(), user, timeout) }
    }
}

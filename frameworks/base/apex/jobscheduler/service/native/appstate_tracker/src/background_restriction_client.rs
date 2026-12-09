// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Cross-image client for the original `AppStateTracker` LocalService.
//!
//! The DeviceIdle-owned tracker keeps all mutable restriction state and its existing Handler.
//! This client carries only the `repr(C)` callback table used by same-process consumers such as
//! ActiveServices; it never casts a LocalServices context to a Rust object.

#[cfg(not(native_services_image))]
extern crate self as native_appstate_tracker_client;

use native_framework::native_local_services::{add_service, DuplicateService, LocalService};
use native_handler_runtime::CallbackFailure;
#[path = "listener.rs"]
mod listener;
pub use listener::{AlarmListener, BackgroundRestrictedAppListener, JobListener};
use std::{ffi::c_void, sync::Arc};

/// Original `LocalServices` key for `com.android.server.AppStateTracker`.
pub const SERVICE_NAME: &str = "com.android.server.AppStateTracker";

/// Callback invoked by AppStateTracker's Handler after a real AppOps transition.
///
/// A null `package_name` represents the actual UID-wide AppOps callback payload.  Consumers must
/// preserve that distinction rather than inventing a package name.
/// Returns null on success, otherwise transfers one shared Runtime CallbackFailure reference;
/// the AppStateTracker Handler must propagate it and stop this dispatch, never drop the error.
pub type BackgroundRestrictedCallback = unsafe extern "C" fn(
    context: *mut c_void,
    uid: i32,
    package_name: *const u8,
    package_name_length: usize,
    restricted: u8,
) -> *mut c_void;

/// Releases an opaque listener context handed to AppStateTracker.
pub type BackgroundRestrictedRelease = unsafe extern "C" fn(context: *mut c_void);

/// AppStateTracker-owned LocalServices operations.
#[repr(C)]
pub struct AppStateTrackerTable {
    /// Adds one process-lifetime `BackgroundRestrictedAppListener` callback.
    ///
    /// The owner consumes `listener_context` and eventually calls `release` exactly once.  The
    /// callback and release pointers must be valid for that ownership interval.
    pub add_background_restricted_app_listener: unsafe extern "C" fn(
        owner_context: *mut c_void,
        listener_context: *mut c_void,
        callback: BackgroundRestrictedCallback,
        release: BackgroundRestrictedRelease,
    ),
    /// Reads AppStateTracker's current copy-on-write background-restricted snapshot.
    pub is_app_background_restricted: unsafe extern "C" fn(
        owner_context: *mut c_void,
        uid: i32,
        package_name: *const u8,
        package_name_length: usize,
    ) -> u8,
    /// Consumes a retained original Alarm listener object without an initial replay.
    pub add_alarm_listener: unsafe extern "C" fn(*mut c_void, AlarmListenerRegistration),
    /// Original user power-exemption query.
    pub is_uid_user_power_exempt: unsafe extern "C" fn(*mut c_void, i32) -> bool,
    /// Original alarm restriction query; output is written only on success.
    pub are_alarms_restricted: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize,
        bool, *mut bool) -> *mut c_void,
    /// Original locked force-all state, not a package-specific restriction calculation.
    pub is_force_all_apps_standby_enabled: unsafe extern "C" fn(*mut c_void) -> bool,
    /// Consumes the original Job listener object, without replaying current state.
    pub add_job_listener: unsafe extern "C" fn(*mut c_void, JobListenerRegistration),
    /// Original cached UID state, not the synchronized/live AMS variant.
    pub is_uid_active: unsafe extern "C" fn(*mut c_void, i32) -> bool,
    /// Original run-any AppOp set under the same tracker lock.
    pub is_run_any_in_background_app_ops_allowed:
        unsafe extern "C" fn(*mut c_void, i32, *const u8, usize) -> bool,
    /// Job restrictions retain the original early returns, external calls and failure carrier.
    pub are_jobs_restricted: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize,
        bool, *mut bool) -> *mut c_void,
    /// Same-platform Rust dispatch to the original cache-then-live AMS query.
    pub is_uid_active_synced: unsafe fn(*mut c_void, i32) -> Result<bool, CallbackFailure>,
}

/// One transferred Job listener reference with stable original object identity.
#[repr(C)]
pub struct JobListenerRegistration {
    context: *const c_void,
    invoke: unsafe extern "C" fn(*const c_void, i32, i32, *const u8, usize, bool) -> *mut c_void,
    release: unsafe extern "C" fn(*const c_void),
}

/// Provider-owned Job listener; the owner releases it when the tracker is destroyed.
pub struct RetainedJobListener(JobListenerRegistration);
unsafe impl Send for RetainedJobListener {}
unsafe impl Sync for RetainedJobListener {}
impl RetainedJobListener {
    /// Adopts a registration already transferred across the LocalServices ABI.
    /// # Safety
    /// The registration must be valid, owned, and not previously consumed.
    pub unsafe fn from_owned(value: JobListenerRegistration) -> Self { Self(value) }
    /// Identity of the original listener object, independent of the callback function.
    pub fn identity(&self) -> usize { self.0.context as usize }
    /// Dispatches the original global Job update on the current Handler thread.
    pub fn update_all_jobs(&self) -> Result<(), CallbackFailure> {
        self.invoke(0, 0, None, false)
    }
    /// Dispatches the original one-UID Job update on the current Handler thread.
    pub fn update_jobs_for_uid(&self, uid: i32, is_active: bool)
        -> Result<(), CallbackFailure> { self.invoke(1, uid, None, is_active) }
    /// Dispatches the original UID/package Job update on the current Handler thread.
    pub fn update_jobs_for_uid_package(&self, uid: i32, package: Option<&str>, is_active: bool)
        -> Result<(), CallbackFailure> { self.invoke(2, uid, package, is_active) }
    fn invoke(&self, method: i32, uid: i32, package: Option<&str>, is_active: bool)
        -> Result<(), CallbackFailure> {
        let (package, length) = package.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
        let failure = unsafe { (self.0.invoke)(self.0.context, method, uid, package, length, is_active) };
        if failure.is_null() { Ok(()) } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
}
impl Drop for RetainedJobListener {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.context) }; }
}

/// Stable original Job listener object, reusable across duplicate registrations.
#[derive(Clone)]
pub struct JobListenerObject(Arc<Arc<dyn JobListener>>);
impl JobListenerObject {
    /// Constructs a listener before registration, without invoking or replaying it.
    pub fn new(listener: Arc<dyn JobListener>) -> Self { Self(Arc::new(listener)) }
}
unsafe extern "C" fn job_listener_invoke(context: *const c_void, method: i32,
    uid: i32, package: *const u8, length: usize, is_active: bool) -> *mut c_void {
    let listener = &*context.cast::<Arc<dyn JobListener>>();
    let package = if package.is_null() { None } else {
        Some(std::str::from_utf8(std::slice::from_raw_parts(package, length))
            .expect("Job listener package UTF-8"))
    };
    let result = match method {
        0 => listener.update_all_jobs(),
        1 => listener.update_jobs_for_uid(uid, is_active),
        2 => listener.update_jobs_for_uid_package(uid, package, is_active),
        _ => unreachable!("original Job Listener method"),
    };
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe extern "C" fn job_listener_release(context: *const c_void) {
    drop(Arc::from_raw(context.cast::<Arc<dyn JobListener>>()));
}

/// A transferred original listener reference. The dispatch tag selects only the original
/// Alarm-facing Listener methods, not an arbitrary service operation.
#[repr(C)]
pub struct AlarmListenerRegistration {
    context: *const c_void,
    invoke: unsafe extern "C" fn(*const c_void, i32, i32, *const u8, usize, bool) -> *mut c_void,
    release: unsafe extern "C" fn(*const c_void),
}

/// Provider-owned reference whose identity survives crossing the LocalServices ABI.
pub struct RetainedAlarmListener(AlarmListenerRegistration);
unsafe impl Send for RetainedAlarmListener {}
unsafe impl Sync for RetainedAlarmListener {}
impl RetainedAlarmListener {
    /// Adopts a consumed registration.
    /// # Safety
    /// The registration must be valid, owned, and not previously consumed.
    pub unsafe fn from_owned(value: AlarmListenerRegistration) -> Self { Self(value) }
    /// Original object identity, distinct from function/table identity.
    pub fn identity(&self) -> usize { self.0.context as usize }
    /// Dispatches one of the seven original Alarm Listener methods on the current thread.
    pub fn invoke(&self, method: i32, uid: i32, package: Option<&str>, cached: bool)
        -> Result<(), CallbackFailure> {
        let (package, length) = package.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
        let failure = unsafe { (self.0.invoke)(self.0.context, method, uid, package, length, cached) };
        if failure.is_null() { Ok(()) } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
}
impl Drop for RetainedAlarmListener {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.context) }; }
}

/// Stable identity and process-lifetime ownership of one Alarm Listener instance.
#[derive(Clone)]
pub struct AlarmListenerObject(Arc<Arc<dyn AlarmListener>>);
impl AlarmListenerObject {
    /// Constructs the original listener object without a registration or callback.
    pub fn new(listener: Arc<dyn AlarmListener>) -> Self { Self(Arc::new(listener)) }
}
unsafe extern "C" fn alarm_listener_invoke(context: *const c_void, method: i32,
    uid: i32, package: *const u8, length: usize, cached: bool) -> *mut c_void {
    let listener = &*context.cast::<Arc<dyn AlarmListener>>();
    let package = if package.is_null() { None } else {
        Some(std::str::from_utf8(std::slice::from_raw_parts(package, length)).expect("listener package UTF-8"))
    };
    let result = match method {
        0 => listener.update_all_alarms(),
        1 => listener.update_alarms_for_uid(uid),
        2 => listener.unblock_all_unrestricted_alarms(),
        3 => listener.unblock_alarms_for_uid(uid),
        4 => listener.unblock_alarms_for_uid_package(uid, package),
        5 => listener.remove_alarms_for_uid(uid),
        6 => listener.handle_uid_cached_changed(uid, cached),
        _ => unreachable!("original Alarm Listener method"),
    };
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe extern "C" fn alarm_listener_release(context: *const c_void) {
    drop(Arc::from_raw(context.cast::<Arc<dyn AlarmListener>>()));
}

/// Publishes the DeviceIdle-owned AppStateTracker table under its original LocalServices key.
///
/// # Safety
/// The owner keeps `context` and `table` valid until `release` consumes the context.  The
/// registry consumes the context even when duplicate publication is rejected.
pub unsafe fn publish(
    context: *mut c_void,
    table: &'static AppStateTrackerTable,
    release: unsafe extern "C" fn(*mut c_void),
) -> Result<(), DuplicateService> {
    add_service(
        SERVICE_NAME,
        context,
        table as *const _ as *const c_void,
        release,
    )
}



struct ListenerContext {
    listener: Arc<dyn BackgroundRestrictedAppListener>,
}

unsafe extern "C" fn notify_listener(
    context: *mut c_void,
    uid: i32,
    package_name: *const u8,
    package_name_length: usize,
    restricted: u8,
) -> *mut c_void {
    let context = context
        .cast::<ListenerContext>()
        .as_ref()
        .expect("AppStateTracker callback context is null");
    let package_name = if package_name.is_null() {
        None
    } else {
        let bytes = std::slice::from_raw_parts(package_name, package_name_length);
        Some(std::str::from_utf8(bytes).expect("AppStateTracker callback package is not UTF-8"))
    };
    match context.listener.update_background_restricted_for_uid_package(
        uid,
        package_name,
        restricted != 0,
    ) {
        Ok(()) => std::ptr::null_mut(),
        Err(failure) => failure.into_owned_handle(),
    }
}

unsafe extern "C" fn release_listener(context: *mut c_void) {
    assert!(!context.is_null(), "AppStateTracker listener context is null");
    drop(Box::from_raw(context.cast::<ListenerContext>()));
}

/// Acquired reference to the DeviceIdle-owned original AppStateTracker LocalService.
#[derive(Clone)]
pub struct NativeAppStateTracker {
    service: Arc<LocalService>,
}

impl NativeAppStateTracker {
    /// Original isUidActive reads the same asynchronously updated UID cache.
    pub fn is_uid_active(&self, uid: i32) -> bool {
        unsafe { (self.table().is_uid_active)(self.service.context(), uid) }
    }

    /// Fresh foreground exemption query; unlike is_uid_active this may call AMS.
    pub fn is_uid_active_synced(&self, uid: i32) -> Result<bool, CallbackFailure> {
        unsafe { (self.table().is_uid_active_synced)(self.service.context(), uid) }
    }
    /// Original AppOp allowance, distinct from the published background-restricted snapshot.
    pub fn is_run_any_in_background_app_ops_allowed(&self, uid: i32, package: &str) -> bool {
        unsafe { (self.table().is_run_any_in_background_app_ops_allowed)(self.service.context(),
            uid, package.as_ptr(), package.len()) }
    }
    /// Original foreground exemption is evaluated after user-forced AppOp restriction.
    pub fn are_jobs_restricted(&self, uid: i32, package: &str, foreground_exemption: bool)
        -> Result<bool, CallbackFailure> {
        let mut result = false;
        let error = unsafe { (self.table().are_jobs_restricted)(self.service.context(), uid,
            package.as_ptr(), package.len(), foreground_exemption, &mut result) };
        if error.is_null() { Ok(result) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
    }
    /// Reads the original force-all field used by Alarm DeliveryTracker history accounting.
    pub fn is_force_all_apps_standby_enabled(&self) -> bool {
        unsafe { (self.table().is_force_all_apps_standby_enabled)(self.service.context()) }
    }
    /// Mirrors nullable `LocalServices.getService(AppStateTracker.class)`.
    pub fn get() -> Option<Self> {
        LocalService::get(SERVICE_NAME).map(|service| Self { service: Arc::new(service) })
    }

    fn table(&self) -> &AppStateTrackerTable {
        unsafe { self.service.table::<AppStateTrackerTable>() }
    }

    /// Adds the same original Alarm Listener object, retaining it even on later boot failure.
    pub fn add_alarm_listener(&self, listener: &AlarmListenerObject) {
        let context = Arc::into_raw(Arc::clone(&listener.0)).cast();
        unsafe { (self.table().add_alarm_listener)(self.service.context(),
            AlarmListenerRegistration { context, invoke: alarm_listener_invoke, release: alarm_listener_release }) };
    }

    /// Adds the same original Job Listener object; duplicate adds retain one registration.
    pub fn add_job_listener(&self, listener: &JobListenerObject) {
        let context = Arc::into_raw(Arc::clone(&listener.0)).cast();
        unsafe { (self.table().add_job_listener)(self.service.context(),
            JobListenerRegistration { context, invoke: job_listener_invoke, release: job_listener_release }) };
    }

    /// Reads the original user-only power-save exemption list.
    pub fn is_uid_user_power_exempt(&self, uid: i32) -> bool {
        unsafe { (self.table().is_uid_user_power_exempt)(self.service.context(), uid) }
    }

    /// Reads the live AppOps/AMI-feature restriction, preserving original UID exemptions.
    pub fn are_alarms_restricted(&self, uid: i32, package: Option<&str>) -> Result<bool, CallbackFailure> {
        self.query_alarm_restriction(uid, package, false)
    }

    /// Reads the live battery-saver/AppStandby restriction, not the background snapshot.
    pub fn are_alarms_restricted_by_battery_saver(&self, uid: i32, package: Option<&str>)
        -> Result<bool, CallbackFailure> { self.query_alarm_restriction(uid, package, true) }

    fn query_alarm_restriction(&self, uid: i32, package: Option<&str>, battery_saver: bool)
        -> Result<bool, CallbackFailure> {
        let (package, length) = package.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
        let mut result = false;
        let failure = unsafe { (self.table().are_alarms_restricted)(self.service.context(), uid,
            package, length, battery_saver, &mut result) };
        if failure.is_null() { Ok(result) } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }

    /// Registers ActiveServices' original process-lifetime background-restriction listener.
    pub fn add_background_restricted_app_listener(
        &self,
        listener: Arc<dyn BackgroundRestrictedAppListener>,
    ) {
        let context = Box::into_raw(Box::new(ListenerContext { listener })).cast();
        unsafe {
            (self.table().add_background_restricted_app_listener)(
                self.service.context(),
                context,
                notify_listener,
                release_listener,
            )
        };
    }

    /// Reads the current package-specific background-restriction state.
    pub fn is_app_background_restricted(&self, uid: i32, package_name: &str) -> bool {
        unsafe {
            (self.table().is_app_background_restricted)(
                self.service.context(),
                uid,
                package_name.as_ptr(),
                package_name.len(),
            ) != 0
        }
    }
}

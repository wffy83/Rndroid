// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/AlarmManagerInternal.java
// Copyright (C) 2017 The Android Open Source Project

//! Original process-local AlarmManagerInternal interface through shared LocalServices.
//! The service remains the sole authority; this client owns no alarm state or Binder service.

#[cfg(not(native_services_image))]
extern crate self as native_alarm_manager_internal_client;

use native_framework::native_context_abi::StatusRef;
use native_framework::native_local_services::{add_service, DuplicateService, LocalService};
use native_framework::native_pending_intent_client::NativePendingIntent;
use std::ffi::c_void;

/// Original Java LocalServices key, not a new service or authority.
pub const NAME: &str = "com.android.server.AlarmManagerInternal";

/// Synchronous status result, borrowed only for the duration of the callback.
pub type Complete = unsafe extern "C" fn(*mut c_void, StatusRef);
/// Synchronous Boolean result, borrowed only for the duration of the callback.
pub type CompleteBool = unsafe extern "C" fn(*mut c_void, bool, StatusRef);

/// One original InFlightListener object, retained by AlarmManager until process teardown.
#[repr(C)]
pub struct InFlightListenerRegistration {
    /// Consumer-owned callback object; ownership transfers on registration attempt.
    pub context: *mut c_void,
    /// Original broadcastAlarmPending callback on the Alarm delivery thread.
    pub pending: unsafe extern "C" fn(*mut c_void, i32, Complete, *mut c_void),
    /// Original broadcastAlarmComplete callback on the Alarm delivery thread.
    pub complete: unsafe extern "C" fn(*mut c_void, i32, Complete, *mut c_void),
    /// Releases the transferred consumer reference.
    pub release: unsafe extern "C" fn(*mut c_void),
}

/// Consumer-side original listener contract. Implementations remain in their AOSP owner.
pub trait InFlightListener: Send + Sync {
    /// There is now a broadcast alarm pending delivery to this UID.
    fn broadcast_alarm_pending(&self, uid: i32) -> binder::Result<()>;
    /// A broadcast alarm to this UID has completed delivery.
    fn broadcast_alarm_complete(&self, uid: i32) -> binder::Result<()>;
}

/// Narrow C ABI for the original seven-method LocalService surface.
#[repr(C)]
pub struct Table {
    /// Original isIdling query.
    pub is_idling: unsafe extern "C" fn(*mut c_void, CompleteBool, *mut c_void),
    /// Original removeAlarmsForUid mutation.
    pub remove_alarms_for_uid: unsafe extern "C" fn(*mut c_void, i32, Complete, *mut c_void),
    /// Consumes one listener registration, even if registration fails.
    pub register_in_flight_listener: unsafe extern "C" fn(*mut c_void,
        InFlightListenerRegistration, Complete, *mut c_void),
    /// Original PendingIntent.remove; Binder pointer is borrowed during this call.
    pub remove: unsafe extern "C" fn(*mut c_void, *mut c_void, Complete, *mut c_void),
    /// Original shouldGetBucketElevation query; package bytes are borrowed during this call.
    pub should_get_bucket_elevation: unsafe extern "C" fn(*mut c_void, *const u8, usize, i32,
        CompleteBool, *mut c_void),
    /// Original trusted time-zone suggestion; strings are borrowed during this call.
    pub set_time_zone: unsafe extern "C" fn(*mut c_void, *const u8, usize, i32, *const u8, usize,
        Complete, *mut c_void),
    /// Original trusted wall-time suggestion; log bytes are borrowed during this call.
    pub set_time: unsafe extern "C" fn(*mut c_void, i64, i32, *const u8, usize,
        Complete, *mut c_void),
}

/// Publishes the original AlarmManagerInternal object after Alarm onStart's prefix.
/// # Safety
/// The context/table and release obey LocalServices' provider-image lifetime contract.
pub unsafe fn publish(context: *mut c_void, table: &'static Table,
    release: unsafe extern "C" fn(*mut c_void)) -> Result<(), DuplicateService> {
    add_service(NAME, context, (table as *const Table).cast(), release)
}

/// Stateless lease of the registered AlarmManagerInternal object.
pub struct AlarmManagerInternal(LocalService);

unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef) {
    *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
}
unsafe extern "C" fn receive_bool(output: *mut c_void, value: bool, status: StatusRef) {
    *output.cast::<Option<binder::Result<bool>>>() = Some(status.copy_result().map(|()| value));
}
unsafe extern "C" fn listener_pending(context: *mut c_void, uid: i32,
    complete: Complete, output: *mut c_void) {
    let listener = &*context.cast::<std::sync::Arc<dyn InFlightListener>>();
    let result = listener.broadcast_alarm_pending(uid);
    complete_listener(result, complete, output);
}
unsafe extern "C" fn listener_complete(context: *mut c_void, uid: i32,
    complete: Complete, output: *mut c_void) {
    let listener = &*context.cast::<std::sync::Arc<dyn InFlightListener>>();
    let result = listener.broadcast_alarm_complete(uid);
    complete_listener(result, complete, output);
}
unsafe fn complete_listener(result: binder::Result<()>, complete: Complete, output: *mut c_void) {
    match result {
        Ok(()) => complete(output, StatusRef::OK),
        Err(status) => complete(output, StatusRef::borrow(&status)),
    }
}
unsafe extern "C" fn release_listener(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<std::sync::Arc<dyn InFlightListener>>()));
}

impl AlarmManagerInternal {
    /// Original nullable LocalServices lookup, without a client-side cache.
    pub fn get() -> Option<Self> { LocalService::get(NAME).map(Self) }

    /// Returns whether idle-until currently gates ordinary alarms.
    pub fn is_idling(&self) -> binder::Result<bool> {
        let mut result = None;
        unsafe { (self.0.table::<Table>().is_idling)(self.0.context(), receive_bool,
            (&mut result as *mut Option<binder::Result<bool>>).cast()) };
        result.expect("AlarmManagerInternal isIdling omitted result")
    }

    /// Removes all alarms for the given UID on the original owner lock.
    pub fn remove_alarms_for_uid(&self, uid: i32) -> binder::Result<()> {
        let mut result = None;
        unsafe { (self.0.table::<Table>().remove_alarms_for_uid)(self.0.context(), uid, receive,
            (&mut result as *mut Option<binder::Result<()>>).cast()) };
        result.expect("AlarmManagerInternal removeAlarmsForUid omitted result")
    }

    /// Registers the same listener object in the owner's ordered list, including duplicates.
    pub fn register_in_flight_listener(&self,
        listener: std::sync::Arc<dyn InFlightListener>) -> binder::Result<()> {
        let registration = InFlightListenerRegistration {
            context: Box::into_raw(Box::new(listener)).cast(),
            pending: listener_pending, complete: listener_complete, release: release_listener,
        };
        let mut result = None;
        unsafe { (self.0.table::<Table>().register_in_flight_listener)(self.0.context(),
            registration, receive, (&mut result as *mut Option<binder::Result<()>>).cast()) };
        result.expect("AlarmManagerInternal registerInFlightListener omitted result")
    }

    /// Posts removal of the original PendingIntent capability on Alarm's Handler.
    pub fn remove(&self, operation: Option<&NativePendingIntent>) -> binder::Result<()> {
        let binder = operation.map(NativePendingIntent::as_binder);
        self.remove_binder(binder.as_ref())
    }

    /// Same LocalService call when AMS already retains the PendingIntent's Binder capability.
    pub fn remove_binder(&self, operation: Option<&binder::SpIBinder>) -> binder::Result<()> {
        use binder::unstable_api::AsNative;
        let mut result = None;
        unsafe { (self.0.table::<Table>().remove)(self.0.context(),
            operation.map_or(std::ptr::null_mut(), |value|
                value.as_native().cast_mut().cast()), receive,
            (&mut result as *mut Option<binder::Result<()>>).cast()) };
        result.expect("AlarmManagerInternal remove omitted result")
    }

    /// Queries the live permission/AppOps policy without a copied cache.
    pub fn should_get_bucket_elevation(&self, package: &str, uid: i32)
        -> binder::Result<bool> {
        let mut result = None;
        unsafe { (self.0.table::<Table>().should_get_bucket_elevation)(self.0.context(),
            package.as_ptr(), package.len(), uid, receive_bool,
            (&mut result as *mut Option<binder::Result<bool>>).cast()) };
        result.expect("AlarmManagerInternal shouldGetBucketElevation omitted result")
    }

    /// Applies a trusted time-zone suggestion through Alarm's original implementation.
    pub fn set_time_zone(&self, zone: &str, confidence: i32, log: &str) -> binder::Result<()> {
        let mut result = None;
        unsafe { (self.0.table::<Table>().set_time_zone)(self.0.context(), zone.as_ptr(),
            zone.len(), confidence, log.as_ptr(), log.len(), receive,
            (&mut result as *mut Option<binder::Result<()>>).cast()) };
        result.expect("AlarmManagerInternal setTimeZone omitted result")
    }

    /// Applies a trusted wall-time suggestion through Alarm's original implementation.
    pub fn set_time(&self, millis: i64, confidence: i32, log: &str) -> binder::Result<()> {
        let mut result = None;
        unsafe { (self.0.table::<Table>().set_time)(self.0.context(), millis, confidence,
            log.as_ptr(), log.len(), receive,
            (&mut result as *mut Option<binder::Result<()>>).cast()) };
        result.expect("AlarmManagerInternal setTime omitted result")
    }
}

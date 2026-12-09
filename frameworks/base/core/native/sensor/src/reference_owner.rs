// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/hardware/Sensor.java
// Copyright (C) 2008 The Android Open Source Project

//! C carriers only. All list, listener, queue and Sensor identity authority stays in this owner.
use super::{Sensor, SystemSensorManager, SensorEventListener, SensorEvent, SensorResult,
    SensorListener, SensorTriggerEvent, SensorTriggerListener};
use super::trigger::SensorTrigger;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::{CallbackFailure, Handler};
use crate::native_sensor_manager_reference::{SensorReference, SensorManagerTable, ReceiveSensor,
    ChangedCallback, ListenerReference, TriggerCallback, TriggerListenerReference};
use std::{ffi::c_void, sync::Arc};

// Compare the same immutable Java string values, without lossy UTF-8 or a private codec.
unsafe fn matches(units: &[u16], value: *const u8, len: usize) -> bool {
    let value = std::str::from_utf8_unchecked(std::slice::from_raw_parts(value, len));
    units.iter().copied().eq(value.encode_utf16())
}
fn sensor_reference(sensor: Arc<Sensor>) -> SensorReference {
    unsafe extern "C" fn retain(context: *const c_void) { Arc::increment_strong_count(context.cast::<Sensor>()); }
    unsafe extern "C" fn release(context: *const c_void) { Arc::decrement_strong_count(context.cast::<Sensor>()); }
    unsafe extern "C" fn name(context: *const c_void, value: *const u8, len: usize) -> bool {
        matches(&(*context.cast::<Sensor>()).name, value, len)
    }
    unsafe extern "C" fn kind(context: *const c_void, value: *const u8, len: usize) -> bool {
        matches(&(*context.cast::<Sensor>()).string_type, value, len)
    }
    SensorReference { sensor_type: sensor.sensor_type,
        wake_up: sensor.is_wake_up_sensor(), maximum_range: sensor.max_range,
        reference: unsafe { SharedReference::from_owned(Reference::from_raw_parts(Arc::into_raw(sensor).cast(), retain, release)) },
        name_equals: name, type_equals: kind }
}
unsafe extern "C" fn all(context: *const c_void, receive: ReceiveSensor, output: *mut c_void) {
    for sensor in (*context.cast::<SystemSensorManager>()).full_sensors() {
        receive(output, &sensor_reference(sensor.clone()));
    }
}
unsafe extern "C" fn default_sensor(context: *const c_void, kind: i32, receive: ReceiveSensor, output: *mut c_void) {
    let sensor = (*context.cast::<SystemSensorManager>()).default_sensor(kind).map(sensor_reference);
    receive(output, sensor.as_ref().map_or(std::ptr::null(), |sensor| sensor));
}
struct Listener(ChangedCallback);
impl SensorEventListener for Listener {
    fn owner_name(&self) -> &str { self.0.owner_name() }
    fn on_sensor_changed(&self, event: &SensorEvent<'_>) -> SensorResult<()> {
        self.0.changed(event.values, event.timestamp).map_err(Into::into)
    }
    fn source_root(&self) -> SensorResult<Option<native_application_abi::SourceLease>> {
        self.0.source_root().map_err(Into::into)
    }
    // Original reached Proximity listener explicitly ignores onAccuracyChanged.
}
// The nested Arc keeps the SAME trait-object identity accepted by the existing listener map.
struct ListenerOwner(SensorListener);
unsafe extern "C" fn listener(callback: *const ChangedCallback) -> ListenerReference {
    unsafe extern "C" fn retain(context: *const c_void) { Arc::increment_strong_count(context.cast::<ListenerOwner>()); }
    unsafe extern "C" fn release(context: *const c_void) { Arc::decrement_strong_count(context.cast::<ListenerOwner>()); }
    ListenerReference { reference: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
        Arc::into_raw(Arc::new(ListenerOwner(Arc::new(Listener((*callback).clone()))))).cast(), retain, release )) } }
}
unsafe extern "C" fn register(context: *const c_void, listener: *const ListenerReference,
    sensor: *const SensorReference, delay: i32, handler: *const c_void, latency: i32, accepted: *mut bool)
    -> *mut c_void {
    // Adopts the transferred Handler even if sensor/registration is rejected.
    let handler = if handler.is_null() { None } else { Some(Handler::from_owned_native_handle(handler)) };
    Arc::increment_strong_count(context.cast::<SystemSensorManager>());
    let manager = Arc::from_raw(context.cast::<SystemSensorManager>());
    let listener = &*(*listener).reference.as_ptr().cast::<ListenerOwner>();
    let sensor = sensor.as_ref().map(|sensor| &*sensor.reference.as_ptr().cast::<Sensor>());
    match manager.register_listener(Some(listener.0.clone()), sensor, delay, handler.as_ref(), latency) {
        Ok(value) => { *accepted = value; std::ptr::null_mut() },
        Err(error) => CallbackFailure::from_boxed(error).into_owned_handle(),
    }
}
unsafe extern "C" fn unregister(context: *const c_void, listener: *const ListenerReference) -> *mut c_void {
    let listener = &*(*listener).reference.as_ptr().cast::<ListenerOwner>();
    match (*context.cast::<SystemSensorManager>()).unregister_listener(&listener.0, None) {
        Ok(()) => std::ptr::null_mut(), Err(error) => CallbackFailure::from_boxed(error).into_owned_handle(),
    }
}
struct TriggerListener(TriggerCallback);
impl SensorTriggerEvent for TriggerListener {
    fn owner_name(&self) -> &str { self.0.owner_name() }
    fn on_trigger(&self, event: &SensorTrigger<'_>) -> SensorResult<()> {
        self.0.triggered(&sensor_reference(event.sensor.clone()), event.values, event.timestamp)
            .map_err(Into::into)
    }
}
struct TriggerListenerOwner(SensorTriggerListener);
unsafe extern "C" fn trigger_listener(callback: *const TriggerCallback) -> TriggerListenerReference {
    unsafe extern "C" fn retain(context: *const c_void) {
        Arc::increment_strong_count(context.cast::<TriggerListenerOwner>());
    }
    unsafe extern "C" fn release(context: *const c_void) {
        Arc::decrement_strong_count(context.cast::<TriggerListenerOwner>());
    }
    TriggerListenerReference { reference: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
        Arc::into_raw(Arc::new(TriggerListenerOwner(
            Arc::new(TriggerListener((*callback).clone()))))).cast(), retain, release,
    )) } }
}
unsafe extern "C" fn request_trigger(context: *const c_void,
    listener: *const TriggerListenerReference, sensor: *const SensorReference,
    accepted: *mut bool) -> *mut c_void {
    Arc::increment_strong_count(context.cast::<SystemSensorManager>());
    let manager = Arc::from_raw(context.cast::<SystemSensorManager>());
    let listener = &*(*listener).reference.as_ptr().cast::<TriggerListenerOwner>();
    let sensor = sensor.as_ref().map(|sensor| &*sensor.reference.as_ptr().cast::<Sensor>());
    match manager.request_trigger_sensor(listener.0.clone(), sensor) {
        Ok(value) => { *accepted = value; std::ptr::null_mut() },
        Err(error) => CallbackFailure::from_boxed(error).into_owned_handle(),
    }
}
unsafe extern "C" fn cancel_trigger(context: *const c_void,
    listener: *const TriggerListenerReference, sensor: *const SensorReference,
    removed: *mut bool) -> *mut c_void {
    let listener = &*(*listener).reference.as_ptr().cast::<TriggerListenerOwner>();
    let sensor = sensor.as_ref().map(|sensor| &*sensor.reference.as_ptr().cast::<Sensor>());
    match (*context.cast::<SystemSensorManager>()).cancel_trigger_sensor(&listener.0, sensor, true) {
        Ok(value) => { *removed = value; std::ptr::null_mut() },
        Err(error) => CallbackFailure::from_boxed(error).into_owned_handle(),
    }
}
pub(super) static TABLE: SensorManagerTable = SensorManagerTable {
    all, default_sensor, listener, register, unregister,
    trigger_listener, request_trigger, cancel_trigger,
};

// Same issuer as sensor_reference and the existing register/default readers;
// this ordinary Rust call adds no C carrier/slot or second Sensor allocation.
pub(super) unsafe fn sensor_diagnostic_text(sensor:&SensorReference)->Vec<u16>{
    (*sensor.reference.as_ptr().cast::<Sensor>()).diagnostic_text()
}

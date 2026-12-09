// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/hardware/input/InputManager.java
// Copyright (C) 2012 The Android Open Source Project

//! Stateless handle for the original process-wide InputManagerGlobal shared object.
//! No InputManager cache or service lookup is copied into the caller image.

#[cfg(native_framework_libcore)]
use crate::native_system_properties;
#[cfg(not(native_framework_libcore))]
extern crate self as native_input_manager_global_client;
#[cfg(not(native_framework_libcore))]
extern crate native_input_monitor_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_key_event_client;
#[cfg(not(native_framework_libcore))]
extern crate native_lights_manager_client;

use native_binder_death::BinderFailure;
use native_context_abi::StatusRef;
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, Looper, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use native_application_abi::{Reference, SharedReference};
use crate::native_lights_manager_client::{Light, LightView};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;

#[repr(C)]
struct FailureRef {
    kind: u8,
    status: StatusRef,
    exception: i32,
    transaction: i32,
    service: i32,
    message: *const u8,
    message_len: usize,
}

#[repr(C)]
struct ListenerWire {
    owner: SharedReference,
    send: unsafe extern "C" fn(*const c_void, i32, i32),
    clear: unsafe extern "C" fn(*const c_void),
}

/// Original Framework singleton's construction or query failure.
#[derive(Debug)]
pub enum Error {
    /// Non-RemoteException escaped from Framework ServiceManager.getService.
    ServiceManager(BinderFailure),
    /// Original generated IInputManager exception, including a local exception when present.
    Binder(binder::Status),
    /// An invalid nullable or odd-sized changed-device/ID array; never treated as empty.
    MalformedDevices,
    /// Handler() on a thread with no prepared Looper, after the Global cache was populated.
    MissingLooper,
    /// InputManager(Context) dereferenced a null early getInstance result.
    NullGlobal,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ServiceManager(error) => write!(f, "{error}"),
            Self::Binder(error) => write!(f, "{error}"),
            Self::MalformedDevices => write!(f, "malformed InputManager device array"),
            Self::NullGlobal => write!(f, "InputManagerGlobal.getInstance() was null"),
            Self::MissingLooper => write!(f, "Can't create handler inside thread without Looper"),
        }
    }
}
impl std::error::Error for Error {}

impl FailureRef {
    unsafe fn check(&self) -> Result<(), Error> {
        match self.kind {
            0 => Ok(()),
            1 => {
                let bytes = if self.message_len == 0 { &[] }
                    else { std::slice::from_raw_parts(self.message, self.message_len) };
                Err(Error::ServiceManager(BinderFailure {
                    exception_code: self.exception, transaction_error: self.transaction,
                    service_specific_error: self.service,
                    message: String::from_utf8_lossy(bytes).into_owned(),
                }))
            }
            2 => Err(Error::Binder(self.status.copy_result()
                .expect_err("non-OK InputManager Binder failure"))),
            3 => Err(Error::MalformedDevices),
            _ => Err(Error::MissingLooper),
        }
    }
}

extern "C" {
    fn native_input_manager_global_get_instance(output: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, *const c_void, *const FailureRef));
    fn native_input_manager_global_release(manager: *const c_void);
    fn native_input_manager_global_strategy(manager: *const c_void, output: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    fn native_input_manager_global_device_ids(manager: *const c_void, output: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, *const i32, usize, *const FailureRef));
    fn native_input_manager_global_device(manager: *const c_void, id: i32, output: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, *const c_void, *const FailureRef));
    fn native_input_manager_global_device_release(device: *const c_void);
    fn native_input_manager_global_device_id(device: *const c_void) -> i32;
    fn native_input_manager_global_device_generation(device: *const c_void) -> i32;
    fn native_input_manager_global_device_descriptor(device: *const c_void,
        output: *mut c_void, complete: unsafe extern "C" fn(*mut c_void, *const u16, usize));
    fn native_input_manager_global_lights(manager: *const c_void, device_id: i32,
        output: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, *const LightView, usize, *const FailureRef));
    fn native_input_manager_global_device_is_full_keyboard(device: *const c_void) -> bool;
    fn native_input_manager_global_device_has_battery(device: *const c_void) -> bool;
    fn native_input_manager_global_device_has_host_usi_version(device: *const c_void) -> bool;
    fn native_input_manager_global_register_listener(manager: *const c_void, identity: usize,
        create_context: *mut c_void, create: unsafe extern "C" fn(*mut c_void, *mut ListenerWire) -> bool,
        output: *mut c_void, complete: unsafe extern "C" fn(*mut c_void, *const FailureRef));
    fn native_input_manager_global_unregister_listener(manager: *const c_void, identity: usize);
}

/// Original InputManager.InputDeviceListener's three Handler-delivered events.
pub trait InputDeviceListener: Send + Sync {
    /// Called on the selected Handler when the device appears.
    fn on_input_device_added(&self, id: i32) -> Result<(), CallbackFailure>;
    /// Called on the selected Handler when the device disappears.
    fn on_input_device_removed(&self, id: i32) -> Result<(), CallbackFailure>;
    /// Called on the selected Handler when a loaded device generation changes.
    fn on_input_device_changed(&self, id: i32) -> Result<(), CallbackFailure>;
}

struct ListenerEventDispatcher { listener: Arc<dyn InputDeviceListener> }
impl TypedEventDispatcher<(i32, i32)> for ListenerEventDispatcher {
    fn dispatch(&self, event: (i32, i32)) {
        self.try_dispatch(event).expect("InputDeviceListener callback failed");
    }

    fn try_dispatch(&self, (event, id): (i32, i32)) -> Result<(), CallbackFailure> {
        match event {
            1 => self.listener.on_input_device_added(id),
            2 => self.listener.on_input_device_removed(id),
            3 => self.listener.on_input_device_changed(id),
            _ => unreachable!("original InputDeviceListener message code"),
        }
    }
}

struct ListenerDelegate { handler: TypedHandler<(i32, i32)> }
unsafe extern "C" fn retain_listener(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<ListenerDelegate>());
}
unsafe extern "C" fn release_listener(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<ListenerDelegate>()));
}
unsafe extern "C" fn send_listener(data: *const c_void, event: i32, id: i32) {
    let delegate = &*data.cast::<ListenerDelegate>();
    match delegate.handler.send((event, id), MessageOptions { what: event,
        ..MessageOptions::default() }) {
        Ok(()) | Err(HandlerError::QueueClosed) => {}, // Java ignores sendMessage's false.
        Err(HandlerError::CallbackFailed(_)) => unreachable!("send only enqueues"),
        Err(HandlerError::NullTokenOnSharedHandler) => unreachable!("no token is used"),
    }
}
unsafe extern "C" fn clear_listener(data: *const c_void) {
    let delegate = &*data.cast::<ListenerDelegate>();
    delegate.handler.handler().remove_callbacks_and_messages(None)
        .expect("InputDeviceListenerDelegate is a distinct, non-shared Handler");
}

struct Registration {
    listener: Arc<dyn InputDeviceListener>,
    handler: Option<Handler>,
}
unsafe extern "C" fn create_listener(context: *mut c_void, output: *mut ListenerWire) -> bool {
    let registration = &*context.cast::<Registration>();
    // Handler supplied by caller selects its Looper, but the delegate is a distinct Handler.
    let handler = match &registration.handler {
        Some(handler) => handler.create_handler(false, false),
        None => match Looper::current_queue() {
            Some(queue) => queue.create_handler(false, false),
            None => return false,
        },
    };
    let dispatcher = Arc::new(ListenerEventDispatcher {
        listener: Arc::clone(&registration.listener),
    });
    let delegate = Arc::new(ListenerDelegate { handler: handler.typed(dispatcher) });
    output.write(ListenerWire { owner: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
        Arc::into_raw(delegate).cast(), retain_listener, release_listener,
    )) }, send: send_listener, clear: clear_listener });
    true
}

struct GlobalHandle(NonNull<c_void>);
unsafe impl Send for GlobalHandle {}
unsafe impl Sync for GlobalHandle {}
impl Drop for GlobalHandle {
    fn drop(&mut self) { unsafe { native_input_manager_global_release(self.0.as_ptr()); } }
}

/// One retained reference to the same process-wide InputManagerGlobal singleton.
#[derive(Clone)]
pub struct InputManagerGlobal(Arc<GlobalHandle>);
impl InputManagerGlobal {
    /// Same InputEvent overload used by KeyButtonView with no target UID.
    #[cfg(target_os = "android")]
    pub fn inject_key_event(&self, event: &crate::native_key_event_client::KeyEvent, mode: i32)
        -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_input_manager_global_inject_input_event(manager: *const c_void,
                event: *const native_application_abi::Reference, mode: i32, target_uid: i32,
                result: *mut bool) -> *mut c_void;
        }
        let mut output = false;
        let failure = unsafe {
            native_input_manager_global_inject_input_event(self.0.0.as_ptr(), event.as_reference(),
                mode, -1, &mut output)
        };
        if failure.is_null() { Ok(output) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original getInstance with its actual owned failure carrier, sharing the
    /// SAME static singleton/cache and nullable early-service result.
    pub fn get_instance_original() -> Result<Option<Self>, CallbackFailure> {
        extern "C" { fn native_input_manager_global_get_instance_original(output: *mut *const c_void) -> *mut c_void; }
        let mut output = std::ptr::null();
        let failure = unsafe { native_input_manager_global_get_instance_original(&mut output) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(NonNull::new(output.cast_mut()).map(|pointer| Self(Arc::new(GlobalHandle(pointer)))))
    }
    /// Real monitorGestureInput, not monitorInput or a caller-local InputMonitor.
    pub fn monitor_gesture_input(&self, name: Option<&[u16]>, display: i32)
        -> Result<Option<crate::native_input_monitor_sdk::InputMonitor>, CallbackFailure> {
        extern "C" { fn native_input_manager_global_monitor_gesture_input(manager: *const c_void,
            name: *const u16, length: usize, display: i32, output: *mut Reference, present: *mut bool) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        let failure = unsafe { native_input_manager_global_monitor_gesture_input(self.0.0.as_ptr(),
            name.map_or(std::ptr::null(), |name| name.as_ptr()), name.map_or(0, <[u16]>::len),
            display, output.as_mut_ptr(), &mut present) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(if present { Some(unsafe { crate::native_input_monitor_sdk::InputMonitor::from_owned_reference(output.assume_init()) }) } else { None })
    }
    /// Borrows this owner's same Global handle for synchronous platform Rust calls.
    pub fn borrowed_owner_handle(&self) -> *const c_void { self.0.0.as_ptr() }
    /// InputDeviceLightsManager.getLights uses the same process-wide IInputManager wire.
    pub fn lights(&self, device_id: i32) -> Result<Vec<Option<Light>>, Error> {
        unsafe extern "C" fn complete(output: *mut c_void, lights: *const LightView,
            count: usize, failure: *const FailureRef) {
            let result = (*failure).check().map(|()| {
                crate::native_lights_manager_client::copy_lights(true, lights, count)
                    .expect("IInputManager.getLights returns non-null list")
            });
            *output.cast::<Option<Result<Vec<Option<Light>>, Error>>>() = Some(result);
        }
        let mut result = None;
        unsafe { native_input_manager_global_lights(self.0.0.as_ptr(), device_id,
            (&mut result as *mut Option<Result<Vec<Option<Light>>, Error>>).cast(), complete) };
        result.expect("synchronous InputManagerGlobal.getLights")
    }
    /// Original getInstance: returns None before the input Binder is published and retries later.
    pub fn get_instance() -> Result<Option<Self>, Error> {
        unsafe extern "C" fn complete(output: *mut c_void, pointer: *const c_void,
            failure: *const FailureRef) {
            let result = (*failure).check().map(|()| NonNull::new(pointer.cast_mut())
                .map(|pointer| InputManagerGlobal(Arc::new(GlobalHandle(pointer)))));
            *output.cast::<Option<Result<Option<InputManagerGlobal>, Error>>>() = Some(result);
        }
        let mut result = None;
        unsafe { native_input_manager_global_get_instance(
            (&mut result as *mut Option<Result<Option<Self>, Error>>).cast(), complete); }
        result.expect("synchronous InputManagerGlobal.getInstance")
    }

    /// Constructor-cached VelocityTracker strategy; RemoteException alone cached null.
    pub fn velocity_tracker_strategy(&self) -> Option<String> {
        unsafe extern "C" fn complete(output: *mut c_void, value: *const u8, length: usize) {
            let value = if value.is_null() { None } else {
                Some(String::from_utf8_lossy(std::slice::from_raw_parts(value, length)).into_owned())
            };
            *output.cast::<Option<Option<String>>>() = Some(value);
        }
        let mut result = None;
        unsafe { native_input_manager_global_strategy(self.0.0.as_ptr(),
            (&mut result as *mut Option<Option<String>>).cast(), complete); }
        result.expect("synchronous strategy query")
    }

    /// First call registers one changed-listener Binder, then obtains IDs under the same lock.
    pub fn input_device_ids(&self) -> Result<Vec<i32>, Error> {
        unsafe extern "C" fn complete(output: *mut c_void, ids: *const i32, length: usize,
            failure: *const FailureRef) {
            let result = (*failure).check().map(|()| if length == 0 { Vec::new() }
                else { std::slice::from_raw_parts(ids, length).to_vec() });
            *output.cast::<Option<Result<Vec<i32>, Error>>>() = Some(result);
        }
        let mut result = None;
        unsafe { native_input_manager_global_device_ids(self.0.0.as_ptr(),
            (&mut result as *mut Option<Result<Vec<i32>, Error>>).cast(), complete); }
        result.expect("synchronous InputManagerGlobal.getInputDeviceIds")
    }

    /// Original lazy per-ID full InputDevice value, with shared Global cache identity.
    pub fn input_device(&self, id: i32) -> Result<Option<InputDevice>, Error> {
        unsafe extern "C" fn complete(output: *mut c_void, pointer: *const c_void,
            failure: *const FailureRef) {
            let result = (*failure).check().map(|()| NonNull::new(pointer.cast_mut())
                .map(|pointer| InputDevice(Arc::new(DeviceHandle(pointer)))));
            *output.cast::<Option<Result<Option<InputDevice>, Error>>>() = Some(result);
        }
        let mut result = None;
        unsafe { native_input_manager_global_device(self.0.0.as_ptr(), id,
            (&mut result as *mut Option<Result<Option<InputDevice>, Error>>).cast(), complete); }
        result.expect("synchronous InputManagerGlobal.getInputDevice")
    }

    /// Original registerInputDeviceListener: populate, deduplicate by object identity, then
    /// construct a distinct Handler on the supplied or current Looper under the same monitor.
    pub fn register_input_device_listener(&self, listener: Arc<dyn InputDeviceListener>,
        handler: Option<&Handler>) -> Result<(), Error> {
        unsafe extern "C" fn complete(output: *mut c_void, failure: *const FailureRef) {
            *output.cast::<Option<Result<(), Error>>>() = Some((*failure).check());
        }
        let identity = Arc::as_ptr(&listener).cast::<()>() as usize;
        let mut registration = Registration { listener, handler: handler.cloned() };
        let mut result = None;
        unsafe { native_input_manager_global_register_listener(self.0.0.as_ptr(), identity,
            (&mut registration as *mut Registration).cast(), create_listener,
            (&mut result as *mut Option<Result<(), Error>>).cast(), complete); }
        result.expect("synchronous InputManagerGlobal.registerInputDeviceListener")
    }

    /// Original unregisterInputDeviceListener: no populate or Binder call, remove all queued
    /// delegate messages before releasing the entry, under the Global monitor.
    pub fn unregister_input_device_listener(&self, listener: &Arc<dyn InputDeviceListener>) {
        let identity = Arc::as_ptr(listener).cast::<()>() as usize;
        unsafe { native_input_manager_global_unregister_listener(self.0.0.as_ptr(), identity); }
    }
}

/// InputSettings.isStylusPointerIconEnabled's optional sysprop half. The Context-specific
/// resource is read first by InputManager, so this is invoked only when that resource is false.
pub fn force_enable_stylus_pointer_icon() -> Result<bool, native_system_properties::Error> {
    native_system_properties::get_boolean(
        "persist.debug.input.force_enable_stylus_pointer_icon", false)
}

struct DeviceHandle(NonNull<c_void>);
unsafe impl Send for DeviceHandle {}
unsafe impl Sync for DeviceHandle {}
impl Drop for DeviceHandle {
    fn drop(&mut self) { unsafe { native_input_manager_global_device_release(self.0.as_ptr()); } }
}

/// Complete original InputDevice Parcelable retained in the shared owner; only reached fields
/// are projected across this narrow Context-client boundary.
#[derive(Clone)]
pub struct InputDevice(Arc<DeviceHandle>);
impl InputDevice {
    /// Borrows the same complete InputDevice allocation while this SDK lease remains live.
    pub fn borrowed_owner_handle(&self) -> *const c_void { self.0.0.as_ptr() }
    /// Original InputDevice.getId.
    pub fn id(&self) -> i32 {
        unsafe { native_input_manager_global_device_id(self.0.0.as_ptr()) }
    }
    /// Original InputDevice.getGeneration.
    pub fn generation(&self) -> i32 {
        unsafe { native_input_manager_global_device_generation(self.0.0.as_ptr()) }
    }

    /// Original nullable UTF-16 descriptor from this retained InputDevice value.
    pub fn descriptor_utf16(&self) -> Option<Vec<u16>> {
        unsafe extern "C" fn complete(output: *mut c_void, units: *const u16, length: usize) {
            let descriptor = if units.is_null() { None } else if length == 0 { Some(Vec::new()) }
                else { Some(std::slice::from_raw_parts(units, length).to_vec()) };
            *output.cast::<Option<Option<Vec<u16>>>>() = Some(descriptor);
        }
        let mut descriptor = None;
        unsafe { native_input_manager_global_device_descriptor(self.0.0.as_ptr(),
            (&mut descriptor as *mut Option<Option<Vec<u16>>>).cast(), complete) };
        descriptor.expect("InputDevice descriptor completed synchronously")
    }

    /// Original InputDevice.isVirtual, using the same retained Parcel identity.
    pub fn is_virtual(&self) -> bool { self.id() < 0 }

    /// Original InputDevice.isFullKeyboard from the complete retained Parcelable.
    pub fn is_full_keyboard(&self) -> bool {
        unsafe { native_input_manager_global_device_is_full_keyboard(self.0.0.as_ptr()) }
    }

    /// Original InputDevice.hasBattery.
    pub fn has_battery(&self) -> bool {
        unsafe { native_input_manager_global_device_has_battery(self.0.0.as_ptr()) }
    }

    /// Whether InputDevice.getHostUsiVersion would return non-null.
    pub fn has_host_usi_version(&self) -> bool {
        unsafe { native_input_manager_global_device_has_host_usi_version(self.0.0.as_ptr()) }
    }
}

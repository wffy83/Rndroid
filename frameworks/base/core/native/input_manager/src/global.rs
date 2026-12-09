// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/hardware/input/InputManager.java
// Copyright (C) 2012 The Android Open Source Project

//! One process-wide InputManagerGlobal. The Context-owned InputManager is a separate cache.
//! Only the reached device enumeration path is exposed; other IInputManager methods remain
//! explicit wire gaps rather than fabricated defaults.

#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{Status, StatusCode};
use native_binder_death::BinderFailure;
use native_context_abi::StatusRef;
/// The original immutable Framework Parcelable, shared with platform consumers.
pub use crate::native_framework_input_device::InputDevice;
use crate::native_lights_manager_client::{Light, LightView};
use crate::native_input_manager_interface::{new_changed_listener, InputManagerWire, LocalInputService};
use native_application_abi::{Reference, SharedReference};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, Weak};

enum Failure { ServiceManager(BinderFailure), Binder(Status), MalformedDevices, NoLooper }

/// Borrowed synchronous error projection shared with the stateless Global client.
#[repr(C)]
pub struct FailureRef {
    kind: u8, // 0 success, 1 ServiceManager, 2 Binder, 3 malformed callback, 4 missing Looper
    status: StatusRef,
    exception: i32,
    transaction: i32,
    service: i32,
    message: *const u8,
    message_len: usize,
}

impl FailureRef {
    const OK: Self = Self { kind: 0, status: StatusRef::OK, exception: 0, transaction: 0,
        service: 0, message: std::ptr::null(), message_len: 0 };
}

fn with_failure<R>(failure: &Failure, call: impl FnOnce(&FailureRef) -> R) -> R {
    match failure {
        Failure::ServiceManager(value) => call(&FailureRef { kind: 1, status: StatusRef::OK,
            exception: value.exception_code, transaction: value.transaction_error,
            service: value.service_specific_error, message: value.message.as_ptr(),
            message_len: value.message.len() }),
        Failure::Binder(value) => call(&FailureRef { kind: 2, status: StatusRef::borrow(value),
            exception: 0, transaction: 0, service: 0, message: std::ptr::null(), message_len: 0 }),
        Failure::MalformedDevices => call(&FailureRef { kind: 3, ..FailureRef::OK }),
        Failure::NoLooper => call(&FailureRef { kind: 4, ..FailureRef::OK }),
    }
}

#[repr(C)]
/// Original delegate identity and Handler operations retained across the shared Global C ABI.
pub struct ListenerWire {
    owner: SharedReference,
    send: unsafe extern "C" fn(*const c_void, i32, i32),
    clear: unsafe extern "C" fn(*const c_void),
}
struct ListenerEntry { identity: usize, wire: ListenerWire }

struct Devices {
    // Java's null SparseArray is distinct from an initialized empty SparseArray.
    values: Option<BTreeMap<i32, Option<Arc<InputDevice>>>>,
    changed_listener: Option<binder::SpIBinder>,
    listeners: Vec<ListenerEntry>,
}

struct InputManagerGlobal {
    service: InputManagerWire,
    strategy: Option<String>,
    // This mutex is the original mInputDeviceListeners monitor for both Binder callbacks and
    // synchronous populate/get operations. Callback-side listener delegates join this owner.
    devices: Mutex<Devices>,
}

static INSTANCE: Mutex<Option<Arc<InputManagerGlobal>>> = Mutex::new(None);
// Local Stub metadata only: no Input devices, listener state or strong service owner is copied.
// The registered Reference contains Arc<Weak<InputManagerService>> in the original service image.
static LOCAL_SERVICE: Mutex<Option<LocalInputService>> = Mutex::new(None);

/// Registers the one original Input Binder's local Stub branch during Binder creation.
/// # Safety
/// `methods` is borrowed for this call; its callbacks and retainable weak owner obey the
/// same Send/Sync local-Stub contract as InputManagerService. The method table is transferred
/// only as this same-platform Rust value, never a C struct containing a Rust fn/result.
pub unsafe fn register_local(methods: &LocalInputService) {
    let previous = {
        let mut slot = lock(&LOCAL_SERVICE);
        slot.replace(methods.clone())
    };
    // Releasing a final Reference may execute owner code; never do that under the data mutex.
    drop(previous);
}

/// Removes only the matching Binder/class record when its original local Stub is destroyed.
pub fn unregister_local(binder: usize, class: usize) {
    let previous = {
        let mut slot = lock(&LOCAL_SERVICE);
        if matches!(slot.as_ref(), Some(value) if value.binder_identity == binder &&
            value.class_identity == class) { slot.take() } else { None }
    };
    drop(previous);
}

fn local_service_for(binder: &mut binder::SpIBinder) -> Option<LocalInputService> {
    let identity = unsafe { binder.as_raw() } as usize;
    let Some(class) = binder.get_class() else { return None; };
    let class = class.as_raw() as usize;
    let registered = lock(&LOCAL_SERVICE).as_ref()
        .filter(|value| value.class_identity == class).cloned();
    // Stub.asInterface returns its proxy if queryLocalInterface does not yield the concrete
    // object, including a same-class but different Binder identity after service replacement.
    registered.filter(|value| value.binder_identity == identity)
}

/// Runs the original local listener on the calling InputService Handler thread.
/// A remote or replaced listener uses the caller's oneway proxy path.
pub fn try_local_devices_changed(binder: &binder::SpIBinder, ids: &[i32]) -> Option<binder::Result<()>> {
    let global = lock(&INSTANCE).as_ref().cloned()?;
    let mut binder = binder.clone();
    let binder_identity = unsafe { binder.as_raw() } as usize;
    let class_identity = binder.get_class()?.as_raw() as usize;
    let matches = {
        let devices = lock(&global.devices);
        devices.changed_listener.as_ref().map_or(false, |listener| {
            let mut listener = listener.clone();
            let identity = unsafe { listener.as_raw() } as usize;
            identity == binder_identity && listener.get_class().map_or(false,
                |class| class.as_raw() as usize == class_identity)
        })
    };
    matches.then(|| global.on_devices_changed(Some(ids.to_vec()))
        .map_err(|_| Status::from(StatusCode::BAD_VALUE)))
}

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn instance() -> Result<Option<Arc<InputManagerGlobal>>, Failure> {
    let mut slot = lock(&INSTANCE);
    if let Some(global) = &*slot { return Ok(Some(Arc::clone(global))); }
    let Some(binder) = native_framework_service_manager::get_service("input")
        .map_err(Failure::ServiceManager)? else { return Ok(None); };
    let global = construct_global(binder).map_err(Failure::Binder)?;
    *slot = Some(Arc::clone(&global));
    Ok(Some(global))
}

fn construct_global(mut binder: binder::SpIBinder) -> binder::Result<Arc<InputManagerGlobal>> {
    let local = local_service_for(&mut binder);
    let service = match local {
        Some(methods) => InputManagerWire::from_local(binder, methods),
        None => InputManagerWire::from_binder(binder),
    };
    let strategy = match service.get_velocity_tracker_strategy() {
        Ok(value) => value,
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
            crate::native_log_output::warning(crate::native_log_output::MAIN, "InputManagerGlobal",
                &format!("Could not get VelocityTracker strategy: {error}"));
            None
        }
        Err(error) => return Err(error),
    };
    let global = Arc::new(InputManagerGlobal { service, strategy,
        devices: Mutex::new(Devices { values: None, changed_listener: None,
            listeners: Vec::new() }) });
    Ok(global)
}

fn instance_original() -> Result<Option<Arc<InputManagerGlobal>>, native_handler_runtime::CallbackFailure> {
    let mut slot = lock(&INSTANCE);
    if let Some(global) = &*slot { return Ok(Some(global.clone())); }
    let Some(binder) = native_framework_service_manager::get_service_original("input")?
        else { return Ok(None); };
    let global = construct_global(binder)
        .map_err(native_binder_death::failure::status_to_callback_failure)?;
    *slot = Some(global.clone());
    Ok(Some(global))
}

/// Sends an original system pointer type to InputManagerService. WindowManager
/// uses the same operation when no window is under the displayed pointer.
pub fn set_pointer_icon_type(icon: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
    let global = instance_original()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    global.service.set_pointer_icon_type(icon)
        .map_err(native_binder_death::failure::status_to_callback_failure)
}

/// The device lookup of KeyCharacterMap.load, through the same process-global
/// listener, cache and InputManagerService used by all InputDevice consumers.
pub fn device_for_key_character_map(device_id: i32)
    -> Result<Option<Arc<InputDevice>>, native_handler_runtime::CallbackFailure> {
    let global = instance_original()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let device = global.device(device_id).map_err(input_device_failure)?;
    if device.is_some() {
        return Ok(device);
    }
    const VIRTUAL_KEYBOARD: i32 = -1;
    global.device(VIRTUAL_KEYBOARD).map_err(input_device_failure)
}

fn input_device_failure(failure: Failure) -> native_handler_runtime::CallbackFailure {
    match failure {
        Failure::Binder(status) => native_binder_death::failure::status_to_callback_failure(status),
        Failure::MalformedDevices => native_throwable_sdk::null_pointer_failure(),
        Failure::ServiceManager(_) | Failure::NoLooper => {
            unreachable!("InputManagerGlobal.device cannot produce this failure")
        }
    }
}

/// Same singleton constructor and genuine owned failure, without the older
/// scalar ServiceManager error projection losing its Throwable/cause lease.
/// # Safety
/// Output is exclusively writable and the caller adopts its one Global Arc.
// API: M:android.hardware.input.InputManagerGlobal#getInstance()
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_get_instance_original(output: *mut *const c_void)
    -> *mut c_void {
    match instance_original() {
        Ok(value) => { output.write(value.map_or(std::ptr::null(), |value| Arc::into_raw(value).cast())); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}

/// Original new Binder -> IInputManager.monitorGestureInput -> Remote-only rethrow.
/// # Safety
/// Manager is this original Global allocation, name spans its original UTF16;
/// both output slots are exclusively writable for this synchronous API call.
// API: M:android.hardware.input.InputManagerGlobal#monitorGestureInput(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_monitor_gesture_input(manager: *const c_void,
    name: *const u16, length: usize, display: i32, output: *mut Reference, present: *mut bool) -> *mut c_void {
    let result = (|| {
        let name = if name.is_null() { None } else { Some(std::slice::from_raw_parts(name, length)) };
        #[cfg(native_framework_libcore)]
        let token = crate::native_framework_binder::new_plain_token()?;
        #[cfg(not(native_framework_libcore))]
        let token = native_binder_constructor_sdk::new_plain_token()?;
        let monitor = (*manager.cast::<InputManagerGlobal>()).service.monitor_gesture_input(
            Some(token), name, display).map_err(native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)?;
        present.write(monitor.is_some());
        if let Some(monitor) = monitor { output.write(crate::native_input_monitor::sdk_owner::reference(monitor)); }
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// InputManagerGlobal's original injectInputEvent overload for the APP KeyEvent consumer.
///
/// # Safety
/// Both loans are Framework-issued and retained throughout. The result pointer is writable.
// API: M:android.hardware.input.InputManagerGlobal#injectInputEvent(android.view.InputEvent,int,int)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_inject_input_event(
    manager: *const c_void, event: *const Reference, mode: i32, target_uid: i32, output: *mut bool,
) -> *mut c_void {
    let result = (|| {
        let manager = manager.cast::<InputManagerGlobal>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let event = event.as_ref().ok_or_else(|| native_throwable_sdk::null_pointer_message(
            Some(&"event must not be null".to_utf16_vec())))?;
        let event = crate::native_key_event::key_event_from_reference(event)?;
        let delivered = manager.inject_input_event(event, mode, target_uid)?;
        output.write(delivered);
        Ok::<(), native_handler_runtime::CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

impl InputManagerGlobal {
    #[cfg(target_os = "android")]
    fn inject_input_event(&self, event: &dyn crate::native_input_event::InputEvent, mode: i32, uid: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        if !matches!(mode, 0..=2) {
            return Err(native_throwable_sdk::illegal_argument_message(
                Some(&"mode is invalid".to_utf16_vec())));
        }
        self.service.inject_input_event_to_target(event, mode, uid).map_err(|error| {
            if error.remote_exception {
                native_binder_death::remote_exception::rethrow_callback_failure_from_system_server(
                    error.failure)
            } else {
                error.failure
            }
        })
    }
    fn device_enabled(&self, id: i32) -> binder::Result<bool> {
        self.service.is_input_device_enabled(id).map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                crate::native_log_output::warning_record(crate::native_log_output::MAIN, "InputManagerGlobal",
                    &format!("Could not check enabled status of input device with id = {id}"));
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })
    }
    fn lights(&self, device_id: i32) -> Result<Vec<Option<Light>>, Failure> {
        self.service.get_lights(device_id).map_err(|error| {
            let error = if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error };
            Failure::Binder(error)
        })
    }
    fn populate(self: &Arc<Self>, devices: &mut Devices) -> Result<(), Failure> {
        if devices.changed_listener.is_none() {
            let weak: Weak<Self> = Arc::downgrade(self);
            let listener = new_changed_listener(Arc::new(move |pairs| {
                if let Some(global) = weak.upgrade() {
                    global.on_devices_changed(pairs).map_err(|_| binder::StatusCode::BAD_VALUE)?;
                }
                Ok(())
            }));
            // Java retains the newly registered listener even if the following ID query fails.
            self.service.register_input_devices_changed_listener(&listener)
                .map_err(Failure::Binder)?;
            devices.changed_listener = Some(listener);
        }
        if devices.values.is_none() {
            let ids = self.service.get_input_device_ids().map_err(Failure::Binder)?
                .ok_or(Failure::MalformedDevices)?;
            devices.values = Some(ids.into_iter().map(|id| (id, None)).collect());
        }
        Ok(())
    }

    fn device_ids(self: &Arc<Self>) -> Result<Vec<i32>, Failure> {
        let mut devices = lock(&self.devices);
        self.populate(&mut devices)?;
        Ok(devices.values.as_ref().expect("populate initialized IDs").keys().copied().collect())
    }

    fn device(self: &Arc<Self>, id: i32) -> Result<Option<Arc<InputDevice>>, Failure> {
        let mut devices = lock(&self.devices);
        self.populate(&mut devices)?;
        let values = devices.values.as_mut().expect("populate initialized IDs");
        let Some(current) = values.get_mut(&id) else { return Ok(None); };
        if current.is_none() {
            let value = self.service.get_input_device(id).map_err(Failure::Binder)?.map(Arc::new);
            if let Some(value) = &value { *current = Some(Arc::clone(value)); }
            return Ok(value);
        }
        Ok(current.clone())
    }

    fn device_by_descriptor(self: &Arc<Self>, descriptor: &[u16]) -> Result<Option<Arc<InputDevice>>, Failure> {
        let mut devices = lock(&self.devices);
        self.populate(&mut devices)?;
        // Original SparseArray order and monitor span, including each lazy Binder
        // fetch and partial cache population before a later failure.
        for (&id, current) in devices.values.as_mut().expect("populate initialized IDs").iter_mut() {
            if current.is_none() {
                *current = self.service.get_input_device(id).map_err(Failure::Binder)?.map(Arc::new);
            }
            if let Some(device) = current {
                if device.descriptor().as_deref() == Some(descriptor) { return Ok(Some(device.clone())); }
            }
        }
        Ok(None)
    }

    fn on_devices_changed(&self, pairs: Option<Vec<i32>>) -> Result<(), Failure> {
        let pairs = pairs.ok_or(Failure::MalformedDevices)?;
        let mut devices = lock(&self.devices);
        let values = devices.values.as_ref().ok_or(Failure::MalformedDevices)?;
        // API-34's exact `for (int i = size; --i > 0;)` visits size-1 down to 1 and
        // deliberately skips index 0. Preserve that observable smallest-ID survivor.
        let removed: Vec<i32> = values.keys().rev().take(values.len().saturating_sub(1)).filter(|id|
            !pairs.iter().step_by(2).any(|candidate| candidate == *id)).copied().collect();
        for id in removed {
            devices.values.as_mut().expect("initialized cache").remove(&id);
            devices.send(2, id);
        }
        for index in (0..pairs.len()).step_by(2) {
            let id = pairs[index];
            let values = devices.values.as_mut().expect("initialized cache");
            let event = match values.get(&id) {
                Some(Some(device)) => {
                    // Java accesses i+1 only for an already loaded device, after any earlier
                    // removals/messages. An odd callback may therefore partially mutate state.
                    let generation = *pairs.get(index + 1).ok_or(Failure::MalformedDevices)?;
                    if device.generation() != generation {
                        values.insert(id, None);
                        Some(3)
                    } else {
                        None
                    }
                }
                Some(None) => None,
                None => { values.insert(id, None); Some(1) }
            };
            if let Some(event) = event { devices.send(event, id); }
        }
        Ok(())
    }
}

impl Devices {
    fn send(&self, event: i32, id: i32) {
        for listener in &self.listeners {
            unsafe { (listener.wire.send)(listener.wire.owner.as_ptr(), event, id); }
        }
    }
}

type ManagerComplete = unsafe extern "C" fn(*mut c_void, *const c_void, *const FailureRef);
type IdsComplete = unsafe extern "C" fn(*mut c_void, *const i32, usize, *const FailureRef);
type DeviceComplete = unsafe extern "C" fn(*mut c_void, *const c_void, *const FailureRef);
type StrategyComplete = unsafe extern "C" fn(*mut c_void, *const u8, usize);
type ListenerCreate = unsafe extern "C" fn(*mut c_void, *mut ListenerWire) -> bool;
type ListenerComplete = unsafe extern "C" fn(*mut c_void, *const FailureRef);

/// Original platform InputManager.isInputDeviceEnabled through this same Global.
/// # Safety
/// `manager` must borrow a live handle issued by this owner, held throughout the call.
pub unsafe fn device_enabled_for_platform(manager: *const c_void, id: i32) -> binder::Result<bool> {
    (*manager.cast::<InputManagerGlobal>()).device_enabled(id)
}

/// Same original InputDevice.getSources value; no independent device projection is stored.
/// # Safety
/// `device` must borrow a live InputDevice handle issued by this owner.
pub unsafe fn device_sources_for_platform(device: *const c_void) -> i32 {
    (*device.cast::<InputDevice>()).sources()
}

/// Borrow the same immutable InputDevice retained by this Global's SDK lease.
/// This keeps platform getters in their original Framework owner and does not
/// reinterpret the SDK's Arc pointer as the inner C++ Parcel allocation.
/// # Safety
/// `device` borrows a live Global-issued SDK InputDevice throughout `operation`.
pub unsafe fn with_device_for_platform<R>(device: *const c_void,
    operation: impl FnOnce(&InputDevice) -> R) -> R {
    operation(&*device.cast::<InputDevice>())
}

/// Original InputManager.getInputDeviceByDescriptor through this same Global,
/// preserving null rejection, the shared cache/monitor and RemoteException handling.
/// # Safety
/// `manager` is borrowed from a live Global SDK lease for this entire call.
pub unsafe fn device_by_descriptor_for_platform(manager: *const c_void, descriptor: Option<&[u16]>)
    -> Result<Option<Arc<InputDevice>>, native_handler_runtime::CallbackFailure> {
    let descriptor = descriptor.ok_or_else(|| native_throwable_sdk::null_pointer_message(
        Some(&"descriptor must not be null.".to_utf16_vec())))?;
    let global = std::mem::ManuallyDrop::new(Arc::from_raw(manager.cast::<InputManagerGlobal>()));
    global.device_by_descriptor(descriptor).map_err(|error| match error {
        Failure::Binder(status) => {
            let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status };
            native_binder_death::failure::status_to_callback_failure(status)
        },
        Failure::ServiceManager(error) => native_handler_runtime::CallbackFailure::new(error),
        Failure::MalformedDevices => native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "InputManagerGlobal malformed device list")),
        Failure::NoLooper => native_throwable_sdk::runtime_exception_message(Some(
            &"Can't create handler inside thread without Looper".to_utf16_vec())),
    })
}

/// Synchronous getInstance: a null pointer with success is original early service absence.
/// # Safety
/// Completion consumes the transferred Arc pointer, or copies the borrowed failure before return.
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_get_instance(output: *mut c_void,
    complete: ManagerComplete) {
    match instance() {
        Ok(Some(global)) => complete(output, Arc::into_raw(global).cast(), &FailureRef::OK),
        Ok(None) => complete(output, std::ptr::null(), &FailureRef::OK),
        Err(error) => with_failure(&error, |failure| complete(output, std::ptr::null(), failure)),
    }
}

/// # Safety
/// `manager` is an owned Global Arc pointer from get_instance and remains live during the call.
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_release(manager: *const c_void) {
    drop(Arc::from_raw(manager.cast::<InputManagerGlobal>()));
}

/// # Safety
/// Same owned Global pointer rule; the callback copies borrowed strategy bytes before return.
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_strategy(manager: *const c_void,
    output: *mut c_void, complete: StrategyComplete) {
    let global = &*manager.cast::<InputManagerGlobal>();
    match &global.strategy {
        Some(strategy) => complete(output, strategy.as_ptr(), strategy.len()),
        None => complete(output, std::ptr::null(), 0),
    }
}

/// # Safety
/// Same owned Global pointer rule; IDs and failure are borrowed only for synchronous completion.
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_device_ids(manager: *const c_void,
    output: *mut c_void, complete: IdsComplete) {
    let global = Arc::from_raw(manager.cast::<InputManagerGlobal>());
    match global.device_ids() {
        Ok(ids) => complete(output, ids.as_ptr(), ids.len(), &FailureRef::OK),
        Err(error) => with_failure(&error, |failure| complete(output, std::ptr::null(), 0, failure)),
    }
    let _ = Arc::into_raw(global);
}

/// # Safety
/// Same owned Global pointer rule; a nonnull InputDevice Arc is transferred to completion.
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_device(manager: *const c_void, id: i32,
    output: *mut c_void, complete: DeviceComplete) {
    let global = Arc::from_raw(manager.cast::<InputManagerGlobal>());
    match global.device(id) {
        Ok(Some(device)) => complete(output, Arc::into_raw(device).cast(), &FailureRef::OK),
        Ok(None) => complete(output, std::ptr::null(), &FailureRef::OK),
        Err(error) => with_failure(&error, |failure| complete(output, std::ptr::null(), failure)),
    }
    let _ = Arc::into_raw(global);
}

/// # Safety
/// Device is an owned Arc pointer transferred by native_input_manager_global_device.
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_device_release(device: *const c_void) {
    drop(Arc::from_raw(device.cast::<InputDevice>()));
}

/// # Safety
/// Device remains live throughout this query.
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_device_id(device: *const c_void) -> i32 {
    (*device.cast::<InputDevice>()).id()
}

/// # Safety
/// Device remains live throughout this query.
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_device_generation(device: *const c_void) -> i32 {
    (*device.cast::<InputDevice>()).generation()
}

/// Original InputDevice descriptor retained in this same complete Parcelable.
/// # Safety
/// `device` remains live and `complete` only borrows the UTF-16 units synchronously.
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_device_descriptor(device: *const c_void,
    output: *mut c_void, complete: unsafe extern "C" fn(*mut c_void, *const u16, usize)) {
    let descriptor = (*device.cast::<InputDevice>()).descriptor();
    match descriptor.as_ref() {
        Some(units) => complete(output, units.as_ptr(), units.len()),
        None => complete(output, std::ptr::null(), 0),
    }
}

/// InputDeviceLightsManager.getLights through this same process-wide InputManagerGlobal.
/// # Safety
/// `manager` is live; completion synchronously borrows the Light values and failure.
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_lights(manager: *const c_void,
    device_id: i32, output: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, *const LightView, usize, *const FailureRef)) {
    let global = &*manager.cast::<InputManagerGlobal>();
    match global.lights(device_id) {
        Ok(lights) => {
            let views = lights.iter().map(|light| Light::view(light.as_ref())).collect::<Vec<_>>();
            complete(output, views.as_ptr(), views.len(), &FailureRef::OK);
        }
        Err(error) => with_failure(&error, |failure| {
            complete(output, std::ptr::null(), 0, failure);
        }),
    }
}

/// # Safety
/// Device remains live throughout this query.
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_device_is_full_keyboard(
    device: *const c_void) -> bool {
    (*device.cast::<InputDevice>()).is_full_keyboard()
}

/// # Safety
/// Device remains live throughout this query.
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_device_has_battery(
    device: *const c_void) -> bool {
    (*device.cast::<InputDevice>()).has_battery()
}

/// # Safety
/// Device remains live throughout this query.
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_device_has_host_usi_version(
    device: *const c_void) -> bool {
    (*device.cast::<InputDevice>()).has_host_usi_version()
}

/// Registers one original InputDeviceListener identity. `create` runs only after populate and
/// duplicate lookup, while the Global listener monitor remains held.
/// # Safety
/// Global pointer is live; create transfers an owned Reference on success, and completion copies
/// the borrowed failure before returning.
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_register_listener(manager: *const c_void,
    identity: usize, create_context: *mut c_void, create: ListenerCreate,
    output: *mut c_void, complete: ListenerComplete) {
    let global = Arc::from_raw(manager.cast::<InputManagerGlobal>());
    let result = (|| {
        let mut devices = lock(&global.devices);
        global.populate(&mut devices)?;
        if devices.listeners.iter().any(|entry| entry.identity == identity) { return Ok(()); }
        let mut wire = std::mem::MaybeUninit::<ListenerWire>::uninit();
        if !create(create_context, wire.as_mut_ptr()) { return Err(Failure::NoLooper); }
        devices.listeners.push(ListenerEntry { identity, wire: wire.assume_init() });
        Ok(())
    })();
    match result {
        Ok(()) => complete(output, &FailureRef::OK),
        Err(error) => with_failure(&error, |failure| complete(output, failure)),
    }
    let _ = Arc::into_raw(global);
}

/// Original unregister removes queued messages from only that delegate's distinct Handler,
/// then removes the listener entry, all under the same Global listener monitor.
/// # Safety
/// Global pointer is live; `identity` is the original listener object's stable data identity.
#[no_mangle]
pub unsafe extern "C" fn native_input_manager_global_unregister_listener(manager: *const c_void,
    identity: usize) {
    let global = Arc::from_raw(manager.cast::<InputManagerGlobal>());
    let mut devices = lock(&global.devices);
    if let Some(index) = devices.listeners.iter().position(|entry| entry.identity == identity) {
        let entry = &devices.listeners[index];
        (entry.wire.clear)(entry.wire.owner.as_ptr());
        devices.listeners.remove(index);
    }
    drop(devices);
    let _ = Arc::into_raw(global);
}

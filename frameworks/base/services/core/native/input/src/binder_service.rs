// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original Framework IInputManager Binder endpoint. Only the currently reached device
//! enumeration/listener transactions are connected; other API-34 transactions remain WIP and
//! must never be answered with fabricated success.

use super::service_constructor::InputManagerService;
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Parcel, Remotable, TransactionCode};
use binder::{ExceptionCode, Interface, SpIBinder, Status, StatusCode};
use native_framework::native_application_abi::{Reference, SharedReference};
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_context_abi::StatusRef;
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_framework::native_framework_input_device::InputDevice;
use native_framework::native_lights_manager_client::{Light, LightView};
use native_framework::native_input_manager_interface::{DESCRIPTOR, LocalInputService, GET_INPUT_DEVICE, GET_INPUT_DEVICE_IDS,
    GET_LIGHTS, GET_VELOCITY_TRACKER_STRATEGY, IS_INPUT_DEVICE_ENABLED,
    REGISTER_INPUT_DEVICES_CHANGED_LISTENER, MONITOR_GESTURE_INPUT, INJECT_INPUT_EVENT,
    INJECT_INPUT_EVENT_TO_TARGET, SET_POINTER_ICON_TYPE, read_input_event};
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Once, Weak};

struct InputManagerBinder {
    owner: Arc<InputManagerService>,
    binder_identity: AtomicUsize,
}
impl Interface for InputManagerBinder {}

extern "C" {
    fn AIBinder_incStrong(binder: *mut binder::unstable_api::AIBinder);
}

unsafe extern "C" fn retain_local_weak(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Weak<InputManagerService>>());
}
unsafe extern "C" fn release_local_weak(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Weak<InputManagerService>>()));
}
unsafe fn local_owner(data: *const c_void) -> Result<Arc<InputManagerService>, Status> {
    (*data.cast::<Weak<InputManagerService>>()).upgrade()
        .ok_or_else(|| StatusCode::DEAD_OBJECT.into())
}
unsafe extern "C" fn local_strategy(data: *const c_void, output: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, *const u8, usize, bool, StatusRef)) {
    match local_owner(data) {
        Ok(owner) => {
            let value = owner.velocity_tracker_strategy();
            complete(output, value.as_ref().map_or(std::ptr::null(), |value| value.as_ptr()),
                value.as_ref().map_or(0, String::len), value.is_some(), StatusRef::OK);
        }
        Err(error) => complete(output, std::ptr::null(), 0, false, StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn local_device_ids(data: *const c_void, output: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, *const i32, usize, StatusRef)) {
    match local_owner(data) {
        Ok(owner) => {
            let ids = owner.input_device_ids();
            complete(output, ids.as_ptr(), ids.len(), StatusRef::OK);
        }
        Err(error) => complete(output, std::ptr::null(), 0, StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn local_device(data: *const c_void, id: i32, output: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, *mut c_void, StatusRef)) {
    let result = local_owner(data).and_then(|owner| {
        let Some(snapshot) = owner.input_device_snapshot() else { return Ok(None); };
        let Some(index) = snapshot.find_index(id) else { return Ok(None); };
        // The Rust InputDevice value owner decodes the exact same complete original payload as
        // the proxy branch; no ID-only local substitute or second device authority is created.
        let mut parcel = Parcel::new();
        snapshot.write_device_to_parcel(index, &mut parcel.borrowed()).map_err(Status::from)?;
        parcel.set_data_position(0).map_err(Status::from)?;
        InputDevice::read_from_parcel(&mut parcel.borrowed())
            .map(Some).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    });
    match result {
        Ok(value) => complete(output, value.map_or(std::ptr::null_mut(), InputDevice::into_owned_handle),
            StatusRef::OK),
        Err(error) => complete(output, std::ptr::null_mut(), StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn local_lights(data: *const c_void, id: i32, output: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, StatusRef, *const LightView, usize)) {
    match local_owner(data) {
        Ok(owner) => {
            let lights = owner.get_lights(id);
            let views = lights.iter().map(|light| Light::view(Some(light))).collect::<Vec<_>>();
            complete(output, StatusRef::OK, views.as_ptr(), views.len());
        }
        Err(error) => complete(output, StatusRef::borrow(&error), std::ptr::null(), 0),
    }
}
unsafe fn local_device_enabled(data: *const c_void, id: i32) -> binder::Result<bool> {
    Ok(local_owner(data)?.is_input_device_enabled(id))
}
unsafe fn local_inject_input_event(data: *const c_void,
    event: Option<&dyn native_framework::native_input_event::InputEvent>, mode: i32, uid: i32)
    -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
    let owner = local_owner(data)
        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
    owner.inject_input_event_to_target(event, mode, uid)
}
unsafe fn local_monitor_gesture_input(data: *const c_void, token: Option<SpIBinder>,
    name: Option<&[u16]>, display: i32)
    -> Result<Option<Arc<native_framework::native_input_monitor::InputMonitor>>,
        native_framework::native_handler_runtime::CallbackFailure> {
    let owner = local_owner(data)
        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
    owner.monitor_gesture_input(token, name, display)
}
unsafe extern "C" fn local_register_listener(data: *const c_void,
    listener: *mut binder::unstable_api::AIBinder, output: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, StatusRef)) {
    let result = local_owner(data).and_then(|owner| {
        if listener.is_null() {
            return Err(Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("listener must not be null")));
        }
        // The caller holds a strong SpIBinder throughout this synchronous local method. Copy
        // that strong reference before constructing an owned Rust SpIBinder for the record.
        AIBinder_incStrong(listener);
        let listener = binder::unstable_api::new_spibinder(listener)
            .expect("incremented non-null listener Binder");
        let pid = BinderTransactionContext::capture().calling_pid();
        owner.register_input_devices_changed_listener(listener, pid)
    });
    match result {
        Ok(()) => complete(output, StatusRef::OK),
        Err(error) => complete(output, StatusRef::borrow(&error)),
    }
}

unsafe fn local_set_pointer_icon_type(data: *const c_void, icon: i32) -> binder::Result<()> {
    unsafe { local_owner(data)? }.set_pointer_icon_type(icon)
}

pub(super) fn new(owner: Arc<InputManagerService>) -> SpIBinder {
    let weak = Arc::new(Arc::downgrade(&owner));
    let binder = Binder::new(InputManagerBinder { owner, binder_identity: AtomicUsize::new(0) });
    let handle = binder.as_binder();
    let binder_identity = unsafe { handle.as_raw() } as usize;
    binder.binder_identity.store(binder_identity, Ordering::Release);
    let methods = LocalInputService {
        binder_identity, class_identity: InputManagerBinder::get_class().as_raw() as usize,
        owner: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(weak).cast(), retain_local_weak, release_local_weak,
        )) },
        strategy: local_strategy, device_ids: local_device_ids, device: local_device,
        get_lights: local_lights,
        register_listener: local_register_listener,
        is_device_enabled: local_device_enabled,
        set_pointer_icon_type: local_set_pointer_icon_type,
        monitor_gesture_input: local_monitor_gesture_input,
        inject_input_event: local_inject_input_event,
    };
    unsafe { native_framework::native_input_manager_global::register_local(&methods) };
    handle
}

impl Drop for InputManagerBinder {
    fn drop(&mut self) {
        let identity = self.binder_identity.load(Ordering::Acquire);
        if identity != 0 {
            native_framework::native_input_manager_global::unregister_local(identity,
                Self::get_class().as_raw() as usize);
        }
    }
}

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        GET_VELOCITY_TRACKER_STRATEGY => ("getVelocityTrackerStrategy",
            "AIDL::java::IInputManager::getVelocityTrackerStrategy::server"),
        GET_INPUT_DEVICE => ("getInputDevice",
            "AIDL::java::IInputManager::getInputDevice::server"),
        GET_INPUT_DEVICE_IDS => ("getInputDeviceIds",
            "AIDL::java::IInputManager::getInputDeviceIds::server"),
        GET_LIGHTS => ("getLights", "AIDL::java::IInputManager::getLights::server"),
        IS_INPUT_DEVICE_ENABLED => ("isInputDeviceEnabled",
            "AIDL::java::IInputManager::isInputDeviceEnabled::server"),
        REGISTER_INPUT_DEVICES_CHANGED_LISTENER => ("registerInputDevicesChangedListener",
            "AIDL::java::IInputManager::registerInputDevicesChangedListener::server"),
        MONITOR_GESTURE_INPUT => ("monitorGestureInput",
            "AIDL::java::IInputManager::monitorGestureInput::server"),
        SET_POINTER_ICON_TYPE => ("setPointerIconType",
            "AIDL::java::IInputManager::setPointerIconType::server"),
        INJECT_INPUT_EVENT => ("injectInputEvent",
            "AIDL::java::IInputManager::injectInputEvent::server"),
        INJECT_INPUT_EVENT_TO_TARGET => ("injectInputEventToTarget",
            "AIDL::java::IInputManager::injectInputEventToTarget::server"),
        _ => return None,
    };
    Some(Endpoint {
        binder_class: "com.android.server.input.InputManagerService",
        method_name,
        transaction_code: code as i32,
        trace_name: Some(trace_name),
    })
}

extern "C" fn before_header(code: u32, _input: *const c_void, _output: *mut c_void,
    flags: u32, _context: *mut c_void) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework::native_framework_binder_dispatch_client::preopen(entry, flags))
}

impl Remotable for InputManagerBinder {
    fn get_descriptor() -> &'static str { DESCRIPTOR }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("IInputManager Binder class initialized") }
    }

    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(entry)?;
        let result = (|| {
            // API-34 generated Stub calls enforceNoDataAvail before entering each method.
            match code {
                SET_POINTER_ICON_TYPE => {
                    let icon = match data.read::<i32>() {
                        Ok(icon) => icon,
                        Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
                    };
                    if data.get_data_position() != data.get_data_size() {
                        return dispatch.recover_parcel_decode_failure(StatusCode::BAD_VALUE, reply);
                    }
                    match self.owner.set_pointer_icon_type(icon) {
                        Ok(()) => reply.write(&Status::ok()),
                        Err(error) => dispatch.recover_service_failure(&error, reply),
                    }
                }
                GET_VELOCITY_TRACKER_STRATEGY => {
                    if data.get_data_position() != data.get_data_size() {
                        return dispatch.recover_parcel_decode_failure(StatusCode::BAD_VALUE, reply);
                    }
                    reply.write(&Status::ok())?;
                    reply.write(&self.owner.velocity_tracker_strategy())
                }
                GET_INPUT_DEVICE => {
                    let device_id: i32 = match data.read() {
                        Ok(value) => value,
                        Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
                    };
                    if data.get_data_position() != data.get_data_size() {
                        return dispatch.recover_parcel_decode_failure(StatusCode::BAD_VALUE, reply);
                    }
                    let snapshot = self.owner.input_device_snapshot();
                    let index = snapshot.as_ref().and_then(|value| value.find_index(device_id));
                    reply.write(&Status::ok())?;
                    match (snapshot, index) {
                        (Some(snapshot), Some(index)) => {
                            reply.write(&1i32)?; // Java AIDL nullable InputDevice presence.
                            snapshot.write_device_to_parcel(index, reply)
                        }
                        _ => reply.write(&0i32),
                    }
                }
                GET_INPUT_DEVICE_IDS => {
                    if data.get_data_position() != data.get_data_size() {
                        return dispatch.recover_parcel_decode_failure(StatusCode::BAD_VALUE, reply);
                    }
                    let ids = self.owner.input_device_ids();
                    reply.write(&Status::ok())?;
                    reply.write(&ids)
                }
                GET_LIGHTS => {
                    let device_id: i32 = match data.read() {
                        Ok(value) => value,
                        Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
                    };
                    if data.get_data_position() != data.get_data_size() {
                        return dispatch.recover_parcel_decode_failure(StatusCode::BAD_VALUE, reply);
                    }
                    let lights = self.owner.get_lights(device_id);
                    let count = i32::try_from(lights.len()).map_err(|_| StatusCode::BAD_VALUE)?;
                    reply.write(&Status::ok())?;
                    reply.write(&count)?;
                    for light in &lights {
                        reply.write(&1i32)?;
                        light.write_contents(reply)?;
                    }
                    Ok(())
                }
                IS_INPUT_DEVICE_ENABLED => {
                    // Generated Java Stub uses Parcel's value-returning readInt, whose
                    // short read yields zero, then the real BadParcelableException guard.
                    let device_id = native_framework::native_binder_death::proxy::read_int(data);
                    if let Err(failure) = native_framework::native_parcel_owner::enforce_no_data_avail(data) {
                        return recover_original_input_failure(&dispatch, failure, reply);
                    }
                    let enabled = self.owner.is_input_device_enabled(device_id);
                    reply.write(&Status::ok())?;
                    reply.write(&enabled)
                }
                MONITOR_GESTURE_INPUT => {
                    let token = native_framework::native_binder_death::proxy::read_strong_binder(data);
                    let name = native_framework::native_binder_death::proxy::read_string16(data);
                    let display = native_framework::native_binder_death::proxy::read_int(data);
                    if let Err(failure) = native_framework::native_parcel_owner::enforce_no_data_avail(data) {
                        return recover_original_input_failure(&dispatch, failure, reply);
                    }
                    let monitor = match self.owner.monitor_gesture_input(token, name.as_deref(), display) {
                        Ok(value) => value,
                        Err(failure) => return recover_original_input_failure(&dispatch, failure, reply),
                    };
                    native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(|status| status.transaction_error())?;
                    match monitor {
                        Some(monitor) => {
                            reply.write(&1i32)?;
                            match monitor.write_to_parcel(reply, 1) {
                                Ok(()) => Ok(()),
                                Err(failure) => recover_original_input_failure(&dispatch, failure, reply),
                            }
                        }
                        None => reply.write(&0i32),
                    }
                }
                INJECT_INPUT_EVENT | INJECT_INPUT_EVENT_TO_TARGET => {
                    use native_framework::native_binder_death::proxy;
                    let result = (|| {
                        let event = read_input_event(data)?;
                        let mode = proxy::read_int(data);
                        let target = if code == INJECT_INPUT_EVENT_TO_TARGET {
                            proxy::read_int(data)
                        } else { -1 };
                        native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                        self.owner.inject_input_event_to_target(
                            event.as_ref().map(|value| value.event()), mode, target)
                    })();
                    match result {
                        Ok(value) => {
                            proxy::write_no_exception(reply).map_err(|status| status.transaction_error())?;
                            reply.write(&value)
                        }
                        Err(failure) => recover_original_input_failure(&dispatch, failure, reply),
                    }
                }
                REGISTER_INPUT_DEVICES_CHANGED_LISTENER => {
                    let listener: Option<SpIBinder> = match data.read() {
                        Ok(value) => value,
                        Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
                    };
                    if data.get_data_position() != data.get_data_size() {
                        return dispatch.recover_parcel_decode_failure(StatusCode::BAD_VALUE, reply);
                    }
                    let Some(listener) = listener else {
                        let status = Status::new_exception_str(ExceptionCode::NULL_POINTER,
                            Some("listener must not be null"));
                        return dispatch.recover_service_failure(&status, reply);
                    };
                    let pid = BinderTransactionContext::capture().calling_pid();
                    match self.owner.register_input_devices_changed_listener(listener, pid) {
                        Ok(()) => reply.write(&Status::ok()),
                        Err(error) => dispatch.recover_service_failure(&error, reply),
                    }
                }
                _ => unreachable!("endpoint admitted only connected Input transactions"),
            }
        })();
        dispatch.finish(data, reply);
        result
    }

    fn on_dump(&self, file: &std::fs::File, _args: &[&std::ffi::CStr])
        -> Result<(), StatusCode> {
        self.owner.dump_input_state(file)
    }
}

// This new original-Java endpoint pairs the same Parcel guard with Binder's retained
// exception writer, rather than serializing a raw NDK BAD_VALUE Status in its place.
fn recover_original_input_failure(dispatch: &Transaction,
    failure: native_framework::native_handler_runtime::CallbackFailure,
    reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    use native_framework::native_framework_binder_dispatch_owner::{self, OriginalSyncReply};
    let result = unsafe { native_framework_binder_dispatch_owner::recover_original_sync_failure(
        dispatch.platform_session(), failure, reply) };
    let result = match result {
        Ok(result) => Ok(result),
        Err(failure) => unsafe { native_framework_binder_dispatch_owner::escape_original_sync_failure(
            dispatch.platform_session(), failure) },
    };
    match result {
        Ok(OriginalSyncReply::Written) => Ok(()),
        Ok(OriginalSyncReply::Escaped(status)) => Err(status),
        Err(_) => Err(StatusCode::INVALID_OPERATION),
    }
}

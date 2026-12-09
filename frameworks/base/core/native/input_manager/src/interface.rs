// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 IInputManager's reached Framework Binder wire. InputManagerGlobal's process-wide
//! cache/listener policy is separate; this module does not duplicate the InputService authority.

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{Interface, SpIBinder, Status, StatusCode};
use native_application_abi::SharedReference;
use native_binder_death::proxy;
use native_context_abi::StatusRef;
use crate::native_framework_input_device::InputDevice;
use crate::native_lights_manager_client::{Light, LightView};
use native_handler_runtime::CallbackFailure;
use crate::native_input_monitor::InputMonitor;
use std::ffi::c_void;
use std::sync::{Arc, Once};

#[cfg(target_os = "android")]
mod injection;
#[cfg(target_os = "android")]
pub use injection::{read_input_event, LocalInjectEvent, INJECT_INPUT_EVENT,
    INJECT_INPUT_EVENT_TO_TARGET};

/// Original API-34 AIDL descriptor.
pub const DESCRIPTOR: &str = "android.hardware.input.IInputManager";
/// Original InputDevicesChangedListener AIDL descriptor.
pub const CHANGED_LISTENER_DESCRIPTOR: &str = "android.hardware.input.IInputDevicesChangedListener";
/// Original AIDL transaction codes, generated from the same API-34 source.
pub const GET_VELOCITY_TRACKER_STRATEGY: u32 = 1;
/// Original AIDL transaction code.
pub const GET_INPUT_DEVICE: u32 = 2;
/// Original AIDL transaction code.
pub const GET_INPUT_DEVICE_IDS: u32 = 3;
/// Original API-34 IInputManager.isInputDeviceEnabled transaction.
pub const IS_INPUT_DEVICE_ENABLED: u32 = 4;
/// Original AIDL transaction code.
pub const REGISTER_INPUT_DEVICES_CHANGED_LISTENER: u32 = 29;
/// Original API-34 `IInputManager.getLights` AIDL transaction code.
pub const GET_LIGHTS: u32 = 55;
/// Original API-34 IInputManager.setPointerIconType transaction.
pub const SET_POINTER_ICON_TYPE: u32 = 41;
/// Original API-34 AIDL method number, after requestPointerCapture and before addPortAssociation.
pub const MONITOR_GESTURE_INPUT: u32 = 44;
/// Original oneway listener transaction code.
pub const ON_INPUT_DEVICES_CHANGED: u32 = 1;

/// One registered original local Stub identity and its direct service methods. This carries a
/// weak owner reference, not a second Input authority or a Global device cache. The callbacks
/// complete synchronously while their borrowed results and `owner` remain live. The whole table
/// is a same-platform Rust value: its Rust result slot is never transported through C.
#[allow(missing_docs)]
pub struct LocalInputService {
    pub binder_identity: usize,
    pub class_identity: usize,
    pub owner: SharedReference,
    pub strategy: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u8, usize, bool, StatusRef)),
    pub device_ids: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const i32, usize, StatusRef)),
    pub device: unsafe extern "C" fn(*const c_void, i32, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *mut c_void, StatusRef)),
    pub get_lights: unsafe extern "C" fn(*const c_void, i32, *mut c_void,
        unsafe extern "C" fn(*mut c_void, StatusRef, *const LightView, usize)),
    pub register_listener: unsafe extern "C" fn(*const c_void, *mut binder::unstable_api::AIBinder,
        *mut c_void, unsafe extern "C" fn(*mut c_void, StatusRef)),
    // Same-platform local Stub method; this Rust slot does not cross an APP ABI.
    pub is_device_enabled: unsafe fn(*const c_void, i32) -> binder::Result<bool>,
    pub set_pointer_icon_type: unsafe fn(*const c_void, i32) -> binder::Result<()>,
    // Original same-platform local Stub virtual call, with the actual original
    // Throwable carrier. This Rust signature is NEVER an exported C table.
    pub monitor_gesture_input: unsafe fn(*const c_void, Option<SpIBinder>, Option<&[u16]>, i32)
        -> Result<Option<Arc<InputMonitor>>, CallbackFailure>,
    #[cfg(target_os = "android")]
    pub inject_input_event: LocalInjectEvent,
}

impl Clone for LocalInputService {
    fn clone(&self) -> Self {
        Self { binder_identity: self.binder_identity, class_identity: self.class_identity,
            owner: self.owner.clone(), strategy: self.strategy, device_ids: self.device_ids,
            device: self.device, get_lights: self.get_lights,
            register_listener: self.register_listener, is_device_enabled: self.is_device_enabled,
            set_pointer_icon_type: self.set_pointer_icon_type,
            monitor_gesture_input: self.monitor_gesture_input,
            #[cfg(target_os = "android")]
            inject_input_event: self.inject_input_event }
    }
}

/// Original Stub.asInterface result: a local direct service or a remote generated proxy.
pub enum InputManagerWire {
    /// Same-process service object; Binder is retained to protect the registered identity.
    Local {
        /// The original local Stub Binder, retained for its identity and lifetime.
        binder: SpIBinder,
        /// Direct methods of that same Stub, with a weak reference to its service owner.
        methods: LocalInputService,
    },
    /// Cross-process Binder proxy retaining the original transaction wire.
    Proxy(SpIBinder),
}

impl InputManagerWire {
    /// Sets the system pointer style via the original InputManagerService authority.
    pub(crate) fn set_pointer_icon_type(&self, icon: i32) -> binder::Result<()> {
        if let Self::Local { methods, .. } = self {
            return unsafe { (methods.set_pointer_icon_type)(methods.owner.as_ptr(), icon) };
        }
        let reply = self.transact(SET_POINTER_ICON_TYPE, |mut data| data.write(&icon))?;
        let status: Status = reply.read()?;
        if status.is_ok() { Ok(()) } else { Err(status) }
    }
    /// Original generated monitorGestureInput local/proxy result. Parameters and
    /// nullable result are not shortened to a raw InputChannel/monitorInput call.
    pub fn monitor_gesture_input(&self, token: Option<SpIBinder>, name: Option<&[u16]>, display: i32)
        -> Result<Option<Arc<InputMonitor>>, CallbackFailure> {
        if let Self::Local { methods, .. } = self {
            return unsafe { (methods.monitor_gesture_input)(methods.owner.as_ptr(), token, name, display) };
        }
        let Self::Proxy(binder) = self else { unreachable!("local branch returned above") };
        let result = proxy::transact_with_descriptor_typed(binder,
            &DESCRIPTOR.to_utf16_vec(), MONITOR_GESTURE_INPUT, 0, true, |mut data| {
            proxy::write_strong_binder(&mut data, token.as_ref())?;
            proxy::write_string16(&mut data, name)?;
            proxy::write_int(&mut data, display)
        }).map_err(native_binder_death::failure::status_to_callback_failure)?;
        let mut reply = result.parcel.ok_or_else(|| native_binder_death::failure::status_to_callback_failure(
            StatusCode::NOT_ENOUGH_DATA.into()))?;
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        if proxy::read_int(reply.borrowed_ref()) == 0 { return Ok(None); }
        InputMonitor::read_from_parcel(&mut reply.borrowed()).map(Some)
    }
    /// Original Stub.asInterface remote proxy; publication is a separate owner.
    pub fn from_binder(binder: SpIBinder) -> Self { Self::Proxy(binder) }

    /// Original Stub.asInterface local result after the caller verified both registered Binder
    /// identity and class. It retains that Binder while the weak owner is called directly.
    pub fn from_local(binder: SpIBinder, methods: LocalInputService) -> Self {
        Self::Local { binder, methods }
    }

    fn transact<F>(&self, code: u32, write: F) -> binder::Result<binder::binder_impl::Parcel>
    where F: FnOnce(BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let descriptor = DESCRIPTOR.to_utf16_vec();
        let Self::Proxy(binder) = self else { unreachable!("local input method does not transact") };
        let reply = proxy::transact_with_descriptor(binder, &descriptor, code, 0, true, write)?;
        // API-34 generated synchronous proxy ignores the transact boolean and reads the reply.
        // A missing reply is a malformed transport result, never a fabricated service value.
        reply.parcel.ok_or_else(|| StatusCode::NOT_ENOUGH_DATA.into())
    }

    /// Constructor's first IInputManager call, before any device cache or listener creation.
    pub fn get_velocity_tracker_strategy(&self) -> binder::Result<Option<String>> {
        if let Self::Local { methods, .. } = self {
            unsafe extern "C" fn complete(context: *mut c_void, bytes: *const u8, len: usize,
                present: bool, status: StatusRef) {
                let result = &mut *context.cast::<Option<binder::Result<Option<String>>>>();
                *result = Some(status.copy_result().and_then(|()| {
                    if !present { return Ok(None); }
                    let bytes = if len == 0 { &[] } else { std::slice::from_raw_parts(bytes, len) };
                    std::str::from_utf8(bytes).map(|value| Some(value.to_owned()))
                        .map_err(|_| StatusCode::BAD_VALUE.into())
                }));
            }
            let mut result: Option<binder::Result<Option<String>>> = None;
            let output: *mut Option<binder::Result<Option<String>>> = &mut result;
            unsafe { (methods.strategy)(methods.owner.as_ptr(), output.cast(), complete) };
            return result.ok_or(Status::from(StatusCode::FAILED_TRANSACTION))?;
        }
        let reply = self.transact(GET_VELOCITY_TRACKER_STRATEGY, |_| Ok(()))?;
        let status: Status = reply.read()?;
        if !status.is_ok() { return Err(status); }
        reply.read().map_err(Into::into)
    }

    /// Original getInputDeviceIds, including nullable array transport.
    pub fn get_input_device_ids(&self) -> binder::Result<Option<Vec<i32>>> {
        if let Self::Local { methods, .. } = self {
            unsafe extern "C" fn complete(context: *mut c_void, ids: *const i32, len: usize,
                status: StatusRef) {
                let result = &mut *context.cast::<Option<binder::Result<Option<Vec<i32>>>>>();
                *result = Some(status.copy_result().map(|()| {
                    if ids.is_null() { None }
                    else { Some(std::slice::from_raw_parts(ids, len).to_vec()) }
                }));
            }
            let mut result: Option<binder::Result<Option<Vec<i32>>>> = None;
            let output: *mut Option<binder::Result<Option<Vec<i32>>>> = &mut result;
            unsafe { (methods.device_ids)(methods.owner.as_ptr(), output.cast(), complete) };
            return result.ok_or(Status::from(StatusCode::FAILED_TRANSACTION))?;
        }
        let reply = self.transact(GET_INPUT_DEVICE_IDS, |_| Ok(()))?;
        let status: Status = reply.read()?;
        if !status.is_ok() { return Err(status); }
        reply.read().map_err(Into::into)
    }

    /// Full InputDevice.CREATOR payload is decoded by its own Framework value owner.
    pub fn get_input_device(&self, id: i32) -> binder::Result<Option<InputDevice>> {
        if let Self::Local { methods, .. } = self {
            unsafe extern "C" fn complete(context: *mut c_void, device: *mut c_void,
                status: StatusRef) {
                let result = &mut *context.cast::<Option<binder::Result<Option<InputDevice>>>>();
                let device = InputDevice::from_owned_handle(device);
                *result = Some(status.copy_result().map(|()| device));
            }
            let mut result: Option<binder::Result<Option<InputDevice>>> = None;
            let output: *mut Option<binder::Result<Option<InputDevice>>> = &mut result;
            unsafe { (methods.device)(methods.owner.as_ptr(), id, output.cast(), complete) };
            return result.ok_or(Status::from(StatusCode::FAILED_TRANSACTION))?;
        }
        let mut reply = self.transact(GET_INPUT_DEVICE, |mut data| data.write(&id))?;
        let status: Status = reply.read()?;
        if !status.is_ok() { return Err(status); }
        let present: i32 = reply.read()?;
        if present == 0 { return Ok(None); }
        InputDevice::read_from_parcel(&mut reply.borrowed()).map(Some)
            .map_err(native_binder_death::failure::callback_failure_to_status)
    }

    /// Original enabled query, without populating or reading the Global device cache.
    pub fn is_input_device_enabled(&self, id: i32) -> binder::Result<bool> {
        if let Self::Local { methods, .. } = self {
            return unsafe { (methods.is_device_enabled)(methods.owner.as_ptr(), id) };
        }
        let reply = self.transact(IS_INPUT_DEVICE_ENABLED, |mut data| data.write(&id))?;
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())?;
        Ok(native_binder_death::proxy::read_int(reply.borrowed_ref()) != 0)
    }

    /// InputDeviceLightsManager.getLights on the same IInputManager Binder/local Stub.
    pub fn get_lights(&self, device_id: i32) -> binder::Result<Vec<Option<Light>>> {
        if let Self::Local { methods, .. } = self {
            unsafe extern "C" fn complete(context: *mut c_void, status: StatusRef,
                lights: *const LightView, count: usize) {
                *context.cast::<Option<binder::Result<Vec<Option<Light>>>>>() =
                    Some(status.copy_result().map(|()| {
                        if count == 0 { Vec::new() }
                        else { Light::copy_present_views(lights, count).into_iter()
                            .map(Some).collect() }
                    }));
            }
            let mut result = None;
            unsafe { (methods.get_lights)(methods.owner.as_ptr(), device_id,
                (&mut result as *mut Option<binder::Result<Vec<Option<Light>>>>).cast(),
                complete) };
            return result.ok_or(Status::from(StatusCode::FAILED_TRANSACTION))?;
        }
        let mut reply = self.transact(GET_LIGHTS, |mut data| data.write(&device_id))?;
        let status: Status = reply.read()?;
        if !status.is_ok() { return Err(status); }
        let parcel = reply.borrowed();
        let count: i32 = parcel.read()?;
        if count < 0 { return Err(StatusCode::BAD_VALUE.into()); }
        let mut lights = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let present: i32 = parcel.read()?;
            lights.push(if present == 0 { None } else {
                Some(Light::read_contents(&parcel)?)
            });
        }
        Ok(lights)
    }

    /// Original listener Binder is registered once per calling PID by InputManagerGlobal.
    pub fn register_input_devices_changed_listener(&self, listener: &SpIBinder)
        -> binder::Result<()> {
        if let Self::Local { methods, .. } = self {
            unsafe extern "C" fn complete(context: *mut c_void, status: StatusRef) {
                *context.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
            }
            let mut result: Option<binder::Result<()>> = None;
            // The callback borrows this strong Binder for the whole synchronous direct call.
            let borrowed = unsafe { listener.as_raw() };
            let output: *mut Option<binder::Result<()>> = &mut result;
            unsafe { (methods.register_listener)(methods.owner.as_ptr(), borrowed,
                output.cast(), complete) };
            return result.ok_or(Status::from(StatusCode::FAILED_TRANSACTION))?;
        }
        let reply = self.transact(REGISTER_INPUT_DEVICES_CHANGED_LISTENER,
            |mut data| data.write(&Some(listener.clone())))?;
        let status: Status = reply.read()?;
        if status.is_ok() { Ok(()) } else { Err(status) }
    }
}

/// The original nullable int-array callback payload; Binder transport retains one identity.
pub type Changed = dyn Fn(Option<Vec<i32>>) -> binder::Result<()> + Send + Sync + 'static;
struct InputDevicesChangedListener(Arc<Changed>);
impl Interface for InputDevicesChangedListener {}

impl Remotable for InputDevicesChangedListener {
    fn get_descriptor() -> &'static str {
        CHANGED_LISTENER_DESCRIPTOR
    }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe { CLASS = Some(InterfaceClass::new::<Binder<Self>>()); });
        unsafe { CLASS.expect("IInputDevicesChangedListener Binder class initialized") }
    }

    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        _reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        if code != ON_INPUT_DEVICES_CHANGED { return Err(StatusCode::UNKNOWN_TRANSACTION); }
        let ids: Option<Vec<i32>> = data.read()?;
        // The generated one-way Stub rejects trailing payload before invoking the listener.
        if data.get_data_position() != data.get_data_size() { return Err(StatusCode::BAD_VALUE); }
        (self.0)(ids).map_err(|error| match error.transaction_error() {
            StatusCode::OK => StatusCode::UNKNOWN_ERROR,
            transport => transport,
        })
    }

    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr])
        -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}

/// Creates the original one-way callback Binder identity retained by InputManagerGlobal.
pub fn new_changed_listener(callback: Arc<Changed>) -> SpIBinder {
    Binder::new(InputDevicesChangedListener(callback)).as_binder()
}

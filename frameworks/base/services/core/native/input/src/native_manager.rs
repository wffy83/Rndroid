// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! InputManagerService's process-once C++ NativeInputManager and AOSP inputflinger
//! constructor boundary. Normal SystemServer constructs this owner; later policy
//! callbacks and the start gate are still incomplete and remain unverified.


#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{InputAssociations, apply_dispatcher_configuration, apply_reader_configuration};
use super::service_constructor::InputManagerService;
use binder::binder_impl::{BorrowedParcel, Parcel};
use binder::unstable_api::AsNative;
use binder::StatusCode;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::MessageQueue;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_input_event::InputEvent;
use native_framework::native_key_event::KeyEvent;
use native_framework::native_framework_input_channel::InputChannel;
use native_framework::native_lights_manager_client::{Light, LightView};
use native_framework::native_framework_input_device::InputDevice;
use super::local_service::DisplayViewport;
use std::ffi::{c_char, c_void};
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

/// The mature dispatcher's message/status pair, before the Java JNI appends `Status=n`.
pub(in crate::native_input_configuration) struct InputMonitorNativeError {
    pub(in crate::native_input_configuration) message: String,
    pub(in crate::native_input_configuration) status: i32,
}

#[repr(C)]
struct NativeInputChannelCreateResult {
    owned_channel: *mut c_void,
    error_message: *mut c_char,
    dispose: Option<unsafe extern "C" fn(*mut c_void, *const c_void)>,
    dispose_data: *mut c_void,
}
struct NativeErrorMessage(*mut c_char);
impl Drop for NativeErrorMessage {
    fn drop(&mut self) { unsafe { free(self.0.cast()); } }
}

/// Immutable, owned Reader device array. C++ keeps every InputDeviceInfo field in the
/// original Input owner; Rust's reached Handler only projects id/generation.
pub(in crate::native_input_configuration) struct NativeInputDevicesSnapshot(NonNull<c_void>);

unsafe impl Send for NativeInputDevicesSnapshot {}
unsafe impl Sync for NativeInputDevicesSnapshot {}

impl NativeInputDevicesSnapshot {
    unsafe fn from_owned_handle(handle: *mut c_void) -> Option<Self> {
        NonNull::new(handle).map(Self)
    }

    pub(in crate::native_input_configuration) fn id_generations(&self) -> Vec<i32> {
        let count = unsafe { native_input_devices_snapshot_count(self.0.as_ptr()) };
        let mut values = Vec::with_capacity(count.saturating_mul(2));
        for index in 0..count {
            let (mut id, mut generation) = (0, 0);
            let found = unsafe { native_input_devices_snapshot_id_generation(
                self.0.as_ptr(), index, &mut id, &mut generation) };
            assert!(found, "InputReader device snapshot changed after transfer");
            values.extend([id, generation]);
        }
        values
    }

    pub(in crate::native_input_configuration) fn find_index(&self, device_id: i32) -> Option<usize> {
        let count = unsafe { native_input_devices_snapshot_count(self.0.as_ptr()) };
        (0..count).find(|&index| {
            let (mut id, mut generation) = (0, 0);
            let found = unsafe { native_input_devices_snapshot_id_generation(self.0.as_ptr(),
                index, &mut id, &mut generation) };
            found && id == device_id
        })
    }

    pub(in crate::native_input_configuration) fn write_device_to_parcel(&self, index: usize,
        parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let status = unsafe { native_input_devices_snapshot_write_parcel(
            self.0.as_ptr(), index, parcel.as_native().cast_mut().cast()) };
        match status {
            0 => Ok(()),
            code if code == StatusCode::NO_MEMORY as i32 => Err(StatusCode::NO_MEMORY),
            code if code == StatusCode::BAD_VALUE as i32 => Err(StatusCode::BAD_VALUE),
            _ => Err(StatusCode::UNKNOWN_ERROR),
        }
    }

    /// Constructs the original InputDevice[] once, at the Reader notification boundary.
    /// Callers subsequently retain these same Parcelable values rather than re-decoding on
    /// every WMS getInputDevices call.
    pub(in crate::native_input_configuration) fn devices(&self) -> Result<Arc<Vec<Arc<InputDevice>>>, CallbackFailure> {
        let count = unsafe { native_input_devices_snapshot_count(self.0.as_ptr()) };
        let mut devices = Vec::new();
        devices.try_reserve_exact(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for index in 0..count {
            let mut parcel = Parcel::new();
            self.write_device_to_parcel(index, &mut parcel.borrowed())
                .map_err(|error| native_framework::native_binder_death::failure::status_to_callback_failure(error.into()))?;
            // SAFETY: this owned Parcel has just received one complete InputDevice payload;
            // no borrowed view survives the write before rewinding it for the matching reader.
            unsafe { parcel.set_data_position(0).map_err(|error|
                native_framework::native_binder_death::failure::status_to_callback_failure(error.into()))?; }
            devices.push(Arc::new(InputDevice::read_from_parcel(&mut parcel.borrowed())?));
        }
        Ok(Arc::new(devices))
    }
}

impl Drop for NativeInputDevicesSnapshot {
    fn drop(&mut self) { unsafe { native_input_devices_snapshot_release(self.0.as_ptr()) }; }
}

type LongPressTimeout = dyn Fn() -> Result<i32, CallbackFailure> + Send + Sync + 'static;

struct PolicySource {
    context: NativeApplicationContext,
    associations: Arc<InputAssociations>,
    long_press_timeout: Arc<LongPressTimeout>,
    // Original C++ mServiceObj is a process-lifetime strong global reference. The
    // synchronous Reader callback may run before the Java constructor is complete.
    service: Mutex<Option<Arc<InputManagerService>>>,
    pointer_context: Mutex<Option<(i32, NativeApplicationContext)>>,
}

unsafe extern "C" fn reader_configuration(
    owner: *const c_void, configuration: *mut c_void, policy_state: *mut c_void,
) {
    let owner = unsafe { &*owner.cast::<PolicySource>() };
    apply_reader_configuration(
        &owner.associations, &owner.context,
        || (owner.long_press_timeout)(), configuration, policy_state,
    );
}

unsafe extern "C" fn dispatcher_configuration(owner: *const c_void, configuration: *mut c_void) {
    let owner = &*owner.cast::<PolicySource>();
    apply_dispatcher_configuration(|| (owner.long_press_timeout)(), configuration);
}

unsafe extern "C" fn touch_calibration(owner: *const c_void, descriptor: *const u8,
    descriptor_length: usize, rotation: i32, matrix: *mut f32) -> bool {
    if owner.is_null() || descriptor.is_null() || matrix.is_null() { return false; }
    let owner = unsafe { &*owner.cast::<PolicySource>() };
    let descriptor = unsafe { std::slice::from_raw_parts(descriptor, descriptor_length) };
    let descriptor = match std::str::from_utf8(descriptor) {
        Ok(value) => value,
        Err(error) => {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "InputManager",
                &format!("Input descriptor cannot be decoded at policy boundary: {error}"));
            return false;
        }
    };
    let service = owner.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let Some(service) = service else { return false; };
    match service.get_touch_calibration(descriptor, rotation) {
        Ok(values) => { unsafe { std::ptr::copy_nonoverlapping(values.as_ptr(), matrix, 6) }; true }
        Err(error) => {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "InputManager",
                &format!("getTouchCalibrationForInputDevice failed: {error}"));
            false
        }
    }
}

unsafe extern "C" fn notify_configuration_changed(owner: *const c_void,
    when_nanos: i64) -> *mut c_void {
    let owner = &*owner.cast::<PolicySource>();
    let service = owner.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let Some(service) = service else {
        return CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "InputManagerService was not retained before native configuration callback"))
            .into_owned_handle();
    };
    match service.notify_configuration_changed(when_nanos) {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}

unsafe extern "C" fn notify_devices_changed(owner: *const c_void,
    owned_snapshot: *mut c_void) -> *mut c_void {
    let Some(snapshot) = (unsafe { NativeInputDevicesSnapshot::from_owned_handle(owned_snapshot) })
    else {
        return CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "InputReader transferred a null device snapshot")).into_owned_handle();
    };
    let owner = unsafe { &*owner.cast::<PolicySource>() };
    let service = owner.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let Some(service) = service else {
        return CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "InputManagerService was not retained before native devices callback"))
            .into_owned_handle();
    };
    match service.notify_input_devices_changed(snapshot) {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}

unsafe extern "C" fn notify_switch(owner: *const c_void, when_nanos: i64,
    switch_values: u32, switch_mask: u32) -> *mut c_void {
    let owner = unsafe { &*owner.cast::<PolicySource>() };
    let service = owner.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let Some(service) = service else {
        return CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "InputManagerService was not retained before native switch callback"))
            .into_owned_handle();
    };
    match service.notify_switch(when_nanos, switch_values, switch_mask) {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}

unsafe extern "C" fn is_system_ready(owner: *const c_void) -> bool {
    let owner = unsafe { &*owner.cast::<PolicySource>() };
    owner.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref().map_or(false, |service| service.is_system_ready())
}

// ABI-INTEROP: NativeInputManager::interceptKeyBeforeQueueing
unsafe extern "C" fn intercept_key_before_queueing(owner: *const c_void,
    native_event: *const c_void, policy_flags: u32, handled: *mut bool, actions: *mut i32,
) -> *mut c_void {
    let owner = &*owner.cast::<PolicySource>();
    let service = owner.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let Some(service) = service else {
        return native_throwable_sdk::null_pointer_failure().into_owned_handle();
    };
    // The native event is borrowed only through this synchronous call.
    let event = KeyEvent::from_native(native_event);
    let result = service.intercept_key_before_queueing(&event, policy_flags);
    let recycled = event.recycle();
    match result.and_then(|result| recycled.map(|()| result)) {
        Ok(Some(result)) => {
            handled.write(true);
            actions.write(result);
            std::ptr::null_mut()
        }
        Ok(None) => {
            handled.write(false);
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}

// ABI-INTEROP: NativeInputManager::interceptKeyBeforeDispatching
unsafe extern "C" fn intercept_key_before_dispatch(owner: *const c_void, owned_token: *mut c_void,
    native_event: *const c_void, policy_flags: u32, handled: *mut bool, delay: *mut i64,
) -> *mut c_void {
    let token = binder::unstable_api::new_spibinder(owned_token.cast());
    let owner = &*owner.cast::<PolicySource>();
    let service = owner.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let Some(service) = service else {
        return native_throwable_sdk::null_pointer_failure().into_owned_handle();
    };
    let event = KeyEvent::from_native(native_event);
    let result = service.intercept_key_before_dispatching(token.as_ref(), &event, policy_flags);
    let recycled = event.recycle();
    match result.and_then(|decision| recycled.map(|()| decision)) {
        Ok(decision) => {
            handled.write(decision.is_some());
            if let Some(decision) = decision {
                delay.write(decision);
            }
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}

// ABI-INTEROP: NativeInputManager::dispatchUnhandledKey
unsafe extern "C" fn dispatch_unhandled_key(owner: *const c_void, owned_token: *mut c_void,
    native_event: *const c_void, policy_flags: u32, handled: *mut bool, fallback: *mut *mut c_void,
) -> *mut c_void {
    let token = binder::unstable_api::new_spibinder(owned_token.cast());
    let owner = &*owner.cast::<PolicySource>();
    let service = owner.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let Some(service) = service else {
        return native_throwable_sdk::null_pointer_failure().into_owned_handle();
    };
    let event = KeyEvent::from_native(native_event);
    let result = service.dispatch_unhandled_key(token.as_ref(), &event, policy_flags);
    let recycled = event.recycle();
    match result {
        Ok(super::service_constructor::UnhandledKey::Fallback(replacement)) => {
            let converted = replacement.to_native();
            let replacement_recycled = replacement.recycle();
            if let Err(error) = recycled.and(replacement_recycled) {
                return error.into_owned_handle();
            }
            handled.write(true);
            fallback.write(converted.into_owned_native());
            std::ptr::null_mut()
        }
        Ok(decision) => match recycled {
            Ok(()) => {
                handled.write(matches!(decision, super::service_constructor::UnhandledKey::Unchanged));
                std::ptr::null_mut()
            }
            Err(error) => error.into_owned_handle(),
        },
        Err(error) => error.into_owned_handle(),
    }
}

// ABI-INTEROP: NativeInputManager::interceptMotionBeforeQueueing
unsafe extern "C" fn intercept_motion_non_interactive(owner: *const c_void, display_id: i32,
    when_nanos: i64, policy_flags: u32, out_actions: *mut i32) -> *mut c_void {
    let owner = &*owner.cast::<PolicySource>();
    let service = owner.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let result = match &service {
        Some(service) => service.intercept_motion_before_queueing_non_interactive(
            display_id, when_nanos, policy_flags),
        None => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "InputManagerService was not retained before native motion callback"))),
    };
    match result {
        Ok(actions) => { out_actions.write(actions); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}

// ABI-INTEROP: NativeInputManager::getKeyboardLayoutOverlay
unsafe extern "C" fn keyboard_layout_overlay(owner: *const c_void, descriptor: *const c_char,
    vendor: i32, product: i32, context: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char)) -> *mut c_void {
    let outcome = (|| -> Result<(), CallbackFailure> {
        let source = &*owner.cast::<PolicySource>();
        let service = source.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let length = native_string_utf_length(descriptor);
        if length > i32::MAX as usize { return Err(native_throwable_sdk::out_of_memory_failure()); }
        let mut units = Vec::new();
        units.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        units.resize(length, 0u16);
        let used = native_platform_string_decode(descriptor, units.as_mut_ptr());
        units.truncate(used);
        let identifier = native_framework::native_framework_input_device::InputDeviceIdentifier::new(
            Some(units), vendor, product);
        if let Some(overlay) = service.keyboard_layout_overlay(&identifier)? {
            let name = platform_utf_chars(&overlay.descriptor.to_utf16_vec())?;
            // ScopedUtfChars(null) throws this NPE. Never pass a null C pointer
            // onward or synthesize empty file contents after a caught read error.
            let contents = overlay.contents.ok_or_else(|| native_throwable_sdk::null_pointer_message(
                Some(&"str == null".to_utf16_vec())))?;
            let contents = platform_utf_chars(&contents)?;
            complete(context, name.as_ptr().cast(), contents.as_ptr().cast());
        }
        Ok(())
    })();
    match outcome { Ok(()) => std::ptr::null_mut(), Err(failure) => failure.into_owned_handle() }
}

fn platform_utf_chars(units: &[u16]) -> Result<Vec<u8>, CallbackFailure> {
    let length = unsafe { native_platform_string_encoded_length(units.as_ptr(), units.len()) };
    let capacity = length.checked_add(1).ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(capacity).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    bytes.resize(capacity, 0);
    unsafe { native_platform_string_encode(units.as_ptr(), units.len(), bytes.as_mut_ptr().cast()); }
    Ok(bytes)
}

// ABI-INTEROP: NativeInputManager::onPointerDownOutsideFocus
unsafe extern "C" fn pointer_down_outside_focus(owner:*const c_void,owned_token:*mut c_void)->*mut c_void{
    let token=binder::unstable_api::new_spibinder(owned_token.cast());
    let owner=&*owner.cast::<PolicySource>();
    let service=owner.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let result=match &service{
        Some(service)=>service.pointer_down_outside_focus(token.as_ref()),
        None=>Err(native_throwable_sdk::null_pointer_failure()),
    };
    let _guard=(token,service);
    match result{Ok(())=>std::ptr::null_mut(),Err(error)=>error.into_owned_handle()}
}

// ABI-INTEROP: NativeInputManager::notifyFocusChanged
unsafe extern "C" fn notify_focus_changed(owner: *const c_void,
    owned_old_token: *mut c_void, owned_new_token: *mut c_void) -> *mut c_void {
    // Adopt BOTH incoming references before any fallible work. C++ has
    // transferred these same nullable Binder nodes, not borrowed NDK wrappers.
    let old = binder::unstable_api::new_spibinder(owned_old_token.cast());
    let new = binder::unstable_api::new_spibinder(owned_new_token.cast());
    let owner = &*owner.cast::<PolicySource>();
    let service = owner.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let result = match &service {
        Some(service) => service.notify_focus_changed(old.as_ref(), new.as_ref()),
        None => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "InputManagerService was not retained before native focus callback"))),
    };
    // Receiver/tokens retire before their supplying service, on both normal
    // completion and JNI's original log-and-clear failure boundary.
    let _guard = (old, new, service);
    match result {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}

// ABI-INTEROP: NativeInputManager::notifyNoFocusedWindowAnr
unsafe extern "C" fn notify_no_focused_window_anr(owner: *const c_void,
    borrowed_class: *const c_void) -> *mut c_void {
    let application = native_framework::native_input_application_handle::InputApplicationHandle::
        retain_native_class(borrowed_class);
    let owner = &*owner.cast::<PolicySource>();
    let service = owner.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let result = match &service {
        Some(service) => service.notify_no_focused_window_anr(application.as_ref()),
        None => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "InputManagerService was not retained before native no-focus ANR callback"))),
    };
    let _guard = (application, service);
    match result { Ok(()) => std::ptr::null_mut(),
        Err(failure) => failure.into_owned_handle() }
}

// ABI-INTEROP: NativeInputManager::notifyWindowUnresponsive
unsafe extern "C" fn notify_window_unresponsive(owner: *const c_void, owned_token: *mut c_void,
    has_pid: bool, pid: i32, native_reason: *const c_char) -> *mut c_void {
    let token = binder::unstable_api::new_spibinder(owned_token.cast());
    let owner = &*owner.cast::<PolicySource>();
    let service = owner.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let mut reason = None;
    let result = (|| {
        if !native_reason.is_null() {
            // Original NewStringUTF stops at the first NUL and uses ART's actual
            // platform decoder, including its non-scalar UTF-16 result.
            reason = Some(native_core_libart::native_string_factory_owner::from_platform_c_str(
                std::ffi::CStr::from_ptr(native_reason))?);
        }
        let service = service.as_ref().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "InputManagerService was not retained before native window ANR callback")))?;
        service.notify_window_unresponsive(token.as_ref(), if has_pid {Some(pid)} else {None},
            reason.as_deref())
    })();
    let _guard = (token, reason, service);
    match result { Ok(()) => std::ptr::null_mut(),
        Err(failure) => failure.into_owned_handle() }
}

// ABI-INTEROP: NativeInputManager::notifyWindowResponsive
unsafe extern "C" fn notify_window_responsive(owner: *const c_void, owned_token: *mut c_void,
    has_pid: bool, pid: i32) -> *mut c_void {
    let token = binder::unstable_api::new_spibinder(owned_token.cast());
    let owner = &*owner.cast::<PolicySource>();
    let service = owner.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let result = match &service {
        Some(service) => service.notify_window_responsive(token.as_ref(), if has_pid {Some(pid)} else {None}),
        None => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "InputManagerService was not retained before native responsive callback"))),
    };
    let _guard = (token, service);
    match result { Ok(()) => std::ptr::null_mut(),
        Err(failure) => failure.into_owned_handle() }
}

// ABI-INTEROP: NativeInputManager::notifyInputChannelBroken
unsafe extern "C" fn notify_channel_broken(owner: *const c_void, owned_token: *mut c_void) -> *mut c_void {
    let token = binder::unstable_api::new_spibinder(owned_token.cast());
    let owner = &*owner.cast::<PolicySource>();
    let service = owner.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let result = match &service {
        Some(service) => service.notify_input_channel_broken(token.as_ref()),
        None => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "InputManagerService was not retained before native broken-channel callback"))),
    };
    let _guard = (token, service);
    match result {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}

/// Borrowed by the synchronous C++ NativeInputManager call.
#[repr(C)]
struct DisplayViewportWire {
    /// Logical display identifier.
    display_id: i32,
    /// Rotation in quarter turns.
    orientation: i32,
    /// Borrowed logical frame.
    logical_frame: [i32; 4],
    /// Borrowed physical frame.
    physical_frame: [i32; 4],
    /// Physical width.
    device_width: i32,
    /// Physical height.
    device_height: i32,
    /// Active input state.
    is_active: bool,
    /// Borrowed UTF-8 bytes valid for this call.
    unique_id: *const u8,
    /// Length of the borrowed unique identifier.
    unique_id_len: usize,
    /// Port or -1 when absent.
    physical_port: i32,
    /// Viewport classification.
    viewport_type: i32,
}

type RetainPointerSurface = unsafe extern "C" fn(*mut c_void, *mut c_void);
type AppendPointerFrame = unsafe extern "C" fn(*mut c_void, *mut c_void, i32, f32, f32);

#[repr(C)]
struct PointerCallbacks {
    layer: unsafe extern "C" fn(*const c_void, *mut i32) -> *mut c_void,
    parent_surface: unsafe extern "C" fn(*const c_void, i32, *mut c_void, RetainPointerSurface) -> *mut c_void,
    load_icon: unsafe extern "C" fn(*const c_void, i32, i32, bool, *mut c_void, AppendPointerFrame, *mut u32) -> *mut c_void,
    display_changed: unsafe extern "C" fn(*const c_void, i32, f32, f32) -> *mut c_void,
}

impl PolicySource {
    fn pointer_service(&self) -> Result<Arc<InputManagerService>, CallbackFailure> {
        self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn pointer_context(&self, display_id: i32) -> Result<Option<NativeApplicationContext>, CallbackFailure> {
        if display_id == -1 {
            return Ok(None);
        }
        let default = self.context.get_display_id().map_err(|error| CallbackFailure::new(std::io::Error::other(error)))?;
        if default == display_id {
            return Ok(Some(self.context.clone()));
        }
        let context = self.pointer_context.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().filter(|(id, _)| *id == display_id).map(|(_, context)| context.clone());
        if context.is_some() {
            return Ok(context);
        }
        let manager = self.context.display_manager().map_err(CallbackFailure::new)?;
        let Some(display) = manager.get_display(display_id).map_err(CallbackFailure::new)? else {
            return Ok(None);
        };
        let context = self.context.create_display_context(Some(display))?;
        let old = self.pointer_context.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace((display_id, context.clone()));
        drop(old);
        Ok(Some(context))
    }
}

fn pointer_result(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// ABI-INTEROP: NativeInputManager::ensureSpriteControllerLocked
unsafe extern "C" fn pointer_layer(owner: *const c_void, output: *mut i32) -> *mut c_void {
    pointer_result((|| {
        let owner = unsafe { &*owner.cast::<PolicySource>() };
        let layer = owner.pointer_service()?.pointer_window_manager()?.get_pointer_layer()?;
        unsafe { output.write(layer) };
        Ok(())
    })())
}

// ABI-INTEROP: NativeInputManager::getParentSurfaceForPointers
unsafe extern "C" fn pointer_surface(
    owner: *const c_void, display: i32, result: *mut c_void, retain: RetainPointerSurface,
) -> *mut c_void {
    pointer_result((|| {
        let owner = unsafe { &*owner.cast::<PolicySource>() };
        let surface = owner.pointer_service()?.pointer_window_manager()?.get_parent_surface_for_pointers(display)?;
        if let Some(lease) = surface.as_ref().and_then(|surface| surface.native_lease()) {
            unsafe { retain(result, lease.borrowed_native_handle()) };
        }
        Ok(())
    })())
}

// ABI-INTEROP: NativeInputManager::loadPointerIcon, NativeInputManager::loadAdditionalMouseResources
unsafe extern "C" fn pointer_icon(
    owner: *const c_void, display: i32, style: i32, default_display: bool,
    frames: *mut c_void, append: AppendPointerFrame, duration: *mut u32,
) -> *mut c_void {
    pointer_result((|| {
        let owner = unsafe { &*owner.cast::<PolicySource>() };
        let mut context = owner.pointer_context(display)?;
        if context.is_none() && default_display {
            context = owner.pointer_context(0)?;
        }
        let Some(context) = context else { return Ok(()); };
        let display_id = context.get_display_id().map_err(|error| CallbackFailure::new(std::io::Error::other(error)))?;
        if let Some(icon) = native_framework::load_pointer_icon(&context, display_id, style)? {
            let [x, y] = icon.hotspot;
            unsafe {
                icon.with_native_bitmaps(|_, bitmap| append(frames, bitmap, icon.style, x, y))?;
                duration.write(icon.frame_duration);
            }
        }
        Ok(())
    })())
}

// ABI-INTEROP: NativeInputManager::onPointerDisplayIdChanged
unsafe extern "C" fn pointer_display_changed(
    owner: *const c_void, display: i32, x: f32, y: f32,
) -> *mut c_void {
    let owner = unsafe { &*owner.cast::<PolicySource>() };
    pointer_result(owner.pointer_service().and_then(|service| service.post_pointer_display_changed(display, x, y)))
}

const POINTER_CALLBACKS: PointerCallbacks = PointerCallbacks {
    layer: pointer_layer, parent_surface: pointer_surface,
    load_icon: pointer_icon, display_changed: pointer_display_changed,
};

extern "C" {
    fn native_input_manager_dump(manager: *mut c_void, fd: std::os::fd::RawFd) -> bool;
    // Consumes one owned queue handle; retains owner for process life on success.
    fn native_input_manager_create(
        queue: *const c_void,
        owner: *const c_void,
        reader: unsafe extern "C" fn(*const c_void, *mut c_void, *mut c_void),
        dispatcher: unsafe extern "C" fn(*const c_void, *mut c_void),
        touch_calibration: unsafe extern "C" fn(*const c_void, *const u8, usize, i32, *mut f32) -> bool,
        notify_configuration: unsafe extern "C" fn(*const c_void, i64) -> *mut c_void,
        notify_devices: unsafe extern "C" fn(*const c_void, *mut c_void) -> *mut c_void,
        notify_switch: unsafe extern "C" fn(*const c_void, i64, u32, u32) -> *mut c_void,
        notify_focus: unsafe extern "C" fn(*const c_void, *mut c_void, *mut c_void) -> *mut c_void,
        pointer_down_outside_focus: unsafe extern "C" fn(*const c_void, *mut c_void) -> *mut c_void,
        notify_broken: unsafe extern "C" fn(*const c_void, *mut c_void) -> *mut c_void,
        notify_no_focus_anr: unsafe extern "C" fn(*const c_void, *const c_void) -> *mut c_void,
        notify_unresponsive: unsafe extern "C" fn(*const c_void, *mut c_void, bool, i32, *const c_char) -> *mut c_void,
        notify_responsive: unsafe extern "C" fn(*const c_void, *mut c_void, bool, i32) -> *mut c_void,
        system_ready: unsafe extern "C" fn(*const c_void) -> bool,
        keyboard_overlay: unsafe extern "C" fn(*const c_void, *const c_char, i32, i32, *mut c_void,
            unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char)) -> *mut c_void,
        intercept_motion: unsafe extern "C" fn(*const c_void, i32, i64, u32, *mut i32) -> *mut c_void,
        intercept_key: unsafe extern "C" fn(*const c_void, *const c_void, u32,
            *mut bool, *mut i32) -> *mut c_void,
        intercept_key_before_dispatch: unsafe extern "C" fn(*const c_void, *mut c_void,
            *const c_void, u32, *mut bool, *mut i64) -> *mut c_void,
        dispatch_unhandled_key: unsafe extern "C" fn(*const c_void, *mut c_void,
            *const c_void, u32, *mut bool, *mut *mut c_void) -> *mut c_void,
        pointer: *const PointerCallbacks,
    ) -> *mut c_void;
    // ABI-INTEROP: nativeSetInteractive on the same process-lifetime NativeInputManager.
    fn native_input_manager_set_interactive(manager: *mut c_void, interactive: bool);
    fn native_input_manager_set_stylus_button_motion_events_enabled(
        manager: *mut c_void, enabled: bool);
    fn native_input_manager_set_stylus_pointer_icon_enabled(
        manager: *mut c_void, enabled: bool);
    fn native_input_manager_set_display_viewports(manager: *mut c_void,
        viewports: *const DisplayViewportWire, count: usize);
    fn native_input_manager_set_pointer_display_id(manager: *mut c_void, display_id: i32);
    fn native_input_manager_get_lights(manager: *mut c_void, device_id: i32,
        context: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, *const LightView, usize));
    fn native_input_manager_is_device_enabled(manager: *mut c_void, device_id: i32) -> bool;
    fn native_input_manager_sysfs_node_changed(manager: *mut c_void,
        path: *const u8, path_length: usize);
    fn native_input_manager_set_light_color(manager: *mut c_void, device_id: i32,
        light_id: i32, color: i32);
    fn native_input_manager_add_key_remapping(manager: *mut c_void, device_id: i32,
        from_key: i32, to_key: i32);
    fn native_input_manager_set_pointer_speed(manager: *mut c_void, speed: i32);
    fn native_input_manager_set_touchpad_pointer_speed(manager: *mut c_void, speed: i32);
    fn native_input_manager_set_touchpad_natural_scrolling_enabled(
        manager: *mut c_void, enabled: bool);
    fn native_input_manager_set_touchpad_tap_to_click_enabled(
        manager: *mut c_void, enabled: bool);
    fn native_input_manager_set_touchpad_right_click_zone_enabled(
        manager: *mut c_void, enabled: bool);
    fn native_input_manager_set_show_touches(manager: *mut c_void, enabled: bool);
    fn native_input_manager_reload_pointer_icons(manager: *mut c_void);
    fn native_input_manager_set_pointer_icon_type(manager: *mut c_void, icon: i32);
    fn native_input_manager_reload_device_aliases(manager: *mut c_void);
    fn native_input_manager_reload_keyboard_layouts(manager: *mut c_void);
    fn native_input_manager_set_in_touch_mode(manager: *mut c_void, in_touch_mode: bool,
        pid: i32, uid: i32, has_permission: bool, display_id: i32) -> bool;
    fn native_input_manager_set_input_dispatch_mode(manager: *mut c_void,
        enabled: bool, frozen: bool);
    fn native_input_manager_inject_event(manager: *mut c_void, event: *const c_void,
        target_uid: i32, mode: i32) -> i32;
    // The exact original hidden IMS operation authorized 2026-10-07. This is
    // neither Android API coverage nor permission for other private receivers.
    fn native_input_manager_set_focused_display(manager: *mut c_void, display_id: i32);
    fn native_input_manager_set_focused_application(manager: *mut c_void, display_id: i32,
        borrowed_application: *const c_void);
    fn native_input_manager_set_system_ui_lights_out(manager: *mut c_void, lights_out: bool);
    fn native_input_manager_notify_key_gesture_timeouts_changed(manager: *mut c_void);
    fn native_input_manager_set_motion_classifier_enabled(manager: *mut c_void, enabled: bool);
    fn native_input_manager_set_maximum_obscuring_opacity_for_touch(
        manager: *mut c_void, opacity: f32);
    fn native_input_manager_start(manager: *mut c_void) -> i32;
    fn native_input_manager_monitor(manager: *mut c_void);
    fn native_input_manager_get_switch_state(manager: *mut c_void, device_id: i32,
        source_mask: u32, sw: i32) -> i32;
    fn native_input_manager_get_key_code_state(manager: *mut c_void, device_id: i32,
        source_mask: u32, key_code: i32) -> i32;
    fn native_input_manager_get_scan_code_state(manager: *mut c_void, device_id: i32,
        source_mask: u32, scan_code: i32) -> i32;
    fn native_input_manager_can_dispatch_to_display(manager: *mut c_void, device_id: i32,
        display_id: i32) -> bool;
    fn native_input_manager_create_monitor(manager: *mut c_void, display_id: i32,
        name: *const u8, name_length: usize, calling_pid: i32, context: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, *mut c_void, *const u8, usize, i32));
    fn native_input_manager_create_input_channel(manager: *mut c_void,
        modified_utf8_name: *const c_char) -> NativeInputChannelCreateResult;
    fn native_input_manager_remove_input_channel(manager: *mut c_void,
        borrowed_connection_token: *mut c_void) -> i32;
    fn native_input_manager_pilfer_pointers(manager: *mut c_void,
        borrowed_connection_token: *mut c_void);
    fn native_input_manager_transfer_touch(manager: *mut c_void,
        borrowed_connection_token: *mut c_void, display_id: i32) -> bool;
    fn native_platform_string_encoded_length(input: *const u16, length: usize) -> usize;
    fn native_platform_string_encode(input: *const u16, length: usize,
        output: *mut c_char) -> usize;
    fn native_string_utf_length(input: *const c_char) -> usize;
    fn native_platform_string_decode(input: *const c_char, output: *mut u16) -> usize;
    fn free(allocation: *mut c_void);
    fn native_input_devices_snapshot_release(snapshot: *mut c_void);
    fn native_input_devices_snapshot_count(snapshot: *const c_void) -> usize;
    fn native_input_devices_snapshot_id_generation(snapshot: *const c_void, index: usize,
        id: *mut i32, generation: *mut i32) -> bool;
    fn native_input_devices_snapshot_write_parcel(snapshot: *const c_void, index: usize,
        borrowed_parcel: *mut c_void) -> i32;
}

/// The original one-process NativeInputManager. The C++ owner publishes the
/// inputflinger Binder during construction, before Input's later subowners.
/// It is constructed at the original normal SystemServer slot. Asynchronous
/// WMS/Reader/Dispatcher policy callbacks and `start` remain open work.
pub(in crate::native_input_configuration) struct NativeInputManagerOwner {
    _source: Arc<PolicySource>,
    _native: NonNull<c_void>,
}

// InputManager's Reader/Dispatcher policies invoke this process-lifetime C++ owner from
// their own AOSP threads. The pointer is not mutated by Rust and C++ owns its locking.
unsafe impl Send for NativeInputManagerOwner {}
unsafe impl Sync for NativeInputManagerOwner {}

impl NativeInputManagerOwner {
    pub(in crate::native_input_configuration) fn dump(&self, file: &std::fs::File) -> Result<(), binder::StatusCode> {
        use std::os::fd::AsRawFd;
        // The synchronous native dump borrows the existing Binder-owned fd.
        if unsafe { native_input_manager_dump(self._native.as_ptr(), file.as_raw_fd()) } {
            Ok(())
        } else {
            Err(binder::StatusCode::FAILED_TRANSACTION)
        }
    }

    pub(in crate::native_input_configuration) fn inject_input_event(&self, event: &dyn native_framework::native_input_event::InputEvent,
        target_uid: i32, mode: i32) -> Result<i32, CallbackFailure> {
        let inject = |native| unsafe {
            native_input_manager_inject_event(self._native.as_ptr(), native, target_uid, mode)
        };
        if let Some(key) = event.as_any().downcast_ref::<native_framework::native_key_event::KeyEvent>() {
            let native = key.to_native();
            return Ok(inject(native.as_ptr()));
        }
        if let Some(motion) = event.as_any().downcast_ref::<native_framework::native_motion_event::MotionEvent>() {
            return Ok(unsafe { motion.with_native_for_injection(inject) });
        }
        Err(native_throwable_sdk::runtime_exception_message(
            Some(&"Invalid input event type.".encode_utf16().collect::<Vec<_>>())))
    }

    /// JNI nativeStart calls the mature InputManager.start, which starts Dispatcher first,
    /// then Reader, and stops Dispatcher if Reader startup fails.
    pub(in crate::native_input_configuration) fn start(&self) -> Result<(), String> {
        let status = unsafe { native_input_manager_start(self._native.as_ptr()) };
        if status == 0 { Ok(()) }
        else { Err("Input manager could not be started.".to_owned()) }
    }

    /// JNI nativeMonitor checks Reader before Dispatcher, on Watchdog's monitor thread.
    pub(in crate::native_input_configuration) fn monitor(&self) {
        unsafe { native_input_manager_monitor(self._native.as_ptr()) };
    }

    /// Original JNI nativeGetSwitchState passes the signed device ID and source-mask bits
    /// unchanged to InputReader; unknown is reported as -1 by the mature owner.
    pub(in crate::native_input_configuration) fn get_switch_state(&self, device_id: i32, source_mask: u32, sw: i32) -> i32 {
        unsafe { native_input_manager_get_switch_state(self._native.as_ptr(), device_id,
            source_mask, sw) }
    }

    /// Original JNI nativeGetKeyCodeState reads the same mature InputReader without changing
    /// device ID, source-mask bits, key code, or its signed key-state return value.
    pub(in crate::native_input_configuration) fn get_key_code_state(&self, device_id: i32, source_mask: u32,
        key_code: i32) -> i32 {
        unsafe { native_input_manager_get_key_code_state(self._native.as_ptr(), device_id,
            source_mask, key_code) }
    }

    /// Original JNI nativeGetScanCodeState uses this same InputReader and preserves unknown -1.
    pub(in crate::native_input_configuration) fn get_scan_code_state(&self, device_id: i32, source_mask: u32,
        scan_code: i32) -> i32 {
        unsafe { native_input_manager_get_scan_code_state(self._native.as_ptr(), device_id,
            source_mask, scan_code) }
    }

    /// Original nativeCanDispatchToDisplay asks this InputReader for the current device route.
    pub(in crate::native_input_configuration) fn can_dispatch_to_display(&self, device_id: i32, display_id: i32) -> bool {
        unsafe { native_input_manager_can_dispatch_to_display(self._native.as_ptr(), device_id,
            display_id) }
    }
    pub(in crate::native_input_configuration) fn is_input_device_enabled(&self, device_id: i32) -> bool {
        unsafe { native_input_manager_is_device_enabled(self._native.as_ptr(), device_id) }
    }

    /// Original nativeCreateInputMonitor enters the mature Dispatcher and returns its unique
    /// client endpoint. Its server endpoint, PID, token, connection and Looper FD remain there.
    pub(in crate::native_input_configuration) fn create_input_monitor(&self, display_id: i32, name: &str, calling_pid: i32)
        -> Result<InputChannel, InputMonitorNativeError> {
        unsafe extern "C" fn complete(context: *mut c_void, channel: *mut c_void,
            error: *const u8, length: usize, status: i32) {
            let result = &mut *context.cast::<Option<Result<InputChannel, InputMonitorNativeError>>>();
            *result = Some(if !channel.is_null() {
                Ok(InputChannel::from_owned_native(channel)
                    .expect("non-null Dispatcher channel was not adopted"))
            } else {
                let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(error, length) };
                Err(InputMonitorNativeError {
                    message: String::from_utf8_lossy(bytes).into_owned(), status,
                })
            });
        }
        let mut result: Option<Result<InputChannel, InputMonitorNativeError>> = None;
        let output: *mut Option<Result<InputChannel, InputMonitorNativeError>> = &mut result;
        unsafe { native_input_manager_create_monitor(self._native.as_ptr(), display_id,
            name.as_ptr(), name.len(), calling_pid, output.cast(), complete) };
        result.expect("InputDispatcher returned without a monitor result")
    }

    /// Original nativeCreateInputChannel, using ScopedUtfChars/NewStringUTF in the
    /// existing shared String owner. No monitor, identity change or permission substitute.
    pub(in crate::native_input_configuration) fn create_input_channel(&self, name: &[u16])
        -> Result<InputChannel, CallbackFailure> {
        let mut encoded = vec![0u8; unsafe {
            native_platform_string_encoded_length(name.as_ptr(), name.len()) } + 1];
        unsafe { native_platform_string_encode(name.as_ptr(), name.len(), encoded.as_mut_ptr().cast()); }
        let output = unsafe { native_input_manager_create_input_channel(self._native.as_ptr(),
            encoded.as_ptr().cast()) };
        if !output.error_message.is_null() {
            let message = NativeErrorMessage(output.error_message);
            let mut units = vec![0u16; unsafe { native_string_utf_length(message.0) }];
            let used = unsafe { native_platform_string_decode(message.0, units.as_mut_ptr()) };
            units.truncate(used);
            return Err(native_throwable_sdk::runtime_exception_message(Some(&units)));
        }
        // The same NativeInputManager is process-lifetime, like its original JNI
        // global reference. The callback borrows this original shared channel and
        // is deliberately not transferred to dup/copyTo outputs.
        Ok(unsafe { InputChannel::from_owned_native_with_dispose(output.owned_channel,
            native_framework::native_framework_input_channel::InputChannelDisposeCallback {
                invoke: output.dispose, context: output.dispose_data,
            }) }.expect("Dispatcher's successful channel allocation was adopted"))
    }

    pub(in crate::native_input_configuration) fn remove_input_channel(&self, token: &binder::SpIBinder) -> i32 {
        unsafe { native_input_manager_remove_input_channel(self._native.as_ptr(),
            token.as_native().cast_mut().cast()) }
    }
    pub(in crate::native_input_configuration) fn pilfer_pointers(&self, token: Option<&binder::SpIBinder>) {
        unsafe { native_input_manager_pilfer_pointers(self._native.as_ptr(),
            token.map_or(std::ptr::null_mut(), |token| token.as_native().cast_mut().cast())) }
    }

    pub(in crate::native_input_configuration) fn transfer_touch(&self, token: &binder::SpIBinder,
        display_id: i32) -> bool {
        unsafe { native_input_manager_transfer_touch(self._native.as_ptr(),
            token.as_native().cast_mut().cast(), display_id) }
    }

    pub(in crate::native_input_configuration) fn set_interactive(&self, interactive: bool) {
        unsafe { native_input_manager_set_interactive(self._native.as_ptr(), interactive) };
    }

    pub(in crate::native_input_configuration) fn set_stylus_button_motion_events_enabled(&self, enabled: bool) {
        unsafe { native_input_manager_set_stylus_button_motion_events_enabled(
            self._native.as_ptr(), enabled) };
    }
    pub(in crate::native_input_configuration) fn set_stylus_pointer_icon_enabled(&self, enabled: bool) {
        unsafe { native_input_manager_set_stylus_pointer_icon_enabled(
            self._native.as_ptr(), enabled) };
    }
    pub(in crate::native_input_configuration) fn set_display_viewports(&self, viewports: &[DisplayViewport]) {
        let wires: Vec<_> = viewports.iter().map(|viewport| DisplayViewportWire {
            display_id: viewport.display_id,
            orientation: viewport.orientation,
            logical_frame: viewport.logical_frame,
            physical_frame: viewport.physical_frame,
            device_width: viewport.device_width,
            device_height: viewport.device_height,
            is_active: viewport.is_active,
            unique_id: viewport.unique_id.as_ptr(),
            unique_id_len: viewport.unique_id.len(),
            physical_port: viewport.physical_port.map_or(-1, i32::from),
            viewport_type: viewport.viewport_type,
        }).collect();
        unsafe {
            native_input_manager_set_display_viewports(
                self._native.as_ptr(), wires.as_ptr(), wires.len())
        };
    }
    pub(in crate::native_input_configuration) fn set_pointer_display_id(&self, display_id: i32) {
        unsafe { native_input_manager_set_pointer_display_id(self._native.as_ptr(), display_id) };
    }
    pub(in crate::native_input_configuration) fn get_lights(&self, device_id: i32) -> Vec<Light> {
        unsafe extern "C" fn complete(context: *mut c_void, lights: *const LightView,
            count: usize) {
            let values = unsafe { Light::copy_present_views(lights, count) };
            *context.cast::<Option<Vec<Light>>>() = Some(values);
        }
        let mut result = None;
        unsafe { native_input_manager_get_lights(self._native.as_ptr(), device_id,
            (&mut result as *mut Option<Vec<Light>>).cast(), complete) };
        result.expect("InputReader.getLights completed synchronously")
    }
    // The sole KeyboardBacklightController UEvent consumer uses this Reader endpoint only
    // after its original listener, initial-message, and observer registration sequence.
    pub(in crate::native_input_configuration) fn sysfs_node_changed(&self, path: &str) {
        unsafe { native_input_manager_sysfs_node_changed(self._native.as_ptr(),
            path.as_ptr(), path.len()) };
    }
    pub(in crate::native_input_configuration) fn set_light_color(&self, device_id: i32, light_id: i32, color: i32) {
        unsafe { native_input_manager_set_light_color(self._native.as_ptr(),
            device_id, light_id, color) };
    }
    pub(in crate::native_input_configuration) fn add_key_remapping(&self, device_id: i32, from_key: i32, to_key: i32) {
        unsafe { native_input_manager_add_key_remapping(self._native.as_ptr(),
            device_id, from_key, to_key) };
    }
    pub(in crate::native_input_configuration) fn set_pointer_speed(&self, speed: i32) {
        unsafe { native_input_manager_set_pointer_speed(self._native.as_ptr(), speed) };
    }
    pub(in crate::native_input_configuration) fn set_touchpad_pointer_speed(&self, speed: i32) {
        unsafe { native_input_manager_set_touchpad_pointer_speed(self._native.as_ptr(), speed) };
    }
    pub(in crate::native_input_configuration) fn set_touchpad_natural_scrolling_enabled(&self, enabled: bool) {
        unsafe { native_input_manager_set_touchpad_natural_scrolling_enabled(
            self._native.as_ptr(), enabled) };
    }
    pub(in crate::native_input_configuration) fn set_touchpad_tap_to_click_enabled(&self, enabled: bool) {
        unsafe { native_input_manager_set_touchpad_tap_to_click_enabled(
            self._native.as_ptr(), enabled) };
    }
    pub(in crate::native_input_configuration) fn set_touchpad_right_click_zone_enabled(&self, enabled: bool) {
        unsafe { native_input_manager_set_touchpad_right_click_zone_enabled(
            self._native.as_ptr(), enabled) };
    }
    pub(in crate::native_input_configuration) fn set_show_touches(&self, enabled: bool) {
        unsafe { native_input_manager_set_show_touches(self._native.as_ptr(), enabled) };
    }
    pub(in crate::native_input_configuration) fn reload_pointer_icons(&self) {
        unsafe { native_input_manager_reload_pointer_icons(self._native.as_ptr()) };
    }

    pub(in crate::native_input_configuration) fn set_pointer_icon_type(&self, icon: i32) {
        unsafe { native_input_manager_set_pointer_icon_type(self._native.as_ptr(), icon) };
    }
    pub(in crate::native_input_configuration) fn reload_device_aliases(&self) {
        unsafe { native_input_manager_reload_device_aliases(self._native.as_ptr()) };
    }
    pub(in crate::native_input_configuration) fn reload_keyboard_layouts(&self) {
        unsafe { native_input_manager_reload_keyboard_layouts(self._native.as_ptr()) };
    }
    pub(in crate::native_input_configuration) fn set_in_touch_mode(&self, in_touch_mode: bool, pid: i32, uid: i32,
        has_permission: bool, display_id: i32) -> bool {
        unsafe { native_input_manager_set_in_touch_mode(self._native.as_ptr(), in_touch_mode,
            pid, uid, has_permission, display_id) }
    }
    pub(in crate::native_input_configuration) fn set_input_dispatch_mode(&self, enabled: bool, frozen: bool) {
        unsafe { native_input_manager_set_input_dispatch_mode(self._native.as_ptr(),
            enabled, frozen) };
    }
    pub(in crate::native_input_configuration) fn set_focused_display(&self, display_id: i32) {
        // The constructed, process-lifetime NativeInputManager is the same owner used
        // by all IMS calls. The mature Dispatcher must consume the display ID unchanged.
        unsafe { native_input_manager_set_focused_display(self._native.as_ptr(), display_id) };
    }
    pub(in crate::native_input_configuration) fn set_focused_application(&self, display_id: i32,
        application: Option<&Arc<native_framework::native_input_application_handle::InputApplicationHandle>>) {
        let handle = application.map(|application| application.native_handle());
        // The same manager copies the original shared_ptr before this scoped
        // lease/root is released. The original null-class branch returns
        // without changing Dispatcher state or waking its Looper.
        unsafe { native_input_manager_set_focused_application(self._native.as_ptr(), display_id,
            handle.as_ref().map_or(std::ptr::null(),
                |handle| handle.as_native_handle())) };
    }
    pub(in crate::native_input_configuration) fn set_system_ui_lights_out(&self, lights_out: bool) {
        unsafe { native_input_manager_set_system_ui_lights_out(self._native.as_ptr(), lights_out) };
    }
    pub(in crate::native_input_configuration) fn notify_key_gesture_timeouts_changed(&self) {
        unsafe { native_input_manager_notify_key_gesture_timeouts_changed(self._native.as_ptr()) };
    }
    pub(in crate::native_input_configuration) fn set_motion_classifier_enabled(&self, enabled: bool) {
        unsafe { native_input_manager_set_motion_classifier_enabled(self._native.as_ptr(), enabled) };
    }
    pub(in crate::native_input_configuration) fn set_maximum_obscuring_opacity_for_touch(&self, opacity: f32) {
        unsafe { native_input_manager_set_maximum_obscuring_opacity_for_touch(
            self._native.as_ptr(), opacity) };
    }
    /// `associations` must be initialized before this call, matching
    /// InputManagerService's static port map before nativeInit. `queue` is the
    /// already running DisplayThread Looper's original shared MessageQueue.
    pub(in crate::native_input_configuration) fn construct(
        context: NativeApplicationContext,
        associations: Arc<InputAssociations>,
        queue: MessageQueue,
        long_press_timeout: Arc<LongPressTimeout>,
    ) -> Result<Self, String> {
        let source = Arc::new(PolicySource {
            context, associations, long_press_timeout, service: Mutex::new(None), pointer_context: Mutex::new(None),
        });
        // Mirrors JNI's process-lifetime global service reference. C++ may
        // synchronously call back while constructing its AOSP InputReader.
        let retained = Arc::into_raw(Arc::clone(&source)).cast::<c_void>();
        let native = unsafe {
            native_input_manager_create(
                queue.into_owned_native_handle(), retained,
                reader_configuration, dispatcher_configuration, touch_calibration,
                notify_configuration_changed,
                notify_devices_changed,
                notify_switch,
                notify_focus_changed,
                pointer_down_outside_focus,
                notify_channel_broken,
                notify_no_focused_window_anr,
                notify_window_unresponsive,
                notify_window_responsive,
                is_system_ready,
                keyboard_layout_overlay,
                intercept_motion_non_interactive,
                intercept_key_before_queueing,
                intercept_key_before_dispatch,
                dispatch_unhandled_key,
                &POINTER_CALLBACKS,
            )
        };
        let Some(native) = NonNull::new(native) else {
            unsafe { drop(Arc::from_raw(retained.cast::<PolicySource>())) };
            return Err("InputManager MessageQueue is not initialized".into());
        };
        Ok(Self { _source: source, _native: native })
    }

    /// Completes the original JNI global service reference after Rust has built the service.
    /// The policy source is already retained by C++ before InputReader's constructor callback.
    pub(in crate::native_input_configuration) fn retain_service(&self, service: Arc<InputManagerService>) -> Result<(), String> {
        let mut slot = self._source.service.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_some() { return Err("NativeInputManager service already retained".into()); }
        *slot = Some(service);
        Ok(())
    }

    /// A failed constructor-end LocalServices publication must release the same service that
    /// this policy source retained. The NativeInputManager has not started yet; normal boot
    /// never calls this and continues to hold the original strong callback reference.
    pub(in crate::native_input_configuration) fn release_service_after_failed_publication(
        &self, service: &Arc<InputManagerService>) -> bool {
        let retained = {
            let mut slot = self._source.service.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if slot.as_ref().map_or(false, |retained| Arc::ptr_eq(retained, service)) {
                slot.take()
            } else { None }
        };
        let released = retained.is_some();
        drop(retained); // Releasing an owner can reenter Input; never hold the slot mutex.
        released
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! VibratorController.NativeWrapper calls over the SAME original C++ manager/HAL owner.
//! This is not VibratorController's state/listener policy or a published vibrator Binder service.
use native_framework::native_vibrator_info::{Builder, FrequencyProfile};
use crate::native_vibrator_manager_wrapper::NativeWrapper as Manager;
use std::{ffi::c_void, ptr::NonNull, sync::Arc};

/// One original completion listener retained by the C++ wrapper; its owner callback remains weak.
#[repr(C)]
pub struct Listener {
    /// Non-null owned, thread-safe listener context.
    pub context: *mut c_void,
    /// Original direct callback after the C++ wrapper's shared GetOrAttach entry. Its owner
    /// preserves pending errors; attachment/detach belongs to that helper, not this callback.
    pub complete: unsafe extern "C" fn(*mut c_void, i32, i64),
    /// Releases the context in its allocating image, without unwinding.
    pub release: unsafe extern "C" fn(*mut c_void),
}
#[repr(C)]
struct InfoBuilder {
    context: *mut c_void,
    capabilities: unsafe extern "C" fn(*mut c_void, i64),
    supported_effects: unsafe extern "C" fn(*mut c_void, *const i32, usize),
    supported_braking: unsafe extern "C" fn(*mut c_void, *const i32, usize),
    pwle_primitive_duration_max: unsafe extern "C" fn(*mut c_void, i32),
    pwle_size_max: unsafe extern "C" fn(*mut c_void, i32),
    supported_primitive: unsafe extern "C" fn(*mut c_void, i32, i32),
    primitive_delay_max: unsafe extern "C" fn(*mut c_void, i32),
    composition_size_max: unsafe extern "C" fn(*mut c_void, i32),
    q_factor: unsafe extern "C" fn(*mut c_void, f32),
    frequency_profile: unsafe extern "C" fn(*mut c_void, f32, f32, f32, *const f32, usize),
}
extern "C" {
    fn native_vibrator_controller_create(id: i32, listener: Listener) -> *mut c_void;
    fn native_vibrator_controller_destroy(wrapper: *mut c_void);
    fn native_vibrator_controller_available(wrapper: *mut c_void) -> bool;
    fn native_vibrator_controller_info(wrapper: *mut c_void, builder: *const InfoBuilder) -> bool;
    fn native_vibrator_controller_off(wrapper: *mut c_void);
    fn native_vibrator_controller_external_control(wrapper: *mut c_void, enabled: bool);
    fn native_vibrator_controller_on(wrapper: *mut c_void, milliseconds: i64, vibration_id: i64) -> i64;
    fn native_vibrator_controller_perform(wrapper: *mut c_void, effect: i64, strength: i64,
        vibration_id: i64) -> i64;
    fn native_vibrator_controller_set_amplitude(wrapper: *mut c_void, amplitude: f32);
}
macro_rules! setter {
    ($name:ident, $type:ty, $method:ident) => {
        unsafe extern "C" fn $name(context: *mut c_void, value: $type) { (*context.cast::<Builder>()).$method(value); }
    };
}
setter!(capabilities, i64, set_capabilities);
setter!(pwle_primitive_duration_max, i32, set_pwle_primitive_duration_max);
setter!(pwle_size_max, i32, set_pwle_size_max);
setter!(primitive_delay_max, i32, set_primitive_delay_max);
setter!(composition_size_max, i32, set_composition_size_max);
setter!(q_factor, f32, set_q_factor);
unsafe fn slice<'a, T>(data: *const T, count: usize) -> &'a [T] {
    if count == 0 { &[] } else { std::slice::from_raw_parts(data, count) }
}
unsafe extern "C" fn effects(context: *mut c_void, data: *const i32, count: usize) {
    (*context.cast::<Builder>()).set_supported_effects(Some(slice(data, count)));
}
unsafe extern "C" fn braking(context: *mut c_void, data: *const i32, count: usize) {
    (*context.cast::<Builder>()).set_supported_braking(Some(slice(data, count)));
}
unsafe extern "C" fn primitive(context: *mut c_void, id: i32, duration: i32) {
    (*context.cast::<Builder>()).set_supported_primitive(id, duration);
}
unsafe extern "C" fn profile(context: *mut c_void, resonant: f32, minimum: f32, resolution: f32,
    amplitudes: *const f32, count: usize) {
    (*context.cast::<Builder>()).set_frequency_profile(Arc::new(FrequencyProfile::new(
        resonant, minimum, resolution, Some(slice(amplitudes, count)))));
}
/// One native wrapper/finalizer reference, not a second HalController or HAL info cache.
pub struct NativeWrapper(NonNull<c_void>);
// Original HalController serializes HAL access; the foreign listener is Send+Sync by contract.
unsafe impl Send for NativeWrapper {}
unsafe impl Sync for NativeWrapper {}
impl NativeWrapper {
    /// Original nativeInit followed by initHal. The service's manager precedes every controller.
    /// # Safety
    /// manager must be the original currently initialized manager. Transfers one valid Send+Sync
    /// listener; callbacks/image remain live until release and never unwind across C.
    pub unsafe fn new(_manager: &Manager, id: i32, listener: Listener) -> Self {
        Self(NonNull::new(native_vibrator_controller_create(id, listener)).expect("native controller allocation"))
    }
    /// Original getInfo mutates the supplied builder, even when one or more HAL reads fail.
    /// The returned flag is not readiness: unsupported fields retain Builder's original defaults.
    pub fn get_info(&self, builder: &mut Builder) -> bool {
        let sink = InfoBuilder { context: (builder as *mut Builder).cast(), capabilities,
            supported_effects: effects, supported_braking: braking, pwle_primitive_duration_max,
            pwle_size_max, supported_primitive: primitive, primitive_delay_max, composition_size_max,
            q_factor, frequency_profile: profile };
        unsafe { native_vibrator_controller_info(self.0.as_ptr(), &sink) }
    }
    /// Original native off, including the original retry/log policy and ignored HAL status.
    pub fn off(&self) { unsafe { native_vibrator_controller_off(self.0.as_ptr()); } }
    /// Original ping, including HalController retry and failure logging.
    pub fn is_available(&self) -> bool {
        unsafe { native_vibrator_controller_available(self.0.as_ptr()) }
    }
    /// Raw NativeWrapper call; the original controller (not this carrier) must check capability
    /// and update its field under mLock before issuing it.
    pub fn set_external_control(&self, enabled: bool) {
        unsafe { native_vibrator_controller_external_control(self.0.as_ptr(), enabled); }
    }
    /// Original native on: requested duration on success, zero unsupported, minus one failure.
    /// No narrowing/clamping and no Rust callback thread or extra retry is inserted here.
    pub fn on(&self, milliseconds: i64, vibration_id: i64) -> i64 {
        unsafe { native_vibrator_controller_on(self.0.as_ptr(), milliseconds, vibration_id) }
    }
    /// Original native perform, including the HAL-returned duration and original callback ID.
    pub fn perform(&self, effect: i64, strength: i64, vibration_id: i64) -> i64 {
        unsafe { native_vibrator_controller_perform(self.0.as_ptr(), effect, strength, vibration_id) }
    }
    /// NativeWrapper ignores the original HAL status. Controller owns the capability check.
    pub fn set_amplitude(&self, amplitude: f32) {
        unsafe { native_vibrator_controller_set_amplitude(self.0.as_ptr(), amplitude); }
    }
}
impl Drop for NativeWrapper {
    fn drop(&mut self) { unsafe { native_vibrator_controller_destroy(self.0.as_ptr()); } }
}

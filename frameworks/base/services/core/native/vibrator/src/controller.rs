// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original VibratorController construction, metadata retry, reset and state listeners.
//! Selected on/perform/amplitude calls retain the original state/listener policy. This is not a published
//! VibratorManagerService, and does not start a thread or claim hardware/service readiness.
#![allow(missing_docs)]
// Preserve the shared C-layout printing failures in this owner/module tree's error carriers;
// boxing them would add allocation and change the original owned error transport.
#![allow(clippy::result_large_err)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{ExceptionCode, Status, Strong};
use native_framework::native_binder_process::BinderCallingIdentity;
use native_monitor_client::Monitor;
use native_framework::native_remote_callback_list::RemoteCallbackList;
use native_throwable_print_abi::{BorrowedException, CallResult, LocalExceptionReadout};
use crate::native_vibrator_controller_wrapper::{Listener, NativeWrapper};
use native_framework::native_vibrator_info::{Builder, VibratorInfo};
use crate::native_vibrator_manager_wrapper::NativeWrapper as Manager;
pub use native_vibrator_state_listener_aidl::aidl::android::os::IVibratorStateListener::IVibratorStateListener;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU32, Ordering::SeqCst}};
pub(crate) mod settings_exception;
pub mod service_hardware;
pub mod service;
pub mod vibration_thread;
const TAG: &str = "VibratorController";
// android.hardware.vibrator.IVibrator.CAP_EXTERNAL_CONTROL.
const CAP_EXTERNAL_CONTROL: i64 = 1 << 3;
const CAP_AMPLITUDE_CONTROL: i64 = 1 << 2;
type StateListener = Strong<dyn IVibratorStateListener>;

/// Callback exceptions and exceptions thrown while printing them are separate failure paths.
pub enum Failure { Binder(Status), Output(OutputFailure) }
impl From<Status> for Failure { fn from(status: Status) -> Self { Self::Binder(status) } }
/// Owns a failed original Throwable print operation, including any original error payloads.
pub struct OutputFailure(Option<CallResult>);
impl OutputFailure {
    /// Transfers the unchanged failure to the caller's original exception boundary.
    pub fn into_result(mut self) -> CallResult { self.0.take().expect("owned print result") }
}
impl Drop for OutputFailure {
    fn drop(&mut self) {
        // A caller discarding an error must still release its producer-owned payloads.
        unsafe {
            match self.0.take() {
                Some(CallResult::Format(error)) => {
                    if !error.payload.is_null() { error.destroy.expect("format failure owner")(error.payload); }
                },
                Some(CallResult::Print(result)) => {
                    for error in [result.primary.output.failure, result.suppressed.output.failure] {
                        if !error.payload.is_null() { error.destroy.expect("print failure owner")(error.payload); }
                    }
                },
                _ => {},
            }
        }
    }
}
pub type Result<T> = std::result::Result<T, Failure>;

pub struct VibratorController {
    lock: Monitor,
    wrapper: NativeWrapper,
    listeners: Arc<RemoteCallbackList>,
    // Java volatile fields remain individually observable, not one aggregate locked snapshot.
    info: Mutex<Arc<VibratorInfo>>,
    info_loaded: AtomicBool,
    vibrating: AtomicBool,
    external: AtomicBool,
    amplitude_bits: AtomicU32,
}
impl VibratorController {
    /// # Safety
    /// Same manager/listener ownership and Android callback-thread contract as NativeWrapper.
    /// The real weak completion listener must be provided by VibratorManagerService.
    pub unsafe fn new(manager: &Manager, id: i32, listener: Listener) -> Self {
        let lock = Monitor::new();
        let listeners = RemoteCallbackList::new();
        let wrapper = NativeWrapper::new(manager, id, listener);
        let mut builder = Builder::new(id);
        let loaded = wrapper.get_info(&mut builder);
        let value = Self { lock, wrapper, listeners, info: Mutex::new(Arc::new(builder.build())),
            info_loaded: AtomicBool::new(loaded), vibrating: AtomicBool::new(false),
            external: AtomicBool::new(false), amplitude_bits: AtomicU32::new(0f32.to_bits()) };
        if !loaded { log_error(&format!(
            "Vibrator controller initialization failed to load some HAL info for vibrator {id}")); }
        value
    }
    pub fn vibrator_info(&self) -> Arc<VibratorInfo> { self.info.lock().expect("info reference").clone() }
    pub fn info_load_successful(&self) -> bool { self.info_loaded.load(SeqCst) }
    pub fn is_vibrating(&self) -> bool { self.vibrating.load(SeqCst) }
    pub fn is_under_external_control(&self) -> bool { self.external.load(SeqCst) }
    pub fn current_amplitude(&self) -> f32 { f32::from_bits(self.amplitude_bits.load(SeqCst)) }
    pub fn has_capability(&self, mask: i64) -> bool { self.vibrator_info().has_capability(mask) }
    pub fn is_available(&self) -> bool {
        let _lock = self.lock.enter();
        self.wrapper.is_available()
    }
    pub fn reload_info_if_needed(&self) {
        if self.info_load_successful() { return; }
        let _lock = self.lock.enter();
        if self.info_load_successful() { return; }
        let id = self.vibrator_info().id();
        let mut builder = Builder::new(id);
        let loaded = self.wrapper.get_info(&mut builder);
        // Preserve Java's volatile assignment order, including the new partial info on failure.
        self.info_loaded.store(loaded, SeqCst);
        let old = std::mem::replace(&mut *self.info.lock().expect("info reference"), Arc::new(builder.build()));
        drop(old);
        if !loaded { log_error(&format!("Failed retry of HAL getInfo for vibrator {id}")); }
    }
    pub fn set_external_control(&self, enabled: bool) {
        if !self.has_capability(CAP_EXTERNAL_CONTROL) { return; }
        let _lock = self.lock.enter();
        self.external.store(enabled, SeqCst);
        self.wrapper.set_external_control(enabled);
    }
    pub fn set_amplitude(&self, amplitude: f32) {
        let _lock = self.lock.enter();
        if self.has_capability(CAP_AMPLITUDE_CONTROL) {
            self.wrapper.set_amplitude(amplitude);
        }
        // Original state update is independent of capability and ignored HAL status. Preserve
        // the original reentrant callback window: re-read vibrating AFTER the native call.
        if self.is_vibrating() { self.amplitude_bits.store(amplitude.to_bits(), SeqCst); }
    }
    pub fn on(&self, milliseconds: i64, vibration_id: i64) -> Result<i64> {
        let _lock = self.lock.enter();
        let duration = self.wrapper.on(milliseconds, vibration_id);
        if duration > 0 {
            self.amplitude_bits.store((-1f32).to_bits(), SeqCst);
            self.notify_on_vibrating(true)?;
        }
        Ok(duration)
    }
    /// Immutable PrebakedSegment getter projection; effect validation/fallback belongs to
    /// Framework/steps, not Controller. No support/capability precheck is added to this overload.
    pub fn on_prebaked(&self, effect_id: i32, strength: i32, vibration_id: i64) -> Result<i64> {
        let _lock = self.lock.enter();
        let duration = self.wrapper.perform(i64::from(effect_id), i64::from(strength), vibration_id);
        if duration > 0 {
            self.amplitude_bits.store((-1f32).to_bits(), SeqCst);
            self.notify_on_vibrating(true)?;
        }
        Ok(duration)
    }
    pub fn off(&self) -> Result<()> {
        let _lock = self.lock.enter();
        self.wrapper.off();
        self.amplitude_bits.store(0f32.to_bits(), SeqCst);
        self.notify_on_vibrating(false)
    }
    pub fn reset(&self) -> Result<()> {
        // Separate original critical sections, not a newly atomic combined reset.
        self.set_external_control(false);
        self.off()
    }
    /// Typed interface belongs to this image. Cross-image local Stubs must be supplied through
    /// their original owner's C interface when that Framework consumer is admitted, not cast.
    pub fn register_state_listener(&self, listener: &StateListener) -> Result<bool> {
        let _identity = BinderCallingIdentity::clear();
        let _lock = self.lock.enter();
        // The cookie retains the original typed E of RemoteCallbackList, not a second map.
        if !self.listeners.register_with_cookie(listener.as_binder(), Some(Arc::new(listener.clone())))? {
            return Ok(false);
        }
        notify_state_listener(listener, self.is_vibrating())?;
        Ok(true)
    }
    pub fn unregister_state_listener(&self, listener: &StateListener) -> Result<bool> {
        let _identity = BinderCallingIdentity::clear();
        Ok(self.listeners.unregister(&listener.as_binder())?)
    }
    // Caller holds the original mLock throughout broadcast, but no Rust data guard crosses calls.
    fn notify_on_vibrating(&self, value: bool) -> Result<()> {
        if self.is_vibrating() == value { return Ok(()); }
        self.vibrating.store(value, SeqCst);
        let snapshot = self.listeners.begin_broadcast().map_err(|message|
            settings_exception::exception("java.lang.IllegalStateException", ExceptionCode::ILLEGAL_STATE, &message))?;
        for index in 0..snapshot.callbacks().len() {
            let listener = snapshot.cookie(index).and_then(|cookie| cookie.downcast_ref::<StateListener>())
                .expect("original registered IVibratorStateListener");
            notify_state_listener(listener, value)?;
        }
        // RAII also implements original broadcast's finally on an uncaught callback error.
        Ok(())
    }
}
fn log_error(text: &str) {
    // Original Slog.e(String,String), not its Throwable/printlns overload.
    native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, TAG, text);
}
fn notify_state_listener(listener: &StateListener, value: bool) -> Result<()> {
    let binder = listener.as_binder();
    let result = if binder.is_remote() {
        // Original unversioned oneway Proxy ignores transact=false and has no reply. Use the
        // existing Framework BinderProxy exception boundary, not NDK error reinterpretation.
        native_framework::native_binder_death::proxy::transact(&binder, 1, 1, false, |mut parcel| parcel.write(&value)).map(|_| ())
    } else { listener.onVibrating(value) };
    let Err(error) = result else { return Ok(()); };
    let readout = error.local_exception().and_then(|original| unsafe {
        original.readout().cast::<LocalExceptionReadout>().as_ref().map(|operations|
            BorrowedException { context: original.object(), operations: *operations })
    });
    let caught = readout.as_ref().map_or(false, |view| view.operations.runtime_exception)
        || native_framework::native_binder_death::is_remote_aidl_exception_status(&error);
    if !caught { return Err(error.into()); }
    // Unknown readout is a still-incomplete producer, not an empty Throwable or log success.
    let Some(readout) = readout else { return Err(error.into()); };
    unsafe { native_framework::native_log_output::write_exception_utf16(native_framework::native_log_output::SYSTEM, 6,
        &TAG.to_utf16_vec(),
        &"Vibrator state listener failed to call".to_utf16_vec(), readout) }
        .map(|_| ()).map_err(|error| Failure::Output(OutputFailure(Some(error))))
}

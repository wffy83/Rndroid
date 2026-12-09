// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsService.initPowerManagement and its original plain WakeupReasonThread.
#[cfg(native_services_image)]
use crate::native_power as power_manager_internal;
#[cfg(not(native_services_image))]
use crate::native_power_manager_internal_client as power_manager_internal;
#[cfg(native_services_image)]
use native_framework::native_count_down_latch::CountDownLatch;
#[cfg(not(native_services_image))]
use native_count_down_latch_client::CountDownLatch;

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{lock, alarm_failure_into_callback, Inner, NativeBatteryStatsDeviceIdleOwner};
use super::battery_state::ServiceEvent;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions};
use power_manager_internal::{
    LowPowerModeListener, LowPowerState, PowerManagerInternal,
};
use native_core_oj::native_thread_client::{RustRun, Thread, UncaughtFailure};
use std::{ffi::{c_char, c_void, CStr, CString}, sync::Arc};

const SERVICE_TYPE_BATTERY_STATS: i32 = 9;
const MAX_REASON_SIZE: usize = 512;
const THREAD_PRIORITY_FOREGROUND: i32 = -2;
extern "C" {
    fn native_battery_stats_wait_wakeup(output: *mut u8, capacity: usize,
        init_error: *mut c_char, error_capacity: usize) -> i32;
    fn native_battery_power_save_mode_state_changed(enabled: bool);
    fn native_battery_kernel_wakeup_reported(reason: *const u8, length: usize,
        duration_us: i64, elapsed_ms: i64);
}

pub(in crate::native_battery_stats_device_idle) fn write_power_save_state(enabled: bool) {
    unsafe { native_battery_power_save_mode_state_changed(enabled); }
}
pub(in crate::native_battery_stats_device_idle) fn write_kernel_wakeup_reported(reason: &[u16], duration_us: i64, elapsed_ms: i64) {
    let reason = String::from_utf16_lossy(reason);
    unsafe { native_battery_kernel_wakeup_reported(reason.as_ptr(), reason.len(), duration_us, elapsed_ms); }
}

fn post(owner: &Arc<Inner>, event: ServiceEvent) -> Result<(), CallbackFailure> {
    let handler = lock(&owner.service_events).as_ref().cloned()
        .expect("BatteryStatsService original Handler constructed");
    match handler.send(event, MessageOptions::default()) {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(HandlerError::CallbackFailed(original)) => Err(original),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}
struct PowerListener(Arc<Inner>);
impl LowPowerModeListener for PowerListener {
    fn on_low_power_mode_changed(&self, state: LowPowerState) -> Result<(), CallbackFailure> {
        let _service = self.0.service_lock.lock();
        let elapsed_ms = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
        let uptime_ms = native_framework::native_handler_runtime::uptime_millis() as i64;
        post(&self.0, ServiceEvent::PowerSaveMode { owner: self.0.clone(),
            enabled: state.battery_saver_enabled, elapsed_ms, uptime_ms })
    }
}
impl NativeBatteryStatsDeviceIdleOwner {
    /// Original order: observer registration, initial mStats note, plain Thread.start.
    pub fn init_power_management(&self) -> Result<(), CallbackFailure> {
        let power = PowerManagerInternal::get()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        power.register_low_power_mode_observer(SERVICE_TYPE_BATTERY_STATS,
            Arc::new(PowerListener(self.inner.clone())))?;
        {
            let mut stats = lock(&self.inner.state);
            let enabled = power.get_low_power_state(SERVICE_TYPE_BATTERY_STATS)?.battery_saver_enabled;
            let elapsed_ms = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
            let uptime_ms = native_framework::native_handler_runtime::uptime_millis() as i64;
            stats.note_power_save_mode_locked_init(enabled, elapsed_ms, uptime_ms)
                .map_err(alarm_failure_into_callback)?;
        }
        let name: Vec<_> = "BatteryStats_wakeupReason".to_utf16_vec();
        // Called on the attached original SystemServer bootstrap Thread. The shared Thread
        // constructor copies name synchronously and owns this resident SS RustRun/Inner Arc;
        // neither callback code nor its owner state can retire while the Thread retains it.
        let construction = unsafe { native_core_oj::native_thread::create_named_rust(&name, 0,
            Arc::new(WakeupReasonThread(self.inner.clone()))) };
        let thread = unsafe { Thread::from_construction(construction) }.map_err(|error| {
            match error.uncaught() {
                Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                None => CallbackFailure::new(OriginalConstruction(error)),
            }
        })?;
        let started = unsafe { thread.start() };
        if started.code == 0 { Ok(()) }
        else if let Some(original) = native_core_oj::native_thread_client::start_failure_uncaught(&started) {
            Err(unsafe { CallbackFailure::from_uncaught(original) })
        } else {
            Err(CallbackFailure::new(OriginalStart(started)))
        }
    }
}

// Only the unpaired Native completion takes these opaque carriers; never fabricate
// a Throwable/class from its numeric code. Known producers above keep their same readout.
#[derive(Debug)]
struct OriginalConstruction(native_core_oj::native_thread_client::ConstructionError);
unsafe impl Send for OriginalConstruction {}
unsafe impl Sync for OriginalConstruction {}
impl std::fmt::Display for OriginalConstruction {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Original Thread construction failure: {}", self.0.code())
    }
}
impl std::error::Error for OriginalConstruction {}
#[derive(Debug)]
struct OriginalStart(native_core_oj::native_thread_client::StartResult);
unsafe impl Send for OriginalStart {}
unsafe impl Sync for OriginalStart {}
impl std::fmt::Display for OriginalStart {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Original Thread start failure: {}", self.0.code)
    }
}
impl std::error::Error for OriginalStart {}

fn await_completion(owner: &Arc<Inner>) -> Result<(), CallbackFailure> {
    let latch = Arc::new(CountDownLatch::new(1)
        .map_err(|original| unsafe { CallbackFailure::from_uncaught(original) })?);
    post(owner, ServiceEvent::Completion(latch.clone()))?;
    // Original catches only InterruptedException, with no restoration of the flag.
    drop(latch.await_interruptibly());
    Ok(())
}
fn decoder_failure(error: native_core_oj::native_charset_encoder::Error) -> CallbackFailure {
    let readout = error.readout();
    let original = error.into_original();
    unsafe { CallbackFailure::from_uncaught(UncaughtFailure {
        error: native_core_oj::native_thread_client::Failure { payload: original.payload,
            destroy: original.destroy, describe: original.describe },
        thread_death: readout.operations.thread_death, print_stack: None, readout,
    }) }
}
pub(in crate::native_battery_stats_device_idle) fn log_exception(tag: &str, message: &[u16], failure: &CallbackFailure)
    -> Result<(), CallbackFailure> {
    let readout = native_framework::native_throwable_sdk::borrowed_readout(failure)
        .expect("original caught Throwable has its producer readout");
    unsafe { native_framework::native_log_output::write_exception_utf16(
        native_framework::native_log_output::SYSTEM, 6,
        &tag.to_utf16_vec(), message, readout) }.map(|_| ())
        .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)
}
pub(in crate::native_battery_stats_device_idle) fn trace(track: &CStr, message: &str) {
    if unsafe { super::atrace_get_enabled_tags() } & super::TRACE_TAG_POWER != 0 {
        // liblog/Trace use the original C-string prefix for embedded NUL too.
        let text = message.split('\0').next().unwrap_or("");
        let text = CString::new(text).expect("NUL-free trace prefix");
        unsafe { super::atrace_instant_for_track_body(track.as_ptr(), text.as_ptr()); }
    }
}
struct WakeupReasonThread(Arc<Inner>);
impl RustRun for WakeupReasonThread {
    unsafe fn run(&self, _: *const c_void) -> UncaughtFailure {
        let result = self.run_original();
        match result {
            Ok(()) => UncaughtFailure::success(),
            Err(original) => original.into_future_completion().clone_failure(),
        }
    }
}
impl WakeupReasonThread {
    fn run_original(&self) -> Result<(), CallbackFailure> {
        native_framework::native_process_priority::set_current_thread_priority(
            THREAD_PRIORITY_FOREGROUND).map_err(|error| unsafe {
                CallbackFailure::from_uncaught(error.into_uncaught()) })?;
        // These original initializers precede the catch(RuntimeException) interval.
        let mut decoder = unsafe {
            native_core_oj::native_charset_decoder::Decoder::new_replace_with(
                b"UTF-8\0".as_ptr().cast(), &[u16::from(b'?')])
        }.map_err(decoder_failure)?;
        let mut bytes = [0_u8; MAX_REASON_SIZE];
        let mut units = [0_u16; MAX_REASON_SIZE];
        let result = (|| {
            loop {
                decoder.reset();
                let mut init_error = [0 as c_char; 80];
                let size = unsafe { native_battery_stats_wait_wakeup(bytes.as_mut_ptr(), bytes.len(),
                    init_error.as_mut_ptr(), init_error.len()) };
                if size < 0 {
                    if init_error[0] != 0 {
                        let text = unsafe { CStr::from_ptr(init_error.as_ptr()) }.to_string_lossy();
                        return Err(native_framework::native_throwable_sdk::illegal_state_message(
                            Some(&text.to_utf16_vec())));
                    }
                    return Ok(());
                }
                let reason = if size == 0 { "unknown".to_utf16_vec() } else {
                    let result = unsafe { decoder.decode(bytes.as_ptr(), size, 0,
                        units.as_mut_ptr(), units.len() as i32, 0, true) };
                    // REPLACE/REPLACE cannot return malformed/unmappable. Any native
                    // codec exception is converted by the same original decoder owner.
                    decoder.check_result(&result,true).map_err(decoder_failure)?;
                    units[..result.output as usize].to_vec()
                };
                let elapsed = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
                let uptime = native_framework::native_handler_runtime::uptime_millis() as i64;
                trace(CStr::from_bytes_with_nul(b"wakeup_reason\0").unwrap(),
                    &format!("{elapsed} {}", String::from_utf16_lossy(&reason)));
                await_completion(&self.0)?;
                self.0.cpu_wakeup_stats.get().expect("original CpuWakeupStats constructed")
                    .note_wakeup_time_and_reason(elapsed, uptime, &reason)?;
                lock(&self.0.state).note_wakeup_reason_locked(reason, elapsed, uptime)
                    .map_err(alarm_failure_into_callback)?;
            }
        })();
        match result {
            Err(original) if native_framework::native_throwable_sdk::borrowed_readout(&original)
                .map_or(false, |readout| readout.operations.runtime_exception) =>
                log_exception("BatteryStatsService",
                    &"Failure reading wakeup reasons".to_utf16_vec(), &original),
            other => other,
        }
    }
}

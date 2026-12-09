// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/vibrator/VibrationThread.java
// Copyright (C) 2020 The Android Open Source Project

//! VibrationThread's request slot and execution body, in the original vibrator service owner.
//! The original Thread constructor/start uses the shared runtime and this same execution body.
//! Service composition/concrete conductors remain pending; incomplete exception producers stay
//! explicitly unreadable at uncaught reporting, not replacement Throwables or successful exits.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::vibrator_controller::{Failure as ControllerFailure, OutputFailure};
use crate::native_vibration::{EndInfo, Status, hal_vibration::HalVibration};
use native_framework::native_binder_death::BinderDeathRecipient;
use native_monitor_client::{Monitor, WaitError};
use native_framework::native_power_manager_client::PowerWakeLock;
use native_throwable_print_abi::{BorrowedException, LocalExceptionReadout, CallResult, FormatCode,
    PrintStreamOrWriter};
use native_thread_client::{Thread, Run, ConstructionError, StartResult, UncaughtFailure};
use native_framework::native_trace_client::{trace_begin, trace_end, TAG_VIBRATOR};
use std::{ffi::c_void, sync::{Arc, Mutex}};

const TAG: &str = "VibrationThread";

/// Method projection of the original same-owner concrete VibrationStepConductor, not an
/// executor or a substitute implementation. No defaults: the actual conductor must supply
/// its own HalVibration fields, playback and original (reused) DeathRecipient identity.
/// No concrete implementation or service composition is supplied by this module yet.
pub trait VibrationStepConductor: Send + Sync {
    // HalVibration embeds this original Vibration base; do not synthesize a worker ID,
    // attribution record or token separate from the request's original object.
    fn vibration(&self) -> &HalVibration;
    fn death_recipient(&self) -> &BinderDeathRecipient;
    fn is_finished(&self) -> bool;
    fn prepare_to_start(&self) -> Result<()>;
    fn wait_until_next_step_is_due(&self) -> Result<bool>;
    fn run_next_step(&self) -> Result<()>;
    fn calculate_vibration_end_info(&self) -> Result<Option<EndInfo>>;
    fn notify_synced_vibration_complete(&self) -> Result<()>;
    fn notify_vibrator_complete(&self, vibrator_id: i32) -> Result<()>;
    fn notify_cancelled(&self, end_info: EndInfo, immediate: bool) -> Result<()>;
}

/// Original VibrationThread.VibratorManagerHooks interface. These callbacks remain in the
/// real VibratorManagerService; no battery/statistics/HAL authority moves into this worker.
pub trait VibratorManagerHooks: Send + Sync {
    fn prepare_synced_vibration(&self, required_capabilities: i64, ids: &[i32]) -> Result<bool>;
    fn trigger_synced_vibration(&self, vibration_id: i64) -> Result<bool>;
    fn cancel_synced_vibration(&self) -> Result<()>;
    fn note_vibrator_on(&self, uid: i32, duration: i64) -> Result<()>;
    fn note_vibrator_off(&self, uid: i32) -> Result<()>;
    fn on_vibration_completed(&self, vibration_id: i64, end_info: EndInfo) -> Result<()>;
    fn on_vibration_thread_released(&self, vibration_id: i64) -> Result<()>;
}

/// Failures retain the actual producer payloads through the shared Thread uncaught boundary.
pub enum Failure {
    Controller(ControllerFailure),
    Priority(native_framework::native_process_priority::PriorityError),
    Wait(WaitError),
    Service(Box<dyn std::error::Error + Send + Sync>),
}
pub type Result<T> = std::result::Result<T, Failure>;
impl From<binder::Status> for Failure {
    fn from(error: binder::Status) -> Self { Self::Controller(error.into()) }
}
impl From<ControllerFailure> for Failure {
    fn from(error: ControllerFailure) -> Self { Self::Controller(error) }
}
impl From<Box<dyn std::error::Error + Send + Sync>> for Failure {
    fn from(error: Box<dyn std::error::Error + Send + Sync>) -> Self {
        match error.downcast::<binder::Status>() {
            Ok(error) => (*error).into(),
            Err(error) => Self::Service(error),
        }
    }
}

/// Original Thread subclass: no pool, extra callback thread, renamed thread or private TLS.
pub struct VibrationThread<C: VibrationStepConductor + ?Sized + 'static> {
    thread: Thread,
    body: Arc<VibrationThreadBody<C>>,
}
// Native field initialization carrier only, not an Android ready flag or startup handshake.
// Thread's super-constructor must run BEFORE the subclass's Monitor/fields are initialized.
struct Entry<C: VibrationStepConductor + ?Sized>(Mutex<Option<Arc<VibrationThreadBody<C>>>>);
impl<C: VibrationStepConductor + ?Sized + 'static> VibrationThread<C> {
    /// # Safety
    /// Same admitted parent/group/provider-context preconditions as Thread::create_unnamed.
    /// The real Service supplies its wake lock/hooks; their code stays loaded for this lifetime.
    pub unsafe fn new(wake_lock: Arc<PowerWakeLock>, hooks: Arc<dyn VibratorManagerHooks>)
        -> std::result::Result<Self, ConstructionError> {
        unsafe extern "C" fn invoke<C: VibrationStepConductor + ?Sized>(context: *mut c_void,
            _thread: *const c_void) -> UncaughtFailure {
            let body = (*context.cast::<Entry<C>>()).0.lock().expect("subclass fields")
                .as_ref().expect("constructed subclass fields").clone();
            match body.run() { Ok(()) => UncaughtFailure::success(), Err(error) => error.into_uncaught() }
        }
        unsafe extern "C" fn release<C: VibrationStepConductor + ?Sized>(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<Entry<C>>()));
        }
        let entry = Box::into_raw(Box::new(Entry::<C>(Mutex::new(None))));
        let thread = match Thread::create_unnamed(Some(Run { context: entry.cast(),
            invoke: invoke::<C>, release: release::<C> })) {
            Ok(thread) => thread,
            Err(error) => { drop(Box::from_raw(entry)); return Err(error); },
        };
        let body = Arc::new(VibrationThreadBody::new(wake_lock, hooks));
        // No reference to Thread is exposed until its subclass fields are initialized.
        *(*entry).0.lock().expect("subclass fields") = Some(body.clone());
        Ok(Self { thread, body })
    }
    /// # Safety
    /// Original process uncaught handlers are installed before service threads are started.
    /// The shared runtime owns attachment, run, uncaught dispatch and group/peer termination.
    pub unsafe fn start(&self) -> std::result::Result<(), StartResult> {
        let result = self.thread.start();
        if result.code == 0 { Ok(()) } else { Err(result) }
    }
    pub fn is_current_thread(&self) -> bool { Thread::current().as_ptr() == self.thread.as_ptr() }
    pub fn run_vibration_on_vibration_thread(&self, conductor: Arc<C>) -> bool {
        self.body.run_vibration_on_vibration_thread(conductor)
    }
    pub fn wait_for_thread_idle(&self, max_wait_millis: i64) -> Result<bool> {
        self.body.wait_for_thread_idle(max_wait_millis)
    }
    pub fn is_running_vibration_id(&self, id: i64) -> bool { self.body.is_running_vibration_id(id) }
}

struct VibrationThreadBody<C: VibrationStepConductor + ?Sized> {
    lock: Monitor,
    wake_lock: Arc<PowerWakeLock>,
    hooks: Arc<dyn VibratorManagerHooks>,
    // Monitor is the Android lock; this Mutex only bounds Rust reference access. It is never
    // held across a wait, callback, HAL/Binder call or final release of an external reference.
    requested: Mutex<Option<Arc<C>>>,
    // Retain mExecutingConductor even if run escapes AFTER requested was cleared (for
    // example, a throwing release hook). A stack-local alone would release it too early.
    executing: Mutex<Option<Arc<C>>>,
}

impl<C: VibrationStepConductor + ?Sized> VibrationThreadBody<C> {
    /// Only the fields following the original Thread() super-constructor. Does not construct
    /// or start Thread; VibrationThread::new calls this after the original super-constructor.
    pub fn new(wake_lock: Arc<PowerWakeLock>, hooks: Arc<dyn VibratorManagerHooks>) -> Self {
        Self { lock: Monitor::new(), wake_lock, hooks, requested: Mutex::new(None),
            executing: Mutex::new(None) }
    }

    pub fn run_vibration_on_vibration_thread(&self, conductor: Arc<C>) -> bool {
        let guard = self.lock.enter();
        if self.requested.lock().expect("requested conductor").is_some() {
            wtf("Attempt to start vibration when one already running", None);
            return false;
        }
        *self.requested.lock().expect("requested conductor") = Some(conductor);
        guard.notify_all();
        true
    }

    /// Called exclusively by the original Thread.run body after shared Thread.start/attach.
    ///
    /// # Safety
    /// There must be exactly one executing body, with the original Android Thread identity.
    /// Escaping failures must go through that Thread's original uncaught exception boundary.
    pub unsafe fn run(&self) -> Result<()> {
        native_framework::native_process_priority::set_current_thread_priority(-8).map_err(Failure::Priority)?;
        loop {
            let conductor = self.wait_for_vibration_request()?;
            let previous = self.executing.lock().expect("executing conductor").replace(conductor.clone());
            drop(previous);
            let mut called_complete = false;
            self.run_with_wake_lock(&conductor, &mut called_complete)?;
            if !conductor.is_finished() {
                wtf("VibrationThread terminated with unfinished vibration", None);
            }
            {
                let _guard = self.lock.enter();
                let previous = self.requested.lock().expect("requested conductor").take();
                drop(previous);
            }
            // Not a finally: an escaping error kills the original thread, and must not notify
            // false readiness. This callback may synchronously submit a new conductor.
            self.hooks.on_vibration_thread_released(conductor.vibration().base().id())?;
            {
                let guard = self.lock.enter();
                guard.notify_all();
            }
            // Original mExecutingConductor=null occurs only after the release/notify pair.
            let previous = self.executing.lock().expect("executing conductor").take();
            drop(previous);
            drop(conductor);
        }
    }

    pub fn wait_for_thread_idle(&self, max_wait_millis: i64) -> Result<bool> {
        let mut now = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
        let deadline = now.wrapping_add(max_wait_millis);
        let guard = self.lock.enter();
        loop {
            if self.requested.lock().expect("requested conductor").is_none() { return Ok(true); }
            if now >= deadline { return Ok(false); }
            match guard.wait(deadline.wrapping_sub(now), 0) {
                Ok(()) => {},
                Err(WaitError::Interrupted) => warning("VibrationThread interrupted waiting to stop, continuing"),
                Err(error) => return Err(Failure::Wait(error)),
            }
            now = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
        }
    }

    fn wait_for_vibration_request(&self) -> Result<Arc<C>> {
        loop {
            let guard = self.lock.enter();
            let requested = self.requested.lock().expect("requested conductor").clone();
            if let Some(conductor) = requested { return Ok(conductor); }
            match guard.wait(0, 0) {
                Ok(()) => {},
                Err(WaitError::Interrupted) => warning("VibrationThread interrupted waiting to start, continuing"),
                Err(error) => return Err(Failure::Wait(error)),
            }
        }
    }

    pub fn is_running_vibration_id(&self, id: i64) -> bool {
        let _guard = self.lock.enter();
        let requested = self.requested.lock().expect("requested conductor").clone();
        requested.as_ref().map_or(false, |conductor| conductor.vibration().base().id() == id)
    }

    fn run_with_wake_lock(&self, conductor: &C, called_complete: &mut bool) -> Result<()> {
        self.wake_lock.set_work_source_uid(Some(conductor.vibration().base().caller_info().uid()))?;
        self.wake_lock.acquire()?; // Both operations precede the original outer try.
        let played = self.run_with_death_link(conductor, called_complete);
        let completed = self.complete_if_needed(conductor, called_complete,
            EndInfo::new(Status::FinishedUnexpected));
        // Java finally replaces a pending exception; it does not add it as suppressed.
        let result = completed.and(played);
        self.wake_lock.release()?; // If release throws, setWorkSource(null) is NOT executed.
        self.wake_lock.set_work_source_uid(None)?;
        result
    }

    fn run_with_death_link(&self, conductor: &C, called_complete: &mut bool) -> Result<()> {
        let token = conductor.vibration().base().caller_token();
        let recipient = conductor.death_recipient();
        if let Err(error) = recipient.link(token) {
            let caught = error.is_remote_failure();
            let original = error.original_link_exception_status();
            if !caught { return Err(original.into()); }
            log_link_error(original)?;
            self.complete_if_needed(conductor, called_complete, EndInfo::new(Status::IgnoredErrorToken))?;
            return Ok(());
        }
        let played = self.play_vibration(conductor, called_complete);
        // link succeeded: unlink runs even when prepare, a step or completion throws. A false
        // unlink result is ignored in AOSP; only NoSuchElementException is caught/reported.
        if let Err(error) = recipient.unlink(token) {
            log_unlink_error(error.unlink_exception_status())?;
        }
        played
    }

    fn complete_if_needed(&self, conductor: &C, called_complete: &mut bool, end: EndInfo) -> Result<()> {
        if !*called_complete {
            *called_complete = true; // Before external callback, including a throwing callback.
            self.hooks.on_vibration_completed(conductor.vibration().base().id(), end)?;
        }
        Ok(())
    }

    fn play_vibration(&self, conductor: &C, called_complete: &mut bool) -> Result<()> {
        trace_begin(TAG_VIBRATOR, Some("playVibration"));
        let result = (|| {
            conductor.prepare_to_start()?;
            while !conductor.is_finished() {
                if conductor.wait_until_next_step_is_due()? { conductor.run_next_step()?; }
                if !*called_complete {
                    if let Some(end) = conductor.calculate_vibration_end_info()? {
                        self.complete_if_needed(conductor, called_complete, end)?;
                    }
                }
            }
            Ok(())
        })();
        trace_end(TAG_VIBRATOR);
        result
    }
}

impl Failure {
    pub(in crate::vibrator_controller) fn into_uncaught(self) -> UncaughtFailure {
        let remaining = match self {
            Self::Priority(error) => return error.into_uncaught(),
            Self::Controller(ControllerFailure::Binder(error)) =>
                match native_framework::native_binder_death::proxy::into_uncaught_exception(error) {
                    Ok(original) => return original,
                    Err(error) => Self::Controller(ControllerFailure::Binder(error)),
                },
            other => other,
        };
        // Some legacy Binder/monitor/printing producers still lack complete Throwable
        // operations. Retain their ACTUAL failure until Thread's original catch boundary.
        // This is an explicitly incomplete readout, not a new exception/stack or success.
        // Do not clear requested/executing, emit a fake release callback, or retry the body.
        unsafe extern "C" fn release(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<Failure>()));
        }
        unsafe extern "C" fn incomplete_print(_context: *const c_void,
            _target: *const PrintStreamOrWriter) -> CallResult {
            CallResult::FormatCode(FormatCode::UnsupportedReadout)
        }
        unsafe extern "C" fn describe(context: *const c_void, output: *mut c_void,
            emit: native_throwable_text_abi::Text) {
            if let Failure::Controller(ControllerFailure::Binder(error)) = &*context.cast::<Failure>() {
                let view = readout(error).expect("retained original readout");
                view.operations.describe.expect("original describe")(view.context, output, emit);
            }
        }
        let payload = Box::into_raw(Box::new(remaining));
        let original = match unsafe { &*payload } {
            Self::Controller(ControllerFailure::Binder(error)) => readout(error),
            _ => None,
        }.unwrap_or(BorrowedException::UNAVAILABLE);
        UncaughtFailure { error: native_thread_client::Failure { payload: payload.cast(),
            destroy: Some(release), describe: original.operations.describe.map(|_| describe as _) },
            thread_death: original.operations.thread_death, print_stack: Some(incomplete_print),
            readout: original }
    }
}

fn warning(message: &str) {
    native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, TAG, message);
}
fn wtf(message: &str, cause: Option<&str>) {
    native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, TAG, message, cause);
}
fn readout(error: &binder::Status) -> Option<BorrowedException> {
    error.local_exception().and_then(|original| unsafe {
        original.readout().cast::<LocalExceptionReadout>().as_ref().map(|operations|
            BorrowedException { context: original.object(), operations: *operations })
    })
}
fn output_failure(error: native_throwable_print_abi::CallResult) -> Failure {
    Failure::Controller(ControllerFailure::Output(OutputFailure(Some(error))))
}
fn log_link_error(error: binder::Status) -> Result<()> {
    // An incomplete producer cannot masquerade as an empty stack or successfully handled error.
    let Some(view) = readout(&error) else { return Err(error.into()); };
    unsafe { native_framework::native_log_output::write_exception_utf16(native_framework::native_log_output::SYSTEM, 6,
        &TAG.to_utf16_vec(),
        &"Error linking vibration to token death".to_utf16_vec(), view) }
        .map(|_| ()).map_err(output_failure)
}
fn log_unlink_error(error: binder::Status) -> Result<()> {
    let Some(view) = readout(&error) else { return Err(error.into()); };
    let stack = unsafe { native_framework::native_log_stack_trace::get_stack_trace_string(Some(view)) }
        .map_err(output_failure)?;
    // The shared WTF API still transports a textual cause; a typed root/cause chain through
    // RuntimeInit is a known shared-runtime gap, NOT supplied by an owner-local reporter.
    wtf("Failed to unlink token", Some(&String::from_utf16_lossy(&stack)));
    Ok(())
}

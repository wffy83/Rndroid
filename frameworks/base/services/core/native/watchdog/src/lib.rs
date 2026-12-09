// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/Watchdog.java
// Copyright (C) 2008 The Android Open Source Project

//! Android 14 Watchdog constructor, HandlerChecker, and original plain run Thread owner.
//! The host must supply the concrete cross-owner timeout effects before starting it; merely
//! creating the Thread or registering a monitor is not a completed Watchdog.

#[cfg(not(native_services_image))]
extern crate self as native_watchdog;
#[cfg(not(native_services_image))]
extern crate native_animation_thread;
#[cfg(not(native_services_image))]
extern crate native_critical_event_log;
#[cfg(not(native_services_image))]
extern crate native_display_thread;
#[cfg(not(native_services_image))]
extern crate native_fg_thread;
#[cfg(not(native_services_image))]
extern crate native_io_thread;
#[cfg(not(native_services_image))]
extern crate native_resource_pressure_util;
#[cfg(not(native_services_image))]
extern crate native_service_thread;
#[cfg(not(native_services_image))]
extern crate native_stack_traces_dump_helper;
#[cfg(not(native_services_image))]
extern crate native_surface_animation_thread;
#[cfg(not(native_services_image))]
extern crate native_trace_error_logger;
#[cfg(not(native_services_image))]
extern crate native_ui_thread;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod checker;
mod crash_loop;
mod cycle;
mod native_pids;
mod report;
pub use checker::Completion;
pub use cycle::{CheckOutcome, TimeoutReport};
pub use native_pids::{interesting_native_pids, native_stack_command_pids};
use checker::HandlerChecker;
use crate::native_trace_error_logger::TraceErrorLogger;
use native_framework::native_process_cpu_tracker_client::ProcessCpuTracker;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, Looper, THREAD_PRIORITY_DEFAULT};
use native_monitor_client::Monitor as OwnerLock;
use crate::native_service_thread::ServiceThread;
use native_thread_client::{Failure, Run, Thread, UncaughtFailure};
use native_throwable_print_abi::BorrowedException;
use once_cell::sync::OnceCell;
use std::ffi::c_void;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::sync::atomic::{AtomicI64, Ordering};

static INSTANCE: Mutex<Option<Arc<Watchdog>>> = Mutex::new(None);

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}

/// Original Watchdog.Monitor, invoked outside the Watchdog lock on watchdog.monitor.
pub trait Monitor: Send + Sync {
    /// Original logical monitor class name for blocked-state reporting, not a registry key.
    fn name(&self) -> &'static str;
    /// Performs the original owner check; failure leaves the checker incomplete and escapes.
    fn monitor(&self) -> Result<(), CallbackFailure>;
}

/// External original owners reached by Watchdog's logWatchog and full-timeout decision. The
/// Watchdog owner retains the control flow, event order, Thread and one trace error ID.
pub trait TimeoutEffects: Send + Sync + 'static {
    /// AMS StackTracesDumpHelper, including its native PID supplier and ProcessCpuTracker's
    /// original auxiliary sampling. A file-creation failure returns its text and a null file.
    fn dump_stack_traces(&self, pids: &[i32], native_pids: &[i32],
        cpu: &ProcessCpuTracker, subject: &str,
        critical_events: &str) -> Result<StackDump, CallbackFailure>;
    /// Binder.setDumpDisabled immediately before a retained IActivityController call.
    fn disable_service_dumps(&self) -> Result<(), CallbackFailure>;
    /// VM annotated stacks are inapplicable in Native. Retain the actual debuggerd trace
    /// produced by this timeout while reporting the selected blocked checker identities.
    fn diagnose_checkers(&self, blocked: &[String], stack: Option<&PathBuf>)
        -> Result<(), CallbackFailure>;
}

/// Watchdog.mActivity is assigned by init after AMS.setSystemProcess. The DropBox thread reads
/// this live field when it runs, then calls the original AMS rate limiter without taking AMS's
/// outer monitor; an early timeout before init observes null and performs no AMS work.
pub trait WatchdogActivityManager: Send + Sync + 'static {
    /// Original AMS.addErrorToDropBox's null-ProcessRecord system_server watchdog branch.
    fn add_error_to_dropbox(&self, tag: &str, report: &str, stack: Option<&PathBuf>, error_id: &str)
        -> Result<(), CallbackFailure>;
}

/// Original StackTracesDumpHelper's nullable File plus creation-exception StringWriter.
pub struct StackDump {
    /// An ANR trace file only when the original file creation succeeded.
    pub trace_file: Option<PathBuf>,
    /// Text appended to Watchdog's report when creating the file failed.
    pub creation_exception: String,
}

/// Watchdog owns the optional activity-controller reference and samples it after the full
/// timeout diagnostic, just as the original mController field does.
pub trait ActivityController: Send + Sync + 'static {
    /// Original IActivityController.systemNotResponding with the same failure/source lease.
    /// Only actual RemoteException membership is caught; every other failure escapes.
    fn system_not_responding(&self, subject: &str) -> Result<i32, CallbackFailure>;
}

/// The original Watchdog receiver calls the published IPowerManager, not a Watchdog-owned
/// reboot implementation. The host supplies only that owner-specific operation.
pub trait RebootEffects: Send + Sync {
    /// Calls the process-published IPowerManager.reboot with its original arguments.
    fn reboot(&self, confirm: bool, reason: &str, wait: bool) -> Result<(), RebootError>;
}

/// The receiver catches only the original Power Binder RemoteException. Missing service,
/// permission and other failures still escape the callback.
pub enum RebootError {
    /// Binder transport failure ignored by Watchdog.rebootSystem's catch clause.
    RemoteException,
    /// Any failure outside that catch clause.
    Other(CallbackFailure),
}

struct BinderThreadMonitor;
impl Monitor for BinderThreadMonitor {
    fn name(&self) -> &'static str { "com.android.server.Watchdog$BinderThreadMonitor" }
    fn monitor(&self) -> Result<(), CallbackFailure> {
        native_framework::native_binder_process::block_until_thread_available();
        Ok(())
    }
}

#[derive(Clone)]
struct CheckerAndTimeout {
    checker: Arc<HandlerChecker>,
    custom_timeout: Option<i64>,
}

/// Sole Watchdog owner in the system_server image. Registration is not a readiness assertion.
pub struct Watchdog {
    owner_lock: Arc<OwnerLock>,
    _monitor_thread: ServiceThread,
    monitor_checker: Arc<HandlerChecker>,
    checkers: Mutex<Vec<CheckerAndTimeout>>,
    watchdog_timeout_millis: AtomicI64,
    allow_restart: Mutex<bool>,
    interesting_processes: Mutex<Vec<i32>>,
    thread: OnceCell<Thread>,
    effects: OnceCell<Arc<dyn TimeoutEffects>>,
    activity_manager: Mutex<Option<Arc<dyn WatchdogActivityManager>>>,
    controller: Mutex<Option<Arc<dyn ActivityController>>>,
    trace_error_logger: TraceErrorLogger,
}

impl Watchdog {
    /// Original lazy getInstance construction. It creates but does not start the plain
    /// `watchdog` Thread, and independently starts the original `watchdog.monitor` ServiceThread.
    pub fn process_shared() -> io::Result<Arc<Self>> {
        let mut slot = lock(&INSTANCE);
        if let Some(owner) = &*slot { return Ok(owner.clone()); }
        let owner_lock = Arc::new(OwnerLock::new());
        // Original constructor creates the plain run Thread before starting the monitor
        // ServiceThread. This construction-only target binding represents that same `this`;
        // the run Thread cannot start until the complete owner is published below.
        let target = Arc::new(OnceCell::<std::sync::Weak<Watchdog>>::new());
        let body = Run { context: Arc::into_raw(Arc::clone(&target)).cast_mut().cast(),
            invoke: run_watchdog_thread, release: release_watchdog_thread };
        let watchdog_thread = match unsafe { Thread::create_named(
            &"watchdog".to_utf16_vec(), 0, Some(body)) } {
            Ok(thread) => thread,
            Err(error) => {
                // Failed Thread construction leaves its Run reference with the caller.
                unsafe { release_watchdog_thread(body.context); }
                return Err(io::Error::new(io::ErrorKind::Other,
                    thread_construction_failure(error)));
            }
        };
        let thread = ServiceThread::start("watchdog.monitor", THREAD_PRIORITY_DEFAULT, true)?;
        let monitor_checker = HandlerChecker::new(owner_lock.clone(), thread.create_handler(false), "monitor thread");
        let mut checkers = vec![CheckerAndTimeout { checker: monitor_checker.clone(), custom_timeout: None }];
        let mut add = |handler, name| checkers.push(CheckerAndTimeout {
            checker: HandlerChecker::new(owner_lock.clone(), handler, name), custom_timeout: None });
        add(crate::native_fg_thread::FgThread::process_shared()?.handler(), "foreground thread");
        let main = Looper::main_handler().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
            "Watchdog main Looper has not been prepared"))?;
        add(main, "main thread");
        add(crate::native_ui_thread::UiThread::process_shared()?.handler(), "ui thread");
        add(crate::native_io_thread::IoThread::process_shared()?.handler(), "i/o thread");
        add(crate::native_display_thread::DisplayThread::process_shared()?.handler(), "display thread");
        add(crate::native_animation_thread::AnimationThread::process_shared()?.handler(), "animation thread");
        add(crate::native_surface_animation_thread::SurfaceAnimationThread::process_shared()?.handler(), "surface animation thread");
        monitor_checker.add_monitor(Arc::new(BinderThreadMonitor));
        let owner = Arc::new(Self { owner_lock, _monitor_thread: thread, monitor_checker,
            checkers: Mutex::new(checkers), watchdog_timeout_millis: AtomicI64::new(60_000),
            allow_restart: Mutex::new(true), interesting_processes: Mutex::new(vec![std::process::id() as i32]),
            thread: OnceCell::new(), effects: OnceCell::new(),
            activity_manager: Mutex::new(None), controller: Mutex::new(None),
            trace_error_logger: TraceErrorLogger });
        if owner.thread.set(watchdog_thread).is_err() { unreachable!("Watchdog Thread set once"); }
        if target.set(Arc::downgrade(&owner)).is_err() { unreachable!("Watchdog target set once"); }
        *slot = Some(owner.clone());
        Ok(owner)
    }

    /// The original SystemServer.startBootstrapServices start slot. The effects object is only
    /// a typed bridge to the original external owners; it is installed before Thread.start so
    /// an early bootstrap timeout can follow the real diagnostic/kill path without waiting for
    /// AMS publication. AMS itself remains nullable until Watchdog.init.
    pub fn start(&self, effects: Arc<dyn TimeoutEffects>) -> io::Result<()> {
        self.effects.get_or_init(|| effects);
        let result = unsafe { self.thread.get().expect("constructed Watchdog Thread").start() };
        if result.code != 0 {
            return Err(io::Error::new(io::ErrorKind::Other,
                thread_start_failure(result, "watchdog")));
        }
        Ok(())
    }

    /// Original init entry: assign mActivity, then register the permission-protected reboot
    /// receiver through the supplied Context owner. A registration failure preserves mActivity;
    /// the original exception and successfully registered receiver handle pass through unchanged.
    pub fn init<R, E>(self: &Arc<Self>, activity_manager: Arc<dyn WatchdogActivityManager>,
        register_receiver: impl FnOnce(Arc<Self>) -> Result<R, E>) -> Result<R, E> {
        let previous = lock(&self.activity_manager).replace(activity_manager);
        drop(previous);
        register_receiver(Arc::clone(self))
    }

    /// Original processStarted uses the supplied current StorageManager media-process
    /// field, then appends the actual PID under this Watchdog's original mLock.
    pub fn process_started(&self, process_name: &str, pid: i32,
        media_store_process: Option<&str>) {
        if Some(process_name) != media_store_process && process_name != "com.android.phone" {
            return;
        }
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
            "Watchdog", &format!("Interesting Java process {process_name} started. Pid {pid}"));
        let _guard = self.owner_lock.enter();
        lock(&self.interesting_processes).push(pid);
    }

    /// Original processDied removes the first equal PID, without clearing other
    /// interesting processes or caching the StorageManager authority's current name.
    pub fn process_died(&self, process_name: &str, pid: i32,
        media_store_process: Option<&str>) {
        if Some(process_name) != media_store_process && process_name != "com.android.phone" {
            return;
        }
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
            "Watchdog", &format!("Interesting Java process {process_name} died. Pid {pid}"));
        let _guard = self.owner_lock.enter();
        let mut pids = lock(&self.interesting_processes);
        if let Some(index) = pids.iter().position(|current| *current == pid) {
            pids.remove(index);
        }
    }

    /// Installs or clears the same optional controller sampled after a full timeout under mLock.
    pub fn set_activity_controller(&self, controller: Option<Arc<dyn ActivityController>>) {
        let _guard = self.owner_lock.enter();
        let previous = std::mem::replace(&mut *lock(&self.controller), controller);
        drop(previous);
    }

    /// RebootRequestReceiver.onReceive: only a nonzero integer "nowait" extra invokes Power.
    /// The receiver's required REBOOT permission is enforced by AMS at registration/delivery.
    pub fn on_reboot_broadcast(&self, nowait: Option<i32>, intent_description: &str,
        power: &dyn RebootEffects) -> Result<(), CallbackFailure> {
        if nowait.unwrap_or(0) == 0 {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "Watchdog",
                &format!("Unsupported ACTION_REBOOT broadcast: {intent_description}"));
            return Ok(());
        }
        let reason = "Received ACTION_REBOOT broadcast";
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "Watchdog",
            &format!("Rebooting system because: {reason}"));
        match power.reboot(false, reason, false) {
            Ok(()) | Err(RebootError::RemoteException) => Ok(()),
            Err(RebootError::Other(error)) => Err(error),
        }
    }

    fn run_loop(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let mut waited_half = false;
        let effects = self.effects.get().expect("Watchdog effects installed before Thread.start");
        loop {
            let CheckOutcome::Timeout(report) = self.check_cycle(&mut waited_half)? else { continue; };
            let stack = self.log_watchdog(&report, effects)?;
            if report.half_watchdog { continue; }

            let controller = {
                let _guard = self.owner_lock.enter();
                lock(&self.controller).clone()
            };
            if let Some(controller) = controller {
                native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "Watchdog",
                    "Reporting stuck state to activity controller");
                effects.disable_service_dumps()?;
                // AOSP ignores RemoteException, then continues its restart decision.
                match controller.system_not_responding(&report.subject) {
                    Ok(response) if response >= 0 => {
                        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "Watchdog",
                            "Activity controller requested to coninue to wait");
                        waited_half = false;
                        continue;
                    }
                    Ok(_) => {}
                    Err(original) if native_framework::native_binder_failure_sdk::
                        is_remote_callback_failure(&original) => {}
                    Err(original) => return Err(original),
                }
            }
            // Debug.isDebuggerConnected is a JDWP/ART mechanism removed by this product. Do not
            // substitute native TracerPid, which would change the original Android condition.
            if !report.allow_restart {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "Watchdog",
                    "Restart not allowed: Watchdog is *not* killing the system process");
                waited_half = false;
                continue;
            }
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "Watchdog",
                &format!("*** WATCHDOG KILLING SYSTEM PROCESS: {}", report.subject));
            let blocked = report.blocked_checkers().iter()
                .map(|checker| checker.describe_blocked_state()).collect::<Vec<_>>();
            effects.diagnose_checkers(&blocked, stack.as_ref())?;
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "Watchdog", "*** GOODBYE!");
            self.break_crash_loop_if_needed()?;
            unsafe { kill(getpid(), SIGKILL); }
            std::process::exit(10);
        }
    }

    /// Queues a monitor for the next completed-check boundary; no deduplication or immediate call.
    pub fn add_monitor(&self, monitor: Arc<dyn Monitor>) {
        let _guard = self.owner_lock.enter();
        self.monitor_checker.add_monitor(monitor);
    }

    /// Original addThread overload using the run loop's default timeout.
    pub fn add_thread(&self, handler: Handler) { self.add_thread_with_timeout(handler, None); }

    /// Original optional custom timeout; unlike the default, it is not hardware-multiplied.
    pub fn add_thread_with_timeout(&self, handler: Handler, timeout: Option<i64>) {
        let _guard = self.owner_lock.enter();
        let name = handler.queue().thread_name();
        lock(&self.checkers).push(CheckerAndTimeout {
            checker: HandlerChecker::new(self.owner_lock.clone(), handler, &name), custom_timeout: timeout });
    }

    /// Original updateWatchdogTimeout. Settings observation remains a separate, later path.
    pub fn update_watchdog_timeout(&self, timeout_millis: i64) {
        // ZygoteConnectionConstants.WRAPPED_PID_TIMEOUT_MILLIS is a compile-time 20,000 constant.
        let timeout = if timeout_millis <= 20_000 { 20_001 } else { timeout_millis };
        self.watchdog_timeout_millis.store(timeout, Ordering::SeqCst);
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "Watchdog",
            &format!("Watchdog timeout updated to {} millis", self.watchdog_timeout_millis.load(Ordering::SeqCst)));
    }

    /// Original setAllowRestart, sampled under mLock only for a full timeout decision.
    pub fn set_allow_restart(&self, allow_restart: bool) {
        let _guard = self.owner_lock.enter();
        *lock(&self.allow_restart) = allow_restart;
        native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, "Watchdog",
            if allow_restart { "ALLOW_RESTART_COMMITTED=true" } else { "ALLOW_RESTART_COMMITTED=false" });
    }

    /// Scheduling portion of the original Watchdog run loop. The caller supplies its captured
    /// default timeout including Build.HW_TIMEOUT_MULTIPLIER; this is not a replacement run loop.
    pub fn schedule_checks(&self, default_timeout_millis: i64) -> Result<(), CallbackFailure> {
        let _guard = self.owner_lock.enter();
        let mut index = 0;
        loop {
            let Some(entry) = lock(&self.checkers).get(index).cloned() else { break; };
            entry.checker.schedule(entry.custom_timeout.unwrap_or(default_timeout_millis))?;
            index += 1;
        }
        Ok(())
    }

    /// Maximum original completion state under the same Watchdog lock.
    pub fn evaluate_completion(&self) -> Completion {
        let _guard = self.owner_lock.enter();
        let checkers = lock(&self.checkers).clone();
        checkers.iter().map(|entry| entry.checker.completion()).max().unwrap_or(Completion::Completed)
    }

    /// Original matching-checker order and blocked descriptions, for the future diagnostic path.
    pub fn describe_checkers(&self, completion: Completion) -> String {
        let _guard = self.owner_lock.enter();
        let checkers = lock(&self.checkers).clone();
        checkers.iter().filter(|entry| entry.checker.completion() == completion)
            .map(|entry| entry.checker.describe_blocked_state()).collect::<Vec<_>>().join(", ")
    }

    /// Original pauseWatchingCurrentThread; unrelated threads are a no-op.
    pub fn pause_watching_current_thread(&self, reason: &str) {
        self.change_pause_for_current_thread(reason, true);
    }

    /// Original resumeWatchingCurrentThread, including WTF on unmatched resume.
    pub fn resume_watching_current_thread(&self, reason: &str) {
        self.change_pause_for_current_thread(reason, false);
    }

    fn change_pause_for_current_thread(&self, reason: &str, pause: bool) {
        let _guard = self.owner_lock.enter();
        let mut index = 0;
        loop {
            let Some(entry) = lock(&self.checkers).get(index).cloned() else { break; };
            if entry.checker.on_current_thread() {
                if pause { entry.checker.pause(reason); } else { entry.checker.resume(reason); }
            }
            index += 1;
        }
    }
}

const SIGKILL: i32 = 9;
extern "C" { fn getpid() -> i32; fn kill(pid: i32, signal: i32) -> i32; }

unsafe extern "C" fn release_watchdog_thread(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<OnceCell<std::sync::Weak<Watchdog>>>()));
}

unsafe extern "C" fn run_watchdog_thread(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
    let target = &*context.cast::<OnceCell<std::sync::Weak<Watchdog>>>();
    let owner = target.get().expect("Watchdog constructor completed before start")
        .upgrade().expect("process-shared Watchdog lives through its run Thread");
    match owner.run_loop() {
        Ok(()) => UncaughtFailure::success(),
        Err(error) => uncaught_failure(error),
    }
}

fn thread_construction_failure(error: native_thread_client::ConstructionError) -> CallbackFailure {
    // SAFETY: into_uncaught transfers the Thread constructor's owned original outcome,
    // including its source/capture; no class or later-site stack is manufactured here.
    unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) }
}

#[derive(Debug)]
struct OpaqueThreadStartFailure {
    result: native_thread_client::StartResult,
    thread: &'static str,
}
impl std::fmt::Display for OpaqueThreadStartFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Watchdog {} Thread.start failed without Throwable readout: code={}, native_error={}",
            self.thread, self.result.code, self.result.native_error)
    }
}
impl std::error::Error for OpaqueThreadStartFailure {}

fn thread_start_failure(result: native_thread_client::StartResult, thread: &'static str)
    -> CallbackFailure {
    match native_thread_client::start_failure_uncaught(&result) {
        // SAFETY: the original Thread owner transfers one independently retained failure
        // lease. Its same code and cause remain resident through the final release RETURN.
        Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
        None => CallbackFailure::new(OpaqueThreadStartFailure { result, thread }),
    }
}

fn uncaught_failure(error: CallbackFailure) -> UncaughtFailure {
    error.uncaught().unwrap_or_else(|| {
        let payload = Box::into_raw(Box::new(error));
        UncaughtFailure { error: Failure { payload: payload.cast(),
            destroy: Some(release_watchdog_error), describe: Some(describe_watchdog_error) },
            thread_death: false, print_stack: None,
            readout: BorrowedException::UNAVAILABLE }
    })
}

unsafe extern "C" fn release_watchdog_error(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<CallbackFailure>()));
}

unsafe extern "C" fn describe_watchdog_error(context: *const c_void, output: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
    let text = (*context.cast::<CallbackFailure>()).to_string();
    emit(output, text.as_ptr(), text.len());
}

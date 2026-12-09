// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SystemServer-owned wiring for the one process Watchdog. Diagnostics remain in
//! Watchdog/AMS; the Watchdog owner retains its nullable AMS reference assigned by init().

use crate::native_activity_manager_runtime::ActivityManagerSystemServerWtfAuthority;
use crate::native_activity_manager_service::anr_traces::NativeAnrTraceSource;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_process_cpu_tracker_client::ProcessCpuTracker;
use crate::native_watchdog::{RebootEffects, RebootError, StackDump, TimeoutEffects, Watchdog,
    WatchdogActivityManager};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Default)]
pub struct SystemServerWatchdogEffects;

/// The original AMS authority remains in AMS. Watchdog.mActivity owns this bridge after
/// `Watchdog.init`; its DropBox thread reads that live Watchdog field when it executes.
pub struct SystemServerWatchdogActivityManager(pub Arc<ActivityManagerSystemServerWtfAuthority>);

impl WatchdogActivityManager for SystemServerWatchdogActivityManager {
    fn add_error_to_dropbox(&self, tag: &str, report: &str,
        stack: Option<&PathBuf>, error_id: &str) -> Result<(), CallbackFailure> {
        self.0.add_watchdog_error_to_dropbox(tag, report,
            stack.map(PathBuf::as_path), error_id)
    }
}

struct WatchdogRebootReceiver {
    watchdog: Arc<Watchdog>,
    power: Arc<SystemServerWatchdogEffects>,
}

impl native_framework::native_activity_thread_runtime::NativeBroadcastReceiver for WatchdogRebootReceiver {
    fn on_receive(&mut self, delivery: &native_framework::native_activity_thread_runtime::BroadcastDelivery,
        _pending: &mut native_framework::native_activity_thread_runtime::BroadcastPendingResult)
        -> Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        self.watchdog.on_reboot_broadcast(delivery.intent.reboot_nowait,
            &delivery.intent.to_string(), self.power.as_ref()).map_err(
            native_framework::native_activity_thread_runtime::ReceiverCallbackError::Original)
    }
}

/// SystemServer's original Watchdog.init Context registration after AMS.setSystemProcess.
/// The returned LoadedApk receiver identity must live for the process lifetime.
pub fn register_reboot_receiver(
    thread: &native_framework::native_activity_thread_runtime::NativeSystemActivityThread,
    watchdog: Arc<Watchdog>,
    effects: Arc<SystemServerWatchdogEffects>,
) -> Result<native_framework::native_activity_thread_runtime::NativeRegisteredReceiver, CallbackFailure> {
    let mut filter = native_framework::native_intent::IntentFilter::default();
    filter.add_action("android.intent.action.REBOOT");
    let (receiver, _sticky) = thread.register_receiver(
        Some(Box::new(WatchdogRebootReceiver { watchdog, power: effects })),
        native_framework::native_activity_thread_runtime::ReceiverRegistrationSpec {
            filter, package_name: "android".to_owned(), feature_id: None, receiver_id: None,
            required_permission: Some("android.permission.REBOOT".to_owned()),
            user_id: 0, flags: 0,
        },
    ).map_err(native_framework::native_activity_thread_runtime::ContextReceiverError::into_callback_failure)?;
    receiver.ok_or_else(|| failure("Watchdog ACTION_REBOOT receiver identity missing"))
}

impl RebootEffects for SystemServerWatchdogEffects {
    fn reboot(&self, confirm: bool, reason: &str, wait: bool)
        -> Result<(), RebootError> {
        use binder::FromIBinder;
        use native_framework::native_power_manager_interface::PowerManagerBinder;
        let service = native_framework::native_framework_service_manager::get_service_original("power")
            .map_err(RebootError::Other)?
            .ok_or_else(|| RebootError::Other(
                native_framework::native_throwable_sdk::null_pointer_failure()))?;
        let power = <dyn PowerManagerBinder>::try_from(service)
            .map_err(|status| RebootError::Other(
                native_framework::native_binder_failure_sdk::status_to_callback_failure(status.into())))?;
        power.reboot(confirm, Some(reason.to_owned()), wait).map_err(|status| {
            let original = native_framework::native_binder_failure_sdk::status_to_callback_failure(status);
            if native_framework::native_binder_failure_sdk::is_remote_callback_failure(&original) {
                RebootError::RemoteException
            } else {
                RebootError::Other(original)
            }
        })
    }
}

fn failure(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, message.into()))
}

impl TimeoutEffects for SystemServerWatchdogEffects {
    fn dump_stack_traces(&self, pids: &[i32], native_pids: &[i32],
        cpu: &ProcessCpuTracker, subject: &str, critical_events: &str)
        -> Result<StackDump, CallbackFailure> {
        let trace = NativeAnrTraceSource::collect_watchdog(
            pids, native_pids, cpu, subject, critical_events)?;
        Ok(StackDump { trace_file: trace.trace_file,
            creation_exception: trace.creation_exception })
    }

    fn disable_service_dumps(&self) -> Result<(), CallbackFailure> {
        // The controller branch has no current boot consumer. Keep its unmet shared Binder
        // dump contract explicit; a future controller must not receive a fabricated success.
        Err(failure("Watchdog IActivityController Binder.setDumpDisabled is not attached"))
    }

    fn diagnose_checkers(&self, blocked: &[String], stack: Option<&PathBuf>)
        -> Result<(), CallbackFailure> {
        // The original annotated Java/VM stacks do not exist in this product. The preceding
        // debuggerd dump contains system_server's actual Native threads; retain its identity
        // alongside each selected HandlerChecker before the original kill/restart decision.
        for checker in blocked {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "Watchdog",
                &format!("{checker}; Native stack trace: {}", stack.map_or_else(
                    || "unavailable (ANR file creation failed)".to_owned(),
                    |path| path.display().to_string())));
        }
        Ok(())
    }
}


const WATCHDOG_TIMEOUT: &str = "system_server_watchdog_timeout_ms";
const WATCHDOG_TIMEOUT_URI: &str = "content://settings/global/system_server_watchdog_timeout_ms";

fn read_watchdog_timeout(watchdog: &Watchdog,
    context: &native_framework::native_context_sdk::Context) -> Result<(), CallbackFailure> {
    // The resolver is evaluated afresh at every original onChange, including the
    // constructor's initial kick. The Settings owner retains its original shared caches.
    let result = (|| {
        let resolver = context.content_resolver().map_err(|error| error.into_callback_failure())?;
        native_framework::native_settings_app_sdk::global_long(
            &resolver.resolver_client(), WATCHDOG_TIMEOUT, 60_000)
    })();
    match result {
        Ok(timeout) => { watchdog.update_watchdog_timeout(timeout); Ok(()) }
        Err(original) => {
            let readout = native_framework::native_throwable_sdk::borrowed_readout(&original)
                .filter(|readout| readout.operations.runtime_exception)
                .ok_or_else(|| original.clone())?;
            let root = unsafe { readout.root() }.ok_or_else(|| original.clone())?;
            let description = unsafe { root.description.as_ref() }
                .ok_or_else(|| original.clone())?;
            let prefix = "Exception while reading settings ";
            let message_units = description.message().unwrap_or(&[110, 117, 108, 108]);
            let length = prefix.len().checked_add(message_units.len())
                .filter(|length| *length <= i32::MAX as usize)
                .ok_or_else(native_framework::native_throwable_sdk::out_of_memory_failure)?;
            let mut message = Vec::new();
            message.try_reserve_exact(length)
                .map_err(|_| native_framework::native_throwable_sdk::out_of_memory_failure())?;
            message.extend(prefix.encode_utf16());
            message.extend_from_slice(message_units);
            // SAFETY: original owns the same immutable Throwable/cause/code lease
            // until this synchronous Slog.e returns, including its formatter's failure.
            unsafe { native_framework::native_log_output::write_exception_utf16(
                native_framework::native_log_output::SYSTEM, 6,
                &[87, 97, 116, 99, 104, 100, 111, 103], &message, readout) }
                .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
            Ok(())
        }
    }
}

/// Original updateWatchdogTimeout's SettingsObserver, after all selected service startup.
/// The retained registration uses the same Context resolver and android.bg Handler;
/// dropping this local observer lease never unregisters an already accepted registration.
pub fn register_settings_observer(watchdog: Arc<Watchdog>,
    context: native_framework::native_context_sdk::Context)
    -> Result<Arc<native_framework::native_context_sdk::NativeContentObserverTransport>, CallbackFailure> {
    use native_framework::native_context_sdk::{ContentUri, NativeContentObserverTransport};
    // Original outer call evaluates getContentResolver and getUriFor before constructing
    // SettingsObserver; its constructor obtains BackgroundThread then its own mUri.
    let resolver = context.content_resolver().map_err(|error| error.into_callback_failure())?;
    let registration_uri = ContentUri::parse(WATCHDOG_TIMEOUT_URI)
        .map_err(|error| error.into_callback_failure())?;
    let handler = native_framework::native_background_thread::BackgroundThread::process_shared()
        .map_err(CallbackFailure::new)?.handler();
    let observed_uri = ContentUri::parse(WATCHDOG_TIMEOUT_URI)
        .map_err(|error| error.into_callback_failure())?;
    let callback_context = context.clone();
    let callback_watchdog = Arc::clone(&watchdog);
    let observer = NativeContentObserverTransport::new_fallible_handler(handler,
        Arc::new(move |change| {
            // Collection delivery delegates once per URI in the original ContentObserver.
            for uri in change.uris {
                if uri == observed_uri {
                    read_watchdog_timeout(&callback_watchdog, &callback_context)?;
                }
            }
            Ok(())
        })).map_err(|error| error.into_callback_failure())?;
    read_watchdog_timeout(&watchdog, &context)?;
    resolver.register_content_observer_for_user(&registration_uri, false, observer.clone(), 0)
        .map_err(|error| error.into_callback_failure())?;
    Ok(observer)
}


/// The original SystemServer PMS.main try/finally pair, tied to its calling thread.
/// This owns no thread, monitor or checker; Watchdog retains the original pause counters.
pub struct PackageManagerPause<'a> {
    watchdog: &'a Watchdog,
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

/// Pauses only checkers for the current original PMS.main caller until its finally boundary.
pub fn pause_package_manager(watchdog: &Watchdog) -> PackageManagerPause<'_> {
    watchdog.pause_watching_current_thread("packagemanagermain");
    PackageManagerPause { watchdog, _thread: std::marker::PhantomData }
}

impl Drop for PackageManagerPause<'_> {
    fn drop(&mut self) {
        self.watchdog.resume_watching_current_thread("packagemanagermain");
    }
}

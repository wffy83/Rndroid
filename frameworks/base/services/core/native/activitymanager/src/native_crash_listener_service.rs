// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 `NativeCrashListener` concrete AMS service host.
//!
//! The runtime crate owns only the debuggerd parser and its opaque ProcessList receipt carrier.
//! This module is deliberately in `libnative_activity_manager_service`, the one crate that can
//! retain the actual `ActivityManagerComponentOwner` and invoke its concrete
//! `handleApplicationCrashInner` path without a runtime-to-service dependency. It adds no crash
//! authority, reporter abstraction, PID registry, or AppExitInfo state.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::owner::ActivityManagerComponentOwner;
use crate::native_activity_manager_runtime::native_crash_listener::{
    consume_native_crash_data, NativeCrashListenerCrashReport, NativeCrashListenerParsedReport,
};
use crate::native_activity_manager_runtime::process::ProcessListAuthority;
use native_framework::native_handler_runtime::CallbackFailure;
use native_thread_client::{Run, Thread, UncaughtFailure};
use std::ffi::c_void;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// API-34's filesystem socket path shared with debuggerd `crash_dump`.
const DEBUGGERD_SOCKET_PATH: &str = "/data/system/ndebugsocket";
const SOCKET_BACKLOG: i32 = 1;
const DEBUGGERD_ACK: [u8; 1] = [0];

/// The one concrete service-layer host for API-34's debuggerd native-crash socket.
///
/// `activity_manager` is the unique live AMS component owner. `processes` is its already-owned
/// ProcessList authority and supplies only the typed PID/generation receipt required while
/// parsing debuggerd input; the listener neither scans nor retains process records itself.
///
/// Construction alone does not bind `/data/system/ndebugsocket`. The original AMS startup entry
/// starts this listener without waiting for its crash-reporting consumers; those consumers are
/// checked only if debuggerd later delivers a report.
pub struct NativeCrashListenerServiceHost {
    activity_manager: Arc<ActivityManagerComponentOwner>,
    processes: ProcessListAuthority,
}

struct ListenerBody {
    activity_manager: Arc<ActivityManagerComponentOwner>,
    processes: ProcessListAuthority,
}

struct ReporterBody {
    activity_manager: Arc<ActivityManagerComponentOwner>,
    report: Mutex<Option<NativeCrashListenerCrashReport>>,
}

unsafe extern "C" fn run_listener_thread(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
    let body = &*context.cast::<ListenerBody>();
    run_listener(Arc::clone(&body.activity_manager), body.processes.clone());
    UncaughtFailure::success()
}

unsafe extern "C" fn release_listener_thread(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<ListenerBody>()));
}

unsafe extern "C" fn run_reporter_thread(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
    let body = &*context.cast::<ReporterBody>();
    let report = body.report.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
    if let Some(report) = report {
        if let Err(error) = body.activity_manager
            .handle_application_crash_inner_from_native_listener(report) {
            log::error!("NativeCrashListener unable to report native crash: {error}");
        }
    }
    UncaughtFailure::success()
}

unsafe extern "C" fn release_reporter_thread(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<ReporterBody>()));
}

impl NativeCrashListenerServiceHost {
    /// Forms the listener from the one concrete AMS owner and its real ProcessList authority.
    ///
    /// This accepts neither a reporter trait nor a callback: all reports later call the concrete
    /// `ActivityManagerComponentOwner` method directly. ProcessList is obtained from that exact
    /// owner; callers cannot pair the listener with another AMS process registry.
    pub fn new(activity_manager: Arc<ActivityManagerComponentOwner>) -> Self {
        let processes = activity_manager.processes();
        Self {
            activity_manager,
            processes,
        }
    }

    /// Starts API-34's one listener thread without a crash-reporting readiness gate.
    ///
    /// The source `NativeCrashListener.start()` returns before its thread binds the socket. Keep
    /// that topology here: socket initialization failures are logged by the listener thread;
    /// only Thread construction/start failures return to the caller with their original cause.
    pub fn start(&self) -> Result<(), CallbackFailure> {
        let body = Run {
            context: Box::into_raw(Box::new(ListenerBody {
                activity_manager: Arc::clone(&self.activity_manager),
                processes: self.processes.clone(),
            })).cast(),
            invoke: run_listener_thread,
            release: release_listener_thread,
        };
        let thread = match unsafe { Thread::create_unnamed(Some(body)) } {
            Ok(thread) => thread,
            Err(error) => {
                unsafe { release_listener_thread(body.context); }
                return Err(match error.uncaught() {
                    Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                    None => CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                        format!("NativeCrashListener Thread construction failed: {error:?}"))),
                });
            }
        };
        let started = unsafe { thread.start() };
        if started.code != 0 {
            return Err(match native_thread_client::start_failure_uncaught(&started) {
                Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                None => CallbackFailure::new(io::Error::new(io::ErrorKind::Other, format!(
                    "NativeCrashListener Thread.start failed: code={}, native_error={}",
                    started.code, started.native_error,
                ))),
            });
        }
        Ok(())
    }
}

/// Runs API-34's accept loop on the listener thread.
fn run_listener(
    activity_manager: Arc<ActivityManagerComponentOwner>,
    processes: ProcessListAuthority,
) {
    let listener = match bind_debuggerd_socket() {
        Ok(listener) => listener,
        Err(error) => {
            log::error!("NativeCrashListener unable to initialize debuggerd socket: {error}");
            return;
        }
    };

    loop {
        let mut peer = match listener.accept() {
            Ok((peer, _)) => peer,
            Err(error) => {
                // API-34 isolates one accept failure and keeps its source listener alive.
                log::warn!("NativeCrashListener error handling debuggerd connection: {error}");
                continue;
            }
        };

        let parsed = match consume_native_crash_data(&mut peer, &processes) {
            Ok(parsed) => parsed,
            Err(error) => {
                log::error!("NativeCrashListener exception dealing with debuggerd report: {error}");
                None
            }
        };

        if let Some(parsed) = parsed {
            spawn_native_crash_reporter(Arc::clone(&activity_manager), parsed);
        }

        // This is Java's `finally`: every accepted debuggerd peer is acknowledged and then
        // dropped, including malformed, absent, persistent, stale, and reporter-spawn failures.
        acknowledge_debuggerd(&mut peer);
    }
}

/// Binds API-34's debuggerd socket with the source backlog and permissions.
fn bind_debuggerd_socket() -> io::Result<UnixListener> {
    let path = Path::new(DEBUGGERD_SOCKET_PATH);
    // API-34 ignores stale-path deletion failure and lets bind report the real socket error.
    let _ = fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    // `Os.listen(serverFd, 1)` is part of the source listener's externally relevant queuing
    // behavior. `UnixListener::bind` has already called listen with std's default; calling
    // listen again is the POSIX way to set the source backlog to one.
    if unsafe { libc::listen(listener.as_raw_fd(), SOCKET_BACKLOG) } != 0 {
        return Err(io::Error::last_os_error());
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o777))?;
    Ok(listener)
}

/// Performs API-34's arbitrary one-byte debuggerd acknowledgement.
fn acknowledge_debuggerd(peer: &mut UnixStream) {
    let _ = peer.write_all(&DEBUGGERD_ACK);
}

/// Runs one valid debuggerd report on API-34's separate `NativeCrashReport` thread.
fn spawn_native_crash_reporter(
    activity_manager: Arc<ActivityManagerComponentOwner>,
    parsed: NativeCrashListenerParsedReport,
) {
    let body = Run {
        context: Box::into_raw(Box::new(ReporterBody {
            activity_manager,
            report: Mutex::new(Some(parsed.into_report())),
        })).cast(),
        invoke: run_reporter_thread,
        release: release_reporter_thread,
    };
    let name = "NativeCrashReport".to_utf16_vec();
    let thread = match unsafe { Thread::create_named(&name, 0, Some(body)) } {
        Ok(thread) => thread,
        Err(error) => {
            unsafe { release_reporter_thread(body.context); }
            log::error!("NativeCrashListener unable to construct NativeCrashReport thread: {error:?}");
            return;
        }
    };
    let started = unsafe { thread.start() };
    if started.code != 0 {
        log::error!("NativeCrashListener unable to start NativeCrashReport thread: code={}, native_error={}",
            started.code, started.native_error);
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ProcessList/OomAdjuster kernel boundary on Android's existing owner threads.

#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::oom_adjuster::OomAdjusterKernelSource;
use super::process::{
    ProcessKernelSource, SCHED_GROUP_BACKGROUND, SCHED_GROUP_RESTRICTED, SCHED_GROUP_TOP_APP,
    SCHED_GROUP_TOP_APP_BOUND,
};
use native_framework::native_handler_runtime::{
    CallbackFailure, Handler, MessageOptions, MessageQueue, TypedEventDispatcher, TypedHandler, FD_EVENT_ERROR,
    FD_EVENT_INPUT,
};
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

const KILL_PROCESS_GROUP_MSG: i32 = 4000;
const LMKD_RECONNECT_MSG: i32 = 4001;
const LMKD_RECONNECT_DELAY_MILLIS: u64 = 1_000;
const LMKD_CONNECTION_WAIT_MILLIS: u64 = 3 * LMKD_RECONNECT_DELAY_MILLIS;
const KILL_PROCESS_GROUP_WAIT_MILLIS: u64 = 10_000;
const ENOSYS: i32 = 38;
const EAGAIN: i32 = 11;

const THREAD_GROUP_DEFAULT: i32 = -1;
const THREAD_GROUP_BACKGROUND: i32 = 0;
const THREAD_GROUP_TOP_APP: i32 = 5;
const THREAD_GROUP_RESTRICTED: i32 = 7;

extern "C" {
    fn native_activity_manager_lmkd_connect() -> i32;
    fn native_activity_manager_lmkd_set_oom_adj(
        socket: i32,
        pid: i32,
        uid: u32,
        adjustment: i32,
    ) -> i32;
    fn native_activity_manager_lmkd_remove(socket: i32, pid: i32) -> i32;
    #[cfg(target_os = "android")]
    fn native_activity_manager_lmkd_write_targets(socket: i32, words: *const i32) -> i32;
    fn native_activity_manager_lmkd_drain(socket: i32) -> i32;
    fn native_activity_manager_lmkd_close(socket: i32);
    fn native_activity_manager_freeze_binder(pid: i32, freeze: u8, timeout_millis: u32) -> i32;
}

fn kill_process_group(uid: u32, pid: i32) -> i32 {
    #[cfg(target_os = "android")]
    {
        let status = native_framework::native_process_name::kill_process_group(uid as i32, pid);
        if status == 0 { 0 } else { io::Error::last_os_error().raw_os_error().filter(|v| *v != 0).unwrap_or(5) }
    }
    #[cfg(not(target_os = "android"))]
    { let _ = (uid, pid); ENOSYS }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn error_message(operation: &str, errno: i32) -> String {
    format!("{operation}: {}", io::Error::from_raw_os_error(errno))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProcessKernelDiagnostic {
    LmkdConnectFailed {
        message: String,
    },
    LmkdListenerFailed {
        fd: i32,
        message: String,
    },
    LmkdDisconnected {
        fd: i32,
        message: String,
    },
    LmkdUnexpectedPacket {
        fd: i32,
        size: i32,
    },
    KillProcessGroupFailed {
        uid: u32,
        pid: i32,
        message: String,
    },
    SetProcessGroupFailed {
        pid: i32,
        process_name: String,
        scheduling_group: i32,
        message: String,
    },
    EventQueueClosed {
        operation: &'static str,
    },
}

#[derive(Default)]
struct LmkdState {
    fd: Option<i32>,
}

#[derive(Clone)]
enum KillEvent {
    OriginalKillProcessGroup { owner: Arc<ProcessKernelInner>, uid: u32, pid: i32 },
    ConnectLmkd,
    KillProcessGroup {
        uid: u32,
        pid: i32,
        completion: Option<Arc<ProcessGroupKillCompletion>>,
    },
}

struct ProcessGroupKillCompletion {
    result: Mutex<Option<Result<(), String>>>,
    changed: Condvar,
}

#[derive(Clone)]
struct ProcessGroupEvent {
    pid: i32,
    process_name: String,
    scheduling_group: i32,
}

struct KillDispatcher {
    inner: Weak<ProcessKernelInner>,
}

impl TypedEventDispatcher<KillEvent> for KillDispatcher {
    fn dispatch(&self, event: KillEvent) {
        let inner = match &event {
            KillEvent::OriginalKillProcessGroup { owner, .. } => Some(Arc::clone(owner)),
            _ => self.inner.upgrade(),
        };
        let Some(inner) = inner else {
            return;
        };
        match event {
            KillEvent::OriginalKillProcessGroup { uid, pid, .. } => {
                native_framework::native_trace_client::trace_begin(
                    native_framework::native_trace_client::TAG_ACTIVITY_MANAGER,
                    Some("killProcessGroup"));
                kill_process_group(uid, pid);
                native_framework::native_trace_client::trace_end(
                    native_framework::native_trace_client::TAG_ACTIVITY_MANAGER);
            },
            KillEvent::ConnectLmkd => inner.connect_lmkd(),
            KillEvent::KillProcessGroup {
                uid,
                pid,
                completion,
            } => {
                native_framework::native_trace_client::trace_begin(
                    native_framework::native_trace_client::TAG_ACTIVITY_MANAGER,
                    Some("killProcessGroup"));
                let status = kill_process_group(uid, pid);
                native_framework::native_trace_client::trace_end(
                    native_framework::native_trace_client::TAG_ACTIVITY_MANAGER);
                let result = if status == 0 || status == ENOSYS {
                    Ok(())
                } else {
                    Err(error_message("killProcessGroup", status))
                };
                if let Some(completion) = completion {
                    *lock_unpoisoned(&completion.result) = Some(result);
                    completion.changed.notify_all();
                }
            }
        }
    }
}

struct ProcessGroupDispatcher {
    inner: Weak<ProcessKernelInner>,
}

impl TypedEventDispatcher<ProcessGroupEvent> for ProcessGroupDispatcher {
    fn dispatch(&self, event: ProcessGroupEvent) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        if event.pid == inner.system_server_pid {
            return;
        }
        let group = match event.scheduling_group {
            SCHED_GROUP_BACKGROUND => THREAD_GROUP_BACKGROUND,
            SCHED_GROUP_TOP_APP | SCHED_GROUP_TOP_APP_BOUND => THREAD_GROUP_TOP_APP,
            SCHED_GROUP_RESTRICTED => THREAD_GROUP_RESTRICTED,
            _ => THREAD_GROUP_DEFAULT,
        };
        // Original OomAdjuster handler: same thread, skip self above, trace around
        // Process.setProcessGroup and catch its concrete native Exception results.
        let tag = native_framework::native_trace_client::TAG_ACTIVITY_MANAGER;
        if native_framework::native_trace_client::is_tag_enabled(tag) {
            native_framework::native_trace_client::trace_begin(tag,
                Some(&format!("setProcessGroup {} to {group}", event.process_name)));
        }
        #[cfg(target_os = "android")]
        let failure = native_framework::native_process_priority::set_process_group(event.pid, group).err();
        #[cfg(not(target_os = "android"))]
        let failure: Option<String> = None; // Existing host harness does not emulate cgroups.
        if let Some(failure) = failure {
            let message = failure.to_string();
            lock_unpoisoned(&inner.diagnostics).push(
                ProcessKernelDiagnostic::SetProcessGroupFailed {
                    pid: event.pid,
                    process_name: event.process_name,
                    scheduling_group: event.scheduling_group,
                    message,
                },
            );
        }
        native_framework::native_trace_client::trace_end(tag);
    }
}

struct ProcessKernelInner {
    #[cfg(target_os = "android")]
    oom_levels: Mutex<Option<Arc<Mutex<super::process_oom::OomLevels>>>>,
    kill_queue: MessageQueue,
    kill_events: Mutex<Option<TypedHandler<KillEvent>>>,
    process_group_events: Mutex<Option<TypedHandler<ProcessGroupEvent>>>,
    lmkd: Mutex<LmkdState>,
    lmkd_changed: Condvar,
    system_server_pid: i32,
    diagnostics: Mutex<Vec<ProcessKernelDiagnostic>>,
}

impl ProcessKernelInner {
    fn schedule_connect(&self, delay_millis: u64) {
        let result = lock_unpoisoned(&self.kill_events)
            .as_ref()
            .ok_or_else(|| "ActivityManager:kill Handler is unavailable".to_owned())
            .and_then(|handler| {
                let options = MessageOptions {
                    what: LMKD_RECONNECT_MSG,
                    ..MessageOptions::default()
                };
                if delay_millis == 0 {
                    handler.send(KillEvent::ConnectLmkd, options)
                } else {
                    handler.send_delayed(KillEvent::ConnectLmkd, delay_millis, options)
                }
                .map_err(|error| error.to_string())
            });
        if result.is_err() {
            lock_unpoisoned(&self.diagnostics).push(ProcessKernelDiagnostic::EventQueueClosed {
                operation: "lmkd reconnect",
            });
        }
    }

    fn connect_lmkd(self: &Arc<Self>) {
        if lock_unpoisoned(&self.lmkd).fd.is_some() {
            return;
        }
        let fd = unsafe { native_activity_manager_lmkd_connect() };
        if fd < 0 {
            let errno = -fd;
            lock_unpoisoned(&self.diagnostics).push(ProcessKernelDiagnostic::LmkdConnectFailed {
                message: error_message("connect lmkd", errno),
            });
            // Host variants intentionally expose ENOSYS and must not create a reconnect loop.
            if errno != ENOSYS {
                self.schedule_connect(LMKD_RECONNECT_DELAY_MILLIS);
            }
            return;
        }
        let weak = Arc::downgrade(self);
        #[cfg(target_os = "android")]
        {
            let levels = lock_unpoisoned(&self.oom_levels).clone();
            let packet = levels.and_then(|levels| {
                let levels = lock_unpoisoned(&levels);
                levels.levels_set.then(|| levels.target_packet())
            });
            if let Some(packet) = packet {
                let status = unsafe { native_activity_manager_lmkd_write_targets(fd, packet.as_ptr()) };
                if status != 0 {
                    unsafe { native_activity_manager_lmkd_close(fd) };
                    lock_unpoisoned(&self.diagnostics).push(ProcessKernelDiagnostic::LmkdConnectFailed {
                        message: error_message("restore lmkd targets", status),
                    });
                    self.schedule_connect(LMKD_RECONNECT_DELAY_MILLIS);
                    return;
                }
            }
        }
        if let Err(error) = self.kill_queue.add_file_descriptor_listener(
            fd,
            FD_EVENT_INPUT | FD_EVENT_ERROR,
            Arc::new(move |ready_fd, events| {
                weak.upgrade()
                    .map(|inner| inner.handle_lmkd_events(ready_fd, events))
                    .unwrap_or(0)
            }),
        ) {
            unsafe { native_activity_manager_lmkd_close(fd) };
            lock_unpoisoned(&self.diagnostics).push(ProcessKernelDiagnostic::LmkdListenerFailed {
                fd,
                message: error.to_string(),
            });
            self.schedule_connect(LMKD_RECONNECT_DELAY_MILLIS);
            return;
        }
        let mut state = lock_unpoisoned(&self.lmkd);
        if state.fd.is_none() {
            state.fd = Some(fd);
            self.lmkd_changed.notify_all();
        } else {
            drop(state);
            self.kill_queue.remove_file_descriptor_listener(fd);
            unsafe { native_activity_manager_lmkd_close(fd) };
        }
    }

    fn handle_lmkd_events(self: &Arc<Self>, fd: i32, events: i32) -> i32 {
        if events & FD_EVENT_INPUT != 0 {
            let size = unsafe { native_activity_manager_lmkd_drain(fd) };
            if size < 0 && -size != EAGAIN {
                self.disconnect_lmkd(fd, error_message("read lmkd", -size), true);
                return 0;
            }
            if size > 0 {
                // Kill/stat subscriptions are consumed by their original ProcessList/D06 owners
                // when those listeners are attached. Until then, never reinterpret the packet.
                lock_unpoisoned(&self.diagnostics)
                    .push(ProcessKernelDiagnostic::LmkdUnexpectedPacket { fd, size });
            }
        }
        if events & FD_EVENT_ERROR != 0 {
            self.disconnect_lmkd(fd, "lmkd socket error".to_owned(), true);
            return 0;
        }
        FD_EVENT_INPUT | FD_EVENT_ERROR
    }

    fn disconnect_lmkd(self: &Arc<Self>, fd: i32, message: String, reconnect: bool) {
        let removed = {
            let mut state = lock_unpoisoned(&self.lmkd);
            if state.fd == Some(fd) {
                state.fd = None;
                self.lmkd_changed.notify_all();
                true
            } else {
                false
            }
        };
        if !removed {
            return;
        }
        self.kill_queue.remove_file_descriptor_listener(fd);
        unsafe { native_activity_manager_lmkd_close(fd) };
        lock_unpoisoned(&self.diagnostics)
            .push(ProcessKernelDiagnostic::LmkdDisconnected { fd, message });
        if reconnect {
            self.schedule_connect(LMKD_RECONNECT_DELAY_MILLIS);
        }
    }

    fn connected_lmkd_fd(&self) -> Result<i32, String> {
        if lock_unpoisoned(&self.lmkd).fd.is_none() {
            self.schedule_connect(0);
        }
        let state = lock_unpoisoned(&self.lmkd);
        if let Some(fd) = state.fd {
            return Ok(fd);
        }
        let (state, _) = self
            .lmkd_changed
            .wait_timeout(state, Duration::from_millis(LMKD_CONNECTION_WAIT_MILLIS))
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state
            .fd
            .ok_or_else(|| "timed out waiting for lmkd connection".to_owned())
    }

    fn set_oom_adj(self: &Arc<Self>, pid: i32, uid: u32, adjustment: i32) -> Result<(), String> {
        if pid <= 0 || adjustment == super::process::UNKNOWN_ADJ {
            return Ok(());
        }
        let fd = self.connected_lmkd_fd()?;
        let status = {
            let state = lock_unpoisoned(&self.lmkd);
            if state.fd != Some(fd) {
                return Err("lmkd reconnected before oom adjustment".to_owned());
            }
            unsafe { native_activity_manager_lmkd_set_oom_adj(fd, pid, uid, adjustment) }
        };
        if status == 0 {
            return Ok(());
        }
        self.disconnect_lmkd(fd, error_message("set lmkd oom adjustment", status), true);
        Err(error_message("set lmkd oom adjustment", status))
    }

    fn remove_from_lmkd(self: &Arc<Self>, pid: i32) -> Result<(), String> {
        if pid <= 0 {
            return Ok(());
        }
        let fd = self.connected_lmkd_fd()?;
        let status = {
            let state = lock_unpoisoned(&self.lmkd);
            if state.fd != Some(fd) {
                return Err("lmkd reconnected before process removal".to_owned());
            }
            unsafe { native_activity_manager_lmkd_remove(fd, pid) }
        };
        if status == 0 {
            return Ok(());
        }
        self.disconnect_lmkd(fd, error_message("remove process from lmkd", status), true);
        Err(error_message("remove process from lmkd", status))
    }
}

impl Drop for ProcessKernelInner {
    fn drop(&mut self) {
        let fd = { lock_unpoisoned(&self.lmkd).fd.take() };
        if let Some(fd) = fd {
            self.kill_queue.remove_file_descriptor_listener(fd);
            unsafe { native_activity_manager_lmkd_close(fd) };
        }
    }
}

#[derive(Clone)]
pub struct ProcessKernelAuthority {
    inner: Arc<ProcessKernelInner>,
}

impl ProcessKernelAuthority {
    pub fn new(
        kill_handler: &Handler,
        kill_queue: MessageQueue,
        oom_adjuster_handler: &Handler,
        system_server_pid: i32,
    ) -> Self {
        let inner = Arc::new(ProcessKernelInner {
            #[cfg(target_os = "android")]
            oom_levels: Mutex::new(None),
            kill_queue,
            kill_events: Mutex::new(None),
            process_group_events: Mutex::new(None),
            lmkd: Mutex::new(LmkdState::default()),
            lmkd_changed: Condvar::new(),
            system_server_pid,
            diagnostics: Mutex::new(Vec::new()),
        });
        *lock_unpoisoned(&inner.kill_events) = Some(kill_handler.typed(Arc::new(KillDispatcher {
            inner: Arc::downgrade(&inner),
        })));
        *lock_unpoisoned(&inner.process_group_events) =
            Some(oom_adjuster_handler.typed(Arc::new(ProcessGroupDispatcher {
                inner: Arc::downgrade(&inner),
            })));
        // ProcessList constructs the LmkdConnection here but Android does not connect until the
        // first writeLmkd call. `connected_lmkd_fd` preserves that lazy first-connect boundary.
        Self { inner }
    }

    #[cfg(target_os = "android")]
    pub(crate) fn attach_oom_levels(&self, levels: Arc<Mutex<super::process_oom::OomLevels>>) {
        *lock_unpoisoned(&self.inner.oom_levels) = Some(levels);
    }

    /// ProcessList.updateOomLevels ignores writeLmkd's Boolean, including a failed connection.
    /// A socket write failure itself does not disconnect; the existing queue listener does that.
    #[cfg(target_os = "android")]
    pub fn write_oom_targets(&self, words: &[i32; 13]) -> bool {
        if self.inner.connected_lmkd_fd().is_err() { return false; }
        let connection = lock_unpoisoned(&self.inner.lmkd);
        let Some(fd) = connection.fd else { return false; };
        unsafe { native_activity_manager_lmkd_write_targets(fd, words.as_ptr()) == 0 }
    }

    pub fn kill_process_group(&self, uid: u32, pid: i32) -> Result<(), String> {
        lock_unpoisoned(&self.inner.kill_events)
            .as_ref()
            .ok_or_else(|| "ActivityManager:kill Handler is unavailable".to_owned())?
            .send(
                KillEvent::KillProcessGroup {
                    uid,
                    pid,
                    completion: None,
                },
                MessageOptions {
                    what: KILL_PROCESS_GROUP_MSG,
                    ..MessageOptions::default()
                },
            )
            .map_err(|error| error.to_string())
    }

    pub fn kill_process_group_synchronously(&self, uid: u32, pid: i32) -> Result<(), String> {
        let completion = Arc::new(ProcessGroupKillCompletion {
            result: Mutex::new(None),
            changed: Condvar::new(),
        });
        lock_unpoisoned(&self.inner.kill_events)
            .as_ref()
            .ok_or_else(|| "ActivityManager:kill Handler is unavailable".to_owned())?
            .send(
                KillEvent::KillProcessGroup {
                    uid,
                    pid,
                    completion: Some(Arc::clone(&completion)),
                },
                MessageOptions {
                    what: KILL_PROCESS_GROUP_MSG,
                    ..MessageOptions::default()
                },
            )
            .map_err(|error| error.to_string())?;

        let deadline = Instant::now() + Duration::from_millis(KILL_PROCESS_GROUP_WAIT_MILLIS);
        let mut result = lock_unpoisoned(&completion.result);
        loop {
            if let Some(result) = result.take() {
                return result;
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(
                    "timed out waiting for ActivityManager:kill process-group cleanup".to_owned(),
                );
            }
            let (guard, timeout) = completion
                .changed
                .wait_timeout(result, deadline - now)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            result = guard;
            if timeout.timed_out() && result.is_none() {
                return Err(
                    "timed out waiting for ActivityManager:kill process-group cleanup".to_owned(),
                );
            }
        }
    }

    pub fn freeze_binder(&self, pid: i32, freeze: bool, timeout_millis: u32)
        -> Result<i32, CallbackFailure> {
        let status = unsafe {
            native_activity_manager_freeze_binder(pid, u8::from(freeze), timeout_millis)
        };
        // Original CachedAppOptimizer JNI throws on exactly this predicate;
        // -EAGAIN is the caller's raw bounded retry result.
        if status != 0 && status != -EAGAIN {
            Err(native_framework::native_throwable_sdk::runtime_exception_message(Some(
                &"Unable to freeze/unfreeze binder".to_utf16_vec())))
        } else { Ok(status) }
    }

    pub fn freeze_uid_cgroup(&self, uid: u32, freeze: bool) -> Result<(), CallbackFailure> {
        #[cfg(target_os = "android")]
        { native_framework::native_process_name::freeze_cgroup_uid(uid as i32, freeze) }
        #[cfg(not(target_os = "android"))]
        { let _ = (uid, freeze); Ok(()) } // Existing host harness, no Android cgroup emulation.
    }

    pub fn remove_process(&self, pid: i32) -> Result<(), String> {
        self.inner.remove_from_lmkd(pid)
    }

    pub fn drain_diagnostics(&self) -> Vec<ProcessKernelDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.inner.diagnostics))
    }
}

impl OomAdjusterKernelSource for ProcessKernelAuthority {
    fn schedule_process_group_for_oom(&self, pid: i32, process_name: &str,
        scheduling_group: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::HandlerError;
        let handler = lock_unpoisoned(&self.inner.process_group_events).clone()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        match handler.send(ProcessGroupEvent { pid, process_name: process_name.to_owned(),
            scheduling_group }, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn set_oom_adj(&self, pid: i32, uid: u32, adjustment: i32) -> Result<(), String> {
        self.inner.set_oom_adj(pid, uid, adjustment)
    }

    fn schedule_process_group(
        &self,
        pid: i32,
        process_name: &str,
        scheduling_group: i32,
    ) -> Result<(), String> {
        lock_unpoisoned(&self.inner.process_group_events)
            .as_ref()
            .ok_or_else(|| "OomAdjuster Handler is unavailable".to_owned())?
            .send(
                ProcessGroupEvent {
                    pid,
                    process_name: process_name.to_owned(),
                    scheduling_group,
                },
                MessageOptions::default(),
            )
            .map_err(|error| error.to_string())
    }
}

impl ProcessKernelSource for ProcessKernelAuthority {
    fn schedule_kill_process_group(&self, uid: u32, pid: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::HandlerError;
        let handler = lock_unpoisoned(&self.inner.kill_events).clone();
        let Some(handler) = handler else {
            native_framework::native_log_output::warning_record(3, "ActivityManager",
                "Asked to kill process group before system bringup!");
            kill_process_group(uid, pid);
            return Ok(());
        };
        match handler.send(KillEvent::OriginalKillProcessGroup {
            owner: Arc::clone(&self.inner), uid, pid },
            MessageOptions { what: KILL_PROCESS_GROUP_MSG, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn kill_process_group(&self, uid: u32, pid: i32) -> Result<(), String> {
        ProcessKernelAuthority::kill_process_group(self, uid, pid)
    }

    fn remove_process_from_lmkd(&self, pid: i32) -> Result<(), String> {
        self.inner.remove_from_lmkd(pid)
    }

    fn kill_process_group_synchronously(&self, uid: u32, pid: i32) -> Result<(), String> {
        ProcessKernelAuthority::kill_process_group_synchronously(self, uid, pid)
    }

    fn freeze_binder(&self, pid: i32, freeze: bool, timeout_millis: u32)
        -> Result<i32, CallbackFailure> {
        ProcessKernelAuthority::freeze_binder(self, pid, freeze, timeout_millis)
    }

    fn freeze_uid_cgroup(&self, uid: u32, freeze: bool) -> Result<(), CallbackFailure> {
        ProcessKernelAuthority::freeze_uid_cgroup(self, uid, freeze)
    }
}

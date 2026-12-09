// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production Native Zygote client for `ProcessList`.
//!
//! The long-lived Native Zygote is the direct parent and sole `waitpid` reaper for every Native
//! application. `ProcessList` retains start sequencing, publication, attach, death and restart;
//! this crate owns only the original Zygote command/exit transport boundary.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_activity_manager_process_launcher;

use crate::native_activity_manager_runtime::process::{
    HostingType, ProcessSpawnRequest, ProcessSpawnResult, ProcessSpawner, ProcessStartError,
    ProcessZygoteExitSink,
};
use native_framework::native_handler_runtime::{
    CallbackFailure, FileDescriptorEventListener, MessageQueue, FD_EVENT_ERROR, FD_EVENT_INPUT,
};
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::fmt;
use std::io;
use std::os::raw::{c_char, c_int};
use std::os::unix::io::{FromRawFd, OwnedFd};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const ERROR_CAPACITY: usize = 256;
const PRIMARY_SOCKET: &str = "native_zygote";
const SECONDARY_SOCKET: &str = "native_zygote_secondary";

const PROCESS_FLAG_PERSISTENT: u32 = 1 << 0;
const PROCESS_FLAG_ISOLATED: u32 = 1 << 1;
const PROCESS_FLAG_SDK_SANDBOX: u32 = 1 << 2;
const PROCESS_FLAG_DEBUGGABLE: u32 = 1 << 3;
const PROCESS_FLAG_PROFILEABLE_FROM_SHELL: u32 = 1 << 4;

extern "C" {
    fn native_string_utf_length(input: *const c_char) -> usize;
    fn native_platform_string_decode(input: *const c_char, output: *mut u16) -> usize;
    fn native_activity_manager_spawn_app_process(
        socket_name: *const c_char,
        runtime_path: *const c_char,
        expected_instruction_set: *const c_char,
        expected_elf_class: c_int,
        process_name: *const c_char,
        package_name: *const c_char,
        uid: u32,
        gids: *const u32,
        gids_count: usize,
        se_info: *const c_char,
        target_sdk_version: c_int,
        mount_external: c_int,
        top_app: c_int,
        start_seq: u64,
        process_flags: u32,
        native_memory_safety_flags: u32,
        out_pid: *mut c_int,
        out_generation: *mut u64,
        error: *mut c_char,
        error_capacity: usize,
        out_failure_stage: *mut i32,
    ) -> c_int;

    fn native_activity_manager_validate_app_process(
        socket_name: *const c_char,
        pid: c_int,
        uid: u32,
        start_seq: u64,
        expected_generation: u64,
        out_generation: *mut u64,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;

    fn native_activity_manager_kill_app_process_generation(
        socket_name: *const c_char,
        pid: c_int,
        uid: u32,
        start_seq: u64,
        generation: u64,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;

    fn native_activity_manager_subscribe_zygote_exits(
        socket_name: *const c_char,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;

    fn native_activity_manager_read_zygote_exit(
        fd: c_int,
        out_pid: *mut c_int,
        out_uid: *mut u32,
        out_start_seq: *mut u64,
        out_generation: *mut u64,
        out_wait_status: *mut c_int,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
}

fn c_string(field: &str, value: &str) -> Result<CString, String> {
    CString::new(value).map_err(|_| format!("{field} contains an embedded NUL byte"))
}

fn bridge_error(operation: &str, status: c_int, buffer: &[u8]) -> String {
    let detail = buffer
        .iter()
        .position(|byte| *byte == 0)
        .and_then(|end| CStr::from_bytes_with_nul(&buffer[..=end]).ok())
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty());
    match detail {
        Some(detail) => format!("{operation}: {detail}"),
        None if status > 0 => format!("{operation}: {}", io::Error::from_raw_os_error(status)),
        None => format!("{operation} failed with status {status}"),
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn fatal_zygote_exit_authority(message: &str) -> ! {
    // Once the direct parent or its sole raw-wait-status stream is lost, this ProcessList can no
    // longer distinguish an old child from PID reuse. Continuing would fabricate death semantics.
    // init must restart the paired Native system_server/Zygote topology instead.
    log::error!("fatal Native Zygote exit authority loss: {message}");
    std::process::abort()
}

type ProcessGenerationKey = (i32, u32, u64);

#[derive(Clone)]
struct ZygoteGeneration {
    socket: CString,
    generation: u64,
}

struct ExitSubscriptionState {
    socket: CString,
    queue: Option<MessageQueue>,
    sink: Option<Arc<dyn ProcessZygoteExitSink>>,
    fd: Option<OwnedFd>,
}

impl ExitSubscriptionState {
    fn new(socket: CString) -> Self {
        Self {
            socket,
            queue: None,
            sink: None,
            fd: None,
        }
    }
}

#[derive(Clone)]
pub struct NativeAppProcessSpawner {
    primary_socket: CString,
    secondary_socket: CString,
    generations: Arc<Mutex<BTreeMap<ProcessGenerationKey, ZygoteGeneration>>>,
    primary_exits: Arc<Mutex<ExitSubscriptionState>>,
    secondary_exits: Arc<Mutex<ExitSubscriptionState>>,
}

impl fmt::Debug for NativeAppProcessSpawner {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NativeAppProcessSpawner")
            .field("primary_socket", &self.primary_socket)
            .field("secondary_socket", &self.secondary_socket)
            .field(
                "tracked_generations",
                &lock_unpoisoned(&self.generations).len(),
            )
            .finish()
    }
}

impl NativeAppProcessSpawner {
    pub fn new(socket_name: &str) -> Result<Self, String> {
        let socket = c_string("Native Zygote socket", socket_name)?;
        Ok(Self {
            primary_socket: socket.clone(),
            secondary_socket: socket.clone(),
            generations: Arc::new(Mutex::new(BTreeMap::new())),
            primary_exits: Arc::new(Mutex::new(ExitSubscriptionState::new(socket.clone()))),
            secondary_exits: Arc::new(Mutex::new(ExitSubscriptionState::new(socket))),
        })
    }

    pub fn platform_default() -> Result<Self, String> {
        let primary = c_string("primary Native Zygote socket", PRIMARY_SOCKET)?;
        let secondary = c_string("secondary Native Zygote socket", SECONDARY_SOCKET)?;
        Ok(Self {
            primary_socket: primary.clone(),
            secondary_socket: secondary.clone(),
            generations: Arc::new(Mutex::new(BTreeMap::new())),
            primary_exits: Arc::new(Mutex::new(ExitSubscriptionState::new(primary))),
            secondary_exits: Arc::new(Mutex::new(ExitSubscriptionState::new(secondary))),
        })
    }

    pub fn attach_exit_source(
        &self,
        queue: &MessageQueue,
        sink: Arc<dyn ProcessZygoteExitSink>,
    ) -> Result<(), String> {
        {
            let mut state = lock_unpoisoned(&self.primary_exits);
            if state.queue.is_some() {
                return Err("Native Zygote exit source is already attached".to_owned());
            }
            state.queue = Some(queue.clone());
            state.sink = Some(sink.clone());
        }
        {
            let mut state = lock_unpoisoned(&self.secondary_exits);
            state.queue = Some(queue.clone());
            state.sink = Some(sink);
        }
        // The current x86_64 product has one real ABI authority. A secondary subscription is
        // established lazily only if Package selects that ABI and its init socket exists.
        ensure_exit_subscription(&self.primary_exits)
    }

    fn socket_for_elf(
        &self,
        elf_class: i32,
    ) -> Result<(&CString, &Arc<Mutex<ExitSubscriptionState>>), String> {
        match elf_class {
            64 => Ok((&self.primary_socket, &self.primary_exits)),
            32 => Ok((&self.secondary_socket, &self.secondary_exits)),
            value => Err(format!("unsupported Package ELF class {value}")),
        }
    }
}

fn ensure_exit_subscription(state: &Arc<Mutex<ExitSubscriptionState>>) -> Result<(), String> {
    let (socket, queue) = {
        let state = lock_unpoisoned(state);
        if state.fd.is_some() {
            return Ok(());
        }
        (
            state.socket.clone(),
            state
                .queue
                .clone()
                .ok_or_else(|| "Native Zygote exit queue is not attached".to_owned())?,
        )
    };
    let mut error = [0_u8; ERROR_CAPACITY];
    let fd = unsafe {
        native_activity_manager_subscribe_zygote_exits(
            socket.as_ptr(),
            error.as_mut_ptr().cast(),
            error.len(),
        )
    };
    if fd < 0 {
        return Err(bridge_error("subscribe Native Zygote exits", -fd, &error));
    }
    // SAFETY: a successful bridge call transfers sole ownership of the subscription fd.
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    let weak: Weak<Mutex<ExitSubscriptionState>> = Arc::downgrade(state);
    queue
        .add_file_descriptor_listener(
            fd,
            FD_EVENT_INPUT,
            Arc::new(ZygoteExitListener { state: weak }),
        )
        .map_err(|error| format!("register Native Zygote exit fd: {error}"))?;
    lock_unpoisoned(state).fd = Some(owned);
    Ok(())
}

struct ZygoteExitListener {
    state: Weak<Mutex<ExitSubscriptionState>>,
}

impl FileDescriptorEventListener for ZygoteExitListener {
    fn on_file_descriptor_events(
        &self,
        ready_fd: i32,
        events: i32,
    ) -> Result<i32, CallbackFailure> {
        let Some(state) = self.state.upgrade() else {
        return Ok(0);
    };
        if events & FD_EVENT_ERROR != 0 {
            fatal_zygote_exit_authority("exit subscription reported a Looper fd error");
        }
        loop {
            let mut pid = 0;
            let mut uid = 0;
            let mut start_seq = 0;
            let mut generation = 0;
            let mut wait_status = 0;
            let mut error = [0_u8; ERROR_CAPACITY];
            let status = unsafe {
                native_activity_manager_read_zygote_exit(
                    ready_fd,
                    &mut pid,
                    &mut uid,
                    &mut start_seq,
                    &mut generation,
                    &mut wait_status,
                    error.as_mut_ptr().cast(),
                    error.len(),
                )
            };
            if status == libc::EAGAIN {
                return Ok(FD_EVENT_INPUT);
            }
            if status != 0 {
                fatal_zygote_exit_authority(&bridge_error(
                    "read Native Zygote exit",
                    status,
                    &error,
                ));
            }
            let sink = lock_unpoisoned(&state).sink.clone().unwrap_or_else(|| {
                fatal_zygote_exit_authority("exit subscription lost its ProcessList sink")
            });
            sink.process_exited(pid, uid, start_seq, generation, wait_status)?;
        }
    }
}

impl ProcessSpawner for NativeAppProcessSpawner {
    fn spawn(&self, request: &ProcessSpawnRequest) -> Result<ProcessSpawnResult, ProcessStartError> {
        if request.spec.target_sdk_version < 0 || !(0..=4).contains(&request.spec.mount_external) {
            return Err(ProcessStartError::NativeSpawnFailed(
                "invalid Native Zygote process start values".to_owned()));
        }
        let elf_class = request.spec.target_elf_class();
        let (socket, exit_state) = self.socket_for_elf(elf_class)
            .map_err(ProcessStartError::NativeSpawnFailed)?;
        ensure_exit_subscription(exit_state).map_err(ProcessStartError::NativeSpawnFailed)?;
        let process_name = c_string("process name", &request.spec.key.process_name)
            .map_err(ProcessStartError::NativeSpawnFailed)?;
        let package_name = c_string("package name", &request.spec.package_name)
            .map_err(ProcessStartError::NativeSpawnFailed)?;
        let runtime_path = c_string("Native app runtime path", &request.spec.runtime_path)
            .map_err(ProcessStartError::NativeSpawnFailed)?;
        let se_info = c_string("SELinux seInfo", &request.spec.se_info)
            .map_err(ProcessStartError::NativeSpawnFailed)?;
        let instruction_set = c_string(
            "Package-selected instruction set",
            request.spec.target_instruction_set.instruction_set(),
        ).map_err(ProcessStartError::NativeSpawnFailed)?;
        let mut process_flags = 0;
        if request.spec.persistent {
            process_flags |= PROCESS_FLAG_PERSISTENT;
        }
        if request.spec.isolated {
            process_flags |= PROCESS_FLAG_ISOLATED;
        }
        if request.spec.sdk_sandbox {
            process_flags |= PROCESS_FLAG_SDK_SANDBOX;
        }
        if request.spec.debuggable {
            process_flags |= PROCESS_FLAG_DEBUGGABLE;
        }
        if request.spec.profileable_from_shell {
            process_flags |= PROCESS_FLAG_PROFILEABLE_FROM_SHELL;
        }
        let mut pid = 0;
        let mut generation = 0;
        let mut error = [0_u8; ERROR_CAPACITY];
        let mut failure_stage = 0i32;
        let status = unsafe {
            native_activity_manager_spawn_app_process(
                socket.as_ptr(),
                runtime_path.as_ptr(),
                instruction_set.as_ptr(),
                elf_class,
                process_name.as_ptr(),
                package_name.as_ptr(),
                request.spec.start_uid,
                request.spec.gids.as_ptr(),
                request.spec.gids.len(),
                se_info.as_ptr(),
                request.spec.target_sdk_version,
                request.spec.mount_external,
                i32::from(matches!(
                    request.hosting.hosting_type,
                    HostingType::TopActivity | HostingType::NextTopActivity
                )),
                request.start_seq,
                process_flags,
                request.spec.native_memory_safety_flags,
                &mut pid,
                &mut generation,
                error.as_mut_ptr().cast(),
                error.len(),
                &mut failure_stage,
            )
        };
        if status != 0 {
            let failure = match failure_stage {
                1..=3 => {
                    // Same modified-UTF decoder as JNI NewStringUTF. The producer
                    // emitted this nul-terminated syscall message into the bounded buffer.
                    let mut units = vec![0; unsafe { native_string_utf_length(error.as_ptr().cast()) }];
                    let used = unsafe { native_platform_string_decode(error.as_ptr().cast(), units.as_mut_ptr()) };
                    units.truncate(used);
                    let io = native_framework::native_throwable_sdk::io_message(Some(&units));
                    if failure_stage == 1 {
                        native_framework::native_zygote_process::start_failed_connect(io)
                    } else { native_framework::native_zygote_process::start_failed_io(io) }
                }
                4 => native_framework::native_zygote_process::start_failed_fork(),
                5 => native_framework::native_zygote_process::start_failed_io(
                    native_framework::native_throwable_sdk::eof_failure()),
                6 => native_framework::native_zygote_process::start_failed_socket_create(status),
                _ => return Err(ProcessStartError::NativeSpawnFailed(bridge_error(
                    "Native Zygote app-process launch", status, &error))),
            };
            return Err(ProcessStartError::SpawnFailed(failure));
        }
        if pid <= 0 || generation == 0 {
            return Err(ProcessStartError::NativeSpawnFailed(
                "Native Zygote returned an invalid child generation".to_owned()));
        }
        let key = (pid, request.spec.start_uid, request.start_seq);
        lock_unpoisoned(&self.generations).insert(
            key,
            ZygoteGeneration {
                socket: socket.clone(),
                generation,
            },
        );
        Ok(ProcessSpawnResult {
            pid,
            using_wrapper: false,
        })
    }

    fn kill(&self, pid: i32, uid: u32, _reason: &str) -> Result<(), String> {
        Err(format!(
            "refusing generationless Native Zygote signal pid={pid} uid={uid}"
        ))
    }

    fn pin_generation(&self, pid: i32, uid: u32, start_seq: u64) -> Result<(), String> {
        if pid <= 0 || start_seq == 0 {
            return Err("invalid Native Zygote generation identity".to_owned());
        }
        let key = (pid, uid, start_seq);
        let known = lock_unpoisoned(&self.generations).get(&key).cloned();
        let candidates: Vec<(CString, u64)> = known.map_or_else(
            || {
                vec![
                    (self.primary_socket.clone(), 0),
                    (self.secondary_socket.clone(), 0),
                ]
            },
            |known| vec![(known.socket, known.generation)],
        );
        let mut last_error = String::new();
        for (socket, expected) in candidates {
            let mut generation = 0;
            let mut error = [0_u8; ERROR_CAPACITY];
            let status = unsafe {
                native_activity_manager_validate_app_process(
                    socket.as_ptr(),
                    pid,
                    uid,
                    start_seq,
                    expected,
                    &mut generation,
                    error.as_mut_ptr().cast(),
                    error.len(),
                )
            };
            if status == 0 {
                lock_unpoisoned(&self.generations)
                    .insert(key, ZygoteGeneration { socket, generation });
                return Ok(());
            }
            last_error = bridge_error("validate Native Zygote generation", status, &error);
        }
        Err(last_error)
    }

    fn kill_generation(
        &self,
        pid: i32,
        uid: u32,
        start_seq: u64,
        reason: &str,
    ) -> Result<(), String> {
        let key = (pid, uid, start_seq);
        let known = lock_unpoisoned(&self.generations).remove(&key);
        let (socket, generation) = known
            .map(|known| (known.socket, known.generation))
            .unwrap_or_else(|| (self.primary_socket.clone(), 0));
        let mut error = [0_u8; ERROR_CAPACITY];
        let status = unsafe {
            native_activity_manager_kill_app_process_generation(
                socket.as_ptr(),
                pid,
                uid,
                start_seq,
                generation,
                error.as_mut_ptr().cast(),
                error.len(),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(format!(
                "{} ({reason})",
                bridge_error("kill Native Zygote generation", status, &error)
            ))
        }
    }

    fn release_generation(&self, pid: i32, uid: u32, start_seq: u64) {
        lock_unpoisoned(&self.generations).remove(&(pid, uid, start_seq));
    }
}

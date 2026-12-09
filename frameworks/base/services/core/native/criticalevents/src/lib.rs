// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native CriticalEventLog owner for the AMS startup and RuntimeInit crash path.
//! The original schema, twenty-entry ring and CriticalEventLogIO Handler remain here.
//! Watchdog producers share the same ring and delayed persistence as crash events; text trace
//! output remains a separate consumer of this owner.

#[cfg(not(native_services_image))]
extern crate self as native_critical_event_log;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_critical_event_log_proto::critical_event_log::{
    CriticalEventLogStorageProto, CriticalEventProto, CriticalEventProto_AppNotResponding, CriticalEventProto_HalfWatchdog,
    CriticalEventProto_JavaCrash, CriticalEventProto_Watchdog,
    CriticalEventProto_oneof_event as Event,
};
use native_framework::native_handler_runtime::{
    CallbackFailure, CallbackToken, HandlerThread, MessageOptions, TypedEventDispatcher, TypedHandler, THREAD_PRIORITY_DEFAULT,
};
use protobuf::{Clear, Message};
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::io::IntoRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

mod trace_text;

/// Original critical-event process classification, independent of implementation language.
pub use native_critical_event_log_proto::critical_event_log::CriticalEventProto_ProcessClass as ProcessClass;

const TAG: &str = "CriticalEventLog";
const CAPACITY: usize = 20;
const SAVE_INTERVAL_MS: i64 = 2_000;
const TRACE_WINDOW_MS: i64 = 5 * 60 * 1_000;
static INSTANCE: Mutex<Option<Arc<CriticalEventLog>>> = Mutex::new(None);

#[cfg(test)]
mod tests;

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}

fn wall_time_ms() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(time) => time.as_millis() as i64,
        Err(error) => -(error.duration().as_millis() as i64),
    }
}

enum Task {
    Load,
    Save,
}

fn parse_storage(bytes: &[u8]) -> protobuf::ProtobufResult<CriticalEventLogStorageProto> {
    let mut input = protobuf::CodedInputStream::from_bytes(bytes);
    input.set_recursion_limit(64);
    input.set_replace_invalid_utf8(true);
    let log = CriticalEventLogStorageProto::parse_from(&mut input)?;
    input.check_eof()?;
    Ok(log)
}

// The original nano messages discard unknown fields and omit default-valued scalars when
// writing. Preserve that behavior instead of persisting protobuf-rust's presence/unknown state.
fn normalize_event(mut event: CriticalEventProto) -> CriticalEventProto {
    macro_rules! omit {
        ($value:expr, $get:ident, $clear:ident, $default:expr) => {
            if $value.$get() == $default {
                $value.$clear();
            }
        };
    }
    event.unknown_fields.clear();
    omit!(event, get_timestamp_ms, clear_timestamp_ms, 0);
    match event.event.as_mut() {
        Some(Event::watchdog(value)) => {
            value.unknown_fields.clear();
            omit!(value, get_subject, clear_subject, "");
            omit!(value, get_uuid, clear_uuid, "");
        }
        Some(Event::half_watchdog(value)) => {
            value.unknown_fields.clear();
            omit!(value, get_subject, clear_subject, "");
        }
        Some(Event::anr(value)) => {
            value.unknown_fields.clear();
            omit!(value, get_subject, clear_subject, "");
            omit!(value, get_process, clear_process, "");
            omit!(value, get_pid, clear_pid, 0);
            omit!(value, get_uid, clear_uid, 0);
            omit!(
                value,
                get_process_class,
                clear_process_class,
                ProcessClass::PROCESS_CLASS_UNKNOWN
            );
        }
        Some(Event::java_crash(value)) => {
            value.unknown_fields.clear();
            omit!(value, get_exception_class, clear_exception_class, "");
            omit!(value, get_process, clear_process, "");
            omit!(value, get_pid, clear_pid, 0);
            omit!(value, get_uid, clear_uid, 0);
            omit!(
                value,
                get_process_class,
                clear_process_class,
                ProcessClass::PROCESS_CLASS_UNKNOWN
            );
        }
        Some(Event::native_crash(value)) => {
            value.unknown_fields.clear();
            omit!(value, get_process, clear_process, "");
            omit!(value, get_pid, clear_pid, 0);
            omit!(value, get_uid, clear_uid, 0);
            omit!(
                value,
                get_process_class,
                clear_process_class,
                ProcessClass::PROCESS_CLASS_UNKNOWN
            );
        }
        None => {}
    }
    event
}

// Original ring event fields. ANR subject has one UTF-16 representation;
// generated proto strings are temporary serialization projections, never a side map.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum StoredEvent {Proto(CriticalEventProto),Anr(AnrEvent)}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AnrEvent {
    pub(crate) timestamp_ms:i64,
    pub(crate) subject:Vec<u16>,
    pub(crate) process:String,
    pub(crate) pid:i32,
    pub(crate) uid:i32,
    pub(crate) class:ProcessClass,
}
impl StoredEvent {
    fn from_proto(event:CriticalEventProto)->Self {
        let event=normalize_event(event);
        if let Some(Event::anr(value))=&event.event {
            Self::Anr(AnrEvent {timestamp_ms:event.get_timestamp_ms(),
                subject:value.get_subject().to_utf16_vec(),
                process:value.get_process().to_owned(),pid:value.get_pid(),
                uid:value.get_uid(),class:value.get_process_class()})
        } else {Self::Proto(event)}
    }
    pub(crate) fn get_timestamp_ms(&self)->i64 {
        match self {Self::Proto(value)=>value.get_timestamp_ms(),Self::Anr(value)=>value.timestamp_ms}
    }
    fn validate_nano_size(&self)->Result<(),CallbackFailure> {
        if let Self::Anr(value)=self {
            // Nano size computation precedes the output allocation and retains
            // UTF-16 indices. No escaped/truncated trace copy is read here.
            let mut index=0;
            for decoded in char::decode_utf16(value.subject.iter().copied()) {
                match decoded {
                    Ok(value)=>index+=value.len_utf16(),
                    Err(_)=>return Err(native_framework::native_throwable_sdk::illegal_argument_message(
                        Some(&format!("Unpaired surrogate at index {index}").to_utf16_vec()))),
                }
            }
        }
        Ok(())
    }
    // ALL canonical events must pass the original size phase before any
    // temporary UTF-8 projection/output buffer is allocated.
    fn serialized_proto(&self)->CriticalEventProto {
        match self {
            Self::Proto(value)=>value.clone(),
            Self::Anr(value)=>{
                let mut anr=CriticalEventProto_AppNotResponding::new();
                anr.set_subject(String::from_utf16(&value.subject)
                    .expect("immutable canonical subject passed Nano size validation"));
                anr.set_process(value.process.clone());anr.set_pid(value.pid);
                anr.set_uid(value.uid);anr.set_process_class(value.class);
                let mut event=CriticalEventProto::new();event.set_timestamp_ms(value.timestamp_ms);
                event.set_anr(anr);normalize_event(event)
            },
        }
    }
}

struct State {
    path: PathBuf,
    events: Mutex<VecDeque<StoredEvent>>,
    last_save_attempt_ms: AtomicI64,
}

impl State {
    fn append(&self, event: CriticalEventProto) {self.append_stored(StoredEvent::from_proto(event));}
    fn append_stored(&self,event:StoredEvent) {
        let mut events=lock(&self.events);
        if events.len()==CAPACITY {events.pop_front();}
        events.push_back(event);
    }

    fn load(&self) {
        if !self.path.exists() {
            native_framework::native_log_output::info(
                native_framework::native_log_output::SYSTEM,
                TAG,
                "No log found, returning empty log proto.",
            );
            return;
        }
        let result = fs::read(&self.path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| parse_storage(&bytes).map_err(|error| error.to_string()));
        match result {
            Ok(log) => {
                // Original loader appends individually. A concurrently logged event is not
                // replaced by a whole-file snapshot, nor is loading a readiness barrier.
                for event in log.events {
                    self.append(event);
                }
            }
            Err(error) => {
                native_framework::native_log_output::error(
                    native_framework::native_log_output::SYSTEM,
                    TAG,
                    &format!("Error reading log from disk.\n{error}"),
                );
            }
        }
    }

    fn save(&self) -> Result<(),CallbackFailure> {
        self.last_save_attempt_ms
            .store(wall_time_ms(), Ordering::Relaxed);
        let directory = self.path.parent().expect("log path has parent");
        if !directory.exists() && fs::create_dir(directory).is_err() {
            native_framework::native_log_output::error(
                native_framework::native_log_output::SYSTEM,
                TAG,
                &format!("Error creating log directory: {}", directory.display()),
            );
            return Ok(());
        }
        if !self.path.exists() {
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&self.path)
            {
                Ok(file) => {
                    drop(file);
                }
                // File.createNewFile returns false if another caller created it meanwhile.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => {
                    native_framework::native_log_output::error(
                        native_framework::native_log_output::SYSTEM,
                        TAG,
                        &format!("Error creating log file\n{error}"),
                    );
                    return Ok(());
                }
            }
        }
        let events=lock(&self.events).iter().cloned().collect::<Vec<_>>();
        for event in &events {event.validate_nano_size()?;}
        let mut log=CriticalEventLogStorageProto::new();
        log.events=events.iter().map(StoredEvent::serialized_proto).collect();
        let bytes=log.write_to_bytes().map_err(CallbackFailure::new)?;
        // This owner uses an ordinary truncating FileOutputStream, not an atomic/journaled file.
        let result = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&self.path)
            .and_then(|mut file| {
                let write = file.write_all(&bytes);
                let fd = file.into_raw_fd();
                extern "C" {
                    fn close(fd: i32) -> i32;
                }
                let closed = if unsafe { close(fd) } == 0 {
                    Ok(())
                } else {
                    Err(io::Error::last_os_error())
                };
                write.and(closed)
            });
        if let Err(error) = result {
            native_framework::native_log_output::error(
                native_framework::native_log_output::SYSTEM,
                TAG,
                &format!("Error saving log to disk.\n{error}"),
            );
        }
        Ok(())
    }
}

struct Dispatcher {target:Arc<State>}
impl TypedEventDispatcher<Task> for Dispatcher {
    fn dispatch(&self,_task:Task) {unreachable!("CriticalEventLogIO uses fallible dispatch")}
    fn try_dispatch(&self,task:Task)->Result<(),CallbackFailure> {
        match task {Task::Load=>{self.target.load();Ok(())},Task::Save=>self.target.save()}
    }
}

/// One original process singleton; its only worker is the AOSP CriticalEventLogIO thread.
pub struct CriticalEventLog {
    state: Arc<State>,
    tasks: TypedHandler<Task>,
    save_callback: CallbackToken,
    _thread: HandlerThread,
}

impl CriticalEventLog {
    /// Initializes/reuses the same owner, without waiting for queued disk loading.
    pub fn process_shared() -> io::Result<Arc<Self>> {
        let mut instance = lock(&INSTANCE);
        if let Some(owner) = &*instance {
            return Ok(Arc::clone(owner));
        }
        let owner = Arc::new(Self::new(Path::new("/data/misc/critical-events"))?);
        *instance = Some(Arc::clone(&owner));
        Ok(owner)
    }

    /// API-34 logLinesForSystemServerTraceFile. Capture the ring before the caller logs this
    /// timeout; system_server is never subject to the DATA_APP-only sanitizer.
    pub fn log_lines_for_system_server_trace_file(&self) -> String {
        let now = wall_time_ms();
        let events = lock(&self.state.events).iter().cloned().collect::<Vec<_>>();
        trace_text::system_server_lines(&events, now, TRACE_WINDOW_MS, CAPACITY)
    }

    fn new(directory: &Path) -> io::Result<Self> {
        let state = Arc::new(State {
            path: directory.join("critical_event_log.pb"),
            events: Mutex::new(VecDeque::with_capacity(CAPACITY)),
            last_save_attempt_ms: AtomicI64::new(0),
        });
        let thread = HandlerThread::start("CriticalEventLogIO", THREAD_PRIORITY_DEFAULT)?;
        let tasks = thread.create_handler(false,false)
            .typed(Arc::new(Dispatcher{target:state.clone()}));
        // AOSP ignores the load post result; there is no synchronous fallback load.
        let _ = tasks.send(Task::Load, MessageOptions::default());
        Ok(Self {
            state,
            tasks,
            save_callback: CallbackToken::new(),
            _thread: thread,
        })
    }

    /// Original APP/system trace snapshot. Only other DATA_APP event details are
    /// sanitized; the ring itself and its persistent events are never mutated.
    pub fn log_lines_for_trace_file(&self, class: ProcessClass, process: &str, uid: i32) -> String {
        let now = wall_time_ms();
        let events = lock(&self.state.events).iter().cloned().collect::<Vec<_>>();
        trace_text::trace_lines(&events, now, TRACE_WINDOW_MS, CAPACITY, class, process, uid)
    }

    /// Original CriticalEventLog.logAnr, on the same ring/IO Handler as Watchdog/crashes.
    pub fn log_anr(&self, subject: &[u16], class: ProcessClass, process: &str, uid: i32, pid: i32) {
        let mut event=AnrEvent {timestamp_ms:0,subject:subject.to_vec(),
            process:process.to_owned(),pid,uid,class};
        event.timestamp_ms=wall_time_ms();
        self.state.append_stored(StoredEvent::Anr(event));
        self.schedule_save();
    }

    /// Records an uncaught language-level failure on the original crash event branch.
    /// The diagnostic name describes the real Native error, never a fabricated Java class.
    pub fn log_crash(
        &self,
        error_name: &str,
        class: ProcessClass,
        process: &str,
        uid: i32,
        pid: i32,
    ) {
        let mut crash = CriticalEventProto_JavaCrash::new();
        crash.set_exception_class(error_name.to_owned());
        crash.set_process_class(class);
        crash.set_process(process.to_owned());
        crash.set_uid(uid);
        crash.set_pid(pid);
        let mut event = CriticalEventProto::new();
        event.set_java_crash(crash);
        self.log_event(event);
    }

    /// Original CriticalEventLog.logHalfWatchdog producer. A half timeout is not a full
    /// watchdog event and carries no UUID.
    pub fn log_half_watchdog(&self, subject: &str) {
        let mut half = CriticalEventProto_HalfWatchdog::new();
        half.set_subject(subject.to_owned());
        let mut event = CriticalEventProto::new();
        event.set_half_watchdog(half);
        self.log_event(event);
    }

    /// Original CriticalEventLog.logWatchdog producer. The caller supplies the one trace error
    /// ID used for this timeout's trace and DropBox report; this owner does not generate another.
    pub fn log_watchdog(&self, subject: &str, error_id: &str) {
        let mut watchdog = CriticalEventProto_Watchdog::new();
        watchdog.set_subject(subject.to_owned());
        watchdog.set_uuid(error_id.to_owned());
        let mut event = CriticalEventProto::new();
        event.set_watchdog(watchdog);
        self.log_event(event);
    }

    fn log_event(&self, mut event: CriticalEventProto) {
        event.set_timestamp_ms(wall_time_ms());
        self.state.append(event);
        self.schedule_save();
    }
    fn schedule_save(&self) {
        if self.tasks.handler().has_callback(self.save_callback, None) {
            return;
        }
        let delay = self
            .state
            .last_save_attempt_ms
            .load(Ordering::Relaxed)
            .wrapping_add(SAVE_INTERVAL_MS)
            .wrapping_sub(wall_time_ms())
            .max(0) as u64;
        // The original hasCallbacks/post pair is not made atomic with the ring append.
        if self
            .tasks
            .send_delayed(
                Task::Save,
                delay,
                MessageOptions {
                    callback_token: Some(self.save_callback),
                    ..MessageOptions::default()
                },
            )
            .is_err()
        {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG, "Error scheduling save");
        }
    }
}

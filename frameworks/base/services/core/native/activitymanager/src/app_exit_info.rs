// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 `AppExitInfoTracker` authority for AMS-owned process kills.
//!
//! This slice deliberately owns only exit-info state. ProcessList supplies an immutable snapshot
//! of the exact PID/UID/start-sequence generation and AMS supplies the reason/subreason at its
//! existing kill decision point. Package removal remains an event producer and never stores a
//! second copy of this state.

#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::native_crash_listener::{NativeCrashListenerCrashReport, NativeCrashListenerEventType};
use super::process::{
    ProcessListRecoverableNativeCrashExitInfoFacts, ProcessListZygoteSigChldEvent,
    ProcessRecordReportReference, ProcessAnrReference,
};
use native_framework::native_atomic_file::{
    fail_atomic_write, finish_atomic_write, open_atomic_read, start_atomic_write,
};
use native_file_path_client::{FilePath, QueryError as FileQueryError};
use native_framework::native_handler_runtime::{
    uptime_millis, CallbackToken, Handler, MessageOptions, ObjectToken, TypedEventDispatcher,
    TypedHandler,
};
use native_framework::native_proto_input::{Error as ProtoInputError, Input as ProtoInput,
    StreamSource as ProtoStreamSource};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

pub const REASON_ANR: i32 = 6;
pub const REASON_CRASH: i32 = 4;
pub const REASON_CRASH_NATIVE: i32 = 5;
pub const REASON_OTHER: i32 = 13;
pub const REASON_USER_REQUESTED: i32 = 10;
pub const REASON_UNKNOWN: i32 = 0;
pub const REASON_EXIT_SELF: i32 = 1;
pub const REASON_SIGNALED: i32 = 2;
pub const SUBREASON_UNKNOWN: i32 = 0;
pub const SUBREASON_UNDELIVERED_BROADCAST: i32 = 26;
pub const SUBREASON_INVALID_START: i32 = 13;
pub const USER_ALL: i32 = -1;
pub const USER_CURRENT: i32 = -2;

const PER_USER_RANGE: u32 = 100_000;
const FIRST_SDK_SANDBOX_APP_ID: u32 = 20_000;
const LAST_SDK_SANDBOX_APP_ID: u32 = 29_999;
const FIRST_APP_ZYGOTE_ISOLATED_APP_ID: u32 = 90_000;
const LAST_ISOLATED_APP_ID: u32 = 99_999;
const APP_EXIT_INFO_PERSIST_INTERVAL_MILLIS: u64 = 30 * 60 * 1_000;
// API-34 `AppExitInfoExternalSource.APP_EXIT_INFO_FRESHNESS_MS`.
const APP_EXIT_INFO_FRESHNESS_MILLIS: i64 = 300 * 1_000;
const APP_EXIT_STORE_DIR: &str = "procexitstore";
const APP_EXIT_INFO_FILE: &str = "procexitinfo";
const APP_TRACE_FILE_SUFFIX: &str = ".gz";
const ANR_FILE_PREFIX: &str = "anr_";
const NATIVE_CRASH_EXCEPTION_CLASS: &str = "Native crash";

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn current_time_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn is_fresh_exit_record(timestamp_millis: i64) -> bool {
    timestamp_millis.saturating_add(APP_EXIT_INFO_FRESHNESS_MILLIS) >= current_time_millis()
}

fn user_id(uid: u32) -> u32 {
    uid / PER_USER_RANGE
}

fn app_id(uid: u32) -> u32 {
    uid % PER_USER_RANGE
}

fn is_isolated_uid(uid: u32) -> bool {
    (FIRST_APP_ZYGOTE_ISOLATED_APP_ID..=LAST_ISOLATED_APP_ID).contains(&app_id(uid))
}

fn is_sdk_sandbox_uid(uid: u32) -> bool {
    (FIRST_SDK_SANDBOX_APP_ID..=LAST_SDK_SANDBOX_APP_ID).contains(&app_id(uid))
}

/// AtomicFile paths owned by `AppExitInfoTracker` below `/data/system`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppExitInfoFiles {
    base: PathBuf,
}

enum RestoreError {
    Path(io::Error),
    Query(FileQueryError),
    Uncaught(io::Error),
    Original(native_framework::native_handler_runtime::CallbackFailure),
}

impl AppExitInfoFiles {
    pub fn for_data_root(data_root: impl AsRef<Path>) -> Self {
        Self {
            base: data_root
                .as_ref()
                .join("system")
                .join(APP_EXIT_STORE_DIR)
                .join(APP_EXIT_INFO_FILE),
        }
    }

    pub fn new(base: impl Into<PathBuf>) -> Self {
        Self { base: base.into() }
    }

    pub fn base_path(&self) -> &Path {
        &self.base
    }

    fn can_read(&self) -> Result<bool, RestoreError> {
        // File.canRead checks the base path before AtomicFile.openRead. In particular, a
        // readable backup beside an absent base must not make this recovery entry run.
        FilePath::from_native_path(&self.base).map_err(RestoreError::Path)?
            .can_read().map_err(RestoreError::Query)
    }

    /// Test-only AtomicFile readback; production restore decodes the open stream directly.
    #[cfg(test)]
    fn read_for_restore(&self) -> (Vec<u8>, Option<io::Error>) {
        let mut input = match open_atomic_read(&self.base) {
            Ok(input) => input,
            Err(error) => return (Vec::new(), Some(error)),
        };
        let mut bytes = Vec::new();
        let mut chunk = [0; 8192];
        loop {
            match input.read(&mut chunk) {
                Ok(0) => return (bytes, None),
                Ok(count) => bytes.extend_from_slice(&chunk[..count]),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return (bytes, Some(error)),
            }
        }
    }

    #[cfg(test)]
    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        let (mut output, _) = start_atomic_write(&self.base)?;
        if let Err(error) = output.write_all(bytes) {
            if native_atomic_file::is_io_error(&error) { fail_atomic_write(&self.base, &output)?; }
            return Err(error);
        }
        finish_atomic_write(&self.base, &output)
    }

    fn prune_orphan_traces(&self, state: &TrackerState) -> io::Result<()> {
        let Some(directory) = self.base.parent() else {
            return Ok(());
        };
        let mut owners = BTreeSet::new();
        for users in state.packages.values() {
            for container in users.values() {
                for record in container
                    .records
                    .values()
                    .chain(container.recoverable_crashes.values())
                {
                    if let Some(name) = record
                        .trace_file
                        .as_deref()
                        .and_then(Path::file_name)
                        .and_then(|name| name.to_str())
                    {
                        owners.insert(name.to_owned());
                    }
                }
            }
        }
        for pids in state.active_app_traces.values() {
            for file in pids.values() {
                if let Ok(name) = String::from_utf16(file.name()) { owners.insert(name); }
            }
        }
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if name.starts_with(ANR_FILE_PREFIX)
                && name.ends_with(APP_TRACE_FILE_SUFFIX)
                && !owners.contains(name)
            {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(())
    }
}

/// Native value form of the API-34 `ApplicationExitInfo` fields retained by this slice.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationExitRecord {
    pub pid: i32,
    pub real_uid: u32,
    pub package_uid: u32,
    pub defining_uid: u32,
    pub process_name: Option<String>,
    /// Transient ApplicationExitInfo.mPackageName, not persisted by its API-34 proto.
    pub package_name: Option<String>,
    pub connection_group: i32,
    pub reason: i32,
    pub subreason: i32,
    pub status: i32,
    pub importance: i32,
    pub pss_kib: i64,
    pub rss_kib: i64,
    pub timestamp_millis: i64,
    pub description: Option<Vec<u16>>,
    pub process_state_summary: Option<Vec<u8>>,
    /// Process-local generation discriminator. Neither Parcel nor the API-34 proto persists it;
    /// restored records have no current ProcessList generation and retain zero here.
    pub start_seq: u64,
    trace_file: Option<PathBuf>,
}

impl ApplicationExitRecord {
    pub fn user_id(&self) -> u32 {
        user_id(self.real_uid)
    }
}

/// Exact ProcessList snapshot plus the AMS-owned API-34 kill classification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppExitInfoKill {
    pub pid: i32,
    pub real_uid: u32,
    pub package_uid: u32,
    pub defining_uid: u32,
    pub start_seq: u64,
    pub process_name: String,
    pub package_name: String,
    pub package_list: Vec<String>,
    pub user_id: u32,
    pub subreason: i32,
    pub status: i32,
    pub timestamp_millis: i64,
    pub description: Option<Vec<u16>>,
    pub connection_group: i32,
    pub importance: i32,
    pub pss_kib: i64,
    pub rss_kib: i64,
}

impl AppExitInfoKill {
    fn validate(&self) -> Result<(), AppExitInfoError> {
        self.validate_pid(false)
    }

    fn validate_pid(&self, allow_zero_pid: bool) -> Result<(), AppExitInfoError> {
        if self.pid < 0 || (!allow_zero_pid && self.pid == 0) {
            return Err(AppExitInfoError::InvalidEvent(format!(
                "invalid process PID {}",
                self.pid
            )));
        }
        if self.start_seq == 0 {
            return Err(AppExitInfoError::InvalidEvent(
                "process start sequence must be nonzero".to_owned(),
            ));
        }
        if self.package_name.is_empty() || self.process_name.is_empty() {
            return Err(AppExitInfoError::InvalidEvent(
                "package and process names must be nonempty".to_owned(),
            ));
        }
        if user_id(self.real_uid) != self.user_id || user_id(self.package_uid) != self.user_id {
            return Err(AppExitInfoError::InvalidEvent(format!(
                "UID/user mismatch for real UID {}, package UID {}, user {}",
                self.real_uid, self.package_uid, self.user_id
            )));
        }
        if self.timestamp_millis < 0 || self.pss_kib < 0 || self.rss_kib < 0 {
            return Err(AppExitInfoError::InvalidEvent(
                "timestamp and memory samples must be nonnegative".to_owned(),
            ));
        }
        if self.subreason < 0 || self.status < 0 {
            return Err(AppExitInfoError::InvalidEvent(
                "subreason and exit status must be nonnegative".to_owned(),
            ));
        }
        if self.real_uid > i32::MAX as u32
            || self.package_uid > i32::MAX as u32
            || self.defining_uid > i32::MAX as u32
        {
            return Err(AppExitInfoError::InvalidEvent(
                "Android UID exceeds the signed API-34 range".to_owned(),
            ));
        }
        if self.package_list.iter().any(String::is_empty) {
            return Err(AppExitInfoError::InvalidEvent(
                "package list contains an empty package".to_owned(),
            ));
        }
        Ok(())
    }

    fn packages(&self) -> BTreeSet<String> {
        let mut packages = self.package_list.iter().cloned().collect::<BTreeSet<_>>();
        packages.insert(self.package_name.clone());
        packages
    }

    fn record(&self) -> ApplicationExitRecord {
        self.record_with_reason(REASON_OTHER)
    }

    fn process_death_record(&self) -> ApplicationExitRecord {
        self.record_with_reason(REASON_UNKNOWN)
    }

    /// The reason is private to AppExitInfoTracker's typed input conversion.  Producers never
    /// pass an unstructured reason integer into this owner.
    fn record_with_reason(&self, reason: i32) -> ApplicationExitRecord {
        ApplicationExitRecord {
            pid: self.pid,
            real_uid: self.real_uid,
            package_uid: self.package_uid,
            defining_uid: self.defining_uid,
            process_name: Some(self.process_name.clone()),
            package_name: Some(self.package_name.clone()),
            connection_group: self.connection_group,
            reason,
            subreason: self.subreason,
            status: self.status,
            importance: self.importance,
            pss_kib: self.pss_kib,
            rss_kib: self.rss_kib,
            timestamp_millis: self.timestamp_millis,
            description: self.description.clone(),
            process_state_summary: None,
            start_seq: self.start_seq,
            trace_file: None,
        }
    }
}

/// ProcessList's `handleProcessStartedLocked` rejected a still-pending process start.
///
/// The ProcessRecord's PID may still be zero even though the spawned child has a positive PID:
/// API-34 `noteAppKill(app, OTHER, INVALID_START, reason)` records the former, not the latter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppExitInfoInvalidStart {
    process: AppExitInfoKill,
}

impl AppExitInfoInvalidStart {
    pub fn from_process_list(mut process: AppExitInfoKill) -> Result<Self, AppExitInfoError> {
        if process.subreason != SUBREASON_UNKNOWN
            || process.status != 0
            || process.description.is_none()
        {
            return Err(AppExitInfoError::InvalidEvent(
                "invalid-start note requires an unclassified ProcessRecord and rejection reason"
                    .to_owned(),
            ));
        }
        process.subreason = SUBREASON_INVALID_START;
        process.validate_pid(true)?;
        Ok(Self { process })
    }

    fn into_note(self) -> AppExitInfoNote {
        AppExitInfoNote::other(self.process)
    }
}

/// API-34 `scheduleNoteProcessDied` snapshot for one exact ProcessRecord generation.
///
/// This is deliberately distinct from an AMS kill note: an ordinary process death starts with
/// `REASON_UNKNOWN` and is subsequently refined only by a real external-source receipt. The
/// ProcessList owner must capture this value before removing the ProcessRecord; AppExitInfo never
/// recovers it from a PID, a local registry, or persisted history.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppExitInfoProcessDied {
    process: AppExitInfoKill,
}

impl AppExitInfoProcessDied {
    pub fn from_process_list(process: AppExitInfoKill) -> Result<Self, AppExitInfoError> {
        process.validate()?;
        if process.subreason != SUBREASON_UNKNOWN
            || process.status != 0
            || process.description.is_some()
        {
            return Err(AppExitInfoError::InvalidEvent(
                "initial ProcessRecord death must have unknown subreason, zero status, and no description"
                    .to_owned(),
            ));
        }
        Ok(Self { process })
    }
}

/// API-34 AppErrors classification for a managed (`RuntimeInit`) crash.
///
/// `process` must be the exact ProcessList-generated snapshot taken at the existing
/// `noteAppKill` boundary.  The AppExitInfo owner preserves its timestamp and description; it
/// only supplies the source-fixed `REASON_CRASH` classification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppExitInfoManagedCrash {
    process: AppExitInfoKill,
}

impl AppExitInfoManagedCrash {
    pub fn from_process_list(process: AppExitInfoKill) -> Result<Self, AppExitInfoError> {
        validate_initial_crash(&process)?;
        Ok(Self { process })
    }

    fn into_note(self) -> AppExitInfoNote {
        AppExitInfoNote {
            process: self.process,
            classification: AppExitInfoClassification::ManagedCrash,
        }
    }
}

/// API-34 AppErrors/NativeCrashListener classification for a non-recoverable native crash.
///
/// The initial note has status zero.  A later generation-bound SIGCHLD receipt is the only path
/// that may write the terminating signal into this record.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppExitInfoNativeCrash {
    process: AppExitInfoKill,
}

impl AppExitInfoNativeCrash {
    pub fn from_process_list(process: AppExitInfoKill) -> Result<Self, AppExitInfoError> {
        validate_initial_crash(&process)?;
        Ok(Self { process })
    }

    fn into_note(self) -> AppExitInfoNote {
        AppExitInfoNote {
            process: self.process,
            classification: AppExitInfoClassification::NativeCrash,
        }
    }
}

/// API-34 `scheduleNoteAppRecoverableCrash` carrier.
///
/// Only the ProcessList owner can turn its freshly revalidated native-crash receipt into the
/// complete raw fact consumed here.  This owner assigns the fixed recoverable-native classification
/// and existing AppExitInfo queue/storage semantics; it never opens or reconstructs that raw fact.
struct AppExitInfoRecoverableNativeCrash {
    process: AppExitInfoKill,
}

impl AppExitInfoRecoverableNativeCrash {
    fn from_process_list_facts(facts: ProcessListRecoverableNativeCrashExitInfoFacts) -> Self {
        Self {
            process: facts.into_app_exit_info_raw(),
        }
    }

    fn into_note(self) -> AppExitInfoNote {
        AppExitInfoNote {
            process: self.process,
            classification: AppExitInfoClassification::RecoverableNativeCrash,
        }
    }
}

/// One exact API-34 zygote SIGCHLD external-source receipt.
///
/// Only ProcessList can construct this from the real shared-parent/reaper transport. It binds the
/// raw wait status to the live ProcessRecord generation that existed when the source was received;
/// a recycled PID or a newly launched generation cannot alter historical exit info.
#[derive(Clone, Debug, Eq, PartialEq)]
struct AppExitInfoZygoteSigChld {
    pid: i32,
    real_uid: u32,
    start_seq: u64,
    zygote_generation: u64,
    wait_status: i32,
}

impl AppExitInfoZygoteSigChld {
    /// Converts only ProcessList's opaque, lock-validated zygote event into AppExitInfo's private
    /// update fact. AppExitInfo never accepts the raw pid/uid/status tuple and does not recover a
    /// start sequence from history or a second registry.
    fn from_process_list(event: ProcessListZygoteSigChldEvent) -> Result<Self, AppExitInfoError> {
        if event.pid() <= 0
            || event.start_seq() == 0
            || event.zygote_generation() == 0
            || event.wait_status() < 0
        {
            return Err(AppExitInfoError::InvalidEvent(
                "ProcessList supplied an invalid generation-bound zygote SIGCHLD event".to_owned(),
            ));
        }
        Ok(Self {
            pid: event.pid(),
            real_uid: event.real_uid(),
            start_seq: event.start_seq(),
            zygote_generation: event.zygote_generation(),
            wait_status: event.wait_status(),
        })
    }

    fn generation(&self) -> ProcessGeneration {
        ProcessGeneration {
            pid: self.pid,
            real_uid: self.real_uid,
            start_seq: self.start_seq,
        }
    }
}

fn validate_initial_crash(process: &AppExitInfoKill) -> Result<(), AppExitInfoError> {
    process.validate()?;
    if process.subreason != SUBREASON_UNKNOWN || process.status != 0 {
        return Err(AppExitInfoError::InvalidEvent(
            "initial managed/native crash must use unknown subreason and status zero".to_owned(),
        ));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AppExitInfoClassification {
    Other,
    Anr,
    UserRequested,
    ManagedCrash,
    NativeCrash,
    RecoverableNativeCrash,
    Optimizer(i32),
}

impl AppExitInfoClassification {
    fn reason(self) -> i32 {
        match self {
            Self::Other => REASON_OTHER,
            Self::Anr => REASON_ANR,
            Self::UserRequested => REASON_USER_REQUESTED,
            Self::ManagedCrash => REASON_CRASH,
            Self::NativeCrash | Self::RecoverableNativeCrash => REASON_CRASH_NATIVE,
            Self::Optimizer(reason) => reason,
        }
    }

    fn is_recoverable_native_crash(self) -> bool {
        matches!(self, Self::RecoverableNativeCrash)
    }
}

#[derive(Clone)]
struct AppExitInfoNote {
    process: AppExitInfoKill,
    classification: AppExitInfoClassification,
}

impl AppExitInfoNote {
    fn other(process: AppExitInfoKill) -> Self {
        Self {
            process,
            classification: AppExitInfoClassification::Other,
        }
    }

    fn record(&self) -> ApplicationExitRecord {
        match self.classification {
            AppExitInfoClassification::Other => self.process.record(),
            classification => self.process.record_with_reason(classification.reason()),
        }
    }
}

/// Narrow process-local sink consumed by ProcessList and AMS lifecycle effects.
pub trait AppExitInfoSink: Send + Sync {
    /// Queues one exact process generation. `Ok(false)` means AOSP's pre-restore drop behavior.
    fn note_other_kill(&self, kill: AppExitInfoKill) -> Result<bool, AppExitInfoError>;

    /// Queues the typed invalid-start note, including its original PID-zero ProcessRecord.
    fn note_invalid_start(
        &self,
        _start: AppExitInfoInvalidStart,
    ) -> Result<bool, AppExitInfoError> {
        Err(AppExitInfoError::TypedInvalidStartIngressUnavailable)
    }

    /// Queues the ProcessRecord-death snapshot which pairs with the external zygote source.
    /// Older sinks fail closed instead of silently turning a natural exit into an AMS kill.
    fn note_process_died(&self, _death: AppExitInfoProcessDied) -> Result<bool, AppExitInfoError> {
        Err(AppExitInfoError::TypedProcessDeathIngressUnavailable)
    }

    /// Queues API-34 AppErrors' managed-crash classification. Older non-AppExitInfo test sinks
    /// fail closed rather than accepting an untyped reason substitute.
    fn note_managed_crash(
        &self,
        _crash: AppExitInfoManagedCrash,
    ) -> Result<bool, AppExitInfoError> {
        Err(AppExitInfoError::TypedCrashIngressUnavailable)
    }

    /// Queues API-34 AppErrors/NativeCrashListener's native-crash classification.
    fn note_native_crash(&self, _crash: AppExitInfoNativeCrash) -> Result<bool, AppExitInfoError> {
        Err(AppExitInfoError::TypedCrashIngressUnavailable)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppExitInfoError {
    InvalidEvent(String),
    QueueClosed,
    TypedCrashIngressUnavailable,
    TypedProcessDeathIngressUnavailable,
    TypedInvalidStartIngressUnavailable,
    Persistence(String),
}

impl fmt::Display for AppExitInfoError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidEvent(message) => formatter.write_str(message),
            Self::QueueClosed => formatter.write_str("AppExitInfo Handler is exiting"),
            Self::TypedCrashIngressUnavailable => {
                formatter.write_str("AppExitInfo sink does not accept typed crash ingress")
            }
            Self::TypedProcessDeathIngressUnavailable => formatter
                .write_str("AppExitInfo sink does not accept typed ProcessRecord-death ingress"),
            Self::TypedInvalidStartIngressUnavailable => {
                formatter.write_str("AppExitInfo sink does not accept typed invalid-start ingress")
            }
            Self::Persistence(message) => write!(formatter, "AppExitInfo persistence: {message}"),
        }
    }
}

impl std::error::Error for AppExitInfoError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppExitInfoQueryError {
    IsolatedCaller(u32),
    UnsupportedUser(i32),
    CrossUserDenied {
        calling_uid: u32,
        user_id: u32,
    },
    DumpPermissionDenied {
        calling_uid: u32,
        package_name: String,
    },
}

impl fmt::Display for AppExitInfoQueryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IsolatedCaller(uid) => {
                write!(formatter, "isolated UID {uid} may not query exit info")
            }
            Self::UnsupportedUser(user) => write!(formatter, "unsupported Android user {user}"),
            Self::CrossUserDenied {
                calling_uid,
                user_id,
            } => write!(
                formatter,
                "UID {calling_uid} may not query process exits for user {user_id}"
            ),
            Self::DumpPermissionDenied {
                calling_uid,
                package_name,
            } => write!(
                formatter,
                "UID {calling_uid} requires android.permission.DUMP for package {package_name}"
            ),
        }
    }
}

impl std::error::Error for AppExitInfoQueryError {}

/// D02/User facts resolved by AMS before entering the exit-info owner.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppExitInfoQueryAccess {
    pub calling_uid: u32,
    pub target_user_id: i32,
    pub cross_user_allowed: bool,
    pub dump_permission_granted: bool,
    /// Package UID resolved with API-34 `MATCH_DIRECT_BOOT_AWARE|UNAWARE`; `None` means absent.
    pub resolved_package_uid: Option<u32>,
    /// True only for PackageManager's canonical SDK-sandbox package name.
    pub sdk_sandbox_package: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppExitInfoQuery {
    pub package_name: Option<String>,
    /// API 34 uses zero for all PIDs.
    pub pid: i32,
    /// Zero means all retained records.
    pub max_num: usize,
}

#[derive(Default)]
struct AppExitInfoContainer {
    records: ExitRecords,
    recoverable_crashes: ExitRecords,
}

impl AppExitInfoContainer {
    fn insert(&mut self, record: ApplicationExitRecord, capacity: usize) {
        self.records.record_exit(record, capacity);
    }

    /// API-34 `AppExitInfoContainer.addRecoverableCrashLocked`: recoverable native crashes have
    /// their own PID-keyed bounded history and never replace a real process-exit record.
    fn insert_recoverable(&mut self, record: ApplicationExitRecord, capacity: usize) {
        self.recoverable_crashes.record_exit(record, capacity);
    }

    fn destroy(&mut self) {
        self.records.destroy();
        self.recoverable_crashes.destroy();
    }
}

// The two small histories are sparse PID-indexed arrays. The record carries
// the PID, so the index needs no separate key or tree node per group of records.
#[derive(Default)]
struct ExitRecords(Vec<ApplicationExitRecord>);

impl ExitRecords {
    fn position(&self, pid: i32) -> Result<usize, usize> {
        self.0.binary_search_by_key(&pid, |record| record.pid)
    }

    fn get(&self, pid: &i32) -> Option<&ApplicationExitRecord> {
        self.position(*pid).ok().map(|index| &self.0[index])
    }

    fn get_mut(&mut self, pid: &i32) -> Option<&mut ApplicationExitRecord> {
        self.position(*pid).ok().map(|index| &mut self.0[index])
    }

    fn values(&self) -> std::slice::Iter<'_, ApplicationExitRecord> {
        self.0.iter()
    }

    fn values_mut(&mut self) -> std::slice::IterMut<'_, ApplicationExitRecord> {
        self.0.iter_mut()
    }

    fn restore(&mut self, record: ApplicationExitRecord) {
        match self.position(record.pid) {
            Ok(index) => self.0[index] = record,
            Err(index) => self.0.insert(index, record),
        }
    }

    fn record_exit(&mut self, mut record: ApplicationExitRecord, capacity: usize) {
        let mut index = match self.position(record.pid) {
            Ok(index) => {
                let current = &mut self.0[index];
                if current.start_seq == record.start_seq {
                    if record.process_state_summary.is_none() {
                        record.process_state_summary = current.process_state_summary.take();
                    }
                    if record.trace_file.is_none() {
                        record.trace_file = current.trace_file.take();
                    }
                    *current = record;
                    return;
                }
                release_record_resources(&mut self.0.remove(index));
                index
            }
            Err(index) => index,
        };
        if self.0.len() >= capacity {
            let oldest = self.0.iter().enumerate()
                .min_by_key(|(_, record)| record.timestamp_millis)
                .map(|(index, _)| index);
            if let Some(oldest) = oldest {
                release_record_resources(&mut self.0.remove(oldest));
                index -= usize::from(oldest < index);
            }
        }
        self.0.insert(index, record);
    }

    fn destroy(&mut self) {
        for mut record in std::mem::take(&mut self.0) {
            release_record_resources(&mut record);
        }
    }
}

fn release_record_resources(record: &mut ApplicationExitRecord) {
    if let Some(trace) = record.trace_file.take() {
        let _ = fs::remove_file(trace);
    }
    record.process_state_summary = None;
}

// Original AppExitInfoTracker.mLock. The native storage borrow is shorter than the
// reentrant monitor whenever a File/BlockGuard producer can invoke external code.
struct ExitState {
    monitor: native_monitor_client::Monitor,
    fields: Mutex<TrackerState>,
}
struct ExitStateGuard<'a> {
    fields: MutexGuard<'a, TrackerState>,
    _monitor: native_monitor_client::Guard<'a>,
}
impl std::ops::Deref for ExitStateGuard<'_> {
    type Target = TrackerState;
    fn deref(&self) -> &TrackerState { &self.fields }
}
impl std::ops::DerefMut for ExitStateGuard<'_> {
    fn deref_mut(&mut self) -> &mut TrackerState { &mut self.fields }
}
impl ExitState {
    fn new(fields: TrackerState) -> Self {
        Self { monitor: native_monitor_client::Monitor::new(), fields: Mutex::new(fields) }
    }
    fn lock(&self) -> ExitStateGuard<'_> {
        let monitor = self.monitor.enter();
        ExitStateGuard { fields: lock_unpoisoned(&self.fields), _monitor: monitor }
    }
    fn get_mut(&mut self) -> std::sync::LockResult<&mut TrackerState> { self.fields.get_mut() }
}

#[derive(Default)]
struct TrackerState {
    packages: BTreeMap<String, BTreeMap<u32, AppExitInfoContainer>>,
    // Same original mActiveAppTraces; never serialized as another history/registry.
    active_app_traces: BTreeMap<u32, BTreeMap<i32, FilePath>>,
    // The two original IsolatedUidRecords indexes share this same mLock.
    isolated_uid_to_uid: BTreeMap<u32, u32>,
    uid_to_isolated_uids: BTreeMap<u32, BTreeSet<u32>>,
    last_persist_timestamp_millis: i64,
    revision: u64,
    dirty: bool,
    persist_callback: Option<CallbackToken>,
    diagnostics: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct ProcessGeneration {
    pid: i32,
    real_uid: u32,
    start_seq: u64,
}

impl ProcessGeneration {
    fn from_record(record: &ApplicationExitRecord) -> Self {
        Self {
            pid: record.pid,
            real_uid: record.real_uid,
            start_seq: record.start_seq,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ExternalExitRecord {
    timestamp_millis: i64,
    wait_status: i32,
}

/// API-34 keeps external-source records outside the persisted history. In particular, a SIGCHLD
/// received while the I/O Handler is restoring history must survive that restore, while ordinary
/// ProcessRecord notes retain AOSP's pre-restore drop behavior.
#[derive(Default)]
struct ExternalSourceState {
    zygote: HashMap<ProcessGeneration, ExternalExitRecord>,
}

fn take_active_trace(state: &mut TrackerState, uid: u32, pid: i32) -> Option<FilePath> {
    let pids = state.active_app_traces.get_mut(&uid)?;
    let file = pids.remove(&pid);
    if pids.is_empty() { state.active_app_traces.remove(&uid); }
    file
}
fn exit_file_failure(error: impl Into<native_file_path_client::OperationError>)
    -> native_framework::native_handler_runtime::CallbackFailure {
    let error: native_file_path_client::OperationError = error.into();
    match error.into_uncaught() {
        Ok(original) => unsafe { native_framework::native_handler_runtime::CallbackFailure::from_uncaught(original) },
        Err(error) => native_framework::native_handler_runtime::CallbackFailure::new(error),
    }
}
fn exit_stream_failure(error: native_file_path_client::Failure)
    -> native_framework::native_handler_runtime::CallbackFailure {
    match error.into_policy_uncaught() {
        Ok(original) => unsafe { native_framework::native_handler_runtime::CallbackFailure::from_uncaught(original) },
        Err(error) => native_framework::native_handler_runtime::CallbackFailure::new(error),
    }
}
fn file_native_path(file: &FilePath) -> Result<PathBuf, native_framework::native_handler_runtime::CallbackFailure> {
    String::from_utf16(file.as_utf16()).map(PathBuf::from).map_err(|_| 
        native_framework::native_handler_runtime::CallbackFailure::new(io::Error::new(
            io::ErrorKind::InvalidData, "Private ANR pathname is not UTF-8")))
}
fn close_anr_input<T>(body: Result<T, native_framework::native_handler_runtime::CallbackFailure>,
    close: Result<(), native_file_path_client::Failure>)
    -> Result<T, native_framework::native_handler_runtime::CallbackFailure> {
    match (body, close.map_err(exit_stream_failure)) {
        (Ok(value), Ok(())) => Ok(value), (Ok(_), Err(close)) => Err(close),
        (Err(primary), Ok(())) => Err(primary),
        (Err(primary), Err(close)) => {
            let readout = native_framework::native_throwable_sdk::borrowed_readout(&primary).ok_or_else(|| primary.clone())?;
            let cause = native_framework::native_throwable_sdk::retained_cause(&close).ok_or_else(|| primary.clone())?;
            unsafe { native_framework::native_throwable_sdk::add_suppressed(readout, cause) }?;
            Err(primary)
        },
    }
}
fn copy_anr_interval(input_file: &FilePath, output_file: &FilePath, start: i64, length: i64)
    -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
    let body = (|| {
    let input = native_framework::native_core_oj::native_file_input_stream::FileInputStream::open_file(input_file).map_err(exit_stream_failure)?;
    let buffered = native_framework::native_core_oj::native_buffered_input_stream::BufferedFileInput::new(&input).map_err(exit_stream_failure)?;
    let body = (|| {
        let output = native_framework::native_core_oj::native_file_output_stream::FileOutputStream::open_file(output_file)
            .map_err(exit_stream_failure)?;
        let output = native_framework::native_core_oj::native_buffered_output_stream::BufferedOutputStream::from_file(&output);
        let mut gzip = native_framework::StreamingGZIPOutputStream::new(output)?;
        let body = (|| {
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(8192).map_err(|_| native_framework::native_throwable_sdk::out_of_memory_failure())?;
            bytes.resize(8192, 0);
            let bytes = Arc::new(Mutex::new(bytes));
            // The original sole caller always passes startOffset=0. Its freshly
            // constructed, unaliased concrete BIS.skip(0) has no underlying I/O.
            assert_eq!(start, 0, "ANR primary section starts at zero");
            let mut remaining = length;
            while remaining > 0 {
                let count = {
                    let mut array = lock_unpoisoned(&bytes);
                    let wanted = remaining.min(array.len() as i64) as usize;
                    buffered.read(&mut array[..wanted]).map_err(exit_stream_failure)?
                };
                if count < 0 { break; }
                gzip.write(bytes.clone(), 0, count)?;
                remaining -= i64::from(count);
            }
            Ok(remaining == 0)
        })();
        gzip.close_result(body)
    })();
    close_anr_input(body, buffered.close())
    })();
    match body {
        Ok(complete) => Ok(complete && output_file.exists().map_err(exit_file_failure)?),
        Err(error) if native_framework::native_throwable_sdk::has_catch_membership(&error,
            native_framework::native_throwable_sdk::CatchMembership::IOException) => Ok(false),
        Err(error) => Err(error),
    }
}

struct AnrTraceCall {
    owner: Arc<AppExitInfoInner>, pid: i32, uid: u32, packages: Vec<String>,
    file: FilePath, start: i64, end: i64,
}
impl native_framework::native_pooled_lambda::Invocation for AnrTraceCall {
    fn arity(&self) -> native_framework::native_pooled_lambda::Arity {
        native_framework::native_pooled_lambda::Arity::Six
    }
    fn invoke(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.owner.handle_log_anr_trace(self)
    }
}

struct AnrKillCall {owner:Arc<AppExitInfoInner>, note:AppExitInfoNote}
impl native_framework::native_pooled_lambda::Invocation for AnrKillCall {
    fn arity(&self)->native_framework::native_pooled_lambda::Arity {native_framework::native_pooled_lambda::Arity::Two}
    fn invoke(&self)->Result<(),native_framework::native_handler_runtime::CallbackFailure> {
        self.owner.apply_note(self.note.clone())
    }
}

enum KillEvent {
    OriginalNote { owner: Arc<AppExitInfoInner>, note: AppExitInfoNote },
    OriginalProcessDied { owner: Arc<AppExitInfoInner>, death: AppExitInfoProcessDied },
    Note(AppExitInfoNote),
    ProcessDied(AppExitInfoProcessDied),
    ZygoteSigChld(AppExitInfoZygoteSigChld),
    RemovePackage {
        package_name: String,
        uid: u32,
        remove_uid: bool,
        user_id: i32,
    },
    RemoveUser(i32),
}

enum IoEvent {
    Restore,
    Persist,
}

struct KillDispatcher {
    inner: Weak<AppExitInfoInner>,
}

impl TypedEventDispatcher<KillEvent> for KillDispatcher {
    fn dispatch(&self, _event: KillEvent) {
        unreachable!("AppExitInfo kill events use fallible Handler dispatch")
    }

    fn try_dispatch(&self, event: KillEvent) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let inner = match &event {
            KillEvent::OriginalNote { owner, .. } |
                KillEvent::OriginalProcessDied { owner, .. } => Some(Arc::clone(owner)),
            _ => self.inner.upgrade(),
        };
        let Some(inner) = inner else {
            return Ok(());
        };
        match event {
            KillEvent::OriginalNote { note, .. } => inner.apply_note(note),
            KillEvent::OriginalProcessDied { death, .. } => inner.apply_process_died(death),
            KillEvent::Note(note) => inner.apply_note(note),
            KillEvent::ProcessDied(death) => inner.apply_process_died(death),
            KillEvent::ZygoteSigChld(receipt) => { inner.apply_zygote_sigchld(receipt); Ok(()) },
            KillEvent::RemovePackage {
                package_name,
                uid,
                remove_uid,
                user_id,
            } => inner.remove_package(&package_name, uid, remove_uid, user_id),
            KillEvent::RemoveUser(user_id) => inner.remove_user(user_id),
        }
    }
}

struct IoDispatcher {
    inner: Weak<AppExitInfoInner>,
}

impl TypedEventDispatcher<IoEvent> for IoDispatcher {
    fn dispatch(&self, _event: IoEvent) {
        unreachable!("AppExitInfo I/O events use fallible Handler dispatch")
    }

    fn try_dispatch(&self, event: IoEvent) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(());
        };
        match event {
            IoEvent::Restore => {
                // AppExitInfoTracker.onSystemReady posts both operations to IoThread in this
                // order.  Applications observe the persisted LMK reporting property, so the
                // restore cannot stand in for the whole posted callback.
                #[cfg(target_os = "android")]
                {
                    let report_kills = native_framework::native_system_properties::get_boolean(
                        "sys.lmk.reportkills", false,
                    ).unwrap_or_else(|error| panic!("AppExitInfo LMK property read: {error}"));
                    native_framework::native_system_properties_values_owner::SystemProperties::set_str(
                        "persist.sys.lmk.reportkills",
                        if report_kills { "true" } else { "false" },
                    ).unwrap_or_else(|error| panic!("AppExitInfo LMK property write: {error}"));
                }
                inner.restore().map_err(|error| match error {
                    RestoreError::Path(error) | RestoreError::Uncaught(error) => file_failure(error),
                    RestoreError::Original(error) => error,
                    RestoreError::Query(error) => match error.into_policy_uncaught() {
                        Ok(original) => unsafe {
                            native_framework::native_handler_runtime::CallbackFailure::from_uncaught(original)
                        },
                        Err(error) => native_framework::native_handler_runtime::CallbackFailure::new(
                            io::Error::from(error)),
                    },
                })?;
            }
            IoEvent::Persist => inner.persist()?,
        }
        Ok(())
    }
}

struct AppExitInfoInner {
    state: ExitState,
    external_sources: Mutex<ExternalSourceState>,
    loaded: AtomicBool,
    restore_scheduled: AtomicBool,
    files: AppExitInfoFiles,
    store_file: Option<FilePath>,
    capacity: usize,
    kill_events: Mutex<Option<TypedHandler<KillEvent>>>,
    io_events: Mutex<Option<TypedHandler<IoEvent>>>,
    kill_owner_token: ObjectToken,
    io_owner_token: ObjectToken,
}

// ProtoInputStream's InputStream is the exact AtomicFile.openRead FileInputStream. Its skip
// remains FileInputStream.skip (seek, or the original pipe fallback), not a local read loop.
struct ExitInfoProtoStream<'a>(&'a mut native_framework::native_atomic_file::ScopedInput);
impl Read for ExitInfoProtoStream<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> { self.0.read(bytes) }
}
impl ProtoStreamSource for ExitInfoProtoStream<'_> {
    fn skip(&mut self, count: i64) -> io::Result<i64> { self.0.skip(count) }
}

#[derive(Clone, Copy, Debug, Default)]
struct ExternalUpdateOutcome {
    found: bool,
    changed: bool,
}

fn has_generation(state: &TrackerState, generation: ProcessGeneration) -> bool {
    state.packages.values().any(|users| {
        users.values().any(|container| {
            container
                .records
                .get(&generation.pid)
                .map_or(false, |record| {
                    ProcessGeneration::from_record(record) == generation
                })
        })
    })
}

/// API-34 `updateExistingExitInfoRecordLocked` for the zygote external source.
///
/// `found` deliberately remains true for a stale record or a wait status which produces no field
/// change. Java consumes (rather than caches) the source as soon as PID/UID finds a historical
/// record; its independent freshness check only controls whether that record may be mutated.
fn update_generation_from_zygote(
    state: &mut TrackerState,
    generation: ProcessGeneration,
    wait_status: i32,
) -> ExternalUpdateOutcome {
    let mut outcome = ExternalUpdateOutcome::default();
    for users in state.packages.values_mut() {
        for container in users.values_mut() {
            let Some(record) = container.records.get_mut(&generation.pid) else {
                continue;
            };
            if ProcessGeneration::from_record(record) != generation {
                continue;
            }
            outcome.found = true;
            if !is_fresh_exit_record(record.timestamp_millis) {
                continue;
            }

            let wait_kind = wait_status & 0x7f;
            if wait_kind == 0 {
                let exit_status = (wait_status >> 8) & 0xff;
                outcome.changed |=
                    record.reason != REASON_EXIT_SELF || record.status != exit_status;
                record.reason = REASON_EXIT_SELF;
                record.status = exit_status;
            } else if wait_kind != 0x7f {
                if record.reason == REASON_UNKNOWN {
                    outcome.changed |=
                        record.reason != REASON_SIGNALED || record.status != wait_kind;
                    record.reason = REASON_SIGNALED;
                    record.status = wait_kind;
                } else if record.reason == REASON_CRASH_NATIVE {
                    outcome.changed |= record.status != wait_kind;
                    record.status = wait_kind;
                }
            }
        }
    }
    outcome
}

/// `getExitInfoLocked(package, uid, 0)` treats PID zero as an unfiltered query, even when
/// `noteAppKill` is about an as-yet-unpublished ProcessRecord. Java's max-one query chooses
/// the newest record; equal timestamps retain SparseArray's lowest PID.
fn override_latest_for_zero_pid_note(
    state: &mut TrackerState,
    process: &AppExitInfoKill,
    replacement: &ApplicationExitRecord,
    timestamp_millis: i64,
) -> bool {
    let selected = state.packages.get(&process.package_name)
        .and_then(|users| users.get(&process.package_uid))
        .and_then(|container| {
            container.records.values().fold(None::<&ApplicationExitRecord>, |latest, record| {
                match latest {
                    Some(current) if current.timestamp_millis >= record.timestamp_millis => {
                        Some(current)
                    }
                    _ => Some(record),
                }
            })
        })
        .map(ProcessGeneration::from_record);
    let Some(selected) = selected else { return false; };
    // addExitInfoLocked shares one ApplicationExitInfo object across package/SDK-sandbox
    // indexes. Native stores value copies; update every index of that same generation.
    for users in state.packages.values_mut() {
        for container in users.values_mut() {
            if let Some(existing) = container.records.get_mut(&selected.pid)
                .filter(|existing| ProcessGeneration::from_record(existing) == selected)
            {
                existing.reason = replacement.reason;
                existing.subreason = replacement.subreason;
                existing.status = 0;
                existing.timestamp_millis = timestamp_millis;
                existing.description = replacement.description.clone();
            }
        }
    }
    true
}

impl AppExitInfoInner {
    fn delete_active_trace_uid(&self, uid: u32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let _lock = self.state.monitor.enter();
        let mut before = None;
        loop {
            let next = {
                let state = self.state.lock();
                state.active_app_traces.get(&uid).and_then(|pids| match before {
                    None => pids.iter().next_back(),
                    Some(pid) => pids.range(..pid).next_back(),
                }).map(|(pid, file)| (*pid, file.clone()))
            };
            let Some((pid, file)) = next else { break; };
            file.delete().map_err(exit_file_failure)?;
            before = Some(pid);
        }
        // removePackageLocked keeps its inner array until all original deletes finish.
        let retired = self.state.lock().active_app_traces.remove(&uid);
        drop(retired);
        Ok(())
    }
    fn delete_active_trace_user(&self, user: u32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let _lock = self.state.monitor.enter();
        loop {
            let next = {
                let state = self.state.lock();
                state.active_app_traces.iter().rev().filter(|(uid, _)| user_id(**uid) == user)
                    .find_map(|(uid, pids)| pids.iter().next_back().map(|(pid, file)| (*uid, *pid, file.clone())))
            };
            let Some((uid, pid, file)) = next else { break; };
            file.delete().map_err(exit_file_failure)?;
            let retired = take_active_trace(&mut self.state.lock(), uid, pid);
            drop(retired);
        }
        Ok(())
    }
    fn handle_log_anr_trace(&self, call: &AnrTraceCall)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if !call.file.exists().map_err(exit_file_failure)? || call.packages.is_empty() { return Ok(()); }
        let size = call.file.length().map_err(exit_file_failure)?;
        let length = call.end.wrapping_sub(call.start);
        if call.start >= size || call.end > size || length <= 0 { return Ok(()); }
        let directory = self.files.base.parent().ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(
            io::Error::new(io::ErrorKind::InvalidInput, "AppExitInfo store has no parent")))?;
        let directory = FilePath::from_native_path(directory).map_err(file_failure)?;
        let mut name = call.file.name().to_vec();
        name.extend(".gz".encode_utf16());
        let output = directory.child(Some(&name)).map_err(exit_file_failure)?;
        if !copy_anr_interval(&call.file, &output, call.start, length)? { return Ok(()); }
        let _lock = self.state.monitor.enter();
        let uid = {
            let state = self.state.lock();
            if is_isolated_uid(call.uid) { state.isolated_uid_to_uid.get(&call.uid).copied().unwrap_or(call.uid) }
            else { call.uid }
        };
        let output_path = file_native_path(&output)?;
        let mut pending = true;
        {
            let mut state = self.state.lock();
            for package in &call.packages {
                if let Some(record) = state.packages.get_mut(package)
                    .and_then(|users| users.get_mut(&uid))
                    .and_then(|container| container.records.get_mut(&call.pid)) {
                    record.trace_file = Some(output_path.clone());
                    pending = false;
                }
            }
        }
        if pending {
            let old = { self.state.lock().active_app_traces.get(&uid)
                .and_then(|pids| pids.get(&call.pid)).cloned() };
            // Original old-file action precedes setValueAt. Keep mLock while retiring
            // the short storage guard before File.delete/BlockGuard/Throwable callbacks.
            if let Some(old) = old { old.delete().map_err(exit_file_failure)?; }
            let retired = self.state.lock().active_app_traces.entry(uid).or_default()
                .insert(call.pid, output);
            drop(retired);
        }
        Ok(())
    }

    fn apply_note(&self, note: AppExitInfoNote) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let recoverable = note.classification.is_recoverable_native_crash();
        let packages = note.process.packages();
        let mut record = note.record();
        let existing_note_timestamp = current_time_millis();
        let mut storage_uids = vec![note.process.package_uid];
        if is_sdk_sandbox_uid(note.process.real_uid)
            && note.process.real_uid != note.process.package_uid
        {
            storage_uids.push(note.process.real_uid);
        }
        let mut inserted = recoverable;
        let mut retired_trace = None;
        {
            let mut state = self.state.lock();
            let trace_uid = if is_sdk_sandbox_uid(record.real_uid) { record.real_uid } else { record.package_uid };
            let inserts_record = recoverable || packages.iter().any(|package| storage_uids.iter().any(|uid|
                state.packages.get(package).and_then(|users| users.get(uid))
                    .and_then(|container| container.records.get(&record.pid))
                    .map_or(true, |old| ProcessGeneration::from_record(old) != ProcessGeneration::from_record(&record))));
            if inserts_record && record.trace_file.is_none() {
                retired_trace = take_active_trace(&mut state, trace_uid, record.pid);
                record.trace_file = retired_trace.as_ref().map(file_native_path).transpose()?;
            }
            if record.pid == 0
                && note.classification == AppExitInfoClassification::Other
                && record.subreason == SUBREASON_INVALID_START
                && override_latest_for_zero_pid_note(
                    &mut state, &note.process, &record, existing_note_timestamp,
                )
            {
                state.revision = state.revision.wrapping_add(1);
                state.dirty = true;
                return Ok(());
            }
            for package in packages {
                let users = state.packages.entry(package).or_default();
                for uid in &storage_uids {
                    let container = users.entry(*uid).or_default();
                    if recoverable {
                        container.insert_recoverable(record.clone(), self.capacity);
                    } else if let Some(existing) =
                        container.records.get_mut(&record.pid).filter(|existing| {
                            ProcessGeneration::from_record(existing)
                                == ProcessGeneration::from_record(&record)
                        })
                    {
                        // API-34 `handleNoteAppKillLocked` does not replace the ProcessRecord
                        // snapshot. It overrides only the more authoritative kill fields, and its
                        // timestamp is the Handler processing time rather than the enqueue time.
                        existing.reason = record.reason;
                        existing.subreason = record.subreason;
                        existing.status = 0;
                        existing.timestamp_millis = existing_note_timestamp;
                        existing.description = record.description.clone();
                    } else {
                        container.insert(record.clone(), self.capacity);
                        inserted = true;
                    }
                }
            }
            state.revision = state.revision.wrapping_add(1);
            state.dirty = true;
        }
        drop(retired_trace);
        if inserted {
            self.schedule_persist(false)?;
        }
        Ok(())
    }

    fn apply_process_died(&self, death: AppExitInfoProcessDied)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let generation = ProcessGeneration {
            pid: death.process.pid,
            real_uid: death.process.real_uid,
            start_seq: death.process.start_seq,
        };
        let external = lock_unpoisoned(&self.external_sources)
            .zygote
            .remove(&generation)
            .filter(|record| is_fresh_exit_record(record.timestamp_millis));
        let packages = death.process.packages();
        let mut record = death.process.process_death_record();
        let mut storage_uids = vec![death.process.package_uid];
        if is_sdk_sandbox_uid(death.process.real_uid)
            && death.process.real_uid != death.process.package_uid
        {
            storage_uids.push(death.process.real_uid);
        }
        let mut changed = false;
        let mut inserted = false;
        let mut retired_trace = None;
        {
            let mut state = self.state.lock();
            if let Some(uid) = state.isolated_uid_to_uid.remove(&death.process.real_uid) {
                if let Some(isolated) = state.uid_to_isolated_uids.get_mut(&uid) { isolated.remove(&death.process.real_uid); }
            }
            if !has_generation(&state, generation) {
                let trace_uid = if is_sdk_sandbox_uid(record.real_uid) { record.real_uid } else { record.package_uid };
                retired_trace = take_active_trace(&mut state, trace_uid, record.pid);
                record.trace_file = retired_trace.as_ref().map(file_native_path).transpose()?;

                for package in packages {
                    let users = state.packages.entry(package).or_default();
                    for uid in &storage_uids {
                        users
                            .entry(*uid)
                            .or_default()
                            .insert(record.clone(), self.capacity);
                    }
                }
                changed = true;
                inserted = true;
            }
            if let Some(external) = external {
                changed |=
                    update_generation_from_zygote(&mut state, generation, external.wait_status)
                        .changed;
            }
            if changed {
                state.revision = state.revision.wrapping_add(1);
                state.dirty = true;
            }
        }
        drop(retired_trace);
        if inserted {
            self.schedule_persist(false)?;
        }
        Ok(())
    }

    fn apply_zygote_sigchld(&self, receipt: AppExitInfoZygoteSigChld) {
        debug_assert_ne!(receipt.zygote_generation, 0);
        let generation = receipt.generation();
        let outcome = {
            let mut state = self.state.lock();
            let outcome =
                update_generation_from_zygote(&mut state, generation, receipt.wait_status);
            if outcome.changed {
                // An initial kill/death note already owns the delayed persist task. Advancing the
                // revision prevents a concurrent pre-SIGCHLD snapshot from clearing dirty state.
                state.revision = state.revision.wrapping_add(1);
                state.dirty = true;
            }
            outcome
        };
        if !outcome.found {
            // AOSP external sources tolerate the opposite Handler ordering by retaining the raw
            // status for five minutes. The exact generation key replaces Java's PID-reuse
            // heuristic; freshness is still checked both here and when ProcessRecord death claims
            // the entry.
            lock_unpoisoned(&self.external_sources).zygote.insert(
                generation,
                ExternalExitRecord {
                    timestamp_millis: current_time_millis(),
                    wait_status: receipt.wait_status,
                },
            );
        }
    }

    fn remove_package(&self, package_name: &str, uid: u32, remove_uid: bool, target_user: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let _original = self.state.monitor.enter();
        if remove_uid {
            // Same IsolatedUidRecords removal and true UID, before active traces/history.
            let mut state = self.state.lock();
            if target_user == USER_ALL {
                let owners = state.uid_to_isolated_uids.keys().copied().collect::<Vec<_>>();
                for owner in owners.into_iter().rev() {
                    if app_id(owner) == app_id(uid) {
                        if let Some(isolated) = state.uid_to_isolated_uids.remove(&owner) {
                            for isolated in isolated { state.isolated_uid_to_uid.remove(&isolated); }
                        }
                    }
                    // Preserve A14's unconditional removal of this reverse index entry.
                    state.uid_to_isolated_uids.remove(&owner);
                }
            } else if let Some(isolated) = state.uid_to_isolated_uids.remove(&uid) {
                for isolated in isolated { state.isolated_uid_to_uid.remove(&isolated); }
            }
            drop(state);
            self.delete_active_trace_uid(uid)?;
        }
        let mut changed = false;
        {
            let mut state = self.state.lock();
            if let Some(users) = state.packages.get_mut(package_name) {
                let targets = users
                    .keys()
                    .copied()
                    .filter(|candidate| {
                        target_user == USER_ALL || user_id(*candidate) == target_user as u32
                    })
                    .collect::<Vec<_>>();
                for target in targets {
                    if let Some(mut removed) = users.remove(&target) {
                        removed.destroy();
                        changed = true;
                    }
                }
                if users.is_empty() {
                    state.packages.remove(package_name);
                }
            }
            if remove_uid {
                // Active state/trace maps are not part of this narrow kill slice; the UID still
                // participates in selection so later expansion cannot accidentally treat it as
                // a package-name-only removal.
                let _ = uid;
            }
            if changed {
                state.revision = state.revision.wrapping_add(1);
                state.dirty = true;
            }
        }
        if remove_uid {
            lock_unpoisoned(&self.external_sources)
                .zygote
                .retain(|generation, _| {
                    if target_user == USER_ALL {
                        app_id(generation.real_uid) != app_id(uid)
                    } else {
                        generation.real_uid != uid
                    }
                });
        }
        // API-34 package removal always forces the current ledger to stable storage. This also
        // flushes unrelated dirty records when the named package had no retained history.
        self.schedule_persist(true)
    }

    fn remove_user(&self, target_user: i32) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if target_user < USER_ALL {
            return Ok(());
        }
        let _original = self.state.monitor.enter();
        {
            let mut state = self.state.lock();
            state.isolated_uid_to_uid.retain(|_, owner| target_user != USER_ALL && user_id(*owner) != target_user as u32);
            state.uid_to_isolated_uids.retain(|owner, _| target_user != USER_ALL && user_id(*owner) != target_user as u32);
        }
        if target_user == USER_ALL {
            let retired = {
                let mut state = self.state.lock();
                state.packages.clear();
                let retired = std::mem::take(&mut state.active_app_traces);
                state.revision = state.revision.wrapping_add(1); state.dirty = true;
                retired
            };
            drop(retired);
            self.files.prune_orphan_traces(&self.state.lock()).map_err(file_failure)?;
            lock_unpoisoned(&self.external_sources).zygote.clear();
            return self.schedule_persist(true);
        }
        self.delete_active_trace_user(target_user as u32)?;
        let mut changed = false;
        {
            let mut state = self.state.lock();
            for users in state.packages.values_mut() {
                let targets = users
                    .keys()
                    .copied()
                    .filter(|uid| target_user == USER_ALL || user_id(*uid) == target_user as u32)
                    .collect::<Vec<_>>();
                for uid in targets {
                    if let Some(mut removed) = users.remove(&uid) {
                        removed.destroy();
                        changed = true;
                    }
                }
            }
            state.packages.retain(|_, users| !users.is_empty());
            if changed {
                state.revision = state.revision.wrapping_add(1);
                state.dirty = true;
            }
        }
        lock_unpoisoned(&self.external_sources)
            .zygote
            .retain(|generation, _| {
                target_user != USER_ALL && user_id(generation.real_uid) != target_user as u32
            });
        // API-34 user removal has the same unconditional immediate-persist contract.
        self.schedule_persist(true)
    }

    fn schedule_persist(&self, immediate: bool) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let callback = CallbackToken::new();
        // Original mLock spans cancellation, field assignment and postDelayed, not merely
        // selecting the old task. Persist cannot clear this field in the middle of a repost.
        let mut state = self.state.lock();
        if state.persist_callback.is_some() && !immediate {
            return Ok(());
        }
        let io_events = lock_unpoisoned(&self.io_events);
        let Some(events) = io_events.as_ref() else {
            return Err(native_framework::native_handler_runtime::CallbackFailure::new(io::Error::new(
                io::ErrorKind::Unsupported, "AppExitInfo IoThread Handler is not attached")));
        };
        if let Some(previous) = state.persist_callback {
            events
                .handler()
                .remove_callbacks(previous, Some(self.io_owner_token));
        }
        state.persist_callback = Some(callback);
        let deadline = if immediate {
            uptime_millis()
        } else {
            uptime_millis().saturating_add(APP_EXIT_INFO_PERSIST_INTERVAL_MILLIS)
        };
        match events.send_at_time(
            IoEvent::Persist,
            deadline,
            MessageOptions {
                object_token: Some(self.io_owner_token),
                callback_token: Some(callback),
                ..MessageOptions::default()
            },
        ) {
            // schedulePersistProcessExitInfo ignores postDelayed(false), retaining its field.
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(native_framework::native_handler_runtime::CallbackFailure::new(error)),
        }
    }

    fn restore(&self) -> Result<(), RestoreError> {
        if self.store_file.is_none() {
            return Err(RestoreError::Original(native_framework::native_throwable_sdk::null_pointer_failure()));
        }
        // AppExitInfoTracker.loadExistingProcessExitInfo returns here when the original
        // procexitinfo base is unreadable. Its ANR trace pruning happens only after an attempted
        // read, so an absent base must not authorize deletion of unreferenced traces.
        if !self.files.can_read()? {
            self.loaded.store(true, Ordering::Release);
            return Ok(());
        }
        // Parsing owns the live AtomicFile stream: a complete user is published as soon as its
        // container ends, and the first parser/read error reaches the original catch boundary.
        let mut input = None;
        let result = open_atomic_read(&self.files.base).and_then(|opened| {
            input = Some(opened);
            let mut stream = ExitInfoProtoStream(input.as_mut().expect("opened restore stream"));
            decode_store_stream_with(&mut stream, &self.state)
        });
        let result = match result {
            Err(error) if !restore_catches_exception(&error) => {
                // Java's finally also closes when an Error bypasses catch(Exception). No
                // prune/loaded transition follows that escape, and the parsed prefix remains.
                drop(input);
                return Err(RestoreError::Uncaught(error));
            },
            result => result,
        };
        if let Err(error) = &result {
            // Original catch(Exception) uses the message-only Slog.w overload with e.toString,
            // before finally closes fin. Do not print a stack or replace the retained error.
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "ActivityManager",
                &format!("Error in loading historical app exit info from persistent storage: {error}"));
        }
        // ScopedInput owns this one close duty. The actual FIS close producer is IOException,
        // which this original finally ignores; there is no second explicit close or early exit.
        drop(input);
        let mut state = self.state.lock();
        if let Err(error) = result {
            state.diagnostics.push(format!("failed to restore process-exit info: {error}"));
        }
        if let Err(error) = self.files.prune_orphan_traces(&state) {
            state.diagnostics.push(format!(
                "failed to prune orphan process-exit traces: {error}"
            ));
        }
        self.loaded.store(true, Ordering::Release);
        Ok(())
    }

    fn persist(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if self.store_file.is_none() { return Err(native_framework::native_throwable_sdk::null_pointer_failure()); }
        let timestamp = current_time_millis();
        let mut output = None;
        let result = (|| {
            let (opened, _) = start_atomic_write(&self.files.base)?;
            output = Some(opened);
            let (bytes, revision) = {
                let mut state = self.state.lock();
                let bytes = encode_store(&state, timestamp)?;
                // Original mLock covers the record writes and timestamp assignment. A later
                // flush/finish IOException must not roll this already-committed field back.
                state.last_persist_timestamp_millis = timestamp;
                (bytes, state.revision)
            };
            let stream = output.as_mut().expect("opened persist stream");
            stream.write_all(&bytes)?; // ProtoOutputStream.flush, after releasing mLock.
            finish_atomic_write(&self.files.base, stream)?;
            Ok::<_, PersistError>(revision)
        })();
        match result {
            Ok(revision) => {
                let mut state = self.state.lock();
                if state.revision == revision { state.dirty = false; }
            },
            Err(PersistError::Io(error)) if native_framework::native_atomic_file::is_io_error(&error) => {
                native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "ActivityManager",
                    &format!("Unable to write historical app exit info into persistent storage: {error}"));
                self.state.lock().diagnostics
                    .push(format!("failed to persist process-exit info: {error}"));
                // Original catch(IOException) logs before failWrite(out). A null out from a
                // failed startWrite is the original no-op; a failure of failWrite escapes.
                if let Some(stream) = output.as_ref() {
                    fail_atomic_write(&self.files.base, stream).map_err(file_failure)?;
                }
            },
            Err(PersistError::Io(error)) => return Err(file_failure(error)),
            Err(PersistError::Original(error)) => return Err(error),
        }
        // This is after try/catch, not a finally: unchecked failures retain mPersistTask.
        // Once a queued Runnable starts, Java writes even if an immediate reschedule replaced
        // its field; do not add a Native token/dirty-state guard to that executing Runnable.
        self.state.lock().persist_callback = None;
        Ok(())
    }
}

// One local sum retains the actual encoding failure; it is never relabelled
// IOException or fed to the original I/O catch/failWrite branch.
enum PersistError {Io(io::Error),Original(native_framework::native_handler_runtime::CallbackFailure)}
impl From<io::Error> for PersistError {fn from(value:io::Error)->Self{Self::Io(value)}}
impl From<native_framework::native_handler_runtime::CallbackFailure> for PersistError {
    fn from(value:native_framework::native_handler_runtime::CallbackFailure)->Self{Self::Original(value)}
}

fn restore_catches_exception(error: &io::Error) -> bool {
    if let Some(error) = error.get_ref().and_then(|source| source.downcast_ref::<ProtoInputError>()) {
        // The other actual ProtoInputStream failures are Exception subclasses. Allocation
        // retains its producer's Error carrier instead of being swallowed as InvalidData.
        return !matches!(error, ProtoInputError::Allocation(_));
    }
    native_framework::native_atomic_file::is_io_error(error) || native_framework::native_atomic_file::is_runtime_exception(error)
}

fn file_failure(error: io::Error) -> native_framework::native_handler_runtime::CallbackFailure {
    match native_framework::native_atomic_file::into_policy_uncaught(error) {
        Ok(original) => unsafe { native_framework::native_handler_runtime::CallbackFailure::from_uncaught(original) },
        Err(error) => native_framework::native_handler_runtime::CallbackFailure::new(error),
    }
}

impl Drop for AppExitInfoInner {
    fn drop(&mut self) {
        if let Some(events) = self
            .kill_events
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            let _ = events
                .handler()
                .remove_callbacks_and_messages(Some(self.kill_owner_token));
        }
        if let Some(events) = self
            .io_events
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            let _ = events
                .handler()
                .remove_callbacks_and_messages(Some(self.io_owner_token));
        }
        let state = self
            .state
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for users in state.packages.values_mut() {
            for container in users.values_mut() {
                // In-memory state is released here. Persisted trace files remain owned by the
                // durable records across system_server restart and must not be unlinked.
                for record in container.records.values_mut() {
                    record.process_state_summary = None;
                    record.trace_file = None;
                }
                for record in container.recoverable_crashes.values_mut() {
                    record.process_state_summary = None;
                    record.trace_file = None;
                }
            }
        }
    }
}

/// One AppExitInfoTracker authority attached to existing AOSP kill and I/O Handlers.
#[derive(Clone)]
pub struct AppExitInfoAuthority {
    inner: Arc<AppExitInfoInner>,
}

impl AppExitInfoAuthority {
    /// Original main-process interval only. The sole ProcessErrorStateRecord caller
    /// supplies zero startOffset; the other PIDs' bytes never enter this API result.
    pub fn schedule_log_anr_trace(&self, app: &ProcessAnrReference, file: &FilePath, end: i64)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let (pid, uid, packages) = app.with_report_fields(|fields|
            (fields.pid, fields.key.uid, fields.package_names.clone()));
        let call = Arc::new(AnrTraceCall { owner: self.inner.clone(), pid, uid,
            packages, file: file.clone(), start: 0, end });
        let message = native_framework::native_pooled_lambda::PooledRunnable::obtain_message(call)?;
        let handler = lock_unpoisoned(&self.inner.kill_events).clone().ok_or_else(||
            native_framework::native_handler_runtime::CallbackFailure::new(io::Error::new(
                io::ErrorKind::Unsupported, "AppExitInfo original KillHandler is not attached")))?;
        // sendMessage sets this same Handler as target; original false is ignored.
        unsafe { handler.handler().send_message(message.as_raw()) }.map(|_| ())
    }

    pub(crate) fn add_isolated_uid(&self, isolated: u32, uid: u32) {
        let mut state = self.inner.state.lock();
        state.uid_to_isolated_uids.entry(uid).or_default().insert(isolated);
        state.isolated_uid_to_uid.insert(isolated, uid);
    }

    /// Original scheduleNoteAppKill(ProcessRecord): loaded is sampled before any raw
    /// ProcessRecord getter. This production ingress does not add DTO validation or diagnostics.
    pub(crate) fn schedule_note_app_kill(&self, app: &ProcessRecordReportReference,
        reason: &[u16], subreason: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if !self.inner.loaded.load(Ordering::Acquire) { return Ok(()); }
        let raw = app.raw_exit_info_for_kill(reason, subreason);
        self.send_original_process_event(KillEvent::OriginalNote {
            owner: Arc::clone(&self.inner), note: AppExitInfoNote::other(raw) }, 4104)
    }

    pub(crate) fn schedule_note_optimizer_kill(&self, app: &ProcessRecordReportReference,
        description: &[u16], reason: i32, subreason: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if !self.inner.loaded.load(Ordering::Acquire) { return Ok(()); }
        let process = app.raw_exit_info_for_kill(description, subreason);
        self.send_original_process_event(KillEvent::OriginalNote {
            owner: self.inner.clone(),
            note: AppExitInfoNote { process, classification: AppExitInfoClassification::Optimizer(reason) },
        }, 4104)
    }

    /// ProcessRecord.killLocked(... REASON_ANR, SUBREASON_UNKNOWN), on the same
    /// KillHandler and loaded-first capture contract as the original other kill reasons.
    pub(crate) fn schedule_note_anr_kill(&self, app: &ProcessRecordReportReference,
        description: &[u16]) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if !self.inner.loaded.load(Ordering::Acquire) { return Ok(()); }
        let raw = app.raw_exit_info_for_kill(description, SUBREASON_UNKNOWN);
        let call = Arc::new(AnrKillCall {owner:self.inner.clone(),
            note:AppExitInfoNote {process:raw, classification:AppExitInfoClassification::Anr}});
        let message=native_framework::native_pooled_lambda::PooledRunnable::obtain_message(call)?;
        let handler=lock_unpoisoned(&self.inner.kill_events).clone().ok_or_else(||
            native_framework::native_handler_runtime::CallbackFailure::new(io::Error::new(
                io::ErrorKind::Unsupported,"AppExitInfo original KillHandler is not attached")))?;
        unsafe {handler.handler().send_message(message.as_raw())}.map(|_|())
    }

    pub(crate) fn schedule_note_process_died(&self, app: &ProcessRecordReportReference)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if !self.inner.loaded.load(Ordering::Acquire) { return Ok(()); }
        let raw = app.raw_exit_info_for_death();
        self.send_original_process_event(KillEvent::OriginalProcessDied {
            owner: Arc::clone(&self.inner), death: AppExitInfoProcessDied { process: raw } }, 4103)
    }

    /// applyOomAdj's actual waiting-to-kill classification, on the same KillHandler.
    pub(crate) fn schedule_note_remove_task_kill(&self, app: &ProcessRecordReportReference,
        description: &[u16])
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if !self.inner.loaded.load(Ordering::Acquire) { return Ok(()); }
        let raw = app.raw_exit_info_for_kill(description, 22);
        self.send_original_process_event(KillEvent::OriginalNote { owner: self.inner.clone(),
            note: AppExitInfoNote { process: raw, classification: AppExitInfoClassification::UserRequested } }, 4104)
    }

    fn send_original_process_event(&self, event: KillEvent, what: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::{CallbackFailure, HandlerError};
        let handler = lock_unpoisoned(&self.inner.kill_events).clone().ok_or_else(||
            CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                "AppExitInfoTracker KillHandler is not attached")))?;
        match handler.send(event, MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub fn new(
        kill_handler: &Handler,
        io_handler: &Handler,
        files: AppExitInfoFiles,
        history_capacity: usize,
    ) -> Result<Self, native_framework::native_handler_runtime::CallbackFailure> {
        let parent = files.base.parent().ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(
            io::Error::new(io::ErrorKind::InvalidInput, "AppExitInfo store has no parent")))?;
        let directory = FilePath::from_native_path(parent).map_err(file_failure)?;
        let initialized = native_framework::native_file_utils::create_dir(&directory).map_err(exit_file_failure)?;
        let store_file = if initialized {
            Some(FilePath::from_native_path(&files.base).map_err(file_failure)?)
        } else {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                "ActivityManager", &format!("Unable to create {}", parent.display()));
            None // Original constructor returns with mProcExitInfoFile null and size zero.
        };

        let inner = Arc::new(AppExitInfoInner {
            state: ExitState::new(TrackerState::default()),
            external_sources: Mutex::new(ExternalSourceState::default()),
            loaded: AtomicBool::new(false),
            restore_scheduled: AtomicBool::new(false),
            files, store_file,
            capacity: if initialized { history_capacity } else { 0 },
            kill_events: Mutex::new(None),
            io_events: Mutex::new(None),
            kill_owner_token: ObjectToken::new(),
            io_owner_token: ObjectToken::new(),
        });
        *lock_unpoisoned(&inner.kill_events) = Some(kill_handler.typed(Arc::new(KillDispatcher {
            inner: Arc::downgrade(&inner),
        })));
        *lock_unpoisoned(&inner.io_events) = Some(io_handler.typed(Arc::new(IoDispatcher {
            inner: Arc::downgrade(&inner),
        })));
        Ok(Self { inner })
    }

    /// API-34 `onSystemReady`: recovery runs on the supplied process-shared I/O Handler.
    pub fn on_system_ready(&self) -> Result<(), AppExitInfoError> {
        if self
            .inner
            .restore_scheduled
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(AppExitInfoError::InvalidEvent(
                "AppExitInfo recovery is already scheduled".to_owned(),
            ));
        }
        let result = lock_unpoisoned(&self.inner.io_events)
            .as_ref()
            .ok_or(AppExitInfoError::QueueClosed)?
            .send(
                IoEvent::Restore,
                MessageOptions {
                    object_token: Some(self.inner.io_owner_token),
                    ..MessageOptions::default()
                },
            );
        if result.is_err() {
            self.inner.restore_scheduled.store(false, Ordering::Release);
        }
        // Handler.post returns false after its Looper quits; API-34's caller ignores that
        // boolean and continues AMS.systemReady.  Missing owner attachment above remains an
        // explicit Native error, but a closed queue is not a new readiness exception.
        Ok(())
    }

    pub fn is_loaded(&self) -> bool {
        self.inner.loaded.load(Ordering::Acquire)
    }

    pub fn remove_package(
        &self,
        package_name: &str,
        uid: u32,
        remove_uid: bool,
        user_id: i32,
    ) -> Result<(), AppExitInfoError> {
        if package_name.is_empty() || user_id < USER_ALL {
            return Err(AppExitInfoError::InvalidEvent(
                "invalid package-removal scope".to_owned(),
            ));
        }
        self.send_kill_event(KillEvent::RemovePackage {
            package_name: package_name.to_owned(),
            uid,
            remove_uid,
            user_id,
        })
    }

    pub fn remove_user(&self, user_id: i32) -> Result<(), AppExitInfoError> {
        if user_id < USER_ALL {
            return Err(AppExitInfoError::InvalidEvent(format!(
                "invalid Android user {user_id}"
            )));
        }
        self.send_kill_event(KillEvent::RemoveUser(user_id))
    }

    /// API-34 `scheduleNoteAppKill(..., REASON_CRASH, SUBREASON_UNKNOWN, ...)`.
    ///
    /// AppErrors chooses the classification and ProcessList supplies the exact process facts;
    /// this owner only queues the typed note onto the existing AppExitInfo kill Handler.
    pub fn note_managed_crash(
        &self,
        crash: AppExitInfoManagedCrash,
    ) -> Result<bool, AppExitInfoError> {
        self.queue_typed_crash_note(crash.into_note())
    }

    /// API-34 `scheduleNoteAppKill(..., REASON_CRASH_NATIVE, SUBREASON_UNKNOWN, ...)`.
    pub fn note_native_crash(
        &self,
        crash: AppExitInfoNativeCrash,
    ) -> Result<bool, AppExitInfoError> {
        self.queue_typed_crash_note(crash.into_note())
    }

    /// API-34 `scheduleNoteProcessDied` on the same kill Handler as external-source events.
    pub fn note_process_died(
        &self,
        death: AppExitInfoProcessDied,
    ) -> Result<bool, AppExitInfoError> {
        if !self.inner.loaded.load(Ordering::Acquire) {
            return Ok(false);
        }
        self.send_kill_event(KillEvent::ProcessDied(death))?;
        Ok(true)
    }

    /// API-34's `handleApplicationCrashInner("native_recoverable_crash")` to
    /// `AppErrors.sendRecoverableCrashToAppExitInfo` record boundary.
    ///
    /// The `NativeCrashListenerCrashReport` retains the listener's revalidated opaque
    /// `ProcessListNativeCrashReceipt`; the ProcessList-signed `facts` retain the fresh receipt
    /// plus the only complete raw fact this owner may consume. This owner preserves AppErrors'
    /// exact event/class predicate, requires both receipt carriers to identify the same process
    /// generation, then retains AppExitInfo's pre-restore drop behavior.
    ///
    /// No managed-crash receipt, ProcessSnapshot, PID lookup, registry, or locally derived raw
    /// field is a substitute. The raw fact remains opaque: its ProcessList owner has already
    /// revalidated the receipt and captured PID, UIDs, start sequence, package/list/user,
    /// process name, connection group, importance, PSS/RSS, and timestamp at the source point.
    pub fn note_recoverable_native_crash_from_native_listener(
        &self,
        report: &NativeCrashListenerCrashReport,
        facts: ProcessListRecoverableNativeCrashExitInfoFacts,
    ) -> Result<bool, AppExitInfoError> {
        if report.event_type() != NativeCrashListenerEventType::NativeRecoverableCrash {
            return Err(AppExitInfoError::InvalidEvent(
                "recoverable AppExitInfo entry requires NativeCrashListener event native_recoverable_crash"
                    .to_owned(),
            ));
        }
        if report.crash_info().exception_class_name.as_deref() != Some(NATIVE_CRASH_EXCEPTION_CLASS)
        {
            return Err(AppExitInfoError::InvalidEvent(
                "recoverable AppExitInfo entry requires CrashInfo.exceptionClassName=Native crash"
                    .to_owned(),
            ));
        }

        let receipt = report.process();
        if receipt.is_persistent() {
            return Err(AppExitInfoError::InvalidEvent(
                "recoverable AppExitInfo entry rejects a persistent native-crash receipt"
                    .to_owned(),
            ));
        }
        if facts.receipt() != receipt {
            return Err(AppExitInfoError::InvalidEvent(
                "recoverable AppExitInfo facts do not match the NativeCrashListener receipt"
                    .to_owned(),
            ));
        }

        self.queue_typed_crash_note(
            AppExitInfoRecoverableNativeCrash::from_process_list_facts(facts).into_note(),
        )
    }

    /// API-34 `ProcessList.handleZygoteMessages` to
    /// `AppExitInfoTracker.handleZygoteSigChld` handoff.
    ///
    /// Only ProcessList can construct the input after checking its current PID/start-sequence
    /// generation. This owner converts it to its private external-source fact and queues it on the
    /// same AppExitInfo kill Handler as ProcessRecord-death and kill notes.
    pub fn note_process_list_zygote_sigchld(
        &self,
        event: ProcessListZygoteSigChldEvent,
    ) -> Result<bool, AppExitInfoError> {
        self.queue_zygote_sigchld(AppExitInfoZygoteSigChld::from_process_list(event)?)
    }

    fn queue_typed_crash_note(&self, note: AppExitInfoNote) -> Result<bool, AppExitInfoError> {
        if !self.inner.loaded.load(Ordering::Acquire) {
            return Ok(false);
        }
        self.send_kill_event(KillEvent::Note(note))?;
        Ok(true)
    }

    fn queue_zygote_sigchld(
        &self,
        receipt: AppExitInfoZygoteSigChld,
    ) -> Result<bool, AppExitInfoError> {
        // Unlike ProcessRecord notes, API-34 external sources are accepted during restore. Their
        // non-persisted cache lives separately so the I/O Handler cannot overwrite it.
        self.send_kill_event(KillEvent::ZygoteSigChld(receipt))?;
        Ok(true)
    }

    fn send_kill_event(&self, event: KillEvent) -> Result<(), AppExitInfoError> {
        lock_unpoisoned(&self.inner.kill_events)
            .as_ref()
            .ok_or(AppExitInfoError::QueueClosed)?
            .send(
                event,
                MessageOptions {
                    object_token: Some(self.inner.kill_owner_token),
                    ..MessageOptions::default()
                },
            )
            .map_err(|_| AppExitInfoError::QueueClosed)
    }

    /// Permission-checked query used by the AMS Binder facade after D02/User fact resolution.
    pub fn query(
        &self,
        query: &AppExitInfoQuery,
        access: &AppExitInfoQueryAccess,
    ) -> Result<Vec<ApplicationExitRecord>, AppExitInfoQueryError> {
        if is_isolated_uid(access.calling_uid) {
            return Err(AppExitInfoQueryError::IsolatedCaller(access.calling_uid));
        }
        if access.target_user_id == USER_ALL
            || access.target_user_id == USER_CURRENT
            || access.target_user_id < 0
        {
            return Err(AppExitInfoQueryError::UnsupportedUser(
                access.target_user_id,
            ));
        }
        let target_user = access.target_user_id as u32;
        if user_id(access.calling_uid) != target_user && !access.cross_user_allowed {
            return Err(AppExitInfoQueryError::CrossUserDenied {
                calling_uid: access.calling_uid,
                user_id: target_user,
            });
        }

        let Some(filter_uid) = resolve_query_filter_uid(query, access)? else {
            return Ok(Vec::new());
        };

        let state = self.inner.state.lock();
        let mut results = Vec::new();
        if let Some(package_name) = query
            .package_name
            .as_deref()
            .filter(|package_name| !package_name.is_empty())
        {
            if let Some(container) = state
                .packages
                .get(package_name)
                .and_then(|users| users.get(&filter_uid))
            {
                // API-34's package-specific fast path exposes actual process-exit history only;
                // recoverable crashes join the all-package historical view below.
                collect_records(container, query.pid, false, &mut results);
            }
        } else {
            for users in state.packages.values() {
                if let Some(container) = users.get(&filter_uid) {
                    collect_records(container, query.pid, true, &mut results);
                }
            }
        }
        native_framework::native_arrays::stable_sort_by(&mut results,
            |left, right| right.timestamp_millis.cmp(&left.timestamp_millis));
        if query.max_num > 0 {
            results.truncate(query.max_num);
        }
        Ok(results)
    }

    pub fn drain_diagnostics(&self) -> Vec<String> {
        std::mem::take(&mut self.inner.state.lock().diagnostics)
    }
}

fn resolve_query_filter_uid(
    query: &AppExitInfoQuery,
    access: &AppExitInfoQueryAccess,
) -> Result<Option<u32>, AppExitInfoQueryError> {
    let Some(package_name) = query
        .package_name
        .as_deref()
        .filter(|package_name| !package_name.is_empty())
    else {
        return Ok(Some(access.calling_uid));
    };
    if is_sdk_sandbox_uid(access.calling_uid) && access.sdk_sandbox_package {
        return Ok(Some(access.calling_uid));
    }
    let Some(package_uid) = access.resolved_package_uid else {
        if !access.dump_permission_granted {
            return Err(AppExitInfoQueryError::DumpPermissionDenied {
                calling_uid: access.calling_uid,
                package_name: package_name.to_owned(),
            });
        }
        return Ok(None);
    };
    if app_id(package_uid) != app_id(access.calling_uid) && !access.dump_permission_granted {
        return Err(AppExitInfoQueryError::DumpPermissionDenied {
            calling_uid: access.calling_uid,
            package_name: package_name.to_owned(),
        });
    }
    Ok(Some(package_uid))
}

impl AppExitInfoSink for AppExitInfoAuthority {
    fn note_other_kill(&self, kill: AppExitInfoKill) -> Result<bool, AppExitInfoError> {
        kill.validate()?;
        if !self.inner.loaded.load(Ordering::Acquire) {
            return Ok(false);
        }
        self.send_kill_event(KillEvent::Note(AppExitInfoNote::other(kill)))?;
        Ok(true)
    }

    fn note_invalid_start(
        &self,
        start: AppExitInfoInvalidStart,
    ) -> Result<bool, AppExitInfoError> {
        if !self.inner.loaded.load(Ordering::Acquire) {
            return Ok(false);
        }
        self.send_kill_event(KillEvent::Note(start.into_note()))?;
        Ok(true)
    }

    fn note_managed_crash(&self, crash: AppExitInfoManagedCrash) -> Result<bool, AppExitInfoError> {
        self.queue_typed_crash_note(crash.into_note())
    }

    fn note_native_crash(&self, crash: AppExitInfoNativeCrash) -> Result<bool, AppExitInfoError> {
        self.queue_typed_crash_note(crash.into_note())
    }

    fn note_process_died(&self, death: AppExitInfoProcessDied) -> Result<bool, AppExitInfoError> {
        AppExitInfoAuthority::note_process_died(self, death)
    }
}

fn collect_records(
    container: &AppExitInfoContainer,
    filter_pid: i32,
    include_recoverable_crashes: bool,
    output: &mut Vec<ApplicationExitRecord>,
) {
    if filter_pid > 0 {
        if let Some(record) = container.records.get(&filter_pid) {
            output.push(record.clone());
        }
        if include_recoverable_crashes {
            if let Some(record) = container.recoverable_crashes.get(&filter_pid) {
                output.push(record.clone());
            }
        }
    } else {
        output.extend(container.records.values().cloned());
        if include_recoverable_crashes {
            output.extend(container.recoverable_crashes.values().cloned());
        }
    }
}

fn encode_store(state: &TrackerState, timestamp: i64) -> Result<Vec<u8>, native_framework::native_handler_runtime::CallbackFailure> {
    let mut output = Vec::new();
    write_i64_field(&mut output, 1, timestamp);
    for (package_name, users) in &state.packages {
        let mut package = Vec::new();
        write_nullable_string_field(&mut package, 1, Some(package_name));
        for (uid, container) in users {
            let mut user = Vec::new();
            write_i32_field(&mut user, 1, *uid as i32);
            for record in container.records.values() {
                write_message_field(&mut user, 2, &encode_record(record)?);
            }
            for record in container.recoverable_crashes.values() {
                write_message_field(&mut user, 3, &encode_record(record)?);
            }
            write_message_field(&mut package, 2, &user);
        }
        write_message_field(&mut output, 2, &package);
    }
    Ok(output)
}

fn encode_record(record: &ApplicationExitRecord) -> Result<Vec<u8>, native_framework::native_handler_runtime::CallbackFailure> {
    let mut output = Vec::new();
    write_i32_field(&mut output, 1, record.pid);
    write_i32_field(&mut output, 2, record.real_uid as i32);
    write_i32_field(&mut output, 3, record.package_uid as i32);
    write_i32_field(&mut output, 4, record.defining_uid as i32);
    write_nullable_string_field(&mut output, 5, record.process_name.as_deref());
    write_i32_field(&mut output, 6, record.connection_group);
    write_i32_field(&mut output, 7, record.reason);
    write_i32_field(&mut output, 8, record.subreason);
    write_i32_field(&mut output, 9, record.status);
    write_i32_field(&mut output, 10, record.importance);
    write_i64_field(&mut output, 11, record.pss_kib);
    write_i64_field(&mut output, 12, record.rss_kib);
    write_i64_field(&mut output, 13, record.timestamp_millis);
    if let Some(value)=record.description.as_deref().filter(|value|!value.is_empty()) {
        // Actual ProtoOutputStream String output boundary, after startWrite and
        // under the same original mLock. Core String.getBytes retains '?' semantics.
        #[cfg(target_os = "android")]
        let bytes=native_string_factory_sdk::utf8_bytes(value)?;
        #[cfg(not(target_os = "android"))]
        let bytes=native_charset_utils::to_utf8_bytes(value).map_err(|original| {
            // Host uses the same existing CharsetUtils/platform-string supplier;
            // its owned original leaf is retained, never classified from Display.
            let cause=original.into_cause();
            unsafe {native_framework::native_handler_runtime::CallbackFailure::from_uncaught(
                native_thread_client::UncaughtFailure {
                    error:native_thread_client::Failure {payload:cause.context,
                        destroy:cause.release,describe:cause.describe},
                    thread_death:cause.readout.operations.thread_death,
                    print_stack:cause.print_stack,readout:cause.readout,
                })}
        })?;
        write_bytes_field(&mut output,14,&bytes);
    }
    if let Some(summary) = record.process_state_summary.as_deref().filter(|value| !value.is_empty()) {
        write_bytes_field(&mut output, 15, summary);
    }
    if let Some(trace_file) = &record.trace_file {
        write_nullable_string_field(&mut output, 16, Some(&trace_file.to_string_lossy()));
    }
    // mPackageName is transient. Container indexing retains its own package name; restoring
    // that index must not populate the record's separately nullable field.
    Ok(output)
}

fn write_nullable_string_field(output: &mut Vec<u8>, field: u32, value: Option<&str>) {
    // ProtoOutputStream's FIELD_COUNT_SINGLE String omits both null and empty values.
    // A present zero-length field is still accepted by readFromProto as a non-null string.
    if let Some(value) = value.filter(|value| !value.is_empty()) {
        write_bytes_field(output, field, value.as_bytes());
    }
}

fn write_message_field(output: &mut Vec<u8>, field: u32, message: &[u8]) {
    write_bytes_field(output, field, message);
}

fn write_bytes_field(output: &mut Vec<u8>, field: u32, bytes: &[u8]) {
    write_varint(output, u64::from(field) << 3 | 2);
    write_varint(output, bytes.len() as u64);
    output.extend_from_slice(bytes);
}

fn write_i32_field(output: &mut Vec<u8>, field: u32, value: i32) {
    // ProtoOutputStream's single numeric fields omit the default zero value.
    if value != 0 { write_u64_field(output, field, value as i64 as u64); }
}

fn write_i64_field(output: &mut Vec<u8>, field: u32, value: i64) {
    if value != 0 { write_u64_field(output, field, value as u64); }
}

fn write_u64_field(output: &mut Vec<u8>, field: u32, value: u64) {
    write_varint(output, u64::from(field) << 3);
    write_varint(output, value);
}

fn write_varint(output: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        output.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    output.push(value as u8);
}

fn proto_io(error: ProtoInputError) -> io::Error {
    match error {
        ProtoInputError::Io(error) => error,
        error => io::Error::new(io::ErrorKind::InvalidData, error),
    }
}

fn decode_store_stream_with(
    reader: &mut dyn ProtoStreamSource,
    state: &ExitState,
) -> io::Result<()> {
    let mut input = ProtoInput::from_stream(reader).map_err(proto_io)?;
    decode_store_with_input(&mut input, state).map_err(proto_io)
}

fn decode_store_with_input(
    input: &mut ProtoInput<'_>,
    state: &ExitState,
) -> Result<(), ProtoInputError> {
    loop {
        match input.next_field()? {
            -1 => return Ok(()),
            1 => {
                // AppExitInfoTracker holds mLock across readLong, including a stream failure.
                let mut state = state.lock();
                state.last_persist_timestamp_millis = input.read_long(1)?;
            }
            2 => decode_package_with(input, state)?,
            _ => {}, // nextField skips the still-fresh unknown field.
        }
    }
}

#[cfg(test)]
fn decode_store(bytes: &[u8]) -> io::Result<TrackerState> {
    let state = ExitState::new(TrackerState::default());
    let mut input = ProtoInput::from_stream_bytes(bytes).map_err(proto_io)?;
    decode_store_with_input(&mut input, &state).map_err(proto_io)?;
    Ok(state.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner()))
}

fn decode_package_with(
    input: &mut ProtoInput<'_>,
    state: &ExitState,
) -> Result<(), ProtoInputError> {
    let token = input.start(2)?;
    // loadPackagesFromProto begins with an empty package name and publishes each completely
    // read user before advancing. A later malformed field cannot roll those users back.
    let mut package_name = String::new();
    loop {
        match input.next_field()? {
            -1 => break,
            1 => package_name = input.read_string(1)?,
            2 => {
                let (uid, container) = decode_user(input)?;
                state.lock().packages.entry(package_name.clone())
                    .or_default().insert(uid, container);
            }
            _ => {},
        }
    }
    input.end(token)
}

fn decode_user(input: &mut ProtoInput<'_>) -> Result<(u32, AppExitInfoContainer), ProtoInputError> {
    let token = input.start(2)?;
    let mut uid = 0;
    let mut container = AppExitInfoContainer::default();
    loop {
        match input.next_field()? {
            -1 => break,
            1 => uid = input.read_int(1)? as u32,
            2 => {
                let record = decode_record(input, 2)?;
                container.records.restore(record);
            }
            3 => {
                let record = decode_record(input, 3)?;
                container.recoverable_crashes.restore(record);
            }
            _ => {},
        }
    }
    input.end(token)?;
    Ok((uid, container))
}


fn decode_record(input: &mut ProtoInput<'_>, field: i32)
    -> Result<ApplicationExitRecord, ProtoInputError> {
    let token = input.start(field)?;
    let mut record = ApplicationExitRecord {
        pid: 0,
        real_uid: 0,
        package_uid: 0,
        defining_uid: 0,
        process_name: None,
        package_name: None,
        connection_group: 0,
        reason: 0,
        subreason: 0,
        status: 0,
        importance: 0,
        pss_kib: 0,
        rss_kib: 0,
        timestamp_millis: 0,
        description: None,
        process_state_summary: None,
        start_seq: 0,
        trace_file: None,
    };
    loop {
        match input.next_field()? {
            -1 => break,
            1 => record.pid = input.read_int(1)?,
            2 => record.real_uid = input.read_int(2)? as u32,
            3 => record.package_uid = input.read_int(3)? as u32,
            4 => record.defining_uid = input.read_int(4)? as u32,
            5 => record.process_name = Some(input.read_string(5)?),
            6 => record.connection_group = input.read_int(6)?,
            7 => record.reason = input.read_int(7)?,
            8 => record.subreason = input.read_int(8)?,
            9 => record.status = input.read_int(9)?,
            10 => record.importance = input.read_int(10)?,
            11 => record.pss_kib = input.read_long(11)?,
            12 => record.rss_kib = input.read_long(12)?,
            13 => record.timestamp_millis = input.read_long(13)?,
            14 => record.description = Some(input.read_string(14)?.to_utf16_vec()),
            15 => record.process_state_summary = Some(input.read_bytes(15)?),
            16 => {
                let path = input.read_string(16)?;
                if !path.is_empty() {
                    record.trace_file = Some(PathBuf::from(path));
                }
            }
            _ => {},
        }
    }
    input.end(token)?;
    // ApplicationExitInfo.readFromProto does not validate the PID/reason combination. The
    // live ProcessList note path enforces its own input contract; persisted records are read
    // exactly as written, including older or damaged-but-parseable values.
    Ok(record)
}


#[cfg(test)]
mod tests {
    #[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use super::*;

    fn kill(pid: i32, start_seq: u64, timestamp: i64) -> AppExitInfoKill {
        AppExitInfoKill {
            pid,
            real_uid: 10_123,
            package_uid: 10_123,
            defining_uid: 10_123,
            start_seq,
            process_name: "com.example:worker".to_owned(),
            package_name: "com.example".to_owned(),
            package_list: vec!["com.example".to_owned()],
            user_id: 0,
            subreason: 21,
            status: 0,
            timestamp_millis: timestamp,
            description: Some("stop com.example due to deletePackageX".to_utf16_vec()),
            connection_group: 0,
            importance: 400,
            pss_kib: 1_024,
            rss_kib: 2_048,
        }
    }

    #[test]
    fn exact_generation_updates_and_pid_reuse_replaces() {
        let mut container = AppExitInfoContainer::default();
        let mut first = kill(42, 7, 100).record();
        first.process_state_summary = Some(vec![1, 2, 3]);
        first.trace_file = Some(PathBuf::from("/nonexistent/owned-trace.gz"));
        container.insert(first, 4);
        let mut update = kill(42, 7, 200);
        update.subreason = 2;
        container.insert(update.record(), 4);
        assert_eq!(container.records.values().len(), 1);
        assert_eq!(container.records.get(&42).unwrap().subreason, 2);
        assert_eq!(container.records.get(&42).unwrap().timestamp_millis, 200);
        assert_eq!(container.records.get(&42).unwrap().process_state_summary.as_deref(), Some(&[1, 2, 3][..]));
        assert_eq!(
            container.records.get(&42).unwrap().trace_file.as_deref(),
            Some(Path::new("/nonexistent/owned-trace.gz"))
        );
        let mut empty_summary = kill(42, 7, 250).record();
        empty_summary.process_state_summary = Some(Vec::new());
        container.insert(empty_summary, 4);
        assert_eq!(container.records.get(&42).unwrap().process_state_summary.as_deref(), Some(&[][..]));

        container.insert(kill(42, 8, 300).record(), 4);
        assert_eq!(container.records.values().len(), 1);
        assert_eq!(container.records.get(&42).unwrap().start_seq, 8);
    }

    #[test]
    fn capacity_evicts_the_oldest_timestamp() {
        let mut container = AppExitInfoContainer::default();
        container.insert(kill(1, 1, 100).record(), 2);
        container.insert(kill(2, 2, 300).record(), 2);
        container.insert(kill(3, 3, 200).record(), 2);
        assert!(container.records.get(&1).is_none());
        assert!(container.records.get(&2).is_some());
        assert!(container.records.get(&3).is_some());

        let mut tied = AppExitInfoContainer::default();
        tied.insert(kill(2, 1, 100).record(), 2);
        tied.insert(kill(1, 2, 100).record(), 2);
        tied.insert(kill(3, 3, 200).record(), 2);
        assert_eq!(tied.records.values().map(|record| record.pid).collect::<Vec<_>>(), [2, 3]);
    }

    #[test]
    fn api34_proto_round_trip_retains_nullable_and_kill_fields() {
        let mut state = TrackerState::default();
        state
            .packages
            .entry("com.example".to_owned())
            .or_default()
            .entry(10_123)
            .or_default()
            .insert(kill(42, 7, 100).record(), 32);
        let bytes = encode_store(&state, 500).unwrap();
        let restored = decode_store(&bytes).unwrap();
        assert_eq!(restored.last_persist_timestamp_millis, 500);
        let record = &restored.packages["com.example"][&10_123].records[&42];
        assert_eq!(record.reason, REASON_OTHER);
        assert_eq!(record.start_seq, 0);
        assert_eq!(record.process_name.as_deref(), Some("com.example:worker"));
        assert_eq!(record.package_name, None);
        assert_eq!(record.process_state_summary, None);
        assert_eq!(record.status, 0);
        assert_eq!(
            record.description.as_deref(),
            Some("stop com.example due to deletePackageX".to_utf16_vec().as_slice())
        );

        // ApplicationExitInfo's default constructor leaves these reference fields null.
        // AOSP readFromProto distinguishes a missing field from a present empty field;
        // its writeToProto subsequently omits either default. The native-only extensions
        // written by older builds are unknown fields, not restored Java record values.
        let mut input = ProtoInput::from_stream_bytes(&[0x12, 0x00]).unwrap();
        assert_eq!(input.next_field().unwrap(), 2);
        let absent = decode_record(&mut input, 2).unwrap();
        assert_eq!(absent.process_name, None);
        assert_eq!(absent.package_name, None);
        assert_eq!(absent.description, None);
        assert_eq!(absent.process_state_summary, None);
        assert!(encode_record(&absent).unwrap().is_empty());

        let mut explicit_empty = Vec::new();
        write_bytes_field(&mut explicit_empty, 5, b"");
        write_bytes_field(&mut explicit_empty, 14, b"");
        write_bytes_field(&mut explicit_empty, 15, b"");
        write_bytes_field(&mut explicit_empty, 16, b"");
        write_u64_field(&mut explicit_empty, 17, 7);
        write_bytes_field(&mut explicit_empty, 18, b"com.example");
        let mut envelope = Vec::new();
        write_message_field(&mut envelope, 2, &explicit_empty);
        let mut input = ProtoInput::from_stream_bytes(&envelope).unwrap();
        assert_eq!(input.next_field().unwrap(), 2);
        let mut empty = decode_record(&mut input, 2).unwrap();
        assert_eq!(empty.process_name.as_deref(), Some(""));
        assert_eq!(empty.package_name, None);
        assert_eq!(empty.description.as_deref(), Some("".to_utf16_vec().as_slice()));
        assert_eq!(empty.process_state_summary.as_deref(), Some(&[][..]));
        assert_eq!(empty.start_seq, 0);
        assert_eq!(empty.trace_file, None);
        assert!(encode_record(&empty).unwrap().is_empty());
        // Parcel/queries retain the transient nullable package field; unlike the proto,
        // neither value-copy boundary normalizes a present empty name to null.
        empty.package_name = Some(String::new());
        let mut container = AppExitInfoContainer::default();
        container.records.restore(empty);
        let mut queried = Vec::new();
        collect_records(&container, 0, false, &mut queried);
        assert_eq!(queried[0].process_name.as_deref(), Some(""));
        assert_eq!(queried[0].package_name.as_deref(), Some(""));
        assert_eq!(queried[0].description.as_deref(), Some("".to_utf16_vec().as_slice()));
        assert_eq!(queried[0].process_state_summary.as_deref(), Some(&[][..]));
        // The existing regression also exercises the shared AtomicFile commit path.
        // AOSP accepts an accidentally-created empty base directory. A failed rename onto
        // a nonempty directory logs and retains .new; it is not a second caller rollback.
        let root = std::env::temp_dir().join(format!(
            "native-app-exit-atomic-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let base = root.join("exit-info");
        let files = AppExitInfoFiles::new(&base);
        fs::create_dir(&base).unwrap();
        files.write(&bytes).unwrap();
        let (read, error) = files.read_for_restore();
        assert!(error.is_none());
        assert_eq!(read, bytes);
        fs::remove_file(&base).unwrap();
        fs::create_dir(&base).unwrap();
        fs::write(base.join("retained"), b"existing").unwrap();
        files.write(&bytes).unwrap();
        assert_eq!(fs::read(base.join("retained")).unwrap(), b"existing");
        let pending = native_atomic_file::appended_path(&base, ".new");
        assert_eq!(fs::read(&pending).unwrap(), bytes);
        fs::remove_file(base.join("retained")).unwrap();
        files.write(&bytes).unwrap();
        let (read, error) = files.read_for_restore();
        assert!(error.is_none());
        assert_eq!(read, bytes);
        assert!(!pending.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn malformed_proto_preserves_completed_users_and_first_io_error() {
        assert_eq!(
            decode_store(&[0x0a, 0x00])
                .err()
                .expect("wire mismatch accepted")
                .kind(),
            io::ErrorKind::InvalidData
        );
        // AppExitInfoTracker commits each complete user before a later protobuf failure.
        // A malformed second user must leave the first available for catch-time trace pruning.
        let mut first_user = Vec::new();
        write_i32_field(&mut first_user, 1, 10_123);
        let mut package = Vec::new();
        write_bytes_field(&mut package, 1, b"com.example");
        write_message_field(&mut package, 2, &first_user);
        package.extend_from_slice(&[0x12, 0x7f]);
        let mut bytes = Vec::new();
        write_message_field(&mut bytes, 2, &package);
        let parsed = ExitState::new(TrackerState::default());
        let mut input = ProtoInput::from_stream_bytes(&bytes).unwrap();
        assert!(decode_store_with_input(&mut input, &parsed).is_err());
        assert!(parsed.lock().packages["com.example"].contains_key(&10_123));

        struct FailingReader<'a> { bytes: &'a [u8], position: usize }
        impl Read for FailingReader<'_> {
            fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
                if self.position == self.bytes.len() {
                    return Err(io::Error::new(io::ErrorKind::Other, "source read failed"));
                }
                let count = output.len().min(self.bytes.len() - self.position);
                output[..count].copy_from_slice(&self.bytes[self.position..self.position + count]);
                self.position += count;
                Ok(count)
            }
        }
        impl ProtoStreamSource for FailingReader<'_> {
            fn skip(&mut self, _count: i64) -> io::Result<i64> {
                panic!("small complete-user fixture has no ProtoInputStream skip")
            }
        }
        let complete_user = &bytes[..bytes.len() - 2];
        let parsed = ExitState::new(TrackerState::default());
        let error = decode_store_stream_with(&mut FailingReader {
            bytes: complete_user, position: 0,
        }, &parsed).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Other);
        assert!(parsed.lock().packages["com.example"].contains_key(&10_123));

        struct SkippingReader { bytes: Vec<u8>, position: usize, skipped: i64 }
        impl Read for SkippingReader {
            fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
                let count = output.len().min(self.bytes.len() - self.position);
                output[..count].copy_from_slice(&self.bytes[self.position..self.position + count]);
                self.position += count;
                Ok(count)
            }
        }
        impl ProtoStreamSource for SkippingReader {
            fn skip(&mut self, count: i64) -> io::Result<i64> {
                self.skipped += count;
                Ok(count) // FileInputStream may seek beyond EOF.
            }
        }
        let mut unknown = Vec::new();
        write_varint(&mut unknown, (3 << 3) | 2);
        write_varint(&mut unknown, 16_384);
        let mut stream = SkippingReader { bytes: unknown, position: 0, skipped: 0 };
        let parsed = ExitState::new(TrackerState::default());
        decode_store_stream_with(&mut stream, &parsed).unwrap();
        assert_eq!(stream.skipped, 16_384);
    }

    #[test]
    fn restore_preserves_prefix_and_can_read_gate() {
        let root = std::env::temp_dir().join(format!(
            "native-app-exit-restore-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let base = root.join("procexitinfo");
        let owned_trace = root.join("anr_owned.gz");
        let orphan_trace = root.join("anr_orphan.gz");
        fs::write(&owned_trace, b"owned").unwrap();
        fs::write(&orphan_trace, b"orphan").unwrap();

        let make_inner = || AppExitInfoInner {
            state: ExitState::new(TrackerState::default()),
            external_sources: Mutex::new(ExternalSourceState::default()),
            loaded: AtomicBool::new(false),
            restore_scheduled: AtomicBool::new(false),
            files: AppExitInfoFiles::new(&base),
            store_file: Some(FilePath::from_native_path(&base).unwrap()),
            capacity: 32,
            kill_events: Mutex::new(None),
            io_events: Mutex::new(None),
            kill_owner_token: ObjectToken::new(),
            io_owner_token: ObjectToken::new(),
        };

        // AtomicFile may have a readable backup, but Java's File.canRead first checks the
        // base. With no base, even an otherwise orphan trace must not be removed.
        fs::write(native_atomic_file::appended_path(&base, ".bak"), b"backup").unwrap();
        let absent_base = make_inner();
        absent_base.restore().unwrap_or_else(|_| panic!("base readability check failed"));
        assert!(absent_base.loaded.load(Ordering::Acquire));
        assert!(owned_trace.exists());
        assert!(orphan_trace.exists());

        let mut persisted = TrackerState::default();
        let mut record = kill(42, 7, 100).record();
        record.trace_file = Some(owned_trace.clone());
        persisted.packages.entry("com.example".to_owned()).or_default()
            .entry(10_123).or_default().insert(record, 32);
        let mut bytes = encode_store(&persisted, 500).unwrap();
        bytes.push(0); // Invalid trailing tag, after one complete user has been published.
        fs::write(&base, bytes).unwrap();
        fs::remove_file(native_atomic_file::appended_path(&base, ".bak")).unwrap();

        let corrupt_base = make_inner();
        corrupt_base.restore().unwrap_or_else(|_| panic!("base readability check failed"));
        assert!(corrupt_base.loaded.load(Ordering::Acquire));
        assert!(corrupt_base.state.lock().unwrap().packages["com.example"][&10_123]
            .records.contains_key(&42));
        assert!(owned_trace.exists());
        assert!(!orphan_trace.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn kill_validation_preserves_uid_user_and_generation_identity() {
        assert!(kill(42, 7, 100).validate().is_ok());
        let mut stale = kill(42, 0, 100);
        assert!(stale.validate().is_err());
        stale.start_seq = 7;
        stale.real_uid = 1_010_123;
        assert!(stale.validate().is_err());
    }

    #[test]
    fn invalid_start_records_pid_zero_without_relaxing_other_kills() {
        let mut raw = kill(0, 7, 100);
        raw.subreason = SUBREASON_UNKNOWN;
        assert!(raw.validate().is_err());
        let note = AppExitInfoInvalidStart::from_process_list(raw).unwrap().into_note();
        let record = note.record();
        assert_eq!(record.pid, 0);
        assert_eq!(record.reason, REASON_OTHER);
        assert_eq!(record.subreason, SUBREASON_INVALID_START);
        let mut state = TrackerState::default();
        state.packages.entry("com.example".to_owned()).or_default()
            .entry(10_123).or_default().insert(record, 32);
        let encoded = encode_store(&state, 500).unwrap();
        let restored = decode_store(&encoded).unwrap();
        assert_eq!(restored.packages["com.example"][&10_123].records[&0].start_seq, 0);

        let mut wrong_reason = state;
        wrong_reason.packages.get_mut("com.example").unwrap().get_mut(&10_123)
            .unwrap().records.get_mut(&0).unwrap().reason = REASON_CRASH;
        // The live note path rejects this tuple, but AOSP's proto reader retains it if it
        // already exists on disk; restore must not turn that row into a parse exception.
        assert_eq!(decode_store(&encode_store(&wrong_reason, 500).unwrap()).unwrap()
            .packages["com.example"][&10_123].records[&0].reason, REASON_CRASH);
        let mut negative_pid = kill(-1, 7, 100);
        negative_pid.subreason = SUBREASON_UNKNOWN;
        assert!(AppExitInfoInvalidStart::from_process_list(negative_pid).is_err());
    }

    #[test]
    fn invalid_start_pid_zero_overrides_latest_existing_shared_record() {
        let mut state = TrackerState::default();
        let older = kill(42, 7, 100).record();
        let latest = kill(43, 8, 200).record();
        for package in ["com.example", "com.example.alias"] {
            let container = state.packages.entry(package.to_owned()).or_default()
                .entry(10_123).or_default();
            container.insert(older.clone(), 32);
            container.insert(latest.clone(), 32);
        }
        let mut raw = kill(0, 9, 300);
        raw.subreason = SUBREASON_UNKNOWN;
        raw.description = Some("package changed during start".to_utf16_vec());
        let replacement = AppExitInfoInvalidStart::from_process_list(raw.clone())
            .unwrap().into_note().record();
        assert!(override_latest_for_zero_pid_note(&mut state, &raw, &replacement, 350));
        for package in ["com.example", "com.example.alias"] {
            let records = &state.packages[package][&10_123].records;
            assert!(!records.contains_key(&0));
            assert_eq!(records[&42].subreason, 21);
            assert_eq!(records[&43].subreason, SUBREASON_INVALID_START);
            assert_eq!(records[&43].timestamp_millis, 350);
            assert_eq!(records[&43].description.as_deref(),
                Some("package changed during start".to_utf16_vec().as_slice()));
        }
    }
}

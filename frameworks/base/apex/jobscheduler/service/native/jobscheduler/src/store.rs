// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 JobStore's persisted job set and first-load boundary.
//!
//! The store reads every file in the original `/data/system/job` directory before reporting
//! readiness. Original per-job/per-file Exception recovery is distinct from an escaping
//! Error or opaque Native failure; those must not publish a false completed load.

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(target_os = "android")]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_job_info::{JobInfo, JobInfoBuilder};
use crate::native_job_store::job_status::JobStatusState;
use native_network_request_client::NetworkRequestBuilder;
use native_framework::native_persistable_bundle::PersistableBundle;
use native_handler_runtime::CallbackFailure;
use native_framework::native_xml::{serializer::ResolvedSerializer, Event, ResolvedReader};
use std::fmt;
use std::sync::{Arc, Mutex};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const SYSTEM_UID: i32 = 1000;
const NO_EARLIEST_RUNTIME: i64 = 0;
const NO_LATEST_RUNTIME: i64 = i64::MAX;

#[derive(Debug)]
/// An original JobStore read, build, or AtomicFile write failure before publication.
pub enum StoreError {
    /// Same canonical original failure; unknown or Error readout never becomes a
    /// checked file error, text-only dependency or successful load completion.
    Original(CallbackFailure),
    /// The original read runnable could not enumerate the job directory and never counted down
    /// its phase-480 latch. This is not a corrupt individual AtomicFile.
    Directory(std::io::Error),
    /// A required native authority did not produce the JobStatus construction fact. Unlike a
    /// malformed persisted row, discarding this file would publish a falsely smaller JobSet.
    Dependency(String),
    /// Disk creation, enumeration, read, or atomic commit failed.
    Io(std::io::Error),
    /// Persisted schema or a required job attribute cannot be represented safely.
    Invalid(String),
    /// The shared JobInfo owner rejected a persisted record.
    JobInfo(native_framework::native_job_info::Error),
    /// The shared NetworkRequest owner rejected persisted network constraints.
    Network(native_network_request_client::Error),
    /// The original XML serializer rejected a write.
    Xml(Box<dyn std::error::Error + Send + Sync>),
}
impl fmt::Display for StoreError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Original(error) => error.fmt(out),
            Self::Directory(error) => write!(out, "JobStore directory: {error}"),
            Self::Dependency(error) => write!(out, "JobStatus dependency: {error}"),
            Self::Io(error) => error.fmt(out),
            Self::Invalid(message) => out.write_str(message),
            Self::JobInfo(error) => error.fmt(out),
            Self::Network(error) => error.fmt(out),
            Self::Xml(error) => error.fmt(out),
        }
    }
}
impl std::error::Error for StoreError {}
impl StoreError {
    /// Reads only a real canonical CF held by this same owner; never classifies
    /// a native diagnostic string or an absent legacy error kind.
    pub fn original_failure(&self) -> Option<CallbackFailure> {
        match self {
            Self::Original(error) => Some(error.clone()),
            Self::JobInfo(error) => error.original_failure(),
            _ => None,
        }
    }
    fn dependency(self) -> Self {
        if self.original_failure().is_some() { self }
        else { Self::Dependency(self.to_string()) }
    }
}
impl From<CallbackFailure> for StoreError {
    fn from(value: CallbackFailure) -> Self { Self::Original(value) }
}
impl From<std::io::Error> for StoreError {
    fn from(value: std::io::Error) -> Self { Self::Io(value) }
}
impl From<native_framework::native_job_info::Error> for StoreError {
    fn from(value: native_framework::native_job_info::Error) -> Self {
        match value.original_failure() {
            Some(original) => Self::Original(original),
            None => Self::JobInfo(value),
        }
    }
}
impl From<native_network_request_client::Error> for StoreError {
    fn from(value: native_network_request_client::Error) -> Self { Self::Network(value) }
}
impl From<Box<dyn std::error::Error + Send + Sync>> for StoreError {
    fn from(value: Box<dyn std::error::Error + Send + Sync>) -> Self {
        let value = match value.downcast::<CallbackFailure>() {
            Ok(original) => return Self::Original(*original),
            Err(value) => value,
        };
        // XML/PB use the same owned io::Error for parser/stream exceptions.
        // This is safe same-platform downcast, not an ABI/private-vtable cast.
        match value.downcast::<std::io::Error>() {
            Ok(error) => Self::Io(*error),
            Err(error) => Self::Xml(error),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
/// JobSet identity: scheduling UID, nullable namespace, and JobInfo ID.
pub struct JobKey {
    /// UID which scheduled the job; it is not necessarily the source UID.
    pub calling_uid: i32,
    /// Null selects the original default namespace.
    pub namespace: Option<String>,
    /// JobInfo ID unique within this UID and namespace.
    pub job_id: i32,
}

#[derive(Clone)]
/// JobStatus fields that JobStore persists in addition to its shared JobInfo object.
pub struct StoredJob {
    /// JobSet identity used for replace and cancel.
    pub key: JobKey,
    /// JobStatus constructor's nullable SHA-256 namespace hash for statsd.
    pub namespace_hash: Option<String>,
    /// Java's signed namespace hash shifted into the original logging ID.
    pub logging_id: i64,
    /// Retained JobInfo from the one framework owner.
    pub info: JobInfo,
    /// Source UID resolved by PackageManager, with JobStatus's fallback applied.
    pub source_uid: i32,
    /// One mutable JobStatus standby bucket: AppStandby/Quota callbacks and all later
    /// controller reads must observe the same object after disk inflation.
    pub standby_bucket: Arc<Mutex<i32>>,
    /// Source package after the original legacy Sync job fixup and UID fallback.
    pub source_package: Option<String>,
    /// Source user after PackageManager resolution or calling-UID fallback.
    pub source_user_id: i32,
    /// Nullable source attribution tag; cleared on JobStatus source fallback.
    pub source_tag: Option<String>,
    /// JobStatus-only flags serialized in the job tag when nonzero.
    pub internal_flags: i32,
    /// Earliest elapsed-realtime execution bound restored from UTC.
    pub earliest_elapsed: i64,
    /// Latest elapsed-realtime execution bound restored from UTC.
    pub latest_elapsed: i64,
    /// JobStatus.mOriginalLatestRunTimeElapsed, retained across a failed periodic execution.
    pub original_latest_elapsed: i64,
    /// Original UTC bounds retained while the boot wall clock is not trusted.
    pub persisted_utc: Arc<Mutex<Option<(i64, i64)>>>,
    /// Persisted wall-clock timestamp of the last successful execution.
    pub last_successful_run_time: i64,
    /// Persisted wall-clock timestamp of the last failed execution.
    pub last_failed_run_time: i64,
    /// Cumulative execution duration in milliseconds.
    pub cumulative_execution_time: Arc<Mutex<i64>>,
    /// JobStatus's URI-only media candidate bit. JobStore never persists TriggerContentUris,
    /// so every restored JobStatus starts false even if a pre-reboot job had that constraint.
    pub has_exempted_media_uris_only: bool,
    /// Current JobStatus media-backup exemption, initially false on disk inflation.
    pub media_backup_exemption: bool,
    /// JobStatus.serviceProcessName is one mutable field on the same restored JobStatus, not
    /// a value copied independently by JobStore's writer snapshot or controller selection.
    pub service_process_name: Arc<Mutex<Option<String>>>,
    /// JobStatus.prepareLocked state, shared with its JobStore/controller references. Restored
    /// records are prepared immediately after inflation; reschedule copies prepare after the
    /// old record is removed and before startTrackingJobLocked.
    pub(crate) prepared: Arc<Mutex<bool>>,
    /// The same mutable JobStatus instance is observed by the JobStore and all controllers.
    /// Disk parsing leaves it absent until source UID and standby bucket construction finishes.
    pub(crate) runtime: Arc<Mutex<Option<JobStatusState>>>,
}

pub(crate) struct FreshJob {
    pub info: JobInfo,
    pub calling_uid: i32,
    pub namespace: Option<String>,
    pub source_package: Option<String>,
    pub source_user: i32,
    pub source_tag: Option<String>,
    pub resolved_source_uid: i32,
    pub bucket: i32,
    pub earliest: i64,
    pub latest: i64,
}

impl StoredJob {
    /// Fresh JobStatus constructor. Timing/standby and the Package lookup are performed by
    /// the caller in their original order before entering this constructor.
    pub(crate) fn fresh(spec: FreshJob) -> Result<Self, StoreError> {
        let FreshJob { info, calling_uid, namespace, source_package, source_user,
            source_tag, resolved_source_uid, bucket, earliest, latest } = spec;
        let (service_package, _) = info.service().ok_or_else(||
            StoreError::Dependency("JobStatus has no service component".to_owned()))?;
        let (source_uid, source_user_id, source_package, source_tag) =
            if resolved_source_uid < 0 {
                (calling_uid, calling_uid / 100_000, Some(service_package), None)
            } else {
                (resolved_source_uid, source_user, source_package, source_tag)
            };
        // AOSP assigns this.job before this local source-UID-scoped copy is constructed.
        if let Some(request) = info.required_network() {
            let mut request_builder = NetworkRequestBuilder::from_request(&request);
            request_builder.set_uids(Some(&[(source_uid, source_uid)]))?;
            let mut builder = JobInfoBuilder::from_job(&info);
            builder.set_required_network(Some(&request_builder.build()));
            let _local_job = builder.build(false, false)?;
        }
        let fields = info.fields();
        let namespace_hash = namespace_hash_for_logging(namespace.as_deref());
        let logging_id = namespace.as_deref().map_or(i64::from(fields.id), |value|
            (i64::from(java_namespace_hash(value)) << 31) | i64::from(fields.id));
        let runtime = JobStatusState::restored(&info, earliest, latest, bucket, 0);
        Ok(Self {
            key: JobKey { calling_uid, namespace, job_id: fields.id }, namespace_hash,
            logging_id, info, source_uid, standby_bucket: Arc::new(Mutex::new(bucket)),
            source_package, source_user_id, source_tag, internal_flags: 0,
            earliest_elapsed: earliest, latest_elapsed: latest,
            original_latest_elapsed: latest, persisted_utc: Arc::new(Mutex::new(None)),
            last_successful_run_time: 0, last_failed_run_time: 0,
            cumulative_execution_time: Arc::new(Mutex::new(0)),
            has_exempted_media_uris_only: false, media_backup_exemption: false,
            service_process_name: Arc::new(Mutex::new(None)),
            prepared: Arc::new(Mutex::new(false)),
            runtime: Arc::new(Mutex::new(Some(runtime))),
        })
    }

    /// Recreates the original JobStatus constructor's mutable state after failure or a periodic
    /// finish. `resolved_source_uid` is a fresh PackageManager query performed by the caller at
    /// this constructor point; -1 selects JobStatus's scheduling-UID fallback.
    pub(crate) fn rescheduled(&self, spec: RescheduleSpec,
        resolved_source_uid: i32) -> Result<Self, StoreError> {
        let (service_package, _) = self.info.service().ok_or_else(||
            StoreError::Dependency("JobStatus service before reschedule".to_owned()))?;
        let (source_uid, source_user_id, source_package, source_tag) =
            if resolved_source_uid < 0 {
                (self.key.calling_uid, self.key.calling_uid / 100_000,
                    Some(service_package), None)
            } else {
                (resolved_source_uid, self.source_user_id,
                    self.source_package.clone(), self.source_tag.clone())
            };
        // The original source-UID request builder runs but only changes the constructor's
        // local JobInfo parameter; this.job continues to retain the original JobInfo object.
        if let Some(request) = self.info.required_network() {
            let mut request_builder = NetworkRequestBuilder::from_request(&request);
            request_builder.set_uids(Some(&[(source_uid, source_uid)]))?;
            let mut job_builder = JobInfoBuilder::from_job(&self.info);
            job_builder.set_required_network(Some(&request_builder.build()));
            let _local_job = job_builder.build(false, false)?;
        }
        let previous = self.runtime.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(|| StoreError::Dependency(
                "JobStatus runtime before reschedule".to_owned()))?.clone();
        let mut state = JobStatusState::restored(&self.info, spec.earliest,
            spec.latest, self.standby_bucket(), spec.internal_flags);
        state.num_failures = spec.failures;
        state.num_system_stops = spec.system_stops;
        if spec.failures.wrapping_add(spec.system_stops) == 1 {
            state.required &= !crate::native_job_store::job_status::FLEXIBLE;
            state.num_required_flexible = 0;
        }
        state.dynamic |= previous.dynamic;
        state.ready_dynamic = false;
        Ok(Self {
            key: self.key.clone(), namespace_hash: self.namespace_hash.clone(),
            logging_id: self.logging_id, info: self.info.clone(), source_uid,
            standby_bucket: Arc::new(Mutex::new(self.standby_bucket())), source_package,
            source_user_id, source_tag, internal_flags: spec.internal_flags,
            earliest_elapsed: spec.earliest, latest_elapsed: spec.latest,
            original_latest_elapsed: spec.original_latest,
            persisted_utc: Arc::new(Mutex::new(None)),
            last_successful_run_time: spec.last_success,
            last_failed_run_time: spec.last_failed,
            cumulative_execution_time: Arc::new(Mutex::new(spec.cumulative)),
            has_exempted_media_uris_only: self.has_exempted_media_uris_only,
            media_backup_exemption: false,
            service_process_name: Arc::new(Mutex::new(None)),
            prepared: Arc::new(Mutex::new(false)),
            runtime: Arc::new(Mutex::new(Some(state))),
        })
    }

    pub(crate) fn prepare(&self) {
        let mut prepared = self.prepared.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *prepared {
            let _ = native_log_wtf::wtf_message(native_log_wtf::SYSTEM, "JobStatus",
                &format!("Already prepared: {}", self.key.job_id));
        }
        else { *prepared = true; }
    }

    pub(crate) fn unprepare(&self) {
        let mut prepared = self.prepared.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !*prepared {
            let _ = native_log_wtf::wtf_message(native_log_wtf::SYSTEM, "JobStatus",
                &format!("Hasn't been prepared: {}", self.key.job_id));
        }
        else { *prepared = false; }
    }

    /// JobStore's asynchronous writer uses JobStatus's persistence copy constructor while
    /// holding the service monitor. Controller copies keep the live Arc fields; this copy
    /// freezes their values before the monitor is released for IoThread disk I/O.
    fn persistence_copy(&self) -> Self {
        let mut copy = self.clone();
        copy.standby_bucket = Arc::new(Mutex::new(self.standby_bucket()));
        copy.persisted_utc = Arc::new(Mutex::new(*self.persisted_utc.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)));
        copy.cumulative_execution_time = Arc::new(Mutex::new(*self.cumulative_execution_time.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)));
        copy.service_process_name = Arc::new(Mutex::new(self.service_process_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()));
        copy.runtime = Arc::new(Mutex::new(self.runtime.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()));
        copy
    }

    pub(crate) fn standby_bucket(&self) -> i32 {
        *self.standby_bucket.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// JobStatus.setStandbyBucket changes the same field consulted by Quota, TARE, stats and
    /// later JobStore copies. Its restricted dynamic bits are updated before publishing the
    /// new bucket, under the caller's JobSchedulerService.mLock.
    pub(crate) fn set_standby_bucket(&self, bucket: i32) -> Result<(), StoreError> {
        let mut current = self.standby_bucket.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let old = *current;
        let mut state = self.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = state.as_mut().ok_or_else(|| StoreError::Dependency(
            "JobStatus runtime before standby bucket change".to_owned()))?;
        if bucket == 5 {
            const RESTRICTED: u32 = crate::native_job_store::job_status::BATTERY_NOT_LOW
                | crate::native_job_store::job_status::CHARGING | crate::native_job_store::job_status::CONNECTIVITY
                | crate::native_job_store::job_status::IDLE;
            let mask = if state.required & crate::native_job_store::job_status::CONNECTIVITY != 0 {
                RESTRICTED
            } else { RESTRICTED & !crate::native_job_store::job_status::CONNECTIVITY };
            state.dynamic |= mask;
        } else if old == 5 {
            state.dynamic &= !(crate::native_job_store::job_status::BATTERY_NOT_LOW
                | crate::native_job_store::job_status::CHARGING | crate::native_job_store::job_status::CONNECTIVITY
                | crate::native_job_store::job_status::IDLE);
        }
        state.ready_dynamic = state.dynamic != 0
            && state.dynamic == (state.satisfied & state.dynamic);
        *current = bucket;
        Ok(())
    }

    /// JobStatus.getEffectivePriority reads the one mutable failure count at each use.
    pub(crate) fn effective_priority(&self) -> Result<i32, StoreError> {
        let fields = self.info.fields();
        let runtime = self.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let runtime = runtime.as_ref().ok_or_else(|| StoreError::Dependency(
            "JobStatus runtime before effective-priority read".to_owned()))?;
        let requested_uij = fields.flags & (1 << 5) != 0;
        let demoted = self.internal_flags & (1 << 1) != 0
            || requested_uij && self.internal_flags & (1 << 2) != 0;
        let raw = fields.priority.min(if demoted { 400 } else { 500 });
        if runtime.num_failures < 2 || requested_uij && !demoted { return Ok(raw); }
        if fields.flags & (1 << 4) != 0 { return Ok(400); }
        Ok(raw.min(match runtime.num_failures / 2 {
            1 => 300, 2 => 200, _ => 100,
        }))
    }

    /// JobStatus's constructor derives this from namespace, source tag, and the same JobInfo
    /// service. It is reused for both WakeLock tag and BatteryStats/StatsLog attribution.
    pub(crate) fn battery_name(&self) -> Option<String> {
        let (package, class) = self.info.service()?;
        let prefix = self.key.namespace.as_ref()
            .map_or_else(String::new, |namespace| format!("@{namespace}@"));
        if let Some(tag) = &self.source_tag {
            return Some(format!("{prefix}{tag}:{package}"));
        }
        let short_class = class.strip_prefix(&package).filter(|suffix| suffix.starts_with('.'))
            .unwrap_or(&class);
        Some(format!("{prefix}{package}/{short_class}"))
    }

    pub(crate) fn wake_lock_tag(&self) -> Option<String> {
        Some(format!("*job*/{}#{}", self.battery_name()?, self.key.job_id))
    }

    /// JobServiceContext clears the original mutable UTC pair once execution starts; the
    /// JobStore writer sees the same JobStatus field after this transition.
    pub(crate) fn clear_persisted_utc_times(&self) {
        *self.persisted_utc.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

/// Scalar inputs to one JobStatus rescheduling constructor, sampled before controller transfer.
pub(crate) struct RescheduleSpec {
    pub(crate) earliest: i64,
    pub(crate) latest: i64,
    pub(crate) original_latest: i64,
    pub(crate) failures: i32,
    pub(crate) system_stops: i32,
    pub(crate) last_success: i64,
    pub(crate) last_failed: i64,
    pub(crate) cumulative: i64,
    pub(crate) internal_flags: i32,
}

extern "C" {
    #[link_name = "SHA256"]
    fn sha256(input: *const u8, length: usize, output: *mut u8) -> *mut u8;
}

fn java_namespace_hash(namespace: &str) -> i32 {
    namespace.encode_utf16().fold(0_i32, |hash, unit|
        hash.wrapping_mul(31).wrapping_add(i32::from(unit)))
}

fn namespace_hash_for_logging(namespace: Option<&str>) -> Option<String> {
    let namespace = namespace?;
    if namespace.chars().all(|character| character <= '\u{20}') {
        return Some(namespace.to_owned());
    }
    let mut digest = [0_u8; 32];
    let result = unsafe { sha256(namespace.as_ptr(), namespace.len(), digest.as_mut_ptr()) };
    if result.is_null() {
        let _ = native_log_wtf::wtf_message(native_log_wtf::SYSTEM, "JobStatus",
            "Couldn't hash namespace input");
        return Some("failed_namespace_hash".to_owned());
    }
    Some(digest.iter().map(|byte| format!("{byte:02X}")).collect())
}

#[derive(Clone, Copy, Debug)]
/// First-load and last-save counters exposed by JobSchedulerInternal.
pub struct PersistStats {
    /// Number of jobs read at the first boot load.
    pub all_loaded: i32,
    /// Number of first-load jobs scheduled by system UID.
    pub system_loaded: i32,
    /// Number of first-load system jobs targeting SyncJobService.
    pub sync_loaded: i32,
    /// Number of persisted jobs written during the most recent save.
    pub all_saved: i32,
    /// Number of system-UID jobs written during the most recent save.
    pub system_saved: i32,
    /// Number of system SyncJobService jobs written during the most recent save.
    pub sync_saved: i32,
}
impl Default for PersistStats {
    fn default() -> Self {
        Self { all_loaded: -1, system_loaded: -1, sync_loaded: -1,
            all_saved: -1, system_saved: -1, sync_saved: -1 }
    }
}
impl fmt::Display for PersistStats {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "FirstLoad: {}/{}/{} LastSave: {}/{}/{}",
            self.all_loaded, self.system_loaded, self.sync_loaded,
            self.all_saved, self.system_saved, self.sync_saved)
    }
}

/// The JobSchedulerService-owned JobSet and original per-UID AtomicFile directory.
#[derive(Clone)]
pub struct JobStore {
    data_dir: PathBuf,
    jobs: Vec<StoredJob>,
    stats: PersistStats,
    rtc_good: bool,
    xml_timestamp: i64,
    legacy_file_present: bool,
}

impl JobStore {
    /// Snapshot JobStatus values under JobSchedulerService.mLock before the IoThread write.
    /// `Clone` alone intentionally preserves live controller identity and is not a disk copy.
    pub(crate) fn persistence_copy(&self) -> Self {
        let mut copy = self.clone();
        copy.jobs = self.jobs.iter().filter(|job| job.info.fields().persisted)
            .map(StoredJob::persistence_copy).collect();
        copy
    }

    /// JobStore constructor work on JobSchedulerService's constructor thread, after its
    /// LocalService publication but before initAsync is posted to IoThread.
    pub fn prepare(data_dir: PathBuf) -> Result<Self, StoreError> {
        let job_dir = data_dir.join("system/job");
        fs::create_dir_all(&job_dir)?;
        let old_file = job_dir.join("jobs.xml");
        let old_backup = native_framework::native_atomic_file::appended_path(&old_file, ".bak");
        let legacy_file_present = native_framework::native_atomic_file::atomic_file_exists(&old_file)?;
        let timestamp_source = if old_file.exists() { &old_file }
            else if old_backup.exists() { &old_backup } else { &job_dir };
        let xml_timestamp = fs::metadata(timestamp_source)?.modified()?
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default().as_millis() as i64;
        let now_wall = wall_time_millis();
        let rtc_good = now_wall > xml_timestamp;
        Ok(Self { data_dir, jobs: Vec::new(), stats: PersistStats::default(),
            rtc_good, xml_timestamp, legacy_file_present })
    }

    /// Original JobStore.initAsync disk read on IoThread under the service's JobSet monitor.
    /// A broken AtomicFile loses only that file; earlier successfully restored files remain
    /// in the same JobSet when the phase-480 latch is released.
    pub fn load_into(mut self,
        package_uid: impl Fn(&str, i32) -> Result<i32, StoreError>,
        standby_bucket: impl Fn(&str, i32, i64) -> Result<i32, StoreError>,
    ) -> Result<Self, StoreError> {
        let job_dir = self.data_dir.join("system/job");
        let now_wall = wall_time_millis();
        let now_elapsed = native_system_clock_client::elapsed_realtime();
        self.stats.all_loaded = 0;
        self.stats.system_loaded = 0;
        self.stats.sync_loaded = 0;
        // API 34 calls listFiles once, then reads each AtomicFile under JobScheduler's mLock.
        // readJobMapImpl produces a complete list before any job from that file is inserted.
        for entry in fs::read_dir(&job_dir).map_err(StoreError::Directory)? {
            let entry = entry.map_err(StoreError::Directory)?;
            if !entry.file_type().map_err(StoreError::Directory)?.is_file() { continue; }
            let path = entry.path();
            let loaded = (|| {
                let input = native_framework::native_atomic_file::open_atomic_read(&path)?;
                let mut reader = ResolvedReader::from_input_stream(input)?;
                let mut jobs = read_file(&mut reader, self.rtc_good, now_wall, now_elapsed,
                    &path)?;
                for job in &mut jobs {
                    let service_package = job.info.service().ok_or_else(||
                        invalid("restored JobInfo has no service component"))?.0;
                    *job.standby_bucket.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = standby_bucket(job.source_package.as_deref()
                        .unwrap_or(&service_package), job.source_user_id, now_elapsed)
                        .map_err(StoreError::dependency)?;
                    // JobStatus consults PackageManager for the source UID. A failed lookup
                    // falls back to the scheduling UID and service package, not user 0.
                    let resolved_uid = match (&job.source_package, job.source_user_id) {
                        (Some(package), user) if user >= 0 => package_uid(package, user)
                            .map_err(StoreError::dependency)?,
                        _ => -1,
                    };
                    if resolved_uid < 0 {
                        job.source_uid = job.key.calling_uid;
                        job.source_user_id = job.key.calling_uid / 100_000;
                        job.source_package = job.info.service().map(|(package, _)| package);
                        job.source_tag = None;
                    } else {
                        job.source_uid = resolved_uid;
                    }
                    // JobStatus's constructor builds a source-UID-scoped copy after resolving
                    // attribution, but assigns it only to the constructor's local `job`
                    // parameter. Its earlier `this.job = job` final field is unchanged. Keep
                    // the original builder/validation effects without changing the persisted
                    // JobInfo observed by getJob() and pending-job queries.
                    if let Some(request) = job.info.required_network() {
                        let mut request_builder = NetworkRequestBuilder::from_request(&request);
                        request_builder.set_uids(Some(&[(job.source_uid, job.source_uid)]))
                            .map_err(|error| StoreError::Dependency(error.to_string()))?;
                        let mut job_builder = JobInfoBuilder::from_job(&job.info);
                        job_builder.set_required_network(Some(&request_builder.build()));
                        let _local_job = job_builder.build(false, false)
                            .map_err(StoreError::from)?;
                    }
                    let mut runtime = JobStatusState::restored(&job.info,
                        job.earliest_elapsed, job.latest_elapsed, job.standby_bucket(),
                        job.internal_flags);
                    // ReadJobMapImpl prepares each status and assigns the one nowElapsed
                    // sampled before file traversal, before JobSet.add/phase-600 tracking.
                    runtime.enqueue_time = now_elapsed;
                    *job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                        Some(runtime);
                    job.prepare();
                }
                Ok::<_, StoreError>(jobs)
            })();
            // Legacy JobInfo errors have an existing producer-owned adapter;
            // new CF completions pass through it unchanged, never through details/text.
            let loaded = loaded.map_err(|error| match error {
                StoreError::JobInfo(error) => StoreError::Original(
                    native_framework::native_job_scheduler_client::job_info_failure(error)),
                error => error,
            });
            let jobs = match loaded {
                Ok(jobs) => jobs,
                Err(error) => {
                    if let Some(original) = error.original_failure() {
                        catch_file_original(&path, original, false)?;
                        continue;
                    }
                    if native_dependency_error(&error) { return Err(error); }
                    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
                    let error = match error {
                        StoreError::Io(error) if error.kind() == std::io::ErrorKind::NotFound => {
                            native_log_output::error(native_log_output::SYSTEM, "JobStore",
                                &format!("Could not find jobs file: {name}"));
                            continue;
                        },
                        StoreError::Io(error) if native_framework::native_xml::exception_readout(&error).is_some()
                            || native_framework::native_xml::file_exception(&error).is_some() => {
                            // Retain the parser/stream producer's actual Throwable even
                            // for non-IO failures. Only its declared checked branch selects
                            // the first catch; Error/opaque still escape the Exception catch.
                            let checked = native_framework::native_xml::file_exception(&error).is_some();
                            let original = match native_framework::native_xml::into_uncaught(error) {
                                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                                Err(error) => return Err(StoreError::Original(CallbackFailure::new(error))),
                            };
                            catch_file_original(&path, original, checked)?;
                            continue;
                        },
                        error => error,
                    };
                    // Existing native schema/stream diagnostics without a declared CF
                    // remain that legacy branch, not newly invented Java Throwable facts.
                    native_log_wtf::wtf_message(native_log_wtf::SYSTEM, "JobStore",
                        &format!("Error in {name}: {error}"))
                        .map_err(|failure| StoreError::Original(failure.into_callback_failure()))?;
                    continue;
                },
            };
            for job in jobs {
                self.stats.all_loaded += 1;
                if job.key.calling_uid == SYSTEM_UID {
                    self.stats.system_loaded += 1;
                    if is_sync_job(&job) { self.stats.sync_loaded += 1; }
                }
                // JobSet.add replaces the same uid/namespace/id identity with the later row.
                if let Some(index) = self.jobs.iter().position(|old| old.key == job.key) {
                    self.jobs[index] = job;
                } else {
                    self.jobs.push(job);
                }
            }
        }
        Ok(self)
    }

    /// Complete prepare/read convenience used only when an owner needs both original stages.
    pub fn load(data_dir: PathBuf,
        package_uid: impl Fn(&str, i32) -> Result<i32, StoreError>,
        standby_bucket: impl Fn(&str, i32, i64) -> Result<i32, StoreError>)
        -> Result<Self, StoreError> {
        Self::prepare(data_dir)?.load_into(package_uid, standby_bucket)
    }

    /// Returns the caller's pending JobInfo values in one nullable namespace.
    pub fn jobs_for_uid_namespace(&self, uid: i32, namespace: Option<&str>) -> Vec<JobInfo> {
        self.jobs.iter().rev().filter(|job| job.key.calling_uid == uid
            && job.key.namespace.as_deref() == namespace)
            .map(|job| job.info.clone()).collect()
    }

    /// Original JobSchedulerInternal query restricted to system-owned Android jobs.
    pub fn system_scheduled_own_jobs(&self, namespace: Option<&str>) -> Vec<JobInfo> {
        self.jobs.iter().filter(|job| job.key.calling_uid == SYSTEM_UID
            && job.source_uid == SYSTEM_UID
            && job.source_package.as_deref() == Some("android")
            && job.key.namespace.as_deref() == namespace)
            .map(|job| job.info.clone()).collect()
    }

    /// JobSet.forEachJob traverses SparseArray calling UIDs and each ArraySet in reverse.
    /// The Native JobStatus identity is its shared runtime allocation, not its JobKey: two
    /// replacements with the same key are distinct objects until the old one is released.
    pub(crate) fn all_jobs(&self) -> Vec<StoredJob> {
        let mut jobs = self.jobs.clone();
        native_framework::native_arrays::stable_sort_by(&mut jobs, |left, right| {
            left.key.calling_uid.cmp(&right.key.calling_uid)
                .then_with(|| job_identity_hash(left).cmp(&job_identity_hash(right)))
        });
        jobs.reverse();
        jobs
    }

    /// JobSet.mJobsPerSourceUid has one ArraySet per source UID, not calling-UID buckets.
    /// Preserve insertion order inside equal identity-hash groups before reverse valueAt.
    pub(crate) fn jobs_for_source_uid(&self, uid: i32) -> Vec<StoredJob> {
        let mut jobs: Vec<_> = self.jobs.iter().filter(|job| job.source_uid == uid)
            .cloned().collect();
        native_framework::native_arrays::stable_sort_by(&mut jobs, |left, right| {
            job_identity_hash(left).cmp(&job_identity_hash(right))
        });
        jobs.reverse();
        jobs
    }

    /// The union of JobSet's calling-UID and source-UID buckets, in ArraySet valueAt order.
    pub(crate) fn jobs_for_calling_or_source_uid(&self, uid: i32) -> Vec<StoredJob> {
        let mut jobs: Vec<_> = self.jobs.iter().filter(|job|
            job.key.calling_uid == uid || job.source_uid == uid).cloned().collect();
        native_framework::native_arrays::stable_sort_by(&mut jobs, |left, right| {
            job_identity_hash(left).cmp(&job_identity_hash(right))
        });
        jobs
    }

    /// JobSet.containsJob tests the same JobStatus object, not only uid/namespace/id.
    pub(crate) fn contains_job(&self, candidate: &StoredJob) -> bool {
        self.jobs.iter().any(|job| job.key == candidate.key
            && Arc::ptr_eq(&job.runtime, &candidate.runtime))
    }

    /// ComponentController iterates the live JobSet under JobSchedulerService.mLock, using
    /// the scheduling user's component rather than source-package attribution.
    pub(crate) fn component_jobs(&self, user: i32, package: Option<&str>) -> Vec<StoredJob> {
        self.jobs.iter().filter(|job| job.key.calling_uid / 100_000 == user
            && package.map_or(true, |package| job.info.service()
                .map_or(false, |(service_package, _)| service_package == package)))
            .cloned().collect()
    }

    /// Copies the original first-load and last-save counters.
    pub fn stats(&self) -> PersistStats { self.stats }
    /// Publish only the IoThread write result into the still-live JobSet. Concurrent schedules
    /// may already have changed jobs; the copied writer must never replace that live set.
    pub fn finish_write_from(&mut self, written: &JobStore) {
        self.stats.all_saved = written.stats.all_saved;
        self.stats.system_saved = written.stats.system_saved;
        self.stats.sync_saved = written.stats.sync_saved;
        if !written.legacy_file_present { self.legacy_file_present = false; }
    }
    /// Whether the boot wall clock was later than the persisted file timestamp.
    pub fn rtc_good(&self) -> bool { self.rtc_good }
    /// Timestamp used for JobStatus's deferred UTC-bound conversion.
    pub fn xml_timestamp(&self) -> i64 { self.xml_timestamp }
    /// Data root from which the original system/job directory was derived.
    pub fn data_dir(&self) -> &Path { &self.data_dir }
    /// Whether legacy jobs.xml must be migrated before split-UID updates.
    pub fn legacy_file_present(&self) -> bool { self.legacy_file_present }

    /// JobSchedulerService must hold its original lock and schedule the 2-second IoThread
    /// write separately. Replacing a record never erases unrelated UID/namespace jobs.
    pub fn replace(&mut self, job: StoredJob) -> Option<StoredJob> {
        if let Some(index) = self.jobs.iter().position(|old| old.key == job.key) {
            Some(std::mem::replace(&mut self.jobs[index], job))
        } else {
            self.jobs.push(job);
            None
        }
    }

    /// Removes exactly one scheduling UID, namespace, and job ID identity.
    pub fn remove(&mut self, key: &JobKey) -> Option<StoredJob> {
        self.jobs.iter().position(|job| &job.key == key)
            .map(|index| self.jobs.remove(index))
    }

    /// JobSet.remove takes the JobStatus object, not just its UID/namespace/ID. A replacement
    /// scheduled while the old instance was running must survive the old completion callback.
    pub(crate) fn remove_identity(&mut self, candidate: &StoredJob) -> Option<StoredJob> {
        self.jobs.iter().position(|job| Arc::ptr_eq(&job.runtime, &candidate.runtime))
            .map(|index| self.jobs.remove(index))
    }

    /// Snapshot all persisted jobs for one calling UID under JobSchedulerService.mLock.
    pub fn persisted_jobs_for_uid(&self, uid: i32) -> Vec<StoredJob> {
        self.jobs.iter().filter(|job| job.key.calling_uid == uid
            && job.info.fields().persisted).cloned().collect()
    }

    /// Existing record in the same scheduling UID/namespace/id identity.
    pub fn job(&self, key: &JobKey) -> Option<&StoredJob> {
        self.jobs.iter().find(|job| &job.key == key)
    }

    /// JobSet.countJobsForUid includes all namespaces and both persisted/live jobs.
    pub(crate) fn count_jobs_for_uid(&self, uid: i32) -> usize {
        self.jobs.iter().filter(|job| job.key.calling_uid == uid).count()
    }

    /// The original phase-500 user cleanup tests both scheduling and source user.
    pub fn remove_unlisted_users(&mut self, users: &[i32]) -> Vec<StoredJob> {
        let mut removed = Vec::new();
        self.jobs.retain(|job| {
            let calling_user = job.key.calling_uid / 100_000;
            if users.contains(&calling_user) && users.contains(&job.source_user_id) {
                true
            } else {
                removed.push(job.clone());
                false
            }
        });
        removed
    }

    /// JobSchedulerService.updateMediaBackupExemptionLocked's JobSet consumer. The original
    /// restored JobInfo has no trigger-content URIs, so this is empty for the first-load set;
    /// retaining the predicate here keeps later live JobStatus replacements in the same owner.
    pub fn update_media_backup_exemptions(&mut self, user_id: i32,
        old_package: Option<&str>, new_package: Option<&str>) -> Vec<StoredJob> {
        let mut changed = Vec::new();
        for job in &mut self.jobs {
            let Some(source_package) = job.source_package.as_deref() else { continue; };
            if job.source_user_id != user_id ||
                (Some(source_package) != old_package
                    && Some(source_package) != new_package) {
                continue;
            }
            let fields = job.info.fields();
            let enabled = job.has_exempted_media_uris_only && !fields.late_constraint
                && job.info.required_network().is_some() && fields.priority >= 300
                && job.source_package.as_deref() == new_package;
            if job.media_backup_exemption != enabled {
                job.media_backup_exemption = enabled;
                changed.push(job.clone());
            }
        }
        changed
    }

    /// IoThread write of the mLock snapshot and all coalesced UID dirties. A legacy file
    /// migration first writes every UID before deleting the old authority.
    pub fn write_pending_snapshots(&mut self, dirty_uids: &[i32]) -> Result<(), StoreError> {
        if self.legacy_file_present { return self.migrate_legacy_to_split(); }
        let mut uids = dirty_uids.to_vec();
        uids.sort_unstable();
        uids.dedup();
        let mut counts = zero_save_counts();
        for uid in uids.into_iter().rev() {
            let jobs = self.persisted_jobs_for_uid(uid);
            match self.write_uid_snapshot_inner(uid, &jobs, &mut counts) {
                Ok(()) => {},
                Err(error) if caught_write_error(&error) => {
                    // writeJobsMapImpl catches IO/XML inside each UID write; its finally has
                    // already added the successfully serialized prefix to these counters.
                    log::debug!(target: "JobStore", "Error writing UID {uid}: {error}");
                },
                Err(error) => { self.set_save_counts(counts); return Err(error); },
            }
        }
        self.set_save_counts(counts);
        Ok(())
    }

    /// Caller supplies a snapshot copied under JobSchedulerService.mLock; this method runs on
    /// IoThread. Only persisted jobs are written, including all previously loaded records in
    /// this calling UID. A serialization error leaves the old AtomicFile authority intact.
    pub fn write_uid_snapshot(&mut self, uid: i32, jobs: &[StoredJob]) -> Result<(), StoreError> {
        if self.legacy_file_present {
            // AOSP first migrates the complete legacy jobs.xml to split files. Updating only
            // one split UID while jobs.xml survives would resurrect cancelled jobs at boot.
            return Err(invalid("legacy jobs.xml requires complete split-file migration"));
        }
        if jobs.iter().any(|job| job.key.calling_uid != uid) {
            return Err(invalid("mixed calling UIDs in JobStore snapshot"));
        }
        let mut counts = zero_save_counts();
        let result = self.write_uid_snapshot_inner(uid, jobs, &mut counts);
        self.set_save_counts(counts);
        result
    }

    /// The original split-file migration copies the complete persisted JobSet, then removes
    /// jobs.xml only after every UID's AtomicFile committed. A failed UID leaves jobs.xml as
    /// recovery authority; the next read replaces duplicate JobSet identities.
    pub fn migrate_legacy_to_split(&mut self) -> Result<(), StoreError> {
        if !self.legacy_file_present { return Ok(()); }
        let mut uids: Vec<i32> = self.jobs.iter().map(|job| job.key.calling_uid).collect();
        uids.sort_unstable();
        uids.dedup();
        let mut counts = zero_save_counts();
        let mut all_committed = true;
        for uid in uids.into_iter().rev() {
            let snapshot = self.persisted_jobs_for_uid(uid);
            match self.write_uid_snapshot_inner(uid, &snapshot, &mut counts) {
                Ok(()) => {},
                Err(error) if caught_write_error(&error) => {
                    all_committed = false;
                    log::debug!(target: "JobStore", "Error migrating UID {uid}: {error}");
                },
                Err(error) => { self.set_save_counts(counts); return Err(error); },
            }
        }
        self.set_save_counts(counts);
        if all_committed {
            // Keep jobs.xml as recovery authority if any UID failed. Deleting it after a
            // partial write would turn a transient I/O error into permanent job loss.
            match native_framework::native_atomic_file::delete_atomic_file(
                &self.data_dir.join("system/job/jobs.xml")) {
                Ok(()) => self.legacy_file_present = false,
                Err(error) => log::debug!(target: "JobStore",
                    "Cannot remove migrated legacy jobs.xml: {error}"),
            }
        }
        Ok(())
    }

    fn set_save_counts(&mut self, counts: PersistStats) {
        self.stats.all_saved = counts.all_saved;
        self.stats.system_saved = counts.system_saved;
        self.stats.sync_saved = counts.sync_saved;
    }

    fn write_uid_snapshot_inner(&self, uid: i32, jobs: &[StoredJob], counts: &mut PersistStats)
        -> Result<(), StoreError> {
        let path = self.data_dir.join("system/job").join(format!("jobs_{uid}.xml"));
        let (mut output, _) = native_framework::native_atomic_file::start_atomic_write(&path)?;
        let written = (|| {
            let mut xml = ResolvedSerializer::new(&mut output)?;
            xml.start_document()?;
            xml.start_tag("job-info")?;
            xml.attribute("version", "1")?;
            for job in jobs.iter().filter(|job| job.info.fields().persisted) {
                write_job(&mut xml, job)?;
                counts.all_saved += 1;
                if uid == SYSTEM_UID {
                    counts.system_saved += 1;
                    if is_sync_job(job) { counts.sync_saved += 1; }
                }
            }
            xml.end_tag("job-info")?;
            xml.end_document()?;
            Ok::<(), StoreError>(())
        })();
        match written {
            Ok(()) => native_framework::native_atomic_file::finish_atomic_write(&path, &output)?,
            Err(error) => {
                if let Err(rollback) = native_framework::native_atomic_file::fail_atomic_write(&path, &output) {
                    log::error!(target: "JobStore", "AtomicFile rollback failed: {rollback}");
                }
                return Err(error);
            }
        }
        Ok(())
    }
}

fn job_identity_hash(job: &StoredJob) -> usize {
    (Arc::as_ptr(&job.runtime) as usize >> 3) & 0x7fff_ffff
}

fn zero_save_counts() -> PersistStats {
    PersistStats { all_saved: 0, system_saved: 0, sync_saved: 0,
        ..PersistStats::default() }
}

fn caught_write_error(error: &StoreError) -> bool {
    match error {
        StoreError::Original(original) => matches!(native_throwable_sdk::catch_membership(original),
            Some(native_throwable_sdk::CatchMembership::IOException
                | native_throwable_sdk::CatchMembership::XmlPullParser)),
        StoreError::Io(_) | StoreError::Xml(_) => true,
        _ => false,
    }
}

fn log_original_warning(message: &str, original: &CallbackFailure) -> Result<(), StoreError> {
    let readout = native_throwable_sdk::borrowed_readout(original)
        .ok_or_else(|| StoreError::Original(original.clone()))?;
    let tag: Vec<u16> = "JobStore".to_utf16_vec();
    let message: Vec<u16> = message.to_utf16_vec();
    // original retains the whole Throwable/source graph until printing returns.
    unsafe { native_log_output::write_exception_utf16(native_log_output::SYSTEM, 5,
        &tag, &message, readout) }
        .map_err(|completion| StoreError::Original(
            native_throwable_sdk::callback_failure_from_print_completion(completion)))?;
    Ok(())
}

fn catch_file_original(path: &Path, original: CallbackFailure, checked_file: bool)
    -> Result<(), StoreError> {
    let checked = checked_file || matches!(native_throwable_sdk::catch_membership(&original),
        Some(native_throwable_sdk::CatchMembership::IOException
            | native_throwable_sdk::CatchMembership::XmlPullParser));
    if !checked && !native_throwable_sdk::is_exception(&original) {
        return Err(StoreError::Original(original));
    }
    let message = if checked {
        format!("Error in {}", path.file_name().unwrap_or(path.as_os_str()).to_string_lossy())
    } else { "Unexpected exception".to_owned() };
    let cause = native_throwable_sdk::retained_cause(&original)
        .ok_or_else(|| StoreError::Original(original.clone()))?;
    // The owning original stays live through WTF's immediate print and RuntimeInit
    // call. Its real cause transfers once; a WTF failure is not caught a second time.
    unsafe { native_log_wtf::wtf_exception(native_log_wtf::SYSTEM, "JobStore", &message, cause) }
        .map_err(|failure| StoreError::Original(failure.into_callback_failure()))?;
    Ok(())
}

fn native_dependency_error(error: &StoreError) -> bool {
    if error.original_failure().is_some() { return false; }
    match error {
        StoreError::Dependency(_) => true,
        StoreError::JobInfo(error) =>
            error.details().map_or(false, |(kind, _, _)|
                kind == native_framework::native_job_info::ErrorKind::MissingOwner),
        StoreError::Network(error) =>
            error.details().0 == native_network_request_client::ErrorKind::MissingParcelableOwner,
        _ => false,
    }
}

fn write_job(out: &mut ResolvedSerializer<'_>, job: &StoredJob) -> Result<(), StoreError> {
    let fields = job.info.fields();
    let (package, class) = job.info.service()
        .ok_or_else(|| invalid("persisted JobInfo has no service"))?;
    out.start_tag("job")?;
    out.attribute("jobid", &fields.id.to_string())?;
    out.attribute("package", &package)?;
    out.attribute("class", &class)?;
    if let Some(package) = &job.source_package { out.attribute("sourcePackageName", package)?; }
    if let Some(namespace) = &job.key.namespace { out.attribute("namespace", namespace)?; }
    if let Some(tag) = &job.source_tag { out.attribute("sourceTag", tag)?; }
    out.attribute("sourceUserId", &job.source_user_id.to_string())?;
    out.attribute("uid", &job.key.calling_uid.to_string())?;
    out.attribute("bias", &fields.bias.to_string())?;
    out.attribute("priority", &fields.priority.to_string())?;
    out.attribute("flags", &fields.flags.to_string())?;
    if job.internal_flags != 0 {
        out.attribute("internalFlags", &job.internal_flags.to_string())?;
    }
    out.attribute("lastSuccessfulRunTime", &job.last_successful_run_time.to_string())?;
    out.attribute("lastFailedRunTime", &job.last_failed_run_time.to_string())?;
    out.attribute_long("cumulativeExecutionTime", *job.cumulative_execution_time.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner))?;

    out.start_tag("constraints")?;
    if let Some(network) = job.info.required_network() {
        out.attribute("net-capabilities-csv", &join_csv(&network.capabilities()))?;
        out.attribute("net-forbidden-capabilities-csv",
            &join_csv(&network.forbidden_capabilities()))?;
        out.attribute("net-transport-types-csv", &join_csv(&network.transport_types()))?;
        if fields.download_bytes != -1 {
            out.attribute_long("estimated-download-bytes", fields.download_bytes)?;
        }
        if fields.upload_bytes != -1 {
            out.attribute_long("estimated-upload-bytes", fields.upload_bytes)?;
        }
        if fields.minimum_chunk_bytes != -1 {
            out.attribute_long("minimum-network-chunk-bytes", fields.minimum_chunk_bytes)?;
        }
    }
    for (name, bit) in [("charging", 1), ("battery-not-low", 2),
        ("idle", 4), ("storage-not-low", 8)] {
        if fields.constraints & bit != 0 { out.attribute(name, "true")?; }
    }
    for (name, bit) in [("prefer-charging", 1), ("prefer-battery-not-low", 2),
        ("prefer-idle", 4)] {
        if fields.preferred_constraints & bit != 0 { out.attribute_boolean(name, true)?; }
    }
    out.end_tag("constraints")?;

    let timing = if fields.periodic { "periodic" } else { "one-off" };
    out.start_tag(timing)?;
    if fields.periodic {
        out.attribute("period", &fields.interval.to_string())?;
        out.attribute("flex", &fields.flex.to_string())?;
    }
    let now_wall = wall_time_millis();
    let now_elapsed = native_system_clock_client::elapsed_realtime();
    let persisted_utc = *job.persisted_utc.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if fields.late_constraint {
        let deadline = persisted_utc.map_or_else(|| now_wall.saturating_add(
            job.latest_elapsed.saturating_sub(now_elapsed)), |times| times.1);
        out.attribute("deadline", &deadline.to_string())?;
    }
    if fields.early_constraint {
        let delay = persisted_utc.map_or_else(|| now_wall.saturating_add(
            job.earliest_elapsed.saturating_sub(now_elapsed)), |times| times.0);
        out.attribute("delay", &delay.to_string())?;
    }
    if fields.initial_backoff != 30_000 || fields.backoff_policy != 1 {
        out.attribute("backoff-policy", &fields.backoff_policy.to_string())?;
        out.attribute("initial-backoff", &fields.initial_backoff.to_string())?;
    }
    out.end_tag(timing)?;
    out.start_tag("extras")?;
    job.info.extras().save_to_xml(out)?;
    out.end_tag("extras")?;
    out.end_tag("job")?;
    Ok(())
}

fn join_csv(bits: &[i32]) -> String {
    bits.iter().map(i32::to_string).collect::<Vec<_>>().join(",")
}

fn wall_time_millis() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64
}
fn invalid(message: impl Into<String>) -> StoreError { StoreError::Invalid(message.into()) }
fn attr(element: &native_framework::native_xml::Element, name: &str) -> Result<String, StoreError> {
    element.string(name).ok_or_else(|| invalid(format!("missing JobStore {name}")))
}
fn number<T: std::str::FromStr>(element: &native_framework::native_xml::Element, name: &str)
    -> Result<T, StoreError> {
    attr(element, name)?.parse().map_err(|_| invalid(format!("invalid JobStore {name}")))
}
fn optional_number<T: std::str::FromStr + Copy>(element: &native_framework::native_xml::Element,
    name: &str, default: T) -> Result<T, StoreError> {
    element.string(name).map_or(Ok(default), |value| value.parse()
        .map_err(|_| invalid(format!("invalid JobStore {name}"))))
}
fn csv(value: Option<String>) -> Result<Vec<i32>, StoreError> {
    let value = value.unwrap_or_default();
    if value.is_empty() { return Ok(Vec::new()); }
    value.split(',')
        .map(|part| part.parse().map_err(|_| invalid("invalid JobStore network CSV"))).collect()
}

fn read_file(reader: &mut ResolvedReader, rtc_good: bool, now_wall: i64,
    now_elapsed: i64, path: &Path) -> Result<Vec<StoredJob>, StoreError> {
    let root = loop {
        match reader.next_event()? {
            Event::Start(element) => break element,
            Event::EndDocument => return Ok(Vec::new()),
            Event::Text(_) => continue,
            Event::End { .. } => return Err(invalid(format!("unexpected JobStore root in {}", path.display()))),
        }
    };
    if root.name != "job-info" {
        return Err(invalid(format!("unexpected JobStore root <{}> in {}",
            root.name, path.display())));
    }
    let version: i32 = number(&root, "version")?;
    if !(0..=1).contains(&version) {
        return Err(invalid(format!("unsupported JobStore version {version} in {}",
            path.display())));
    }
    let mut jobs = Vec::new();
    loop {
        match reader.next_event()? {
            Event::Start(element) if element.name == "job" => {
                if let Some(job) = read_job(reader, element, version, rtc_good, now_wall, now_elapsed)? {
                    jobs.push(job);
                }
            },
            Event::End { name, .. } if name == "job-info" => return Ok(jobs),
            Event::Text(_) => {},
            Event::EndDocument => return Err(invalid("truncated JobStore job-info")),
            _ => return Err(invalid("unexpected JobStore job-info child")),
        }
    }
}

fn next_start(reader: &mut ResolvedReader, expected: &str)
    -> Result<native_framework::native_xml::Element, StoreError> {
    loop {
        match reader.next_event()? {
            Event::Start(element) if element.name == expected => return Ok(element),
            Event::Text(_) => {},
            _ => return Err(invalid(format!("expected JobStore <{expected}>"))),
        }
    }
}
fn next_start_either(reader: &mut ResolvedReader, first: &str, second: &str)
    -> Result<native_framework::native_xml::Element, StoreError> {
    loop {
        match reader.next_event()? {
            Event::Start(element) if element.name == first || element.name == second =>
                return Ok(element),
            Event::Text(_) => {},
            _ => return Err(invalid(format!("expected JobStore <{first}> or <{second}>"))),
        }
    }
}
fn expect_end(reader: &mut ResolvedReader, expected: &str) -> Result<(), StoreError> {
    loop {
        match reader.next_event()? {
            Event::End { name, .. } if name == expected => return Ok(()),
            Event::Text(_) => {},
            _ => return Err(invalid(format!("expected JobStore </{expected}>"))),
        }
    }
}

fn read_job(reader: &mut ResolvedReader, element: native_framework::native_xml::Element, version: i32,
    rtc_good: bool, now_wall: i64, now_elapsed: i64) -> Result<Option<StoredJob>, StoreError> {
    let job_id = number::<i32>(&element, "jobid")?;
    let service = (attr(&element, "package")?, attr(&element, "class")?);
    let calling_uid = number::<i32>(&element, "uid")?;
    let source_user_id = optional_number(&element, "sourceUserId", -1)?;
    let mut builder = JobInfoBuilder::new(job_id, Some((&service.0, &service.1)));
    builder.set_persisted(true);
    if version == 0 {
        builder.set_bias(optional_number(&element, "priority", 0)?);
    } else {
        builder.set_bias(optional_number(&element, "bias", 0)?);
        builder.set_priority(optional_number(&element, "priority", 300)?, false)?;
    }
    builder.set_flags(optional_number(&element, "flags", 0)?);
    let internal_flags = optional_number(&element, "internalFlags", 0)?;
    let last_successful_run_time = optional_number(&element, "lastSuccessfulRunTime", 0)?;
    let last_failed_run_time = optional_number(&element, "lastFailedRunTime", 0)?;
    let cumulative_execution_time = optional_number(&element, "cumulativeExecutionTime", 0)?;
    let mut source_package = element.string("sourcePackageName");
    let namespace = element.string("namespace");
    let source_tag = element.string("sourceTag");

    let constraints = next_start(reader, "constraints")?;
    if let (Some(capabilities), Some(transports)) =
        (constraints.string("net-capabilities-csv"), constraints.string("net-transport-types-csv")) {
        let mut network = NetworkRequestBuilder::new();
        network.clear_capabilities();
        for capability in csv(Some(capabilities))? { network.add_capability(capability)?; }
        for capability in csv(constraints.string("net-forbidden-capabilities-csv"))? {
            network.add_forbidden_capability(capability)?;
        }
        for transport in csv(Some(transports))? { network.add_transport(transport)?; }
        builder.set_required_network(Some(&network.build()));
        builder.set_estimated_network_bytes(
            optional_number(&constraints, "estimated-download-bytes", -1)?,
            optional_number(&constraints, "estimated-upload-bytes", -1)?);
        builder.set_minimum_network_chunk_bytes(
            optional_number(&constraints, "minimum-network-chunk-bytes", -1)?)?;
    } else if let (Some(capabilities), Some(transports)) =
        (constraints.string("net-capabilities"), constraints.string("net-transport-types")) {
        let mut network = NetworkRequestBuilder::new();
        network.clear_capabilities();
        for bit in unpack_legacy_bits(&capabilities)? {
            if bit <= 25 { network.add_capability(bit)?; }
        }
        let forbidden = attr(&constraints, "net-unwanted-capabilities")?;
        for bit in unpack_legacy_bits(&forbidden)? {
            if bit <= 25 { network.add_forbidden_capability(bit)?; }
        }
        for bit in unpack_legacy_bits(&transports)? {
            if bit <= 7 { network.add_transport(bit)?; }
        }
        builder.set_required_network(Some(&network.build()));
    } else {
        for (name, kind) in [("connectivity", 1), ("metered", 4),
            ("unmetered", 2), ("not-roaming", 3)] {
            if constraints.string(name).is_some() { builder.set_required_network_type(kind)?; }
        }
    }
    for (name, setter) in [("idle", 0), ("charging", 1), ("battery-not-low", 2),
        ("storage-not-low", 3)] {
        if constraints.string(name).is_some() {
            match setter {
                0 => { builder.set_requires_device_idle(true); },
                1 => { builder.set_requires_charging(true); },
                2 => { builder.set_requires_battery_not_low(true); },
                _ => { builder.set_requires_storage_not_low(true); },
            }
        }
    }
    builder.set_prefers_battery_not_low(constraints.boolean("prefer-battery-not-low", false));
    builder.set_prefers_charging(constraints.boolean("prefer-charging", false));
    builder.set_prefers_device_idle(constraints.boolean("prefer-idle", false));
    expect_end(reader, "constraints")?;

    let timing = next_start_either(reader, "periodic", "one-off")?;
    let delay_utc = optional_number(&timing, "delay", NO_EARLIEST_RUNTIME)?;
    let deadline_utc = optional_number(&timing, "deadline", NO_LATEST_RUNTIME)?;
    let mut earliest_elapsed = if delay_utc == NO_EARLIEST_RUNTIME { NO_EARLIEST_RUNTIME }
        else { now_elapsed.saturating_add(delay_utc.saturating_sub(now_wall).max(0)) };
    let mut latest_elapsed = if deadline_utc == NO_LATEST_RUNTIME { NO_LATEST_RUNTIME }
        else { now_elapsed.saturating_add(deadline_utc.saturating_sub(now_wall).max(0)) };
    if timing.name == "periodic" {
        let period = number::<i64>(&timing, "period")?;
        let flex = optional_number(&timing, "flex", period)?;
        builder.set_periodic(period, flex)?;
        // JobStore caps an implausibly distant restored periodic window after a reboot.
        let maximum = now_elapsed.saturating_add(period).saturating_add(flex);
        if latest_elapsed > maximum {
            latest_elapsed = maximum;
            earliest_elapsed = maximum.saturating_sub(flex);
        }
    } else {
        if delay_utc != NO_EARLIEST_RUNTIME {
            builder.set_minimum_latency(earliest_elapsed - now_elapsed);
        }
        if deadline_utc != NO_LATEST_RUNTIME {
            builder.set_override_deadline(latest_elapsed - now_elapsed);
        }
    }
    if timing.string("backoff-policy").is_some() {
        let policy = number::<i32>(&timing, "backoff-policy")?;
        let delay = number::<i64>(&timing, "initial-backoff")?;
        builder.set_backoff_criteria(delay, policy)?;
    }
    expect_end(reader, &timing.name)?;

    let extras_element = next_start(reader, "extras")?;
    let extras = PersistableBundle::restore_from_xml(reader, &extras_element)?;
    builder.set_extras(Some(&extras));
    // JobStore may persist JobWorkItems as later siblings. Dropping them would change both
    // execution order and the next write. Keep this generation unavailable until that path is
    // translated instead of publishing a record missing work.
    expect_end(reader, "job")?;
    let info = match builder.build(false, false) {
        Ok(info) => info,
        Err(error) => {
            let original = native_framework::native_job_scheduler_client::job_info_failure(error);
            if !native_throwable_sdk::is_exception(&original) {
                return Err(StoreError::Original(original));
            }
            // The same builder lease stays alive across its original summarize and
            // the whole warning/Throwable print call, including an escaping print error.
            let summary = builder.summary();
            log_original_warning(&format!("Unable to build job from XML, ignoring: {summary}"), &original)?;
            return Ok(None);
        },
    };
    // Only successful build reaches the original migration getters. Null/default
    // and wrong-type diagnostics stay with this SAME PB owner, not caller casts.
    if source_package.as_deref() == Some("android")
        && extras.get_boolean(Some("SyncManagerJob"), false)? {
        source_package = extras.get_string(Some("owningPackage"), source_package.as_deref())?;
    }
    let namespace_hash = namespace_hash_for_logging(namespace.as_deref());
    let logging_id = namespace.as_deref().map_or(i64::from(job_id), |value|
        (i64::from(java_namespace_hash(value)) << 31) | i64::from(job_id));
    Ok(Some(StoredJob {
        key: JobKey { calling_uid, namespace, job_id }, namespace_hash, logging_id,
        info, source_uid: -1,
        standby_bucket: Arc::new(Mutex::new(0)), source_package,
        source_user_id, source_tag, internal_flags, earliest_elapsed, latest_elapsed,
        original_latest_elapsed: latest_elapsed,
        persisted_utc: Arc::new(Mutex::new((!rtc_good).then_some((delay_utc, deadline_utc)))),
        last_successful_run_time, last_failed_run_time,
        cumulative_execution_time: Arc::new(Mutex::new(cumulative_execution_time)),
        has_exempted_media_uris_only: false, media_backup_exemption: false,
        service_process_name: Arc::new(Mutex::new(None)),
        prepared: Arc::new(Mutex::new(false)),
        runtime: Arc::new(Mutex::new(None)),
    }))
}

fn unpack_legacy_bits(value: &str) -> Result<Vec<i32>, StoreError> {
    let bits: u64 = value.parse::<i64>()
        .map_err(|_| invalid("invalid R- JobStore network mask"))? as u64;
    Ok((0..64).filter(|bit| bits & (1u64 << bit) != 0).collect())
}

fn is_sync_job(job: &StoredJob) -> bool {
    job.info.service().as_ref().map_or(false, |(_, class)|
        class == "com.android.server.content.SyncJobService")
}

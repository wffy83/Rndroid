// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Android 14 `DropBoxManagerService` owner.
//!
//! Owns the `/data/system/dropbox` index, quota state and low-priority delivery.
//! Settings, permission/AppOps, broadcast and stats remain with their original authorities.

#![allow(missing_docs)]

mod broadcast;
mod lifecycle;
mod resources;

pub(super) use lifecycle::{NativeDropBoxLifecycle, NativeDropBoxLifecycleDependencies};

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use crate::native_activity_manager_runtime::SystemServerWtfDropBox;
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_broadcast_options::{BroadcastOptions,
    Snapshot as BroadcastOptionsSnapshot, DELIVERY_GROUP_POLICY_MERGED,
    DEFERRAL_POLICY_UNTIL_ACTIVE};
use native_framework::native_bundle_merger::{BundleMerger, STRATEGY_FIRST, STRATEGY_COMPARABLE_MAX,
    STRATEGY_NUMBER_INCREMENT_FIRST_AND_ADD};
use native_framework::native_content_settings_client::NativeDropBoxSettingsClient;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor, MessageOptions, TypedEventDispatcher};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::{FromRawFd, IntoRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const IS_EMPTY: i32 = 1;
const IS_TEXT: i32 = 2;
const IS_GZIPPED: i32 = 4;

const DEFAULT_AGE_SECONDS: i32 = 3 * 86_400;
const DEFAULT_MAX_FILES: i32 = 1_000;
const DEFAULT_MAX_FILES_LOW_RAM: i32 = 300;
const DEFAULT_QUOTA_KB: i32 = 10 * 1_024;
const DEFAULT_QUOTA_PERCENT: i32 = 10;
const DEFAULT_RESERVE_PERCENT: i32 = 0;
const QUOTA_RESCAN: Duration = Duration::from_millis(5_000);
const COMPRESS_THRESHOLD_BYTES: u64 = 16_384;
const FUTURE_THRESHOLD_MILLIS: i64 = 10_000;
const DISABLED_BY_DEFAULT: [&str; 3] = ["data_app_wtf", "system_app_wtf", "system_server_wtf"];

const SETTING_AGE_SECONDS: &str = "dropbox_age_seconds";
const SETTING_MAX_FILES: &str = "dropbox_max_files";
const SETTING_QUOTA_KB: &str = "dropbox_quota_kb";
const SETTING_QUOTA_PERCENT: &str = "dropbox_quota_percent";
const SETTING_RESERVE_PERCENT: &str = "dropbox_reserve_percent";
const SETTING_TAG_PREFIX: &str = "dropbox:";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AppOpMode {
    Allowed,
    Default,
    Ignored,
    Errored,
}

pub(super) trait DropBoxAccessAuthority: Send + Sync + 'static {
    fn has_peek_dropbox_data(&self, uid: u32, pid: i32) -> bool;
    fn enforce_read_logs(&self, uid: u32, pid: i32) -> Result<(), String>;
    fn note_get_usage_stats(
        &self,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
    ) -> Result<AppOpMode, String>;
    fn enforce_package_usage_stats(&self, uid: u32, pid: i32) -> Result<(), String>;
    fn enforce_dump_and_usage_stats(&self, uid: u32, pid: i32) -> Result<(), String>;
}

struct DropBoxBroadcast {
    tag: String,
    timestamp_millis: i64,
    dropped_count: i32,
    registered_only: bool,
    /// Original createBroadcastOptions result; normal (non-deferred) delivery has no options.
    options: Option<BroadcastOptionsSnapshot>,
}

fn deferred_broadcast_options(tag: &str) -> BroadcastOptionsSnapshot {
    // DropBoxManagerService.createBroadcastOptions. Do not replace MERGED with MOST_RECENT:
    // deferred records already carry a dropped count which must participate in the later merge.
    let merger = BundleMerger::new();
    merger.set_default_merge_strategy(STRATEGY_FIRST);
    merger.set_merge_strategy(&"time".to_utf16_vec(), STRATEGY_COMPARABLE_MAX);
    merger.set_merge_strategy(&"android.os.extra.DROPPED_COUNT".to_utf16_vec(),
        STRATEGY_NUMBER_INCREMENT_FIRST_AND_ADD);
    BroadcastOptions::make_basic()
        .set_delivery_group_policy(DELIVERY_GROUP_POLICY_MERGED)
        .set_delivery_group_matching_key("android.intent.action.DROPBOX_ENTRY_ADDED", tag)
        .set_delivery_group_extras_merger(&merger)
        .set_deferral_policy(DEFERRAL_POLICY_UNTIL_ACTIVE)
        .snapshot()
        .expect("DropBox just supplied its extras merger")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DropReason {
    EntryTooLarge,
    WriteFailure,
    Aged,
    ClearingData,
}

/// API-34's `FrameworkStatsLog.DROPBOX_ENTRY_DROPPED` atom.
fn entry_dropped(reason: DropReason, tag: &str, entry_age_millis: i64) {
    let reason = match reason {
        DropReason::ClearingData => 3,
        DropReason::Aged => 4,
        DropReason::WriteFailure => 5,
        DropReason::EntryTooLarge => 6,
    };
    // SAFETY: the live tag slice covers the pointer and length for the whole call.
    unsafe { native_dropbox_write_dropped_atom(reason, tag.as_ptr(), tag.len(), entry_age_millis) };
}

pub(super) struct DropBoxDependencies {
    pub(super) directory: PathBuf,
    pub(super) low_ram_device: bool,
    pub(super) settings: NativeDropBoxSettingsClient,
    // These operations are not resolved by the original constructor. Unreached operations may
    // remain unattached, but must reject within this owner before reading or writing entries.
    pub(super) access: Option<Arc<dyn DropBoxAccessAuthority>>,
    pub(super) broadcasts: Option<Arc<NativeSystemActivityThread>>,
    pub(super) foreground: Handler,
    pub(super) uncaught_failure: fn(&str) -> !,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct EntryFile {
    tag: String,
    timestamp_millis: i64,
    flags: i32,
    blocks: u64,
    path: PathBuf,
}

impl EntryFile {
    fn is_tombstone(&self) -> bool {
        self.flags & IS_EMPTY != 0
    }
}

#[derive(Debug)]
struct DropBoxEntry {
    tag: String,
    timestamp_millis: i64,
    flags: i32,
    file: Option<File>,
}

#[derive(Debug, Eq, PartialEq)]
enum GetNextError {
    Security(String),
    Authority(String),
    Io(String),
}

// addEntry catches only IOException. A failed Settings authority query must escape instead of
// becoming a disabled tag or a successful Binder call with a WRITE_FAILURE statistic.
enum AddEntryError {
    Io(io::Error),
    Authority(String),
    Original(native_framework::native_handler_runtime::CallbackFailure),
}
impl From<native_framework::native_handler_runtime::CallbackFailure> for AddEntryError {
    fn from(error: native_framework::native_handler_runtime::CallbackFailure) -> Self { Self::Original(error) }
}
impl fmt::Display for AddEntryError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { match self {
        Self::Io(error) => write!(out, "{error}"), Self::Authority(error) => out.write_str(error),
        Self::Original(error) => write!(out, "{error}"),
    } }
}
impl AddEntryError {
    fn into_callback_failure(self) -> native_framework::native_handler_runtime::CallbackFailure {
        match self {
            Self::Original(error) => error,
            Self::Io(error) => native_framework::native_handler_runtime::CallbackFailure::new(error),
            Self::Authority(error) => native_framework::native_handler_runtime::CallbackFailure::new(
                io::Error::new(io::ErrorKind::Other, error)),
        }
    }
}

impl From<io::Error> for AddEntryError {
    fn from(error: io::Error) -> Self { Self::Io(error) }
}

struct DeferredBroadcast {
    timestamp_millis: i64,
    dropped_count: i32,
}

struct State {
    initialized: bool,
    block_size: u64,
    entries: Vec<EntryFile>,
    cached_quota_blocks: u64,
    cached_quota_at: Option<Instant>,
    max_files: i32,
    booted: bool,
    low_priority_rate_limit_millis: i64,
    low_priority_tags: Option<BTreeSet<Option<String>>>,
    deferred: BTreeMap<String, DeferredBroadcast>,
}

impl State {
    fn new() -> Self {
        Self {
            initialized: false,
            block_size: 0,
            entries: Vec::new(),
            cached_quota_blocks: 0,
            cached_quota_at: None,
            max_files: -1,
            booted: false,
            // AOSP does not load these resources in the constructor. They are assigned only
            // after phase-500 receiver/ContentObserver registration.
            low_priority_rate_limit_millis: 0,
            low_priority_tags: None,
            deferred: BTreeMap::new(),
        }
    }
}

/// One API-34 DropBoxManagerService authority.
pub(super) struct NativeDropBoxManagerService {
    deps: DropBoxDependencies,
    state: Mutex<State>,
}

impl NativeDropBoxManagerService {
    pub(super) fn new(deps: DropBoxDependencies) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::new()),
            deps,
        })
    }

    fn publish_binder(self: &Arc<Self>) -> Result<(), String> {
        let retained = Arc::into_raw(Arc::clone(self)).cast::<c_void>();
        let status = unsafe { native_dropbox_publish_service(retained) };
        if status == 0 {
            Ok(())
        } else {
            Err(format!("publish dropbox Binder failed: {status}"))
        }
    }

    /// Phase 500 calls this only after the real receiver and ContentObserver registrations.
    /// No resource lookup or resource-result snapshot is performed during construction.
    fn on_system_services_ready(&self) -> Result<(), String> {
        let period = resources::low_priority_broadcast_rate_limit_period()?;
        lock_unpoisoned(&self.state).low_priority_rate_limit_millis = i64::from(period);
        let tags = resources::low_priority_tags()?;
        lock_unpoisoned(&self.state).low_priority_tags = if tags.is_empty() {
            None
        } else {
            Some(tags.into_iter().collect())
        };
        Ok(())
    }

    fn on_boot_completed(&self) {
        lock_unpoisoned(&self.state).booted = true;
    }

    /// Exact receiver/ContentObserver target for storage-low and Global settings changes.
    fn on_storage_or_global_settings_changed(self: &Arc<Self>) -> Result<(), String> {
        lock_unpoisoned(&self.state).cached_quota_at = None;
        // API 34's receiver starts a fresh short-lived Thread, not IoThread or an executor.
        // Its captured outer service remains live until the work finishes.
        let service = Arc::clone(self);
        std::thread::Builder::new()
            .spawn(move || {
                let initialized = {
                    let mut state = lock_unpoisoned(&service.state);
                    service.init_locked(&mut state)
                };
                // init() and trimToFit() are separate synchronized calls in the original.
                let result = initialized.and_then(|_| {
                    let mut state = lock_unpoisoned(&service.state);
                    service.trim_to_fit_locked(&mut state).map(|_| ())
                });
                if let Err(error) = result {
                    log::error!("DropBoxManagerService: Can't init: {error}");
                }
            })
            .map(drop)
            .map_err(|error| format!("starting DropBox cleanup thread failed: {error}"))
    }

    /// Local original operation used by AMS, preserving a failed Settings call.
    fn is_tag_enabled_original(&self, tag: &str)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        let _identity = BinderCallingIdentity::clear();
        let value = self.deps.settings.get_string_original(&format!("{SETTING_TAG_PREFIX}{tag}"))?;
        match value {
            value if DISABLED_BY_DEFAULT.contains(&tag) => Ok(value.as_deref() == Some("enabled")),
            value => Ok(value.as_deref() != Some("disabled")),
        }
    }

    fn is_tag_enabled(&self, tag: &str) -> Result<bool, String> {
        self.is_tag_enabled_original(tag).map_err(|error| error.to_string())
    }

    /// DropBoxManager.addText's original local service operation. IOException is
    /// caught inside addEntry; original non-I/O failures remain owned and typed.
    fn add_text_original(self: &Arc<Self>, tag: &str, text: &[u16])
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // DropBoxManager.addText's actual String.getBytes(UTF_8) boundary. The
        // shared Core encoder, not an intermediate scalar String, handles malformed units.
        let bytes=native_string_factory_sdk::utf8_bytes(text)?;
        self.add_reader(tag, bytes.len() as u64, IS_TEXT, io::Cursor::new(bytes))
            .map_err(AddEntryError::into_callback_failure)
    }

    fn add_text(self: &Arc<Self>, tag: &str, text: &str) -> Result<(), String> {
        self.add_data(tag, text.as_bytes(), IS_TEXT)
    }

    fn add_data(self: &Arc<Self>, tag: &str, data: &[u8], flags: i32) -> Result<(), String> {
        self.add_reader(tag, data.len() as u64, flags, io::Cursor::new(data))
            .map_err(|error| error.to_string())
    }

    fn add_file(self: &Arc<Self>, tag: &str, fd: RawFd, flags: i32) -> Result<(), String> {
        let duplicate = unsafe { libc::dup(fd) };
        if duplicate < 0 {
            return Err(io::Error::last_os_error().to_string());
        }
        let file = unsafe { File::from_raw_fd(duplicate) };
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        if !metadata.file_type().is_file() {
            return Err(format!("{tag} entry must be real file"));
        }
        self.add_reader(tag, metadata.len(), flags, file).map_err(|error| error.to_string())
    }

    fn add_reader<R: Read>(
        self: &Arc<Self>,
        tag: &str,
        length: u64,
        mut flags: i32,
        mut reader: R,
    ) -> Result<(), AddEntryError> {
        let initially_enabled = self.is_tag_enabled_original(tag)?;
        log::info!(
            "DropBoxManagerService: add tag={tag} isTagEnabled={initially_enabled} flags=0x{flags:x}"
        );
        if flags & IS_EMPTY != 0 {
            return Err(AddEntryError::Authority("IS_EMPTY is invalid for addData/addFile".to_owned()));
        }
        let force_compress = flags & IS_GZIPPED == 0 && length > COMPRESS_THRESHOLD_BYTES;
        if force_compress {
            flags |= IS_GZIPPED;
        }

        let mut temp = None;
        let result = (|| -> Result<i64, AddEntryError> {
            // addEntry itself is not synchronized. Original init/trim/createEntry each take
            // the owner lock separately; Settings calls and stream I/O run without that lock.
            self.init_locked(&mut lock_unpoisoned(&self.state))?;
            if !self.is_tag_enabled_original(tag)? {
                return Ok(-1);
            }
            if self.deps.broadcasts.is_none() {
                return Err(AddEntryError::Authority(
                    "DropBox entry writing requires its original entry-added broadcast consumer".to_owned(),
                ));
            }
            let quota = self.trim_to_fit_original(&mut lock_unpoisoned(&self.state))?;
            if length > quota {
                log::warn!("DropBoxManagerService: Dropping: {tag} ({length} > {quota} bytes)");
                entry_dropped(DropReason::EntryTooLarge, tag, 0);
            } else {
                let path = self
                    .deps
                    .directory
                    .join(format!("drop{}.tmp", unsafe { libc::gettid() }));
                // Match the Java finally block even when open/copy/compress/sync fails.
                temp = Some(path.clone());
                let output = OpenOptions::new()
                    .create(true)
                    .truncate(true)
                    .write(true)
                    .mode(0o600)
                    .open(&path)?;
                if force_compress {
                    let mut gzip = GzEncoder::new(output, Compression::default());
                    io::copy(&mut reader, &mut gzip)?;
                    gzip.finish()?.sync_all()?;
                } else {
                    let mut output = output;
                    io::copy(&mut reader, &mut output)?;
                    output.sync_all()?;
                }
            }
            let created = self.create_entry_locked(
                &mut lock_unpoisoned(&self.state), temp.as_deref(), tag, flags,
            );
            if created.is_ok() { temp = None; }
            created.map_err(AddEntryError::Io)
        })();
        if let Some(path) = temp { let _ = fs::remove_file(path); }

        match result {
            Ok(-1) => Ok(()),
            Ok(timestamp) => self.schedule_broadcast(tag, timestamp).map_err(AddEntryError::Authority),
            Err(error @ AddEntryError::Authority(_)) | Err(error @ AddEntryError::Original(_)) => Err(error),
            Err(AddEntryError::Io(error)) => {
                log::error!("DropBoxManagerService: Can't write: {tag}: {error}");
                entry_dropped(DropReason::WriteFailure, tag, 0);
                // API-34 catches IOException in addEntry; the Binder call itself succeeds.
                Ok(())
            }
        }
    }

    fn get_next_entry(
        &self,
        tag: Option<&str>,
        millis: i64,
        package_name: &str,
        attribution_tag: Option<&str>,
    ) -> Result<Option<DropBoxEntry>, GetNextError> {
        let transaction = BinderTransactionContext::capture();
        if !self.check_read_permission(
            transaction.calling_uid(),
            transaction.calling_pid(),
            package_name,
            attribution_tag,
        )? {
            return Ok(None);
        }
        let mut state = lock_unpoisoned(&self.state);
        self.init_locked(&mut state)
            .map_err(|error| GetNextError::Io(error.to_string()))?;
        for entry in state.entries.iter().filter(|entry| {
            entry.timestamp_millis > millis && tag.map_or(true, |tag| tag == entry.tag)
        }) {
            if entry.is_tombstone() {
                return Ok(Some(DropBoxEntry {
                    tag: entry.tag.clone(),
                    timestamp_millis: entry.timestamp_millis,
                    flags: entry.flags,
                    file: None,
                }));
            }
            match File::open(&entry.path) {
                Ok(file) => {
                    return Ok(Some(DropBoxEntry {
                        tag: entry.tag.clone(),
                        timestamp_millis: entry.timestamp_millis,
                        flags: entry.flags,
                        file: Some(file),
                    }));
                }
                Err(error) => log::error!(
                    "DropBoxManagerService: Can't read {}: {error}",
                    entry.path.display()
                ),
            }
        }
        Ok(None)
    }

    fn dump(&self, args: &[String]) -> Result<Vec<u8>, String> {
        let transaction = BinderTransactionContext::capture();
        self.access()?
            .enforce_dump_and_usage_stats(transaction.calling_uid(), transaction.calling_pid())?;
        let mut state = lock_unpoisoned(&self.state);
        self.init_locked(&mut state)
            .map_err(|error| error.to_string())?;

        let mut print = false;
        let mut show_file = false;
        let mut proto = false;
        let mut search = Vec::new();
        for arg in args {
            match arg.as_str() {
                "-p" | "--print" => print = true,
                "-f" | "--file" => show_file = true,
                "--proto" => proto = true,
                "-h" | "--help" => {
                    return Ok("Dropbox (dropbox) dump options:\n  [-h|--help] [-p|--print] [-f|--file] [timestamp]\n    -h|--help: print this help\n    -p|--print: print full contents of each entry\n    -f|--file: print path of each entry's file\n    --proto: dump entries as DropBoxManagerServiceDumpProto\n  [timestamp] optionally filters to only those entries.\n".as_bytes().to_vec())
                }
                value if value.starts_with('-') => search.push(value.to_owned()),
                value => search.push(value.to_owned()),
            }
        }
        if proto {
            return Ok(dump_proto(&state.entries, &search));
        }
        let mut out = format!(
            "Drop box contents: {} entries\nMax entries: {}\nLow priority rate limit period: {} ms\nLow priority tags: {}\n\n",
            state.entries.len(),
            state.max_files,
            state.low_priority_rate_limit_millis,
            state.low_priority_tags.as_ref().map(|tags| format!("{tags:?}"))
                .unwrap_or_else(|| "null".to_owned())
        );
        let mut found = 0;
        for entry in &state.entries {
            let stamp = format_millis_fixed(entry.timestamp_millis);
            if !search.is_empty()
                && !search
                    .iter()
                    .all(|term| term == &entry.tag || stamp.contains(term))
            {
                continue;
            }
            found += 1;
            if print {
                out.push_str("========================================\n");
            }
            out.push_str(&format!("{} {}", stamp, entry.tag));
            if entry.is_tombstone() {
                out.push_str(" (contents lost)\n");
                continue;
            }
            let size = fs::metadata(&entry.path).map(|m| m.len()).unwrap_or(0);
            out.push_str(&format!(
                " ({}{}, {} bytes)\n",
                if entry.flags & IS_GZIPPED != 0 {
                    "compressed "
                } else {
                    ""
                },
                if entry.flags & IS_TEXT != 0 {
                    "text"
                } else {
                    "data"
                },
                size
            ));
            if show_file || (print && entry.flags & IS_TEXT == 0) {
                out.push_str(&format!("{}\n", entry.path.display()));
            }
            if print && entry.flags & IS_TEXT != 0 {
                match read_entry(entry) {
                    Ok(bytes) => {
                        out.push_str(&String::from_utf8_lossy(&bytes));
                        if !bytes.ends_with(b"\n") {
                            out.push('\n');
                        }
                    }
                    Err(error) => out.push_str(&format!("*** {error}\n")),
                }
            }
        }
        if found == 0 {
            out.push_str("(No entries found.)\n");
        }
        Ok(out.into_bytes())
    }

    fn check_read_permission(
        &self,
        uid: u32,
        pid: i32,
        package_name: &str,
        attribution_tag: Option<&str>,
    ) -> Result<bool, GetNextError> {
        let access = self.access().map_err(GetNextError::Authority)?;
        if access.has_peek_dropbox_data(uid, pid) {
            return Ok(true);
        }
        access
            .enforce_read_logs(uid, pid)
            .map_err(GetNextError::Security)?;
        match access
            .note_get_usage_stats(uid, package_name, attribution_tag)
            .map_err(GetNextError::Authority)?
        {
            AppOpMode::Allowed => Ok(true),
            AppOpMode::Default => {
                access
                    .enforce_package_usage_stats(uid, pid)
                    .map_err(GetNextError::Security)?;
                Ok(true)
            }
            AppOpMode::Ignored | AppOpMode::Errored => Ok(false),
        }
    }

    fn init_locked(&self, state: &mut State) -> io::Result<()> {
        if state.initialized {
            return Ok(());
        }
        fs::create_dir_all(&self.deps.directory)?;
        let metadata = fs::metadata(&self.deps.directory)?;
        if !metadata.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "dropbox path is not a directory",
            ));
        }
        let stat = statvfs(&self.deps.directory)?;
        state.block_size = stat.block_size;
        let mut entries = Vec::new();
        for item in fs::read_dir(&self.deps.directory)? {
            let path = item?.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                let _ = fs::remove_file(path);
                continue;
            };
            if name.ends_with(".tmp") {
                let _ = fs::remove_file(path);
                continue;
            }
            match parse_entry_file(&path, state.block_size) {
                Some(entry) => entries.push(entry),
                None => {
                    log::error!(
                        "DropBoxManagerService: Invalid filename: {}",
                        path.display()
                    );
                    let _ = fs::remove_file(path);
                }
            }
        }
        sort_entries(&mut entries);
        state.entries = entries;
        state.initialized = true;
        Ok(())
    }

    fn create_entry_locked(
        &self,
        state: &mut State,
        temp: Option<&Path>,
        tag: &str,
        flags: i32,
    ) -> io::Result<i64> {
        let mut timestamp = wall_clock_millis();
        let future_index = state
            .entries
            .partition_point(|entry| entry.timestamp_millis < timestamp + FUTURE_THRESHOLD_MILLIS);
        let future = state.entries.split_off(future_index);
        if let Some(last) = state.entries.last() {
            timestamp = timestamp.max(last.timestamp_millis.saturating_add(1));
        }
        for late in future {
            let replacement =
                self.move_existing_to_timestamp(state.block_size, &late, timestamp)?;
            state.entries.push(replacement);
            timestamp = timestamp.saturating_add(1);
        }

        let entry_timestamp = timestamp;
        let path = self.deps.directory.join(entry_filename(
            tag,
            entry_timestamp,
            if temp.is_none() { IS_EMPTY } else { flags },
        ));
        if let Some(temp) = temp {
            fs::rename(temp, &path)?;
        } else {
            OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(&path)?;
        }
        let blocks = blocks_for(fs::metadata(&path)?.len(), state.block_size);
        state.entries.push(EntryFile {
            tag: tag.to_owned(),
            timestamp_millis: entry_timestamp,
            flags: if temp.is_none() { IS_EMPTY } else { flags },
            blocks,
            path,
        });
        sort_entries(&mut state.entries);
        Ok(entry_timestamp)
    }

    fn move_existing_to_timestamp(
        &self,
        block_size: u64,
        entry: &EntryFile,
        timestamp_millis: i64,
    ) -> io::Result<EntryFile> {
        let path =
            self.deps
                .directory
                .join(entry_filename(&entry.tag, timestamp_millis, entry.flags));
        if entry.is_tombstone() {
            OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(&path)?;
        } else {
            fs::rename(&entry.path, &path)?;
        }
        Ok(EntryFile {
            tag: entry.tag.clone(),
            timestamp_millis,
            flags: entry.flags,
            blocks: blocks_for(fs::metadata(&path)?.len(), block_size),
            path,
        })
    }

    fn trim_to_fit_locked(&self, state: &mut State) -> io::Result<u64> {
        // Retain the existing legacy cleanup consumer's error boundary; AMS's original
        // addEntry path below uses typed Settings reads through this same algorithm/state.
        self.trim_to_fit_with_settings(state, |name, default| Ok(self.setting_i32(name, default)))
    }

    fn trim_to_fit_original(&self, state: &mut State) -> Result<u64, AddEntryError> {
        self.trim_to_fit_with_settings(state, |name, default|
            self.deps.settings.get_int_original(name, default).map_err(AddEntryError::Original))
    }

    fn trim_to_fit_with_settings<E: From<io::Error>>(&self, state: &mut State,
        read: impl Fn(&str, i32) -> Result<i32, E>) -> Result<u64, E> {
        let age_seconds = read(SETTING_AGE_SECONDS, DEFAULT_AGE_SECONDS)?;
        state.max_files = read(
            SETTING_MAX_FILES,
            if self.deps.low_ram_device {
                DEFAULT_MAX_FILES_LOW_RAM
            } else {
                DEFAULT_MAX_FILES
            },
        )?;
        let now = wall_clock_millis();
        let cutoff = now.saturating_sub(i64::from(age_seconds).saturating_mul(1_000));
        while state.entries.first().map_or(false, |entry| {
            entry.timestamp_millis <= cutoff
                || state.entries.len() >= state.max_files.max(0) as usize
        }) {
            let entry = state.entries.remove(0);
            entry_dropped(
                DropReason::Aged,
                &entry.tag,
                now.saturating_sub(entry.timestamp_millis),
            );
            let _ = fs::remove_file(entry.path);
        }

        if state
            .cached_quota_at
            .map_or(true, |last| last.elapsed() > QUOTA_RESCAN)
        {
            let quota_percent = read(SETTING_QUOTA_PERCENT, DEFAULT_QUOTA_PERCENT)?;
            let reserve_percent =
                read(SETTING_RESERVE_PERCENT, DEFAULT_RESERVE_PERCENT)?;
            let quota_kb = read(SETTING_QUOTA_KB, DEFAULT_QUOTA_KB)?;
            let stat = statvfs(&self.deps.directory)?;
            let non_reserved = stat.available_blocks.saturating_sub(
                stat.total_blocks
                    .saturating_mul(reserve_percent.max(0) as u64)
                    / 100,
            );
            let max_available = non_reserved.saturating_mul(quota_percent.max(0) as u64) / 100;
            let maximum = (quota_kb.max(0) as u64).saturating_mul(1_024) / state.block_size.max(1);
            state.cached_quota_blocks = maximum.min(max_available);
            state.cached_quota_at = Some(Instant::now());
        }

        if total_blocks(&state.entries) > state.cached_quota_blocks {
            let mut tags: Vec<(String, u64)> = tag_block_lists(&state.entries)
                .into_iter()
                .map(|(tag, (blocks, _))| (tag, blocks))
                .collect();
            tags.sort_by_key(|(_, blocks)| std::cmp::Reverse(*blocks));
            let quota = state.cached_quota_blocks as i128;
            let mut unsqueezed = total_blocks(&state.entries) as i128;
            let mut squeezed = 0_i128;
            for (_, blocks) in &tags {
                if squeezed > 0 && *blocks as i128 <= (quota - unsqueezed) / squeezed {
                    break;
                }
                unsqueezed -= *blocks as i128;
                squeezed += 1;
            }
            let tag_quota = if squeezed == 0 {
                0
            } else {
                (quota - unsqueezed) / squeezed
            };
            for (tag, _) in tags {
                if total_blocks(&state.entries) < state.cached_quota_blocks {
                    break;
                }
                while tag_blocks(&state.entries, &tag) as i128 > tag_quota {
                    let Some(index) = state
                        .entries
                        .iter()
                        .position(|entry| entry.tag == tag && entry.blocks > 0)
                    else {
                        break;
                    };
                    let entry = state.entries.remove(index);
                    entry_dropped(
                        DropReason::ClearingData,
                        &entry.tag,
                        now.saturating_sub(entry.timestamp_millis),
                    );
                    let _ = fs::remove_file(&entry.path);
                    let path = self.deps.directory.join(entry_filename(
                        &entry.tag,
                        entry.timestamp_millis,
                        IS_EMPTY,
                    ));
                    match OpenOptions::new()
                        .create(true)
                        .truncate(true)
                        .write(true)
                        .mode(0o600)
                        .open(&path)
                    {
                        Ok(_) => state.entries.push(EntryFile {
                            tag: entry.tag,
                            timestamp_millis: entry.timestamp_millis,
                            flags: IS_EMPTY,
                            blocks: 0,
                            path,
                        }),
                        Err(error) => log::error!(
                            "DropBoxManagerService: Can't write tombstone file: {error}"
                        ),
                    }
                    sort_entries(&mut state.entries);
                }
            }
        }
        Ok(state.cached_quota_blocks.saturating_mul(state.block_size))
    }

    fn setting_i32(&self, name: &str, default: i32) -> i32 {
        self.deps
            .settings
            .get_string(name)
            .ok()
            .flatten()
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    }

    fn schedule_broadcast(
        self: &Arc<Self>,
        tag: &str,
        timestamp_millis: i64,
    ) -> Result<(), String> {
        let (deferred, delay) = {
            let mut state = lock_unpoisoned(&self.state);
            if state.low_priority_tags.as_ref().map_or(false, |tags| {
                tags.iter().any(|entry| entry.as_deref() == Some(tag))
            }) {
                let delay = state.low_priority_rate_limit_millis;
                if let Some(pending) = state.deferred.get_mut(tag) {
                    pending.timestamp_millis = timestamp_millis;
                    pending.dropped_count = pending.dropped_count.wrapping_add(1);
                    return Ok(());
                }
                state.deferred.insert(
                    tag.to_owned(),
                    DeferredBroadcast {
                        timestamp_millis,
                        dropped_count: 0,
                    },
                );
                (true, delay)
            } else {
                (false, 0)
            }
        };
        let weak = Arc::downgrade(self);
        let tag = tag.to_owned();
        let send = move || {
            if let Some(service) = weak.upgrade() {
                service.dispatch_broadcast(&tag, timestamp_millis, deferred);
            }
        };
        if deferred {
            // Handler.sendMessageDelayed clamps negative delays, not the stored resource value.
            post_to_handler(&self.deps.foreground, delay.max(0) as u64, send)
                .map_err(|error| format!("FgThread rejected deferred DropBox broadcast: {error}"))
        } else {
            HandlerExecutor::new(&self.deps.foreground)
                .execute(send)
                .map_err(|error| format!("FgThread rejected DropBox broadcast: {error}"))
        }
    }

    fn dispatch_broadcast(&self, tag: &str, timestamp_millis: i64, deferred: bool) {
        let (timestamp_millis, dropped_count, registered_only) = {
            let mut state = lock_unpoisoned(&self.state);
            let pending = deferred.then(|| state.deferred.remove(tag)).flatten();
            if deferred && pending.is_none() {
                // A stale MSG_SEND_DEFERRED_BROADCAST must not recreate a consumed Intent.
                return;
            }
            (
                pending
                    .as_ref()
                    .map_or(timestamp_millis, |pending| pending.timestamp_millis),
                pending.as_ref().map_or(0, |pending| pending.dropped_count),
                // Java adds REGISTERED_ONLY at dispatch, not enqueue.
                !state.booted,
            )
        };
        let broadcasts = self.deps.broadcasts.as_ref().unwrap_or_else(|| {
            (self.deps.uncaught_failure)("DropBox broadcast consumer is unattached")
        });
        if let Err(error) = broadcast::send_entry_added_to_all_users_with_read_logs(
            broadcasts,
            DropBoxBroadcast {
                tag: tag.to_owned(),
                timestamp_millis,
                dropped_count,
                registered_only,
                options: deferred.then(|| deferred_broadcast_options(tag)),
            },
        ) {
            (self.deps.uncaught_failure)(&error);
        }
    }

    fn access(&self) -> Result<&dyn DropBoxAccessAuthority, String> {
        self.deps.access.as_deref().ok_or_else(|| {
            "DropBox entry reading requires its original permission/AppOps consumer".to_owned()
        })
    }
}

impl SystemServerWtfDropBox for NativeDropBoxManagerService {
    fn is_tag_enabled_original(&self, tag: &str) -> Result<bool, CallbackFailure> {
        NativeDropBoxManagerService::is_tag_enabled_original(self, tag)
    }

    fn is_tag_enabled(&self, tag: &str) -> Result<bool, String> {
        NativeDropBoxManagerService::is_tag_enabled(self, tag)
    }

    fn add_text_original(self: Arc<Self>, tag: &str, text: &[u16]) -> Result<(), CallbackFailure> {
        NativeDropBoxManagerService::add_text_original(&self, tag, text)
    }

    fn add_text(self: Arc<Self>, tag: &str, text: &str) -> Result<(), String> {
        NativeDropBoxManagerService::add_text(&self, tag, text)
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct OneShotTask(Option<Box<dyn FnOnce() + Send + 'static>>);

struct OneShotTaskDispatcher;

impl TypedEventDispatcher<OneShotTask> for OneShotTaskDispatcher {
    fn dispatch(&self, mut event: OneShotTask) {
        if let Some(task) = event.0.take() {
            task();
        }
    }
}

fn post_to_handler<F>(
    handler: &Handler,
    delay_millis: u64,
    task: F,
) -> Result<(), native_framework::native_handler_runtime::HandlerError>
where
    F: FnOnce() + Send + 'static,
{
    handler.typed(Arc::new(OneShotTaskDispatcher)).send_delayed(
        OneShotTask(Some(Box::new(task))),
        delay_millis,
        MessageOptions::default(),
    )
}

fn wall_clock_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}

fn format_millis_fixed(timestamp_millis: i64) -> String {
    let seconds: libc::time_t = timestamp_millis.div_euclid(1_000);
    let mut broken_down = std::mem::MaybeUninit::<libc::tm>::uninit();
    if unsafe { libc::localtime_r(&seconds, broken_down.as_mut_ptr()) }.is_null() {
        return timestamp_millis.to_string();
    }
    let broken_down = unsafe { broken_down.assume_init() };
    let mut output = [0_u8; 32];
    let format = b"%Y-%m-%d %H:%M:%S\0";
    let length = unsafe {
        strftime(
            output.as_mut_ptr().cast(),
            output.len(),
            format.as_ptr().cast(),
            &broken_down,
        )
    };
    if length == 0 {
        timestamp_millis.to_string()
    } else {
        String::from_utf8_lossy(&output[..length]).into_owned()
    }
}

struct FileSystemStats {
    block_size: u64,
    available_blocks: u64,
    total_blocks: u64,
}

fn statvfs(path: &Path) -> io::Result<FileSystemStats> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in dropbox path"))?;
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    if unsafe { libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let stats = unsafe { stats.assume_init() };
    Ok(FileSystemStats {
        block_size: stats.f_bsize,
        available_blocks: stats.f_bavail,
        total_blocks: stats.f_blocks,
    })
}

fn blocks_for(size: u64, block_size: u64) -> u64 {
    size.saturating_add(block_size.saturating_sub(1)) / block_size.max(1)
}

fn total_blocks(entries: &[EntryFile]) -> u64 {
    entries.iter().map(|entry| entry.blocks).sum()
}

fn sort_entries(entries: &mut [EntryFile]) {
    entries.sort_by(|left, right| {
        left.timestamp_millis
            .cmp(&right.timestamp_millis)
            .then_with(|| left.tag.cmp(&right.tag))
            .then_with(|| left.flags.cmp(&right.flags))
    });
}

fn tag_blocks(entries: &[EntryFile], tag: &str) -> u64 {
    entries
        .iter()
        .filter(|entry| entry.tag == tag)
        .map(|entry| entry.blocks)
        .sum()
}

fn tag_block_lists(entries: &[EntryFile]) -> BTreeMap<String, (u64, Vec<usize>)> {
    let mut result = BTreeMap::new();
    for (index, entry) in entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.blocks > 0)
    {
        let value = result
            .entry(entry.tag.clone())
            .or_insert((0_u64, Vec::new()));
        value.0 = value.0.saturating_add(entry.blocks);
        value.1.push(index);
    }
    result
}

fn entry_filename(tag: &str, timestamp_millis: i64, flags: i32) -> String {
    let extension = if flags & IS_EMPTY != 0 {
        ".lost"
    } else if flags & IS_TEXT != 0 && flags & IS_GZIPPED != 0 {
        ".txt.gz"
    } else if flags & IS_TEXT != 0 {
        ".txt"
    } else if flags & IS_GZIPPED != 0 {
        ".dat.gz"
    } else {
        ".dat"
    };
    format!("{}@{timestamp_millis}{extension}", uri_encode(tag))
}

fn parse_entry_file(path: &Path, block_size: u64) -> Option<EntryFile> {
    let original = path.file_name()?.to_str()?;
    let at = original.rfind('@')?;
    let tag = uri_decode(&original[..at])?;
    let (stamp, flags) = if let Some(stamp) = original[at + 1..].strip_suffix(".txt.gz") {
        (stamp, IS_TEXT | IS_GZIPPED)
    } else if let Some(stamp) = original[at + 1..].strip_suffix(".dat.gz") {
        (stamp, IS_GZIPPED)
    } else if let Some(stamp) = original[at + 1..].strip_suffix(".txt") {
        (stamp, IS_TEXT)
    } else if let Some(stamp) = original[at + 1..].strip_suffix(".dat") {
        (stamp, 0)
    } else if let Some(stamp) = original[at + 1..].strip_suffix(".lost") {
        (stamp, IS_EMPTY)
    } else {
        return None;
    };
    let timestamp_millis = stamp.parse().ok()?;
    let blocks = blocks_for(fs::metadata(path).ok()?.len(), block_size);
    Some(EntryFile {
        tag,
        timestamp_millis,
        flags,
        blocks,
        path: path.to_owned(),
    })
}

fn uri_encode(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || b"_-!.~'()*".contains(byte) {
            encoded.push(*byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn uri_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = *bytes.get(index + 1)?;
            let low = *bytes.get(index + 2)?;
            decoded.push((hex(high)? << 4) | hex(low)?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn hex(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

fn read_entry(entry: &EntryFile) -> io::Result<Vec<u8>> {
    let file = File::open(&entry.path)?;
    let mut bytes = Vec::new();
    if entry.flags & IS_GZIPPED != 0 {
        GzDecoder::new(file).read_to_end(&mut bytes)?;
    } else {
        io::BufReader::new(file).read_to_end(&mut bytes)?;
    }
    Ok(bytes)
}

fn read_entry_limited(entry: &EntryFile, limit: usize) -> io::Result<Vec<u8>> {
    let file = File::open(&entry.path)?;
    let mut bytes = Vec::new();
    if entry.flags & IS_GZIPPED != 0 {
        GzDecoder::new(file)
            .take(limit as u64)
            .read_to_end(&mut bytes)?;
    } else {
        file.take(limit as u64).read_to_end(&mut bytes)?;
    }
    Ok(bytes)
}

fn dump_proto(entries: &[EntryFile], search: &[String]) -> Vec<u8> {
    const PROTO_MAX_DATA_BYTES: usize = 256 * 1_024;
    let mut output = Vec::new();
    for entry in entries.iter().filter(|entry| {
        let stamp = format_millis_fixed(entry.timestamp_millis);
        search
            .iter()
            .all(|term| term == &entry.tag || stamp.contains(term))
    }) {
        if entry.is_tombstone() {
            continue;
        }
        let Ok(data) = read_entry_limited(entry, PROTO_MAX_DATA_BYTES) else {
            continue;
        };
        let mut encoded_entry = Vec::new();
        encoded_entry.push(0x08); // Entry.time_ms, varint.
        append_varint(&mut encoded_entry, entry.timestamp_millis as u64);
        encoded_entry.push(0x12); // Entry.data, length-delimited.
        append_varint(&mut encoded_entry, data.len() as u64);
        encoded_entry.extend_from_slice(&data);
        output.push(0x0a); // DropBoxManagerServiceDumpProto.entries.
        append_varint(&mut output, encoded_entry.len() as u64);
        output.extend_from_slice(&encoded_entry);
    }
    output
}

fn append_varint(output: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        output.push((value as u8) | 0x80);
        value >>= 7;
    }
    output.push(value as u8);
}

#[repr(C)]
struct NativeDropBoxByteSlice {
    data: *const u8,
    len: usize,
}

#[repr(C)]
struct NativeDropBoxEntryResult {
    status: i32,
    tag: NativeDropBoxByteSlice,
    timestamp_millis: i64,
    flags: i32,
    fd: i32,
}

fn boxed_slice(value: &[u8]) -> NativeDropBoxByteSlice {
    let value = value.to_vec().into_boxed_slice();
    let len = value.len();
    let data = Box::into_raw(value).cast::<u8>();
    NativeDropBoxByteSlice { data, len }
}

#[no_mangle]
/// Releases the strong owner reference transferred to the C++ Binder bridge.
///
/// # Safety
/// `service` must be the live pointer returned by `Arc::into_raw` in `publish_binder`, exactly once.
unsafe extern "C" fn native_dropbox_release_service(service: *const c_void) {
    if !service.is_null() {
        unsafe { drop(Arc::from_raw(service.cast::<NativeDropBoxManagerService>())) };
    }
}

#[no_mangle]
/// Handles one generated-AIDL addData call.
///
/// # Safety
/// The service and byte ranges must remain valid for this synchronous call.
unsafe extern "C" fn native_dropbox_add_data(
    service: *const c_void,
    tag: *const u8,
    tag_len: usize,
    data: *const u8,
    data_len: usize,
    flags: i32,
) -> i32 {
    let owner_pointer = service.cast::<NativeDropBoxManagerService>();
    unsafe { Arc::increment_strong_count(owner_pointer) };
    let owner = unsafe { Arc::from_raw(owner_pointer) };
    let tag = String::from_utf8_lossy(unsafe { ffi_bytes(tag, tag_len) });
    let data = unsafe { ffi_bytes(data, data_len) };
    let result = owner.add_data(&tag, data, flags);
    match result {
        Ok(()) => 0,
        Err(_) if flags & IS_EMPTY != 0 => -libc::EINVAL,
        Err(_) => -libc::EIO,
    }
}

#[no_mangle]
/// Handles one generated-AIDL addFile call without taking ownership of `fd`.
///
/// # Safety
/// The service/tag range and `fd` must remain valid for this synchronous call.
unsafe extern "C" fn native_dropbox_add_file(
    service: *const c_void,
    tag: *const u8,
    tag_len: usize,
    fd: i32,
    flags: i32,
) -> i32 {
    let owner_pointer = service.cast::<NativeDropBoxManagerService>();
    unsafe { Arc::increment_strong_count(owner_pointer) };
    let owner = unsafe { Arc::from_raw(owner_pointer) };
    let tag = String::from_utf8_lossy(unsafe { ffi_bytes(tag, tag_len) });
    let result = owner.add_file(&tag, fd, flags);
    match result {
        Ok(()) => 0,
        Err(error) if error.contains("real file") || flags & IS_EMPTY != 0 => -libc::EINVAL,
        Err(_) => -libc::EIO,
    }
}

#[no_mangle]
/// Reads one tag-enabled decision for the generated Binder stub.
///
/// # Safety
/// All pointers must be valid for this synchronous call and `enabled` must be writable.
unsafe extern "C" fn native_dropbox_is_tag_enabled(
    service: *const c_void,
    tag: *const u8,
    tag_len: usize,
    enabled: *mut bool,
) -> i32 {
    let owner = unsafe { &*service.cast::<NativeDropBoxManagerService>() };
    let tag = String::from_utf8_lossy(unsafe { ffi_bytes(tag, tag_len) });
    match owner.is_tag_enabled(&tag) {
        Ok(value) => {
            unsafe { *enabled = value };
            0
        }
        Err(_) => -libc::EIO,
    }
}

#[no_mangle]
/// Returns the next entry and transfers any returned FD to the C++ parcelable.
///
/// # Safety
/// The service and every indicated byte range must be valid for this synchronous call.
unsafe extern "C" fn native_dropbox_get_next_entry(
    service: *const c_void,
    tag: *const u8,
    tag_len: usize,
    has_tag: bool,
    millis: i64,
    package_name: *const u8,
    package_name_len: usize,
    attribution_tag: *const u8,
    attribution_tag_len: usize,
    has_attribution_tag: bool,
) -> NativeDropBoxEntryResult {
    let owner = unsafe { &*service.cast::<NativeDropBoxManagerService>() };
    let tag_bytes = unsafe { ffi_bytes(tag, tag_len) };
    let tag = has_tag.then(|| String::from_utf8_lossy(tag_bytes));
    let package_name =
        String::from_utf8_lossy(unsafe { ffi_bytes(package_name, package_name_len) });
    let attribution_bytes = unsafe { ffi_bytes(attribution_tag, attribution_tag_len) };
    let attribution = has_attribution_tag.then(|| String::from_utf8_lossy(attribution_bytes));
    let empty = || NativeDropBoxByteSlice {
        data: std::ptr::null(),
        len: 0,
    };
    match owner.get_next_entry(
        tag.as_deref(),
        millis,
        &package_name,
        attribution.as_deref(),
    ) {
        Ok(Some(entry)) => NativeDropBoxEntryResult {
            status: 0,
            tag: boxed_slice(entry.tag.as_bytes()),
            timestamp_millis: entry.timestamp_millis,
            flags: entry.flags,
            fd: entry.file.map_or(-1, IntoRawFd::into_raw_fd),
        },
        Ok(None) => NativeDropBoxEntryResult {
            status: 1,
            tag: empty(),
            timestamp_millis: 0,
            flags: 0,
            fd: -1,
        },
        Err(GetNextError::Security(_)) => NativeDropBoxEntryResult {
            status: -libc::EACCES,
            tag: empty(),
            timestamp_millis: 0,
            flags: 0,
            fd: -1,
        },
        Err(GetNextError::Authority(_)) => NativeDropBoxEntryResult {
            status: -libc::EPERM,
            tag: empty(),
            timestamp_millis: 0,
            flags: 0,
            fd: -1,
        },
        Err(GetNextError::Io(_)) => NativeDropBoxEntryResult {
            status: -libc::EIO,
            tag: empty(),
            timestamp_millis: 0,
            flags: 0,
            fd: -1,
        },
    }
}

#[no_mangle]
/// Materializes a permission-checked dumpsys response for the Binder bridge.
///
/// # Safety
/// The service/args pointers must be valid and `status` must be writable.
unsafe extern "C" fn native_dropbox_dump(
    service: *const c_void,
    args: *const u8,
    args_len: usize,
    status: *mut i32,
) -> NativeDropBoxByteSlice {
    let owner = unsafe { &*service.cast::<NativeDropBoxManagerService>() };
    let bytes = if args_len == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(args, args_len) }
    };
    let args: Vec<String> = bytes
        .split(|byte| *byte == 0)
        .filter(|arg| !arg.is_empty())
        .map(|arg| String::from_utf8_lossy(arg).into_owned())
        .collect();
    match owner.dump(&args) {
        Ok(output) => {
            unsafe { *status = 0 };
            boxed_slice(&output)
        }
        Err(error) => {
            unsafe { *status = -libc::EACCES };
            boxed_slice(format!("Permission Denial: {error}\n").as_bytes())
        }
    }
}

#[no_mangle]
/// Releases a byte slice previously returned by this crate.
///
/// # Safety
/// `data,len` must identify one still-owned allocation returned by `boxed_slice`, exactly once.
unsafe extern "C" fn native_dropbox_free_bytes(data: *const u8, len: usize) {
    if !data.is_null() {
        unsafe {
            drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(
                data.cast_mut(),
                len,
            )))
        };
    }
}

unsafe fn ffi_bytes<'a>(data: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data, len) }
    }
}

extern "C" {
    fn strftime(
        destination: *mut std::os::raw::c_char,
        max_size: usize,
        format: *const std::os::raw::c_char,
        time: *const libc::tm,
    ) -> usize;
    fn native_dropbox_publish_service(service: *const c_void) -> i32;
    fn native_dropbox_write_dropped_atom(
        reason: i32,
        tag: *const u8,
        tag_len: usize,
        entry_age_millis: i64,
    );
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ProcessStatsService's selected Parcel snapshot, commit and AtomicFile writer.
//! Running records remain in the parent owner. Tokens/tables below exist only while preparing
//! the original pending Parcel and are not a second statistics authority or history cache.
#[cfg(native_services_image)]
use native_framework::native_system;
#[cfg(not(native_services_image))]
use native_system_sdk as native_system;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use binder::binder_impl::Parcel;
use native_framework::native_atomic_file::{self, into_callback_failure as io_failure, AtomicFile};
use native_framework::native_binder_death::proxy;
use native_framework::native_binder_failure_sdk::status_to_callback_failure;
use native_framework::native_handler_runtime::{HandlerError, HandlerExecutor};
use std::sync::MutexGuard;

type Result<T> = std::result::Result<T, CallbackFailure>;
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}
pub(super) struct Persistence {
    pending_monitor: Monitor,
    pending: Mutex<Pending>,
    file_monitor: Monitor,
    // Retains the original mFile AtomicFile even though getCurrentFile reads its base File.
    current: Mutex<Option<AtomicFile>>,
    pss_requester: Arc<dyn Fn(bool, bool) -> Result<()> + Send + Sync>,
}
#[derive(Default)]
struct Pending {
    data: Option<Parcel>,
    file: Option<AtomicFile>,
    committed: bool,
}
impl Persistence {
    pub(super) fn new(
        file: AtomicFile,
        pss_requester: Arc<dyn Fn(bool, bool) -> Result<()> + Send + Sync>,
    ) -> Self {
        Self {
            pending_monitor: Monitor::new(),
            pending: Mutex::new(Pending::default()),
            file_monitor: Monitor::new(),
            current: Mutex::new(Some(file)),
            pss_requester,
        }
    }
}

impl ProcessStatsInternalOwner {
    /// Original ProcStatsRunnable invokes this on the same AMS Handler, rather than on Binder.
    pub(crate) fn write_state_async(self: &Arc<Self>) -> Result<()> {
        let _stats = self.monitor.enter();
        let commit = {
            let mut state = lock(&self.state);
            if state.shutting_down {
                return Ok(());
            }
            std::mem::replace(&mut state.commit_pending, false)
        };
        self.write_state_locked(false, commit)
    }

    fn write_state_locked(self: &Arc<Self>, sync: bool, commit: bool) -> Result<()> {
        let initial_time;
        {
            let _pending = self.persistence.pending_monitor.enter();
            let now = uptime_millis();
            let prepare = {
                let pending = lock(&self.persistence.pending);
                pending.data.is_none() || !pending.committed
            };
            if prepare {
                let mut parcel = Parcel::new();
                let end_realtime = elapsed_realtime_millis();
                {
                    let mut state = lock(&self.state);
                    state.end_realtime = end_realtime;
                    state.end_uptime = now;
                    if commit {
                        state.flags |= 1;
                    } // FLAG_COMPLETE
                }
                // The original writeToParcel wrapper takes this time before its header.
                let write_now = uptime_millis() as i64;
                let prefix = (|| {
                    for value in [0x50535454, 41, 16, 8, 10, 16, 4096] {
                        write_int(&mut parcel, value)?;
                    }
                    Ok(())
                })();
                if let Err(error) = prefix {
                    let retired = lock(&self.persistence.pending).data.replace(parcel);
                    drop(retired);
                    return Err(error);
                }
                let snapshot = {
                    let mut state = lock(&self.state);
                    Snapshot::capture(&mut state, write_now)
                };
                let serialized = snapshot.write(&mut parcel, self, write_now);
                // mPendingWrite is assigned before writeToParcel. Preserve the partial new
                // Parcel on failure; its old file/committed fields have not been assigned yet.
                let retired = lock(&self.persistence.pending).data.replace(parcel);
                drop(retired);
                serialized?;
                let base = {
                    let _file = self.persistence.file_monitor.enter();
                    lock(&self.state).current_file.clone()
                };
                let file = AtomicFile::new(base).map_err(io_failure)?;
                let retired = {
                    let mut pending = lock(&self.persistence.pending);
                    let retired = pending.file.replace(file);
                    pending.committed = commit;
                    retired
                };
                drop(retired);
            }
            if commit {
                self.reset_safely()?;
                self.update_file_locked()?;
                (self.persistence.pss_requester)(true, false)?;
            }
            let last_write = uptime_millis();
            lock(&self.state).last_write = last_write;
            initial_time = uptime_millis().wrapping_sub(now);
            if !sync {
                let background =
                    native_framework::native_background_thread::BackgroundThread::process_shared()
                        .map_err(CallbackFailure::new)?;
                let owner = Arc::clone(self);
                // Handler.post returns false on a closed queue; the original caller ignores it.
                match HandlerExecutor::new(&background.handler())
                    .execute_fallible(move || owner.perform_write_state(initial_time))
                {
                    Ok(()) | Err(HandlerError::QueueClosed) => return Ok(()),
                    Err(HandlerError::CallbackFailed(error)) => return Err(error),
                    Err(error) => return Err(CallbackFailure::new(error)),
                }
            }
        }
        self.perform_write_state(initial_time)
    }

    fn update_file_locked(&self) -> Result<()> {
        let _file = self.persistence.file_monitor.enter();
        let (base, clock) = {
            let state = lock(&self.state);
            (state.base_dir.clone(), state.start_clock_string.clone())
        };
        let mut name: Vec<u16> = "state-v2-".to_utf16_vec();
        name.extend(clock);
        name.extend(".bin".encode_utf16());
        let path = base
            .child(Some(&name))
            .map_err(|e| file_failure(e.into()))?;
        let file = AtomicFile::new(path.clone()).map_err(io_failure)?;
        let retired_file = lock(&self.persistence.current).replace(file);
        let retired_path = std::mem::replace(&mut lock(&self.state).current_file, path);
        drop(retired_file);
        drop(retired_path);
        drop(_file);
        let now = uptime_millis();
        lock(&self.state).last_write = now;
        Ok(())
    }

    fn perform_write_state(&self, initial_time: u64) -> Result<()> {
        let _pending = self.persistence.pending_monitor.enter();
        let (data, file) = {
            let mut pending = lock(&self.persistence.pending);
            pending.committed = false;
            if pending.data.is_none() {
                return Ok(());
            }
            (
                pending.data.take().expect("checked pending Parcel"),
                pending.file.take(),
            )
        };
        // Acquire mFileLock before leaving mPendingWriteLock. No storage guard spans either.
        let _file = self.persistence.file_monitor.enter();
        drop(_pending);
        let result = (|| {
            let start = uptime_millis();
            let mut file = file.ok_or_else(|| {
                native_framework::native_throwable_sdk::null_pointer_message(None)
            })?;
            let mut stream = None;
            let write = (|| -> std::io::Result<()> {
                stream = Some(file.start_write_stream(0)?);
                let bytes = data.marshal().map_err(|error| {
                    std::io::Error::new(std::io::ErrorKind::Other, ParcelMarshallFailure(error))
                })?;
                let output = stream.as_ref().expect("startWrite completed");
                output.write(&bytes).map_err(|error| error.into_io())?;
                // FileOutputStream inherits OutputStream.flush(): a no-op; no fsync is added.
                file.finish_write_stream(Some(output))?;
                let duration = uptime_millis()
                    .wrapping_sub(start)
                    .wrapping_add(initial_time);
                native_framework::native_event_log_client::write_event_array(
                    525_000,
                    Some(&[
                        native_framework::native_event_log_client::EventItem::String("procstats"),
                        native_framework::native_event_log_client::EventItem::Int64(
                            duration as i64,
                        ),
                    ]),
                );
                Ok(())
            })();
            match write {
                Ok(()) => Ok(()),
                Err(error) if native_atomic_file::is_io_error(&error) => {
                    let Some(readout) = native_atomic_file::exception_readout(&error) else {
                        // Actual AtomicFile/FOS IOException producers supply this readout.
                        // An unrepresented future carrier must retain its original failure,
                        // not panic or print Display text as a fabricated Throwable stack.
                        return Err(io_failure(error));
                    };
                    log_write_error(readout)?;
                    file.fail_write_stream(stream.as_ref()).map_err(io_failure)
                }
                Err(error) => {
                    if let Some(error) = error
                        .get_ref()
                        .and_then(|e| e.downcast_ref::<ParcelMarshallFailure>())
                    {
                        return Err(status_to_callback_failure(error.0.into()));
                    }
                    Err(io_failure(error))
                }
            }
        })();
        // A14's finally is ordered statements, not an unconditional unlock guard:
        // recycle(); trimHistoricStatesWriteLF(); mFileLock.unlock(). If trim throws,
        // Java skips unlock and that same thread retains this recursive acquisition.
        drop(data);
        if let Err(failure) = self.trim_historic_states() {
            // The mature Guard owns an Arc of this monitor specifically so forgetting an
            // acquisition cannot destroy a held mutex (thread_primitives/client.rs40).
            // Preserve only this original failed-trim path; do not infer a cleanup policy.
            std::mem::forget(_file);
            return Err(failure);
        }
        drop(_file);
        result
    }

    fn trim_historic_states(&self) -> Result<()> {
        let base = lock(&self.state).base_dir.clone();
        let prefix: Vec<u16> = "state-v2-".to_utf16_vec();
        if let Some(files) = base.list_files().map_err(|e| file_failure(e.into()))? {
            for file in files {
                if !file.name().starts_with(&prefix) {
                    let _ = file.delete().map_err(|e| file_failure(e.into()))?;
                }
            }
        }
        // getCommittedFilesLF rereads the directory after the first pass, and checks its
        // unfiltered length before excluding the exact current base pathname.
        let Some(files) = base.list_files().map_err(|e| file_failure(e.into()))? else { return Ok(()); };
        if files.len() <= 8 {
            return Ok(());
        }
        let current = lock(&self.state).current_file.clone();
        let mut paths: Vec<_> = files
            .into_iter()
            .filter(|file| {
                file.name().starts_with(&prefix) && file.as_utf16() != current.as_utf16()
            })
            .collect();
        paths.sort_by(|left, right| left.as_utf16().cmp(right.as_utf16()));
        let remove = paths.len().saturating_sub(8);
        for file in paths.into_iter().take(remove) {
            let mut message: Vec<u16> = "Pruning old procstats: ".to_utf16_vec();
            message.extend_from_slice(file.as_utf16());
            native_framework::native_log_output::info_nullable(
                3,
                Some(&"ProcessStatsService".to_utf16_vec()),
                Some(&message),
            )?;
            let _ = file.delete().map_err(|e| file_failure(e.into()))?;
        }
        Ok(())
    }

    pub(super) fn on_property_changed(self: &Arc<Self>) -> Result<()> {
        let _stats = self.monitor.enter();
        let runtime = get("persist.sys.dalvik.vm.lib.2").unwrap_or_default();
        if lock(&self.state).runtime == runtime {
            return Ok(());
        }
        {
            let mut state = lock(&self.state);
            state.flags |= FLAG_SYSPROPS;
            state.sysprops_changed = true;
        }
        // Original callback explicitly commits synchronously, even during shutdown; it does
        // not route through the overload that consumes mCommitPending or tests mShuttingDown.
        self.write_state_locked(true, true)?;
        let runtime = get("persist.sys.dalvik.vm.lib.2").unwrap_or_default();
        lock(&self.state).runtime = runtime;
        Ok(())
    }
}
#[derive(Debug)]
struct ParcelMarshallFailure(binder::StatusCode);
impl std::fmt::Display for ParcelMarshallFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "{:?}", self.0)
    }
}
impl std::error::Error for ParcelMarshallFailure {}
fn log_write_error(readout: native_throwable_print_abi::BorrowedException) -> Result<()> {
    // The actual I/O error retains its original Throwable and shared code through printlns.
    unsafe {
        native_framework::native_log_output::write_exception_utf16(
            3,
            5,
            &"ProcessStatsService".to_utf16_vec(),
            &"Error writing process statistics"
                .to_utf16_vec(),
            readout,
        )
    }
    .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
    Ok(())
}

// This is the on-disk v41 representation, not additional mutable owner state. Sparse
// allocation offsets may differ from the VM's in-memory arrays; all table keys and actual
// values are emitted together, and the original readFromParcel consumes that same encoding.
enum Token {
    Int(i32),
    Long(i64),
    String(String),
}
struct LongTable {
    sequence: i32,
    arrays: Vec<Vec<i64>>,
}
impl LongTable {
    fn new(sequence: i32) -> Self {
        Self {
            sequence,
            arrays: vec![Vec::new()],
        }
    }
    fn keys(&mut self, values: impl IntoIterator<Item = (i32, Vec<i64>)>) -> Vec<i32> {
        let mut keys = Vec::new();
        for (id, values) in values {
            if self.arrays.last().expect("initial sparse array").len() + values.len() > 4096 {
                self.arrays
                    .last_mut()
                    .expect("initial sparse array")
                    .resize(4096, 0);
                self.arrays.push(Vec::new());
            }
            let array = self.arrays.len() - 1;
            let data = self.arrays.last_mut().expect("sparse array");
            keys.push(((array as i32) << 8) | ((data.len() as i32) << 16) | id);
            data.extend(values);
        }
        keys
    }
}
struct Snapshot {
    header: Vec<Token>,
    body: Vec<Token>,
    table: LongTable,
}
struct Builder {
    body: Vec<Token>,
    table: LongTable,
    strings: BTreeMap<String, i32>,
}
impl Builder {
    fn int(&mut self, value: i32) {
        self.body.push(Token::Int(value));
    }
    fn long(&mut self, value: i64) {
        self.body.push(Token::Long(value));
    }
    fn string(&mut self, value: &str) {
        self.body.push(Token::String(value.to_owned()));
    }
    fn common(&mut self, value: &str) {
        if let Some(index) = self.strings.get(value).copied() {
            self.int(index);
        } else {
            let index = self.strings.len() as i32;
            self.strings.insert(value.to_owned(), index);
            self.int(!index);
            self.string(value);
        }
    }
    fn table(&mut self, values: impl IntoIterator<Item = (i32, Vec<i64>)>) {
        let keys = self.table.keys(values);
        self.int(self.table.sequence);
        self.int(keys.len() as i32);
        for key in keys {
            self.int(key);
        }
    }
    fn source(&mut self, key: &AssociationSourceKey, value: &AssociationSource) {
        self.int(key.uid as i32);
        self.common(&key.process);
        self.common(&key.package);
        self.int(value.count);
        self.long(value.duration);
        self.int(value.active_count);
        if let Some(durations) = &value.active_durations {
            self.int(1);
            self.table(durations.iter().map(|(key, value)| (*key, vec![*value])));
        } else {
            self.int(0);
            self.int(value.active_proc_state);
            self.long(value.active_duration);
        }
    }
    fn process(&mut self, value: &ProcessPssState, now: i64) {
        self.int(i32::from(value.multi_package));
        self.table(
            value
                .durations
                .iter()
                .map(|(key, value)| (*key, vec![*value])),
        );
        self.table(
            value
                .by_combined_state
                .iter()
                .map(|(key, value)| (*key, value.to_vec())),
        );
        for number in value.total_running {
            self.long(number);
        }
        self.long(value.total_running_duration.wrapping_add(
            if value.total_running_start_time != 0 {
                now.wrapping_sub(value.total_running_start_time)
            } else {
                0
            },
        ));
        self.int(0); // Original v41 reserved mNumExcessiveWake field.
        self.int(value.excessive_cpu);
        self.int(value.cached_kill_count);
        if value.cached_kill_count > 0 {
            for number in value.cached_kill_pss {
                self.long(number);
            }
        }
        self.int(value.common_sources.len() as i32);
        for (key, source) in &value.common_sources {
            self.source(key, &lock(source));
        }
    }
}
impl Snapshot {
    fn capture(state: &mut State, now: i64) -> Self {
        // Original writeToParcel commits common processes first, then noncommon package
        // processes/services/associations. No UID commit is inserted here (A14 does not do it).
        for common in state.common_processes.values() {
            lock(&common.tracker).commit_time(now);
        }
        for (key, process) in &state.processes {
            if let Some(tracker) = &process.pss {
                let common = state.common_processes.get(&(key.name.clone(), key.uid));
                if common.map_or(true, |common| !Arc::ptr_eq(tracker, &common.tracker)) {
                    lock(tracker).commit_time(now);
                }
            }
        }
        for service in state.services.values_mut() {
            service.commit_time(now as u64);
        }
        for association in state.associations.values() {
            lock(association).commit_time(now);
        }
        let mut header = Vec::new();
        header.push(Token::Int(state.num_aggregated));
        for value in [
            state.start_clock,
            state.start_realtime as i64,
            state.end_realtime as i64,
            state.start_uptime as i64,
            state.end_uptime as i64,
        ] {
            header.push(Token::Long(value));
        }
        for (count, time) in state.pss_type_counts {
            header.push(Token::Long(count));
            header.push(Token::Long(time));
        }
        header.push(Token::String(state.runtime.clone()));
        header.push(Token::Int(i32::from(state.has_swapped_out_pss)));
        header.push(Token::Int(state.flags as i32));
        let mut builder = Builder {
            body: Vec::new(),
            table: LongTable::new(state.table_sequence),
            strings: BTreeMap::new(),
        };
        // The shared sparse table is written before the remaining body. Its rows are collected
        // from the same snapshot, then emitted once with every matching table key.
        builder.table(
            state
                .sys_mem_usage
                .iter()
                .enumerate()
                .filter(|(_, row)| row[0] != 0)
                .map(|(id, row)| ((id as i32) * 16, row.to_vec())),
        );
        builder.int(state.uid_states.len() as i32);
        for (uid, value) in &state.uid_states {
            builder.int(*uid as i32);
            builder.table(
                value
                    .durations
                    .iter()
                    .map(|(id, value)| (*id, vec![*value])),
            );
            builder.long(value.total_running_duration.wrapping_add(
                if value.total_running_start_time != 0 {
                    now.wrapping_sub(value.total_running_start_time)
                } else {
                    0
                },
            ));
        }
        let mut names: BTreeMap<&str, Vec<(&ProcessKey, &Arc<Mutex<ProcessPssState>>)>> =
            BTreeMap::new();
        for common in state.common_processes.values() {
            names
                .entry(&common.package.name)
                .or_default()
                .push((&common.package, &common.tracker));
        }
        builder.int(names.len() as i32);
        for (name, values) in names {
            builder.common(name);
            builder.int(values.len() as i32);
            for (key, process) in values {
                builder.int(key.uid as i32);
                builder.common(&key.package);
                builder.long(key.version);
                builder.process(&lock(process), now);
            }
        }
        type PackageRows<'a> = BTreeMap<&'a str, BTreeMap<u32, BTreeMap<i64, Vec<&'a ProcessKey>>>>;
        let mut packages: PackageRows<'_> = BTreeMap::new();
        for key in state
            .processes
            .keys()
            .chain(state.services.values().map(|v| &v.process))
            .chain(state.associations.keys().map(|key| &key.process))
        {
            let rows = packages
                .entry(&key.package)
                .or_default()
                .entry(key.uid)
                .or_default()
                .entry(key.version)
                .or_default();
            if !rows.iter().any(|row| *row == key) {
                rows.push(key);
            }
        }
        builder.int(packages.len() as i32);
        for (package, uids) in packages {
            builder.common(package);
            builder.int(uids.len() as i32);
            for (uid, versions) in uids {
                builder.int(uid as i32);
                builder.int(versions.len() as i32);
                for (version, rows) in versions {
                    builder.long(version);
                    let processes: Vec<_> = rows
                        .iter()
                        .filter_map(|key| {
                            state
                                .processes
                                .get(*key)
                                .and_then(|value| value.pss.as_ref())
                                .map(|value| (*key, value))
                        })
                        .collect();
                    builder.int(processes.len() as i32);
                    for (key, process) in processes {
                        builder.common(&key.name);
                        let common = state.common_processes.get(&(key.name.clone(), uid));
                        if common.map_or(false, |common| Arc::ptr_eq(process, &common.tracker)) {
                            builder.int(0);
                        } else {
                            builder.int(1);
                            builder.process(&lock(process), now);
                        }
                    }
                    let services: Vec<_> = state
                        .services
                        .iter()
                        .filter(|(key, _)| {
                            key.package == package && key.uid == uid && key.version == version
                        })
                        .collect();
                    builder.int(services.len() as i32);
                    for (key, service) in services {
                        builder.string(&key.class_name);
                        builder.common(&service.process.name);
                        builder.table((0..8).flat_map(|factor| {
                            (0..SERVICE_OPS).filter_map(move |op| {
                                service.duration_present[op][factor].then(|| {
                                    (
                                        (factor * SERVICE_OPS + op) as i32,
                                        vec![service.durations[op][factor] as i64],
                                    )
                                })
                            })
                        }));
                        for count in service.count {
                            builder.int(count as i32);
                        }
                    }
                    let associations: Vec<_> = state
                        .associations
                        .iter()
                        .filter(|(key, _)| {
                            key.process.package == package
                                && key.process.uid == uid
                                && key.process.version == version
                        })
                        .collect();
                    builder.int(associations.len() as i32);
                    for (key, association) in associations {
                        builder.common(&key.component_class);
                        builder.common(&key.process.name);
                        let association = lock(association);
                        builder.int(association.total_count);
                        builder.long(association.total_duration);
                        builder.int(association.total_active_count);
                        builder.long(association.total_active_duration);
                        builder.int(association.sources.len() as i32);
                        for (key, source) in &association.sources {
                            builder.source(key, &lock(source));
                        }
                    }
                }
            }
        }
        builder.int(state.page_types.len() as i32);
        for page in &state.page_types {
            builder.int(page.node);
            builder.string(&page.zone);
            builder.string(&page.label);
            builder.int(page.sizes.len() as i32);
            for size in &page.sizes {
                builder.int(*size);
            }
        }
        Self {
            header,
            body: builder.body,
            table: builder.table,
        }
    }
    fn write(self, parcel: &mut Parcel, owner: &ProcessStatsInternalOwner, now: i64) -> Result<()> {
        write_tokens(parcel, &self.header)?;
        write_int(parcel, self.table.sequence)?;
        write_int(
            parcel,
            self.table.arrays.last().expect("sparse array").len() as i32,
        )?;
        write_int(parcel, self.table.arrays.len() as i32)?;
        for data in &self.table.arrays {
            write_int(parcel, data.len() as i32)?;
            compact(parcel, data.iter().copied(), "SparseMappingTable")?;
        }
        let mem = {
            let mut state = lock(&owner.state);
            if state.mem_factor != STATE_NOTHING {
                let factor = state.mem_factor as usize;
                state.mem_factor_durations[factor] = state.mem_factor_durations[factor]
                    .wrapping_add((now as u64).wrapping_sub(state.start_time));
                state.start_time = now as u64;
            }
            state.mem_factor_durations
        };
        compact(parcel, mem.into_iter().map(|v| v as i64), "ProcessStats")?;
        write_tokens(parcel, &self.body)
    }
}
fn write_int(parcel: &mut Parcel, value: i32) -> Result<()> {
    proxy::write_int(&mut parcel.borrowed(), value).map_err(status_to_callback_failure)
}
fn write_tokens(parcel: &mut Parcel, values: &[Token]) -> Result<()> {
    for value in values {
        match value {
            Token::Int(value) => write_int(parcel, *value)?,
            Token::Long(value) => proxy::write_long(&mut parcel.borrowed(), *value)
                .map_err(status_to_callback_failure)?,
            Token::String(value) => proxy::write_string16(
                &mut parcel.borrowed(),
                Some(&value.to_utf16_vec()),
            )
            .map_err(status_to_callback_failure)?,
        }
    }
    Ok(())
}
fn compact(parcel: &mut Parcel, values: impl IntoIterator<Item = i64>, tag: &str) -> Result<()> {
    for value in values {
        let value = if value < 0 {
            native_framework::native_log_output::warning_nullable(
                3,
                Some(&tag.to_utf16_vec()),
                Some(
                    &format!("Time val negative: {value}")
                        .to_utf16_vec(),
                ),
            )?;
            0
        } else {
            value
        };
        if value <= i32::MAX as i64 {
            write_int(parcel, value as i32)?;
        } else {
            write_int(parcel, !((value >> 32) as i32 & i32::MAX))?;
            write_int(parcel, value as i32)?;
        }
    }
    Ok(())
}

impl ProcessPssState {
    fn commit_time(&mut self, now: i64) {
        if self.current_combined_state != STATE_NOTHING {
            let duration = now.wrapping_sub(self.start_time);
            if duration > 0 {
                let entry = self
                    .durations
                    .entry(self.current_combined_state)
                    .or_default();
                *entry = entry.wrapping_add(duration);
            }
            self.total_running_duration = self
                .total_running_duration
                .wrapping_add(now.wrapping_sub(self.total_running_start_time));
            self.total_running_start_time = now;
        }
        self.start_time = now;
        for (_, source) in self.common_sources.iter().rev() {
            lock(source).commit_state_time(now);
        }
    }
    fn in_use(&self, active_services: i32, started_services: i32) -> bool {
        self.active
            || active_services > 0
            || started_services > 0
            || self.current_combined_state != STATE_NOTHING
    }
    fn reset(&mut self, now: i64) {
        self.durations.clear();
        self.by_combined_state.clear();
        self.start_time = now;
        self.last_pss_state = STATE_NOTHING;
        self.last_pss_time = 0;
        self.excessive_cpu = 0;
        self.cached_kill_count = 0;
        self.cached_kill_pss = [0; 3];
        self.common_sources.retain(|(_, source)| {
            let mut source = lock(source);
            if source.nesting <= 0 {
                return false;
            }
            source.reset(now);
            true
        });
    }
}
impl AssociationSource {
    fn reset(&mut self, now: i64) {
        if self.nesting > 0 {
            self.count = 1;
            self.start_uptime = now;
            self.duration = 0;
            if self.active_start_uptime > 0 {
                self.active_count = 1;
                self.active_start_uptime = now;
            } else {
                self.active_count = 0;
            }
            self.active_duration = 0;
            self.active_durations = None;
        }
        if self.association.is_some() {
            if let Some(common) = self.common_source.take() {
                lock(&common).reset(now);
            }
        }
    }
}
impl AssociationStats {
    fn commit_time(&mut self, now: i64) {
        if self.total_nesting <= 0 {
            return;
        }
        for (_, source) in self.sources.iter().rev() {
            lock(source).commit_state_time(now);
        }
        if self.total_nesting > 0 {
            self.total_duration = self
                .total_duration
                .wrapping_add(now.wrapping_sub(self.total_start_uptime));
            self.total_start_uptime = now;
        }
        if self.total_active_nesting > 0 {
            self.total_active_duration = self
                .total_active_duration
                .wrapping_add(now.wrapping_sub(self.total_active_start_uptime));
            self.total_active_start_uptime = now;
        }
    }
    fn reset(&mut self, now: i64) {
        if self.total_nesting <= 0 {
            self.sources.clear();
            self.total_count = 0;
            self.total_active_count = 0;
        } else {
            self.sources.retain(|(_, source)| {
                let mut source = lock(source);
                if source.nesting <= 0 {
                    return false;
                }
                source.reset(now);
                true
            });
            self.total_count = 1;
            self.total_start_uptime = now;
            if self.total_active_nesting > 0 {
                self.total_active_count = 1;
                self.total_active_start_uptime = now;
            } else {
                self.total_active_count = 0;
            }
        }
        self.total_duration = 0;
        self.total_active_duration = 0;
    }
}
impl ServiceStats {
    fn commit_time(&mut self, now: u64) {
        for op in 0..SERVICE_OPS {
            if self.state[op] != STATE_NOTHING {
                let factor = self.state[op] as usize;
                self.durations[op][factor] =
                    self.durations[op][factor].wrapping_add(now.wrapping_sub(self.start[op]));
                self.duration_present[op][factor] = true;
                self.start[op] = now;
            }
        }
    }
    fn reset(&mut self, now: u64) {
        self.durations = [[0; 8]; SERVICE_OPS];
        self.duration_present = [[false; 8]; SERVICE_OPS];
        self.count = self.state.map(|state| u32::from(state != STATE_NOTHING));
        self.start = [now; SERVICE_OPS];
    }
}
impl ProcessStatsInternalOwner {
    fn reset_safely(&self) -> Result<()> {
        // resetCommon's externally fallible and clock/property reads retain their original
        // prefix, without holding the short storage Mutex across shared Core/file owners.
        let clock = native_system::current_time_millis();
        lock(&self.state).start_clock = clock;
        let clock_string =
            native_framework::native_date_format_process_stats_bridge::format_start_clock(clock)?;
        let retired = std::mem::replace(&mut lock(&self.state).start_clock_string, clock_string);
        drop(retired);
        let realtime = elapsed_realtime_millis();
        let uptime = uptime_millis();
        {
            let mut state = lock(&self.state);
            state.start_realtime = realtime;
            state.end_realtime = realtime;
            state.start_uptime = uptime;
            state.end_uptime = uptime;
            state.num_aggregated = 1;
            state.pss_type_counts = [(0, 0); 5];
            state.table_sequence = state.table_sequence.wrapping_add(1);
            state.mem_factor_durations = [0; 8];
            state.sys_mem_usage = [[0; SYS_MEM_USAGE_COUNT]; 8];
            state.start_time = 0;
            state.flags = 0;
        }
        let runtime = get("persist.sys.dalvik.vm.lib.2").unwrap_or_default();
        lock(&self.state).runtime = runtime;
        let page_types =
            parse_page_types(fs::read_to_string("/proc/pagetypeinfo").unwrap_or_default());
        let retired = std::mem::replace(&mut lock(&self.state).page_types, page_types);
        drop(retired);
        let now = uptime_millis() as i64;
        let mut state = lock(&self.state);
        // Original package rows are reset/pruned first. Keep every in-use original Arc;
        // never replace the entire live graph with a cloned statistics authority.
        let mut retained: BTreeMap<(String, u32), Vec<(ProcessKey, Arc<Mutex<ProcessPssState>>)>> =
            BTreeMap::new();
        state.processes.retain(|key, value| {
            let Some(process) = &value.pss else { return value.active > 0 || value.started > 0; };
            let mut process = lock(process);
            if process.in_use(value.active, value.started) {
                process.reset(now);
                retained
                    .entry((key.name.clone(), key.uid))
                    .or_default()
                    .push((
                        key.clone(),
                        Arc::clone(value.pss.as_ref().expect("same tracker")),
                    ));
                true
            } else {
                process.dead = true;
                false
            }
        });
        state.services.retain(|_, service| {
            if service.owner.is_none() && !service.restarting {
                return false;
            }
            service.reset(now as u64);
            true
        });
        state.associations.retain(|_, association| {
            let mut association = lock(association);
            if association.total_nesting <= 0 {
                return false;
            }
            association.reset(now);
            true
        });
        // Common in-use service counts include each package row referring to this process.
        let mut counts: BTreeMap<(String, u32), (i32, i32)> = BTreeMap::new();
        for (key, value) in &state.processes {
            let entry = counts.entry((key.name.clone(), key.uid)).or_default();
            entry.0 = entry.0.wrapping_add(value.active);
            entry.1 = entry.1.wrapping_add(value.started);
        }
        // UidState's existing process set may still retain the old common allocation after
        // makeStandalone replaces only the common map. Preserve that allocation's real
        // service-count projection before replacement, rather than looking it up via the
        // new common object and treating its absence as zero.
        let common_counts: BTreeMap<usize, (i32, i32)> = state
            .common_processes
            .iter()
            .map(|(key, common)| {
                (
                    Arc::as_ptr(&common.tracker) as usize,
                    counts.get(key).copied().unwrap_or_default(),
                )
            })
            .collect();
        state.common_processes.retain(|key, common| {
            let use_rows = retained.get(key);
            let (active, started) = counts.get(key).copied().unwrap_or_default();
            let mut process = lock(&common.tracker);
            if process.in_use(active, started) || use_rows.map_or(false, |rows| !rows.is_empty()) {
                if !process.active
                    && process.multi_package
                    && use_rows.map_or(false, |rows| rows.len() == 1)
                {
                    // ProcessState.makeStandalone changes the per-package object's common
                    // binding, retaining that exact allocation. It does not clear multiPackage.
                    let (package, standalone) = &use_rows.expect("one retained package")[0];
                    let standalone = Arc::clone(standalone);
                    drop(process);
                    common.package = package.clone();
                    common.tracker = standalone;
                } else {
                    process.reset(now);
                }
                true
            } else {
                process.dead = true;
                false
            }
        });
        // Original UidState stores its existing process set; inactive members alone are
        // removed. Do not rebuild it from current package trackers or invent new identities.
        let process_counts: BTreeMap<usize, (i32, i32)> = state
            .processes
            .values()
            .filter_map(|value| {
                value
                    .pss
                    .as_ref()
                    .map(|process| (Arc::as_ptr(process) as usize, (value.active, value.started)))
            })
            .collect();
        state.uid_states.retain(|_, uid| {
            uid.processes.retain(|process| {
                let (active, started) = common_counts
                    .get(&(Arc::as_ptr(process) as usize))
                    .or_else(|| process_counts.get(&(Arc::as_ptr(process) as usize)))
                    .copied()
                    .unwrap_or_default();
                lock(process).in_use(active, started)
            });
            if uid.processes.is_empty() {
                return false;
            }
            uid.durations.clear();
            uid.start_time = now;
            true
        });
        state.start_time = now as u64;
        Ok(())
    }
}

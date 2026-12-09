// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkStatsRecorder's per-instance history state. The framework-t Collection and
//! libcore FileRotator remain their original shared owners; no storage authority lives here.
// RecorderError owns the original FileRotator, Collection and Log output leases by value;
// boxing every Result solely for Clippy would allocate on the exception path.
#![allow(clippy::result_large_err)]

use native_framework::native_file_rotator::{CallbackError, Error as RotatorError, FileRotator, Input,
    InputFailure, Output, OutputFailure, Reader, Rewriter};
use native_network_stats_collection_client::{Collection, Error as CollectionError, OwnerError};
use native_network_stats_collection_client::{IdentitySet, UsageData, WeakCollection};
use native_framework::native_network_stats::value::NetworkStats;
use native_network_template_client::NetworkTemplate;
use native_context_sdk::{Error as DropBoxAddError, DropBoxManager as NativeContextDropBoxManager};
use native_log_wtf::LogPrintFailure;
use native_throwable_print_abi::BorrowedException;
use native_throwable_text_abi::Description;
use std::collections::HashMap;
use std::sync::Arc;

/// A Collection read/write failure, with the original stream or collection producer retained.
pub enum CombiningFailure {
    /// Failure while merging an existing active file into pending history.
    Read(CollectionError<InputFailure>),
    /// Failure while writing pending history back to the active file.
    Write(CollectionError<OutputFailure>),
    /// Framework-t collection mutation during one historical-file rewrite.
    Collection(OwnerError),
}
impl CombiningFailure {
    fn is_oom(&self) -> bool {
        match self {
            Self::Read(CollectionError::Owner(error))
            | Self::Write(CollectionError::Owner(error))
            | Self::Collection(error) => error.is_oom(),
            Self::Read(CollectionError::Stream(error)) => error.is_oom(),
            Self::Write(CollectionError::Stream(error)) => error.is_oom(),
        }
    }
}
impl CallbackError for CombiningFailure {
    fn is_oom(&self) -> bool { CombiningFailure::is_oom(self) }
    fn is_io(&self) -> bool {
        match self {
            Self::Read(CollectionError::Stream(error)) => error.is_io(),
            Self::Write(CollectionError::Stream(error)) => error.is_io(),
            Self::Read(CollectionError::Owner(error))
            | Self::Write(CollectionError::Owner(error))
            | Self::Collection(error) => error.is_io(),
        }
    }
    fn description(&self) -> Description {
        match self {
            Self::Read(CollectionError::Stream(error)) => error.description(),
            Self::Write(CollectionError::Stream(error)) => error.description(),
            Self::Read(CollectionError::Owner(error))
            | Self::Write(CollectionError::Owner(error))
            | Self::Collection(error) => error.description(),
        }
    }
    fn exception_readout(&self) -> Option<BorrowedException> {
        match self {
            Self::Read(CollectionError::Stream(error)) => error.exception_readout(),
            Self::Write(CollectionError::Stream(error)) => error.exception_readout(),
            Self::Read(CollectionError::Owner(error))
            | Self::Write(CollectionError::Owner(error))
            | Self::Collection(error) => error.exception_readout(),
        }
    }
}

/// Original CombiningRewriter: reset does nothing, shouldWrite is always true, and the
/// collection's read/write operate on the same pending object across rewrite attempts.
struct CombiningRewriter<'a> {
    collection: &'a Collection,
}
impl Reader<CombiningFailure> for CombiningRewriter<'_> {
    fn read(&mut self, input: &Input) -> Result<(), RotatorError<CombiningFailure>> {
        self.collection.read_with(|bytes| input.read(bytes), || input.read_byte())
            .map_err(|error| RotatorError::Callback(CombiningFailure::Read(error)))
    }
}
impl Rewriter<CombiningFailure> for CombiningRewriter<'_> {
    fn reset(&mut self) -> Result<(), CombiningFailure> { Ok(()) }
    fn should_write(&mut self) -> Result<bool, CombiningFailure> { Ok(true) }
    fn write(&mut self, output: &Output) -> Result<(), RotatorError<CombiningFailure>> {
        self.collection.write_with(|bytes| output.write(bytes),
            |byte| output.write_byte(byte), || output.flush())
            .map_err(|error| RotatorError::Callback(CombiningFailure::Write(error)))
    }
}

/// Collection.read as FileRotator.Reader. Completed histories survive a later read failure.
struct CollectionReader<'a> {
    collection: &'a Collection,
}
impl Reader<CombiningFailure> for CollectionReader<'_> {
    fn read(&mut self, input: &Input) -> Result<(), RotatorError<CombiningFailure>> {
        self.collection.read_with(|bytes| input.read(bytes), || input.read_byte())
            .map_err(|error| RotatorError::Callback(CombiningFailure::Read(error)))
    }
}

/// The original per-file UID rewrite resets its temporary collection for each file. Its
/// dirty bit is cleared after reading, so an unchanged file is not written again.
struct RemoveUidRewriter<'a> {
    collection: Collection,
    uids: &'a [i32],
}
impl Reader<CombiningFailure> for RemoveUidRewriter<'_> {
    fn read(&mut self, input: &Input) -> Result<(), RotatorError<CombiningFailure>> {
        self.collection.read_with(|bytes| input.read(bytes), || input.read_byte())
            .map_err(|error| RotatorError::Callback(CombiningFailure::Read(error)))?;
        self.collection.clear_dirty();
        self.collection.remove_uids(self.uids)
            .map_err(|error| RotatorError::Callback(CombiningFailure::Collection(error)))
    }
}
impl Rewriter<CombiningFailure> for RemoveUidRewriter<'_> {
    fn reset(&mut self) -> Result<(), CombiningFailure> {
        self.collection.reset();
        Ok(())
    }
    fn should_write(&mut self) -> Result<bool, CombiningFailure> {
        Ok(self.collection.is_dirty())
    }
    fn write(&mut self, output: &Output) -> Result<(), RotatorError<CombiningFailure>> {
        self.collection.write_with(|bytes| output.write(bytes),
            |byte| output.write_byte(byte), || output.flush())
            .map_err(|error| RotatorError::Callback(CombiningFailure::Write(error)))
    }
}

/// Original cutoff rewrite, with the same per-file reset/dirty decision as UID removal.
struct RemoveBeforeRewriter {
    collection: Collection,
    cutoff_millis: i64,
}
impl Reader<CombiningFailure> for RemoveBeforeRewriter {
    fn read(&mut self, input: &Input) -> Result<(), RotatorError<CombiningFailure>> {
        self.collection.read_with(|bytes| input.read(bytes), || input.read_byte())
            .map_err(|error| RotatorError::Callback(CombiningFailure::Read(error)))?;
        self.collection.clear_dirty();
        self.collection.remove_history_before(self.cutoff_millis)
            .map_err(|error| RotatorError::Callback(CombiningFailure::Collection(error)))
    }
}
impl Rewriter<CombiningFailure> for RemoveBeforeRewriter {
    fn reset(&mut self) -> Result<(), CombiningFailure> {
        self.collection.reset();
        Ok(())
    }
    fn should_write(&mut self) -> Result<bool, CombiningFailure> {
        Ok(self.collection.is_dirty())
    }
    fn write(&mut self, output: &Output) -> Result<(), RotatorError<CombiningFailure>> {
        self.collection.write_with(|bytes| output.write(bytes),
            |byte| output.write_byte(byte), || output.flush())
            .map_err(|error| RotatorError::Callback(CombiningFailure::Write(error)))
    }
}

/// The failure classes that the original Recorder catches from its load/persist try blocks.
fn catches_io_or_oom(error: &RotatorError<CombiningFailure>) -> bool {
    error.is_io() || error.is_oom()
}

fn catches_collection_io_or_oom(error: &OwnerError) -> bool { error.is_io() || error.is_oom() }

/// The service's one DropBoxNonMonotonicObserver instance is shared by all three recorders.
/// Its actual Context/DropBox calls remain in NetworkStatsService, not this value owner.
pub trait NonMonotonicObserver {
    /// The retained original producer error; a failed callback stops subtraction immediately.
    type Error;
    /// NetworkStats.subtract's original left/right notification, including negative time.
    fn found_non_monotonic(&self, left: &NetworkStats, left_index: i32,
        right: &NetworkStats, right_index: i32, cookie: &str) -> Result<(), Self::Error>;
    /// Recorder's last-ditch negative-entry notification after subtraction.
    fn found_non_monotonic_single(&self, stats: &NetworkStats, index: i32,
        cookie: &str) -> Result<(), Self::Error>;
}

/// A single recorder operation's original producer, retaining its original failure.
pub enum RecorderError<E> {
    /// FileRotator and its retained stream/collection callback error.
    Rotator(RotatorError<CombiningFailure>),
    /// Framework-t Collection's retained failure.
    Collection(OwnerError),
    /// The service's shared non-monotonic observer failed at its original callback point.
    Observer(E),
    /// Original Log.wtf output/runtime reporter failure; recovery must not proceed.
    Log(LogPrintFailure),
    /// Original Context-cached DropBox manager failed; deleteAll must not proceed.
    DropBox(DropBoxAddError),
    /// Original import guard, checked after the disk rewrite has completed.
    ImportAfterLoad,
}

/// One original persisted NetworkStatsRecorder. Caller serializes methods under mStatsLock.
pub struct NetworkStatsRecorder<O: NonMonotonicObserver> {
    rotator: FileRotator,
    observer: Arc<O>,
    dropbox: NativeContextDropBoxManager,
    cookie: String,
    bucket_duration: i64,
    only_tags: bool,
    wipe_on_error: bool,
    persist_threshold_bytes: i64,
    last_snapshot: Option<NetworkStats>,
    pending: Collection,
    since_boot: Collection,
    complete: Option<WeakCollection>,
}

/// The original no-argument recorder used only by NetworkStatsObservers. It has no rotator,
/// DropBox, pending collection or non-monotonic callback; its since-boot Collection is a
/// separate Framework owner object with the original one-year bucket duration.
pub struct EphemeralRecorder {
    last_snapshot: Option<NetworkStats>,
    since_boot: Collection,
}
impl EphemeralRecorder {
    /// Constructs the original no-argument recorder with its 52-week history bucket.
    #[allow(clippy::new_without_default)] // Mirrors only the original no-arg constructor.
    pub fn new() -> Self {
        // DateUtils.YEAR_IN_MILLIS is 52 weeks (364 days), not a calendar year.
        Self { last_snapshot: None, since_boot: Collection::new(52 * 7 * 24 * 60 * 60 * 1000) }
    }
    /// Retains the same live since-boot Collection used by this recorder.
    pub fn since_boot(&self) -> Collection { self.since_boot.clone() }
    /// Records the next observer sample, treating the first snapshot only as a baseline.
    pub fn record_snapshot(&mut self, snapshot: Option<NetworkStats>,
        iface_ident: &HashMap<Option<Vec<u16>>, IdentitySet>, now: i64)
        -> Result<(), OwnerError> {
        let Some(snapshot) = snapshot else { return Ok(()); };
        let Some(last) = &self.last_snapshot else {
            self.last_snapshot = Some(snapshot);
            return Ok(());
        };
        // The Java no-argument constructor leaves mObserver null. NetworkStats.subtract
        // consequently does not notify for a non-monotonic row; the row is still clamped.
        let delta = snapshot.subtract(last, |_, _, _, _| Ok::<(), std::convert::Infallible>(()))
            .unwrap_or_else(|never| match never {});
        let start = now.wrapping_sub(delta.elapsed_realtime());
        for source in delta.rows() {
            let mut entry = source.clone();
            if entry.is_negative() {
                entry.rx_bytes = entry.rx_bytes.max(0);
                entry.rx_packets = entry.rx_packets.max(0);
                entry.tx_bytes = entry.tx_bytes.max(0);
                entry.tx_packets = entry.tx_packets.max(0);
                entry.operations = entry.operations.max(0);
            }
            let Some(ident) = iface_ident.get(&entry.iface) else { continue; };
            if entry.is_empty() || entry.tag != 0 { continue; }
            self.since_boot.record_data(ident, entry.uid, entry.set, entry.tag, start, now,
                UsageData { rx_bytes: entry.rx_bytes, rx_packets: entry.rx_packets,
                    tx_bytes: entry.tx_bytes, tx_packets: entry.tx_packets,
                    operations: entry.operations })?;
        }
        self.last_snapshot = Some(snapshot);
        Ok(())
    }
}

impl<O: NonMonotonicObserver> NetworkStatsRecorder<O> {
    /// Original persisted constructor after buildRecorder has fetched DropBoxManager and
    /// constructed FileRotator in that order. Collections are separate mutable objects.
    pub fn new(rotator: FileRotator, observer: Arc<O>, dropbox: NativeContextDropBoxManager,
        cookie: String, bucket_duration: i64, only_tags: bool, wipe_on_error: bool)
        -> Self {
        let pending = Collection::new(bucket_duration);
        let since_boot = Collection::new(bucket_duration);
        Self { rotator, observer, dropbox, cookie, bucket_duration, only_tags,
            wipe_on_error, persist_threshold_bytes: 2 * 1024 * 1024, last_snapshot: None,
            pending, since_boot, complete: None }
    }

    /// NetworkStatsUtils.constrain(threshold, 1 KiB, 100 MiB), including negative input.
    pub fn set_persist_threshold(&mut self, threshold_bytes: i64) {
        self.persist_threshold_bytes = threshold_bytes.clamp(1024, 100 * 1024 * 1024);
    }

    /// Drops the bootstrap baseline, resets both mutable collections and clears only the
    /// recorder's weak complete cache. An external strong complete collection remains live.
    pub fn reset_locked(&mut self) {
        self.last_snapshot = None;
        self.pending.reset();
        self.since_boot.reset();
        self.complete = None;
    }

    /// Original getOrLoadCompleteLocked; cache only after a fully returned load.
    pub fn get_or_load_complete_locked(&mut self) -> Result<Collection, RecorderError<O::Error>> {
        if let Some(cached) = self.complete.as_ref().and_then(WeakCollection::upgrade) {
            return Ok(cached);
        }
        let collection = self.load_locked(i64::MIN, i64::MAX)?;
        self.complete = Some(collection.downgrade());
        Ok(collection)
    }

    /// A live complete cache wins even for a narrower partial request, as in the original.
    pub fn get_or_load_partial_locked(&self, start: i64, end: i64)
        -> Result<Collection, RecorderError<O::Error>> {
        if let Some(cached) = self.complete.as_ref().and_then(WeakCollection::upgrade) {
            return Ok(cached);
        }
        self.load_locked(start, end)
    }

    fn load_locked(&self, start: i64, end: i64)
        -> Result<Collection, RecorderError<O::Error>> {
        // Original new Collection is BEFORE the IOException/OOME catch, not a wipe trigger.
        let result = Collection::new(self.bucket_duration);
        let mut reader = CollectionReader { collection: &result };
        if let Err(error) = self.rotator.read_matching(&mut reader, start, end) {
            if catches_io_or_oom(&error) {
                self.log_load_failure(error)?;
                self.recover_and_delete_data()?;
                return Ok(result);
            }
            return Err(RecorderError::Rotator(error));
        }
        if let Err(error) = result.record_collection(&self.pending) {
            if catches_collection_io_or_oom(&error) {
                self.log_collection_load_failure(error)?;
                self.recover_and_delete_data()?;
                return Ok(result);
            }
            return Err(RecorderError::Collection(error));
        }
        Ok(result)
    }

    fn log_load_failure(&self, error: RotatorError<CombiningFailure>)
        -> Result<(), RecorderError<O::Error>> {
        unsafe { native_log_wtf::wtf_exception(native_log_wtf::MAIN,
            "NetworkStatsRecorder", "problem completely reading network stats",
            error.into_cause()) }.map(|_| ()).map_err(RecorderError::Log)
    }

    fn log_collection_load_failure(&self, error: OwnerError)
        -> Result<(), RecorderError<O::Error>> {
        unsafe { native_log_wtf::wtf_exception(native_log_wtf::MAIN,
            "NetworkStatsRecorder", "problem completely reading network stats",
            error.into_cause()) }.map(|_| ()).map_err(RecorderError::Log)
    }

    /// Original recovery: discard an IOException's partial ZIP, add the complete
    /// bytes (or empty reset buffer) to the same Context DropBox, then optionally
    /// wipe. A non-IO dump failure or any DropBox failure prevents deletion.
    fn recover_and_delete_data(&self) -> Result<(), RecorderError<O::Error>> {
        let mut bytes = Vec::new();
        match self.rotator.dump_all::<CombiningFailure, _>(&mut bytes) {
            Ok(()) => (),
            Err(error) if error.is_io() => bytes.clear(),
            Err(error) => return Err(RecorderError::Rotator(error)),
        }
        // The SDK facade has a private constructor and carries this exact Context
        // getter's live manager. Its allocating Framework owner decodes the lease.
        let result = unsafe { native_framework::native_context_impl::NativeContextDropBoxManager::add_data_from_context_reference(
            self.dropbox.as_reference(), "netstats_dump", &bytes, 0) };
        result.map_err(|error| RecorderError::DropBox(match error {
            native_framework::native_context_impl::DropBoxAddError::Service(status) => DropBoxAddError::Framework(status),
            // addData cannot produce addText's Encoding variant. Context and
            // logging failures use the same original Context SDK completion.
            error => DropBoxAddError::Original(native_handler_runtime::CallbackFailure::new(error)),
        }))?;
        if self.wipe_on_error {
            self.rotator.delete_all::<CombiningFailure>().map_err(RecorderError::Rotator)?;
        }
        Ok(())
    }

    /// First non-null snapshot is only a baseline. Later rows update pending, since-boot,
    /// then a live complete cache, with no rollback of an earlier row on a later failure.
    pub fn record_snapshot_locked(&mut self, snapshot: Option<NetworkStats>,
        iface_ident: &HashMap<Option<Vec<u16>>, IdentitySet>, current_time_millis: i64)
        -> Result<(), RecorderError<O::Error>> {
        let Some(snapshot) = snapshot else { return Ok(()); };
        let Some(last) = &self.last_snapshot else {
            self.last_snapshot = Some(snapshot);
            return Ok(());
        };
        let complete = self.complete.as_ref().and_then(WeakCollection::upgrade);
        let delta = snapshot.subtract(last, |left, left_index, right, right_index|
            self.observer.found_non_monotonic(left, left_index, right, right_index,
                &self.cookie)).map_err(RecorderError::Observer)?;
        let end = current_time_millis;
        let start = end.wrapping_sub(delta.elapsed_realtime());
        for (index, source) in delta.rows().iter().enumerate() {
            let mut entry = source.clone();
            if entry.is_negative() {
                self.observer.found_non_monotonic_single(&delta, index as i32, &self.cookie)
                    .map_err(RecorderError::Observer)?;
                entry.rx_bytes = entry.rx_bytes.max(0);
                entry.rx_packets = entry.rx_packets.max(0);
                entry.tx_bytes = entry.tx_bytes.max(0);
                entry.tx_packets = entry.tx_packets.max(0);
                entry.operations = entry.operations.max(0);
            }
            let Some(ident) = iface_ident.get(&entry.iface) else { continue; };
            if entry.is_empty() { continue; }
            if (entry.tag == 0) != self.only_tags {
                let usage = UsageData { rx_bytes: entry.rx_bytes, rx_packets: entry.rx_packets,
                    tx_bytes: entry.tx_bytes, tx_packets: entry.tx_packets,
                    operations: entry.operations };
                self.pending.record_data(ident, entry.uid, entry.set, entry.tag, start, end,
                    usage).map_err(RecorderError::Collection)?;
                self.since_boot.record_data(ident, entry.uid, entry.set, entry.tag, start, end,
                    usage).map_err(RecorderError::Collection)?;
                if let Some(collection) = &complete {
                    collection.record_data(ident, entry.uid, entry.set, entry.tag, start, end,
                        usage).map_err(RecorderError::Collection)?;
                }
            }
        }
        self.last_snapshot = Some(snapshot);
        Ok(())
    }

    /// Original threshold branch: low pending bytes still rotate outside a persistence catch.
    pub fn maybe_persist_locked(&mut self, now: i64)
        -> Result<(), RecorderError<O::Error>> {
        if self.pending.get_total_bytes() >= self.persist_threshold_bytes {
            self.force_persist_locked(now)
        } else {
            self.rotator.maybe_rotate::<CombiningFailure>(now)
                .map_err(RecorderError::Rotator)
        }
    }

    /// Dirty pending is rewritten, rotated, then reset. IOException/OOME use the same real
    /// recovery branch as load; an unchecked error escapes with pending and disk state intact.
    pub fn force_persist_locked(&mut self, now: i64)
        -> Result<(), RecorderError<O::Error>> {
        if !self.pending.is_dirty() { return Ok(()); }
        let mut rewriter = CombiningRewriter { collection: &self.pending };
        let result = self.rotator.rewrite_active(&mut rewriter, now)
            .and_then(|()| self.rotator.maybe_rotate::<CombiningFailure>(now));
        match result {
            Ok(()) => { self.pending.reset(); Ok(()) }
            Err(error) if catches_io_or_oom(&error) => {
                unsafe { native_log_wtf::wtf_exception(native_log_wtf::MAIN,
                    "NetworkStatsRecorder", "problem persisting pending stats",
                    error.into_cause()) }.map_err(RecorderError::Log)?;
                self.recover_and_delete_data()
            }
            Err(error) => Err(RecorderError::Rotator(error)),
        }
    }

    /// Rewrite persisted UID histories first, then apply removals to each retained live
    /// collection and the baseline snapshot. A prior file's rewrite is never rolled back.
    pub fn remove_uids_locked(&mut self, uids: &[i32])
        -> Result<(), RecorderError<O::Error>> {
        let mut rewriter = RemoveUidRewriter {
            collection: Collection::new(self.bucket_duration), uids,
        };
        if let Err(error) = self.rotator.rewrite_all(&mut rewriter) {
            if catches_io_or_oom(&error) {
                unsafe { native_log_wtf::wtf_exception(native_log_wtf::MAIN,
                    "NetworkStatsRecorder", &format!("problem removing UIDs {uids:?}"),
                    error.into_cause()) }.map_err(RecorderError::Log)?;
                self.recover_and_delete_data()?;
            } else {
                return Err(RecorderError::Rotator(error));
            }
        }
        self.pending.remove_uids(uids).map_err(RecorderError::Collection)?;
        self.since_boot.remove_uids(uids).map_err(RecorderError::Collection)?;
        if let Some(snapshot) = &mut self.last_snapshot { snapshot.remove_uids(uids); }
        if let Some(complete) = self.complete.as_ref().and_then(WeakCollection::upgrade) {
            complete.remove_uids(uids).map_err(RecorderError::Collection)?;
        }
        Ok(())
    }

    /// Remove old persisted history before touching the in-memory collections. Original
    /// IOException/OOME recovery stays explicit until shared ZIP dumping is connected.
    pub fn remove_data_before(&mut self, cutoff_millis: i64)
        -> Result<(), RecorderError<O::Error>> {
        let mut rewriter = RemoveBeforeRewriter {
            collection: Collection::new(self.bucket_duration), cutoff_millis,
        };
        if let Err(error) = self.rotator.rewrite_all(&mut rewriter) {
            if catches_io_or_oom(&error) {
                unsafe { native_log_wtf::wtf_exception(native_log_wtf::MAIN,
                    "NetworkStatsRecorder", "problem importing netstats",
                    error.into_cause()) }.map_err(RecorderError::Log)?;
                self.recover_and_delete_data()?;
            } else {
                return Err(RecorderError::Rotator(error));
            }
        }
        self.pending.remove_history_before(cutoff_millis)
            .map_err(RecorderError::Collection)?;
        self.since_boot.remove_history_before(cutoff_millis)
            .map_err(RecorderError::Collection)?;
        if let Some(complete) = self.complete.as_ref().and_then(WeakCollection::upgrade) {
            complete.remove_history_before(cutoff_millis)
                .map_err(RecorderError::Collection)?;
        }
        Ok(())
    }

    /// Original import rewrites the timestamp-named file before testing whether the weak
    /// complete-cache field had ever been set, even when its referent has expired.
    pub fn import_collection_locked(&self, collection: &Collection)
        -> Result<(), RecorderError<O::Error>> {
        let mut rewriter = CombiningRewriter { collection };
        self.rotator.rewrite_single(&mut rewriter,
            collection.get_start_millis(), collection.get_end_millis())
            .map_err(RecorderError::Rotator)?;
        if self.complete.is_some() { return Err(RecorderError::ImportAfterLoad); }
        Ok(())
    }

    /// Original mSinceBoot reference; Clone retains the same mutable Collection object.
    pub fn since_boot(&self) -> Collection { self.since_boot.clone() }

    /// Original getTotalSinceBootLocked: query only this recorder's live since-boot history,
    /// with the framework collection's template/DEVICE/getTotal aggregation semantics.
    pub fn get_total_since_boot_locked(&self, template: &NetworkTemplate)
        -> Result<UsageData, RecorderError<O::Error>> {
        self.since_boot.summary_total(template).map_err(RecorderError::Collection)
    }
    /// Original bucket duration value.
    pub fn bucket_duration(&self) -> i64 { self.bucket_duration }
    /// Original recorder cookie/prefix.
    pub fn cookie(&self) -> &str { &self.cookie }
}

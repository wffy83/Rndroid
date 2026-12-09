// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Constructor disk ordering and AtomicFile ownership for SyncStorageEngine.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::sync_storage::{accounts::{AccountRestoreSources, RestoreError}, owner::SyncStorageOwner};
use native_framework::native_atomic_file::{atomic_file_exists, fail_atomic_write, finish_atomic_write,
    open_atomic_read, start_atomic_write, ScopedInput};
use native_file_path_client::{FilePath, OperationError};
use native_framework::native_proto_input::{Input, StreamSource};
use native_framework::native_proto_output::FileOutput;
use native_framework::SystemConfigFileCommitEventLogger;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::{native_throwable_sdk as throwable, native_xml as xml};
use std::{error::Error, io::{self, Read}, path::{Path, PathBuf}, sync::{Arc, Mutex}};

/// Retains the producing owner's failure through SyncManager and BackgroundThread.
pub type StorageError = Box<dyn Error + Send + Sync>;
type Result<T> = std::result::Result<T, StorageError>;

#[derive(Debug)]
struct UninitializedAtomicFiles;
impl std::fmt::Display for UninitializedAtomicFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SyncStorageEngine AtomicFile is null after partial construction")
    }
}
impl Error for UninitializedAtomicFiles {}

struct NamedFile { path: PathBuf, logger: Mutex<SystemConfigFileCommitEventLogger> }
impl NamedFile {
    fn new(path: PathBuf, tag: &str) -> Self {
        Self { path, logger: Mutex::new(SystemConfigFileCommitEventLogger::new(tag.into())) }
    }
    fn start(&self) -> io::Result<native_framework::native_atomic_file::ScopedOutput> {
        self.logger.lock().unwrap_or_else(std::sync::PoisonError::into_inner).on_start_write();
        start_atomic_write(&self.path).map(|(stream, _)| stream)
    }
    fn finish(&self, stream: &native_framework::native_atomic_file::ScopedOutput) -> io::Result<()> {
        finish_atomic_write(&self.path, stream)?;
        self.logger.lock().unwrap_or_else(std::sync::PoisonError::into_inner).on_finish_write();
        Ok(())
    }
}
pub(super) struct StorageFiles {
    directory: PathBuf,
    accounts: NamedFile,
    status: NamedFile,
    statistics: NamedFile,
}
impl StorageFiles {
    fn new(directory: PathBuf) -> Self {
        Self { accounts: NamedFile::new(directory.join("accounts.xml"), "sync-accounts"),
            status: NamedFile::new(directory.join("status"), "sync-status"),
            statistics: NamedFile::new(directory.join("stats"), "sync-stats"), directory }
    }
}

fn file(path: &Path) -> Result<FilePath> {
    let value = path.to_str().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput,
        "SyncStorageEngine data directory is not a String path"))?;
    Ok(FilePath::new(Some(&value.to_utf16_vec()))?)
}
fn io_caught(error: &(dyn Error + 'static)) -> bool {
    error.downcast_ref::<io::Error>().map_or(false, native_framework::native_atomic_file::is_io_error)
}
// This boundary receives errors from the actual AtomicFile, XML and stream
// producers. An unclassified std::io carrier is not an Android IOException.
fn file_read_is_io(error: &io::Error) -> bool {
    native_framework::native_atomic_file::exception_readout(error).map_or(false, |readout|
        !readout.context.is_null() && !readout.operations.java_error
        && !readout.operations.runtime_exception
        && native_framework::native_atomic_file::is_io_error(error))
}
fn io_failure(error: io::Error) -> StorageError {
    if let Some(original) = error.get_ref().and_then(|source| source.downcast_ref::<CallbackFailure>()) {
        return Box::new(original.clone());
    }
    #[cfg(target_os = "android")]
    let error = match xml::into_uncaught(error) {
        Ok(original) => return Box::new(unsafe { CallbackFailure::from_uncaught(original) }),
        Err(error) => match native_framework::native_atomic_file::into_uncaught(error) {
            Ok(original) => return Box::new(unsafe { CallbackFailure::from_uncaught(original) }),
            Err(error) => error,
        },
    };
    Box::new(error)
}
fn restore_failure(error: RestoreError) -> StorageError {
    match error {
        RestoreError::Xml(error) => io_failure(error),
        RestoreError::Account(error) => Box::new(error.into_callback_failure()),
        RestoreError::Owner(error) => error,
    }
}
fn proto_failure(error: native_framework::native_proto_input::Error) -> StorageError {
    #[cfg(target_os = "android")]
    let error = match error.into_callback_failure() {
        Ok(original) => return Box::new(original),
        Err(error) => error,
    };
    Box::new(error)
}
fn original_read_log(error: StorageError, priority: i32, message: &str) -> Result<()> {
    let Some(original) = error.downcast_ref::<CallbackFailure>() else { return Err(error); };
    let Some(readout) = throwable::borrowed_readout(original) else { return Err(error); };
    if readout.context.is_null() { return Err(error); }
    unsafe { native_framework::native_log_output::write_exception_utf16(
        native_framework::native_log_output::SYSTEM, priority,
        &"SyncManager".to_utf16_vec(), &message.to_utf16_vec(), readout) }
        .map(|_| ()).map_err(|error| Box::new(
            native_framework::native_log_output::LogPrintFailure::into_callback_failure(error)) as StorageError)
}
fn exception_caught(error: &StorageError) -> bool {
    error.downcast_ref::<CallbackFailure>().map_or(false, throwable::is_exception)
}
fn close_after_read(stream: &ScopedInput, result: Result<()>) -> Result<()> {
    let close = stream.close().map_err(|error| io_failure(error.into_io()));
    match (result, close) {
        (Err(primary), Err(close)) => {
            // Real Android Throwable primaries own their original suppressed list.
            // Opaque Native guards remain opaque; do not invent a Throwable or
            // replace their identity with a Display-only double-error wrapper.
            if let (Some(primary), Some(close)) = (primary.downcast_ref::<CallbackFailure>(),
                close.downcast_ref::<CallbackFailure>()) {
                let readout = throwable::borrowed_readout(primary)
                    .filter(|readout| !readout.context.is_null());
                let close_is_original = throwable::borrowed_readout(close)
                    .map_or(false, |readout| !readout.context.is_null());
                if let (Some(readout), true) = (readout, close_is_original) {
                    if let Some(cause) = throwable::retained_cause(close) {
                        unsafe { throwable::add_suppressed(readout, cause) }
                            .map_err(|error| Box::new(error) as StorageError)?;
                    }
                }
            }
            Err(primary)
        },
        (Err(error), _) | (_, Err(error)) => Err(error),
        _ => Ok(()),
    }
}

struct AccountReadFailure { checked: Option<xml::FileException>, original: StorageError }
fn account_xml_failure(error: io::Error) -> AccountReadFailure {
    let checked = xml::file_exception(&error).or_else(||
        file_read_is_io(&error).then_some(xml::FileException::Io));
    AccountReadFailure { checked, original: io_failure(error) }
}

struct ProtoFile<'a>(&'a mut ScopedInput);
impl Read for ProtoFile<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> { self.0.read(bytes) }
}
impl StreamSource for ProtoFile<'_> {
    fn skip(&mut self, count: i64) -> io::Result<i64> { self.0.skip(count) }
}

impl SyncStorageOwner {
    /// Run on the already-published original singleton, before listener or adapter/thread
    /// construction. A thrown failure leaves that same partially restored instance installed.
    /// The caller constructs MyHandler on BackgroundThread and obtains the real resource
    /// default before entering this method, matching the constructor's field order.
    pub(in crate::sync_storage) fn restore_files_locked(&self, data_directory: &Path,
        sources: &dyn AccountRestoreSources) -> Result<()> {
        let directory = data_directory.join("system").join("sync");
        let _ = file(&directory)?.mkdirs()?;
        let pending = file(&directory.join("pending.bin"))?;
        if pending.exists().map_err(OperationError::from)? {
            let _ = pending.delete().map_err(OperationError::from)?;
        }
        self.state().files = Some(Arc::new(StorageFiles::new(directory)));

        let path = self.files()?.accounts.path.clone();
        self.read_accounts_file_locked(&path, sources)?;
        self.read_status_locked()?;
        self.read_statistics_locked()
    }

    fn read_accounts_file_locked(&self, path: &Path, sources: &dyn AccountRestoreSources) -> Result<()> {
        let mut highest = -1i32;
        let mut stream = None;
        let attempt = (|| -> std::result::Result<bool, AccountReadFailure> {
            stream = Some(open_atomic_read(path).map_err(account_xml_failure)?);
            let mut reader = xml::ResolvedReader::resolve_pull_parser(&stream.as_ref().unwrap().0)
                .map_err(account_xml_failure)?;
            self.read_account_info_locked(&mut reader, sources, &mut highest).map_err(|error| match error {
                RestoreError::Xml(error) => account_xml_failure(error),
                error => AccountReadFailure { checked: None, original: restore_failure(error) },
            })
        })();
        // Both original catches precede finally, including a failure of Slog.
        let result = match attempt {
            Err(error) if error.checked.is_some() => {
                if error.checked == Some(xml::FileException::Io) && stream.is_none() {
                    native_framework::native_log_output::info_record(
                        native_framework::native_log_output::SYSTEM, "SyncManager", "No initial accounts");
                    Ok(false)
                } else { original_read_log(error.original, 5, "Error reading accounts").map(|()| false) }
            },
            Err(error) => Err(error.original),
            Ok(migrate) => Ok(migrate),
        };
        {
            let mut state = self.state();
            state.next_authority_id = state.next_authority_id.max(highest.wrapping_add(1));
        }
        if let Some(stream) = stream {
            if let Err(error) = stream.close() {
                let error = error.into_io();
                if !file_read_is_io(&error) { return Err(io_failure(error)); }
            }
        }
        // No-start-tag and either checked catch return after finally, without
        // migration. A successful parse migrates only AFTER the stream closes.
        if result? { self.migrate_renamed_authorities().map_err(restore_failure)?; }
        Ok(())
    }

    fn files(&self) -> Result<Arc<StorageFiles>> {
        self.state().files.clone().ok_or_else(|| Box::new(UninitializedAtomicFiles) as StorageError)
    }

    fn read_status_locked(&self) -> Result<()> {
        let path = self.files()?.status.path.clone();
        let legacy = self.files()?.directory.join("status.bin");
        if file(&legacy)?.exists().map_err(OperationError::from)? && !atomic_file_exists(&path)? {
            match read_fully(&legacy) {
                Ok(bytes) => self.read_legacy_status_locked(&bytes)?,
                Err(error) if io_caught(error.as_ref()) => log::info!(target: "SyncManager", "No initial status"),
                Err(error) => return Err(error),
            }
            self.write_status_locked()?;
        }
        if file(&legacy)?.exists().map_err(OperationError::from)? && atomic_file_exists(&path)? {
            let _ = file(&legacy)?.delete().map_err(OperationError::from)?;
        }
        if !atomic_file_exists(&path)? { return Ok(()); }
        let result = (|| -> Result<()> {
            let mut stream = open_atomic_read(&path).map_err(io_failure)?;
            let result = (|| {
                let mut source = ProtoFile(&mut stream);
                let mut input = Input::from_stream(&mut source).map_err(proto_failure)?;
                self.read_status_info_locked(&mut input).map_err(proto_failure)
            })();
            close_after_read(&stream, result)
        })();
        match result {
            Err(error) if exception_caught(&error) =>
                original_read_log(error, 6, "Unable to read status info file."),
            result => result,
        }
    }

    fn read_statistics_locked(&self) -> Result<()> {
        let path = self.files()?.statistics.path.clone();
        let legacy = self.files()?.directory.join("stats.bin");
        if file(&legacy)?.exists().map_err(OperationError::from)? && !atomic_file_exists(&path)? {
            match read_fully(&legacy) {
                Ok(bytes) => self.read_legacy_statistics_locked(&bytes).map_err(|status|
                    io::Error::new(io::ErrorKind::Other, format!("Parcel.unmarshall: {status}")))?,
                Err(error) if io_caught(error.as_ref()) => log::info!(target: "SyncManager", "No initial statistics"),
                Err(error) => return Err(error),
            }
            self.write_statistics_locked()?;
        }
        if file(&legacy)?.exists().map_err(OperationError::from)? && atomic_file_exists(&path)? {
            let _ = file(&legacy)?.delete().map_err(OperationError::from)?;
        }
        if !atomic_file_exists(&path)? { return Ok(()); }
        let result = (|| -> Result<()> {
            let mut stream = open_atomic_read(&path).map_err(io_failure)?;
            let result = (|| {
                let mut source = ProtoFile(&mut stream);
                let mut input = Input::from_stream(&mut source).map_err(proto_failure)?;
                self.read_day_stats_locked(&mut input).map_err(proto_failure)
            })();
            close_after_read(&stream, result)
        })();
        match result {
            Err(error) if exception_caught(&error) =>
                original_read_log(error, 6, "Unable to read day stats file."),
            result => result,
        }
    }

    pub(in crate::sync_storage) fn write_account_info_locked(&self) -> Result<()> {
        let files = self.files()?;
        let file = &files.accounts;
        let mut stream = match file.start() {
            Ok(stream) => stream,
            Err(error) if native_framework::native_atomic_file::is_io_error(&error) => {
                log::warn!(target: "SyncManager", "Error writing accounts: {error}"); return Ok(());
            }
            Err(error) => return Err(error.into()),
        };
        let result = (|| -> Result<()> {
            let mut out = native_framework::native_xml::serializer::ResolvedSerializer::new(&mut stream)?;
            out.start_document()?;
            out.start_tag("accounts")?;
            out.attribute_int("version", 3)?;
            let next_id = self.state().next_authority_id;
            out.attribute_int("nextAuthorityId", next_id)?;
            let offset = self.state().sync_random_offset;
            out.attribute_int("offsetInSeconds", offset)?;
            let masters = self.state().master_sync_automatically.clone();
            for (user, enabled) in masters {
                out.start_tag("listenForTickles")?;
                out.attribute_int("user", user)?;
                out.attribute_boolean("enabled", enabled)?;
                out.end_tag("listenForTickles")?;
            }
            let mut index = 0;
            loop {
                let authority = self.state().authorities.values().nth(index).cloned();
                let Some(authority) = authority else { break; };
                index += 1;
                out.start_tag("authority")?;
                out.attribute_int("id", authority.ident)?;
                out.attribute_int("user", authority.target.user_id)?;
                out.attribute_boolean("enabled", authority.enabled)?;
                out.attribute("account", &authority.target.account.name)?;
                out.attribute("type", &authority.target.account.account_type)?;
                let provider = authority.target.provider.as_ref().map(|value|
                    value.to_utf16_vec());
                out.attribute_optional_utf16("authority", provider.as_deref())?;
                out.attribute_int("syncable", authority.syncable)?;
                out.end_tag("authority")?;
            }
            out.end_tag("accounts")?;
            out.end_document()?;
            drop(out);
            file.finish(&stream)?;
            Ok(())
        })();
        match result {
            Err(error) if native_framework::native_xml::serializer::is_io_error(error.as_ref()) => {
                log::warn!(target: "SyncManager", "Error writing accounts: {error}");
                fail_atomic_write(&file.path, &stream)?;
                Ok(())
            }
            result => result,
        }
    }

    // MyHandler's removeMessages(1/2) must run before these writer calls. Scheduling
    // itself belongs to the one BackgroundThread Handler owned by the constructor.
    pub(in crate::sync_storage) fn write_status_locked(&self) -> Result<()> {
        let handler = self.state().handler.clone();
        if let Some(handler) = handler { handler.remove_messages(1); }
        self.write_proto(false)
    }
    pub(in crate::sync_storage) fn write_statistics_locked(&self) -> Result<()> {
        let handler = self.state().handler.clone();
        if let Some(handler) = handler { handler.remove_messages(2); }
        self.write_proto(true)
    }
    fn write_proto(&self, statistics: bool) -> Result<()> {
        let files = self.files()?;
        let file = if statistics { &files.statistics } else { &files.status };
        let stream = match file.start() {
            Ok(stream) => stream,
            Err(error) if native_framework::native_atomic_file::is_io_error(&error) => {
                log::error!(target: "SyncManager", "Unable to write sync state to proto: {error}");
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        };
        let result = (|| -> Result<()> {
            let mut output = FileOutput::from_stream(&stream.0)?;
            if statistics { self.write_day_stats_locked(output.output())?; }
            else { self.write_status_info_locked(output.output())?; }
            output.flush()?;
            file.finish(&stream)?;
            Ok(())
        })();
        if let Err(error) = result {
            // Original finally executes even when ProtoOutputStream.flush throws its
            // RuntimeException. Only the original IOException catch turns it into return.
            fail_atomic_write(&file.path, &stream)?;
            if io_caught(error.as_ref()) {
                log::error!(target: "SyncManager", "Unable to write sync state to proto: {error}");
                return Ok(());
            }
            return Err(error);
        }
        Ok(())
    }
}

fn read_fully(path: &Path) -> Result<Vec<u8>> {
    let stream = open_atomic_read(path)?;
    let result = (|| -> Result<Vec<u8>> {
        let mut position = 0;
        let mut bytes = vec![0; stream.0.available().map_err(|e| e.into_io())? as usize];
        loop {
            let count = stream.0.read(&mut bytes[position..]).map_err(|e| e.into_io())?;
            if count <= 0 { return Ok(bytes); }
            position += count as usize;
            let available = stream.0.available().map_err(|e| e.into_io())? as usize;
            if available > bytes.len() - position { bytes.resize(position + available, 0); }
        }
    })();
    // AtomicFile.readFully uses finally, not try-with-resources: a close failure wins.
    stream.close().map_err(|e| e.into_io())?;
    result
}

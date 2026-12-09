// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/AtomicFile.java
//   Copyright (C) 2009 The Android Open Source Project

//! frameworks/base/core/java/android/util/AtomicFile.java, all declared members.

#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_atomic_file;
#[cfg(not(native_framework_libcore))]
extern crate native_file_utils;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(target_os = "android")]
mod sdk;
#[cfg(target_os = "android")]
mod transport;

#[cfg(target_os = "android")]
use native_core_oj::native_file_input_stream as file_stream;
#[cfg(target_os = "android")]
pub use native_core_oj::{native_file_input_stream::ScopedInput, native_file_output_stream::ScopedOutput};
#[cfg(target_os = "android")]
use native_core_oj::native_file_output_stream::FileOutputStream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
use file_stream::FileInputStream;
#[cfg(not(target_os = "android"))]
pub use file_stream::ScopedInput;
#[cfg(not(target_os = "android"))]
pub use native_file_output_stream_client::ScopedOutput;
#[cfg(not(target_os = "android"))]
use native_file_output_stream_client::FileOutputStream;
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_file_output_stream::Error as OutputError;
#[cfg(not(native_framework_libcore))]
use native_file_output_stream_client::Error as OutputError;
use native_file_path_client::FilePath as ApiFilePath;
mod path;
use path::{FilePath, OperationError, PathError, QueryError};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use crate::native_system_config_file_commit_logger::SystemConfigFileCommitEventLogger;
use native_throwable_print_abi::{caused, BorrowedException, Cause, LocalExceptionReadout};
use native_throwable_text_abi::Description;
use std::{ffi::c_void, sync::Arc};

/// Original AtomicFile instance fields. Construction performs no filesystem I/O,
/// recovery or open; the commit logger's start time remains zero until startWrite.
/// - base / original member / same canonical File / AtomicFile drop.
/// - new / original member / independent File for .new / AtomicFile drop.
/// - legacy_backup / original member / independent File for .bak / AtomicFile drop.
/// - commit_logger / shared member / same logger and start time as external aliases / last holder.
pub struct AtomicFile {
    base: Arc<FilePath>,
    new: Arc<FilePath>,
    legacy_backup: Arc<FilePath>,
    commit_logger: Option<SystemConfigFileCommitEventLogger>,
}
impl AtomicFile {
    /// AtomicFile(File, String), including logger construction before the delegated ctor.
    pub fn with_commit_tag(base: ApiFilePath, tag: String) -> io::Result<Self> {
        Self::with_logger(base, Some(SystemConfigFileCommitEventLogger::new(tag)))
    }
    /// AtomicFile(File, SystemConfigFileCommitEventLogger). Preserve the original UTF-16
    /// paths; '.new' and '.bak' are appended to getPath(), not File(parent, child).
    pub fn with_logger(base: ApiFilePath, commit_logger: Option<SystemConfigFileCommitEventLogger>)
        -> io::Result<Self> {
        Self::from_base(path::from_api(base), commit_logger).map_err(path_error)
    }
    fn from_base(base: Arc<FilePath>, commit_logger: Option<SystemConfigFileCommitEventLogger>)
        -> Result<Self, PathError> {
        fn suffix(base: &FilePath, suffix: &str) -> Result<Arc<FilePath>, PathError> {
            let mut path = Vec::new();
            path.try_reserve_exact(base.as_utf16().len().saturating_add(suffix.len()))
                .map_err(path::allocation)?;
            path.extend_from_slice(base.as_utf16());
            path.extend(suffix.encode_utf16());
            FilePath::new(Some(&path)).map(Arc::new)
        }
        let new = suffix(&base, ".new")?;
        let legacy_backup = suffix(&base, ".bak")?;
        Ok(Self { base, new, legacy_backup, commit_logger })
    }
    /// Native pathname ingress; File and sibling values remain typed Core owners.
    pub fn from_native_path(base: &Path) -> io::Result<Self> {
        Self::from_base(file_path(base)?, None).map_err(path_error)
    }
    /// Original getBaseFile; no existence or permission check is added.
    pub fn base_file(&self) -> &Arc<FilePath> { &self.base }

    /// Original AtomicFile(File), without logger construction or filesystem work.
    pub fn new(base: ApiFilePath) -> io::Result<Self> { Self::with_logger(base, None) }

    /// Original exists: short-circuit over these same constructor-selected File objects.
    /// The new-file suffix is deliberately not considered an existing committed file.
    pub fn exists(&self) -> io::Result<bool> {
        Ok(self.base.exists().map_err(query_error)? || self.legacy_backup.exists().map_err(query_error)?)
    }

    /// Original delete, using these same three constructor-issued File objects. A false
    /// return is ignored, while a thrown failure prevents the subsequent delete calls.
    pub fn delete(&self) -> io::Result<()> {
        for path in [&self.base, &self.new, &self.legacy_backup] {
            let _ = path.delete().map_err(query_error)?;
        }
        Ok(())
    }

    /// Original openRead, over the same constructor-selected File identities.
    pub fn open_read(&self) -> io::Result<ScopedInput> {
        self.restore_legacy_backup()?;
        if self.new.exists().map_err(query_error)?
            && self.base.exists().map_err(query_error)?
            && !self.new.delete().map_err(query_error)? {
            log_path("Failed to delete outdated new file ", &self.new);
        }
        FileInputStream::open(self.base.as_utf16()).map(ScopedInput).map_err(|e| e.into_io())
    }

    /// Original startWrite(startTime). The logger precedes recovery and is not reset on failure.
    pub fn start_write(&mut self, start_time: i64) -> io::Result<ScopedOutput> {
        self.start_write_stream(start_time).map(ScopedOutput)
    }

    /// Original startWrite for a caller retaining the original stream close duty.
    pub fn start_write_stream(&mut self, start_time: i64) -> io::Result<FileOutputStream> {
        if let Some(logger) = &mut self.commit_logger {
            if start_time != 0 { logger.set_start_time(start_time); }
            logger.on_start_write();
        }
        self.restore_legacy_backup()?;
        match FileOutputStream::open(self.new.as_utf16(), false) {
            Ok(file) => Ok(file),
            Err(error) if error.is_file_not_found() => {
                let parent = self.new.parent_file().map_err(path_error)?
                    .ok_or_else(|| io::Error::new(io::ErrorKind::Other, native_throwable_sdk::null_pointer_failure()))?;
                if !parent.mkdirs().map_err(operation_error)? {
                    return Err(io::Error::new(io::ErrorKind::Other, CreateError::new(
                        "Failed to create directory for ", self.new.as_utf16(), None)));
                }
                let _ = crate::native_file_utils::set_permissions(parent.as_utf16(), 0o771, -1, -1)
                    .map_err(|error| match error.into_uncaught() {
                        Ok(original) => io::Error::new(io::ErrorKind::Other, unsafe {
                            native_handler_runtime::CallbackFailure::from_uncaught(original)
                        }),
                        Err(original) => io::Error::new(io::ErrorKind::Other, original),
                    })?;
                match FileOutputStream::open(self.new.as_utf16(), false) {
                    Ok(file) => Ok(file),
                    Err(error) if error.is_file_not_found() => Err(io::Error::new(
                        io::ErrorKind::Other, CreateError::new(
                            "Failed to create new file ", self.new.as_utf16(), Some(error)))),
                    Err(error) => Err(error.into_io()),
                }
            },
            Err(error) => Err(error.into_io()),
        }
    }

    /// Original finishWrite: null is a no-op; logger follows the attempted rename.
    pub fn finish_write(&self, file: Option<&ScopedOutput>) -> io::Result<()> {
        self.finish_write_stream(file.map(|file| &file.0))
    }

    /// Original finishWrite on the retained FileOutputStream.
    pub fn finish_write_stream(&self, file: Option<&FileOutputStream>) -> io::Result<()> {
        let Some(file) = file else { return Ok(()); };
        sync_and_close(file)?;
        rename_atomic(&self.new, &self.base)?;
        if let Some(logger) = &self.commit_logger { logger.on_finish_write(); }
        Ok(())
    }

    /// Original failWrite: null is a no-op; sync/close precede deleting only the new file.
    pub fn fail_write(&self, file: Option<&ScopedOutput>) -> io::Result<()> {
        self.fail_write_stream(file.map(|file| &file.0))
    }

    /// Original failWrite on the retained FileOutputStream.
    pub fn fail_write_stream(&self, file: Option<&FileOutputStream>) -> io::Result<()> {
        let Some(file) = file else { return Ok(()); };
        sync_and_close(file)?;
        if !self.new.delete().map_err(query_error)? {
            log_path("Failed to delete new file ", &self.new);
        }
        Ok(())
    }

    /// Original deprecated truncate: only constructor FileNotFound is translated;
    /// sync's boolean and close IOException are deliberately ignored.
    pub fn truncate(&self) -> io::Result<()> {
        let stream = match FileOutputStream::open(self.base.as_utf16(), false) {
            Ok(stream) => stream,
            Err(error) if error.is_file_not_found() => return Err(io::Error::new(
                io::ErrorKind::Other, CreateError::new("Couldn't append ", self.base.as_utf16(), None))),
            Err(error) => return Err(error.into_io()),
        };
        let _ = stream.sync();
        match stream.close() {
            Err(error) if !error.is_io() => Err(error.into_io()),
            _ => Ok(()),
        }
    }

    /// Original deprecated openAppend, writing the base directly, without recovery.
    pub fn open_append(&self) -> io::Result<ScopedOutput> {
        FileOutputStream::open(self.base.as_utf16(), true).map(ScopedOutput).map_err(|error| {
            if error.is_file_not_found() { io::Error::new(io::ErrorKind::Other,
                CreateError::new("Couldn't append ", self.base.as_utf16(), None)) }
            else { error.into_io() }
        })
    }

    /// Backup wins even when the base also exists; neither recovery nor opening occurs.
    pub fn last_modified_time(&self) -> io::Result<i64> {
        if self.legacy_backup.exists().map_err(query_error)? {
            self.legacy_backup.last_modified().map_err(query_error)
        } else { self.base.last_modified().map_err(query_error) }
    }

    /// Original available/read growth loop, including the allocated trailing zeros when
    /// a file shrinks while reading. Finally-close can supersede a pending read failure.
    pub fn read_fully(&self) -> io::Result<Vec<u8>> {
        use file_stream::Error as InputError;
        let stream = self.open_read()?;
        let result = (|| {
            let mut pos = 0;
            let available = stream.0.available().map_err(InputError::into_io)? as usize;
            let mut data = Vec::new();
            data.try_reserve_exact(available).map_err(|_| allocation_error())?;
            data.resize(available, 0);
            loop {
                let amount = stream.0.read(&mut data[pos..]).map_err(InputError::into_io)?;
                if amount <= 0 { return Ok(data); }
                pos += amount as usize;
                let available = stream.0.available().map_err(InputError::into_io)? as usize;
                if available > data.len() - pos {
                    let length = pos.checked_add(available).filter(|n| *n <= i32::MAX as usize)
                        .ok_or_else(allocation_error)?;
                    data.try_reserve_exact(length - data.len()).map_err(|_| allocation_error())?;
                    data.resize(length, 0);
                }
            }
        })();
        stream.close().map_err(InputError::into_io)?;
        result
    }

    /// Original Consumer write transaction. All Android throws use the actual typed
    /// callback result; rollback precedes propagate and finally-close always runs.
    pub fn write(&mut self, write_content: Option<impl FnOnce(&mut FileOutputStream)
        -> Result<(), native_handler_runtime::CallbackFailure>>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        use native_throwable_sdk as throwable;
        let mut output = None;
        let result = (|| {
            output = Some(self.start_write(0).map_err(callback_error)?);
            let write_content = write_content.ok_or_else(throwable::null_pointer_failure)?;
            write_content(&mut output.as_mut().expect("original opened stream").0)?;
            self.finish_write(output.as_ref()).map_err(callback_error)
        })();
        let result = match result {
            Ok(()) => Ok(()),
            Err(original) => match self.fail_write(output.as_ref()) {
                Err(error) => Err(callback_error(error)),
                Ok(()) => {
                    Err(throwable::propagate(Some(original)))
                }
            },

        };
        quiet_output(output.as_ref())?;
        result
    }

    fn restore_legacy_backup(&self) -> io::Result<()> {
        if self.legacy_backup.exists().map_err(query_error)? {
            rename_atomic(&self.legacy_backup, &self.base)?;
        }
        Ok(())
    }
}

impl std::fmt::Display for AtomicFile {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("AtomicFile[")?;
        for unit in char::decode_utf16(self.base.as_utf16().iter().copied()) {
            match unit { Ok(c) => write!(out, "{c}")?,
                Err(error) => write!(out, "\\u{:04x}", error.unpaired_surrogate())? }
        }
        out.write_str("]")
    }
}
impl AtomicFile {
    /// Exact original toString value, including isolated UTF-16 surrogates.
    pub fn to_string_units(&self) -> Vec<u16> {
        let mut value: Vec<u16> = "AtomicFile[".encode_utf16().collect();
        value.extend_from_slice(self.base.as_utf16());
        value.push(u16::from(b']'));
        value
    }
}
fn quiet_output(output: Option<&ScopedOutput>) -> Result<(), native_handler_runtime::CallbackFailure> {
    if let Some(output) = output {
        if let Err(error) = output.close() {
            if !error.is_io() { return Err(callback_error(error.into_io())); }
        }
    }
    Ok(())
}
fn callback_error(error: io::Error) -> native_handler_runtime::CallbackFailure {
    use native_handler_runtime::CallbackFailure;
    if let Some(original) = error.get_ref().and_then(|source| source.downcast_ref::<CallbackFailure>()) {
        return original.clone();
    }
    let Some(readout) = exception_readout(&error) else { return CallbackFailure::new(error); };
    // API: M:android.util.AtomicFile#openRead()
    unsafe extern "C" fn release(context: *mut c_void) { drop(Box::from_raw(context.cast::<io::Error>())); }
    unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload: Box::into_raw(Box::new(error)).cast(),
            destroy: Some(release), describe: None },
        thread_death: readout.operations.thread_death, print_stack: None, readout,
    }) }
}
fn allocation_error() -> io::Error {
    io::Error::new(io::ErrorKind::OutOfMemory, native_throwable_sdk::out_of_memory_failure())
}

/// Appends an AtomicFile or owner-specific suffix without interpreting the path as UTF-8.
pub fn appended_path(path: &Path, suffix: &str) -> PathBuf {
    let mut value = OsString::from(path.as_os_str());
    value.push(suffix);
    PathBuf::from(value)
}

/// Whether the base or legacy-backup authority exists.
pub fn atomic_file_exists(base: &Path) -> io::Result<bool> {
    AtomicFile::from_native_path(base)?.exists()
}

/// Applies legacy-backup restoration and stale-new handling before opening the authority.
pub fn open_atomic_read(base: &Path) -> io::Result<ScopedInput> {
    AtomicFile::from_native_path(base)?.open_read()
}

/// Starts a write to `<base>.new`, creating its parent with Android's 0771 mode if necessary.
pub fn start_atomic_write(base: &Path) -> io::Result<(ScopedOutput, PathBuf)> {
    let new = appended_path(base, ".new");
    let stream = AtomicFile::from_native_path(base)?
        .start_write(0)?;
    Ok((stream, new))
}

/// Original ordered delete calls: boolean failures are ignored; thrown failures stop the call.
pub fn delete_atomic_file(base: &Path) -> io::Result<()> {
    AtomicFile::from_native_path(base)?.delete()
}

/// API-34 finishWrite: sync/close I/O failures are logged, but unchecked failures abort rename.
/// Caller owns serialization and locking, plus any SystemConfigFileCommitEventLogger hooks.
#[cfg(target_family = "unix")]
pub fn finish_atomic_write(base: &Path, file: &ScopedOutput) -> io::Result<()> {
    AtomicFile::from_native_path(base)?.finish_write(Some(file))
}

/// API-34 failWrite: sync, close, then remove the new file; the base is left untouched.
#[cfg(target_family = "unix")]
pub fn fail_atomic_write(base: &Path, file: &ScopedOutput) -> io::Result<()> {
    AtomicFile::from_native_path(base)?.fail_write(Some(file))
}

#[cfg(target_family = "unix")]
fn sync_and_close(file: &FileOutputStream) -> io::Result<()> {
    if !file.sync() {
        log_units(
            &"Failed to sync file output stream"
                .to_utf16_vec(),
        );
    }
    if let Err(error) = file.close() {
        // AtomicFile catches IOException only. In particular, BlockGuard policy failures
        // must escape before finishWrite's rename or failWrite's deletion, with their
        // original producer lease intact for the caller's catch/uncaught boundary.
        if !error.is_io() { return Err(error.into_io()); }
        let readout = error.exception_readout().unwrap_or(BorrowedException::UNAVAILABLE);
        unsafe { crate::native_log_output::write_exception_utf16(0, 6,
            &"AtomicFile".to_utf16_vec(), &"Failed to close file output stream".to_utf16_vec(), readout) }
            .map_err(native_throwable_sdk::callback_failure_from_print_completion)
            .map_err(|failure| io::Error::new(io::ErrorKind::Other, failure))?;
    }
    Ok(())
}

fn rename_atomic(source: &FilePath, target: &FilePath) -> io::Result<()> {
    if target.is_directory().map_err(query_error)? && !target.delete().map_err(query_error)? {
        log_path("Failed to delete file which is a directory ", target);
    }
    if !source.rename_to(target).map_err(query_error)? {
        let mut units: Vec<u16> = "Failed to rename ".to_utf16_vec();
        units.extend_from_slice(source.as_utf16());
        units.extend(" to ".encode_utf16());
        units.extend_from_slice(target.as_utf16());
        log_units(&units);
    }
    Ok(())
}

fn file_path(path: &Path) -> io::Result<Arc<FilePath>> {
    let path = path.to_str().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput,
        "AtomicFile caller path is not a Unicode string"))?;
    FilePath::new(Some(&path.to_utf16_vec())).map(Arc::new).map_err(path_error)
}
fn path_error(error: PathError) -> io::Error {
    #[cfg(target_os = "android")]
    match error {
        PathError::Null => io::Error::new(io::ErrorKind::Other, native_throwable_sdk::null_pointer_failure()),
        PathError::Allocation(_) => allocation_error(),
        error => OperationError::from(error).into_io(),
    }
    #[cfg(not(target_os = "android"))]
    { OperationError::from(error).into_io() }
}
fn operation_readout(error: &OperationError) -> Option<BorrowedException> {
    #[cfg(target_os = "android")]
    { error.policy_readout() }
    #[cfg(not(target_os = "android"))]
    { error.exception_readout() }
}
fn operation_into_uncaught(error: OperationError)
    -> Result<native_thread_abi::UncaughtFailure, OperationError> {
    #[cfg(target_os = "android")]
    { error.into_policy_uncaught() }
    #[cfg(not(target_os = "android"))]
    { error.into_uncaught() }
}
fn query_error(error: QueryError) -> io::Error {
    #[cfg(target_os = "android")]
    match &error {
        QueryError::Allocation(_) => return allocation_error(),
        QueryError::FileSystem(query) if query.view().status == 3 => return allocation_error(),
        _ => (),
    }
    OperationError::from(error).into_io()
}
fn operation_error(error: OperationError) -> io::Error {
    match error { OperationError::Path(error) => path_error(error),
        OperationError::FileSystem(error) => query_error(error) }
}
/// Borrows the original failure under its owning io::Error, without recreating its stack.
pub fn exception_readout(error: &io::Error) -> Option<BorrowedException> {
    let source = error.get_ref()?;
    if let Some(error) = source.downcast_ref::<native_handler_runtime::CallbackFailure>() {
        return native_throwable_sdk::borrowed_readout(error);
    }
    if let Some(error) = source.downcast_ref::<CreateError>() { return Some(error.readout()); }
    if let Some(error) = source.downcast_ref::<OutputError>() { return error.exception_readout(); }
    if let Some(error) = source.downcast_ref::<file_stream::Error>() {
        return error.exception_readout();
    }
    source.downcast_ref::<OperationError>().and_then(operation_readout)
}
/// Transfers an actual error returned by this same AtomicFile producer to its
/// caller's original catch/throw boundary. No rollback, catch selection, capture or
/// category inference occurs; an unavailable original readout remains unavailable.
#[cfg(target_os = "android")]
pub fn into_uncaught(error: io::Error)
    -> Result<native_thread_abi::UncaughtFailure, io::Error> {
    sdk::into_uncaught(error)
}
/// Retains the actual AtomicFile failure at a platform callback boundary.
#[cfg(target_os = "android")]
pub fn into_callback_failure(error: io::Error) -> native_handler_runtime::CallbackFailure {
    match into_uncaught(error) {
        Ok(original) => unsafe { native_handler_runtime::CallbackFailure::from_uncaught(original) },
        Err(error) => native_handler_runtime::CallbackFailure::new(error),
    }
}

/// Transfer the same File Throwable or FOS/FIS policy object from this owner's I/O transport
/// at the caller's original uncaught boundary. Unavailable readouts return unchanged, including
/// their original source; this helper chooses neither catch membership nor AtomicFile rollback.
pub fn into_policy_uncaught(error: io::Error)
    -> Result<native_thread_abi::UncaughtFailure, io::Error> {
    let Some(source) = error.get_ref() else { return Err(error); };
    if let Some(original) = source.downcast_ref::<native_handler_runtime::CallbackFailure>() {
        return original.uncaught().ok_or(error);
    }
    let selected = if source.downcast_ref::<OperationError>()
        .and_then(operation_readout).is_some() { 0 }
    else if source.downcast_ref::<OutputError>()
        .and_then(OutputError::policy_readout).is_some() { 1 }
    else if source.downcast_ref::<file_stream::Error>()
        .and_then(file_stream::Error::policy_readout).is_some() { 2 }
    else { return Err(error); };
    let kind = error.kind();
    let source = error.into_inner().expect("selected original AtomicFile Throwable source");
    match selected {
        0 => operation_into_uncaught(*source.downcast::<OperationError>().expect("same File Throwable source")).map_err(|source| io::Error::new(kind, source)),
        1 => (*source.downcast::<OutputError>().expect("same FileOutputStream policy source"))
            .into_policy_uncaught().map_err(|source| io::Error::new(kind, source)),
        _ => (*source.downcast::<file_stream::Error>()
                .expect("same FileInputStream policy source"))
            .into_policy_uncaught().map_err(|source| io::Error::new(kind, source)),
    }
}
/// Classifies this owner's retained Android failures at an IOException-only catch.
/// Ordinary serializer I/O errors remain I/O; policy/path/allocation failures must escape.
pub fn is_io_error(error: &io::Error) -> bool {
    if let Some(source) = error.get_ref() {
        if let Some(error) = source.downcast_ref::<native_handler_runtime::CallbackFailure>() {
            return native_throwable_sdk::has_catch_membership(error,
                native_throwable_sdk::CatchMembership::IOException);
        }
        if let Some(error) = source.downcast_ref::<OperationError>() {
            return error.is_io();
        }
        if let Some(error) = source.downcast_ref::<OutputError>() {
            return error.is_io();
        }
        if let Some(error) = source.downcast_ref::<file_stream::Error>() {
            return error.is_io();
        }
        if source.is::<crate::native_file_utils::Failure>() {
            return false;
        }
    }
    true
}
/// Original unchecked catch membership, retained by file/policy producers rather than inferred
/// from diagnostic text or errno. Unclassified carriers are deliberately not swallowed.
pub fn is_runtime_exception(error: &io::Error) -> bool {
    if exception_readout(error).is_some_and(|readout| readout.operations.runtime_exception) { return true; }
    let Some(source) = error.get_ref() else { return false; };
    if let Some(error) = source.downcast_ref::<OperationError>() { return error.is_runtime_exception(); }
    if let Some(error) = source.downcast_ref::<file_stream::Error>() {
        return error.is_runtime_exception();
    }
    if let Some(error) = source.downcast_ref::<OutputError>() { return error.is_runtime_exception(); }
    false
}
/// Original FileNotFoundException category, not just POSIX ENOENT. Opening a directory or
/// a permission-denied file can have this category too; neither implies corrupt contents.
pub fn is_file_not_found(error: &io::Error) -> bool {
    match error.get_ref() {
        Some(source) => {
            source
                .downcast_ref::<file_stream::Error>()
                .map_or(false, |error| error.is_file_not_found())
                || source
                    .downcast_ref::<OutputError>()
                    .map_or(false, |error| error.is_file_not_found())
        }
        None => false,
    }
}
fn log_path(prefix: &str, path: &FilePath) {
    let mut units: Vec<u16> = prefix.to_utf16_vec();
    units.extend_from_slice(path.as_utf16());
    log_units(&units);
}
fn log_units(units: &[u16]) {
    let _ = native_log_println::println(6, &(*b"AtomicFile").map(u16::from), units);
}

/// - message / owned UTF-16 diagnostic / Rust Display / this error's drop.
/// - cause / shared original FOS error / typed source view / this error's drop.
/// - root / owned canonical Throwable / UTF-16 message, trace and same cause / this error's drop.
#[derive(Debug)]
struct CreateError {
    message: Vec<u16>,
    cause: Option<Arc<OutputError>>,
    root: *mut c_void,
}
// Immutable shared Throwable and retained original stream error; no borrowed stack payloads.
unsafe impl Send for CreateError {}
unsafe impl Sync for CreateError {}
impl CreateError {
    fn new(prefix: &str, path: &[u16], cause: Option<OutputError>) -> Self {
        extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
        let trace = unsafe { native_stack_trace_capture() };
        let mut message: Vec<u16> = prefix.to_utf16_vec();
        message.extend_from_slice(path);
        let cause = cause.map(Arc::new);
        let retained = match &cause {
            Some(error) => Cause {
                context: Arc::into_raw(error.clone()).cast_mut().cast(),
                release: Some(release_output_cause), describe: None, print_stack: None,
                readout: error.exception_readout().unwrap_or(BorrowedException::UNAVAILABLE),
            },
            None => Cause { context: std::ptr::null_mut(), release: None, describe: None,
                print_stack: None, readout: BorrowedException::UNAVAILABLE },
        };
        let root = unsafe { caused::native_throwable_caused_create(
            Description::utf16("java.io.IOException", Some(&message))
                .with_catch_membership(native_throwable_text_abi::CatchMembership::IOException),
            trace, retained) };
        assert!(!root.is_null(), "AtomicFile IOException allocation");
        Self { message, cause, root }
    }
    fn readout(&self) -> BorrowedException {
        BorrowedException { context: self.root, operations: LocalExceptionReadout { print_no_args: None,
            describe: None, print_stack: Some(caused::native_throwable_caused_print),
            leaf_view: None, root_view: Some(caused::native_throwable_caused_root_view),
            get_cause: Some(caused::native_throwable_caused_get_cause),
            unknown_host: false, dead_system: false, runtime_exception: false,
            java_error: false, thread_death: false,
        } }
    }
}
unsafe extern "C" fn release_output_cause(payload: *mut c_void) {
    drop(Arc::from_raw(payload.cast::<OutputError>()));
}
impl Drop for CreateError {
    fn drop(&mut self) { unsafe { caused::native_throwable_caused_release(self.root); } }
}
impl std::fmt::Display for CreateError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("java.io.IOException: ")?;
        for unit in char::decode_utf16(self.message.iter().copied()) {
            match unit { Ok(value) => write!(out, "{value}")?,
                Err(error) => write!(out, "\\u{:04x}", error.unpaired_surrogate())? }
        }
        Ok(())
    }
}
impl std::error::Error for CreateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause.as_ref().map(|e| e.as_ref() as _)
    }
}

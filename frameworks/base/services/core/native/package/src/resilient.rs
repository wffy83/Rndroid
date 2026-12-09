// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Read-side state machine for PackageManager's `ResilientAtomicFile` persistence.
//!
//! Android 14 deliberately prefers a temporary backup over the main file, then falls back from a
//! corrupt main file to the reserve copy. A successful backup open invalidates both newer copies;
//! a parse failure removes the candidate before retrying. Those mutations are part of Package
//! owner crash recovery, so callers must use this only for files they own.

#[cfg(not(native_services_image))]
extern crate self as native_pm_resilient_file;
#[cfg(not(native_services_image))]
extern crate native_file_integrity;

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
#[cfg(target_os = "android")]
#[path = "resilient_streams.rs"]
mod resilient_streams;
#[cfg(target_os = "android")]
pub use resilient_streams::{ResilientAtomicFile, ReadOpenError, finish_resource};

/// One of the three files maintained by AOSP `ResilientAtomicFile`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadSource {
    /// The pre-write `*-backup.xml` file.
    TemporaryBackup,
    /// The normal persistent file.
    Main,
    /// The last successfully committed `.reservecopy` file.
    ReserveCopy,
}

/// A parse failure that was recovered by deleting the corrupt candidate and retrying.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscardedCandidate {
    /// Which persistent copy failed validation.
    pub source: ReadSource,
    /// Parser error retained for the Package owner log.
    pub error: String,
}

/// Result of an exact read/recovery pass.
#[derive(Debug)]
pub struct ReadOutcome<T> {
    /// Parsed value, or `None` when this helper found no readable copy. Android readLPw's
    /// separate boolean must not be inferred from this generic helper after caught recursion.
    pub value: Option<T>,
    /// Copy from which `value` was restored.
    pub source: Option<ReadSource>,
    /// Corrupt copies removed while reaching the result, in attempt order.
    pub discarded: Vec<DiscardedCandidate>,
}

/// Result of a committed resilient write. AOSP treats reserve-copy and fs-verity failures as
/// non-fatal after the main file is durable, but keeps both diagnostics for the owner log.
#[derive(Debug)]
pub struct WriteOutcome<T> {
    /// Value returned by the serialization closure.
    pub value: T,
    /// Failure to create/finalize the reserve copy after the main file committed.
    pub reserve_copy_error: Option<String>,
    /// Failure to enable fs-verity on the committed main/reserve files.
    pub integrity_error: Option<String>,
}

/// Distinguishes the caught IOException from an exception thrown by Settings' error report.
#[derive(Debug)]
pub enum ReportedWriteError<E> {
    /// The original write failure, after its report and failWrite completed.
    Io(io::Error),
    /// Reporting threw; close the streams, but do not run the skipped failWrite prefix.
    Report(E),
}

impl<E> From<io::Error> for ReportedWriteError<E> {
    fn from(error: io::Error) -> Self { Self::Io(error) }
}

fn infallible_write_error(error: ReportedWriteError<std::convert::Infallible>) -> io::Error {
    match error { ReportedWriteError::Io(error) => error, ReportedWriteError::Report(never) => match never {} }
}

/// Exact paths forming one PackageManager resilient atomic file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResilientFileSet {
    main: PathBuf,
    temporary_backup: PathBuf,
    reserve_copy: PathBuf,
}

/// One original ResilientAtomicFile read lifetime. The caller supplies its real stream owner;
/// this state only retains the selected candidate and that same stream between open/fail/close.
pub struct ResilientRead<'a, S> {
    files: &'a ResilientFileSet,
    current: Option<(ReadSource, PathBuf)>,
    stream: Option<S>,
}

impl<S: Clone> ResilientRead<'_, S> {
    /// openRead's backup/main/reserve ordering. Only the original caught IOException from the
    /// backup open is ignored; an unchecked failure never opens another candidate.
    pub fn open<E>(&mut self, open: impl Fn(&Path) -> Result<S, E>,
        is_io: impl Fn(&E) -> bool) -> Result<Option<S>, E> {
        if let Some(stream) = &self.stream { return Ok(Some(stream.clone())); }
        if self.files.temporary_backup.exists() {
            self.current = Some((ReadSource::TemporaryBackup, self.files.temporary_backup.clone()));
            match open(&self.files.temporary_backup) {
                Ok(stream) => {
                    self.stream = Some(stream);
                    let _ = fs::remove_file(&self.files.main);
                    let _ = fs::remove_file(&self.files.reserve_copy);
                }
                Err(error) if is_io(&error) => {},
                Err(error) => return Err(error),
            }
        }
        if self.stream.is_none() {
            let candidate = if self.files.main.exists() {
                Some((ReadSource::Main, self.files.main.clone()))
            } else if self.files.reserve_copy.exists() {
                Some((ReadSource::ReserveCopy, self.files.reserve_copy.clone()))
            } else { None };
            if let Some((source, path)) = candidate {
                self.current = Some((source, path.clone()));
                self.stream = Some(open(&path)?);
            }
        }
        Ok(self.stream.clone())
    }

    /// Selected copy, including an open that threw before returning a stream.
    pub fn source(&self) -> Option<ReadSource> { self.current.as_ref().map(|(source, _)| *source) }

    /// failRead clears its stream, closes quietly, reports the same exception, then deletes.
    /// A close/report failure skips the remaining prefix; a delete failure is returned to the
    /// owner for its original IllegalStateException, not retried as IOException.
    pub fn fail<E>(&mut self, close_quietly: impl FnOnce(Option<S>) -> Result<(), E>,
        report: impl FnOnce(&Path) -> Result<(), E>,
        delete_failed: impl FnOnce(&Path) -> E) -> Result<(), E> {
        close_quietly(self.stream.take())?;
        let (_, path) = self.current.as_ref().expect("failRead follows the same openRead");
        report(path)?;
        fs::remove_file(path).map_err(|_| delete_failed(path))?;
        self.current = None;
        Ok(())
    }

    /// close() owns the original quiet-close obligation, including a second close of an
    /// explicitly closed successful stream. It does not pretend that Drop can return failure.
    pub fn close<E>(&mut self, close_quietly: impl FnOnce(Option<S>) -> Result<(), E>) -> Result<(), E> {
        close_quietly(self.stream.take())?;
        self.current = None;
        Ok(())
    }
}

/// Open descriptors returned by ResilientAtomicFile.startWrite. The caller retains its own
/// locks across the original start/serialize/finish boundaries. Dropping only closes streams;
/// failWrite cleanup is explicit, as it is for AOSP's non-I/O exceptional exits.
pub struct ResilientWrite<'a> {
    files: &'a ResilientFileSet,
    file_mode: u32,
    main_output: File,
    main_input: File,
    reserve_output: File,
    reserve_input: File,
}

impl ResilientFileSet {
    /// Begins the same original read object with a caller-owned stream type.
    pub fn begin_read<S>(&self) -> ResilientRead<'_, S> {
        ResilientRead { files: self, current: None, stream: None }
    }
    /// Creates a file set with the same role ordering as AOSP `ResilientAtomicFile`.
    pub fn new(
        main: impl Into<PathBuf>,
        temporary_backup: impl Into<PathBuf>,
        reserve_copy: impl Into<PathBuf>,
    ) -> Self {
        Self {
            main: main.into(),
            temporary_backup: temporary_backup.into(),
            reserve_copy: reserve_copy.into(),
        }
    }

    /// Android 14 global Package settings paths below `/data/system`.
    pub fn package_settings(system_dir: impl AsRef<Path>) -> Self {
        let system_dir = system_dir.as_ref();
        Self::new(
            system_dir.join("packages.xml"),
            system_dir.join("packages-backup.xml"),
            system_dir.join("packages.xml.reservecopy"),
        )
    }

    /// Android 14 per-user Package restrictions paths below `/data/system`.
    pub fn package_restrictions(system_dir: impl AsRef<Path>, user_id: u32) -> Self {
        let user_dir = system_dir.as_ref().join("users").join(user_id.to_string());
        Self::new(
            user_dir.join("package-restrictions.xml"),
            user_dir.join("package-restrictions-backup.xml"),
            user_dir.join("package-restrictions.xml.reservecopy"),
        )
    }

    /// Deletes all three persistent copies, matching `ResilientAtomicFile.delete()`.
    ///
    /// Android ignores individual delete failures at this boundary.  Returning them as
    /// diagnostics lets the owning service retain that behavior without hiding which user file
    /// may need cleanup on the next boot.
    pub fn delete_all(&self) -> Vec<io::Error> {
        [&self.main, &self.temporary_backup, &self.reserve_copy]
            .into_iter()
            .filter_map(|path| match fs::remove_file(path) {
                Ok(()) => None,
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => Some(contextual_io(
                    error,
                    format!("failed to delete resilient file {}", path.display()),
                )),
            })
            .collect()
    }

    /// Reads, validates, deletes corrupt candidates, and retries in AOSP order.
    ///
    /// Backup open failures are ignored exactly like `openRead()`. Main/reserve open failures and
    /// failure to remove the current corrupt file are fatal owner I/O errors.
    pub fn read_with<T, E>(
        &self,
        mut parse: impl FnMut(File) -> Result<T, E>,
    ) -> Result<ReadOutcome<T>, ResilientReadError>
    where
        E: fmt::Display,
    {
        let mut discarded = Vec::new();
        loop {
            let Some((source, path, file)) = self.open_next()? else {
                return Ok(ReadOutcome { value: None, source: None, discarded });
            };

            match parse(file) {
                Ok(value) => {
                    return Ok(ReadOutcome {
                        value: Some(value),
                        source: Some(source),
                        discarded,
                    })
                }
                Err(error) => {
                    let error = error.to_string();
                    fs::remove_file(&path).map_err(|cause| ResilientReadError::RemoveCorrupt {
                        source,
                        path: path.clone(),
                        cause,
                    })?;
                    discarded.push(DiscardedCandidate { source, error });
                }
            }
        }
    }

    /// Writes a new main file with Android 14 `ResilientAtomicFile` ordering.
    ///
    /// The previous main file becomes the temporary backup before any new bytes are written. The
    /// main file is flushed, synced, and chmod'd before the backup is removed. A reserve copy is
    /// then made from already-open descriptors and both committed files are best-effort protected
    /// with fs-verity. A serialization or main-finalization failure removes the partial main file
    /// while preserving the old backup for the next read/recovery pass.
    pub fn write_with<T>(
        &self,
        file_mode: u32,
        write: impl FnOnce(&mut File) -> io::Result<T>,
    ) -> io::Result<WriteOutcome<T>> {
        self.write_with_error_reporter(file_mode, write, |_| {})
    }

    /// Reports a failed write before closing streams and performing failWrite cleanup.
    /// A startWrite failure has no returned stream, so it closes FDs without deleting main.
    pub fn write_with_error_reporter<T>(
        &self, file_mode: u32, write: impl FnOnce(&mut File) -> io::Result<T>,
        report: impl Fn(&io::Error),
    ) -> io::Result<WriteOutcome<T>> {
        self.write_with_fallible_error_reporter(file_mode, write, |error| {
            report(error);
            Ok(())
        }).map_err(infallible_write_error)
    }

    /// Original Settings catch/report/failWrite ordering, retaining a report exception separately.
    pub fn write_with_fallible_error_reporter<T, E>(
        &self, file_mode: u32, write: impl FnOnce(&mut File) -> io::Result<T>,
        report: impl Fn(&io::Error) -> Result<(), E>,
    ) -> Result<WriteOutcome<T>, ReportedWriteError<E>> {
        let mut pending = self.start_write_reported(file_mode, &report)?;
        let value = match write(pending.output()) {
            Ok(value) => value,
            Err(error) => {
                report(&error).map_err(ReportedWriteError::Report)?;
                pending.fail();
                return Err(ReportedWriteError::Io(error));
            }
        };
        let outcome = pending.finish_reported(report)?;
        Ok(WriteOutcome {
            value,
            reserve_copy_error: outcome.reserve_copy_error,
            integrity_error: outcome.integrity_error,
        })
    }

    /// Opens all four streams before returning. Reports startWrite errors before stream
    /// cleanup and never removes main on this failure, since no output was returned.
    pub fn start_write_with_error_reporter(
        &self, file_mode: u32, report: impl Fn(&io::Error),
    ) -> io::Result<ResilientWrite<'_>> {
        self.start_write_reported(file_mode, |error| { report(error); Ok(()) })
            .map_err(infallible_write_error)
    }

    fn start_write_reported<E>(
        &self, file_mode: u32, report: impl Fn(&io::Error) -> Result<(), E>,
    ) -> Result<ResilientWrite<'_>, ReportedWriteError<E>> {
        let parent = self
            .main
            .parent()
            .ok_or_else(|| invalid_input("resilient main file has no parent directory"))?;
        // File.mkdirs()'s return value is ignored; the later open reports the real failure.
        let _ = fs::create_dir_all(parent);

        if self.main.exists() {
            if !self.temporary_backup.exists() {
                fs::rename(&self.main, &self.temporary_backup).map_err(|error| {
                    let error = contextual_io(
                        error,
                        format!(
                            "failed to move resilient main {} to backup {}",
                            self.main.display(),
                            self.temporary_backup.display()
                        ),
                    );
                    match report(&error) {
                        Ok(()) => ReportedWriteError::Io(error),
                        Err(report) => ReportedWriteError::Report(report),
                    }
                })?;
            } else {
                // Like AOSP, preserve the older backup and ignore failure to delete this newer
                // main. File::create below will still truncate it or report the real open error.
                let _ = fs::remove_file(&self.main);
            }
        }
        // The previous reserve is invalid as soon as a new transaction starts.
        let _ = fs::remove_file(&self.reserve_copy);

        let main_output = match File::create(&self.main) {
            Ok(file) => file,
            Err(error) => {
                let error = contextual_io(error, "failed to create resilient main file");
                report(&error).map_err(ReportedWriteError::Report)?;
                return Err(ReportedWriteError::Io(error));
            }
        };
        let main_input = match File::open(&self.main) {
            Ok(file) => file,
            Err(error) => {
                let error = contextual_io(error, "failed to reopen resilient main file");
                report(&error).map_err(ReportedWriteError::Report)?;
                drop(main_output);
                return Err(ReportedWriteError::Io(error));
            }
        };
        let reserve_output = match File::create(&self.reserve_copy) {
            Ok(file) => file,
            Err(error) => {
                report(&error).map_err(ReportedWriteError::Report)?;
                drop(main_output);
                drop(main_input);
                return Err(ReportedWriteError::Io(contextual_io(
                    error,
                    "failed to create resilient reserve copy",
                )));
            }
        };
        let reserve_input = match File::open(&self.reserve_copy) {
            Ok(file) => file,
            Err(error) => {
                report(&error).map_err(ReportedWriteError::Report)?;
                drop(main_output);
                drop(main_input);
                drop(reserve_output);
                return Err(ReportedWriteError::Io(contextual_io(
                    error,
                    "failed to reopen resilient reserve copy",
                )));
            }
        };

        Ok(ResilientWrite {
            files: self, file_mode, main_output, main_input, reserve_output, reserve_input,
        })
    }

    fn open_next(&self) -> Result<Option<(ReadSource, PathBuf, File)>, ResilientReadError> {
        if self.temporary_backup.exists() {
            if let Ok(file) = File::open(&self.temporary_backup) {
                // The presence of a readable backup means the main file may be a partial newer
                // write. AOSP ignores cleanup failures for these two invalidated copies.
                let _ = fs::remove_file(&self.main);
                let _ = fs::remove_file(&self.reserve_copy);
                return Ok(Some((
                    ReadSource::TemporaryBackup,
                    self.temporary_backup.clone(),
                    file,
                )));
            }
        }

        if self.main.exists() {
            let file = File::open(&self.main).map_err(|cause| ResilientReadError::Open {
                source: ReadSource::Main,
                path: self.main.clone(),
                cause,
            })?;
            return Ok(Some((ReadSource::Main, self.main.clone(), file)));
        }

        if self.reserve_copy.exists() {
            let file =
                File::open(&self.reserve_copy).map_err(|cause| ResilientReadError::Open {
                    source: ReadSource::ReserveCopy,
                    path: self.reserve_copy.clone(),
                    cause,
                })?;
            return Ok(Some((
                ReadSource::ReserveCopy,
                self.reserve_copy.clone(),
                file,
            )));
        }

        Ok(None)
    }
}

impl ResilientWrite<'_> {
    /// The original startWrite stream, borrowed only for serialization.
    pub fn output(&mut self) -> &mut File {
        &mut self.main_output
    }

    /// Closes all streams before removing partial main, leaving the old backup intact.
    pub fn fail(self) {
        let Self { files, main_output, main_input, reserve_output, reserve_input, .. } = self;
        drop(main_output);
        drop(main_input);
        drop(reserve_output);
        drop(reserve_input);
        let _ = fs::remove_file(&files.main);
    }

    /// Finalizes a serialized stream without retaining the caller's serialization lock.
    /// Reserve and integrity failures remain non-fatal diagnostics after main commits.
    pub fn finish_with_error_reporter(
        self, report: impl Fn(&io::Error),
    ) -> io::Result<WriteOutcome<()>> {
        self.finish_reported(|error| { report(error); Ok(()) }).map_err(infallible_write_error)
    }

    fn finish_reported<E>(
        self, report: impl Fn(&io::Error) -> Result<(), E>,
    ) -> Result<WriteOutcome<()>, ReportedWriteError<E>> {
        let Self { files, file_mode, mut main_output, mut main_input,
            mut reserve_output, reserve_input } = self;
        if let Err(error) = finalize_output(&mut main_output, file_mode) {
            report(&error).map_err(ReportedWriteError::Report)?;
            drop(main_output);
            drop(main_input);
            drop(reserve_output);
            drop(reserve_input);
            let _ = fs::remove_file(&files.main);
            return Err(ReportedWriteError::Io(contextual_io(error, "failed to finalize resilient main file")));
        }
        drop(main_output);
        let _ = fs::remove_file(&files.temporary_backup);
        let reserve_copy_error = io::copy(&mut main_input, &mut reserve_output)
            .and_then(|_| finalize_output(&mut reserve_output, file_mode))
            .err()
            .map(|error| format!("failed to write resilient reserve copy: {error}"));
        drop(reserve_output);
        let integrity_error = if reserve_copy_error.is_none() {
            enable_integrity(&main_input)
                .and_then(|_| enable_integrity(&reserve_input))
                .err()
                .map(|error| format!("failed to fs-verity protect resilient files: {error}"))
        } else {
            None
        };
        Ok(WriteOutcome { value: (), reserve_copy_error, integrity_error })
    }
}

fn finalize_output(file: &mut File, file_mode: u32) -> io::Result<()> {
    file.flush()?;
    // FileUtils.sync returns a boolean and setPermissions returns errno; the original
    // finalizeOutStream ignores both. Neither failure changes finishWrite into failWrite.
    let _ = file.sync_all();
    if let Err(_error) = file.set_permissions(fs::Permissions::from_mode(file_mode)) {
        #[cfg(target_os = "android")]
        log::warn!("Failed to chmod resilient file: {_error}");
    }
    Ok(())
}

#[cfg(target_os = "android")]
fn enable_integrity(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    extern "C" {
        fn native_package_enable_fsverity(fd: i32) -> i32;
    }

    // SAFETY: `file` owns a valid read-only descriptor for the duration of this synchronous ioctl.
    let result = unsafe { native_package_enable_fsverity(file.as_raw_fd()) };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result))
    }
}

#[cfg(not(target_os = "android"))]
fn enable_integrity(_file: &File) -> io::Result<()> {
    Ok(())
}

fn contextual_io(error: io::Error, context: impl AsRef<str>) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", context.as_ref()))
}

fn invalid_input(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

/// Filesystem failure that AOSP treats as fatal during resilient read recovery.
#[derive(Debug)]
pub enum ResilientReadError {
    /// The selected main or reserve candidate could not be opened.
    Open {
        /// Candidate role.
        source: ReadSource,
        /// Exact failed path.
        path: PathBuf,
        /// Underlying filesystem error.
        cause: io::Error,
    },
    /// A corrupt current candidate could not be removed before retry.
    RemoveCorrupt {
        /// Candidate role.
        source: ReadSource,
        /// Exact failed path.
        path: PathBuf,
        /// Underlying filesystem error.
        cause: io::Error,
    },
}

impl fmt::Display for ResilientReadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Open {
                source,
                path,
                cause,
            } => {
                write!(
                    formatter,
                    "failed to open {source:?} {}: {cause}",
                    path.display()
                )
            }
            Self::RemoveCorrupt {
                source,
                path,
                cause,
            } => {
                write!(
                    formatter,
                    "failed to remove corrupt {source:?} {}: {cause}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for ResilientReadError {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "native-package-resilient-{}-{serial}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn files(&self) -> ResilientFileSet {
            ResilientFileSet::new(
                self.0.join("main"),
                self.0.join("backup"),
                self.0.join("reserve"),
            )
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn parse_valid(mut file: File) -> Result<String, &'static str> {
        let mut value = String::new();
        file.read_to_string(&mut value).map_err(|_| "read")?;
        if let Some(value) = value.strip_prefix("valid:") {
            Ok(value.to_owned())
        } else {
            Err("invalid fixture")
        }
    }

    #[test]
    fn committed_write_syncs_main_and_reserve_and_removes_backup() {
        let temp = TestDir::new();
        let files = temp.files();
        fs::write(&files.main, "valid:old").unwrap();
        fs::write(&files.reserve_copy, "valid:old").unwrap();

        let outcome = files
            .write_with(0o640, |output| {
                output.write_all(b"valid:new")?;
                Ok(42)
            })
            .unwrap();
        assert_eq!(outcome.value, 42);
        assert!(outcome.reserve_copy_error.is_none());
        assert!(outcome.integrity_error.is_none());
        assert_eq!(fs::read(&files.main).unwrap(), b"valid:new");
        assert_eq!(fs::read(&files.reserve_copy).unwrap(), b"valid:new");
        assert!(!files.temporary_backup.exists());
        assert_eq!(
            fs::metadata(&files.main).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert_eq!(
            fs::metadata(&files.reserve_copy)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o640
        );
    }

    #[test]
    fn failed_write_removes_partial_main_and_preserves_old_backup() {
        let temp = TestDir::new();
        let files = temp.files();
        fs::write(&files.main, "valid:old").unwrap();
        fs::write(&files.reserve_copy, "valid:old").unwrap();

        let reported = std::cell::Cell::new(false);
        let error = files
            .write_with_error_reporter::<()>(0o640, |output| {
                output.write_all(b"invalid:partial")?;
                Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "serializer rejected state",
                ))
            }, |_| {
                assert_eq!(fs::read(&files.main).unwrap(), b"invalid:partial");
                assert_eq!(fs::read(&files.temporary_backup).unwrap(), b"valid:old");
                reported.set(true);
            })
            .unwrap_err();
        assert!(reported.get());
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(!files.main.exists());
        assert_eq!(fs::read(&files.temporary_backup).unwrap(), b"valid:old");

        let recovered = files.read_with(parse_valid).unwrap();
        assert_eq!(recovered.value.as_deref(), Some("old"));
        assert_eq!(recovered.source, Some(ReadSource::TemporaryBackup));
        assert!(!files.reserve_copy.exists());
    }

    #[test]
    fn readable_backup_wins_and_invalidates_newer_copies() {
        let temp = TestDir::new();
        let files = temp.files();
        fs::write(&files.main, "valid:main").unwrap();
        fs::write(&files.temporary_backup, "valid:backup").unwrap();
        fs::write(&files.reserve_copy, "valid:reserve").unwrap();

        let outcome = files.read_with(parse_valid).unwrap();
        assert_eq!(outcome.value.as_deref(), Some("backup"));
        assert_eq!(outcome.source, Some(ReadSource::TemporaryBackup));
        assert!(!files.main.exists());
        assert!(!files.reserve_copy.exists());
        assert!(files.temporary_backup.exists());
    }

    #[test]
    fn corrupt_main_is_removed_before_reserve_fallback() {
        let temp = TestDir::new();
        let files = temp.files();
        fs::write(&files.main, "corrupt").unwrap();
        fs::write(&files.reserve_copy, "valid:reserve").unwrap();

        let outcome = files.read_with(parse_valid).unwrap();
        assert_eq!(outcome.value.as_deref(), Some("reserve"));
        assert_eq!(outcome.source, Some(ReadSource::ReserveCopy));
        assert_eq!(outcome.discarded.len(), 1);
        assert_eq!(outcome.discarded[0].source, ReadSource::Main);
        assert!(!files.main.exists());
    }

    #[test]
    fn corrupt_readable_backup_discards_all_newer_copies_like_aosp() {
        let temp = TestDir::new();
        let files = temp.files();
        fs::write(&files.main, "valid:main").unwrap();
        fs::write(&files.temporary_backup, "corrupt").unwrap();
        fs::write(&files.reserve_copy, "valid:reserve").unwrap();

        let outcome = files.read_with(parse_valid).unwrap();
        assert!(outcome.value.is_none());
        assert_eq!(outcome.discarded.len(), 1);
        assert_eq!(outcome.discarded[0].source, ReadSource::TemporaryBackup);
        assert!(!files.main.exists());
        assert!(!files.temporary_backup.exists());
        assert!(!files.reserve_copy.exists());
    }

    #[test]
    fn no_file_preserves_first_boot_result() {
        let temp = TestDir::new();
        let outcome = temp.files().read_with(parse_valid).unwrap();
        assert!(outcome.value.is_none());
        assert!(outcome.source.is_none());
        assert!(outcome.discarded.is_empty());
    }
}

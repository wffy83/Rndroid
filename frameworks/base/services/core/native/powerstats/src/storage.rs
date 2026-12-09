// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! PowerStatsDataStorage's original DataElement/DataReader/DataRewriter, paired with FileRotator.
//! DataStorage uses its original shared ReentrantLock across I/O, callbacks and Slog catch.
//! Logger construction and sampling use these stores; final service/incident wiring is pending.

#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_file_path_client::FilePath;
use native_framework::native_file_rotator::{CallbackError, Error, FileRotator, Input, Output, Reader, Rewriter};
#[cfg(target_os = "android")]
use native_framework::native_reentrant_lock::{LockError, ReentrantLock};
#[cfg(not(target_os = "android"))]
use native_reentrant_lock::{LockError, ReentrantLock};
use native_throwable_text_abi::Description;
use std::convert::Infallible;

pub const ROTATE_AGE_MILLIS: i64 = 4 * 60 * 60 * 1000;
pub const DELETE_AGE_MILLIS: i64 = 48 * 60 * 60 * 1000;

/// Retained source errors, before the original owner's later logging/IOException boundary.
pub enum RecordError<E> {
    HeaderRead {
        actual: i32,
    },
    InvalidSize {
        length: i32,
    },
    PayloadRead {
        expected: i32,
        actual: i32,
    },
    /// Original DataRewriter new byte[in.available()] failure, not IOException.
    NegativeArraySize(i32),
    Lock(LockError),
    /// Original substring(0, -1) when a filename without a version separator is inspected.
    FilenameBounds,
    /// Original mFileRotator dereference after the constructor's directory-failure/WTF branch.
    NullRotator,
    /// DataElementReadCallback has no declared checked exception.
    Callback(E),
}
impl<E: CallbackError> CallbackError for RecordError<E> {
    fn is_io(&self) -> bool {
        matches!(
            self,
            Self::HeaderRead { .. } | Self::InvalidSize { .. } | Self::PayloadRead { .. }
        )
    }
    fn description(&self) -> Description {
        let message = match self {
            Self::HeaderRead { actual } => format!("Did not read 4 bytes ({actual})"),
            Self::InvalidSize { length } => format!("DataElement size is invalid: {length}"),
            Self::PayloadRead { expected, actual } => {
                format!("Invalid bytes read, expected: {expected}, actual: {actual}")
            }
            Self::Callback(e) => return e.description(),
            // These unchecked read/constructor/lock failures are not wrapped by writeFile.
            _ => return Description::failed(1),
        };
        Description::utf8("java.io.IOException", Some(&message))
    }
}
pub type StorageError<E> = Error<RecordError<E>>;

/// Original per-log PowerStatsDataStorage instance. The concrete Native Logger supplies its
/// original directory/filename string constants; actual directory entries remain UTF-16 File
/// values, not UTF-8-only filesystem scans. No injected lock, clock, logger or central storage.
pub struct DataStorage {
    lock: ReentrantLock,
    directory: FilePath,
    filename: Vec<u16>,
    rotator: Option<FileRotator>,
}
impl DataStorage {
    pub fn new(directory: &str, filename: &str) -> Result<Self, StorageError<Infallible>> {
        let lock = ReentrantLock::new();
        let directory = FilePath::new(Some(&directory.to_utf16_vec()))?;
        let filename = filename.to_utf16_vec();
        if !directory.exists()? && !directory.mkdirs()? {
            // This concrete Native constructor accepts the original Logger's UTF-8 string
            // constants. Normalization cannot introduce unpaired surrogates; no lossy fallback.
            let path =
                String::from_utf16(directory.as_utf16()).expect("UTF-8 constructor pathname");
            native_framework::native_log_wtf::wtf(
                native_framework::native_log_wtf::SYSTEM,
                "PowerStatsDataStorage",
                &format!("mDataStorageDir does not exist: {path}"),
                None,
            );
            return Ok(Self {
                lock,
                directory,
                filename,
                rotator: None,
            });
        }
        let files = directory.list_files()?.ok_or(Error::DirectoryListNull)?;
        for file in files {
            // The original versionDot/substring is inside the loop, after listFiles completed.
            let dot = filename
                .iter()
                .rposition(|&c| c == 46)
                .ok_or(Error::Callback(RecordError::FilenameBounds))?;
            if file.name().starts_with(&filename[..dot]) && !file.name().starts_with(&filename) {
                let _ = file.delete()?;
            }
        }
        let rotator = FileRotator::new(
            directory.clone(),
            filename.clone(),
            ROTATE_AGE_MILLIS,
            DELETE_AGE_MILLIS,
        )?;
        Ok(Self {
            lock,
            directory,
            filename,
            rotator: Some(rotator),
        })
    }
    pub fn write(&self, data: Option<&[u8]>) -> Result<(), StorageError<Infallible>> {
        let data = match data {
            Some(data) if !data.is_empty() => data,
            _ => return Ok(()),
        };
        let _guard = self
            .lock
            .lock()
            .map_err(|e| Error::Callback(RecordError::Lock(e)))?;
        let now = native_system_time::current_time_millis();
        // Original DataElement and serialized bytes are constructed before dereferencing rotator.
        let mut rewriter = DataRewriter::new(data)?;
        let rotator = self
            .rotator
            .as_ref()
            .ok_or(Error::Callback(RecordError::NullRotator))?;
        let result = rotator
            .rewrite_active(&mut rewriter, now)
            .and_then(|()| rotator.maybe_rotate(now));
        match result {
            Err(error) if error.is_io() => {
                let text = error.description().text();
                if text.code != 0 {
                    return Err(Error::Diagnostic(text.code));
                }
                let mut message = Vec::new();
                let prefix = "Failed to write to on-device storage: ";
                let reserve = message.try_reserve_exact(prefix.len().saturating_add(text.length));
                if reserve.is_ok() {
                    message.extend(prefix.encode_utf16());
                    unsafe {
                        message
                            .extend_from_slice(std::slice::from_raw_parts(text.units, text.length));
                    }
                }
                unsafe {
                    native_throwable_text_abi::native_throwable_text_release(text);
                }
                reserve?;
                let tag: Vec<u16> = "PowerStatsDataStorage".to_utf16_vec();
                // Slog.e(String) => Log.println_native(SYSTEM, ERROR); no line splitting.
                let _ = native_framework::native_log_println::println_buffer(3, 6, &tag, &message);
                Ok(())
            }
            result => result,
        }
        // Guard retains the original lock through the catch/log and all error exits.
    }
    pub fn read<E: CallbackError, F: FnMut(Vec<u8>) -> Result<(), E>>(
        &self,
        callback: &mut F,
    ) -> Result<(), StorageError<E>> {
        let _guard = self
            .lock
            .lock()
            .map_err(|e| Error::Callback(RecordError::Lock(e)))?;
        let rotator = self
            .rotator
            .as_ref()
            .ok_or(Error::Callback(RecordError::NullRotator))?;
        read_records_locked(rotator, callback)
    }
    pub fn delete_logs(&self) -> Result<(), StorageError<Infallible>> {
        let _guard = self
            .lock
            .lock()
            .map_err(|e| Error::Callback(RecordError::Lock(e)))?;
        let files = self
            .directory
            .list_files()?
            .ok_or(Error::DirectoryListNull)?;
        for file in files {
            let dot = self
                .filename
                .iter()
                .rposition(|&c| c == 46)
                .ok_or(Error::Callback(RecordError::FilenameBounds))?;
            if file.name().starts_with(&self.filename[..dot]) {
                let _ = file.delete()?;
            }
        }
        Ok(())
    }
}

/// Original writer retains the new data and the old active-file bytes for exactly this rewrite.
/// No process-wide buffer/cache and no policy-free std::fs path.
struct DataRewriter {
    active: Vec<u8>,
    new: Vec<u8>,
}
impl DataRewriter {
    fn new<E>(data: &[u8]) -> Result<Self, StorageError<E>> {
        // DataElement.toByteArray: four-byte BIG_ENDIAN length followed by unmodified payload.
        // Its MAX_DATA_ELEMENT_SIZE constraint belongs to the reader, NOT to write().
        let mut new = Vec::new();
        new.try_reserve_exact(data.len().checked_add(4).unwrap_or(usize::MAX))?;
        new.extend_from_slice(&(data.len() as i32).to_be_bytes());
        new.extend_from_slice(data);
        Ok(Self {
            active: Vec::new(),
            new,
        })
    }
}
impl<E: CallbackError> Reader<RecordError<E>> for DataRewriter {
    fn read(&mut self, input: &Input) -> Result<(), StorageError<E>> {
        let length = input.available()?;
        if length < 0 {
            return Err(Error::Callback(RecordError::NegativeArraySize(length)));
        }
        let mut active = Vec::new();
        active.try_reserve_exact(length as usize)?;
        active.resize(length as usize, 0);
        self.active = active;
        // Original code ignores the read count: short reads retain zero-filled remainder.
        // Do not silently replace with read_exact, append mode or a streaming copier.
        let _ = input.read(&mut self.active)?;
        Ok(())
    }
}
impl<E: CallbackError> Rewriter<RecordError<E>> for DataRewriter {
    fn reset(&mut self) -> Result<(), RecordError<E>> {
        Ok(())
    }
    fn should_write(&mut self) -> Result<bool, RecordError<E>> {
        Ok(true)
    }
    fn write(&mut self, output: &Output) -> Result<(), StorageError<E>> {
        output.write(&self.active)?;
        output.write(&self.new)?;
        Ok(())
    }
}
struct DataReader<'a, F> {
    callback: &'a mut F,
}
impl<E: CallbackError, F: FnMut(Vec<u8>) -> Result<(), E>> Reader<RecordError<E>>
    for DataReader<'_, F>
{
    fn read(&mut self, input: &Input) -> Result<(), StorageError<E>> {
        while input.available()? > 0 {
            let mut header = [0_u8; 4];
            let count = input.read(&mut header)?;
            if count != 4 {
                return Err(Error::Callback(RecordError::HeaderRead { actual: count }));
            }
            let length = i32::from_be_bytes(header);
            if !(0 < length && length < 32768) {
                return Err(Error::Callback(RecordError::InvalidSize { length }));
            }
            let mut data = Vec::new();
            data.try_reserve_exact(length as usize)?;
            data.resize(length as usize, 0);
            let count = input.read(&mut data)?;
            if count != length {
                return Err(Error::Callback(RecordError::PayloadRead {
                    expected: length,
                    actual: count,
                }));
            }
            (self.callback)(data).map_err(|e| Error::Callback(RecordError::Callback(e)))?;
        }
        Ok(())
    }
}

/// The original write try-body. Caller must hold DataStorage's own ReentrantLock and supply
/// System.currentTimeMillis captured inside it; caller owns the exact catch/log/finally boundary.
/// This is not the public write(null/empty) entry and must receive its original nonempty byte array.
#[cfg(test)]
pub(in crate::power_stats_service) fn rewrite_records_locked<E: CallbackError>(
    rotator: &FileRotator,
    data: &[u8],
    now: i64,
) -> Result<(), StorageError<E>> {
    let mut rewriter = DataRewriter::new(data)?;
    rotator.rewrite_active(&mut rewriter, now)?;
    rotator.maybe_rotate(now)
}
/// The original read try-body. Caller retains its ReentrantLock across every onReadDataElement.
pub(in crate::power_stats_service) fn read_records_locked<E: CallbackError, F: FnMut(Vec<u8>) -> Result<(), E>>(
    rotator: &FileRotator,
    callback: &mut F,
) -> Result<(), StorageError<E>> {
    rotator.read_matching(&mut DataReader { callback }, i64::MIN, i64::MAX)
}

#[cfg(test)]
mod tests {

    #[cfg(target_os = "android")]
    use native_framework::native_core_oj::native_core_libart;
    #[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use super::*;
    use native_file_path_client::FilePath;
    use std::{
        fs,
        path::{Path, PathBuf},
        time::{SystemTime, UNIX_EPOCH},
    };
    type Failure = StorageError<Unchecked>;
    struct Unchecked(&'static str);
    impl CallbackError for Unchecked {
        fn is_io(&self) -> bool {
            false
        }
        fn description(&self) -> Description {
            Description::utf8("java.lang.IllegalStateException", Some(self.0))
        }
    }
    struct Directory(PathBuf);
    impl Directory {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "native-powerstats-rotator-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn ok<T>(result: Result<T, Failure>) -> T {
        match result {
            Ok(value) => value,
            Err(error) => panic!("storage operation failed; IO={}", error.is_io()),
        }
    }
    fn file(path: &Path) -> FilePath {
        FilePath::new(Some(
            &path.to_str().unwrap().to_utf16_vec(),
        ))
        .unwrap()
    }
    fn rotator(path: &Path, prefix: &str) -> FileRotator {
        ok(FileRotator::new(
            file(path),
            prefix.to_utf16_vec(),
            ROTATE_AGE_MILLIS,
            DELETE_AGE_MILLIS,
        ))
    }
    fn read_all(rotator: &FileRotator) -> Vec<Vec<u8>> {
        let mut data = Vec::new();
        ok(read_records_locked(rotator, &mut |value| {
            data.push(value);
            Ok(())
        }));
        data
    }
    fn record(value: &[u8]) -> Vec<u8> {
        let mut result = (value.len() as i32).to_be_bytes().to_vec();
        result.extend_from_slice(value);
        result
    }
    struct Throws {
        read: Vec<u8>,
    }
    impl Reader<RecordError<Unchecked>> for Throws {
        fn read(&mut self, input: &Input) -> Result<(), Failure> {
            self.read.resize(input.available()? as usize, 0);
            input.read(&mut self.read)?;
            Ok(())
        }
    }
    impl Rewriter<RecordError<Unchecked>> for Throws {
        fn reset(&mut self) -> Result<(), RecordError<Unchecked>> {
            Ok(())
        }
        fn should_write(&mut self) -> Result<bool, RecordError<Unchecked>> {
            Ok(true)
        }
        fn write(&mut self, output: &Output) -> Result<(), Failure> {
            output.write(b"partial")?;
            Err(Error::Callback(RecordError::Callback(Unchecked("yikes"))))
        }
    }
    // Existing storage/record regression using actual shared streams and filesystem DSOs.
    // Full original FileRotatorTest is in core/native/file_rotator/tests/.
    // No fake I/O implementation, new general runner, lock or service readiness claim.
    #[test]
    fn aosp_rotator_recovery_and_powerstats_records() {
        native_core_libart::native_close_guard::set_enabled(false);
        let directory = Directory::new();
        let base = directory.0.join("nested/data");
        let before_fds = fs::read_dir("/proc/self/fd").unwrap().count();
        let prefix = "log.powerstats.meter.0";
        let rotation = rotator(&base, prefix); // Executes the actual File.mkdirs recursion.
        let now = 1000;
        ok(rewrite_records_locked(&rotation, b"foo", now));
        ok(rewrite_records_locked(&rotation, b"bar", now + 1));
        assert_eq!(read_all(&rotation), [b"foo".to_vec(), b"bar".to_vec()]);
        let active = base.join(format!("{prefix}.{now}-"));
        let original = fs::read(&active).unwrap();
        let mut writer = Throws { read: Vec::new() };
        let error = rotation.rewrite_active(&mut writer, now + 2).unwrap_err();
        assert!(matches!(error, Error::WrappedIo { .. }));
        let text = error.description().text();
        assert_eq!(text.code, 0);
        unsafe {
            assert_eq!(
                String::from_utf16(std::slice::from_raw_parts(text.units, text.length)).unwrap(),
                "java.io.IOException: yikes"
            ); // getMessage, not the cause's class-prefixed toString
            native_throwable_text_abi::native_throwable_text_release(text);
        }
        assert_eq!(writer.read, original);
        assert_eq!(fs::read(&active).unwrap(), original);
        assert!(!base.join(format!("{prefix}.{now}-.backup")).exists());
        // New-file failure removes both partial data and .no_backup marker.
        let empty = rotator(&base, "new");
        assert!(empty.rewrite_active(&mut writer, now).unwrap_err().is_io());
        assert!(!base.join("new.1000-").exists());
        assert!(!base.join("new.1000-.no_backup").exists());

        let rotated_at = now + ROTATE_AGE_MILLIS;
        ok(rotation.maybe_rotate(rotated_at));
        let closed = base.join(format!("{prefix}.{now}-{rotated_at}"));
        assert!(closed.exists());
        assert!(!active.exists());
        ok(rewrite_records_locked(&rotation, b"later", rotated_at + 1));
        ok(rotation.maybe_rotate(rotated_at + DELETE_AGE_MILLIS));
        assert!(!closed.exists());
        assert_eq!(read_all(&rotation), [b"later".to_vec()]); // just-rotated file is not deleted

        // Original testRecoverAtomic: backup wins, no-backup data and marker disappear.
        fs::write(base.join("restore.1024-2048"), record(b"foo")).unwrap();
        fs::write(base.join("restore.1024-2048.backup"), record(b"bar")).unwrap();
        fs::write(base.join("restore.2048-4096"), record(b"baz")).unwrap();
        fs::write(base.join("restore.2048-4096.no_backup"), []).unwrap();
        let restored = rotator(&base, "restore");
        assert_eq!(read_all(&restored), [b"bar".to_vec()]);
        assert!(!base.join("restore.2048-4096").exists());
        for name in [
            "restore",
            "restore...",
            "restore.-",
            "restore.---",
            "restore.a-b",
        ] {
            fs::write(base.join(name), []).unwrap();
        }
        assert_eq!(read_all(&restored), [b"bar".to_vec()]);
        // Long's real UTF-16 decimal acceptance and signed bounds are needed for directory input.
        fs::write(base.join("unicode.١٠٠-٢٠٠"), record(b"digits")).unwrap();
        fs::write(
            base.join("unicode.-9223372036854775808-"),
            record(b"minimum"),
        )
        .unwrap();
        fs::write(
            base.join("unicode.9223372036854775808-"),
            record(b"overflow"),
        )
        .unwrap();
        let unicode = rotator(&base, "unicode");
        let mut values = read_all(&unicode);
        values.sort();
        assert_eq!(values, [b"digits".to_vec(), b"minimum".to_vec()]);

        let invalid = rotator(&base, "invalid");
        let bad_file = base.join("invalid.1-");
        for bytes in [
            vec![0, 0, 0],
            0_i32.to_be_bytes().to_vec(),
            32768_i32.to_be_bytes().to_vec(),
            vec![0, 0, 0, 3, b'x'],
        ] {
            fs::write(&bad_file, bytes).unwrap();
            let result = read_records_locked(&invalid, &mut |_| Ok::<(), Unchecked>(()));
            assert!(result.unwrap_err().is_io());
        }
        fs::remove_file(&bad_file).unwrap();
        // write does NOT enforce the reader's <32768 limit.
        ok(rewrite_records_locked(&invalid, &vec![b'x'; 32768], 1));
        assert_eq!(fs::metadata(&bad_file).unwrap().len(), 32772);
        assert!(
            read_records_locked(&invalid, &mut |_| Ok::<(), Unchecked>(()))
                .unwrap_err()
                .is_io()
        );
        // A consumer callback failure retains its unchecked category, without rewrapping on read.
        let error =
            read_records_locked(&restored, &mut |_| Err(Unchecked("callback"))).unwrap_err();
        assert!(!error.is_io());
        assert_eq!(fs::read_dir("/proc/self/fd").unwrap().count(), before_fds);
        original_storage_lock_reentry_interrupt_and_version_cleanup();
        original_storage_write_and_io_catch();
    }

    fn original_storage_write_and_io_catch() {
        use std::{ffi::CStr, os::raw::c_char, sync::Mutex};
        #[repr(C)]
        struct LogMessage {
            size: usize,
            buffer: i32,
            priority: i32,
            tag: *const c_char,
            file: *const c_char,
            line: u32,
            message: *const c_char,
        }
        static LOGS: Mutex<Vec<(i32, i32, Vec<u8>, Vec<u8>)>> = Mutex::new(Vec::new());
        unsafe extern "C" fn receive(message: *const LogMessage) {
            let m = &*message;
            LOGS.lock().unwrap().push((
                m.buffer,
                m.priority,
                CStr::from_ptr(m.tag).to_bytes().to_vec(),
                CStr::from_ptr(m.message).to_bytes().to_vec(),
            ));
        }
        extern "C" {
            fn __android_log_set_logger(logger: unsafe extern "C" fn(*const LogMessage));
            fn __android_log_stderr_logger(message: *const LogMessage);
        }
        struct RestoreLogger;
        impl Drop for RestoreLogger {
            fn drop(&mut self) {
                unsafe {
                    __android_log_set_logger(__android_log_stderr_logger);
                }
            }
        }
        let directory = Directory::new();
        let path = directory.0.join("written\n数据");
        let storage = DataStorage::new(path.to_str().unwrap(), "meter.0")
            .unwrap_or_else(|_| panic!("storage constructor"));
        assert!(storage.write(None).is_ok());
        assert!(storage.write(Some(&[])).is_ok());
        assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
        let before = native_system_time::current_time_millis();
        assert!(storage.write(Some(b"first")).is_ok());
        assert!(storage.write(Some(b"second")).is_ok());
        let after = native_system_time::current_time_millis();
        let names: Vec<_> = fs::read_dir(&path)
            .unwrap()
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect();
        for name in names {
            let timestamp: i64 = name
                .strip_prefix("meter.0.")
                .unwrap()
                .strip_suffix('-')
                .unwrap()
                .parse()
                .unwrap();
            assert!((before..=after).contains(&timestamp));
        }
        let mut values = Vec::new();
        assert!(storage
            .read(&mut |value| {
                values.push(value);
                Ok::<(), Infallible>(())
            })
            .is_ok());
        assert_eq!(values, [b"first".to_vec(), b"second".to_vec()]);
        assert!(storage.delete_logs().is_ok());

        // Real open EISDIR, no fake stream. Slog remains inside the original write lock.
        let invalid = path.join("meter.0.0-");
        fs::create_dir(&invalid).unwrap();
        let before_fds = fs::read_dir("/proc/self/fd").unwrap().count();
        unsafe {
            __android_log_set_logger(receive);
        }
        let logger = RestoreLogger;
        assert!(storage.write(Some(b"not-written")).is_ok()); // original IOException is logged
        drop(logger);
        let logs = std::mem::take(&mut *LOGS.lock().unwrap());
        assert_eq!(logs.len(), 1); // embedded newline remains in this single record
        assert_eq!((logs[0].0, logs[0].1), (3, 6));
        assert_eq!(logs[0].2, b"PowerStatsDataStorage");
        let message = std::str::from_utf8(&logs[0].3).unwrap();
        assert!(message
            .starts_with("Failed to write to on-device storage: java.io.FileNotFoundException: "));
        assert!(message.contains(invalid.to_str().unwrap()));
        assert!(message.contains("EISDIR"));
        assert!(!message.ends_with('\n'));
        fs::remove_dir(&invalid).unwrap();
        assert!(storage.write(Some(b"recovered")).is_ok());
        assert_eq!(fs::read_dir("/proc/self/fd").unwrap().count(), before_fds);
        assert!(storage.delete_logs().is_ok());
        fs::remove_dir(&path).unwrap();
        assert!(storage.write(None).is_ok()); // still returns before any lock or file access
        assert!(matches!(
            storage.write(Some(b"missing")),
            Err(Error::DirectoryListNull)
        ));
        fs::create_dir(&path).unwrap();
        assert!(storage.write(Some(b"after-unchecked")).is_ok()); // finally unlock also on non-IO

        // Real original Process owner: non-positive no-op and positive log-before-signal,
        // including ignored kernel failure. Signal 0 makes the guard probes non-destructive.
        // The ONLY SIGKILL target is this test's own live child, obtained from Child::id.
        {
            use std::os::unix::process::ExitStatusExt;
            use std::process::{Child, Command, Stdio};
            struct OwnedChild(Child);
            impl Drop for OwnedChild {
                fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
            }
            let mut child = OwnedChild(Command::new("/bin/cat")
                .stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap());
            let pid = i32::try_from(child.0.id()).unwrap();
            assert!(pid > 0 && child.0.try_wait().unwrap().is_none());
            unsafe { __android_log_set_logger(receive); }
            let logger = RestoreLogger;
            native_process_signal_client::send_signal(0, 0);
            native_process_signal_client::send_signal(-1, 0);
            native_process_signal_client::send_signal(pid, 0);
            native_process_signal_client::send_signal(i32::MAX, 0);
            native_process_signal_client::kill_process(pid);
            drop(logger);
            assert_eq!(child.0.wait().unwrap().signal(), Some(9));
            let logs = std::mem::take(&mut *LOGS.lock().unwrap());
            assert_eq!(logs.len(), 3);
            assert!(logs.iter().all(|r| (r.0, r.1, r.2.as_slice()) == (0, 4, b"Process")));
            for (record, (target, signal)) in logs.iter().zip([(pid, 0), (i32::MAX, 0), (pid, 9)]) {
                assert_eq!(record.3, format!("Sending signal. PID: {target} SIG: {signal}").as_bytes());
            }
        }
    }

    // Same P0 entry: serialize against the original whole-process FD-count fixture above.
    fn original_storage_lock_reentry_interrupt_and_version_cleanup() {
        use native_thread_client::{interrupted, Thread};
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            mpsc, Arc,
        };
        use std::time::{Duration, Instant};
        native_core_libart::native_close_guard::set_enabled(false);
        let lock = ReentrantLock::new();
        let first = lock.lock().unwrap();
        let second = lock.lock().unwrap();
        let worker_lock = lock.clone();
        let (thread_sender, thread_receiver) = mpsc::channel();
        let (done_sender, done_receiver) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let current = Thread::current();
            thread_sender.send(current.clone()).unwrap();
            let _guard = worker_lock.lock().unwrap();
            assert!(current.is_interrupted());
            let _nested = worker_lock.lock().unwrap();
            assert!(current.is_interrupted());
            assert!(interrupted());
            done_sender.send(()).unwrap();
        });
        let current = thread_receiver
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while current.park_blocker() == 0 {
            assert!(
                Instant::now() < deadline,
                "worker never reached original AQS park"
            );
            std::thread::yield_now();
        }
        let failure = current.interrupt();
        assert!(failure.payload.is_null());
        assert!(done_receiver.try_recv().is_err());
        drop(second);
        assert!(done_receiver.try_recv().is_err()); // one original hold remains
        drop(first);
        done_receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        worker.join().unwrap();
        assert_eq!(current.park_blocker(), 0);

        // Reuse this shared-lock P0 fixture for the new AQS branches. Source samples:
        // JSR166 ReentrantLockTest lockInterruptibly/await interruption and await lock count.
        // This remains a host C-ABI check, not a real pool/PC or Thread.start acceptance test.
        use native_reentrant_lock::{ConditionError, InterruptibleLockError};
        let wait_park = |thread: &Thread| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while thread.park_blocker() == 0 {
                assert!(Instant::now() < deadline, "AQS waiter failed to park");
                std::thread::yield_now();
            }
        };
        let self_thread = Thread::current();
        let held = lock.lock().unwrap();
        assert!(self_thread.interrupt().payload.is_null());
        assert!(matches!(lock.lock_interruptibly(), Err(InterruptibleLockError::Interrupted)));
        assert!(!self_thread.is_interrupted());
        drop(held);

        // Cancellation must unlink a predecessor and leave its successor able to acquire.
        let held = lock.lock().unwrap();
        let mut queued = Vec::new();
        for cancelled in [true, false] {
            let worker_lock = lock.clone();
            let (sender, receiver) = mpsc::channel();
            let (done, finished) = mpsc::channel();
            let worker = std::thread::spawn(move || {
                let current = Thread::current();
                sender.send(current.clone()).unwrap();
                match worker_lock.lock_interruptibly() {
                    Err(InterruptibleLockError::Interrupted) => assert!(cancelled),
                    Ok(_guard) => assert!(!cancelled),
                    _ => panic!("unexpected lock outcome"),
                }
                assert!(!current.is_interrupted());
                done.send(()).unwrap();
            });
            let thread = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
            wait_park(&thread);
            queued.push((thread, worker, finished));
        }
        assert!(queued[0].0.interrupt().payload.is_null());
        queued[0].2.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(queued[1].2.try_recv().is_err());
        drop(held);
        queued[1].2.recv_timeout(Duration::from_secs(5)).unwrap();
        for (thread, worker, _) in queued {
            worker.join().unwrap();
            assert_eq!(thread.park_blocker(), 0);
        }

        let condition = lock.new_condition();
        assert_eq!(condition.signal(), Err(ConditionError::IllegalMonitorState));
        assert_eq!(unsafe { condition.await_ordinary() }, Err(ConditionError::IllegalMonitorState));
        assert!(self_thread.interrupt().payload.is_null());
        // Entry interruption wins over missing ownership and consumes status.
        assert_eq!(unsafe { condition.await_ordinary() }, Err(ConditionError::Interrupted));
        assert!(!self_thread.is_interrupted());
        // 0: ordinary signal, 1: interrupt before signal, 2: interrupt after signal transfer.
        for mode in 0..3 {
            let worker_lock = lock.clone();
            let worker_condition = condition.clone();
            let (sender, receiver) = mpsc::channel();
            let (done, finished) = mpsc::channel();
            let worker = std::thread::spawn(move || {
                let first = worker_lock.lock().unwrap();
                let second = worker_lock.lock().unwrap();
                let current = Thread::current();
                sender.send(current).unwrap();
                let result = unsafe { worker_condition.await_ordinary() };
                assert_eq!(result, if mode == 1 { Err(ConditionError::Interrupted) } else { Ok(()) });
                assert_eq!(interrupted(), mode == 2);
                drop(second);
                // If await restored only one hold, this ownership-checked signal fails.
                worker_condition.signal().unwrap();
                drop(first);
                done.send(()).unwrap();
            });
            let current = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
            wait_park(&current);
            let held = lock.lock().unwrap(); // await released both original holds
            match mode {
                0 => condition.signal().unwrap(),
                1 => assert!(current.interrupt().payload.is_null()),
                2 => {
                    condition.signal().unwrap(); // owns the COND transition before interrupt
                    assert!(current.interrupt().payload.is_null());
                }
                _ => unreachable!(),
            }
            assert!(finished.try_recv().is_err()); // reacquire cannot finish before unlock
            drop(held);
            finished.recv_timeout(Duration::from_secs(5)).unwrap();
            worker.join().unwrap();
            assert_eq!(current.park_blocker(), 0);
        }

        // Original termination.signalAll must transfer every waiter; each still reacquires
        // all holds before returning. Reuse the same fixture/Condition, without a new runner.
        assert_eq!(condition.signal_all(), Err(ConditionError::IllegalMonitorState));
        let mut broadcast_workers = Vec::new();
        for _ in 0..3 {
            let worker_lock = lock.clone();
            let worker_condition = condition.clone();
            let (sender, receiver) = mpsc::channel();
            let (done, finished) = mpsc::channel();
            let worker = std::thread::spawn(move || {
                let first = worker_lock.lock().unwrap();
                let second = worker_lock.lock().unwrap();
                sender.send(Thread::current()).unwrap();
                unsafe { worker_condition.await_ordinary() }.unwrap();
                drop(second);
                drop(first);
                done.send(()).unwrap();
            });
            let thread = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
            wait_park(&thread);
            broadcast_workers.push((worker, finished));
        }
        let held = lock.lock().unwrap();
        condition.signal_all().unwrap();
        for (_, finished) in &broadcast_workers { assert!(finished.try_recv().is_err()); }
        drop(held);
        for (worker, finished) in broadcast_workers {
            finished.recv_timeout(Duration::from_secs(5)).unwrap();
            worker.join().unwrap();
        }

        // Same existing P0 entry, now through LinkedBlockingQueue -> two shared locks.
        // JSR166 LinkedBlockingQueueTest.testTake/testBlockingTake are the source samples.
        use native_linked_blocking_queue::{LinkedBlockingQueue, TakeError};
        let queue = LinkedBlockingQueue::new();
        for value in 0..8 { queue.offer(value).unwrap(); }
        assert_eq!(queue.size(), 8);
        assert!(self_thread.interrupt().payload.is_null());
        assert_eq!(unsafe { queue.take_ordinary() }, Err(TakeError::Interrupted));
        assert_eq!(queue.size(), 8); // entry interrupt cannot consume an already present value
        for value in 0..8 { assert_eq!(unsafe { queue.take_ordinary() }, Ok(value)); }
        assert_eq!(queue.size(), 0);
        let (sender, receiver) = mpsc::channel();
        let (done, finished) = mpsc::channel();
        let worker_queue = queue.clone();
        let worker = std::thread::spawn(move || {
            sender.send(Thread::current()).unwrap();
            assert_eq!(unsafe { worker_queue.take_ordinary() }, Err(TakeError::Interrupted));
            done.send(()).unwrap();
            assert_eq!(unsafe { worker_queue.take_ordinary() }, Ok(91));
            done.send(()).unwrap();
        });
        let current = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        wait_park(&current);
        assert!(current.interrupt().payload.is_null());
        finished.recv_timeout(Duration::from_secs(5)).unwrap();
        queue.offer(91).unwrap();
        finished.recv_timeout(Duration::from_secs(5)).unwrap();
        worker.join().unwrap();
        assert_eq!(queue.size(), 0);

        // Two-lock concurrent publication/reclamation and FIFO on a single consumer.
        let worker_queue = queue.clone();
        let (done, finished) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            for value in 0..400 { assert_eq!(unsafe { worker_queue.take_ordinary() }, Ok(value)); }
            done.send(()).unwrap();
        });
        for value in 0..400 { queue.offer(value).unwrap(); }
        finished.recv_timeout(Duration::from_secs(5)).unwrap();
        worker.join().unwrap();
        assert_eq!(queue.size(), 0);
        #[derive(Debug)]
        struct Released(Arc<AtomicUsize>);
        impl Drop for Released {
            fn drop(&mut self) { self.0.fetch_add(1, Ordering::SeqCst); }
        }
        let released = Arc::new(AtomicUsize::new(0));
        let dropping = LinkedBlockingQueue::new();
        for _ in 0..3 { dropping.offer(Released(released.clone())).unwrap(); }
        drop(unsafe { dropping.take_ordinary() }.unwrap());
        assert_eq!(released.load(Ordering::SeqCst), 1);
        drop(dropping);
        assert_eq!(released.load(Ordering::SeqCst), 3);

        // ThreadPoolExecutor.execute rollback removes by Runnable object identity, not value
        // equality, and removes only the first occurrence. Exercise interior/tail relinking.
        let references = LinkedBlockingQueue::new();
        let first = Arc::new(17);
        let equal_value = Arc::new(17);
        let last = Arc::new(29);
        references.offer(first.clone()).unwrap();
        references.offer(equal_value.clone()).unwrap();
        references.offer(first.clone()).unwrap();
        references.offer(last.clone()).unwrap();
        assert!(!references.remove_same_reference(&Arc::new(17)).unwrap());
        assert!(references.remove_same_reference(&first).unwrap());
        assert_eq!(references.size(), 3);
        assert!(references.remove_same_reference(&last).unwrap());
        references.offer(last.clone()).unwrap(); // original last was repaired after unlink
        let mut drained = vec![Arc::new(3)];
        assert_eq!(references.drain_to(&mut drained).unwrap(), 3);
        assert_eq!(references.size(), 0);
        assert_eq!(*drained[0], 3);
        assert!(Arc::ptr_eq(&drained[1], &equal_value));
        assert!(Arc::ptr_eq(&drained[2], &first));
        assert!(Arc::ptr_eq(&drained[3], &last));
        assert_eq!(references.drain_to(&mut drained).unwrap(), 0);
        assert!(!references.remove_same_reference(&first).unwrap());
        references.offer(first.clone()).unwrap();
        assert!(references.remove_same_reference(&first).unwrap()); // singleton head/last repair
        references.offer(last.clone()).unwrap();
        assert!(Arc::ptr_eq(&unsafe { references.take_ordinary() }.unwrap(), &last));
        drop(drained);
        assert_eq!(Arc::strong_count(&first), 1);
        assert_eq!(Arc::strong_count(&equal_value), 1);
        assert_eq!(Arc::strong_count(&last), 1);

        // Native Thread.start is exercised on the existing OS thread; Java group
        // construction/attachment and group-membership assertions are retired.
        let name = "original-start-failure".to_utf16_vec();
        // On this 64-bit Host, the resolved request is above the userspace address range;
        // pthread_create fails immediately, without allocating a large physical stack. There
        // is no test-only creation hook, resource-limit mutation, mock errno or error producer.
        let failed_thread = unsafe { Thread::create_named(&name, i64::MAX, None) }.unwrap();
        for _ in 0..2 {
            let started = unsafe { failed_thread.start() };
            assert_eq!(started.code, 5);
            assert_ne!(started.native_error, 0);
            assert!(started.native_stack_size > i64::MAX as u64);
            assert!(!failed_thread.started());
            assert!(!failed_thread.is_alive());
            let trace = native_thread_client::start_failure_trace(&started).unwrap();
            let info = trace.info();
            assert!(info.count > 0);
            let pcs = (0..info.count).map(|i| trace.frame(i).unwrap().pc).collect::<Vec<_>>();
            assert!((0..info.count).any(|i| {
                trace.frame(i).unwrap().function == b"native_thread_peer_start"
            }), "capture must retain the actual native creation frame");
            let retained = started.clone();
            drop(started);
            let retained_trace = native_thread_client::start_failure_trace(&retained).unwrap();
            let retained_info = retained_trace.info();
            assert_eq!((retained_info.count, retained_info.error, retained_info.error_address),
                (info.count, info.error, info.error_address));
            assert_eq!((0..info.count).map(|i| retained_trace.frame(i).unwrap().pc)
                .collect::<Vec<_>>(), pcs); // immutable original capture, not readout-time recapture
            let description = native_thread_client::start_failure_description(&retained);
            assert_eq!(description.code(), 0);
            let text = description.text();
            assert_eq!(text.code, 0);
            let message = String::from_utf16(unsafe {
                std::slice::from_raw_parts(text.units, text.length)
            }).unwrap();
            unsafe { native_throwable_text_abi::native_throwable_text_release(text); }
            assert!(message.starts_with("java.lang.OutOfMemoryError: pthread_create (8589934592GB stack) failed: "));
        }
        // A target-less successful Thread runs no application callback in this Host fixture.
        let thread = unsafe { Thread::create_named(&name, 0, None) }.unwrap();
        let started = unsafe { thread.start() };
        assert_eq!(started.code, 0);
        assert!(native_thread_client::start_failure_trace(&started).is_none());
        assert!(started.native_stack_size >= 1024 * 1024);
        thread.join().unwrap();
        assert!(thread.started());
        assert!(!thread.is_alive());

        let active = Arc::new(AtomicUsize::new(0));
        let count = Arc::new(AtomicUsize::new(0));
        let mut workers = Vec::new();
        for _ in 0..4 {
            let lock = lock.clone();
            let active = active.clone();
            let count = count.clone();
            workers.push(std::thread::spawn(move || {
                for _ in 0..100 {
                    let _guard = lock.lock().unwrap();
                    assert_eq!(active.fetch_add(1, Ordering::SeqCst), 0);
                    let _nested = lock.lock().unwrap();
                    count.store(count.load(Ordering::SeqCst) + 1, Ordering::SeqCst);
                    assert_eq!(active.fetch_sub(1, Ordering::SeqCst), 1);
                }
            }));
        }
        for worker in workers {
            worker.join().unwrap();
        }
        assert_eq!(count.load(Ordering::SeqCst), 400);

        let directory = Directory::new();
        fs::write(
            directory.0.join("log.powerstats.meter.9.1-"),
            record(b"old"),
        )
        .unwrap();
        fs::write(
            directory.0.join("log.powerstats.meter.0.1-"),
            record(b"current"),
        )
        .unwrap();
        fs::write(
            directory.0.join("log.powerstats.meter.01.1-"),
            record(b"prefix-version"),
        )
        .unwrap();
        fs::write(
            directory.0.join("log.powerstats.model.0.1-"),
            record(b"other-log"),
        )
        .unwrap();
        let storage = DataStorage::new(directory.0.to_str().unwrap(), "log.powerstats.meter.0")
            .unwrap_or_else(|_| panic!("DataStorage constructor failed"));
        assert!(!directory.0.join("log.powerstats.meter.9.1-").exists());
        assert!(directory.0.join("log.powerstats.meter.01.1-").exists());
        let mut calls = 0;
        storage
            .read(&mut |bytes| {
                assert_eq!(bytes, b"current");
                calls += 1;
                storage
                    .read(&mut |nested| {
                        assert_eq!(nested, b"current");
                        Ok::<(), Infallible>(())
                    })
                    .unwrap_or_else(|_| panic!("original reentrant read failed"));
                Ok::<(), Infallible>(())
            })
            .unwrap_or_else(|_| panic!("DataStorage read failed"));
        assert_eq!(calls, 1);
        assert!(storage
            .read(&mut |_| Err(Unchecked("original callback failure")))
            .is_err());
        storage
            .delete_logs()
            .unwrap_or_else(|_| panic!("delete after failed callback stayed locked"));
        assert!(!directory.0.join("log.powerstats.meter.0.1-").exists());
        assert!(!directory.0.join("log.powerstats.meter.01.1-").exists());
        assert!(directory.0.join("log.powerstats.model.0.1-").exists());
    }
}

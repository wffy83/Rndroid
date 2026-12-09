// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original service-permission RuntimePermissionsPersistence factory and implementation.
//! Package Settings owns its locks, snapshots and queues; this owner performs only the
//! synchronous original file operations on the caller's thread.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod document;
pub use document::{RuntimePermissionRecord, RuntimePermissionsDocument,
    RuntimePermissionsParseError, NO_VERSION, FLAG_PERMISSION_ONE_TIME};
use native_handler_runtime::CallbackFailure;
use native_file_path_client::FilePath;
#[cfg(target_os = "android")]
use native_framework::native_atomic_file::open_atomic_read;
#[cfg(not(target_os = "android"))]
use native_atomic_file::{open_atomic_read, start_atomic_write};
#[cfg(not(target_os = "android"))]
use std::fs::{self, File};
use std::{io, path::{Path, PathBuf}, sync::Arc};

/// Original synchronous Permission-module persistence interface injected into Settings.
pub trait RuntimePermissionsPersistence: Send + Sync {
    /// Original nullable readForUser; a missing primary does not consult the reserve.
    fn read_for_user(&self, user_id: u32) -> Result<Option<RuntimePermissionsDocument>, CallbackFailure>;
    /// Original void writeForUser, including caught write failures and final resource release.
    fn write_for_user(&self, document: &RuntimePermissionsDocument, user_id: u32) -> Result<(), CallbackFailure>;
    /// Original File.delete boolean failures are ignored; original thrown failures escape.
    fn delete_for_user(&self, user_id: u32) -> Result<(), CallbackFailure>;
}

/// Original RuntimePermissionsPersistenceImpl.Injector, not a new service authority.
pub trait Injector: Send + Sync {
    /// Enables fs-verity on the same original File through the Services owner.
    fn enable_fs_verity(&self, file: &FilePath) -> Result<(), CallbackFailure>;
}
struct DefaultInjector {
    file_integrity: fn(&FilePath) -> Result<(), CallbackFailure>,
}
impl Injector for DefaultInjector {
    fn enable_fs_verity(&self, file: &FilePath) -> Result<(), CallbackFailure> {
        #[cfg(target_os = "android")]
        if !native_modules_utils_build::is_at_least_u()? { return Ok(()); }
        (self.file_integrity)(file)
    }
}
struct RuntimePermissionsPersistenceImpl {
    data_misc_de: PathBuf,
    injector: Arc<dyn Injector>,
}

/// Original factory, called at PMS's Settings construction point, not at host bootstrap.
/// The supplied function is only the original Services FileIntegrity capability; the
/// original default Injector's SDK gate remains inside this Permission owner.
pub fn create_instance(data_misc_de: PathBuf,
    enable_fs_verity: fn(&FilePath) -> Result<(), CallbackFailure>)
    -> Arc<dyn RuntimePermissionsPersistence> {
    Arc::new(RuntimePermissionsPersistenceImpl { data_misc_de,
        injector: Arc::new(DefaultInjector { file_integrity: enable_fs_verity }) })
}
impl RuntimePermissionsPersistence for RuntimePermissionsPersistenceImpl {
    fn read_for_user(&self, user_id: u32) -> Result<Option<RuntimePermissionsDocument>, CallbackFailure> {
        RuntimePermissionsFiles::for_user(&self.data_misc_de, user_id).read()
    }
    fn write_for_user(&self, document: &RuntimePermissionsDocument, user_id: u32) -> Result<(), CallbackFailure> {
        RuntimePermissionsFiles::for_user(&self.data_misc_de, user_id).write(document, self.injector.as_ref())
    }
    fn delete_for_user(&self, user_id: u32) -> Result<(), CallbackFailure> {
        let files = RuntimePermissionsFiles::for_user(&self.data_misc_de, user_id);
        #[cfg(target_os = "android")]
        for path in [&files.main, &files.reserve_copy] {
            let file = FilePath::from_native_path(path).map_err(runtime_permissions_io_failure)?;
            let _ = file.delete().map_err(|error| runtime_permissions_io_failure(error.into()))?;
        }
        #[cfg(not(target_os = "android"))]
        for path in [&files.main, &files.reserve_copy] { let _ = fs::remove_file(path); }
        Ok(())
    }
}

fn runtime_permissions_io_failure(error: io::Error) -> CallbackFailure {
    if let Some(original) = error.get_ref().and_then(|source| source.downcast_ref::<CallbackFailure>()) {
        return original.clone();
    }
    #[cfg(target_os = "android")]
    {
        let error = match native_framework::native_atomic_file::into_uncaught(error) {
            Ok(original) => return unsafe { CallbackFailure::from_uncaught(original) },
            Err(error) => error,
        };
        match native_framework::native_xml::into_uncaught(error) {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(original) => CallbackFailure::new(original),
        }
    }
    #[cfg(not(target_os = "android"))]
    CallbackFailure::new(error)
}

#[cfg(target_os = "android")]
fn runtime_permissions_twr<T>(primary: Result<T, CallbackFailure>, close: Result<(), CallbackFailure>)
    -> Result<T, CallbackFailure> {
    match (primary, close) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(error), Ok(())) | (Ok(_), Err(error)) => Err(error),
        (Err(primary), Err(close)) => {
            if let Some(readout) = native_framework::native_throwable_sdk::borrowed_readout(&primary) {
                if let Some(cause) = native_framework::native_throwable_sdk::retained_cause(&close) {
                    unsafe { native_framework::native_throwable_sdk::add_suppressed(readout, cause) }?;
                    return Err(primary);
                }
            }
            // Do not invent Throwable membership/readout when either original producer is
            // opaque. Keep both real owned failures alive through the primary's final release.
            Err(primary)
        }
    }
}

#[cfg(target_os = "android")]
fn runtime_permissions_log_error(message: &str, failure: &CallbackFailure) -> Result<(), CallbackFailure> {
    let Some(readout) = native_framework::native_throwable_sdk::borrowed_readout(failure) else {
        return Err(failure.clone());
    };
    unsafe { native_framework::native_log_output::write_exception_utf16(
        native_framework::native_log_output::MAIN, 6,
        &"RuntimePermissionsPersistenceImpl".to_utf16_vec(),
        &message.to_utf16_vec(), readout) }
        .map(|_| ()).map_err(native_framework::native_throwable_sdk::callback_failure_from_print_completion)
}

#[cfg(target_os = "android")]
fn runtime_permissions_wtf(message: &str, failure: &CallbackFailure) -> Result<(), CallbackFailure> {
    let Some(cause) = native_framework::native_throwable_sdk::retained_cause(failure) else {
        return Err(failure.clone());
    };
    unsafe { native_framework::native_log_wtf::wtf_exception(native_framework::native_log_wtf::MAIN,
        "RuntimePermissionsPersistenceImpl", message, cause) }
        .map(|_| ()).map_err(|error| error.into_callback_failure())
}

/// Original Permission persistence's per-user AtomicFile and reserve-copy paths.
#[derive(Clone, Debug)]
struct RuntimePermissionsFiles {
    main: PathBuf,
    reserve_copy: PathBuf,
}

impl RuntimePermissionsFiles {
    #[cfg(test)]
    fn new(main: impl Into<PathBuf>, reserve_copy: impl Into<PathBuf>) -> Self {
        Self { main: main.into(), reserve_copy: reserve_copy.into() }
    }

    fn for_user(data_root: &Path, user_id: u32) -> Self {
        let directory = data_root
            .join(user_id.to_string())
            .join("apexdata")
            .join("com.android.permission");
        Self {
            main: directory.join("runtime-permissions.xml"),
            reserve_copy: directory.join("runtime-permissions.xml.reservecopy"),
        }
    }

    #[cfg(not(target_os = "android"))]
    fn read(&self) -> Result<Option<RuntimePermissionsDocument>, CallbackFailure> {
        let main_error = match open_atomic_read(&self.main) {
            Ok(file) => match RuntimePermissionsDocument::parse(file) {
                Ok(document) => return Ok(Some(document)),
                Err(error) => format!("parse main: {error}"),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => format!("open main: {error}"),
        };
        self.read_reserve(main_error).map(Some)
            .map_err(|message| runtime_permissions_io_failure(io::Error::other(message)))
    }

    #[cfg(target_os = "android")]
    fn read(&self) -> Result<Option<RuntimePermissionsDocument>, CallbackFailure> {
        let main = match open_atomic_read(&self.main) {
            Ok(input) => Self::read_open_document(input),
            Err(error) if native_framework::native_atomic_file::is_file_not_found(&error) => {
                native_framework::native_log_output::info(native_framework::native_log_output::MAIN,
                    "RuntimePermissionsPersistenceImpl", "runtime-permissions.xml not found");
                return Ok(None);
            }
            Err(error) => Err(runtime_permissions_io_failure(error)),
        };
        let primary = match main {
            Ok(document) => return Ok(Some(document)),
            Err(primary) if native_framework::native_throwable_sdk::is_exception(&primary) => primary,
            Err(error) => return Err(error),
        };
        runtime_permissions_wtf(&format!("Reading from reserve copy: {}", self.reserve_copy.display()), &primary)?;
        let reserve = open_atomic_read(&self.reserve_copy).map_err(runtime_permissions_io_failure)
            .and_then(Self::read_open_document);
        match reserve {
            Ok(document) => Ok(Some(document)),
            Err(reserve) if native_framework::native_throwable_sdk::is_exception(&reserve) => {
                runtime_permissions_log_error(&format!("Failed to read reserve copy: {}", self.reserve_copy.display()), &reserve)?;
                let cause = native_framework::native_throwable_sdk::retained_cause(&primary)
                    .expect("caught original Exception retains its primary");
                Err(native_framework::native_throwable_sdk::illegal_state_message_cause(
                    Some(&format!("Failed to read runtime-permissions.xml: {}", self.main.display())
                        .to_utf16_vec()), cause))
            }
            Err(error) => Err(error),
        }
    }

    #[cfg(target_os = "android")]
    fn read_open_document(input: native_framework::native_atomic_file::ScopedInput)
        -> Result<RuntimePermissionsDocument, CallbackFailure> {
        let parsed = RuntimePermissionsDocument::parse_android(&input.0);
        // The Java resource is a FileInputStream. Close precedes catch selection, and a
        // close failure is suppressed on the same primary rather than replacing its cause.
        runtime_permissions_twr(parsed, input.close().map_err(|error|
            runtime_permissions_io_failure(error.into_io())))
    }

    #[cfg(not(target_os = "android"))]
    fn write(&self, document: &RuntimePermissionsDocument, _injector: &dyn Injector) -> Result<(), CallbackFailure> {
        let _ = fs::remove_file(&self.reserve_copy);
        write_runtime_permissions_atomic(&self.main, document).map_err(runtime_permissions_io_failure)?;
        let reserve_copy_error = copy_and_sync(&self.main, &self.reserve_copy)
            .err()
            .map(|error| error.to_string());
        if let Some(error) = reserve_copy_error { log::error!("{error}"); }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn write(&self, document: &RuntimePermissionsDocument, injector: &dyn Injector) -> Result<(), CallbackFailure> {
        use native_framework::native_atomic_file::AtomicFile;
        use std::io::{BufWriter, Write};
        let reserve = native_file_path_client::FilePath::from_native_path(&self.reserve_copy)
            .map_err(runtime_permissions_io_failure)?;
        let _ = reserve.delete().map_err(|error| runtime_permissions_io_failure(error.into()))?;
        let base = native_file_path_client::FilePath::from_native_path(&self.main)
            .map_err(runtime_permissions_io_failure)?;
        let mut atomic = AtomicFile::with_logger(base, None)
            .map_err(|error| runtime_permissions_io_failure(error.into()))?;
        let mut output = None;
        let main: Result<bool, CallbackFailure> = (|| {
            let attempt = (|| {
                output = Some(atomic.start_write(0).map_err(runtime_permissions_io_failure)?);
                let mut buffer = BufWriter::with_capacity(8192,
                    output.as_mut().expect("same started output"));
                let result = document.write(&mut buffer).and_then(|()| buffer.flush());
                // Disarm BufWriter's implicit flush on failure. AtomicFile
                // must handle the original write error before closing the stream.
                let _ = buffer.into_parts();
                result.map_err(runtime_permissions_io_failure)?;
                atomic.finish_write(output.as_ref()).map_err(runtime_permissions_io_failure)
            })();
            match attempt {
                Ok(()) => Ok(true),
                Err(error) if native_framework::native_throwable_sdk::is_exception(&error) => {
                    runtime_permissions_wtf(&format!("Failed to write runtime-permissions.xml, restoring backup: {}", self.main.display()), &error)?;
                    atomic.fail_write(output.as_ref()).map_err(runtime_permissions_io_failure)?;
                    Ok(false)
                }
                Err(error) => Err(error),
            }
        })();
        // Original finally closeQuietly: a thrown unchecked close replaces even a caught
        // write/report/failWrite result. An IOException is ignored, not appended to it.
        if let Some(output) = &output {
            if let Err(error) = output.close() {
                if !error.is_io() { return Err(runtime_permissions_io_failure(error.into_io())); }
            }
        }
        if !main? { return Ok(()); }
        if let Err(error) = copy_runtime_permissions_reserve(&self.main, &self.reserve_copy) {
            if !native_framework::native_throwable_sdk::is_exception(&error) { return Err(error); }
            runtime_permissions_log_error(&format!("Failed to write reserve copy: {}", self.reserve_copy.display()), &error)?;
        }
        let protection = enable_runtime_permissions_fsverity(&self.main, injector)
            .and_then(|()| enable_runtime_permissions_fsverity(&self.reserve_copy, injector));
        if let Err(error) = protection {
            if !native_framework::native_throwable_sdk::is_exception(&error) { return Err(error); }
            runtime_permissions_log_error("Failed to verity-protect runtime-permissions", &error)?;
        }
        Ok(())
    }

    #[cfg(not(target_os = "android"))]
    fn read_reserve(&self, main_error: String) -> Result<RuntimePermissionsDocument, String> {
        let reserve = open_atomic_read(&self.reserve_copy)
            .map_err(|error| format!("{main_error}; open reserve copy: {error}"))?;
        RuntimePermissionsDocument::parse(reserve)
            .map_err(|error| format!("{main_error}; parse reserve copy: {error}"))
    }
}

#[cfg(not(target_os = "android"))]
fn write_runtime_permissions_atomic(
    base: &Path,
    document: &RuntimePermissionsDocument,
) -> io::Result<()> {
    let (mut output, new) = start_atomic_write(base)?;
    if let Err(error) = document.write(&mut output).and_then(|()| output.sync_all()) {
        let _ = output.sync_all();
        drop(output);
        let _ = fs::remove_file(new);
        return Err(error);
    }
    drop(output);
    fs::rename(new, base)
}

#[cfg(not(target_os = "android"))]
fn copy_and_sync(source: &Path, destination: &Path) -> io::Result<()> {
    let mut input = File::open(source)?;
    let mut output = File::create(destination)?;
    io::copy(&mut input, &mut output)?;
    output.sync_all()
}

#[cfg(target_os = "android")]
fn copy_runtime_permissions_reserve(source: &Path, destination: &Path) -> Result<(), CallbackFailure> {
    use native_framework::native_core_oj::native_file_input_stream as file_stream;
    use native_framework::native_core_oj::native_file_output_stream as output_stream;
    use native_framework::native_file_utils;
    fn stream_failure(error: native_file_path_client::Failure) -> CallbackFailure {
        match error.into_policy_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(original) => CallbackFailure::new(original),
        }
    }
    let source = native_file_path_client::FilePath::from_native_path(source).map_err(runtime_permissions_io_failure)?;
    let destination = native_file_path_client::FilePath::from_native_path(destination).map_err(runtime_permissions_io_failure)?;
    let input = file_stream::FileInputStream::open_file(&source).map_err(stream_failure)?;
    let primary = (|| {
        let output = output_stream::FileOutputStream::open_file(&destination).map_err(stream_failure)?;
        let primary = (|| {
            // Original argument evaluation and same descriptor objects, no reopen/dup.
            let input_descriptor = input.borrowed_descriptor();
            let output_descriptor = output.file_descriptor();
            unsafe { native_file_utils::copy_descriptors(input_descriptor, output_descriptor) }?;
            output.sync_result().map_err(stream_failure)
        })();
        runtime_permissions_twr(primary, output.close().map_err(output_stream::api_failure).map_err(stream_failure))
    })();
    runtime_permissions_twr(primary, input.close().map_err(file_stream::file_failure).map_err(stream_failure))
}

#[cfg(target_os = "android")]
fn enable_runtime_permissions_fsverity(path: &Path, injector: &dyn Injector) -> Result<(), CallbackFailure> {
    let file = native_file_path_client::FilePath::from_native_path(path).map_err(runtime_permissions_io_failure)?;
    injector.enable_fs_verity(&file)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "android")]
    use native_framework::native_atomic_file::appended_path;
    #[cfg(not(target_os = "android"))]
    use native_atomic_file::appended_path;
    use std::{fs::{self, File}, time::{SystemTime, UNIX_EPOCH}};
    struct FixtureInjector;
    impl Injector for FixtureInjector {
        fn enable_fs_verity(&self, _file: &FilePath) -> Result<(), CallbackFailure> { Ok(()) }
    }
    // Original AOSP fixture's mocked Injector: these tests do not claim fs-verity coverage.
    fn fixture() -> &'static [u8] {
        br#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>
<runtime-permissions version="10" fingerprint="build?pc_version=34">
  <package name="com.example.app">
    <permission name="android.permission.CAMERA" granted="true" flags="30" />
    <permission name="android.permission.POST_NOTIFICATIONS" granted="false" flags="100" />
  </package>
  <shared-user name="android.uid.system">
    <permission name="android.permission.DUMP" granted="true" flags="0" />
  </shared-user>
</runtime-permissions>"#
    }

    fn temporary_directory(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "native-permission-{name}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn absent_main_does_not_resurrect_reserve_copy() {
        let directory = temporary_directory("absent-main");
        let main = directory.join("runtime-permissions.xml");
        let reserve = directory.join("runtime-permissions.xml.reservecopy");
        fs::write(&reserve, fixture()).unwrap();
        let files = RuntimePermissionsFiles::new(main, reserve);
        assert!(files.read().unwrap().is_none());
        fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn malformed_main_falls_back_to_reserve_and_retains_diagnostic() {
        let directory = temporary_directory("reserve");
        let main = directory.join("runtime-permissions.xml");
        let reserve = directory.join("runtime-permissions.xml.reservecopy");
        fs::write(&main, b"<broken>").unwrap();
        fs::write(&reserve, fixture()).unwrap();
        let read = RuntimePermissionsFiles::new(main, reserve)
            .read()
            .unwrap()
            .unwrap();
        assert_eq!(read.version(), 10);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn atomic_read_recovers_legacy_backup_and_discards_stale_new_file() {
        let directory = temporary_directory("atomic-read");
        let main = directory.join("runtime-permissions.xml");
        let reserve = directory.join("runtime-permissions.xml.reservecopy");
        fs::write(&main, b"<broken>").unwrap();
        fs::write(appended_path(&main, ".bak"), fixture()).unwrap();
        fs::write(appended_path(&main, ".new"), b"<stale>").unwrap();

        let read = RuntimePermissionsFiles::new(&main, reserve)
            .read()
            .unwrap()
            .unwrap();
        assert_eq!(read.version(), 10);
        assert!(!appended_path(&main, ".bak").exists());
        assert!(!appended_path(&main, ".new").exists());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn atomic_write_commits_main_then_byte_exact_reserve_copy() {
        let directory = temporary_directory("atomic-write");
        let main = directory.join("runtime-permissions.xml");
        let reserve = directory.join("runtime-permissions.xml.reservecopy");
        let files = RuntimePermissionsFiles::new(&main, &reserve);
        let document = RuntimePermissionsDocument::parse(fixture()).unwrap();

        files.write(&document, &FixtureInjector).unwrap();
        assert_eq!(fs::read(&main).unwrap(), fs::read(&reserve).unwrap());
        assert_eq!(
            RuntimePermissionsDocument::parse(File::open(&main).unwrap()).unwrap(),
            document
        );
        assert!(!appended_path(&main, ".new").exists());
        fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn failed_atomic_start_keeps_main_but_deletes_old_reserve_first() {
        let directory = temporary_directory("atomic-failure");
        let main = directory.join("runtime-permissions.xml");
        let reserve = directory.join("runtime-permissions.xml.reservecopy");
        fs::write(&main, fixture()).unwrap();
        fs::write(&reserve, fixture()).unwrap();
        fs::create_dir(appended_path(&main, ".new")).unwrap();
        let files = RuntimePermissionsFiles::new(&main, &reserve);
        let document = RuntimePermissionsDocument::new(11, None);

        assert!(files.write(&document, &FixtureInjector).is_err());
        assert_eq!(fs::read(&main).unwrap(), fixture());
        assert!(!reserve.exists());
        fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(target_os = "android")]
    #[test]
    fn parses_live_reference_permission_apex_state_read_only() {
        let read = create_instance(PathBuf::from("/data/misc_de"), |_file| Ok(()))
            .read_for_user(0)
            .unwrap()
            .expect("reference user 0 runtime-permissions.xml");
        assert!(read.package_permissions().len() > 100);
        assert!(!read.shared_user_permissions().is_empty());
        assert!(read
            .package_permissions()
            .values()
            .flatten()
            .any(|permission| permission.name() == Some("android.permission.POST_NOTIFICATIONS")));
    }
}

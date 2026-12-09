// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Power-owned PreRebootLogger decision and wipe path.
//!
//! The active-session branch remains a mandatory Power-owned dump producer: it cannot be
//! represented by an empty session list, a successful no-op, or a direct Host Binder lookup.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_power::shutdown::PreRebootLogFailure;
use crate::native_power::shutdown_diagnostics::ShutdownPreRebootEffects;
use native_framework::native_content_settings_client::NativeAdbGlobalSettingsClient;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_environment_root::DirectoryError;
use native_file_path_client::{FilePath, OperationError};
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, PoisonError};

// The later Power-owned dump worker and this wipe path synchronize on the same original lock.
pub(in crate::native_power) static LOCK: Mutex<()> = Mutex::new(());
const TAG: &str = "PreRebootLogger";
const MAX_DUMP_TIME_MILLIS: i64 = 20_000;

#[derive(Debug)]
pub enum PreRebootError {
    Directory(DirectoryError),
    File(OperationError),
    Settings(String),
    Package(binder::Status),
    MissingPackageManager,
    MissingDumpDirectory,
    NullDirectoryListing,
}

impl std::fmt::Display for PreRebootError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingDumpDirectory => out.write_str("Pre-reboot dump directory not found"),
            Self::Directory(error) => write!(out, "{error}"),
            Self::File(error) => write!(out, "{error}"),
            Self::Settings(error) => write!(out, "{error}"),
            Self::Package(error) => write!(out, "{error}"),
            Self::MissingPackageManager => out.write_str("PackageManager is null"),
            Self::NullDirectoryListing => {
                out.write_str("Pre-reboot dump directory listFiles is null")
            }
        }
    }
}
impl std::error::Error for PreRebootError {}

/// Only the original Power-owned dump thread may implement this edge. The IO providers it uses
/// are Runtime.exec(logcat) and the Rollback/Package Binder dump operations, with their original
/// per-operation IOException, InterruptedException, FileNotFoundException and RemoteException
/// catches. There is deliberately no default implementation.
pub trait PreRebootDumpEffects: Send + Sync {
    fn dump(&self, directory: FilePath, max_wait_millis: i64) -> Result<(), PreRebootLogFailure>;
}

pub struct NativePreRebootLogger {
    context: NativeApplicationContext,
    settings: NativeAdbGlobalSettingsClient,
    dump: Arc<dyn PreRebootDumpEffects>,
}

impl NativePreRebootLogger {
    pub fn new(
        context: NativeApplicationContext,
        settings: NativeAdbGlobalSettingsClient,
        dump: Arc<dyn PreRebootDumpEffects>,
    ) -> Arc<Self> {
        Arc::new(Self {
            context,
            settings,
            dump,
        })
    }

    fn dump_directory(&self) -> Result<FilePath, PreRebootError> {
        // `log(context)` evaluates getDumpDir before it can read ADB_ENABLED or PackageInstaller.
        let parent =
            native_framework::native_environment_root::data_misc_directory().map_err(PreRebootError::Directory)?;
        let directory = parent
            .child(Some(&"prereboot".to_utf16_vec()))
            .map_err(|error| PreRebootError::File(error.into()))?;
        if !directory
            .exists()
            .map_err(|error| PreRebootError::File(error.into()))?
            || !directory
                .is_directory()
                .map_err(|error| PreRebootError::File(error.into()))?
        {
            return Err(PreRebootError::MissingDumpDirectory);
        }
        Ok(directory)
    }

    fn need_dump(&self) -> Result<bool, PreRebootError> {
        if !self
            .settings
            .pre_reboot_logging_enabled()
            .map_err(PreRebootError::Settings)?
        {
            return Ok(false);
        }
        let manager = self
            .context
            .package_manager()
            .map_err(PreRebootError::Package)?
            .ok_or(PreRebootError::MissingPackageManager)?;
        let installer = manager
            .package_installer()
            .map_err(PreRebootError::Package)?;
        Ok(!installer
            .active_staged_sessions()
            .map_err(PreRebootError::Package)?
            .is_empty())
    }

    fn wipe(&self, directory: &FilePath) -> Result<(), PreRebootError> {
        native_framework::native_log_output::debug(
            native_framework::native_log_output::SYSTEM,
            TAG,
            "Wiping pre-reboot information...",
        );
        let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        // Java's foreach on a null listFiles() throws; it is not an empty directory.
        let files = directory
            .list_files()
            .map_err(|error| PreRebootError::File(error.into()))?
            .ok_or(PreRebootError::NullDirectoryListing)?;
        for file in files {
            // File.delete's false result is ignored; thrown policy failures still escape.
            let _ = file
                .delete()
                .map_err(|error| PreRebootError::File(error.into()))?;
        }
        Ok(())
    }
}

fn classify(error: PreRebootError) -> PreRebootLogFailure {
    let caught = match &error {
        PreRebootError::MissingPackageManager
        | PreRebootError::MissingDumpDirectory
        | PreRebootError::NullDirectoryListing
        | PreRebootError::Settings(_)
        | PreRebootError::Package(_) => true,
        PreRebootError::File(error) => error.is_runtime_exception() || error.is_io(),
        PreRebootError::Directory(_) => false,
    };
    if caught {
        PreRebootLogFailure::Exception(CallbackFailure::new(error))
    } else {
        match error {
            PreRebootError::File(error) => match error.into_policy_uncaught() {
                Ok(original) => PreRebootLogFailure::Uncaught(unsafe {
                    CallbackFailure::from_uncaught(original)
                }),
                Err(error) => {
                    PreRebootLogFailure::Uncaught(CallbackFailure::new(PreRebootError::File(error)))
                }
            },
            error => PreRebootLogFailure::Uncaught(CallbackFailure::new(error)),
        }
    }
}

impl ShutdownPreRebootEffects for NativePreRebootLogger {
    fn log(&self) -> Result<(), PreRebootLogFailure> {
        let directory = self.dump_directory().map_err(classify)?;
        if self.need_dump().map_err(classify)? {
            self.dump.dump(directory, MAX_DUMP_TIME_MILLIS)
        } else {
            self.wipe(&directory).map_err(classify)
        }
    }
}

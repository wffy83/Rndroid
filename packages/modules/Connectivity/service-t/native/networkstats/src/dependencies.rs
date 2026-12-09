// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkStatsService.Dependencies operations reached by stats-directory and counter recovery.
//! The supplied DeviceConfig wrapper retains the host's existing provider/client identity.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::persistent_int::{CounterError, PersistentInt};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_file_path_client::{FilePath, OperationError};
use native_framework::native_environment_root::{self, DirectoryError};
use native_throwable_print_abi::BorrowedException;
use std::fmt;

/// Retains each original producer; no failed query is treated as a missing directory.
#[derive(Debug)]
pub enum StatsDirectoryError {
    /// Original DeviceConfig provider failure.
    Config(binder::Status),
    /// Original Environment/File path-construction failure.
    Environment(DirectoryError),
    /// Original ApexEnvironment failure retained through its opaque SDK producer lease.
    ApexEnvironment(native_apex_environment_sdk::Error),
    /// Original File query/policy failure.
    File(OperationError),
    /// The original service's explicit IllegalStateException after false exists/mkdirs.
    IllegalState(DirectoryFailure),
}
impl StatsDirectoryError {
    /// Actual producer operations, never a new exception inferred from errno or Display.
    pub fn readout(&self) -> Option<BorrowedException> {
        match self { Self::IllegalState(error) => Some(error.readout()),
            Self::File(error) => error.policy_readout(), _ => None }
    }
}
impl fmt::Display for StatsDirectoryError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self { Self::Config(e) => e.fmt(out), Self::Environment(e) => e.fmt(out),
            Self::ApexEnvironment(e) => e.fmt(out),
            Self::File(e) => e.fmt(out), Self::IllegalState(e) => e.fmt(out) }
    }
}
impl std::error::Error for StatsDirectoryError {}

/// Same original exception object, captured at the directory failure, not at boot reporting.
#[derive(Debug)]
pub struct DirectoryFailure { failure: native_handler_runtime::CallbackFailure, message: Vec<u16> }
impl DirectoryFailure {
    pub(crate) fn new(prefix: &str, directory: &FilePath) -> Self {
        let mut message: Vec<u16> = prefix.to_utf16_vec();
        message.extend_from_slice(directory.as_utf16());
        let failure = native_throwable_sdk::illegal_state_message(Some(&message));
        Self { failure, message }
    }
    /// Borrows the original UTF-16 message and creation-site exception lease.
    pub fn readout(&self) -> BorrowedException {
        native_throwable_sdk::borrowed_readout(&self.failure).unwrap_or(BorrowedException::UNAVAILABLE)
    }
    /// Transfers an independent cause reference before this wrapper's separate message drops.
    pub fn into_cause(self) -> native_throwable_print_abi::Cause {
        native_throwable_sdk::retained_cause(&self.failure)
            .expect("specific constructor retains its original Throwable")
    }
}
impl fmt::Display for DirectoryFailure {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "java.lang.IllegalStateException: {}", String::from_utf16_lossy(&self.message))
    }
}
impl std::error::Error for DirectoryFailure {}


/// Failure from the original overlay query or its lazily reached Build fallback.
#[derive(Debug)]
pub enum ComparisonError {
    /// The selected resource package failed for a reason other than a missing overlay.
    Resources(native_connectivity_resources::ConnectivityResourcesError),
    /// The fallback Build.isDebuggable property read failed.
    Build(native_build_time::Error),
}
impl fmt::Display for ComparisonError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self { Self::Resources(error) => error.fmt(out), Self::Build(error) => error.fmt(out) }
    }
}
impl std::error::Error for ComparisonError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Resources(error) => Some(error), Self::Build(error) => Some(error) }
    }
}

/// NetworkStatsService.shouldRunComparison. A fresh original ConnectivityResources instance
/// selects the resource APK; shared Build is queried only for a missing/non-boolean overlay.
pub fn should_run_comparison(context: &native_context_sdk::Context)
    -> Result<bool, ComparisonError> {
    use native_connectivity_resources::{ConnectivityResources, ConnectivityResourcesError};
    let selected = ConnectivityResources::new(context.clone());
    let resources = match selected.get() {
        Ok(resources) => resources,
        Err(ConnectivityResourcesError::ResourceBinding(error)) if error.not_found =>
            return native_build_time::is_debuggable().map_err(ComparisonError::Build),
        Err(error) => return Err(ComparisonError::Resources(error)),
    };
    let resources = resources.ok_or_else(|| ComparisonError::Resources(
        ConnectivityResourcesError::Original(native_throwable_sdk::null_pointer_failure())))?;
    match resources.integer(crate::resource_ids::CONFIG_NETSTATS_VALIDATE_IMPORT) {
        Ok(1) => Ok(true),
        Ok(0) => Ok(false),
        Ok(_) => native_build_time::is_debuggable().map_err(ComparisonError::Build),
        Err(error) if error.not_found =>
            native_build_time::is_debuggable().map_err(ComparisonError::Build),
        Err(error) => Err(ComparisonError::Resources(
            ConnectivityResourcesError::ResourceRead(error))),
    }
}

/// Original dependencies object, not another Settings cache or persistence authority.
pub struct Dependencies {
    config: SystemServerDeviceConfig,
}
impl Dependencies {
    /// Retains the existing caller-selected Context and shared SettingsProvider client.
    pub fn new(config: SystemServerDeviceConfig) -> Self { Self { config } }

    /// Original legacy platform stats location. Construction alone performs no filesystem I/O.
    pub fn legacy_stats_dir(&self) -> Result<FilePath, StatsDirectoryError> {
        native_environment_root::data_system_directory()
            .map_err(StatsDirectoryError::Environment)?
            .child(Some(&"netstats".to_utf16_vec()))
            .map_err(|error| StatsDirectoryError::File(OperationError::from(error)))
    }

    /// Original constructor dependency: fresh flag read, selected path, then exists || mkdirs.
    /// No isDirectory/canWrite substitute, extra validation, fallback path or early mkdir.
    pub fn get_or_create_stats_dir(&self) -> Result<FilePath, StatsDirectoryError> {
        let directory = if self.store_files_in_apex_data().map_err(StatsDirectoryError::Config)? {
            let module: Vec<u16> = native_net_device_config_utils_client::TETHERING_MODULE
                .to_utf16_vec();
            native_apex_environment_sdk::ApexEnvironment::new(&module).device_protected_data_dir()
                .map_err(StatsDirectoryError::ApexEnvironment)?
                .child(Some(&"netstats".to_utf16_vec()))
                .map_err(|error| StatsDirectoryError::File(OperationError::from(error)))?
        } else { self.legacy_stats_dir()? };
        if directory.exists().map_err(|error| StatsDirectoryError::File(OperationError::from(error)))?
            || directory.mkdirs().map_err(StatsDirectoryError::File)? {
            return Ok(directory);
        }
        Err(StatsDirectoryError::IllegalState(DirectoryFailure::new(
            "Cannot write into stats data directory: ", &directory)))
    }

    /// NetworkStatsService constructor's second, independent exists query after the
    /// dependency has returned; a disappearing directory throws its distinct message.
    pub fn verify_stats_dir_exists(&self, directory: &FilePath)
        -> Result<(), StatsDirectoryError> {
        if directory.exists().map_err(|error|
            StatsDirectoryError::File(OperationError::from(error)))? {
            return Ok(());
        }
        Err(StatsDirectoryError::IllegalState(DirectoryFailure::new(
            "Persist data directory does not exist: ", directory)))
    }

    /// Read afresh at both original constructor and migration entry positions.
    pub fn store_files_in_apex_data(&self) -> binder::Result<bool> {
        native_net_device_config_utils_client::get_property_boolean(&self.config, "tethering",
            "netstats_store_files_in_apexdata", true)
    }

    /// Original integer default is one; malformed text defaults silently, without getInt logging.
    pub fn import_legacy_target_attempts(&self) -> binder::Result<i32> {
        native_net_device_config_utils_client::get_property_int(&self.config, "tethering",
            "netstats_import_legacy_target_attempts", 1)
    }

    /// Original caller uses the three fixed relative counter names below. Path construction
    /// belongs to File, and PersistentInt performs the actual get/set/get check.
    pub fn create_persistent_counter(&self, directory: &FilePath, counter: Counter)
        -> Result<PersistentInt, CounterError> {
        let name: Vec<u16> = counter.name().to_utf16_vec();
        let path = directory.child(Some(&name))
            .map_err(|error| OperationError::from(error).into_io())?;
        PersistentInt::new(path.as_utf16())
    }
}

/// The three existing NetworkStatsService filenames; no derived names or extra files.
#[derive(Clone, Copy)]
pub enum Counter {
    /// mImportLegacyAttemptsCounter.
    Attempts,
    /// mImportLegacySuccessesCounter.
    Successes,
    /// mImportLegacyFallbacksCounter.
    Fallbacks,
}
impl Counter {
    /// Original on-disk name within mStatsDir.
    pub fn name(self) -> &'static str {
        match self {
            Self::Attempts => "import.attempts",
            Self::Successes => "import.successes",
            Self::Fallbacks => "import.fallbacks",
        }
    }
}

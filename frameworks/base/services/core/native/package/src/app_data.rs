// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owner calls into installd and Keystore maintenance.
//!
//! Package keeps Android's transaction ordering, while the mature C++ installd service remains
//! the filesystem authority. The only C++ boundary is a narrow C ABI because Android 14's legacy
//! `IInstalld.aidl` does not generate a Rust backend. Keystore maintenance already has one, so it
//! is called directly from Rust.

use android_security_maintenance::aidl::android::security::maintenance::IKeystoreMaintenance::IKeystoreMaintenance;
use android_system_keystore2::aidl::android::system::keystore2::Domain::Domain;
use binder::{IBinder, Strong};
use crate::native_package_state::package_list::PER_USER_RANGE;
use crate::native_package_state::removal::{RemovalExternalActions, RemovalUserScope};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, CStr, CString};
use std::fmt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::Arc;

/// installd flag for device-encrypted application storage.
pub const STORAGE_DE: i32 = 0x1;
/// installd flag for credential-encrypted application storage.
pub const STORAGE_CE: i32 = 0x2;
/// installd flag for external application storage during removal.
pub const STORAGE_EXTERNAL: i32 = 0x4;
const STORAGE_SDK: i32 = 0x8;
const PREPARE_STORAGE_FLAGS: i32 = STORAGE_DE | STORAGE_CE;
const REMOVE_STORAGE_FLAGS: i32 = STORAGE_DE | STORAGE_CE | STORAGE_EXTERNAL;
const KEYSTORE_MAINTENANCE_SERVICE: &str = "android.security.maintenance";

/// Package facts required by AppDataHelper's create/link operations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppDataPackage {
    /// `None` selects internal private storage; a UUID selects an adopted private volume.
    pub volume_uuid: Option<String>,
    /// Exact internal Package setting name.
    pub package_name: String,
    /// Application appId before the per-user UID offset is applied.
    pub app_id: u32,
    /// Permission-owner base SELinux label, including target SDK but not the per-user suffix.
    pub seinfo: String,
    /// Parsed manifest target SDK.
    pub target_sdk_version: i32,
    /// Whether installd must also create SDK sandbox storage roots.
    pub uses_sdk_libraries: bool,
    /// Existing 32-bit native-library directory, if ABI reconciliation selected one.
    pub native_library_path_32: Option<PathBuf>,
    /// Manifest `PROPERTY_NO_APP_DATA_STORAGE`; no installd create/link call is made when set.
    pub no_app_data_storage: bool,
}

/// One installed user's current storage readiness supplied by User/Storage owners.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppDataPrepareUser {
    /// Android user ID.
    pub user_id: u32,
    /// `STORAGE_DE`, or `STORAGE_DE | STORAGE_CE` when CE storage is prepared.
    pub storage_flags: i32,
    /// Whether this user's installation is ephemeral/instant for `seinfo` labeling.
    pub instant_app: bool,
}

/// One user's persisted data namespace facts needed when uninstalling a package.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppDataCleanupUser {
    /// Android user ID.
    pub user_id: u32,
    /// Persisted CE inode; zero is Android's unknown-inode fallback.
    pub ce_data_inode: i64,
}

/// A best-effort operation whose failure Android logs while continuing Package state publication.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppDataOperation {
    /// Initial installd create/verify attempt.
    CreateAppData,
    /// Destruction used to recover from a failed create.
    RecoveryDestroyAppData,
    /// Final create attempt after recovery destruction.
    RetryCreateAppData,
    /// Per-user 32-bit native-library symlink creation.
    LinkNativeLibraryDirectory,
    /// Package-wide profile destruction.
    DestroyAppProfiles,
    /// Per-user CE/DE/external data destruction.
    DestroyAppData,
    /// Per-user application UID namespace deletion in Keystore2.
    ClearKeystoreNamespace,
    /// Deferred removal of a retired Package code directory.
    RemovePackageDirectory,
}

/// Diagnostic retained for an AppData/Keystore operation that did not complete.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppDataIssue {
    /// Failed owner operation.
    pub operation: AppDataOperation,
    /// Android user when the operation is user-scoped.
    pub user_id: Option<u32>,
    /// Binder/filesystem diagnostic.
    pub message: String,
}

/// Per-user create results and non-fatal recovery/link diagnostics.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PrepareAppDataReport {
    /// CE inode returned for each successful create; `-1` is preserved when CE was not requested.
    pub ce_data_inodes: BTreeMap<u32, i64>,
    /// First-attempt, recovery, final-create, or native-link failures.
    pub issues: Vec<AppDataIssue>,
}

/// One already-selected Installer.Batch request. Package snapshots its arguments when enqueued;
/// only the later batch execution performs installd IPC.
#[derive(Clone, Debug)]
pub struct BootAppDataCreateRequest {
    /// Scanned package and ABI facts captured before the batch execution lock.
    pub package: AppDataPackage,
    /// Installed user and selected DE/CE readiness at enqueue time.
    pub user: AppDataPrepareUser,
    /// Installer create flags, including SDK storage when the manifest requests it.
    pub create_flags: i32,
    /// Complete per-user SELinux label passed to installd.
    pub seinfo: String,
}

/// One installd `createAppDataBatched` result; per-entry failures do not fail the whole IPC.
#[derive(Clone, Debug)]
pub struct BootAppDataCreateResult {
    /// CE inode, used only when this result's exception code is zero.
    pub ce_data_inode: i64,
    /// Installd's per-entry exception code; zero denotes success.
    pub exception_code: i32,
    /// Installd's per-entry failure message, retained without buffer truncation.
    pub exception_message: String,
}

/// Whole-chunk Binder/bridge failure caught by AppDataHelper's `executeBatchLI` boundary.
#[derive(Clone, Debug)]
pub struct BootAppDataBatchFailure {
    /// Binder exception category returned by the transaction, if one occurred.
    pub binder_exception_code: i32,
    /// Binder service-specific error code, if the exception is service-specific.
    pub service_specific_code: i32,
    /// Binder transaction status, or a local bridge status if no transaction occurred.
    pub transaction_error: i32,
    /// Full Binder or bridge diagnostic, never parsed to infer an exception category.
    pub message: String,
}

/// Positive Installer catch membership supplied by the actual C++ Binder boundary. Native
/// lookup/argument/protocol failures have no Java class and must not enter recovery catches.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InstallerFailure {
    /// An actual Binder Exception wrapped by Installer.InstallerException.from.
    Exception(String),
    /// Transport NO_MEMORY maps to OutOfMemoryError, outside catch(Exception).
    Error(String),
    /// No exception producer exists for this Native boundary failure.
    Native(String),
}
/// The actual user AppData callback additionally invokes logCriticalInfo.
/// Its unchecked failure must remain the same CallbackFailure, not acquire
/// InstallerException membership or become a diagnostic String.
#[cfg(target_os = "android")]
pub(crate) enum UserAppDataCreateFailure {
    Installer(InstallerFailure),
    Critical(native_framework::native_handler_runtime::CallbackFailure),
}
impl fmt::Display for InstallerFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self { Self::Exception(message) | Self::Error(message) | Self::Native(message) =>
            f.write_str(message) }
    }
}
impl std::error::Error for InstallerFailure {}
impl From<String> for InstallerFailure {
    fn from(message: String) -> Self { Self::Native(message) }
}
impl InstallerFailure {
    /// Only positively classified InstallerException enters AppDataHelper's local catch.
    pub fn is_installer_exception(&self) -> bool { matches!(self, Self::Exception(_)) }
}
impl BootAppDataBatchFailure {
    /// The transport code is a Binder status, not the unrelated service-specific errno.
    pub fn into_installer_failure(self) -> InstallerFailure {
        if self.binder_exception_code == 0 { InstallerFailure::Native(self.to_string()) }
        else if self.transaction_error == -libc::ENOMEM { InstallerFailure::Error(self.to_string()) }
        else { InstallerFailure::Exception(self.to_string()) }
    }
}

#[repr(C)]
struct NativeCreateAppDataBatchArg {
    volume_uuid: *const c_char,
    package_name: *const c_char,
    user_id: i32,
    flags: i32,
    app_id: i32,
    seinfo: *const c_char,
    target_sdk_version: i32,
}

#[derive(Default)]
struct NativeCreateAppDataBatchOutput {
    results: Vec<Option<BootAppDataCreateResult>>,
    failure: Option<BootAppDataBatchFailure>,
}

unsafe extern "C" fn receive_create_app_data_result(
    context: *mut std::ffi::c_void,
    index: usize,
    ce_data_inode: i64,
    exception_code: i32,
    message: *const c_char,
    message_size: usize,
) {
    // SAFETY: this callback is synchronous; the C++ bridge borrows the context and message.
    let output = unsafe { &mut *(context as *mut NativeCreateAppDataBatchOutput) };
    if let Some(slot) = output.results.get_mut(index) {
        *slot = Some(BootAppDataCreateResult {
            ce_data_inode,
            exception_code,
            exception_message: borrowed_bridge_message(message, message_size),
        });
    }
}

unsafe extern "C" fn receive_create_app_data_failure(
    context: *mut std::ffi::c_void,
    binder_exception_code: i32,
    service_specific_code: i32,
    transaction_error: i32,
    message: *const c_char,
    message_size: usize,
) {
    // SAFETY: this callback is synchronous; the C++ bridge borrows the context and message.
    let output = unsafe { &mut *(context as *mut NativeCreateAppDataBatchOutput) };
    output.failure = Some(BootAppDataBatchFailure {
        binder_exception_code,
        service_specific_code,
        transaction_error,
        message: borrowed_bridge_message(message, message_size),
    });
}

fn borrowed_bridge_message(message: *const c_char, message_size: usize) -> String {
    if message.is_null() || message_size == 0 {
        return String::new();
    }
    // SAFETY: C++ promises `message_size` live bytes for the duration of this callback.
    String::from_utf8_lossy(unsafe {
        std::slice::from_raw_parts(message.cast::<u8>(), message_size)
    })
    .into_owned()
}

impl fmt::Display for BootAppDataBatchFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} (Binder exception {}, service code {}, transaction {})",
            self.message,
            self.binder_exception_code,
            self.service_specific_code,
            self.transaction_error
        )
    }
}

/// Best-effort uninstall cleanup diagnostics.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RemovalCleanupReport {
    /// installd/Keystore failures. AOSP logs these and continues the removal transaction.
    pub issues: Vec<AppDataIssue>,
}

/// Invalid cross-owner facts detected before any destructive operation starts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppDataContractError(String);

impl fmt::Display for AppDataContractError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "invalid Package/AppData owner contract: {}",
            self.0
        )
    }
}

impl std::error::Error for AppDataContractError {}
impl From<AppDataContractError> for InstallerFailure {
    fn from(error: AppDataContractError) -> Self { Self::Native(error.to_string()) }
}

/// Owner-local seam implemented by Android 14's mature installd Binder authority.
pub trait InstalldBackend: Send + Sync {
    /// Read-only Binder connectivity probe.
    fn ping(&self) -> Result<(), String>;

    /// Notifies installd after Package classifies a missing Settings file as first boot.
    fn set_first_boot(&self) -> Result<(), String>;

    /// Moves the pre-Q legacy OBB root to Android's scoped-storage location. Installd owns the
    /// durable idempotence fact, so a fresh Package process must invoke this again rather than
    /// persisting a second completion bit.
    fn migrate_legacy_obb_data(&self) -> Result<(), String>;

    /// Fixes UID/GID ownership across internal application data after Permission reconciliation.
    fn fixup_app_data(&self, flags: i32) -> Result<(), String>;

    /// Removes installd-owned invalid package directories on one selected private volume.
    fn cleanup_invalid_package_dirs(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        flags: i32,
    ) -> Result<(), InstallerFailure>;

    /// Migrates one system package between CE and DE on a non-FBE device.
    fn migrate_app_data(
        &self,
        volume_uuid: Option<&str>,
        package_name: &str,
        user_id: i32,
        storage_flag: i32,
    ) -> Result<(), InstallerFailure>;

    /// Creates or verifies one user's package data and returns its CE inode.
    fn create_app_data(
        &self,
        package: &AppDataPackage,
        user_id: i32,
        flags: i32,
        previous_app_id: i32,
        seinfo: &str,
    ) -> Result<i64, InstallerFailure>;

    /// One Installer.Batch chunk, at most 256 requests. The production backend makes exactly
    /// one createAppDataBatched Binder transaction; the default supports test backends only.
    fn create_app_data_batched(
        &self,
        requests: &[BootAppDataCreateRequest],
    ) -> Result<Vec<BootAppDataCreateResult>, BootAppDataBatchFailure> {
        Ok(requests
            .iter()
            .map(|request| {
                match self.create_app_data(
                    &request.package,
                    request.user.user_id as i32,
                    request.create_flags,
                    0,
                    &request.seinfo,
                ) {
                    Ok(ce_data_inode) => BootAppDataCreateResult {
                        ce_data_inode,
                        exception_code: 0,
                        exception_message: String::new(),
                    },
                    Err(error) => BootAppDataCreateResult {
                        ce_data_inode: -1,
                        exception_code: -1,
                        exception_message: error.to_string(),
                    },
                }
            })
            .collect())
    }

    /// Removes one user's selected application storage roots.
    fn destroy_app_data(
        &self,
        volume_uuid: Option<&str>,
        package_name: &str,
        user_id: i32,
        flags: i32,
        ce_data_inode: i64,
    ) -> Result<(), InstallerFailure>;

    /// Removes package profile data once per package.
    fn destroy_app_profiles(&self, package_name: &str) -> Result<(), String>;

    /// Removes a Package-owned code directory after removal broadcasts complete.
    fn remove_package_dir(&self, package_name: &str, path: &Path) -> Result<(), String>;

    /// Creates Android's per-user 32-bit native-library symlink.
    fn link_native_library_directory(
        &self,
        volume_uuid: Option<&str>,
        package_name: &str,
        native_library_path_32: &Path,
        user_id: i32,
    ) -> Result<(), InstallerFailure>;
}

/// Owner-local seam implemented by Keystore2's maintenance Binder service.
pub trait KeystoreBackend: Send + Sync {
    /// Read-only Binder connectivity probe.
    fn ping(&self) -> Result<(), String>;

    /// Clears all Keystore entries in one application UID namespace.
    fn clear_app_namespace(&self, uid: i64) -> Result<(), String>;
}

/// Production package-data authority composed from installd and Keystore2.
pub struct PackageDataOwner {
    installd: Arc<dyn InstalldBackend>,
    keystore: Arc<dyn KeystoreBackend>,
}

impl Default for PackageDataOwner {
    fn default() -> Self {
        Self::native()
    }
}

impl PackageDataOwner {
    /// Creates the production connector. No Binder call is issued until an operation is invoked.
    pub fn native() -> Self {
        Self::with_backends(Arc::new(NativeInstalld), Arc::new(NativeKeystore))
    }

    /// Creates an owner around explicit backends for conformance tests and process integration.
    pub fn with_backends(
        installd: Arc<dyn InstalldBackend>,
        keystore: Arc<dyn KeystoreBackend>,
    ) -> Self {
        Self { installd, keystore }
    }

    /// Capture the same arguments as AppDataHelper.prepareAppDataLeaf before executing its
    /// Installer.Batch. No installd IPC is performed during this per-package snapshot step.
    pub fn boot_app_data_request(
        &self,
        package: AppDataPackage,
        user: AppDataPrepareUser,
    ) -> Result<Option<BootAppDataCreateRequest>, AppDataContractError> {
        validate_package(&package)?;
        validate_prepare_users(&[user])?;
        if package.no_app_data_storage {
            return Ok(None);
        }
        let create_flags = user.storage_flags
            | if package.uses_sdk_libraries {
                STORAGE_SDK
            } else {
                0
            };
        let seinfo = if user.instant_app {
            format!("{}:ephemeralapp:complete", package.seinfo)
        } else {
            format!("{}:complete", package.seinfo)
        };
        required_c_string(&seinfo, "per-user seinfo").map_err(contract)?;
        Ok(Some(BootAppDataCreateRequest {
            package,
            user,
            create_flags,
            seinfo,
        }))
    }

    /// One Installer.Batch chunk. The caller holds Package's install lock and invokes the
    /// completion side effects in result order before starting the next chunk.
    pub fn execute_boot_app_data_chunk(
        &self,
        requests: &[BootAppDataCreateRequest],
    ) -> Result<Vec<BootAppDataCreateResult>, BootAppDataBatchFailure> {
        self.installd.create_app_data_batched(requests)
    }

    /// User reconciliation's original whenComplete recovery. Its caller preserves the
    /// original exceptional first future (thenRun must not migrate even after recovery).
    /// Error remains outside InstallerException catches; Native failures have no catch class.
    #[cfg(target_os = "android")]
    pub(crate) fn complete_user_app_data_create(
        &self, request: &BootAppDataCreateRequest, result: &BootAppDataCreateResult,
        recovery_ce_data_inode: i64,
    ) -> Result<Option<i64>, UserAppDataCreateFailure> {
        if result.exception_code == 0 { return Ok(Some(result.ce_data_inode)); }
        let package = &request.package;
        let user = request.user;
        if let Err(error) = self.installd.destroy_app_data(
            package.volume_uuid.as_deref(), &package.package_name, user.user_id as i32,
            user.storage_flags, recovery_ce_data_inode,
        ) {
            if !error.is_installer_exception() {
                return Err(UserAppDataCreateFailure::Installer(error));
            }
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM, "PackageManager",
                &format!("Failed to destroy app data for {}: {error}", package.package_name));
        }
        match self.installd.create_app_data(package, user.user_id as i32,
            request.create_flags, 0, &request.seinfo) {
            Ok(inode) => {
                super::critical_info::log_critical_info(3, "Recovery succeeded!")
                    .map_err(UserAppDataCreateFailure::Critical)?;
                Ok(Some(inode))
            },
            Err(error) if error.is_installer_exception() => {
                super::critical_info::log_critical_info(3, "Recovery failed!")
                    .map_err(UserAppDataCreateFailure::Critical)?;
                Ok(None)
            }
            Err(error) => Err(UserAppDataCreateFailure::Installer(error)),
        }
    }

    /// The original contents operation, after the caller's File.exists check and CE inode
    /// store. It retains installd's catch membership rather than a diagnostic String seam.
    #[cfg(target_os = "android")]
    pub(crate) fn link_user_app_data_contents(&self, request: &BootAppDataCreateRequest,
        path: &Path) -> Result<(), InstallerFailure> {
        self.installd.link_native_library_directory(request.package.volume_uuid.as_deref(),
            &request.package.package_name, path, request.user.user_id as i32)
    }

    /// The create/recovery half of AppDataHelper's whenComplete. Its resulting CE inode must be
    /// published under PMS.mLock before the caller invokes prepare_boot_app_data_contents.
    /// A failed first result remains failed for chained migration even if recovery succeeds.
    pub fn complete_boot_app_data_create(
        &self,
        request: &BootAppDataCreateRequest,
        result: &BootAppDataCreateResult,
        recovery_ce_data_inode: i64,
    ) -> PrepareAppDataReport {
        let mut report = PrepareAppDataReport::default();
        let package = &request.package;
        let user = request.user;
        let user_id = user.user_id as i32; // validated by boot_app_data_request
        let inode = if result.exception_code == 0 {
            Some(result.ce_data_inode)
        } else {
            report.issues.push(issue(
                AppDataOperation::CreateAppData,
                Some(user.user_id),
                format!(
                    "installd exception {}: {}",
                    result.exception_code, result.exception_message
                ),
            ));
            if let Err(error) = self.installd.destroy_app_data(
                package.volume_uuid.as_deref(),
                &package.package_name,
                user_id,
                user.storage_flags,
                recovery_ce_data_inode,
            ) {
                report.issues.push(issue(
                    AppDataOperation::RecoveryDestroyAppData,
                    Some(user.user_id),
                    error,
                ));
            }
            match self.installd.create_app_data(
                package,
                user_id,
                request.create_flags,
                0,
                &request.seinfo,
            ) {
                Ok(inode) => Some(inode),
                Err(error) => {
                    report.issues.push(issue(
                        AppDataOperation::RetryCreateAppData,
                        Some(user.user_id),
                        error,
                    ));
                    None
                }
            }
        };
        if let Some(inode) = inode {
            report.ce_data_inodes.insert(user.user_id, inode);
        }
        report
    }

    /// AppDataHelper.prepareAppDataContentsLeafLIF runs only after the CE inode update under
    /// PMS.mLock. Its installd failure is logged locally, never failed into the batch future.
    pub fn prepare_boot_app_data_contents(
        &self,
        request: &BootAppDataCreateRequest,
    ) -> Option<AppDataIssue> {
        if request.user.storage_flags & STORAGE_CE == 0 {
            return None;
        }
        let path = request.package.native_library_path_32.as_deref()?;
        if !path.exists() {
            return None;
        }
        self.installd
            .link_native_library_directory(
                request.package.volume_uuid.as_deref(),
                &request.package.package_name,
                path,
                request.user.user_id as i32, // validated before enqueue
            )
            .err()
            .map(|error| {
                issue(
                    AppDataOperation::LinkNativeLibraryDirectory,
                    Some(request.user.user_id),
                    error,
                )
            })
    }

    /// Verifies both existing native authorities without mutating package, data, or key state.
    pub fn ping_authorities(&self) -> Result<(), AppDataContractError> {
        self.installd
            .ping()
            .map_err(|error| contract(format!("installd is not ready: {error}")))?;
        self.keystore
            .ping()
            .map_err(|error| contract(format!("Keystore maintenance is not ready: {error}")))
    }

    /// Mirrors `Installer.setFirstBoot()`; API-34 callers log and continue on Binder failure.
    pub fn set_first_boot(&self) -> Result<(), AppDataContractError> {
        self.installd
            .set_first_boot()
            .map_err(|error| contract(format!("installd setFirstBoot failed: {error}")))
    }

    /// Mirrors `Installer.migrateLegacyObbData()`. The caller owns the Storage volume lifecycle
    /// trigger and must not turn an unavailable installd or a Binder failure into a completed
    /// FUSE/OBB fact.
    pub fn migrate_legacy_obb_data(&self) -> Result<(), AppDataContractError> {
        self.installd
            .migrate_legacy_obb_data()
            .map_err(|error| contract(format!("installd migrateLegacyObbData failed: {error}")))
    }

    /// Runs installd's internal-volume UID/GID fixup used by deferred boot AppData preparation.
    pub fn fixup_app_data(&self, flags: i32) -> Result<(), AppDataContractError> {
        self.installd
            .fixup_app_data(flags)
            .map_err(|error| contract(format!("installd fixupAppData failed: {error}")))
    }

    /// Runs installd's structural invalid-directory cleanup before Package enumerates app data.
    pub fn cleanup_invalid_package_dirs(
        &self,
        volume_uuid: Option<&str>,
        user_id: u32,
        flags: i32,
    ) -> Result<(), InstallerFailure> {
        optional_c_string(volume_uuid, "volume UUID").map_err(contract)?;
        if flags == 0 || flags & !PREPARE_STORAGE_FLAGS != 0 {
            return Err(contract(format!(
                "cleanupInvalidPackageDirs has invalid storage flags 0x{flags:x}"
            )).into());
        }
        self.installd
            .cleanup_invalid_package_dirs(volume_uuid, checked_user_id(user_id)?, flags)
    }

    /// Mirrors `Installer.migrateAppData` during non-FBE system-package reconciliation.
    pub fn migrate_app_data(
        &self,
        volume_uuid: Option<&str>,
        package_name: &str,
        user_id: u32,
        storage_flag: i32,
    ) -> Result<(), InstallerFailure> {
        if package_name.is_empty() || package_name.contains('/') {
            return Err(contract("migrateAppData package name is malformed").into());
        }
        if !matches!(storage_flag, STORAGE_DE | STORAGE_CE) {
            return Err(contract(format!(
                "migrateAppData requires exactly one storage target, got 0x{storage_flag:x}"
            )).into());
        }
        required_c_string(package_name, "package name").map_err(contract)?;
        optional_c_string(volume_uuid, "volume UUID").map_err(contract)?;
        self.installd
            .migrate_app_data(
                volume_uuid,
                package_name,
                checked_user_id(user_id)?,
                storage_flag,
            )
    }

    /// Removes one user/package storage root rejected by boot AppData reconciliation.
    ///
    /// The caller has already compared the directory name with Package settings, installed
    /// user state, and the manifest no-storage property. Installd remains the filesystem owner.
    pub fn destroy_invalid_package_data(
        &self,
        volume_uuid: Option<&str>,
        package_name: &str,
        user_id: u32,
        flags: i32,
    ) -> Result<(), InstallerFailure> {
        if package_name.is_empty() {
            return Err(contract(
                "invalid AppData directory has an empty package name",
            ).into());
        }
        if !matches!(flags, STORAGE_DE | STORAGE_CE) {
            return Err(contract(
                "invalid AppData directory cleanup must select exactly DE or CE storage",
            ).into());
        }
        optional_c_string(volume_uuid, "volume UUID").map_err(contract)?;
        self.installd
            .destroy_app_data(
                volume_uuid,
                package_name,
                checked_user_id(user_id)?,
                flags,
                0,
            )
    }

    /// Matches AppDataHelper's post-install create/recovery/link sequence for installed, running
    /// users selected by the User and Storage owners.
    pub fn prepare_package_data(
        &self,
        package: &AppDataPackage,
        users: &[AppDataPrepareUser],
    ) -> Result<PrepareAppDataReport, AppDataContractError> {
        // Android 14 disables implicit appId migration for normal install preparation.
        self.prepare_package_data_with_previous_app_id(package, users, 0)
    }

    /// AppDataHelper passes `Process.INVALID_UID` to Installer, but API-34 Installer forcibly
    /// replaces previousAppId with zero before both single and batched installd IPCs. Preserve
    /// the actual owner boundary: mismatched inherited data is wiped rather than UID-migrated.
    pub fn reconcile_package_data(
        &self,
        package: &AppDataPackage,
        users: &[AppDataPrepareUser],
    ) -> Result<PrepareAppDataReport, AppDataContractError> {
        self.prepare_package_data_with_previous_app_id(package, users, 0)
    }

    fn prepare_package_data_with_previous_app_id(
        &self,
        package: &AppDataPackage,
        users: &[AppDataPrepareUser],
        previous_app_id: i32,
    ) -> Result<PrepareAppDataReport, AppDataContractError> {
        validate_package(package)?;
        validate_prepare_users(users)?;
        if package.no_app_data_storage {
            return Ok(PrepareAppDataReport::default());
        }

        let mut report = PrepareAppDataReport::default();
        for user in users {
            let user_id = checked_user_id(user.user_id)?;
            let create_flags = user.storage_flags
                | if package.uses_sdk_libraries {
                    STORAGE_SDK
                } else {
                    0
                };
            let seinfo = if user.instant_app {
                format!("{}:ephemeralapp:complete", package.seinfo)
            } else {
                format!("{}:complete", package.seinfo)
            };
            let ce_data_inode = match self.installd.create_app_data(
                package,
                user_id,
                create_flags,
                previous_app_id,
                &seinfo,
            ) {
                Ok(inode) => Some(inode),
                Err(error) => {
                    report.issues.push(issue(
                        AppDataOperation::CreateAppData,
                        Some(user.user_id),
                        error,
                    ));
                    if let Err(error) = self.installd.destroy_app_data(
                        package.volume_uuid.as_deref(),
                        &package.package_name,
                        user_id,
                        user.storage_flags,
                        0,
                    ) {
                        report.issues.push(issue(
                            AppDataOperation::RecoveryDestroyAppData,
                            Some(user.user_id),
                            error,
                        ));
                    }
                    match self.installd.create_app_data(
                        package,
                        user_id,
                        create_flags,
                        previous_app_id,
                        &seinfo,
                    ) {
                        Ok(inode) => Some(inode),
                        Err(error) => {
                            report.issues.push(issue(
                                AppDataOperation::RetryCreateAppData,
                                Some(user.user_id),
                                error,
                            ));
                            None
                        }
                    }
                }
            };
            if let Some(inode) = ce_data_inode {
                report.ce_data_inodes.insert(user.user_id, inode);
            }

            if user.storage_flags & STORAGE_CE != 0 {
                if let Some(path) = package
                    .native_library_path_32
                    .as_deref()
                    .filter(|path| path.exists())
                {
                    if let Err(error) = self.installd.link_native_library_directory(
                        package.volume_uuid.as_deref(),
                        &package.package_name,
                        path,
                        user_id,
                    ) {
                        report.issues.push(issue(
                            AppDataOperation::LinkNativeLibraryDirectory,
                            Some(user.user_id),
                            error,
                        ));
                    }
                }
            }
        }
        Ok(report)
    }

    /// Original boot `destroyAppDataLIF` for a nullable parsed package. Only the old setting's
    /// storage identity and the live users' snapshot CE inodes are needed; no fake manifest or
    /// SELinux/ABI facts are manufactured. Installer failures are logged by the caller and do
    /// not prevent later users or Settings removal. Pure ART profiles are outside D02 scope.
    pub fn destroy_boot_system_package_data(
        &self,
        volume_uuid: Option<&str>,
        package_name: &str,
        users: &[AppDataCleanupUser],
    ) -> Result<RemovalCleanupReport, AppDataContractError> {
        required_c_string(package_name, "package name").map_err(contract)?;
        optional_c_string(volume_uuid, "volume UUID").map_err(contract)?;
        let mut report = RemovalCleanupReport::default();
        for user in users {
            // AOSP passes the persisted inode unchanged, including its sentinel values.
            if let Err(error) = self.installd.destroy_app_data(
                volume_uuid, package_name, checked_user_id(user.user_id)?,
                REMOVE_STORAGE_FLAGS, user.ce_data_inode,
            ) {
                report.issues.push(issue(AppDataOperation::DestroyAppData,
                    Some(user.user_id), error));
            }
        }
        Ok(report)
    }

    /// Original separate Package background-Handler `clearKeystoreData(USER_ALL, appId)`.
    /// The caller selects users again from the live User owner after the appId was really freed.
    pub fn clear_boot_removed_app_id_keystore(
        &self, app_id: u32, user_ids: &[u32],
    ) -> Result<RemovalCleanupReport, AppDataContractError> {
        let mut report = RemovalCleanupReport::default();
        for &user_id in user_ids {
            if let Err(error) = self.keystore.clear_app_namespace(checked_uid(user_id, app_id)?) {
                report.issues.push(issue(AppDataOperation::ClearKeystoreNamespace,
                    Some(user_id), error));
            }
        }
        Ok(report)
    }

    /// Executes the AppData/Profile/Keystore portion of a reconciled removal. All scope facts are
    /// validated before the first destructive call. Binder failures are returned as diagnostics,
    /// matching AOSP's best-effort uninstall policy.
    pub fn execute_removal_cleanup(
        &self,
        package: &AppDataPackage,
        actions: &RemovalExternalActions,
        users: &[AppDataCleanupUser],
    ) -> Result<RemovalCleanupReport, AppDataContractError> {
        self.execute_cleanup_scopes(
            package,
            actions.destroy_app_data(),
            actions.clear_keystore(),
            actions.destroy_profiles(),
            users,
        )
    }

    fn execute_cleanup_scopes(
        &self,
        package: &AppDataPackage,
        destroy_scope: Option<&RemovalUserScope>,
        keystore_scope: Option<&RemovalUserScope>,
        destroy_profiles: bool,
        users: &[AppDataCleanupUser],
    ) -> Result<RemovalCleanupReport, AppDataContractError> {
        validate_package(package)?;
        validate_cleanup_users(users)?;
        let destroy_users = resolve_scope(destroy_scope, users)?;
        let keystore_users = resolve_scope(keystore_scope, users)?;

        let mut report = RemovalCleanupReport::default();
        if destroy_profiles {
            if let Err(error) = self.installd.destroy_app_profiles(&package.package_name) {
                report
                    .issues
                    .push(issue(AppDataOperation::DestroyAppProfiles, None, error));
            }
        }
        for user in destroy_users {
            if let Err(error) = self.installd.destroy_app_data(
                package.volume_uuid.as_deref(),
                &package.package_name,
                checked_user_id(user.user_id)?,
                REMOVE_STORAGE_FLAGS,
                user.ce_data_inode,
            ) {
                report.issues.push(issue(
                    AppDataOperation::DestroyAppData,
                    Some(user.user_id),
                    error,
                ));
            }
        }
        for user in keystore_users {
            let uid = checked_uid(user.user_id, package.app_id)?;
            if let Err(error) = self.keystore.clear_app_namespace(uid) {
                report.issues.push(issue(
                    AppDataOperation::ClearKeystoreNamespace,
                    Some(user.user_id),
                    error,
                ));
            }
        }
        Ok(report)
    }

    /// Re-runs AppData verification for a restored system package when the removal transaction
    /// requests it. Supplying a normal-removal action is rejected to catch ordering mistakes.
    pub fn prepare_restored_package_data(
        &self,
        package: &AppDataPackage,
        actions: &RemovalExternalActions,
        users: &[AppDataPrepareUser],
    ) -> Result<PrepareAppDataReport, AppDataContractError> {
        if !actions.prepare_restored_app_data() {
            return Err(contract(
                "removal transaction did not request restored-package AppData preparation",
            ));
        }
        self.prepare_package_data(package, users)
    }

    /// Removes the retired `/data/app` directory after PackageRemoved consumers have run. Normal
    /// Android random-parent directories are removed in the same order as RemovePackageHelper.
    pub fn retire_code_path_after_broadcast(
        &self,
        package_name: &str,
        actions: &RemovalExternalActions,
    ) -> Result<RemovalCleanupReport, AppDataContractError> {
        let Some(code_path) = actions.remove_code_path_after_broadcast() else {
            return Ok(RemovalCleanupReport::default());
        };
        if package_name.is_empty() || !code_path.is_absolute() {
            return Err(contract("retired code path identity is invalid"));
        }
        let mut report = RemovalCleanupReport::default();
        if let Err(error) = self.installd.remove_package_dir(package_name, code_path) {
            report
                .issues
                .push(issue(AppDataOperation::RemovePackageDirectory, None, error));
            return Ok(report);
        }
        if let Some(parent) = code_path.parent().filter(|parent| {
            parent
                .file_name()
                .and_then(|name| name.to_str())
                .map_or(false, |name| name.starts_with("~~"))
        }) {
            if let Err(error) = self.installd.remove_package_dir(package_name, parent) {
                report
                    .issues
                    .push(issue(AppDataOperation::RemovePackageDirectory, None, error));
            }
        }
        Ok(report)
    }
}

#[derive(Debug, Default)]
struct NativeInstalld;

/// Positive catch classification from Installer's actual transaction, not a diagnostic guess.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataMirrorError {
    /// A real Binder Exception, caught by Installer and wrapped as InstallerException.
    InstallerException(String),
    /// Binder's actual transport NO_MEMORY maps to OutOfMemoryError, not InstallerException.
    Error(String),
    /// Missing Native wiring or an invalid language-boundary argument is not an Exception fact.
    NativeBoundary(String),
}

/// Original Installer.tryMountDataMirror, used by Storage after preparing a private volume.
/// The existing installd client remains the filesystem authority; no directory state is cached.
pub fn try_mount_data_mirror(volume_uuid: &str) -> Result<(), DataMirrorError> {
    let volume_uuid = CString::new(volume_uuid)
        .map_err(|_| DataMirrorError::NativeBoundary("volume UUID contains NUL".to_owned()))?;
    let mut error = [0 as c_char; 512];
    let mut binder_exception = 0;
    // SAFETY: the UUID and output buffer stay live for the synchronous existing IInstalld call.
    let result = unsafe { native_package_installd_try_mount_data_mirror(
        volume_uuid.as_ptr(), &mut binder_exception, error.as_mut_ptr(), error.len()) };
    bridge_result("tryMountDataMirror", result, &error).map_err(|error| {
        if binder_exception == 1 {
            DataMirrorError::InstallerException(error)
        } else if binder_exception == 2 {
            DataMirrorError::Error(error)
        } else {
            DataMirrorError::NativeBoundary(error)
        }
    })
}

impl InstalldBackend for NativeInstalld {
    fn ping(&self) -> Result<(), String> {
        let mut error = [0 as c_char; 512];
        // SAFETY: the bridge writes at most the supplied live buffer length.
        let result = unsafe { native_package_installd_ping(error.as_mut_ptr(), error.len()) };
        bridge_result("installd ping", result, &error)
    }

    fn set_first_boot(&self) -> Result<(), String> {
        let mut error = [0 as c_char; 512];
        let result =
            unsafe { native_package_installd_set_first_boot(error.as_mut_ptr(), error.len()) };
        bridge_result("setFirstBoot", result, &error)
    }

    fn migrate_legacy_obb_data(&self) -> Result<(), String> {
        let mut error = [0 as c_char; 512];
        // SAFETY: the bridge writes at most the supplied live buffer length.
        let result = unsafe {
            native_package_installd_migrate_legacy_obb_data(error.as_mut_ptr(), error.len())
        };
        bridge_result("migrateLegacyObbData", result, &error)
    }

    fn fixup_app_data(&self, flags: i32) -> Result<(), String> {
        let mut error = [0 as c_char; 512];
        let result = unsafe {
            native_package_installd_fixup_app_data(flags, error.as_mut_ptr(), error.len())
        };
        bridge_result("fixupAppData", result, &error)
    }

    fn cleanup_invalid_package_dirs(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        flags: i32,
    ) -> Result<(), InstallerFailure> {
        let volume_uuid = optional_c_string(volume_uuid, "volume UUID")?;
        let mut category = 0;
        let mut error = [0 as c_char; 512];
        let result = unsafe {
            native_package_installd_cleanup_invalid_package_dirs(
                optional_ptr(volume_uuid.as_ref()),
                user_id,
                flags,
                &mut category,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        installer_bridge_result("cleanupInvalidPackageDirs", result, category, &error)
    }

    fn migrate_app_data(
        &self,
        volume_uuid: Option<&str>,
        package_name: &str,
        user_id: i32,
        storage_flag: i32,
    ) -> Result<(), InstallerFailure> {
        let volume_uuid = optional_c_string(volume_uuid, "volume UUID")?;
        let package_name = required_c_string(package_name, "package name")?;
        let mut category = 0;
        let mut error = [0 as c_char; 512];
        let result = unsafe {
            native_package_installd_migrate_app_data(
                optional_ptr(volume_uuid.as_ref()),
                package_name.as_ptr(),
                user_id,
                storage_flag,
                &mut category,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        installer_bridge_result("migrateAppData", result, category, &error)
    }

    fn create_app_data(
        &self,
        package: &AppDataPackage,
        user_id: i32,
        flags: i32,
        previous_app_id: i32,
        seinfo: &str,
    ) -> Result<i64, InstallerFailure> {
        let volume_uuid = optional_c_string(package.volume_uuid.as_deref(), "volume UUID")?;
        let package_name = required_c_string(&package.package_name, "package name")?;
        let seinfo = required_c_string(seinfo, "per-user seinfo")?;
        let app_id = i32::try_from(package.app_id).map_err(|_| "appId exceeds i32".to_owned())?;
        let mut inode = -1_i64;
        let mut category = 0;
        let mut error = [0 as c_char; 512];
        // SAFETY: all pointers remain valid for this synchronous call and the output is live.
        let result = unsafe {
            native_package_create_app_data(
                optional_ptr(volume_uuid.as_ref()),
                package_name.as_ptr(),
                user_id,
                flags,
                app_id,
                previous_app_id,
                seinfo.as_ptr(),
                package.target_sdk_version,
                &mut inode,
                &mut category,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        installer_bridge_result("createAppData", result, category, &error)?;
        Ok(inode)
    }

    fn create_app_data_batched(
        &self,
        requests: &[BootAppDataCreateRequest],
    ) -> Result<Vec<BootAppDataCreateResult>, BootAppDataBatchFailure> {
        let invalid = |message: String| BootAppDataBatchFailure {
            binder_exception_code: 0,
            service_specific_code: 0,
            transaction_error: -libc::EINVAL,
            message,
        };
        if requests.is_empty() || requests.len() > 256 {
            return Err(invalid(
                "Installer.Batch chunk must contain 1..=256 requests".to_owned(),
            ));
        }
        let strings = requests
            .iter()
            .map(|request| {
                Ok::<_, BootAppDataBatchFailure>((
                    optional_c_string(request.package.volume_uuid.as_deref(), "volume UUID")
                        .map_err(invalid)?,
                    required_c_string(&request.package.package_name, "package name")
                        .map_err(invalid)?,
                    required_c_string(&request.seinfo, "per-user seinfo").map_err(invalid)?,
                ))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut args = Vec::with_capacity(requests.len());
        for (request, (volume, package, seinfo)) in requests.iter().zip(&strings) {
            args.push(NativeCreateAppDataBatchArg {
                volume_uuid: optional_ptr(volume.as_ref()),
                package_name: package.as_ptr(),
                user_id: checked_user_id(request.user.user_id)
                    .map_err(|e| invalid(e.to_string()))?,
                flags: request.create_flags,
                app_id: i32::try_from(request.package.app_id)
                    .map_err(|_| invalid("appId exceeds i32".to_owned()))?,
                seinfo: seinfo.as_ptr(),
                target_sdk_version: request.package.target_sdk_version,
            });
        }
        let mut output = NativeCreateAppDataBatchOutput {
            results: vec![None; requests.len()],
            failure: None,
        };
        // SAFETY: args and all CString storage outlive this synchronous bridge call. C++
        // invokes callbacks before returning and never retains the output context.
        let code = unsafe {
            native_package_create_app_data_batched(
                args.as_ptr(),
                args.len(),
                (&mut output as *mut NativeCreateAppDataBatchOutput).cast(),
                receive_create_app_data_result,
                receive_create_app_data_failure,
            )
        };
        if code != 0 {
            return Err(output.failure.unwrap_or_else(|| {
                invalid(format!(
                    "createAppDataBatched bridge rejected arguments ({code})"
                ))
            }));
        }
        output
            .results
            .into_iter()
            .enumerate()
            .map(|(index, result)| {
                result
                    .ok_or_else(|| invalid(format!("createAppDataBatched omitted result {index}")))
            })
            .collect()
    }

    fn destroy_app_data(
        &self,
        volume_uuid: Option<&str>,
        package_name: &str,
        user_id: i32,
        flags: i32,
        ce_data_inode: i64,
    ) -> Result<(), InstallerFailure> {
        let volume_uuid = optional_c_string(volume_uuid, "volume UUID")?;
        let package_name = required_c_string(package_name, "package name")?;
        let mut category = 0;
        let mut error = [0 as c_char; 512];
        // SAFETY: all pointers remain valid for this synchronous bridge call.
        let result = unsafe {
            native_package_destroy_app_data(
                optional_ptr(volume_uuid.as_ref()),
                package_name.as_ptr(),
                user_id,
                flags,
                ce_data_inode,
                &mut category,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        installer_bridge_result("destroyAppData", result, category, &error)
    }

    fn destroy_app_profiles(&self, package_name: &str) -> Result<(), String> {
        let package_name = required_c_string(package_name, "package name")?;
        let mut error = [0 as c_char; 512];
        // SAFETY: the string and output buffer are live for the synchronous call.
        let result = unsafe {
            native_package_destroy_app_profiles(
                package_name.as_ptr(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        bridge_result("destroyAppProfiles", result, &error)
    }

    fn remove_package_dir(&self, package_name: &str, path: &Path) -> Result<(), String> {
        let package_name = required_c_string(package_name, "package name")?;
        let path = path
            .to_str()
            .ok_or_else(|| "package directory is not UTF-8".to_owned())?;
        let path = required_c_string(path, "package directory")?;
        let mut error = [0 as c_char; 512];
        // SAFETY: both strings and the output buffer are live for the synchronous call.
        let result = unsafe {
            native_package_remove_package_dir(
                package_name.as_ptr(),
                path.as_ptr(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        bridge_result("rmPackageDir", result, &error)
    }

    fn link_native_library_directory(
        &self,
        volume_uuid: Option<&str>,
        package_name: &str,
        native_library_path_32: &Path,
        user_id: i32,
    ) -> Result<(), InstallerFailure> {
        let volume_uuid = optional_c_string(volume_uuid, "volume UUID")?;
        let package_name = required_c_string(package_name, "package name")?;
        let mut category = 0;
        let path = native_library_path_32
            .to_str()
            .ok_or_else(|| "native-library directory is not UTF-8".to_owned())?;
        let path = required_c_string(path, "native-library directory")?;
        let mut error = [0 as c_char; 512];
        // SAFETY: all pointers remain valid for this synchronous bridge call.
        let result = unsafe {
            native_package_link_native_library_directory(
                optional_ptr(volume_uuid.as_ref()),
                package_name.as_ptr(),
                path.as_ptr(),
                user_id,
                &mut category,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        installer_bridge_result("linkNativeLibraryDirectory", result, category, &error)
    }
}

#[derive(Debug, Default)]
struct NativeKeystore;

impl NativeKeystore {
    fn service() -> Result<Strong<dyn IKeystoreMaintenance>, String> {
        binder::get_interface(KEYSTORE_MAINTENANCE_SERVICE)
            .map_err(|error| format!("cannot get maintenance service: {error:?}"))
    }
}

impl KeystoreBackend for NativeKeystore {
    fn ping(&self) -> Result<(), String> {
        let service = Self::service()?;
        service
            .as_binder()
            .ping_binder()
            .map_err(|error| format!("maintenance ping failed: {error:?}"))
    }

    fn clear_app_namespace(&self, uid: i64) -> Result<(), String> {
        Self::service()?
            .r#clearNamespace(Domain::APP, uid)
            .map_err(|error| format!("clearNamespace(APP, {uid}) failed: {error:?}"))
    }
}

fn validate_package(package: &AppDataPackage) -> Result<(), AppDataContractError> {
    if package.package_name.is_empty()
        || package.package_name.contains('/')
        || package.seinfo.is_empty()
        || package.target_sdk_version < 0
        || i32::try_from(package.app_id).is_err()
        || package
            .volume_uuid
            .as_ref()
            .map_or(false, |value| value.is_empty())
        || package
            .native_library_path_32
            .as_ref()
            .map_or(false, |path| !path.is_absolute())
    {
        return Err(contract("package AppData facts are malformed"));
    }
    required_c_string(&package.package_name, "package name").map_err(contract)?;
    required_c_string(&package.seinfo, "seinfo").map_err(contract)?;
    optional_c_string(package.volume_uuid.as_deref(), "volume UUID").map_err(contract)?;
    Ok(())
}

fn validate_prepare_users(users: &[AppDataPrepareUser]) -> Result<(), AppDataContractError> {
    let mut seen = BTreeSet::new();
    for user in users {
        checked_user_id(user.user_id)?;
        if user.storage_flags == 0 || user.storage_flags & !PREPARE_STORAGE_FLAGS != 0 {
            return Err(contract(format!(
                "user {} has invalid prepare storage flags 0x{:x}",
                user.user_id, user.storage_flags
            )));
        }
        if !seen.insert(user.user_id) {
            return Err(contract(format!("duplicate prepare user {}", user.user_id)));
        }
    }
    Ok(())
}

fn validate_cleanup_users(users: &[AppDataCleanupUser]) -> Result<(), AppDataContractError> {
    let mut seen = BTreeSet::new();
    for user in users {
        checked_user_id(user.user_id)?;
        if user.ce_data_inode < 0 {
            return Err(contract(format!(
                "user {} has a negative persisted CE inode",
                user.user_id
            )));
        }
        if !seen.insert(user.user_id) {
            return Err(contract(format!("duplicate cleanup user {}", user.user_id)));
        }
    }
    Ok(())
}

fn resolve_scope<'a>(
    scope: Option<&RemovalUserScope>,
    users: &'a [AppDataCleanupUser],
) -> Result<Vec<&'a AppDataCleanupUser>, AppDataContractError> {
    let Some(scope) = scope else {
        return Ok(Vec::new());
    };
    match scope {
        RemovalUserScope::AllUsers => {
            if users.is_empty() {
                return Err(contract(
                    "all-users cleanup requires an authoritative non-empty user snapshot",
                ));
            }
            Ok(users.iter().collect())
        }
        RemovalUserScope::Users(requested) => {
            let mut seen = BTreeSet::new();
            let mut selected = Vec::with_capacity(requested.len());
            for user_id in requested {
                if !seen.insert(*user_id) {
                    return Err(contract(format!(
                        "removal scope repeats Android user {user_id}"
                    )));
                }
                let user = users
                    .iter()
                    .find(|user| user.user_id == *user_id)
                    .ok_or_else(|| {
                        contract(format!(
                            "removal scope references missing Android user {user_id}"
                        ))
                    })?;
                selected.push(user);
            }
            Ok(selected)
        }
    }
}

fn checked_user_id(user_id: u32) -> Result<i32, AppDataContractError> {
    i32::try_from(user_id)
        .map_err(|_| contract(format!("Android user ID {user_id} exceeds installd's i32")))
}

fn checked_uid(user_id: u32, app_id: u32) -> Result<i64, AppDataContractError> {
    let uid = u64::from(user_id)
        .checked_mul(u64::from(PER_USER_RANGE))
        .and_then(|base| base.checked_add(u64::from(app_id)))
        .ok_or_else(|| contract("per-user application UID overflow"))?;
    i64::try_from(uid).map_err(|_| contract("per-user application UID exceeds Keystore i64"))
}

fn issue(operation: AppDataOperation, user_id: Option<u32>, message: impl fmt::Display) -> AppDataIssue {
    AppDataIssue {
        operation,
        user_id,
        message: message.to_string(),
    }
}

fn contract(message: impl Into<String>) -> AppDataContractError {
    AppDataContractError(message.into())
}

fn required_c_string(value: &str, field: &str) -> Result<CString, String> {
    if value.is_empty() {
        return Err(format!("{field} is empty"));
    }
    CString::new(value).map_err(|_| format!("{field} contains NUL"))
}

fn optional_c_string(value: Option<&str>, field: &str) -> Result<Option<CString>, String> {
    value
        .map(|value| required_c_string(value, field))
        .transpose()
}

fn optional_ptr(value: Option<&CString>) -> *const c_char {
    value.map_or(ptr::null(), |value| value.as_ptr())
}

fn bridge_result(operation: &str, result: i32, error: &[c_char]) -> Result<(), String> {
    if result == 0 {
        return Ok(());
    }
    // SAFETY: every bridge call NUL-terminates the live initialized buffer when it writes.
    let message = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
    Err(format!("{operation} failed ({result}): {message}"))
}

fn installer_bridge_result(operation: &str, result: i32, category: i32, error: &[c_char])
    -> Result<(), InstallerFailure> {
    bridge_result(operation, result, error).map_err(|message| match category {
        1 => InstallerFailure::Exception(message),
        2 => InstallerFailure::Error(message),
        _ => InstallerFailure::Native(message),
    })
}

extern "C" {
    fn native_package_installd_try_mount_data_mirror(
        volume_uuid: *const c_char,
        binder_exception: *mut i32,
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
    fn native_package_installd_ping(error_message: *mut c_char, error_message_size: usize) -> i32;
    fn native_package_installd_set_first_boot(
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
    fn native_package_installd_migrate_legacy_obb_data(
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
    fn native_package_installd_fixup_app_data(
        flags: i32,
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
    fn native_package_installd_cleanup_invalid_package_dirs(
        volume_uuid: *const c_char,
        user_id: i32,
        flags: i32,
        binder_exception: *mut i32,
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
    fn native_package_installd_migrate_app_data(
        volume_uuid: *const c_char,
        package_name: *const c_char,
        user_id: i32,
        storage_flag: i32,
        binder_exception: *mut i32,
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;

    fn native_package_create_app_data(
        volume_uuid: *const c_char,
        package_name: *const c_char,
        user_id: i32,
        flags: i32,
        app_id: i32,
        previous_app_id: i32,
        seinfo: *const c_char,
        target_sdk_version: i32,
        ce_data_inode: *mut i64,
        binder_exception: *mut i32,
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;

    fn native_package_create_app_data_batched(
        args: *const NativeCreateAppDataBatchArg,
        count: usize,
        context: *mut std::ffi::c_void,
        result: unsafe extern "C" fn(*mut std::ffi::c_void, usize, i64, i32, *const c_char, usize),
        failure: unsafe extern "C" fn(*mut std::ffi::c_void, i32, i32, i32, *const c_char, usize),
    ) -> i32;

    fn native_package_destroy_app_data(
        volume_uuid: *const c_char,
        package_name: *const c_char,
        user_id: i32,
        flags: i32,
        ce_data_inode: i64,
        binder_exception: *mut i32,
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;

    fn native_package_destroy_app_profiles(
        package_name: *const c_char,
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;

    fn native_package_remove_package_dir(
        package_name: *const c_char,
        package_dir: *const c_char,
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;

    fn native_package_link_native_library_directory(
        volume_uuid: *const c_char,
        package_name: *const c_char,
        native_library_path_32: *const c_char,
        user_id: i32,
        binder_exception: *mut i32,
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    #[derive(Clone, Debug, Eq, PartialEq)]
    enum InstalldCall {
        Ping,
        MigrateLegacyObbData,
        Create(u32, i32, String),
        Destroy(u32, i32, i64),
        Profiles,
        Remove(PathBuf),
        Link(u32),
    }

    #[derive(Default)]
    struct FakeInstalld {
        calls: Mutex<Vec<InstalldCall>>,
        creates: Mutex<VecDeque<Result<i64, String>>>,
        destroy_error: Mutex<Option<String>>,
    }

    impl InstalldBackend for FakeInstalld {
        fn ping(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push(InstalldCall::Ping);
            Ok(())
        }

        fn set_first_boot(&self) -> Result<(), String> {
            Ok(())
        }

        fn migrate_legacy_obb_data(&self) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(InstalldCall::MigrateLegacyObbData);
            Ok(())
        }

        fn fixup_app_data(&self, _flags: i32) -> Result<(), String> {
            Ok(())
        }

        fn cleanup_invalid_package_dirs(
            &self,
            _volume_uuid: Option<&str>,
            _user_id: i32,
            _flags: i32,
        ) -> Result<(), InstallerFailure> {
            Ok(())
        }

        fn migrate_app_data(
            &self,
            _volume_uuid: Option<&str>,
            _package_name: &str,
            _user_id: i32,
            _storage_flag: i32,
        ) -> Result<(), InstallerFailure> {
            Ok(())
        }

        fn create_app_data(
            &self,
            _package: &AppDataPackage,
            user_id: i32,
            flags: i32,
            _previous_app_id: i32,
            seinfo: &str,
        ) -> Result<i64, InstallerFailure> {
            self.calls.lock().unwrap().push(InstalldCall::Create(
                user_id as u32,
                flags,
                seinfo.to_owned(),
            ));
            self.creates.lock().unwrap().pop_front().unwrap_or(Ok(42))
                .map_err(InstallerFailure::from)
        }

        fn destroy_app_data(
            &self,
            _volume_uuid: Option<&str>,
            _package_name: &str,
            user_id: i32,
            flags: i32,
            ce_data_inode: i64,
        ) -> Result<(), InstallerFailure> {
            self.calls.lock().unwrap().push(InstalldCall::Destroy(
                user_id as u32,
                flags,
                ce_data_inode,
            ));
            self.destroy_error
                .lock()
                .unwrap()
                .clone()
                .map_or(Ok(()), |error| Err(InstallerFailure::from(error)))
        }

        fn destroy_app_profiles(&self, _package_name: &str) -> Result<(), String> {
            self.calls.lock().unwrap().push(InstalldCall::Profiles);
            Ok(())
        }

        fn remove_package_dir(&self, _package_name: &str, path: &Path) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(InstalldCall::Remove(path.to_owned()));
            Ok(())
        }

        fn link_native_library_directory(
            &self,
            _volume_uuid: Option<&str>,
            _package_name: &str,
            _native_library_path_32: &Path,
            user_id: i32,
        ) -> Result<(), InstallerFailure> {
            self.calls
                .lock()
                .unwrap()
                .push(InstalldCall::Link(user_id as u32));
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeKeystore {
        namespaces: Mutex<Vec<i64>>,
    }

    impl KeystoreBackend for FakeKeystore {
        fn ping(&self) -> Result<(), String> {
            Ok(())
        }

        fn clear_app_namespace(&self, uid: i64) -> Result<(), String> {
            self.namespaces.lock().unwrap().push(uid);
            Ok(())
        }
    }

    fn package() -> AppDataPackage {
        AppDataPackage {
            volume_uuid: None,
            package_name: "com.example.app".to_owned(),
            app_id: 10_042,
            seinfo: "default:targetSdkVersion=34".to_owned(),
            target_sdk_version: 34,
            uses_sdk_libraries: true,
            native_library_path_32: Some(PathBuf::from("/data/local/tmp")),
            no_app_data_storage: false,
        }
    }

    #[test]
    fn prepare_retries_after_destroy_and_links_only_for_ce() {
        let installd = Arc::new(FakeInstalld::default());
        installd.creates.lock().unwrap().extend([
            Err("first create failed".to_owned()),
            Ok(77),
            Ok(-1),
        ]);
        let keystore = Arc::new(FakeKeystore::default());
        let owner = PackageDataOwner::with_backends(installd.clone(), keystore);

        let report = owner
            .prepare_package_data(
                &package(),
                &[
                    AppDataPrepareUser {
                        user_id: 0,
                        storage_flags: STORAGE_DE | STORAGE_CE,
                        instant_app: false,
                    },
                    AppDataPrepareUser {
                        user_id: 10,
                        storage_flags: STORAGE_DE,
                        instant_app: true,
                    },
                ],
            )
            .unwrap();

        assert_eq!(report.ce_data_inodes, BTreeMap::from([(0, 77), (10, -1)]));
        assert_eq!(report.issues.len(), 1);
        assert_eq!(report.issues[0].operation, AppDataOperation::CreateAppData);
        assert_eq!(
            installd.calls.lock().unwrap().as_slice(),
            [
                InstalldCall::Create(
                    0,
                    STORAGE_DE | STORAGE_CE | STORAGE_SDK,
                    "default:targetSdkVersion=34:complete".to_owned(),
                ),
                InstalldCall::Destroy(0, STORAGE_DE | STORAGE_CE, 0),
                InstalldCall::Create(
                    0,
                    STORAGE_DE | STORAGE_CE | STORAGE_SDK,
                    "default:targetSdkVersion=34:complete".to_owned(),
                ),
                InstalldCall::Link(0),
                InstalldCall::Create(
                    10,
                    STORAGE_DE | STORAGE_SDK,
                    "default:targetSdkVersion=34:ephemeralapp:complete".to_owned(),
                ),
            ]
        );
    }

    #[test]
    fn legacy_obb_migration_delegates_only_to_installd() {
        let installd = Arc::new(FakeInstalld::default());
        let owner =
            PackageDataOwner::with_backends(installd.clone(), Arc::new(FakeKeystore::default()));

        owner.migrate_legacy_obb_data().unwrap();

        assert_eq!(
            installd.calls.lock().unwrap().as_slice(),
            [InstalldCall::MigrateLegacyObbData]
        );
    }

    #[test]
    fn cleanup_calls_profiles_data_and_per_user_keystore_with_best_effort_failures() {
        let installd = Arc::new(FakeInstalld::default());
        *installd.destroy_error.lock().unwrap() = Some("destroy failed".to_owned());
        let keystore = Arc::new(FakeKeystore::default());
        let owner = PackageDataOwner::with_backends(installd.clone(), keystore.clone());
        let users = [
            AppDataCleanupUser {
                user_id: 0,
                ce_data_inode: 11,
            },
            AppDataCleanupUser {
                user_id: 10,
                ce_data_inode: 22,
            },
        ];

        let report = owner
            .execute_cleanup_scopes(
                &package(),
                Some(&RemovalUserScope::AllUsers),
                Some(&RemovalUserScope::Users(vec![10])),
                true,
                &users,
            )
            .unwrap();

        assert_eq!(
            installd.calls.lock().unwrap().as_slice(),
            [
                InstalldCall::Profiles,
                InstalldCall::Destroy(0, REMOVE_STORAGE_FLAGS, 11),
                InstalldCall::Destroy(10, REMOVE_STORAGE_FLAGS, 22),
            ]
        );
        assert_eq!(keystore.namespaces.lock().unwrap().as_slice(), [1_010_042]);
        assert_eq!(report.issues.len(), 2);
        assert!(report
            .issues
            .iter()
            .all(|issue| issue.operation == AppDataOperation::DestroyAppData));
    }

    #[test]
    fn cleanup_scope_is_prevalidated_and_uid_mapping_matches_android() {
        let users = [
            AppDataCleanupUser {
                user_id: 0,
                ce_data_inode: 11,
            },
            AppDataCleanupUser {
                user_id: 10,
                ce_data_inode: 22,
            },
        ];
        assert_eq!(
            resolve_scope(Some(&RemovalUserScope::Users(vec![10])), &users)
                .unwrap()
                .iter()
                .map(|user| user.ce_data_inode)
                .collect::<Vec<_>>(),
            [22]
        );
        assert_eq!(checked_uid(10, 10_042).unwrap(), 1_010_042);
        assert!(resolve_scope(Some(&RemovalUserScope::Users(vec![11])), &users).is_err());
    }

    #[test]
    fn malformed_prepare_batch_makes_no_owner_calls() {
        let installd = Arc::new(FakeInstalld::default());
        let owner =
            PackageDataOwner::with_backends(installd.clone(), Arc::new(FakeKeystore::default()));
        assert!(owner
            .prepare_package_data(
                &package(),
                &[
                    AppDataPrepareUser {
                        user_id: 0,
                        storage_flags: STORAGE_DE,
                        instant_app: false,
                    },
                    AppDataPrepareUser {
                        user_id: 0,
                        storage_flags: STORAGE_DE,
                        instant_app: false,
                    },
                ],
            )
            .is_err());
        assert!(installd.calls.lock().unwrap().is_empty());
    }

    #[cfg(target_os = "android")]
    #[test]
    fn live_reference_native_data_authorities_are_read_only_reachable() {
        PackageDataOwner::native().ping_authorities().unwrap();
    }
}

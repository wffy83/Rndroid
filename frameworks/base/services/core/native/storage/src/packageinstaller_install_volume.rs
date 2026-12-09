// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StorageManager's live API-34 install-volume input for PackageInstaller.
//!
//! PackageInstaller owns the install-location decision and supplies its sealed inbound caller
//! facts for every capacity query. This adapter retains only Storage-owned volume traversal and
//! capacity arithmetic. It does not retain a selected volume, an AppOps result, a Settings value,
//! a Package/User snapshot, or a second StorageStats authority.

use crate::native_appops_service::NativeStorageStatsAppOpsSource;
use native_framework::native_handler_runtime;
use crate::native_appops_state::{MODE_ALLOWED, MODE_DEFAULT};
use crate::native_installer::NativeInstaller;
use crate::native_package_installer::{
    PackageInstallerInstallVolumeCallerContext, PackageInstallerInstallVolumeStorageSource,
    PackageInstallerPrivateVolume,
};
use crate::native_package_service::{PackageProcessStorageFactsSource, PackageProcessStorageProjection};
use crate::native_package_service::{
    PackageFreeStorageAuthority, PackageFreeStorageStorageSource, JournalFailure,
};
use crate::native_permission_manager::system_server::PermissionSettingsProviderProjection;
use native_settings_provider_storage_cache_reserve_device_config::NativeStorageCacheReserveDeviceConfigProjection;
use native_framework::native_storage_manager_client::{compute_storage_cache_bytes, StorageCacheBytesSnapshot};
use crate::native_storage_process::{
    packageinstaller_stage::PackageInstallerStageAllocator, ProcessStorageSnapshotAdapter,
    StorageManagerFreeCache, StorageMountedWritablePrivateVolumeProjection,
};
use crate::native_user_storage_reset_facts::{UserStorageResetFactsSnapshot, UserStorageResetFactsSource};
use std::collections::BTreeSet;
use std::ffi::CString;
use std::mem::MaybeUninit;
use std::path::Path;
use std::sync::Arc;

const PER_USER_RANGE: u32 = 100_000;
const SYSTEM_UID: u32 = 1_000;
const INSTALLER_FLAG_USE_QUOTA: i32 = 0x1000;
const STORAGE_MANAGER_FLAG_ALLOCATE_AGGRESSIVE: i32 = 1;
const STORAGE_MANAGER_FLAG_ALLOCATE_NON_CACHE_ONLY: i32 = 1 << 3;
const STORAGE_MANAGER_FLAG_ALLOCATE_CACHE_ONLY: i32 = 1 << 4;
const STORAGE_MANAGER_PI_ALLOWED_ALLOCATE_FLAGS: i32 = STORAGE_MANAGER_FLAG_ALLOCATE_AGGRESSIVE
    | STORAGE_MANAGER_FLAG_ALLOCATE_NON_CACHE_ONLY
    | STORAGE_MANAGER_FLAG_ALLOCATE_CACHE_ONLY;
const PACKAGE_USAGE_STATS_PERMISSION: &str = "android.permission.PACKAGE_USAGE_STATS";
const ALLOCATE_AGGRESSIVE_PERMISSION: &str = "android.permission.ALLOCATE_AGGRESSIVE";
const DISABLE_QUOTA_PROPERTY: &str = "fw.disable_quota";

/// Storage's three live `Settings.Global` inputs for low/full reserve arithmetic.
///
/// Implementations perform fresh typed reads through the published SettingsProvider path. This
/// interface owns no defaults or cache; those remain with the Settings client matching the
/// corresponding API-34 `Settings.Global.getInt/getLong` calls.
pub trait StorageLowFullReserveSettingsSource: Send + Sync {
    /// Current `SYS_STORAGE_THRESHOLD_PERCENTAGE`, including Settings' API-34 default.
    fn storage_threshold_percentage(&self) -> Result<i32, String>;
    /// Current `SYS_STORAGE_THRESHOLD_MAX_BYTES`, including Settings' API-34 default.
    fn storage_threshold_max_bytes(&self) -> Result<i64, String>;
    /// Current `SYS_STORAGE_FULL_THRESHOLD_BYTES`, including Settings' API-34 default.
    fn storage_full_threshold_bytes(&self) -> Result<i64, String>;
}

/// All existing owner-local inputs needed by Storage's PI-specific capacity adapter.
///
/// Integration obtains every handle from its already-composed owner and passes it once while
/// constructing the unpublished system-server graph. None of these fields is a cache, fallback
/// authority, or callback registration owned by this adapter.
pub struct NativePackageInstallerInstallVolumeStorageDependencies {
    /// Storage's current ordered, generation-bound mounted-private-volume projection.
    pub storage: ProcessStorageSnapshotAdapter,
    /// AppOps' synchronous `OP_GET_USAGE_STATS` note used by the StorageStats cache path.
    pub app_ops_storage_stats: NativeStorageStatsAppOpsSource,
    /// Permission's live `Context.checkPermission` projection for Stats/default and aggressive
    /// allocation permission fallbacks.
    pub permissions: PermissionSettingsProviderProjection,
    /// SettingsProvider's process-shared DeviceConfig view for cache reserve arithmetic.
    pub cache_reserve_device_config: NativeStorageCacheReserveDeviceConfigProjection,
    /// SettingsProvider's published Global view for low/full reserve arithmetic.
    pub low_full_reserve_settings: Arc<dyn StorageLowFullReserveSettingsSource>,
    /// The one process-shared Native Installer lifecycle and installd method surface.
    pub installer: Arc<NativeInstaller>,
    /// User's live `getUsers()`-equivalent roster and currentness source.
    pub user_storage_reset_facts: Arc<dyn UserStorageResetFactsSource>,
    /// Package's live per-user app-ID source used by installd `getUserSize`.
    pub package_process_storage_facts: Arc<PackageProcessStorageFactsSource>,
}

/// Storage's concrete `PackageInstallerInstallVolumeStorageSource` implementation.
///
/// Every operation re-reads the relevant live owner facts. In particular, this type never saves a
/// volume list or a capacity result across a PI call, and it rejects a volume lifecycle transition
/// detected after an allocation calculation rather than returning a stale result.
pub struct NativePackageInstallerInstallVolumeStorageSource {
    storage: ProcessStorageSnapshotAdapter,
    app_ops_storage_stats: NativeStorageStatsAppOpsSource,
    permissions: PermissionSettingsProviderProjection,
    cache_reserve_device_config: NativeStorageCacheReserveDeviceConfigProjection,
    low_full_reserve_settings: Arc<dyn StorageLowFullReserveSettingsSource>,
    installer: Arc<NativeInstaller>,
    user_storage_reset_facts: Arc<dyn UserStorageResetFactsSource>,
    package_process_storage_facts: Arc<PackageProcessStorageFactsSource>,
}

#[derive(Clone, Copy)]
struct StorageAllocationCaller<'a> {
    uid: u32,
    pid: i32,
    package_name: &'a str,
}

impl<'a> StorageAllocationCaller<'a> {
    fn from_install_volume(
        caller: &'a PackageInstallerInstallVolumeCallerContext,
    ) -> Result<Self, String> {
        Ok(Self {
            uid: caller_uid(caller)?,
            pid: caller.calling_pid(),
            package_name: caller.calling_package_name(),
        })
    }

    fn system_server() -> Result<Self, String> {
        let pid = unsafe { libc::getpid() };
        if pid <= 0 {
            return Err("Storage allocation observed an invalid system_server PID".to_owned());
        }
        Ok(Self {
            uid: SYSTEM_UID,
            pid,
            package_name: "android",
        })
    }
}

impl NativePackageInstallerInstallVolumeStorageSource {
    /// Constructs the single Storage-to-PI adapter from existing live owner projections.
    pub fn new(dependencies: NativePackageInstallerInstallVolumeStorageDependencies) -> Self {
        Self {
            storage: dependencies.storage,
            app_ops_storage_stats: dependencies.app_ops_storage_stats,
            permissions: dependencies.permissions,
            cache_reserve_device_config: dependencies.cache_reserve_device_config,
            low_full_reserve_settings: dependencies.low_full_reserve_settings,
            installer: dependencies.installer,
            user_storage_reset_facts: dependencies.user_storage_reset_facts,
            package_process_storage_facts: dependencies.package_process_storage_facts,
        }
    }

    fn private_volume_projection(
        &self,
    ) -> Result<StorageMountedWritablePrivateVolumeProjection, String> {
        self.storage
            .mounted_writable_private_volume_projection()
            .map_err(|error| format!("Storage install-volume projection is unavailable: {error}"))
    }

    fn ensure_private_volume_projection_current(
        &self,
        projection: &StorageMountedWritablePrivateVolumeProjection,
    ) -> Result<(), String> {
        match self
            .storage
            .mounted_writable_private_volume_projection_is_current(projection)
            .map_err(|error| {
                format!("Storage install-volume projection currentness check failed: {error}")
            })? {
            true => Ok(()),
            false => Err(
                "Storage install-volume projection changed during PackageInstaller operation"
                    .to_owned(),
            ),
        }
    }

    fn path_for_volume(
        &self,
        projection: &StorageMountedWritablePrivateVolumeProjection,
        volume_uuid: Option<&str>,
    ) -> Result<String, String> {
        validate_private_volume_uuid(volume_uuid)?;
        projection
            .mounts()
            .iter()
            .find(|mount| mount.volume_uuid.as_deref() == volume_uuid)
            .map(|mount| mount.data_root.clone())
            .ok_or_else(|| {
                format!(
                    "Storage has no current mounted-writable private volume for UUID {volume_uuid:?}"
                )
            })
    }

    fn adjust_pi_allocate_flags(
        &self,
        caller: StorageAllocationCaller<'_>,
        flags: i32,
    ) -> Result<i32, String> {
        if flags & !STORAGE_MANAGER_PI_ALLOWED_ALLOCATE_FLAGS != 0 {
            return Err(format!(
                "PackageInstaller supplied unsupported Storage allocation flags {flags:#x}"
            ));
        }
        if flags & STORAGE_MANAGER_FLAG_ALLOCATE_NON_CACHE_ONLY != 0
            && flags & STORAGE_MANAGER_FLAG_ALLOCATE_CACHE_ONLY != 0
        {
            return Err(
                "PackageInstaller supplied mutually-exclusive Storage cache allocation flags"
                    .to_owned(),
            );
        }
        if flags & STORAGE_MANAGER_FLAG_ALLOCATE_AGGRESSIVE == 0 {
            return Ok(flags);
        }

        let calling_uid = caller.uid;
        let granted = self
            .permissions
            .check_permission(
                ALLOCATE_AGGRESSIVE_PERMISSION,
                caller.pid,
                calling_uid,
            )
            .map_err(|error| {
                format!(
                    "Storage aggressive-allocation permission check for PackageInstaller caller failed: {error}"
                )
            })?;
        if granted {
            Ok(flags)
        } else {
            Err(format!(
                "Storage: caller UID {calling_uid} lacks {ALLOCATE_AGGRESSIVE_PERMISSION}"
            ))
        }
    }

    fn enforce_stats_permission(
        &self,
        caller: StorageAllocationCaller<'_>,
    ) -> Result<(), String> {
        let calling_uid = caller.uid;
        let mode = self
            .app_ops_storage_stats
            .note_get_usage_stats(
                calling_uid,
                caller.pid,
                caller.package_name,
            )
            .map_err(|error| {
                format!("StorageStats usage-stats AppOps note for PackageInstaller caller failed: {error}")
            })?;
        if mode == MODE_ALLOWED {
            return Ok(());
        }
        if mode == MODE_DEFAULT {
            let granted = self
                .permissions
                .check_permission(
                    PACKAGE_USAGE_STATS_PERMISSION,
                    caller.pid,
                    calling_uid,
                )
                .map_err(|error| {
                    format!(
                        "StorageStats PACKAGE_USAGE_STATS fallback for PackageInstaller caller failed: {error}"
                    )
                })?;
            if granted {
                return Ok(());
            }
            return Err(format!(
                "Caller does not have {PACKAGE_USAGE_STATS_PERMISSION}; callingPackage={}, callingUid={calling_uid}",
                caller.package_name
            ));
        }
        Err(format!(
            "Package {} from UID {calling_uid} blocked by usage-stats AppOps mode {mode}",
            caller.package_name
        ))
    }

    fn cache_total_bytes(
        &self,
        caller: StorageAllocationCaller<'_>,
        volume_uuid: Option<&str>,
    ) -> Result<i64, String> {
        // This is the StorageStatsService.getCacheBytes permission boundary. It must note once
        // before the User loop, not once per user-size installd call.
        self.enforce_stats_permission(caller)?;
        let user_snapshot = self
            .user_storage_reset_facts
            .snapshot()
            .map_err(|error| format!("StorageStats User roster is unavailable: {error}"))?;
        validate_user_snapshot(&user_snapshot)?;
        let package_projection =
            self.package_process_storage_facts
                .snapshot()
                .map_err(|error| {
                    format!("StorageStats Package app-ID projection is unavailable: {error}")
                })?;
        if package_projection.generation() == 0 {
            return Err("StorageStats Package app-ID projection has generation zero".to_owned());
        }

        let mut cache_total = 0_i64;
        for user in &user_snapshot.users {
            let user_id = i32::try_from(user.user_id).map_err(|_| {
                format!(
                    "StorageStats user ID {} exceeds Android's signed range",
                    user.user_id
                )
            })?;
            let app_ids = app_ids_for_user(&package_projection, user.user_id)?;
            let sizes = self
                .installer
                .get_user_size(
                    volume_uuid,
                    user_id,
                    installer_size_flags()?,
                    &app_ids,
                )
                .map_err(|error| {
                    format!(
                        "StorageStats installd getUserSize failed for user {user_id}, volume {volume_uuid:?}: {error}"
                    )
                })?;
            // StorageStatsService's Java long accumulator intentionally has normal two's-complement
            // overflow semantics; preserve that behavior rather than inventing a saturation rule.
            cache_total = cache_total.wrapping_add(sizes.cache_bytes);
        }

        match self
            .user_storage_reset_facts
            .is_current(&user_snapshot)
            .map_err(|error| {
                format!("StorageStats User roster currentness check failed: {error}")
            })? {
            true => {}
            false => {
                return Err(
                    "StorageStats User roster changed during PackageInstaller capacity query"
                        .to_owned(),
                )
            }
        }
        match self
            .package_process_storage_facts
            .generation_is_current(package_projection.generation())
            .map_err(|error| {
                format!("StorageStats Package app-ID currentness check failed: {error}")
            })? {
            true => Ok(cache_total),
            false => Err(
                "StorageStats Package app-ID projection changed during PackageInstaller capacity query"
                    .to_owned(),
            ),
        }
    }

    fn storage_low_bytes(&self, path: &str) -> Result<i64, String> {
        // Keep API-34's Settings -> File -> Settings call order. The typed Settings client
        // preserves each key's own default and provider-publication currentness behavior.
        let low_percent = i64::from(
            self.low_full_reserve_settings
                .storage_threshold_percentage()
                .map_err(|error| format!("Storage low-threshold percentage read failed: {error}"))?,
        );
        let low_bytes = total_space_bytes(path)?.wrapping_mul(low_percent) / 100;
        let max_low_bytes = self
            .low_full_reserve_settings
            .storage_threshold_max_bytes()
            .map_err(|error| format!("Storage low-threshold maximum read failed: {error}"))?;
        Ok(low_bytes.min(max_low_bytes))
    }

    fn storage_full_bytes(&self) -> Result<i64, String> {
        self.low_full_reserve_settings
            .storage_full_threshold_bytes()
            .map_err(|error| format!("Storage full-threshold read failed: {error}"))
    }

    fn storage_cache_bytes(&self, path: &str, flags: i32) -> Result<i64, String> {
        if flags & STORAGE_MANAGER_FLAG_ALLOCATE_AGGRESSIVE != 0 {
            return Ok(0);
        }

        // API-34's PI path cannot supply the public IStorageManager defy-reserve flags. Keeping
        // that foreign entry point out of this private adapter prevents a second Storage authority
        // or an ambient-Binder camera AppOps query from being invented here.
        let storage_threshold_percent_high =
            self.cache_reserve_device_config
                .storage_threshold_percent_high()
                .map_err(|error| {
                    format!("Storage cache high-threshold DeviceConfig read failed: {error}")
                })?
                .value();
        let cache_reserve_percent_high = self
            .cache_reserve_device_config
            .cache_reserve_percent_high()
            .map_err(|error| {
                format!("Storage cache high-reserve DeviceConfig read failed: {error}")
            })?
            .value();
        let cache_reserve_percent_low = self
            .cache_reserve_device_config
            .cache_reserve_percent_low()
            .map_err(|error| {
                format!("Storage cache low-reserve DeviceConfig read failed: {error}")
            })?
            .value();
        let total_bytes = total_space_bytes(path)?;
        let usable_bytes = usable_space_bytes(path)?;
        let storage_threshold_low_bytes = self.storage_low_bytes(path)?;
        Ok(compute_storage_cache_bytes(StorageCacheBytesSnapshot {
            threshold_percent_high: storage_threshold_percent_high,
            reserve_percent_high: cache_reserve_percent_high,
            reserve_percent_low: cache_reserve_percent_low,
            total_bytes,
            usable_bytes,
            threshold_low_bytes: storage_threshold_low_bytes,
        }))
    }

    fn get_allocatable_bytes_for_projection(
        &self,
        caller: StorageAllocationCaller<'_>,
        projection: &StorageMountedWritablePrivateVolumeProjection,
        volume_uuid: Option<&str>,
        flags: i32,
    ) -> Result<i64, String> {
        let flags = self.adjust_pi_allocate_flags(caller, flags)?;
        let path = self.path_for_volume(projection, volume_uuid)?;
        let mut usable = 0_i64;
        let mut low_reserved = 0_i64;
        let mut full_reserved = 0_i64;
        let mut cache_clearable = 0_i64;

        if flags & STORAGE_MANAGER_FLAG_ALLOCATE_CACHE_ONLY == 0 {
            usable = usable_space_bytes(&path)?;
            low_reserved = self.storage_low_bytes(&path)?;
            full_reserved = self.storage_full_bytes()?;
        }

        if flags & STORAGE_MANAGER_FLAG_ALLOCATE_NON_CACHE_ONLY == 0
            && self
                .installer
                .is_quota_supported(volume_uuid)
                .map_err(|error| {
                    format!(
                        "StorageStats installd quota-support query failed for volume {volume_uuid:?}: {error}"
                    )
                })?
        {
            let cache_total = self.cache_total_bytes(caller, volume_uuid)?;
            let cache_reserved = self.storage_cache_bytes(&path, flags)?;
            cache_clearable = cache_total.wrapping_sub(cache_reserved).max(0);
        }

        let reserved = if flags & STORAGE_MANAGER_FLAG_ALLOCATE_AGGRESSIVE != 0 {
            full_reserved
        } else {
            low_reserved
        };
        Ok(usable
            .wrapping_add(cache_clearable)
            .wrapping_sub(reserved)
            .max(0))
    }

    fn volume_uuid_for_fd(
        &self,
        projection: &StorageMountedWritablePrivateVolumeProjection,
        fd: i32,
    ) -> Result<Option<String>, String> {
        if fd < 0 {
            return Err("Storage allocation received a negative file descriptor".to_owned());
        }
        let path = std::fs::read_link(format!("/proc/self/fd/{fd}"))
            .map_err(|error| format!("Storage failed to resolve allocation fd {fd}: {error}"))?;
        if !path.is_absolute() {
            return Err("Storage allocation fd resolved to a non-absolute path".to_owned());
        }
        projection
            .mounts()
            .iter()
            .filter(|mount| path.starts_with(Path::new(&mount.data_root)))
            .max_by_key(|mount| Path::new(&mount.data_root).components().count())
            .map(|mount| mount.volume_uuid.clone())
            .ok_or_else(|| {
                format!(
                    "Storage allocation fd path {:?} is outside every mounted private volume",
                    path
                )
            })
    }

    fn allocate_storage_bytes(
        &self,
        package: &PackageFreeStorageAuthority,
        projection: &StorageMountedWritablePrivateVolumeProjection,
        volume_uuid: Option<&str>,
        bytes: i64,
        flags: i32,
    ) -> Result<(), JournalFailure> {
        let caller = StorageAllocationCaller::system_server()?;
        let flags = self.adjust_pi_allocate_flags(caller, flags)?;
        let allocatable = self.get_allocatable_bytes_for_projection(
            caller,
            projection,
            volume_uuid,
            flags | STORAGE_MANAGER_FLAG_ALLOCATE_NON_CACHE_ONLY,
        )?;
        if bytes > allocatable {
            let cache_clearable = self.get_allocatable_bytes_for_projection(
                caller,
                projection,
                volume_uuid,
                flags | STORAGE_MANAGER_FLAG_ALLOCATE_CACHE_ONLY,
            )?;
            if bytes > allocatable.wrapping_add(cache_clearable) {
                return Err(format!(
                    "Failed to allocate {bytes} because only {} bytes are allocatable",
                    allocatable.wrapping_add(cache_clearable)
                ).into());
            }
        }
        let path = self.path_for_volume(projection, volume_uuid)?;
        let reserve = if flags & STORAGE_MANAGER_FLAG_ALLOCATE_AGGRESSIVE != 0 {
            self.storage_full_bytes()?
        } else {
            self.storage_low_bytes(&path)?
        };
        package.free_storage(volume_uuid, bytes.wrapping_add(reserve), flags)
    }
}

impl PackageInstallerInstallVolumeStorageSource
    for NativePackageInstallerInstallVolumeStorageSource
{
    fn ensure_ready(&self) -> Result<(), String> {
        let projection = self.private_volume_projection()?;
        self.ensure_private_volume_projection_current(&projection)
    }

    fn mounted_writable_private_volumes(
        &self,
    ) -> Result<Vec<PackageInstallerPrivateVolume>, String> {
        let projection = self.private_volume_projection()?;
        let volumes = projection
            .mounts()
            .iter()
            .map(|mount| {
                validate_private_volume_uuid(mount.volume_uuid.as_deref())?;
                if !canonical_absolute_path(&mount.data_root) {
                    return Err("Storage returned a non-canonical private-volume root".to_owned());
                }
                Ok(PackageInstallerPrivateVolume {
                    internal: mount.volume_uuid.is_none(),
                    volume_uuid: mount.volume_uuid.clone(),
                    canonical_path: mount.data_root.clone(),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        self.ensure_private_volume_projection_current(&projection)?;
        Ok(volumes)
    }

    fn uuid_for_path(&self, canonical_path: &str) -> Result<Option<String>, String> {
        if !canonical_absolute_path(canonical_path) {
            return Err(
                "PackageInstaller requested a non-canonical install-volume path".to_owned(),
            );
        }
        let projection = self.private_volume_projection()?;
        let volume_uuid = projection
            .mounts()
            .iter()
            .find(|mount| mount.data_root == canonical_path)
            .map(|mount| mount.volume_uuid.clone())
            .ok_or_else(|| {
                format!(
                    "Storage has no current mounted-writable private volume for path {canonical_path:?}"
                )
            })?;
        self.ensure_private_volume_projection_current(&projection)?;
        Ok(volume_uuid)
    }

    fn get_allocatable_bytes(
        &self,
        caller: &PackageInstallerInstallVolumeCallerContext,
        volume_uuid: Option<&str>,
        storage_allocate_flags: i32,
    ) -> Result<i64, String> {
        let projection = self.private_volume_projection()?;
        let caller = StorageAllocationCaller::from_install_volume(caller)?;
        let allocatable = self.get_allocatable_bytes_for_projection(
            caller,
            &projection,
            volume_uuid,
            storage_allocate_flags,
        )?;
        self.ensure_private_volume_projection_current(&projection)?;
        Ok(allocatable)
    }
}

/// Storage's live capacity and `StorageManagerInternal.freeCache` projection consumed by
/// PackageManagerService.freeStorage. Both handles name the unique production composition.
pub struct NativePackageFreeStorageSource {
    storage: ProcessStorageSnapshotAdapter,
    free_cache: Arc<dyn StorageManagerFreeCache>,
}

impl NativePackageFreeStorageSource {
    /// Joins Storage's immutable live-volume projection with its sole session-controller cache
    /// endpoint. No volume or capacity value is retained by this adapter.
    pub fn new(
        storage: ProcessStorageSnapshotAdapter,
        free_cache: Arc<dyn StorageManagerFreeCache>,
    ) -> Self {
        Self { storage, free_cache }
    }
}

impl PackageFreeStorageStorageSource for NativePackageFreeStorageSource {
    fn usable_space_bytes(&self, volume_uuid: Option<&str>) -> Result<i64, String> {
        validate_private_volume_uuid(volume_uuid)?;
        let projection = self
            .storage
            .mounted_writable_private_volume_projection()
            .map_err(|error| format!("Storage free-space projection unavailable: {error}"))?;
        let path = projection
            .mounts()
            .iter()
            .find(|mount| mount.volume_uuid.as_deref() == volume_uuid)
            .map(|mount| mount.data_root.as_str())
            .ok_or_else(|| format!("Storage volume {volume_uuid:?} is not mounted writable"))?;
        let usable = usable_space_bytes(path)?;
        if !self
            .storage
            .mounted_writable_private_volume_projection_is_current(&projection)
            .map_err(|error| format!("Storage free-space currentness check failed: {error}"))?
        {
            return Err("Storage volume changed during Package free-space query".to_owned());
        }
        Ok(usable)
    }

    fn free_cache(&self, volume_uuid: Option<&str>, bytes: i64) -> Result<(), JournalFailure> {
        validate_private_volume_uuid(volume_uuid)?;
        if bytes < 0 {
            return Err("StorageManagerInternal.freeCache received negative bytes".to_owned().into());
        }
        self.free_cache.free_cache(volume_uuid, bytes).map_err(JournalFailure::Original)
    }
}

/// Concrete implementation of `StorageManager.allocateBytes(fd, ...)` for PI stage writes.
pub struct NativePackageInstallerStageAllocator {
    storage: Arc<NativePackageInstallerInstallVolumeStorageSource>,
    package: PackageFreeStorageAuthority,
}

impl NativePackageInstallerStageAllocator {
    /// Binds allocation arithmetic to the same Storage source used for install placement and to
    /// PackageManagerInternal's one free-storage authority.
    pub fn new(
        storage: Arc<NativePackageInstallerInstallVolumeStorageSource>,
        package: PackageFreeStorageAuthority,
    ) -> Self {
        Self { storage, package }
    }

    fn allocate_fd(&self, fd: i32, bytes: i64, flags: i32) -> Result<(), JournalFailure> {
        if fd < 0 || bytes <= 0 {
            return Err("StorageManager.allocateBytes received invalid fd or size".to_owned().into());
        }
        let projection = self.storage.private_volume_projection()?;
        let volume_uuid = self.storage.volume_uuid_for_fd(&projection, fd)?;
        for _ in 0..3 {
            let mut stat = MaybeUninit::<libc::stat>::zeroed();
            if unsafe { libc::fstat(fd, stat.as_mut_ptr()) } != 0 {
                return Err(format!(
                    "StorageManager fstat failed: {}",
                    std::io::Error::last_os_error()
                ).into());
            }
            let stat = unsafe { stat.assume_init() };
            let have_bytes = stat.st_blocks.wrapping_mul(512);
            let need_bytes = bytes.wrapping_sub(have_bytes);
            if need_bytes > 0 {
                self.storage.allocate_storage_bytes(
                    &self.package,
                    &projection,
                    volume_uuid.as_deref(),
                    need_bytes,
                    flags,
                )?;
            }
            let status = unsafe { libc::posix_fallocate(fd, 0, bytes) };
            if status == 0 {
                self.storage
                    .ensure_private_volume_projection_current(&projection)?;
                return Ok(());
            }
            if status == libc::ENOSYS || status == libc::ENOTSUP {
                if unsafe { libc::ftruncate(fd, bytes) } == 0 {
                    self.storage
                        .ensure_private_volume_projection_current(&projection)?;
                    return Ok(());
                }
                return Err(format!(
                    "StorageManager ftruncate fallback failed: {}",
                    std::io::Error::last_os_error()
                ).into());
            }
            if status != libc::ENOSPC {
                return Err(format!(
                    "StorageManager posix_fallocate failed: {}",
                    std::io::Error::from_raw_os_error(status)
                ).into());
            }
            log::warn!("StorageManager allocation returned ENOSPC; retrying");
        }
        Err(format!(
            "StorageManager could not allocate {bytes} bytes for fd {fd} after three attempts"
        ).into())
    }
}

impl PackageInstallerStageAllocator for NativePackageInstallerStageAllocator {
    fn allocate_bytes(
        &self,
        target_fd: i32,
        length_bytes: i64,
        request: &crate::native_package_installer::StageWriteRequest,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        let result = (|| -> Result<(), JournalFailure> {
            request.validate_allocation_facts()?;
            self.allocate_fd(target_fd, length_bytes, request.storage_allocate_flags())
        })();
        result.map_err(JournalFailure::into_callback_failure)
    }
}

fn caller_uid(caller: &PackageInstallerInstallVolumeCallerContext) -> Result<u32, String> {
    u32::try_from(caller.calling_uid()).map_err(|_| {
        format!(
            "PackageInstaller install-volume caller UID {} is outside Android's unsigned range",
            caller.calling_uid()
        )
    })
}

fn validate_private_volume_uuid(volume_uuid: Option<&str>) -> Result<(), String> {
    if volume_uuid.map_or(false, |uuid| {
        uuid.is_empty() || uuid.contains('/') || uuid.contains('\\') || uuid.contains('\0')
    }) {
        Err("Storage private-volume UUID is invalid".to_owned())
    } else {
        Ok(())
    }
}

fn canonical_absolute_path(value: &str) -> bool {
    if value.is_empty() || value.contains('\0') || value == "/" {
        return false;
    }
    value.starts_with('/')
        && !value.ends_with('/')
        && value
            .split('/')
            .skip(1)
            .all(|component| !component.is_empty() && component != "." && component != "..")
}

fn validate_user_snapshot(snapshot: &UserStorageResetFactsSnapshot) -> Result<(), String> {
    if snapshot.generation.user_generation == 0 {
        return Err("StorageStats User roster has generation zero".to_owned());
    }
    let mut previous_user_id = None;
    for user in &snapshot.users {
        if previous_user_id >= Some(user.user_id) {
            return Err("StorageStats User roster is not strictly ascending".to_owned());
        }
        previous_user_id = Some(user.user_id);
    }
    Ok(())
}

fn app_ids_for_user(
    projection: &PackageProcessStorageProjection,
    user_id: u32,
) -> Result<Vec<i32>, String> {
    let mut app_ids = BTreeSet::new();
    for uid_facts in projection.uids() {
        let uid = uid_facts.uid();
        if uid / PER_USER_RANGE != user_id {
            continue;
        }
        if uid_facts.packages().next().is_none() {
            return Err(format!(
                "StorageStats Package app-ID projection has an empty UID group {uid}"
            ));
        }
        let app_id = uid % PER_USER_RANGE;
        let app_id = i32::try_from(app_id).map_err(|_| {
            format!("StorageStats Package app ID {app_id} exceeds signed Android range")
        })?;
        app_ids.insert(app_id);
    }
    Ok(app_ids.into_iter().collect())
}

fn installer_size_flags() -> Result<i32, String> {
    match rustutils::system_properties::read_bool(DISABLE_QUOTA_PROPERTY, false) {
        Ok(true) => Ok(0),
        Ok(false) => Ok(INSTALLER_FLAG_USE_QUOTA),
        Err(error) => Err(format!(
            "StorageStats failed to read {DISABLE_QUOTA_PROPERTY:?}: {error}"
        )),
    }
}

#[derive(Clone, Copy)]
struct FilesystemSpace {
    total_bytes: i64,
    usable_bytes: i64,
}

fn total_space_bytes(path: &str) -> Result<i64, String> {
    Ok(filesystem_space(path)?.total_bytes)
}

fn usable_space_bytes(path: &str) -> Result<i64, String> {
    Ok(filesystem_space(path)?.usable_bytes)
}

fn filesystem_space(path: &str) -> Result<FilesystemSpace, String> {
    if !canonical_absolute_path(path) {
        return Err(
            "Storage attempted filesystem capacity query for a non-canonical path".to_owned(),
        );
    }
    let path = CString::new(path)
        .map_err(|_| "Storage capacity path contains an embedded NUL".to_owned())?;
    let mut stats = MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: `path` remains NUL-terminated and live for the call, and `stats` points to enough
    // writable storage for libc's complete `statvfs` result.
    let status = unsafe { libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) };
    if status != 0 {
        return Err(format!(
            "Storage filesystem capacity query failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: a zero return from `statvfs` initializes the complete output object.
    let stats = unsafe { stats.assume_init() };
    let block_size = stats.f_frsize as u128;
    let total_bytes = filesystem_byte_count(stats.f_blocks as u128, block_size, "total")?;
    let usable_bytes = filesystem_byte_count(stats.f_bavail as u128, block_size, "usable")?;
    Ok(FilesystemSpace {
        total_bytes,
        usable_bytes,
    })
}

fn filesystem_byte_count(blocks: u128, block_size: u128, kind: &str) -> Result<i64, String> {
    let bytes = blocks.checked_mul(block_size).ok_or_else(|| {
        format!("Storage filesystem {kind} byte count overflowed while reading statvfs")
    })?;
    i64::try_from(bytes)
        .map_err(|_| format!("Storage filesystem {kind} byte count exceeds Java long range"))
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned projection for ordinary `PackageInstaller` uninstall effects in AMS.
//!
//! Package builds these immutable requests from the same pre-removal snapshot that is committed
//! by `DeletePackageHelper`'s Native path. AMS owns process stopping and broadcast delivery; it
//! must not reconstruct Package facts or retain a Package registry.

use super::system_data_loader_removal_consumer::{
    PackageSystemDataLoaderRemovalBroadcast, PackageSystemDataLoaderRemovalBroadcastEnvelope,
    PackageSystemDataLoaderRemovalBroadcastRecipient, PackageSystemDataLoaderRemovalBroadcastStep,
    PackageSystemDataLoaderRemovalEvent, PackageSystemDataLoaderRemovalKind,
    PackageSystemDataLoaderRemovalRequest, PackageSystemDataLoaderRemovalUserBroadcastProjection,
};
use super::PackagePermissionSnapshot;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// `UserHandle.USER_ALL`, used by PackageFreezer for an all-user uninstall.
pub const PACKAGE_UNINSTALL_USER_ALL: i32 = -1;

/// DevicePolicy's live preflight used by the shared Package-owned
/// `DeletePackageHelper.deletePackageX` path.
///
/// This is deliberately narrower than the user-facing `ProtectedPackages` check. Internal
/// removals initiated by SharedLibraries and InstantAppRegistry bypass that external admission
/// stage in API 34, but they must still reject every active device-admin, device/profile owner,
/// and device-policy-management role holder.
pub trait PackageInternalRemovalDevicePolicySource: Send + Sync + 'static {
    /// Fails until DevicePolicy has restored and published its authoritative policy state.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Mirrors `PackageManagerService.isPackageDeviceAdmin(packageName, userId)`.
    fn is_package_device_admin(&self, package_name: &str, user_id: i32) -> Result<bool, String>;
}

/// Exact-once late attachment for Package's internal `deletePackageX` DevicePolicy preflight.
///
/// PMS is constructed before DevicePolicyManagerService, so the cell is retained by the one
/// Package owner and remains fail-closed until DPMS publishes its real process-local projection.
#[derive(Clone, Default)]
pub struct PackageInternalRemovalDevicePolicyAttachment {
    source: Arc<Mutex<Option<Arc<dyn PackageInternalRemovalDevicePolicySource>>>>,
}

impl PackageInternalRemovalDevicePolicyAttachment {
    /// Attaches the one real DevicePolicy projection. Replacement is never allowed.
    pub fn attach(
        &self,
        source: Arc<dyn PackageInternalRemovalDevicePolicySource>,
    ) -> Result<(), String> {
        let mut slot = self.source.lock().map_err(|_| {
            "Package internal-removal DevicePolicy attachment lock poisoned".to_owned()
        })?;
        if slot.is_some() {
            return Err(
                "Package internal-removal DevicePolicy source was attached more than once"
                    .to_owned(),
            );
        }
        *slot = Some(source);
        Ok(())
    }

    /// Fails closed until DevicePolicy is attached and currently authoritative.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.source()?.ensure_ready()
    }

    /// Performs a fresh owner read for this exact deletion attempt.
    pub fn is_package_device_admin(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<bool, String> {
        if package_name.is_empty() {
            return Err(
                "Package internal-removal DevicePolicy query has an empty package name".to_owned(),
            );
        }
        let source = self.source()?;
        source.ensure_ready()?;
        source.is_package_device_admin(package_name, user_id)
    }

    fn source(&self) -> Result<Arc<dyn PackageInternalRemovalDevicePolicySource>, String> {
        self.source
            .lock()
            .map_err(|_| {
                "Package internal-removal DevicePolicy attachment lock poisoned".to_owned()
            })?
            .clone()
            .ok_or_else(|| {
                "Package internal removal is blocked until DevicePolicy attaches its real active-admin query"
                    .to_owned()
            })
    }
}

/// D04's live `ActivityTaskManagerInternal.isBaseOfLockedTask` projection.
pub trait PackageUninstallLockedTaskSource: Send + Sync + 'static {
    /// Fails until ATMS has published its real Task/LockTask authority.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Returns whether the package owns the base activity of a currently locked task.
    fn is_base_of_locked_task(&self, package_name: &str) -> Result<bool, String>;
}

/// Package's exact-once late attachment for the D04 locked-task query.
///
/// API 34 constructs ATMS inside AMS before PMS. Package retains this exact-once attachment cell
/// only to keep the two Rust owners' Soong/API boundary narrow; every uninstall readiness check
/// remains fail-closed until Integration has connected the already-live ATMS authority. It stores
/// no task/package result and does not permit a package-name list substitute for LockTaskController.
#[derive(Clone, Default)]
pub struct PackageUninstallLockedTaskAttachment {
    source: Arc<Mutex<Option<Arc<dyn PackageUninstallLockedTaskSource>>>>,
}

impl PackageUninstallLockedTaskAttachment {
    /// Attaches the one real ATMS projection. Replacement and duplicate attachment are rejected.
    pub fn attach(&self, source: Arc<dyn PackageUninstallLockedTaskSource>) -> Result<(), String> {
        let mut slot = self
            .source
            .lock()
            .map_err(|_| "Package uninstall locked-task attachment lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err(
                "Package uninstall locked-task source was attached more than once".to_owned(),
            );
        }
        *slot = Some(source);
        Ok(())
    }

    /// Fails until the exact ATMS projection is attached and currently ready.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.source()?.ensure_ready()
    }

    /// Performs a fresh real-owner query for this uninstall attempt.
    pub fn is_base_of_locked_task(&self, package_name: &str) -> Result<bool, String> {
        if package_name.is_empty() {
            return Err("Package uninstall locked-task query has an empty package name".to_owned());
        }
        let source = self.source()?;
        source.ensure_ready()?;
        source.is_base_of_locked_task(package_name)
    }

    fn source(&self) -> Result<Arc<dyn PackageUninstallLockedTaskSource>, String> {
        self.source
            .lock()
            .map_err(|_| "Package uninstall locked-task attachment lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "Package uninstall is blocked until D04 ATMS attaches its real LockTaskController query"
                    .to_owned()
            })
    }
}

/// Exact PackageFreezer input for an ordinary PackageInstaller uninstall.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageUninstallKillRequest {
    /// Internal package name selected by Package's rename/static-library resolver.
    pub package_name: String,
    /// Package appId before the removal transaction.
    pub app_id: u32,
    /// Concrete Android user or [`PACKAGE_UNINSTALL_USER_ALL`].
    pub user_id: i32,
    /// API-34 PackageFreezer reason (`deletePackageX`).
    pub reason: String,
    /// API-34 `ApplicationExitInfo.REASON_OTHER` value.
    pub application_exit_reason: i32,
}

impl PackageUninstallKillRequest {
    /// Validates one Package-owned kill request before it crosses to AMS.
    pub fn validate(&self) -> Result<(), String> {
        if self.package_name.is_empty() {
            return Err("Package uninstall kill request has an empty package name".to_owned());
        }
        if self.user_id < 0 && self.user_id != PACKAGE_UNINSTALL_USER_ALL {
            return Err(format!(
                "Package uninstall kill request has invalid user {}",
                self.user_id
            ));
        }
        if self.reason.is_empty() {
            return Err("Package uninstall kill request has an empty reason".to_owned());
        }
        Ok(())
    }
}

/// Package's committed ordinary-uninstall result shape.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageUninstallKind {
    /// Package state was removed normally (globally or only for selected users).
    Removed,
    /// An updated `/data/app` system package was restored from the system image.
    SystemUpdateRestored,
}

/// Package-authoritative inputs captured before the removal snapshot is published.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageUninstallBroadcastFacts {
    /// Internal package name selected by Package reconciliation.
    pub package_name: String,
    /// Package appId before removal.
    pub app_id: u32,
    /// AppId released from Package/shared-user ownership, when applicable.
    pub removed_app_id: Option<u32>,
    /// Installer target for the first removal broadcast, when recorded.
    pub installer_package: Option<String>,
    /// Users whose installed state changed.
    pub affected_users: Vec<u32>,
    /// Non-instant broadcast users in PackageRemovedInfo order.
    pub broadcast_users: Vec<u32>,
    /// Instant-app broadcast users in PackageRemovedInfo order.
    pub instant_users: Vec<u32>,
    /// Pre-removal AppsFilter visibility allow-list.
    pub broadcast_allow_list: Option<BTreeMap<u32, Vec<u32>>>,
    /// Whether only the installer may receive PACKAGE_REMOVED.
    pub static_shared_library: bool,
    /// Whether the uninstall selected AppData destruction.
    pub data_removed: bool,
    /// Whether the removed package lived on external/adopted storage.
    pub external: bool,
    /// Whether the active Package setting is gone for every user.
    pub removed_for_all_users: bool,
    /// Version of the removed Package setting.
    pub removed_package_version_code: i64,
    /// Normal removal or restored system-image update.
    pub kind: PackageUninstallKind,
    /// Whether `EXTRA_USER_INITIATED` is false.
    pub removed_by_system: bool,
    /// Effective Package kill decision after delete flags.
    pub kill_app: bool,
}

/// One PackageSender action in exact `PackageRemovedInfo` order.
pub type PackageUninstallBroadcastStep = PackageSystemDataLoaderRemovalBroadcastStep;
/// One Package-owned broadcast with an opaque versioned extras payload.
pub type PackageUninstallBroadcast = PackageSystemDataLoaderRemovalBroadcast;
/// Normal or instant delivery branch for one concrete Android user.
pub type PackageUninstallBroadcastRecipient = PackageSystemDataLoaderRemovalBroadcastRecipient;
/// Fully projected one-user delivery. UID remapping, `EXTRA_USER_HANDLE`, platform visibility
/// extras, queue allow-list, instant permission, flags, and options are already fixed by Package.
pub type PackageUninstallUserBroadcastProjection =
    PackageSystemDataLoaderRemovalUserBroadcastProjection;

/// Complete immutable ordinary-uninstall PackageRemovedInfo projection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageUninstallBroadcastEnvelope {
    inner: PackageSystemDataLoaderRemovalBroadcastEnvelope,
    remove_uid: bool,
}

impl PackageUninstallBroadcastEnvelope {
    /// Encodes the owner facts once, before Package drops the pre-removal generation.
    pub fn from_facts(facts: PackageUninstallBroadcastFacts) -> Result<Self, String> {
        let remove_uid = facts.removed_app_id.is_some();
        let event =
            PackageSystemDataLoaderRemovalEvent::new(PackageSystemDataLoaderRemovalRequest {
                package_name: facts.package_name,
                app_id: facts.app_id,
                removed_app_id: facts.removed_app_id,
                installer_package: facts.installer_package,
                affected_users: facts.affected_users,
                broadcast_users: facts.broadcast_users,
                instant_users: facts.instant_users,
                broadcast_allow_list: facts.broadcast_allow_list,
                static_shared_library: facts.static_shared_library,
                data_removed: facts.data_removed,
                external: facts.external,
                removed_for_all_users: facts.removed_for_all_users,
                removed_package_version_code: facts.removed_package_version_code,
                kind: match facts.kind {
                    PackageUninstallKind::Removed => {
                        PackageSystemDataLoaderRemovalKind::FullyRemoved
                    }
                    PackageUninstallKind::SystemUpdateRestored => {
                        PackageSystemDataLoaderRemovalKind::SystemUpdateRestored
                    }
                },
                removed_by_system: facts.removed_by_system,
                kill_app: facts.kill_app,
            });
        Ok(Self {
            inner: event.broadcast_envelope()?,
            remove_uid,
        })
    }

    /// Ordered normal-removal broadcasts and Package callbacks.
    pub fn package_removed_steps(&self) -> &[PackageUninstallBroadcastStep] {
        self.inner.package_removed_steps()
    }

    /// Restored-system-package ADDED/REPLACED/MY_PACKAGE_REPLACED fan-out.
    pub fn system_package_updated_broadcasts(&self) -> &[PackageUninstallBroadcast] {
        self.inner.system_package_updated_broadcasts()
    }

    /// Whether no Package/shared-user setting retains the removed appId.
    pub fn remove_uid(&self) -> bool {
        self.remove_uid
    }
}

/// Package callbacks invoked at their ordered AMS broadcast/force-stop points.
pub trait PackageUninstallPackageCallbacks: Send + Sync + 'static {
    /// Fails until Package's real pending-kill install-observer authority is retained here.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Performs `PackageSender.notifyPackageRemoved(packageName, uid)`.
    fn notify_package_removed(&self, package_name: &str, uid: i32) -> Result<(), String>;

    /// Posts PMS `notifyInstallObserver(packageName, true)` on the existing PackageHandler after
    /// AMS force-stops a concrete user's package for `ACTION_PACKAGE_REMOVED`.
    fn on_package_process_killed_for_uninstall(&self, package_name: &str) -> Result<(), String>;
}

/// D03's ordinary Package uninstall process and broadcast effects.
pub trait PackageUninstallActivityManagerEffects: Send + Sync + 'static {
    /// Retains Package's one callback endpoint before this effect can be ready.
    fn attach_package_uninstall_callbacks(
        &self,
        callbacks: Arc<dyn PackageUninstallPackageCallbacks>,
    ) -> Result<(), String>;

    /// Fails until AMS MainHandler/process/broadcast authorities and Package callbacks are live.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Executes PackageFreezer's AMS kill path before Package mutation.
    fn kill_package_for_uninstall(
        &self,
        request: &PackageUninstallKillRequest,
    ) -> Result<(), String>;

    /// Accepts all post-publication PackageRemovedInfo steps on D03's real queue.
    fn send_package_removed_broadcasts(
        &self,
        envelope: PackageUninstallBroadcastEnvelope,
    ) -> Result<(), String>;
}

/// PermissionManager's synchronous package-removal lifecycle called from
/// `RemovePackageHelper.removePackageDataLIF` while Package still owns `mInstallLock`.
///
/// This is deliberately separate from AMS's later `ACTION_UID_REMOVED` consumer: the former
/// mutates Permission's package state before Package releases the install transaction, while the
/// latter only clears per-UID one-time-session state after BroadcastQueue accepts that action.
#[derive(Clone, Debug)]
pub struct PackageUninstallPermissionPreRemovalProjection {
    /// Exact active AndroidPackage/PackageSetting facts before Package removes any registry row.
    pub removed_package: PackagePermissionSnapshot,
    /// Remaining active members of the same shared UID, excluding `removed_package`, in Package
    /// settings order. Empty means this appId has no shared-UID survivor.
    pub shared_uid_survivors: Vec<PackagePermissionSnapshot>,
    /// Raw `DeletePackageHelper` user argument. `-1` is `USER_ALL`; Permission expands that case
    /// through its own UserManager authority, including pre-created users, exactly as API 34.
    pub user_id: i32,
    /// Concrete users affected by this removal in Package's API-34 iteration order.
    pub affected_user_ids: Vec<u32>,
    /// Whether `RemovePackageHelper.cleanPackageDataStructuresLILPw` removes the active
    /// AndroidPackage and must synchronously invoke Permission `onPackageRemoved` before the
    /// Package Settings row is removed.
    pub removes_active_android_package: bool,
}

/// Package facts re-read from the unpublished post-removal candidate before it is published.
#[derive(Clone, Debug)]
pub struct PackageUninstallPermissionPostRemovalProjection {
    /// Internal Package setting name selected by removal reconciliation.
    pub package_name: String,
    /// Original Package appId supplied to Permission's uninstall lifecycle.
    pub app_id: u32,
    /// Current active package with this name after the candidate mutation. This is present for a
    /// per-user system uninstall or restored factory system package and absent for a full delete.
    pub active_package_after_removal: Option<PackagePermissionSnapshot>,
    /// Remaining active shared-UID members after mutation, excluding `package_name`.
    pub shared_uid_survivors: Vec<PackagePermissionSnapshot>,
    /// Same raw concrete user or `USER_ALL` supplied to the pre-removal transaction.
    pub user_id: i32,
    /// Concrete users passed to `onPackageUninstalled`, in Package iteration order.
    pub affected_user_ids: Vec<u32>,
}

/// Original `removePackageData(writeSettings=false)` facts for a missing boot system package.
/// The saved setting is not a parsed AndroidPackage; absence of `deleted_package` is retained.
#[derive(Clone, Debug)]
pub struct PackageBootSystemPackageRemovalFacts {
    /// Internal name from the captured old PackageSetting.
    pub package_name: String,
    /// Captured old application identity, before Settings removes its appId binding.
    pub app_id: u32,
    /// Original `PackageState.isSystem()` value, not a reason to retain a fully removed grant.
    pub system_package: bool,
    /// Original nullable `deletedPs.getPkg()`, never reconstructed from the setting's name.
    pub deleted_package: Option<PackagePermissionSnapshot>,
    /// Surviving parsed members from the original shared-user object, in its member order.
    pub shared_uid_packages: Vec<PackagePermissionSnapshot>,
    /// Raw original user argument; boot cleanup supplies `USER_ALL`.
    pub user_id: i32,
}

/// Permission's actual early package lifecycle, independently of ordinary uninstall readiness.
/// Package calls under mInstallLock and mLock, after removing the old Settings row; Permission
/// expands `USER_ALL` using its own UserManager and may re-enter the same Package authority.
pub trait PackageBootSystemPackagePermissionEffects: Send + Sync + 'static {
    /// Performs the original nullable `onPackageUninstalled` without a durable-delete receipt.
    fn on_package_uninstalled(
        &self,
        facts: PackageBootSystemPackageRemovalFacts,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

/// Permission-owned prepared uninstall state after the pre-removal callback and before Package
/// publishes its candidate. Dropping an unconsumed receipt must leave Permission recoverable by
/// its normal boot persistence path; Package may never synthesize Permission success.
pub trait PackageUninstallPreparedPermissionEffects: Send + 'static {
    /// Retires the same receipt after a later journal failure, keeping the
    /// original authority prefix without the normal IO or notification tail.
    fn keep_committed_prefix(
        self: Box<Self>,
        projection: PackageUninstallPermissionPostRemovalProjection,
    ) -> Result<(), String>;

    /// Applies API-34 `onPackageUninstalled` against the exact post-removal Package projection.
    /// This consumes the prepared state once, after Package's durable state transition.
    fn on_package_uninstalled(
        self: Box<Self>,
        projection: PackageUninstallPermissionPostRemovalProjection,
    ) -> Result<(), super::JournalFailure>;
}

/// PermissionManager's owner-specific participant in an ordinary Package uninstall.
///
/// Package supplies immutable pre-removal facts and retains the returned one-use receipt across
/// its durable state transition. Permission alone owns permission-state mutation and persistence;
/// a missing or failed participant rejects the uninstall before Package publication.
pub trait PackageUninstallPermissionEffects: Send + Sync + 'static {
    /// Fails until Permission has restored and published its real package lifecycle authority.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Captures Permission's one uninstall transaction from exact pre-removal Package facts.
    ///
    /// When `removes_active_android_package` is true, the implementation performs
    /// `onPackageRemoved(AndroidPackage)` before returning. The returned receipt is then consumed
    /// only after Package has durably committed its post-removal candidate.
    fn begin_package_uninstall(
        &self,
        projection: PackageUninstallPermissionPreRemovalProjection,
    ) -> Result<Box<dyn PackageUninstallPreparedPermissionEffects>, String>;
}

/// Exact-once late attachment for Permission's ordinary-uninstall lifecycle.
///
/// Permission is composed independently from Package. This cell retains only its narrow live
/// endpoint; absence never becomes a successful no-op and is independent from the AMS removal
/// consumer attachment.
#[derive(Clone, Default)]
pub struct PackageUninstallPermissionAttachment {
    effects: Arc<Mutex<Option<Arc<dyn PackageUninstallPermissionEffects>>>>,
}

impl PackageUninstallPermissionAttachment {
    /// Attaches the one real Permission package-removal endpoint.
    pub fn attach(
        &self,
        effects: Arc<dyn PackageUninstallPermissionEffects>,
    ) -> Result<(), String> {
        let mut slot = self
            .effects
            .lock()
            .map_err(|_| "Package uninstall Permission attachment lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err(
                "Package uninstall Permission effects were attached more than once".to_owned(),
            );
        }
        *slot = Some(effects);
        Ok(())
    }

    /// Fails closed until Permission is attached and currently ready.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.effects()?.ensure_ready()
    }

    /// Begins the exact Permission two-phase uninstall transaction from Package's pre-removal
    /// projection. No caller outside the Package direct authority receives the attached owner.
    pub fn begin_package_uninstall(
        &self,
        projection: PackageUninstallPermissionPreRemovalProjection,
    ) -> Result<Box<dyn PackageUninstallPreparedPermissionEffects>, String> {
        let effects = self.effects()?;
        effects.ensure_ready()?;
        effects.begin_package_uninstall(projection)
    }

    /// Returns the attached owner only to Package's removal transaction.
    pub(crate) fn effects(&self) -> Result<Arc<dyn PackageUninstallPermissionEffects>, String> {
        self.effects
            .lock()
            .map_err(|_| "Package uninstall Permission attachment lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "Package uninstall is blocked until Permission attaches its real package-removal lifecycle"
                    .to_owned()
            })
    }
}

/// Exact-once late attachment for D03's ordinary-uninstall process/broadcast consumer.
#[derive(Clone, Default)]
pub struct PackageUninstallActivityManagerAttachment {
    effects: Arc<Mutex<Option<Arc<dyn PackageUninstallActivityManagerEffects>>>>,
}

impl PackageUninstallActivityManagerAttachment {
    /// Attaches D03 and transfers Package's one pending-kill callback endpoint before publishing
    /// the effect in this cell. A rejected callback attach leaves this cell empty and retryable.
    pub fn attach(
        &self,
        effects: Arc<dyn PackageUninstallActivityManagerEffects>,
        callbacks: Arc<dyn PackageUninstallPackageCallbacks>,
    ) -> Result<(), String> {
        let mut slot = self
            .effects
            .lock()
            .map_err(|_| "Package uninstall ActivityManager attachment lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err(
                "Package uninstall ActivityManager effects were attached more than once".to_owned(),
            );
        }
        effects.attach_package_uninstall_callbacks(callbacks)?;
        *slot = Some(effects);
        Ok(())
    }

    /// Fails closed until D03 and Package's callback edge are both ready.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.effects()?.ensure_ready()
    }

    /// Runs PackageFreezer's ordinary-uninstall AMS edge through the attached D03 authority.
    pub fn kill_package_for_uninstall(
        &self,
        request: &PackageUninstallKillRequest,
    ) -> Result<(), String> {
        let effects = self.effects()?;
        effects.ensure_ready()?;
        effects.kill_package_for_uninstall(request)
    }

    /// Transfers the complete committed PackageRemovedInfo envelope to D03 exactly once.
    pub fn send_package_removed_broadcasts(
        &self,
        envelope: PackageUninstallBroadcastEnvelope,
    ) -> Result<(), String> {
        let effects = self.effects()?;
        effects.ensure_ready()?;
        effects.send_package_removed_broadcasts(envelope)
    }

    /// Returns the attached owner only to Package's removal transaction.
    pub(crate) fn effects(
        &self,
    ) -> Result<Arc<dyn PackageUninstallActivityManagerEffects>, String> {
        self.effects
            .lock()
            .map_err(|_| "Package uninstall ActivityManager attachment lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "Package uninstall is blocked until D03 attaches its real AMS removal effects"
                    .to_owned()
            })
    }
}

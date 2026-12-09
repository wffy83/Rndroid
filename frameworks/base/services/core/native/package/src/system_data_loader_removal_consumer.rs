// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned deletion edge for an unrecoverable system DataLoader.
//!
//! PackageInstaller only reports that an already-ready framework DataLoader has become
//! unrecoverable. Package owns the subsequent DeletePackageHelper-style transaction; DevicePolicy,
//! Permission, and D03 receive the narrow effects below and never delete Package registry state
//! themselves.

use std::collections::BTreeMap;
use std::sync::Arc;

/// Android's fixed number of app-id slots in one user UID range.
///
/// `BroadcastHelper` uses `UserHandle.getUid(userId, UserHandle.getAppId(uid))` when it fans a
/// PackageSender broadcast out to a different user.  Keep the arithmetic beside the Package
/// envelope rather than asking AMS to reconstruct it from an app id.
const PER_USER_RANGE: i64 = 100_000;
const ACCESS_INSTANT_APPS_PERMISSION: &str = "android.permission.ACCESS_INSTANT_APPS";

// `BroadcastHelper.doSendBroadcast` unconditionally adds this flag to every PackageSender
// package broadcast. The envelope carries the final flag set so an AMS transport never has to
// rediscover PackageSender's policy.
const FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT: u32 = 0x0400_0000;
// `PackageRemovedInfo` adds this flag only to FULLY_REMOVED and UID_REMOVED broadcasts.
const FLAG_RECEIVER_INCLUDE_BACKGROUND: u32 = 0x0100_0000;
const PLATFORM_PACKAGE_NAME: &str = "android";
const TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED: i32 = 0;
const REASON_PACKAGE_REPLACED: i32 = 311;

/// `DeletePackageHelper.deletePackageX`'s exact PackageFreezer/force-stop reason.
///
/// The initiating condition is an unrecoverable system DataLoader after `IMAGE_READY`, but API
/// 34 deliberately records the common deletion reason rather than a DataLoader-specific string.
pub const SYSTEM_DATA_LOADER_UNRECOVERABLE_REASON: &str = "deletePackageX";

/// API-34 `ApplicationExitInfo.REASON_OTHER` supplied to `freezePackageForDelete`.
pub const SYSTEM_DATA_LOADER_UNRECOVERABLE_EXIT_REASON: i32 = 13;

/// API-34 `UserHandle.USER_ALL` removal and DevicePolicy preflight scope.
pub const SYSTEM_DATA_LOADER_UNRECOVERABLE_USER_ALL: i32 = -1;

/// The Package result selected for a system-DataLoader removal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageSystemDataLoaderRemovalKind {
    /// The package was removed from every Package owner registry.
    FullyRemoved,
    /// An updated system package was restored to its disabled system-image version.
    SystemUpdateRestored,
}

/// Package-owned broadcast and process-cleanup facts for one completed removal.
///
/// The value is assembled from the pre-removal snapshot before Package removes AppsFilter state.
/// It is a one-shot event, not a retained Package or D03 state object.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSystemDataLoaderRemovalEvent {
    package_name: String,
    app_id: u32,
    removed_app_id: Option<u32>,
    installer_package: Option<String>,
    affected_users: Vec<u32>,
    broadcast_users: Vec<u32>,
    instant_users: Vec<u32>,
    broadcast_allow_list: Option<BTreeMap<u32, Vec<u32>>>,
    static_shared_library: bool,
    data_removed: bool,
    external: bool,
    removed_for_all_users: bool,
    removed_package_version_code: i64,
    kind: PackageSystemDataLoaderRemovalKind,
    removed_by_system: bool,
    kill_app: bool,
}

/// Package-authoritative facts captured before one system DataLoader removal is published.
///
/// Grouping these immutable inputs keeps event construction atomic without moving reconciliation,
/// AppsFilter, user-state, or broadcast authority out of Package.
#[allow(dead_code)] // Producer-only input when this immutable schema is built for APEX decoders.
pub(crate) struct PackageSystemDataLoaderRemovalRequest {
    /// Package name selected by reconciliation.
    pub(crate) package_name: String,
    /// AppId owned by the pre-removal package setting.
    pub(crate) app_id: u32,
    /// AppId whose UID namespace is released, if no shared-UID owner survives.
    pub(crate) removed_app_id: Option<u32>,
    /// Installer package retained by the pre-removal package setting.
    pub(crate) installer_package: Option<String>,
    /// Users for which the package was installed before removal.
    pub(crate) affected_users: Vec<u32>,
    /// Non-instant users selected for ordinary removal broadcasts.
    pub(crate) broadcast_users: Vec<u32>,
    /// Instant users selected for the instant-app broadcast path.
    pub(crate) instant_users: Vec<u32>,
    /// AppsFilter visibility allow-list captured before removing the package.
    pub(crate) broadcast_allow_list: Option<BTreeMap<u32, Vec<u32>>>,
    /// Whether the selected package is a static shared library.
    pub(crate) static_shared_library: bool,
    /// Whether normal AppData destruction was selected.
    pub(crate) data_removed: bool,
    /// Whether the selected package used external or adopted application storage.
    pub(crate) external: bool,
    /// Whether the active package setting is removed for every Android user.
    pub(crate) removed_for_all_users: bool,
    /// Long version code captured from the pre-removal package setting.
    pub(crate) removed_package_version_code: i64,
    /// Full-removal or updated-system-restore result selected by reconciliation.
    pub(crate) kind: PackageSystemDataLoaderRemovalKind,
    /// Whether Package selected the system-initiated removal extras.
    pub(crate) removed_by_system: bool,
    /// Effective Package kill decision after delete flags were applied.
    pub(crate) kill_app: bool,
}

impl PackageSystemDataLoaderRemovalEvent {
    /// Package name selected by the completed Package transaction.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// AppId before the transaction removed or restored the package.
    pub fn app_id(&self) -> u32 {
        self.app_id
    }

    /// AppId whose UID namespace was actually released, if this was the final shared-UID owner.
    ///
    /// `None` preserves `PackageRemovedInfo.mRemovedAppId == -1`, so D03 does not manufacture an
    /// `ACTION_UID_REMOVED` event for a surviving shared UID.
    pub fn removed_app_id(&self) -> Option<u32> {
        self.removed_app_id
    }

    /// Installer package recorded by Package settings, when one remains installed.
    pub fn installer_package(&self) -> Option<&str> {
        self.installer_package.as_deref()
    }

    /// Users for which the package was installed immediately before removal.
    pub fn affected_users(&self) -> &[u32] {
        &self.affected_users
    }

    /// Non-instant users receiving the ordinary package-removal broadcasts.
    ///
    /// The list preserves `PackageRemovedInfo.populateUsers` reverse `mRemovedUsers` traversal;
    /// `instant_users` is delivered separately to D03's existing broadcast path.
    pub fn broadcast_users(&self) -> &[u32] {
        &self.broadcast_users
    }

    /// Affected users whose removed installation was an instant app.
    pub fn instant_users(&self) -> &[u32] {
        &self.instant_users
    }

    /// Per-user `AppsFilter.broadcastAllowList` captured before AppsFilter removes the target
    /// package.
    ///
    /// `None` preserves AppsFilter's force-queryable result, which means no allow-list filtering
    /// is applied to the package broadcast.
    pub fn broadcast_allow_list(&self) -> Option<&BTreeMap<u32, Vec<u32>>> {
        self.broadcast_allow_list.as_ref()
    }

    /// Whether Package selected a static shared-library package.
    pub fn static_shared_library(&self) -> bool {
        self.static_shared_library
    }

    /// Whether Package attempted normal AppData destruction before publishing state.
    pub fn data_removed(&self) -> bool {
        self.data_removed
    }

    /// Whether the original Package setting used external/adopted application storage.
    pub fn external(&self) -> bool {
        self.external
    }

    /// Whether Package removed the active setting for every Android user.
    ///
    /// This also means the D03 freezer/force-stop bridge must use API-34's
    /// `UserHandle.USER_ALL` scope rather than only the installed/broadcast user lists.
    pub fn removed_for_all_users(&self) -> bool {
        self.removed_for_all_users
    }

    /// Long version code of the Package setting selected before removal.
    pub fn removed_package_version_code(&self) -> i64 {
        self.removed_package_version_code
    }

    /// Whether the active package was fully removed or restored from the system image.
    pub fn kind(&self) -> PackageSystemDataLoaderRemovalKind {
        self.kind
    }

    /// Whether Package selected the system-initiated removal extras.
    pub fn removed_by_system(&self) -> bool {
        self.removed_by_system
    }

    /// Effective Package kill decision after delete flags were applied.
    pub fn kill_app(&self) -> bool {
        self.kill_app
    }

    /// Whether broadcasts carry `EXTRA_REPLACING`.
    pub fn replacing(&self) -> bool {
        self.kind == PackageSystemDataLoaderRemovalKind::SystemUpdateRestored
    }

    /// Builds the immutable `PackageRemovedInfo`-equivalent delivery projection captured by this
    /// Package transaction.
    ///
    /// This is intentionally a pure conversion of the pre-removal facts already held by this
    /// one-shot event. It never reads a post-removal Package snapshot or any AMS state.
    pub fn broadcast_envelope(
        &self,
    ) -> Result<PackageSystemDataLoaderRemovalBroadcastEnvelope, String> {
        PackageSystemDataLoaderRemovalBroadcastEnvelope::from_event(self)
    }
}

impl PackageSystemDataLoaderRemovalEvent {
    /// Constructs the one-shot Package projection after reconciliation selects a removal kind.
    #[allow(dead_code)] // The decoder-only codec crate never constructs Package producer events.
    pub(crate) fn new(request: PackageSystemDataLoaderRemovalRequest) -> Self {
        let PackageSystemDataLoaderRemovalRequest {
            package_name,
            app_id,
            removed_app_id,
            installer_package,
            affected_users,
            broadcast_users,
            instant_users,
            broadcast_allow_list,
            static_shared_library,
            data_removed,
            external,
            removed_for_all_users,
            removed_package_version_code,
            kind,
            removed_by_system,
            kill_app,
        } = request;
        Self {
            package_name,
            app_id,
            removed_app_id,
            installer_package,
            affected_users,
            broadcast_users,
            instant_users,
            broadcast_allow_list,
            static_shared_library,
            data_removed,
            external,
            removed_for_all_users,
            removed_package_version_code,
            kind,
            removed_by_system,
            kill_app,
        }
    }
}

/// Exact Package-owned action selected for one API-34 package-removal broadcast.
///
/// The Integration bridge maps this action to an Android `Intent`; it must not infer a different
/// action from removal kind or extras.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageSystemDataLoaderRemovalBroadcastAction {
    /// `Intent.ACTION_PACKAGE_REMOVED`.
    PackageRemoved,
    /// `Intent.ACTION_PACKAGE_REMOVED_INTERNAL` for the platform package.
    PackageRemovedInternal,
    /// `Intent.ACTION_PACKAGE_FULLY_REMOVED` after data destruction.
    PackageFullyRemoved,
    /// `Intent.ACTION_UID_REMOVED` after a final appId release.
    UidRemoved,
    /// `Intent.ACTION_PACKAGE_ADDED` while restoring a system-image package.
    PackageAdded,
    /// `Intent.ACTION_PACKAGE_REPLACED` while restoring a system-image package.
    PackageReplaced,
    /// `Intent.ACTION_MY_PACKAGE_REPLACED` for the restored package itself.
    MyPackageReplaced,
}

impl PackageSystemDataLoaderRemovalBroadcastAction {
    /// Android action string used to construct this broadcast's `Intent`.
    pub fn intent_action(self) -> &'static str {
        match self {
            Self::PackageRemoved => "android.intent.action.PACKAGE_REMOVED",
            Self::PackageRemovedInternal => "android.intent.action.PACKAGE_REMOVED_INTERNAL",
            Self::PackageFullyRemoved => "android.intent.action.PACKAGE_FULLY_REMOVED",
            Self::UidRemoved => "android.intent.action.UID_REMOVED",
            Self::PackageAdded => "android.intent.action.PACKAGE_ADDED",
            Self::PackageReplaced => "android.intent.action.PACKAGE_REPLACED",
            Self::MyPackageReplaced => "android.intent.action.MY_PACKAGE_REPLACED",
        }
    }
}

/// Explicit PackageSender user arrays for one package broadcast.
///
/// `PackageRemovedInfo.populateUsers` supplies the normal and instant arrays separately. The
/// transport must retain that split because `BroadcastHelper` grants `ACCESS_INSTANT_APPS` only
/// to the instant-app delivery path and never applies the visibility allow-list there.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSystemDataLoaderRemovalExplicitBroadcastTargets {
    users: Vec<u32>,
    instant_users: Vec<u32>,
}

impl PackageSystemDataLoaderRemovalExplicitBroadcastTargets {
    /// Non-instant users passed as `PackageSender.userIds`.
    pub fn users(&self) -> &[u32] {
        &self.users
    }

    /// Instant-app users passed as `PackageSender.instantUserIds`.
    pub fn instant_users(&self) -> &[u32] {
        &self.instant_users
    }
}

/// Recipient scope encoded by Package before it publishes the removal.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageSystemDataLoaderRemovalBroadcastTargets {
    /// Preserve a null `PackageSender.userIds`: the broadcast owner resolves current running
    /// users at dispatch time, exactly as `BroadcastHelper.sendPackageBroadcast` does for the
    /// restored-system-package ADDED/REPLACED fan-out.
    AllRunningUsers,
    /// Preserve the explicit normal and instant user arrays from `populateUsers`.
    Explicit(PackageSystemDataLoaderRemovalExplicitBroadcastTargets),
}

/// Package's fixed fields for an API-34 `BroadcastOptions.setTemporaryAppAllowlist` request.
///
/// The duration is deliberately absent: it comes from the live `ActivityManagerInternal`
/// authority at dispatch time, rather than a stale Package-side fallback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageSystemDataLoaderRemovalTemporaryAllowlistRequest {
    allowlist_type: i32,
    reason_code: i32,
    reason_tag: &'static str,
}

impl PackageSystemDataLoaderRemovalTemporaryAllowlistRequest {
    fn package_replaced() -> Self {
        Self {
            allowlist_type: TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED,
            reason_code: REASON_PACKAGE_REPLACED,
            reason_tag: "",
        }
    }

    /// `PowerExemptionManager.TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED`.
    pub fn allowlist_type(&self) -> i32 {
        self.allowlist_type
    }

    /// `PowerExemptionManager.REASON_PACKAGE_REPLACED`.
    pub fn reason_code(&self) -> i32 {
        self.reason_code
    }

    /// Empty API-34 `BroadcastOptions` reason tag.
    pub fn reason_tag(&self) -> &'static str {
        self.reason_tag
    }
}

/// Package-owned request for the only temporary allow-list option used by this broadcast family.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageSystemDataLoaderRemovalBroadcastOptions {
    /// No `BroadcastOptions` are supplied to `PackageSender`.
    None,
    /// `ACTION_MY_PACKAGE_REPLACED` needs this live-duration temporary allow-list request.
    TemporaryAllowlist(PackageSystemDataLoaderRemovalTemporaryAllowlistRequest),
}

/// Opaque Package-owned extras bytes for one removal broadcast.
///
/// AMS transports these bytes but does not derive, amend, or cache Package facts. The narrow
/// Integration mapper decodes them through
/// [`PackageSystemDataLoaderRemovalBroadcastPayloadCodec`] only while constructing the matching
/// Android `Intent`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSystemDataLoaderRemovalOpaqueBroadcastPayload(Vec<u8>);

impl PackageSystemDataLoaderRemovalOpaqueBroadcastPayload {
    /// Raw versioned Package payload bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// Common extras used by PackageRemovedInfo's REMOVED/FULLY_REMOVED/UID_REMOVED fan-out.
///
/// Each getter maps to the identically named `Intent.EXTRA_*` field. `replacing` and
/// `package_name` are optional because Java omits those extras rather than writing false/null.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSystemDataLoaderRemovalBroadcastExtras {
    uid: i32,
    data_removed: bool,
    system_update_uninstall: bool,
    dont_kill_app: bool,
    user_initiated: bool,
    replacing: Option<bool>,
    removed_for_all_users: bool,
    package_name: Option<String>,
}

impl PackageSystemDataLoaderRemovalBroadcastExtras {
    /// `Intent.EXTRA_UID`, before BroadcastHelper remaps it for each target user.
    pub fn uid(&self) -> i32 {
        self.uid
    }

    /// `Intent.EXTRA_DATA_REMOVED`.
    pub fn data_removed(&self) -> bool {
        self.data_removed
    }

    /// `Intent.EXTRA_SYSTEM_UPDATE_UNINSTALL`.
    pub fn system_update_uninstall(&self) -> bool {
        self.system_update_uninstall
    }

    /// `Intent.EXTRA_DONT_KILL_APP`.
    pub fn dont_kill_app(&self) -> bool {
        self.dont_kill_app
    }

    /// `Intent.EXTRA_USER_INITIATED`.
    pub fn user_initiated(&self) -> bool {
        self.user_initiated
    }

    /// Optional `Intent.EXTRA_REPLACING`; `None` means the extra is absent.
    pub fn replacing(&self) -> Option<bool> {
        self.replacing
    }

    /// `Intent.EXTRA_REMOVED_FOR_ALL_USERS`.
    pub fn removed_for_all_users(&self) -> bool {
        self.removed_for_all_users
    }

    /// Optional `Intent.EXTRA_PACKAGE_NAME` added only to replacement `UID_REMOVED`.
    pub fn package_name(&self) -> Option<&str> {
        self.package_name.as_deref()
    }
}

/// Extras used by system-package restoration ADDED/REPLACED broadcasts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSystemDataLoaderSystemPackageRestoredBroadcastExtras {
    uid: i32,
}

impl PackageSystemDataLoaderSystemPackageRestoredBroadcastExtras {
    /// `Intent.EXTRA_UID`, before per-user BroadcastHelper remapping.
    pub fn uid(&self) -> i32 {
        self.uid
    }

    /// `Intent.EXTRA_REPLACING`, which API 34 always writes as true for this fan-out.
    pub fn replacing(&self) -> bool {
        true
    }
}

/// Decoded extras schema for one Package-owned removal payload.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageSystemDataLoaderRemovalDecodedBroadcastExtras {
    /// No extras were supplied (`ACTION_MY_PACKAGE_REPLACED`).
    None,
    /// Common `PackageRemovedInfo.sendPackageRemovedBroadcastInternal` extras.
    Removal(PackageSystemDataLoaderRemovalBroadcastExtras),
    /// `PackageRemovedInfo.sendSystemPackageUpdatedBroadcastsInternal` extras.
    SystemPackageRestored(PackageSystemDataLoaderSystemPackageRestoredBroadcastExtras),
}

/// Versioned codec for PackageRemovedInfo's opaque extras projection.
///
/// The `Removal` schema encodes, in this exact order, `EXTRA_UID`,
/// `EXTRA_DATA_REMOVED`, `EXTRA_SYSTEM_UPDATE_UNINSTALL`, `EXTRA_DONT_KILL_APP`,
/// `EXTRA_USER_INITIATED`, optional `EXTRA_REPLACING`, `EXTRA_REMOVED_FOR_ALL_USERS`, and
/// optional `EXTRA_PACKAGE_NAME`. The `SystemPackageRestored` schema encodes `EXTRA_UID` and
/// implies `EXTRA_REPLACING=true`. Names annotate the fixed Package schema without becoming wire
/// bytes.
pub struct PackageSystemDataLoaderRemovalBroadcastPayloadCodec;

impl PackageSystemDataLoaderRemovalBroadcastPayloadCodec {
    const MAGIC: [u8; 4] = *b"NPRM";
    const VERSION: u8 = 1;
    const NO_EXTRAS: u8 = 0;
    const REMOVAL_EXTRAS: u8 = 1;
    const SYSTEM_PACKAGE_RESTORED_EXTRAS: u8 = 2;
    const REPLACING_PRESENT: u8 = 1 << 0;
    const PACKAGE_NAME_PRESENT: u8 = 1 << 1;

    /// Encodes one already-selected Package extras schema.
    fn encode(
        extras: &PackageSystemDataLoaderRemovalDecodedBroadcastExtras,
    ) -> Result<PackageSystemDataLoaderRemovalOpaqueBroadcastPayload, String> {
        let mut bytes = Self::header();
        match extras {
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::None => {
                bytes.push(Self::NO_EXTRAS);
            }
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::Removal(extras) => {
                bytes.push(Self::REMOVAL_EXTRAS);
                Self::write_i32(&mut bytes, extras.uid);
                Self::write_bool(&mut bytes, extras.data_removed);
                Self::write_bool(&mut bytes, extras.system_update_uninstall);
                Self::write_bool(&mut bytes, extras.dont_kill_app);
                Self::write_bool(&mut bytes, extras.user_initiated);
                let mut optional = 0;
                if extras.replacing.is_some() {
                    optional |= Self::REPLACING_PRESENT;
                }
                if extras.package_name.is_some() {
                    optional |= Self::PACKAGE_NAME_PRESENT;
                }
                bytes.push(optional);
                if let Some(replacing) = extras.replacing {
                    if !replacing {
                        return Err(
                            "Package removal payload cannot encode EXTRA_REPLACING=false; Java omits it"
                                .to_owned(),
                        );
                    }
                    Self::write_bool(&mut bytes, replacing);
                }
                Self::write_bool(&mut bytes, extras.removed_for_all_users);
                if let Some(package_name) = extras.package_name.as_deref() {
                    Self::write_string(&mut bytes, package_name)?;
                }
            }
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::SystemPackageRestored(extras) => {
                bytes.push(Self::SYSTEM_PACKAGE_RESTORED_EXTRAS);
                Self::write_i32(&mut bytes, extras.uid);
            }
        }
        Ok(PackageSystemDataLoaderRemovalOpaqueBroadcastPayload(bytes))
    }

    /// Decodes Package's extras only at the Package-aware Android `Intent` mapping boundary.
    pub fn decode(
        payload: &PackageSystemDataLoaderRemovalOpaqueBroadcastPayload,
    ) -> Result<PackageSystemDataLoaderRemovalDecodedBroadcastExtras, String> {
        let mut reader = PackageSystemDataLoaderRemovalPayloadReader::new(payload.bytes());
        reader.expect_header()?;
        let kind = reader.read_u8()?;
        let extras = match kind {
            Self::NO_EXTRAS => PackageSystemDataLoaderRemovalDecodedBroadcastExtras::None,
            Self::REMOVAL_EXTRAS => {
                let uid = reader.read_i32()?;
                let data_removed = reader.read_bool()?;
                let system_update_uninstall = reader.read_bool()?;
                let dont_kill_app = reader.read_bool()?;
                let user_initiated = reader.read_bool()?;
                let optional = reader.read_u8()?;
                if optional & !(Self::REPLACING_PRESENT | Self::PACKAGE_NAME_PRESENT) != 0 {
                    return Err(
                        "Package removal payload has unknown optional-extra flags".to_owned()
                    );
                }
                let replacing = if optional & Self::REPLACING_PRESENT != 0 {
                    let replacing = reader.read_bool()?;
                    if !replacing {
                        return Err(
                            "Package removal payload encoded EXTRA_REPLACING=false".to_owned()
                        );
                    }
                    Some(replacing)
                } else {
                    None
                };
                let removed_for_all_users = reader.read_bool()?;
                let package_name = if optional & Self::PACKAGE_NAME_PRESENT != 0 {
                    let package_name = reader.read_string()?;
                    if package_name.is_empty() {
                        return Err(
                            "Package removal payload has an empty EXTRA_PACKAGE_NAME".to_owned()
                        );
                    }
                    Some(package_name)
                } else {
                    None
                };
                PackageSystemDataLoaderRemovalDecodedBroadcastExtras::Removal(
                    PackageSystemDataLoaderRemovalBroadcastExtras {
                        uid,
                        data_removed,
                        system_update_uninstall,
                        dont_kill_app,
                        user_initiated,
                        replacing,
                        removed_for_all_users,
                        package_name,
                    },
                )
            }
            Self::SYSTEM_PACKAGE_RESTORED_EXTRAS => {
                PackageSystemDataLoaderRemovalDecodedBroadcastExtras::SystemPackageRestored(
                    PackageSystemDataLoaderSystemPackageRestoredBroadcastExtras {
                        uid: reader.read_i32()?,
                    },
                )
            }
            received => {
                return Err(format!(
                    "unexpected Package removal broadcast payload kind {received}"
                ));
            }
        };
        reader.finish()?;
        Ok(extras)
    }

    fn header() -> Vec<u8> {
        let mut bytes = Vec::with_capacity(20);
        bytes.extend_from_slice(&Self::MAGIC);
        bytes.push(Self::VERSION);
        bytes
    }

    fn write_i32(bytes: &mut Vec<u8>, value: i32) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn write_bool(bytes: &mut Vec<u8>, value: bool) {
        bytes.push(u8::from(value));
    }

    fn write_string(bytes: &mut Vec<u8>, value: &str) -> Result<(), String> {
        let length = u32::try_from(value.len())
            .map_err(|_| "Package removal broadcast string is too large".to_owned())?;
        bytes.extend_from_slice(&length.to_le_bytes());
        bytes.extend_from_slice(value.as_bytes());
        Ok(())
    }
}

/// One ordered PackageSender call together with its already-encoded Package facts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSystemDataLoaderRemovalBroadcast {
    action: PackageSystemDataLoaderRemovalBroadcastAction,
    package_data_name: Option<String>,
    target_package: Option<String>,
    payload: PackageSystemDataLoaderRemovalOpaqueBroadcastPayload,
    receiver_flags: u32,
    targets: PackageSystemDataLoaderRemovalBroadcastTargets,
    broadcast_allow_list: Option<BTreeMap<u32, Vec<u32>>>,
    attach_visibility_allow_list_to_platform_target: bool,
    options: PackageSystemDataLoaderRemovalBroadcastOptions,
    ordered: bool,
    sticky: bool,
}

impl PackageSystemDataLoaderRemovalBroadcast {
    /// Exact PackageRemovedInfo action.
    pub fn action(&self) -> PackageSystemDataLoaderRemovalBroadcastAction {
        self.action
    }

    /// Package name used as `Uri.fromParts("package", name, null)`, or `None` for no data URI.
    pub fn package_data_name(&self) -> Option<&str> {
        self.package_data_name.as_deref()
    }

    /// Explicit `Intent.setPackage` target, when PackageRemovedInfo supplied one.
    pub fn target_package(&self) -> Option<&str> {
        self.target_package.as_deref()
    }

    /// Versioned Package-owned extras transport bytes.
    pub fn payload(&self) -> &PackageSystemDataLoaderRemovalOpaqueBroadcastPayload {
        &self.payload
    }

    /// Final receiver flags, including `FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT`.
    pub fn receiver_flags(&self) -> u32 {
        self.receiver_flags
    }

    /// Exact PackageSender normal/instant user-array behavior.
    pub fn targets(&self) -> &PackageSystemDataLoaderRemovalBroadcastTargets {
        &self.targets
    }

    /// Pre-removal AppsFilter `broadcastAllowList`, or `None` for force-queryable/no filtering.
    pub fn broadcast_allow_list(&self) -> Option<&BTreeMap<u32, Vec<u32>>> {
        self.broadcast_allow_list.as_ref()
    }

    /// Whether BroadcastHelper must add `EXTRA_VISIBILITY_ALLOW_LIST` to the platform-targeted
    /// internal broadcast before dispatch.
    pub fn attach_visibility_allow_list_to_platform_target(&self) -> bool {
        self.attach_visibility_allow_list_to_platform_target
    }

    /// Exact Package-owned option semantic; any live duration remains with AMS.
    pub fn options(&self) -> PackageSystemDataLoaderRemovalBroadcastOptions {
        self.options
    }

    /// PackageRemovedInfo supplies no finished receiver, so this broadcast is unordered.
    pub fn ordered(&self) -> bool {
        self.ordered
    }

    /// Package lifecycle broadcasts here are never sticky.
    pub fn sticky(&self) -> bool {
        self.sticky
    }

    /// Produces the exact one-user `BroadcastHelper.doSendBroadcast` transport projection.
    ///
    /// For [`PackageSystemDataLoaderRemovalBroadcastTargets::AllRunningUsers`], AMS obtains each
    /// current running user from its own live authority and calls this once for that concrete
    /// user.  It must not retain that user list or remap any Package extras itself.  Explicit
    /// deliveries are rejected unless the requested user appears in the matching PackageSender
    /// normal or instant array.
    pub fn project_for_user(
        &self,
        user_id: u32,
        recipient: PackageSystemDataLoaderRemovalBroadcastRecipient,
    ) -> Result<PackageSystemDataLoaderRemovalUserBroadcastProjection, String> {
        match (&self.targets, recipient) {
            (
                PackageSystemDataLoaderRemovalBroadcastTargets::AllRunningUsers,
                PackageSystemDataLoaderRemovalBroadcastRecipient::Normal,
            ) => {}
            (
                PackageSystemDataLoaderRemovalBroadcastTargets::AllRunningUsers,
                PackageSystemDataLoaderRemovalBroadcastRecipient::Instant,
            ) => {
                return Err("PackageSender all-running-user broadcasts do not have an instant-app delivery path".to_owned());
            }
            (
                PackageSystemDataLoaderRemovalBroadcastTargets::Explicit(targets),
                PackageSystemDataLoaderRemovalBroadcastRecipient::Normal,
            ) if targets.users.contains(&user_id) => {}
            (
                PackageSystemDataLoaderRemovalBroadcastTargets::Explicit(targets),
                PackageSystemDataLoaderRemovalBroadcastRecipient::Instant,
            ) if targets.instant_users.contains(&user_id) => {}
            (PackageSystemDataLoaderRemovalBroadcastTargets::Explicit(_), _) => {
                return Err(format!(
                    "PackageSender broadcast does not target user {user_id} as {recipient:?}"
                ));
            }
        }

        let visibility_allow_list = if recipient
            == PackageSystemDataLoaderRemovalBroadcastRecipient::Normal
            && self.attach_visibility_allow_list_to_platform_target
        {
            match self.broadcast_allow_list.as_ref() {
                None => PackageSystemDataLoaderRemovalVisibilityAllowListExtra::Absent,
                Some(allow_list) => match allow_list.get(&user_id) {
                    Some(app_ids) => {
                        let app_ids = app_ids
                            .iter()
                            .copied()
                            .map(|app_id| {
                                i32::try_from(app_id).map_err(|_| {
                                    format!(
                                        "Package AppsFilter visibility appId {app_id} exceeds Android's signed int transport"
                                    )
                                })
                            })
                            .collect::<Result<Vec<_>, _>>()?;
                        PackageSystemDataLoaderRemovalVisibilityAllowListExtra::Values(app_ids)
                    }
                    // `SparseArray.get(userId)` is null, but BroadcastHelper still writes the
                    // platform-only extra because the outer allow-list was non-null.
                    None => PackageSystemDataLoaderRemovalVisibilityAllowListExtra::Null,
                },
            }
        } else {
            PackageSystemDataLoaderRemovalVisibilityAllowListExtra::Absent
        };
        let queue_allow_list = match (&self.broadcast_allow_list, recipient) {
            (Some(allow_list), PackageSystemDataLoaderRemovalBroadcastRecipient::Normal) => {
                allow_list.get(&user_id).cloned()
            }
            _ => None,
        };
        let (payload, extra_uid, extra_replacing) =
            PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec::encode(
                &self.payload,
                user_id,
                visibility_allow_list,
            )?;
        Ok(PackageSystemDataLoaderRemovalUserBroadcastProjection {
            extra_uid,
            extra_replacing,
            action: self.action,
            package_data_name: self.package_data_name.clone(),
            target_package: self.target_package.clone(),
            payload,
            receiver_flags: self.receiver_flags,
            user_id,
            queue_allow_list,
            required_permission: (recipient
                == PackageSystemDataLoaderRemovalBroadcastRecipient::Instant)
                .then_some(ACCESS_INSTANT_APPS_PERMISSION),
            options: self.options,
            ordered: self.ordered,
            sticky: self.sticky,
        })
    }
}

/// PackageSender's selected delivery branch for a concrete user.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageSystemDataLoaderRemovalBroadcastRecipient {
    /// Ordinary PackageSender delivery with its AppsFilter allow-list.
    Normal,
    /// Instant-app delivery requiring `ACCESS_INSTANT_APPS` and no AppsFilter allow-list.
    Instant,
}

/// Exact `EXTRA_VISIBILITY_ALLOW_LIST` state in a platform-targeted one-user Intent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageSystemDataLoaderRemovalVisibilityAllowListExtra {
    /// The Intent has no visibility extra.
    Absent,
    /// The Intent has the extra with Java `null` value.
    Null,
    /// The Intent has the exact per-user app-id list.
    Values(Vec<i32>),
}

/// Opaque Package-owned one-user Android Intent extras transport.
///
/// Unlike the envelope's base payload, this has the per-user `EXTRA_UID` remap,
/// `EXTRA_USER_HANDLE`, and platform visibility-extra state already encoded.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSystemDataLoaderRemovalOpaqueUserBroadcastPayload(Vec<u8>);

impl PackageSystemDataLoaderRemovalOpaqueUserBroadcastPayload {
    /// Raw versioned per-user transport bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// Fully selected PackageSender delivery for exactly one user.
///
/// AMS only transports this value to its queue. It owns running-user enumeration and live
/// temporary-allowlist duration, but cannot amend payload extras, visibility, identity, or target
/// selection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSystemDataLoaderRemovalUserBroadcastProjection {
    extra_uid: Option<i32>,
    extra_replacing: Option<bool>,
    action: PackageSystemDataLoaderRemovalBroadcastAction,
    package_data_name: Option<String>,
    target_package: Option<String>,
    payload: PackageSystemDataLoaderRemovalOpaqueUserBroadcastPayload,
    receiver_flags: u32,
    user_id: u32,
    queue_allow_list: Option<Vec<u32>>,
    required_permission: Option<&'static str>,
    options: PackageSystemDataLoaderRemovalBroadcastOptions,
    ordered: bool,
    sticky: bool,
}

impl PackageSystemDataLoaderRemovalUserBroadcastProjection {
    /// Original EXTRA_UID after this Package owner's concrete-user remap.
    pub fn extra_uid(&self) -> Option<i32> {
        self.extra_uid
    }
    /// Original EXTRA_REPLACING presence/value from PackageRemovedInfo.
    pub fn extra_replacing(&self) -> Option<bool> {
        self.extra_replacing
    }
    /// Exact action for this one-user delivery.
    pub fn action(&self) -> PackageSystemDataLoaderRemovalBroadcastAction {
        self.action
    }

    /// Exact package data-URI component, if any.
    pub fn package_data_name(&self) -> Option<&str> {
        self.package_data_name.as_deref()
    }

    /// Exact explicit package target, if any.
    pub fn target_package(&self) -> Option<&str> {
        self.target_package.as_deref()
    }

    /// Immutable Package-generated transport payload, including all remapped extras.
    pub fn payload(&self) -> &PackageSystemDataLoaderRemovalOpaqueUserBroadcastPayload {
        &self.payload
    }

    /// Final receiver flags.
    pub fn receiver_flags(&self) -> u32 {
        self.receiver_flags
    }

    /// Concrete Android user chosen by PackageSender dispatch.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// Per-user queue visibility allow-list, if AppsFilter supplied one.
    pub fn queue_allow_list(&self) -> Option<&[u32]> {
        self.queue_allow_list.as_deref()
    }

    /// Required receiver permission for an instant-app dispatch, if any.
    pub fn required_permission(&self) -> Option<&'static str> {
        self.required_permission
    }

    /// Exact Package-owned broadcast option semantic.
    pub fn options(&self) -> PackageSystemDataLoaderRemovalBroadcastOptions {
        self.options
    }

    /// Whether this delivery is ordered.
    pub fn ordered(&self) -> bool {
        self.ordered
    }

    /// Whether this delivery is sticky.
    pub fn sticky(&self) -> bool {
        self.sticky
    }
}

/// Decoded one-user payload for the Android Intent mapping boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSystemDataLoaderRemovalDecodedUserBroadcastPayload {
    extras: PackageSystemDataLoaderRemovalDecodedBroadcastExtras,
    user_id: i32,
    visibility_allow_list: PackageSystemDataLoaderRemovalVisibilityAllowListExtra,
}

impl PackageSystemDataLoaderRemovalDecodedUserBroadcastPayload {
    /// All PackageRemovedInfo extras with `EXTRA_UID` already remapped for `user_id`.
    pub fn extras(&self) -> &PackageSystemDataLoaderRemovalDecodedBroadcastExtras {
        &self.extras
    }

    /// `Intent.EXTRA_USER_HANDLE` for this concrete delivery.
    pub fn user_id(&self) -> i32 {
        self.user_id
    }

    /// Exact platform-only `Intent.EXTRA_VISIBILITY_ALLOW_LIST` state.
    pub fn visibility_allow_list(&self) -> &PackageSystemDataLoaderRemovalVisibilityAllowListExtra {
        &self.visibility_allow_list
    }
}

/// Codec for the immutable one-user PackageSender transport projection.
pub struct PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec;

impl PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec {
    const MAGIC: [u8; 4] = *b"NPRU";
    const VERSION: u8 = 1;
    const VISIBILITY_ABSENT: u8 = 0;
    const VISIBILITY_NULL: u8 = 1;
    const VISIBILITY_VALUES: u8 = 2;

    fn encode(
        base: &PackageSystemDataLoaderRemovalOpaqueBroadcastPayload,
        user_id: u32,
        visibility_allow_list: PackageSystemDataLoaderRemovalVisibilityAllowListExtra,
    ) -> Result<
        (
            PackageSystemDataLoaderRemovalOpaqueUserBroadcastPayload,
            Option<i32>,
            Option<bool>,
        ),
        String,
    > {
        let user_id_i32 = i32::try_from(user_id)
            .map_err(|_| format!("Android user {user_id} exceeds signed Intent transport"))?;
        let mut extras = PackageSystemDataLoaderRemovalBroadcastPayloadCodec::decode(base)?;
        Self::remap_extra_uid(&mut extras, user_id_i32)?;
        let (uid, replacing) = match &extras {
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::None => (None, None),
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::Removal(value) => {
                (Some(value.uid()), value.replacing())
            }
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::SystemPackageRestored(value) => {
                (Some(value.uid()), Some(value.replacing()))
            }
        };
        let base = PackageSystemDataLoaderRemovalBroadcastPayloadCodec::encode(&extras)?;
        let base_length = u32::try_from(base.bytes().len())
            .map_err(|_| "Package one-user broadcast payload is too large".to_owned())?;
        let mut bytes = Vec::with_capacity(base.bytes().len().saturating_add(20));
        bytes.extend_from_slice(&Self::MAGIC);
        bytes.push(Self::VERSION);
        bytes.extend_from_slice(&user_id_i32.to_le_bytes());
        bytes.extend_from_slice(&base_length.to_le_bytes());
        bytes.extend_from_slice(base.bytes());
        match visibility_allow_list {
            PackageSystemDataLoaderRemovalVisibilityAllowListExtra::Absent => {
                bytes.push(Self::VISIBILITY_ABSENT);
            }
            PackageSystemDataLoaderRemovalVisibilityAllowListExtra::Null => {
                bytes.push(Self::VISIBILITY_NULL);
            }
            PackageSystemDataLoaderRemovalVisibilityAllowListExtra::Values(values) => {
                bytes.push(Self::VISIBILITY_VALUES);
                let length = u32::try_from(values.len())
                    .map_err(|_| "Package visibility allow-list is too large".to_owned())?;
                bytes.extend_from_slice(&length.to_le_bytes());
                for value in values {
                    bytes.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
        Ok((
            PackageSystemDataLoaderRemovalOpaqueUserBroadcastPayload(bytes),
            uid,
            replacing,
        ))
    }

    /// Decodes only at the native Intent construction boundary; AMS must not synthesize fields.
    pub fn decode(
        payload: &PackageSystemDataLoaderRemovalOpaqueUserBroadcastPayload,
    ) -> Result<PackageSystemDataLoaderRemovalDecodedUserBroadcastPayload, String> {
        let mut reader = PackageSystemDataLoaderRemovalPayloadReader::new(payload.bytes());
        let magic = reader.take(Self::MAGIC.len())?;
        if magic != Self::MAGIC {
            return Err("invalid Package one-user broadcast payload magic".to_owned());
        }
        let version = reader.read_u8()?;
        if version != Self::VERSION {
            return Err(format!(
                "unexpected Package one-user broadcast payload version {version}"
            ));
        }
        let user_id = reader.read_i32()?;
        if user_id < 0 {
            return Err("negative Package one-user broadcast user".to_owned());
        }
        let base_length = usize::try_from(reader.read_u32()?)
            .map_err(|_| "invalid Package one-user broadcast base length".to_owned())?;
        let base = PackageSystemDataLoaderRemovalOpaqueBroadcastPayload(
            reader.take(base_length)?.to_vec(),
        );
        let extras = PackageSystemDataLoaderRemovalBroadcastPayloadCodec::decode(&base)?;
        let visibility_allow_list = match reader.read_u8()? {
            Self::VISIBILITY_ABSENT => {
                PackageSystemDataLoaderRemovalVisibilityAllowListExtra::Absent
            }
            Self::VISIBILITY_NULL => PackageSystemDataLoaderRemovalVisibilityAllowListExtra::Null,
            Self::VISIBILITY_VALUES => {
                let length = usize::try_from(reader.read_u32()?)
                    .map_err(|_| "invalid Package visibility allow-list length".to_owned())?;
                let mut values = Vec::with_capacity(length);
                for _ in 0..length {
                    values.push(reader.read_i32()?);
                }
                PackageSystemDataLoaderRemovalVisibilityAllowListExtra::Values(values)
            }
            value => return Err(format!("invalid Package visibility allow-list tag {value}")),
        };
        reader.finish()?;
        Ok(PackageSystemDataLoaderRemovalDecodedUserBroadcastPayload {
            extras,
            user_id,
            visibility_allow_list,
        })
    }

    /// Decodes the exact opaque bytes delivered by ActivityThread to a Package-aware registered
    /// receiver. The private carrier remains Package-owned so Integration cannot duplicate or
    /// partially reinterpret the removal schema.
    pub fn decode_bytes(
        payload: &[u8],
    ) -> Result<PackageSystemDataLoaderRemovalDecodedUserBroadcastPayload, String> {
        Self::decode(&PackageSystemDataLoaderRemovalOpaqueUserBroadcastPayload(
            payload.to_vec(),
        ))
    }

    fn remap_extra_uid(
        extras: &mut PackageSystemDataLoaderRemovalDecodedBroadcastExtras,
        user_id: i32,
    ) -> Result<(), String> {
        let uid = match extras {
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::None => return Ok(()),
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::Removal(extras) => {
                &mut extras.uid
            }
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::SystemPackageRestored(extras) => {
                &mut extras.uid
            }
        };
        if *uid < 0 {
            return Ok(());
        }
        let current_user = i64::from(*uid) / PER_USER_RANGE;
        if current_user != i64::from(user_id) {
            let app_id = i64::from(*uid).rem_euclid(PER_USER_RANGE);
            let remapped = i64::from(user_id)
                .checked_mul(PER_USER_RANGE)
                .and_then(|prefix| prefix.checked_add(app_id))
                .ok_or_else(|| "Package per-user UID remap overflow".to_owned())?;
            *uid = i32::try_from(remapped)
                .map_err(|_| "Package per-user UID exceeds signed Intent transport".to_owned())?;
        }
        Ok(())
    }
}

/// PackageSender's `notifyPackageRemoved` step, placed exactly after FULLY_REMOVED and before a
/// possible UID_REMOVED broadcast.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSystemDataLoaderPackageRemovedNotification {
    package_name: String,
    uid: i32,
}

impl PackageSystemDataLoaderPackageRemovedNotification {
    /// Removed package name reported to PackageSender observers.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// AppId/UID reported by PackageRemovedInfo before per-user broadcast remapping.
    pub fn uid(&self) -> i32 {
        self.uid
    }
}

/// One ordered normal-removal PackageRemovedInfo effect.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageSystemDataLoaderRemovalBroadcastStep {
    /// Dispatch this exact encoded PackageSender broadcast.
    Broadcast(PackageSystemDataLoaderRemovalBroadcast),
    /// Run PackageSender's observer notification at this point in the broadcast sequence.
    NotifyPackageRemoved(PackageSystemDataLoaderPackageRemovedNotification),
}

/// Immutable one-shot `PackageRemovedInfo` transport envelope for a committed Package removal.
///
/// It is created while Package still owns the pre-removal `Computer`/AppsFilter facts, retained
/// only by the in-flight deletion transaction, and consumed after Package releases its install
/// lock. It intentionally contains no AMS snapshot or queue state. In particular,
/// `ACTION_PACKAGE_DATA_CLEARED` is excluded: API 34's AMS clear-data completion path owns that
/// action, its resolved-user UID, and its live single-user visibility query.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSystemDataLoaderRemovalBroadcastEnvelope {
    package_removed_steps: Vec<PackageSystemDataLoaderRemovalBroadcastStep>,
    system_package_updated_broadcasts: Vec<PackageSystemDataLoaderRemovalBroadcast>,
}

/// Private assembly context for one immutable PackageSender projection.
struct PackageSystemDataLoaderRemovalBroadcastInput {
    action: PackageSystemDataLoaderRemovalBroadcastAction,
    package_data_name: Option<String>,
    target_package: Option<String>,
    payload: PackageSystemDataLoaderRemovalOpaqueBroadcastPayload,
    receiver_flags: u32,
    targets: PackageSystemDataLoaderRemovalBroadcastTargets,
    broadcast_allow_list: Option<BTreeMap<u32, Vec<u32>>>,
    attach_visibility_allow_list_to_platform_target: bool,
    options: PackageSystemDataLoaderRemovalBroadcastOptions,
}

impl PackageSystemDataLoaderRemovalBroadcastEnvelope {
    fn from_event(event: &PackageSystemDataLoaderRemovalEvent) -> Result<Self, String> {
        if event.package_name.is_empty() {
            return Err("Package removal broadcast requires a non-empty package name".to_owned());
        }
        let removed_uid =
            i32::try_from(event.removed_app_id.unwrap_or(event.app_id)).map_err(|_| {
                format!(
                    "Package removal broadcast appId {} does not fit Android's signed UID field",
                    event.removed_app_id.unwrap_or(event.app_id)
                )
            })?;
        let normal_targets = PackageSystemDataLoaderRemovalBroadcastTargets::Explicit(
            PackageSystemDataLoaderRemovalExplicitBroadcastTargets {
                users: event.broadcast_users.clone(),
                instant_users: event.instant_users.clone(),
            },
        );
        let common_extras = PackageSystemDataLoaderRemovalBroadcastExtras {
            uid: removed_uid,
            data_removed: event.data_removed,
            system_update_uninstall: event.kind
                == PackageSystemDataLoaderRemovalKind::SystemUpdateRestored,
            dont_kill_app: !event.kill_app(),
            user_initiated: !event.removed_by_system(),
            replacing: event.replacing().then_some(true),
            removed_for_all_users: event.removed_for_all_users,
            package_name: None,
        };
        let common_payload = PackageSystemDataLoaderRemovalBroadcastPayloadCodec::encode(
            &PackageSystemDataLoaderRemovalDecodedBroadcastExtras::Removal(common_extras),
        )?;
        let mut package_removed_steps = Vec::new();

        if let Some(installer_package) = event.installer_package.as_deref() {
            package_removed_steps.push(PackageSystemDataLoaderRemovalBroadcastStep::Broadcast(
                Self::broadcast(PackageSystemDataLoaderRemovalBroadcastInput {
                    action: PackageSystemDataLoaderRemovalBroadcastAction::PackageRemoved,
                    package_data_name: Some(event.package_name.clone()),
                    target_package: Some(installer_package.to_owned()),
                    payload: common_payload.clone(),
                    receiver_flags: 0,
                    targets: normal_targets.clone(),
                    broadcast_allow_list: None,
                    attach_visibility_allow_list_to_platform_target: false,
                    options: PackageSystemDataLoaderRemovalBroadcastOptions::None,
                }),
            ));
        }

        if !event.static_shared_library {
            package_removed_steps.push(PackageSystemDataLoaderRemovalBroadcastStep::Broadcast(
                Self::broadcast(PackageSystemDataLoaderRemovalBroadcastInput {
                    action: PackageSystemDataLoaderRemovalBroadcastAction::PackageRemoved,
                    package_data_name: Some(event.package_name.clone()),
                    target_package: None,
                    payload: common_payload.clone(),
                    receiver_flags: 0,
                    targets: normal_targets.clone(),
                    broadcast_allow_list: event.broadcast_allow_list.clone(),
                    attach_visibility_allow_list_to_platform_target: false,
                    options: PackageSystemDataLoaderRemovalBroadcastOptions::None,
                }),
            ));
            package_removed_steps.push(PackageSystemDataLoaderRemovalBroadcastStep::Broadcast(
                Self::broadcast(PackageSystemDataLoaderRemovalBroadcastInput {
                    action: PackageSystemDataLoaderRemovalBroadcastAction::PackageRemovedInternal,
                    package_data_name: Some(event.package_name.clone()),
                    target_package: Some(PLATFORM_PACKAGE_NAME.to_owned()),
                    payload: common_payload.clone(),
                    receiver_flags: 0,
                    targets: normal_targets.clone(),
                    broadcast_allow_list: event.broadcast_allow_list.clone(),
                    attach_visibility_allow_list_to_platform_target: true,
                    options: PackageSystemDataLoaderRemovalBroadcastOptions::None,
                }),
            ));
            if event.data_removed
                && event.kind != PackageSystemDataLoaderRemovalKind::SystemUpdateRestored
            {
                package_removed_steps.push(PackageSystemDataLoaderRemovalBroadcastStep::Broadcast(
                    Self::broadcast(PackageSystemDataLoaderRemovalBroadcastInput {
                        action: PackageSystemDataLoaderRemovalBroadcastAction::PackageFullyRemoved,
                        package_data_name: Some(event.package_name.clone()),
                        target_package: None,
                        payload: common_payload,
                        receiver_flags: FLAG_RECEIVER_INCLUDE_BACKGROUND,
                        targets: normal_targets.clone(),
                        broadcast_allow_list: event.broadcast_allow_list.clone(),
                        attach_visibility_allow_list_to_platform_target: false,
                        options: PackageSystemDataLoaderRemovalBroadcastOptions::None,
                    }),
                ));
                package_removed_steps.push(
                    PackageSystemDataLoaderRemovalBroadcastStep::NotifyPackageRemoved(
                        PackageSystemDataLoaderPackageRemovedNotification {
                            package_name: event.package_name.clone(),
                            uid: removed_uid,
                        },
                    ),
                );
            }
        }

        if !event.static_shared_library && event.removed_app_id.is_some() {
            let uid_extras = PackageSystemDataLoaderRemovalBroadcastExtras {
                uid: removed_uid,
                data_removed: event.data_removed,
                system_update_uninstall: event.kind
                    == PackageSystemDataLoaderRemovalKind::SystemUpdateRestored,
                dont_kill_app: !event.kill_app(),
                user_initiated: !event.removed_by_system(),
                replacing: event.replacing().then_some(true),
                removed_for_all_users: event.removed_for_all_users,
                package_name: event.replacing().then(|| event.package_name.clone()),
            };
            let uid_payload = PackageSystemDataLoaderRemovalBroadcastPayloadCodec::encode(
                &PackageSystemDataLoaderRemovalDecodedBroadcastExtras::Removal(uid_extras),
            )?;
            package_removed_steps.push(PackageSystemDataLoaderRemovalBroadcastStep::Broadcast(
                Self::broadcast(PackageSystemDataLoaderRemovalBroadcastInput {
                    action: PackageSystemDataLoaderRemovalBroadcastAction::UidRemoved,
                    package_data_name: None,
                    target_package: None,
                    payload: uid_payload,
                    receiver_flags: FLAG_RECEIVER_INCLUDE_BACKGROUND,
                    targets: normal_targets,
                    broadcast_allow_list: event.broadcast_allow_list.clone(),
                    attach_visibility_allow_list_to_platform_target: false,
                    options: PackageSystemDataLoaderRemovalBroadcastOptions::None,
                }),
            ));
        }

        let mut system_package_updated_broadcasts = Vec::new();
        if event.kind == PackageSystemDataLoaderRemovalKind::SystemUpdateRestored {
            let restored_payload = PackageSystemDataLoaderRemovalBroadcastPayloadCodec::encode(
                &PackageSystemDataLoaderRemovalDecodedBroadcastExtras::SystemPackageRestored(
                    PackageSystemDataLoaderSystemPackageRestoredBroadcastExtras {
                        uid: removed_uid,
                    },
                ),
            )?;
            let all_running_users = PackageSystemDataLoaderRemovalBroadcastTargets::AllRunningUsers;
            system_package_updated_broadcasts.push(Self::broadcast(
                PackageSystemDataLoaderRemovalBroadcastInput {
                    action: PackageSystemDataLoaderRemovalBroadcastAction::PackageAdded,
                    package_data_name: Some(event.package_name.clone()),
                    target_package: None,
                    payload: restored_payload.clone(),
                    receiver_flags: 0,
                    targets: all_running_users.clone(),
                    broadcast_allow_list: event.broadcast_allow_list.clone(),
                    attach_visibility_allow_list_to_platform_target: false,
                    options: PackageSystemDataLoaderRemovalBroadcastOptions::None,
                },
            ));
            if let Some(installer_package) = event.installer_package.as_deref() {
                system_package_updated_broadcasts.push(Self::broadcast(
                    PackageSystemDataLoaderRemovalBroadcastInput {
                        action: PackageSystemDataLoaderRemovalBroadcastAction::PackageAdded,
                        package_data_name: Some(event.package_name.clone()),
                        target_package: Some(installer_package.to_owned()),
                        payload: restored_payload.clone(),
                        receiver_flags: 0,
                        targets: all_running_users.clone(),
                        broadcast_allow_list: None,
                        attach_visibility_allow_list_to_platform_target: false,
                        options: PackageSystemDataLoaderRemovalBroadcastOptions::None,
                    },
                ));
                system_package_updated_broadcasts.push(Self::broadcast(
                    PackageSystemDataLoaderRemovalBroadcastInput {
                        action: PackageSystemDataLoaderRemovalBroadcastAction::PackageReplaced,
                        package_data_name: Some(event.package_name.clone()),
                        target_package: Some(installer_package.to_owned()),
                        payload: restored_payload.clone(),
                        receiver_flags: 0,
                        targets: all_running_users.clone(),
                        broadcast_allow_list: None,
                        attach_visibility_allow_list_to_platform_target: false,
                        options: PackageSystemDataLoaderRemovalBroadcastOptions::None,
                    },
                ));
            }
            system_package_updated_broadcasts.push(Self::broadcast(
                PackageSystemDataLoaderRemovalBroadcastInput {
                    action: PackageSystemDataLoaderRemovalBroadcastAction::PackageReplaced,
                    package_data_name: Some(event.package_name.clone()),
                    target_package: None,
                    payload: restored_payload,
                    receiver_flags: 0,
                    targets: all_running_users.clone(),
                    broadcast_allow_list: event.broadcast_allow_list.clone(),
                    attach_visibility_allow_list_to_platform_target: false,
                    options: PackageSystemDataLoaderRemovalBroadcastOptions::None,
                },
            ));
            let no_extras = PackageSystemDataLoaderRemovalBroadcastPayloadCodec::encode(
                &PackageSystemDataLoaderRemovalDecodedBroadcastExtras::None,
            )?;
            system_package_updated_broadcasts.push(Self::broadcast(
                PackageSystemDataLoaderRemovalBroadcastInput {
                    action: PackageSystemDataLoaderRemovalBroadcastAction::MyPackageReplaced,
                    package_data_name: None,
                    target_package: Some(event.package_name.clone()),
                    payload: no_extras,
                    receiver_flags: 0,
                    targets: all_running_users,
                    broadcast_allow_list: None,
                    attach_visibility_allow_list_to_platform_target: false,
                    options: PackageSystemDataLoaderRemovalBroadcastOptions::TemporaryAllowlist(
                        PackageSystemDataLoaderRemovalTemporaryAllowlistRequest::package_replaced(),
                    ),
                },
            ));
        }

        Ok(Self {
            package_removed_steps,
            system_package_updated_broadcasts,
        })
    }

    fn broadcast(
        input: PackageSystemDataLoaderRemovalBroadcastInput,
    ) -> PackageSystemDataLoaderRemovalBroadcast {
        PackageSystemDataLoaderRemovalBroadcast {
            action: input.action,
            package_data_name: input.package_data_name,
            target_package: input.target_package,
            payload: input.payload,
            receiver_flags: FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT | input.receiver_flags,
            targets: input.targets,
            broadcast_allow_list: input.broadcast_allow_list,
            attach_visibility_allow_list_to_platform_target: input
                .attach_visibility_allow_list_to_platform_target,
            options: input.options,
            ordered: false,
            sticky: false,
        }
    }

    /// Ordered normal-removal broadcasts and PackageSender notifications.
    pub fn package_removed_steps(&self) -> &[PackageSystemDataLoaderRemovalBroadcastStep] {
        &self.package_removed_steps
    }

    /// Restored-system-package ADDED/REPLACED/MY_PACKAGE_REPLACED fan-out.
    pub fn system_package_updated_broadcasts(&self) -> &[PackageSystemDataLoaderRemovalBroadcast] {
        &self.system_package_updated_broadcasts
    }
}

/// Bounded reader for Package's own removal-broadcast payload schema.
struct PackageSystemDataLoaderRemovalPayloadReader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> PackageSystemDataLoaderRemovalPayloadReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn expect_header(&mut self) -> Result<(), String> {
        let magic = self.take(PackageSystemDataLoaderRemovalBroadcastPayloadCodec::MAGIC.len())?;
        if magic != PackageSystemDataLoaderRemovalBroadcastPayloadCodec::MAGIC {
            return Err("invalid Package removal broadcast payload magic".to_owned());
        }
        let version = self.read_u8()?;
        if version != PackageSystemDataLoaderRemovalBroadcastPayloadCodec::VERSION {
            return Err(format!(
                "unexpected Package removal broadcast payload version {version}"
            ));
        }
        Ok(())
    }

    fn read_i32(&mut self) -> Result<i32, String> {
        let bytes: [u8; 4] = self
            .take(4)?
            .try_into()
            .map_err(|_| "invalid Package removal i32 payload".to_owned())?;
        Ok(i32::from_le_bytes(bytes))
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        let bytes: [u8; 4] = self
            .take(4)?
            .try_into()
            .map_err(|_| "invalid Package removal u32 payload".to_owned())?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        self.take(1).map(|bytes| bytes[0])
    }

    fn read_bool(&mut self) -> Result<bool, String> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            value => Err(format!("invalid Package removal bool payload {value}")),
        }
    }

    fn read_string(&mut self) -> Result<String, String> {
        let length = usize::try_from(self.read_u32()?)
            .map_err(|_| "invalid Package removal string length".to_owned())?;
        let bytes = self.take(length)?;
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| "Package removal broadcast payload has non-UTF-8 string".to_owned())
    }

    fn take(&mut self, length: usize) -> Result<&'a [u8], String> {
        let end = self
            .position
            .checked_add(length)
            .ok_or_else(|| "Package removal broadcast payload length overflow".to_owned())?;
        let bytes = self
            .bytes
            .get(self.position..end)
            .ok_or_else(|| "truncated Package removal broadcast payload".to_owned())?;
        self.position = end;
        Ok(bytes)
    }

    fn finish(&self) -> Result<(), String> {
        if self.position == self.bytes.len() {
            Ok(())
        } else {
            Err("Package removal broadcast payload has trailing bytes".to_owned())
        }
    }
}

/// Package-owned observer endpoint consumed by the AMS removal bridge.
///
/// The implementation remains in Package because both calls are `PackageSender`/
/// `PackageManagerService` responsibilities: the first reaches PackageList observers and clears
/// the framework `UserPackage` cache; the second applies a fresh Package visibility filter before
/// consuming a pending no-kill install observer.  AMS never keeps Package observer state.
pub trait PackageSystemDataLoaderRemovalPackageCallbacks: Send + Sync + 'static {
    /// Performs `PackageSender.notifyPackageRemoved(packageName, uid)` at its ordered envelope
    /// step.
    fn notify_package_removed(&self, package_name: &str, uid: i32) -> Result<(), String>;

    /// Performs `PackageManagerService.notifyPackagesReplacedReceived(packages)` after an app
    /// thread did not receive a replacement dispatch.
    fn notify_packages_replaced_received(&self, packages: &[String]) -> Result<(), String>;
}

/// Real non-Package effects used by Package's system-DataLoader deletion transaction.
///
/// The implementation is a write-once Integration bridge to the existing DevicePolicy,
/// Permission, and D03 authorities. It owns no Package registry and must not create a replacement
/// broadcast queue, Package snapshot, or installer session source. A missing bridge or failed
/// pre-commit check/freezer effect prevents Package mutation; a later Permission/broadcast
/// failure is reported after the durable Package transition because API-34's asynchronous deletion
/// cannot roll it back.
/// PackageInstaller remains responsible for logging its asynchronous callback failure, matching
/// `PackageInstallerSession`'s handler path.
pub trait PackageSystemDataLoaderRemovalEffects: Send + Sync + 'static {
    /// Attaches Package's sole observer endpoint before the bridge can report readiness.
    ///
    /// Integration adapts this endpoint to AMS's existing narrow callbacks; it must retain the
    /// same value and invoke it directly, rather than duplicating Package observers, visibility,
    /// or pending install-observer state.
    fn attach_package_removal_callbacks(
        &self,
        callbacks: Arc<dyn PackageSystemDataLoaderRemovalPackageCallbacks>,
    ) -> Result<(), String>;

    /// Returns DevicePolicy's current active-device-admin result for this removal scope.
    ///
    /// This is the narrow `PackageManagerService.isPackageDeviceAdmin(package, USER_ALL)`
    /// preflight used by `DeletePackageHelper.deletePackageX`.  Package passes the exact
    /// `UserHandle.USER_ALL` value and must propagate a missing or failed DPM read instead of
    /// deleting a protected package from its registry.
    fn is_package_device_admin(&self, package_name: &str, user_id: i32) -> Result<bool, String>;

    /// Runs D03's PackageFreezer/force-stop portion after Package marks the package frozen and
    /// before Package destroys data or publishes the replacement snapshot.
    ///
    /// `reason` and `application_exit_reason` are the exact `deletePackageX` and
    /// `ApplicationExitInfo.REASON_OTHER` arguments from API 34's
    /// `freezePackageForDelete` call.
    fn begin_package_removal(
        &self,
        event: &PackageSystemDataLoaderRemovalEvent,
        reason: &str,
        application_exit_reason: i32,
    ) -> Result<(), String>;

    /// Delivers PermissionManager's per-user `onPackageUninstalled` transition after Package has
    /// atomically published the new snapshot. `final_app_id_owner` selects the shared-UID branch.
    fn on_package_uninstalled(
        &self,
        package_name: &str,
        app_id: u32,
        user_id: u32,
        final_app_id_owner: bool,
    ) -> Result<(), String>;

    /// Delivers PermissionManager's global declaration cleanup after a complete Package removal.
    fn on_package_removed(&self, package_name: &str) -> Result<(), String>;

    /// Sends the normal `PackageRemovedInfo.sendPackageRemovedBroadcasts` fan-out after Package
    /// and Permission have observed the committed state.
    ///
    /// The bridge must consume `package_removed_steps` strictly in order. The envelope already
    /// contains Package's action, data-URI, target package, opaque extras, final flags,
    /// normal/instant user arrays, and pre-removal AppsFilter allow-list; the broadcast owner
    /// must not recreate those facts from its own state.
    fn send_package_removed_broadcasts(
        &self,
        envelope: &PackageSystemDataLoaderRemovalBroadcastEnvelope,
    ) -> Result<(), String>;

    /// Sends `PackageRemovedInfo.sendSystemPackageUpdatedBroadcasts` only after a successful
    /// updated-system rollback.
    ///
    /// `AllRunningUsers` intentionally delegates only the live running-user lookup and the
    /// package-replaced temporary-allowlist duration to AMS. All Package facts remain in the
    /// supplied envelope.
    fn send_system_package_updated_broadcasts(
        &self,
        envelope: &PackageSystemDataLoaderRemovalBroadcastEnvelope,
    ) -> Result<(), String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(
        kind: PackageSystemDataLoaderRemovalKind,
        static_shared_library: bool,
        removed_app_id: Option<u32>,
        installer_package: Option<&str>,
    ) -> PackageSystemDataLoaderRemovalEvent {
        PackageSystemDataLoaderRemovalEvent::new(PackageSystemDataLoaderRemovalRequest {
            package_name: "com.android.example".to_owned(),
            app_id: 10_042,
            removed_app_id,
            installer_package: installer_package.map(str::to_owned),
            affected_users: vec![0, 10],
            broadcast_users: vec![10],
            instant_users: vec![0],
            broadcast_allow_list: Some(BTreeMap::from([
                (0, vec![10_043]),
                (10, vec![10_043, 10_044]),
            ])),
            static_shared_library,
            data_removed: true,
            external: false,
            removed_for_all_users: true,
            removed_package_version_code: 42,
            kind,
            removed_by_system: true,
            kill_app: true,
        })
    }

    fn broadcast(
        step: &PackageSystemDataLoaderRemovalBroadcastStep,
    ) -> &PackageSystemDataLoaderRemovalBroadcast {
        match step {
            PackageSystemDataLoaderRemovalBroadcastStep::Broadcast(broadcast) => broadcast,
            PackageSystemDataLoaderRemovalBroadcastStep::NotifyPackageRemoved(_) => {
                panic!("expected PackageSender broadcast step")
            }
        }
    }

    #[test]
    fn full_removal_envelope_preserves_package_removed_info_order_and_allow_list() {
        let envelope = event(
            PackageSystemDataLoaderRemovalKind::FullyRemoved,
            false,
            Some(10_042),
            Some("com.android.installer"),
        )
        .broadcast_envelope()
        .unwrap();

        let steps = envelope.package_removed_steps();
        assert_eq!(steps.len(), 6);
        assert_eq!(
            broadcast(&steps[0]).action(),
            PackageSystemDataLoaderRemovalBroadcastAction::PackageRemoved
        );
        assert_eq!(
            broadcast(&steps[0]).target_package(),
            Some("com.android.installer")
        );
        assert_eq!(broadcast(&steps[0]).broadcast_allow_list(), None);
        assert_eq!(
            broadcast(&steps[1]).action(),
            PackageSystemDataLoaderRemovalBroadcastAction::PackageRemoved
        );
        assert_eq!(
            broadcast(&steps[2]).action(),
            PackageSystemDataLoaderRemovalBroadcastAction::PackageRemovedInternal
        );
        assert!(broadcast(&steps[2]).attach_visibility_allow_list_to_platform_target());
        assert_eq!(
            broadcast(&steps[3]).action(),
            PackageSystemDataLoaderRemovalBroadcastAction::PackageFullyRemoved
        );
        assert_eq!(broadcast(&steps[3]).receiver_flags(), 0x0500_0000);
        assert!(matches!(
            &steps[4],
            PackageSystemDataLoaderRemovalBroadcastStep::NotifyPackageRemoved(notification)
                if notification.package_name() == "com.android.example" && notification.uid() == 10_042
        ));
        assert_eq!(
            broadcast(&steps[5]).action(),
            PackageSystemDataLoaderRemovalBroadcastAction::UidRemoved
        );
        assert_eq!(broadcast(&steps[5]).package_data_name(), None);
        assert_eq!(broadcast(&steps[5]).receiver_flags(), 0x0500_0000);
        let allow_list = broadcast(&steps[1]).broadcast_allow_list().unwrap();
        assert_eq!(
            allow_list.get(&10).map(Vec::as_slice),
            Some(&[10_043, 10_044][..])
        );
        match broadcast(&steps[1]).targets() {
            PackageSystemDataLoaderRemovalBroadcastTargets::Explicit(targets) => {
                assert_eq!(targets.users(), &[10]);
                assert_eq!(targets.instant_users(), &[0]);
            }
            PackageSystemDataLoaderRemovalBroadcastTargets::AllRunningUsers => {
                panic!("normal removal unexpectedly resolves running users")
            }
        }
        match PackageSystemDataLoaderRemovalBroadcastPayloadCodec::decode(
            broadcast(&steps[1]).payload(),
        )
        .unwrap()
        {
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::Removal(extras) => {
                assert_eq!(extras.uid(), 10_042);
                assert!(extras.data_removed());
                assert!(!extras.system_update_uninstall());
                assert!(!extras.dont_kill_app());
                assert!(!extras.user_initiated());
                assert_eq!(extras.replacing(), None);
                assert!(extras.removed_for_all_users());
                assert_eq!(extras.package_name(), None);
            }
            _ => panic!("PACKAGE_REMOVED did not carry common removal extras"),
        }
        assert!(envelope.system_package_updated_broadcasts().is_empty());
    }

    #[test]
    fn restored_system_package_uses_live_running_users_and_package_replaced_option() {
        let envelope = event(
            PackageSystemDataLoaderRemovalKind::SystemUpdateRestored,
            false,
            None,
            Some("com.android.installer"),
        )
        .broadcast_envelope()
        .unwrap();

        assert_eq!(envelope.package_removed_steps().len(), 3);
        match PackageSystemDataLoaderRemovalBroadcastPayloadCodec::decode(
            broadcast(&envelope.package_removed_steps()[1]).payload(),
        )
        .unwrap()
        {
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::Removal(extras) => {
                assert!(extras.system_update_uninstall());
                assert_eq!(extras.replacing(), Some(true));
                assert_eq!(extras.package_name(), None);
            }
            _ => panic!("restored system PACKAGE_REMOVED did not carry common removal extras"),
        }
        let broadcasts = envelope.system_package_updated_broadcasts();
        assert_eq!(broadcasts.len(), 5);
        assert_eq!(
            broadcasts[0].action(),
            PackageSystemDataLoaderRemovalBroadcastAction::PackageAdded
        );
        assert_eq!(broadcasts[0].target_package(), None);
        assert_eq!(
            broadcasts[1].target_package(),
            Some("com.android.installer")
        );
        assert_eq!(
            broadcasts[2].action(),
            PackageSystemDataLoaderRemovalBroadcastAction::PackageReplaced
        );
        assert_eq!(broadcasts[3].target_package(), None);
        assert_eq!(
            broadcasts[4].action(),
            PackageSystemDataLoaderRemovalBroadcastAction::MyPackageReplaced
        );
        assert_eq!(broadcasts[4].package_data_name(), None);
        assert_eq!(broadcasts[4].target_package(), Some("com.android.example"));
        match broadcasts[4].options() {
            PackageSystemDataLoaderRemovalBroadcastOptions::TemporaryAllowlist(request) => {
                assert_eq!(request.allowlist_type(), 0);
                assert_eq!(request.reason_code(), 311);
                assert_eq!(request.reason_tag(), "");
            }
            PackageSystemDataLoaderRemovalBroadcastOptions::None => {
                panic!("MY_PACKAGE_REPLACED omitted its temporary allow-list request")
            }
        }
        assert!(matches!(
            broadcasts[0].targets(),
            PackageSystemDataLoaderRemovalBroadcastTargets::AllRunningUsers
        ));
        assert_eq!(broadcasts[0].receiver_flags(), 0x0400_0000);
        match PackageSystemDataLoaderRemovalBroadcastPayloadCodec::decode(broadcasts[0].payload())
            .unwrap()
        {
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::SystemPackageRestored(extras) => {
                assert_eq!(extras.uid(), 10_042);
                assert!(extras.replacing());
            }
            _ => panic!("PACKAGE_ADDED did not carry restored-system-package extras"),
        }
        assert!(matches!(
            PackageSystemDataLoaderRemovalBroadcastPayloadCodec::decode(broadcasts[4].payload())
                .unwrap(),
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::None
        ));
    }

    #[test]
    fn static_shared_library_stops_after_installer_package_removed() {
        let envelope = event(
            PackageSystemDataLoaderRemovalKind::FullyRemoved,
            true,
            Some(10_042),
            Some("com.android.installer"),
        )
        .broadcast_envelope()
        .unwrap();

        let steps = envelope.package_removed_steps();
        assert_eq!(steps.len(), 1);
        assert_eq!(
            broadcast(&steps[0]).action(),
            PackageSystemDataLoaderRemovalBroadcastAction::PackageRemoved
        );
        assert_eq!(
            broadcast(&steps[0]).target_package(),
            Some("com.android.installer")
        );
    }

    #[test]
    fn one_user_projection_remaps_uid_and_keeps_platform_visibility_opaque() {
        let envelope = event(
            PackageSystemDataLoaderRemovalKind::FullyRemoved,
            false,
            Some(10_042),
            Some("com.android.installer"),
        )
        .broadcast_envelope()
        .unwrap();
        let internal = broadcast(&envelope.package_removed_steps()[2]);
        let projection = internal
            .project_for_user(10, PackageSystemDataLoaderRemovalBroadcastRecipient::Normal)
            .unwrap();
        assert_eq!(projection.user_id(), 10);
        assert_eq!(projection.queue_allow_list(), Some(&[10_043, 10_044][..]));
        assert_eq!(projection.required_permission(), None);
        let payload =
            PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec::decode(projection.payload())
                .unwrap();
        assert_eq!(payload.user_id(), 10);
        assert_eq!(
            payload.visibility_allow_list(),
            &PackageSystemDataLoaderRemovalVisibilityAllowListExtra::Values(vec![10_043, 10_044])
        );
        match payload.extras() {
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::Removal(extras) => {
                assert_eq!(extras.uid(), 1_010_042);
            }
            _ => panic!("per-user PACKAGE_REMOVED extras were lost"),
        }
    }

    #[test]
    fn one_user_projection_preserves_instant_split_and_live_running_user_rule() {
        let envelope = event(
            PackageSystemDataLoaderRemovalKind::SystemUpdateRestored,
            false,
            None,
            Some("com.android.installer"),
        )
        .broadcast_envelope()
        .unwrap();
        let removed = broadcast(&envelope.package_removed_steps()[1]);
        let instant = removed
            .project_for_user(0, PackageSystemDataLoaderRemovalBroadcastRecipient::Instant)
            .unwrap();
        assert_eq!(instant.queue_allow_list(), None);
        assert_eq!(
            instant.required_permission(),
            Some("android.permission.ACCESS_INSTANT_APPS")
        );
        assert!(removed
            .project_for_user(
                10,
                PackageSystemDataLoaderRemovalBroadcastRecipient::Instant
            )
            .is_err());

        let added = &envelope.system_package_updated_broadcasts()[0];
        let running = added
            .project_for_user(42, PackageSystemDataLoaderRemovalBroadcastRecipient::Normal)
            .unwrap();
        let payload =
            PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec::decode(running.payload())
                .unwrap();
        assert_eq!(payload.user_id(), 42);
        match payload.extras() {
            PackageSystemDataLoaderRemovalDecodedBroadcastExtras::SystemPackageRestored(extras) => {
                assert_eq!(extras.uid(), 4_210_042);
            }
            _ => panic!("running-user PACKAGE_ADDED extras were lost"),
        }
    }
}

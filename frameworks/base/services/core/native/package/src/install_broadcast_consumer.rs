// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned immutable post-install broadcast projections.
//!
//! This module is the narrow `InstallPackageHelper.handlePackagePostInstall` handoff to the
//! existing D03 BroadcastQueue transport. Package selects all package, user, UID, AppsFilter, and
//! no-kill facts while its transaction is still authoritative. The broadcast owner receives only
//! immutable one-user projections and never recreates Package visibility or install state.

use std::collections::{BTreeMap, BTreeSet};

const PER_USER_RANGE: i64 = 100_000;
const ACCESS_INSTANT_APPS_PERMISSION: &str = "android.permission.ACCESS_INSTANT_APPS";
const FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT: u32 = 0x0400_0000;
const FLAG_RECEIVER_INCLUDE_BACKGROUND: u32 = 0x0100_0000;
const TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED: i32 = 0;
const REASON_PACKAGE_REPLACED: i32 = 311;
const DATA_LOADER_NONE: i32 = 0;
const DATA_LOADER_STREAMING: i32 = 1;
const DATA_LOADER_INCREMENTAL: i32 = 2;

/// API-34 Package post-install kind selected by the real Package transaction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageInstallBroadcastKind {
    /// A new package install, including a first install restored from backup.
    NewInstall,
    /// A normal replacement of an installed package.
    Update,
    /// A replacement that Package accepted as an authorized downgrade.
    Downgrade,
    /// Restoration of a disabled system-image package after its update was removed.
    SystemPackageRestore,
}

impl PackageInstallBroadcastKind {
    fn is_replacing(self) -> bool {
        matches!(
            self,
            Self::Update | Self::Downgrade | Self::SystemPackageRestore
        )
    }

    fn uses_all_running_users(self) -> bool {
        self == Self::SystemPackageRestore
    }
}

/// Proof that Package may expose post-install effects to another owner.
///
/// The real Package install/restore authority creates this only after the outer settings
/// transaction is durable, its live snapshot has been published, and Storage plus any applicable
/// Incremental generation report success. There is deliberately no default, relaxed, or noop
/// readiness value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageInstallPostCommitReadiness {
    _private: (),
}

impl PackageInstallPostCommitReadiness {
    /// Validates the four mandatory successful Package post-commit edges.
    pub fn new(
        durable_commit_succeeded: bool,
        live_snapshot_published: bool,
        storage_succeeded: bool,
        incremental_succeeded: bool,
    ) -> Result<Self, String> {
        if !durable_commit_succeeded {
            return Err(
                "Package install broadcast preceded durable outer settings commit".to_owned(),
            );
        }
        if !live_snapshot_published {
            return Err("Package install broadcast preceded live snapshot publication".to_owned());
        }
        if !storage_succeeded {
            return Err(
                "Package install broadcast preceded successful Storage post-install work"
                    .to_owned(),
            );
        }
        if !incremental_succeeded {
            return Err(
                "Package install broadcast preceded successful Incremental post-install work"
                    .to_owned(),
            );
        }
        Ok(Self { _private: () })
    }
}

/// Package-owned configuration recipients selected before post-install broadcast dispatch.
///
/// These names are already resolved Package configuration facts. The broadcast transport must not
/// resolve, replace, or deduplicate them from its own state.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PackageInstallBroadcastConfigurationRecipients {
    required_installer_package: Option<String>,
    permission_controller_package: Option<String>,
    privacy_safety_label_notifications_enabled: bool,
    required_verifier_packages: Vec<String>,
}

impl PackageInstallBroadcastConfigurationRecipients {
    /// Creates the immutable Package configuration recipient projection.
    pub fn new(
        required_installer_package: Option<String>,
        permission_controller_package: Option<String>,
        privacy_safety_label_notifications_enabled: bool,
        required_verifier_packages: Vec<String>,
    ) -> Result<Self, String> {
        validate_optional_package_name(
            required_installer_package.as_deref(),
            "required installer",
        )?;
        validate_optional_package_name(
            permission_controller_package.as_deref(),
            "PermissionController",
        )?;
        let mut seen = BTreeSet::new();
        for package_name in &required_verifier_packages {
            validate_package_name(package_name, "required verifier")?;
            if !seen.insert(package_name) {
                return Err(format!(
                    "Package install broadcast repeats required verifier {package_name:?}"
                ));
            }
        }
        if privacy_safety_label_notifications_enabled && permission_controller_package.is_none() {
            return Err(
                "Package install broadcast enabled Privacy Safety Label notifications without PermissionController"
                    .to_owned(),
            );
        }
        Ok(Self {
            required_installer_package,
            permission_controller_package,
            privacy_safety_label_notifications_enabled,
            required_verifier_packages,
        })
    }
}

/// A no-kill observer that Package already accepted before replacement dispatch.
///
/// This is a sequence marker only. It never asks the broadcast owner to register another
/// observer: Package's `mNoKillInstallObservers` equivalent was armed by the frozen registrar
/// before the first replacement broadcast.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageInstallNoKillObserverDispatch {
    session_id: i32,
}

impl PackageInstallNoKillObserverDispatch {
    /// Creates the marker for one successfully registered replacement leaf.
    pub fn new(session_id: i32) -> Result<Self, String> {
        if session_id <= 0 {
            return Err("Package no-kill dispatch has an invalid session ID".to_owned());
        }
        Ok(Self { session_id })
    }

    /// PackageInstaller leaf session held pending until Package's one-shot acknowledgement.
    pub fn session_id(self) -> i32 {
        self.session_id
    }
}

/// Identifying Package facts for one committed install leaf.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallBroadcastLeaf {
    /// PackageInstaller leaf session ID.
    pub session_id: i32,
    /// Installed package name selected by Package scan/reconcile.
    pub package_name: String,
    /// Live Package appId after publication.
    pub app_id: u32,
    /// AppId used in broadcasts; system-package restoration can retain the removed appId.
    pub broadcast_app_id: u32,
    /// Final Package install kind.
    pub kind: PackageInstallBroadcastKind,
}

/// Installer and DataLoader facts retained by Package for one post-install broadcast.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallBroadcastInstallerFacts {
    /// Current request installer package; used by FIRST_LAUNCH only.
    pub installer_package: Option<String>,
    /// Existing PackageRemovedInfo installer fallback for replacement broadcasts.
    pub previous_installer_package: Option<String>,
    /// Completed PackageInstaller DataLoader type.
    pub data_loader_type: i32,
}

/// Package-selected normal, instant, and static-library user arrays.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PackageInstallBroadcastUserTargets {
    /// Users seeing this package for the first time as ordinary applications.
    pub first_users: Vec<u32>,
    /// Users seeing this package for the first time as instant applications.
    pub first_instant_users: Vec<u32>,
    /// Existing ordinary users receiving an update notification.
    pub update_users: Vec<u32>,
    /// Existing instant-app users receiving an update notification.
    pub update_instant_users: Vec<u32>,
    /// Exact `InstallRequest.getNewUsers()` array used by static shared-library broadcasts.
    pub static_shared_library_users: Vec<u32>,
}

/// AppsFilter allow-lists captured by Package before post-install dispatch.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PackageInstallBroadcastVisibility {
    /// Allow-list for PACKAGE_ADDED to first ordinary users.
    pub first_user_broadcast_allow_list: Option<BTreeMap<u32, Vec<u32>>>,
    /// Allow-list for PACKAGE_ADDED to update ordinary users.
    pub update_user_broadcast_allow_list: Option<BTreeMap<u32, Vec<u32>>>,
    /// Pre-removal allow-list retained for PACKAGE_REPLACED.
    pub replacement_broadcast_allow_list: Option<BTreeMap<u32, Vec<u32>>>,
}

/// Non-recipient Package facts controlling the post-install sequence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallBroadcastBehavior {
    /// Whether this package is a static shared library.
    pub static_shared_library: bool,
    /// Whether backup restore launched this new install.
    pub launched_for_restore: bool,
    /// Whether Package performed an install-system operation.
    pub install_system: bool,
    /// Whether PackageInstaller authorized API-34 virtual-preload behavior.
    pub virtual_preload: bool,
    /// API-34 `allNewUsers` value used for the PackageList observer choice.
    pub all_new_users: bool,
    /// Pre-install removal's `mDataRemoved` fact.
    pub data_removed: bool,
    /// Final Package `killApp` decision.
    pub kill_app: bool,
    /// Marker for a no-kill observer Package already registered before replacement dispatch.
    pub no_kill_observer_dispatch: Option<PackageInstallNoKillObserverDispatch>,
}

/// All Package-owned inputs required to create one post-install broadcast event.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallPostCommitBroadcastInput {
    /// Proof that all durable/live/Storage/Incremental prerequisites succeeded.
    pub readiness: PackageInstallPostCommitReadiness,
    /// Committed Package leaf identity.
    pub leaf: PackageInstallBroadcastLeaf,
    /// Installer/DataLoader facts selected at the Package effect boundary.
    pub installer: PackageInstallBroadcastInstallerFacts,
    /// Package-selected target user arrays.
    pub users: PackageInstallBroadcastUserTargets,
    /// Package-captured AppsFilter visibility allow-lists.
    pub visibility: PackageInstallBroadcastVisibility,
    /// Post-install behavior facts.
    pub behavior: PackageInstallBroadcastBehavior,
    /// Package configuration recipients.
    pub configuration_recipients: PackageInstallBroadcastConfigurationRecipients,
}

/// Immutable facts for one completed Package install leaf.
///
/// `previous_installer_package` is the PackageRemovedInfo fallback used for update broadcasts;
/// `installer_package` remains the current request's installer and is the only value used for
/// `ACTION_PACKAGE_FIRST_LAUNCH`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallPostCommitBroadcastEvent {
    readiness: PackageInstallPostCommitReadiness,
    session_id: i32,
    package_name: String,
    app_id: u32,
    broadcast_app_id: u32,
    kind: PackageInstallBroadcastKind,
    installer_package: Option<String>,
    previous_installer_package: Option<String>,
    data_loader_type: i32,
    first_users: Vec<u32>,
    first_instant_users: Vec<u32>,
    update_users: Vec<u32>,
    update_instant_users: Vec<u32>,
    static_shared_library_users: Vec<u32>,
    first_user_broadcast_allow_list: Option<BTreeMap<u32, Vec<u32>>>,
    update_user_broadcast_allow_list: Option<BTreeMap<u32, Vec<u32>>>,
    replacement_broadcast_allow_list: Option<BTreeMap<u32, Vec<u32>>>,
    static_shared_library: bool,
    launched_for_restore: bool,
    install_system: bool,
    virtual_preload: bool,
    all_new_users: bool,
    data_removed: bool,
    kill_app: bool,
    no_kill_observer_dispatch: Option<PackageInstallNoKillObserverDispatch>,
    configuration_recipients: PackageInstallBroadcastConfigurationRecipients,
}

impl PackageInstallPostCommitBroadcastEvent {
    /// Creates one post-commit Package install/restore event.
    ///
    /// The caller supplies output from the actual Package transaction, not Installer request
    /// flags or an AMS reconstruction. A rejected constructor means no envelope exists and no
    /// broadcast may be sent.
    pub fn new(input: PackageInstallPostCommitBroadcastInput) -> Result<Self, String> {
        let PackageInstallPostCommitBroadcastInput {
            readiness,
            leaf,
            installer,
            users,
            visibility,
            behavior,
            configuration_recipients,
        } = input;
        if leaf.session_id <= 0 {
            return Err("Package install broadcast has an invalid session ID".to_owned());
        }
        validate_package_name(&leaf.package_name, "installed")?;
        validate_optional_package_name(installer.installer_package.as_deref(), "installer")?;
        validate_optional_package_name(
            installer.previous_installer_package.as_deref(),
            "previous installer",
        )?;
        validate_app_id(leaf.app_id, "installed")?;
        validate_app_id(leaf.broadcast_app_id, "broadcast")?;
        validate_data_loader_type(installer.data_loader_type)?;
        validate_user_sets(
            &users.first_users,
            &users.first_instant_users,
            &users.update_users,
            &users.update_instant_users,
            &users.static_shared_library_users,
        )?;
        validate_allow_list(
            visibility.first_user_broadcast_allow_list.as_ref(),
            &users.first_users,
            "first-user",
        )?;
        validate_allow_list(
            visibility.update_user_broadcast_allow_list.as_ref(),
            &users.update_users,
            "update-user",
        )?;
        if leaf.kind.uses_all_running_users() {
            validate_all_running_allow_list(
                visibility.replacement_broadcast_allow_list.as_ref(),
                "system-restore replacement",
            )?;
            if !users.first_users.is_empty()
                || !users.first_instant_users.is_empty()
                || !users.update_users.is_empty()
                || !users.update_instant_users.is_empty()
                || !users.static_shared_library_users.is_empty()
            {
                return Err(
                    "system-package restore must retain all-running-user broadcast targets"
                        .to_owned(),
                );
            }
            if behavior.static_shared_library {
                return Err(
                    "system-package restore cannot use the static shared-library install branch"
                        .to_owned(),
                );
            }
        } else {
            validate_allow_list(
                visibility.replacement_broadcast_allow_list.as_ref(),
                &users.update_users,
                "replacement",
            )?;
            if leaf.kind == PackageInstallBroadcastKind::NewInstall
                && (!users.update_users.is_empty() || !users.update_instant_users.is_empty())
            {
                return Err("new Package install has update-user broadcast targets".to_owned());
            }
        }
        if behavior.static_shared_library && users.static_shared_library_users.is_empty() {
            return Err(
                "static shared-library Package install omitted its exact new-user targets"
                    .to_owned(),
            );
        }
        if !behavior.static_shared_library && !users.static_shared_library_users.is_empty() {
            return Err(
                "non-static Package install supplied static-library target users".to_owned(),
            );
        }
        if let Some(dispatch) = behavior.no_kill_observer_dispatch {
            if !leaf.kind.is_replacing() || behavior.kill_app {
                return Err(
                    "Package no-kill observer was armed for a non-replacement or kill-required install"
                        .to_owned(),
                );
            }
            if dispatch.session_id() != leaf.session_id {
                return Err(
                    "Package no-kill observer dispatch does not match the committed leaf session"
                        .to_owned(),
                );
            }
        }
        Ok(Self {
            readiness,
            session_id: leaf.session_id,
            package_name: leaf.package_name,
            app_id: leaf.app_id,
            broadcast_app_id: leaf.broadcast_app_id,
            kind: leaf.kind,
            installer_package: installer.installer_package,
            previous_installer_package: installer.previous_installer_package,
            data_loader_type: installer.data_loader_type,
            first_users: users.first_users,
            first_instant_users: users.first_instant_users,
            update_users: users.update_users,
            update_instant_users: users.update_instant_users,
            static_shared_library_users: users.static_shared_library_users,
            first_user_broadcast_allow_list: visibility.first_user_broadcast_allow_list,
            update_user_broadcast_allow_list: visibility.update_user_broadcast_allow_list,
            replacement_broadcast_allow_list: visibility.replacement_broadcast_allow_list,
            static_shared_library: behavior.static_shared_library,
            launched_for_restore: behavior.launched_for_restore,
            install_system: behavior.install_system,
            virtual_preload: behavior.virtual_preload,
            all_new_users: behavior.all_new_users,
            data_removed: behavior.data_removed,
            kill_app: behavior.kill_app,
            no_kill_observer_dispatch: behavior.no_kill_observer_dispatch,
            configuration_recipients,
        })
    }

    /// Package leaf session selected by the committed transaction.
    pub fn session_id(&self) -> i32 {
        self.session_id
    }

    /// Installed package name.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Actual Package appId after the committed transaction.
    pub fn app_id(&self) -> u32 {
        self.app_id
    }

    /// Whether the pre-install removal path actually removed app data.
    ///
    /// API 34 carries this only in the preceding `PackageRemovedInfo` envelope, never as a
    /// synthetic extra on the added/replaced broadcasts. It remains here so the post-install
    /// boundary cannot lose or recreate the Package-owned fact.
    pub fn data_removed(&self) -> bool {
        self.data_removed
    }

    /// Final Package process-kill decision, not the requested Installer flag.
    ///
    /// This gates no-kill observer eligibility and belongs to the pre-install removal effect; it
    /// is not an added/replaced broadcast extra.
    pub fn kill_app(&self) -> bool {
        self.kill_app
    }

    /// Whether this event is a Package replacement.
    pub fn replacing(&self) -> bool {
        self.kind.is_replacing()
    }

    /// Builds the immutable post-install PackageSender/PackageObserver sequence.
    pub fn broadcast_envelope(&self) -> Result<PackageInstallBroadcastEnvelope, String> {
        let _ = self.readiness;
        PackageInstallBroadcastEnvelope::from_event(self)
    }

    fn effective_installer_package(&self) -> Option<&str> {
        self.installer_package
            .as_deref()
            .or(self.previous_installer_package.as_deref())
    }
}

/// Exact post-install PackageSender action.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageInstallBroadcastAction {
    /// `Intent.ACTION_PACKAGE_ADDED`.
    PackageAdded,
    /// `Intent.ACTION_PACKAGE_REPLACED`.
    PackageReplaced,
    /// `Intent.ACTION_MY_PACKAGE_REPLACED`.
    MyPackageReplaced,
    /// `Intent.ACTION_PACKAGE_FIRST_LAUNCH`.
    PackageFirstLaunch,
}

impl PackageInstallBroadcastAction {
    /// Android action string for the selected action.
    pub fn intent_action(self) -> &'static str {
        match self {
            Self::PackageAdded => "android.intent.action.PACKAGE_ADDED",
            Self::PackageReplaced => "android.intent.action.PACKAGE_REPLACED",
            Self::MyPackageReplaced => "android.intent.action.MY_PACKAGE_REPLACED",
            Self::PackageFirstLaunch => "android.intent.action.PACKAGE_FIRST_LAUNCH",
        }
    }
}

/// Exact normal and instant user arrays selected by PackageSender.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallExplicitBroadcastTargets {
    users: Vec<u32>,
    instant_users: Vec<u32>,
}

impl PackageInstallExplicitBroadcastTargets {
    /// Ordinary target users.
    pub fn users(&self) -> &[u32] {
        &self.users
    }

    /// Instant-app target users.
    pub fn instant_users(&self) -> &[u32] {
        &self.instant_users
    }
}

/// PackageSender target selection for one immutable install broadcast.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageInstallBroadcastTargets {
    /// The BroadcastQueue owner resolves live running users only at dispatch time.
    AllRunningUsers,
    /// Package already selected normal and instant users.
    Explicit(PackageInstallExplicitBroadcastTargets),
}

/// The Package-owned temporary allow-list request attached to MY_PACKAGE_REPLACED.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageInstallTemporaryAllowlistRequest {
    allowlist_type: i32,
    reason_code: i32,
    reason_tag: &'static str,
}

impl PackageInstallTemporaryAllowlistRequest {
    fn package_replaced() -> Self {
        Self {
            allowlist_type: TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED,
            reason_code: REASON_PACKAGE_REPLACED,
            reason_tag: "",
        }
    }

    /// API-34 foreground-service allow-list type.
    pub fn allowlist_type(&self) -> i32 {
        self.allowlist_type
    }

    /// API-34 `REASON_PACKAGE_REPLACED` reason code.
    pub fn reason_code(&self) -> i32 {
        self.reason_code
    }

    /// API-34 empty allow-list reason tag.
    pub fn reason_tag(&self) -> &'static str {
        self.reason_tag
    }
}

/// Package-owned broadcast options for an install broadcast.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageInstallBroadcastOptions {
    /// No `BroadcastOptions` are attached.
    None,
    /// The live AMS duration is applied to this fixed Package replacement request.
    TemporaryAllowlist(PackageInstallTemporaryAllowlistRequest),
}

/// Package-owned opaque base extras bytes for one install broadcast.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallOpaqueBroadcastPayload(Vec<u8>);

impl PackageInstallOpaqueBroadcastPayload {
    /// Raw versioned Package extras payload.
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// `ACTION_PACKAGE_ADDED` or `ACTION_PACKAGE_REPLACED` extras selected by Package.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallBroadcastExtras {
    uid: i32,
    replacing: Option<bool>,
    data_loader_type: i32,
}

impl PackageInstallBroadcastExtras {
    /// `Intent.EXTRA_UID` before PackageSender's concrete-user remap.
    pub fn uid(&self) -> i32 {
        self.uid
    }

    /// Optional `Intent.EXTRA_REPLACING`; false is omitted exactly as in API 34.
    pub fn replacing(&self) -> Option<bool> {
        self.replacing
    }

    /// `PackageInstaller.EXTRA_DATA_LOADER_TYPE`.
    pub fn data_loader_type(&self) -> i32 {
        self.data_loader_type
    }
}

/// `PackageRemovedInfo.sendSystemPackageUpdatedBroadcasts` extras for a restored system package.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallSystemRestoreBroadcastExtras {
    uid: i32,
}

impl PackageInstallSystemRestoreBroadcastExtras {
    /// `Intent.EXTRA_UID` before PackageSender's concrete-user remap.
    pub fn uid(&self) -> i32 {
        self.uid
    }

    /// API 34 always writes `Intent.EXTRA_REPLACING=true` for this branch.
    pub fn replacing(&self) -> bool {
        true
    }
}

/// Decoded extras schema at the only Android Intent mapping boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageInstallDecodedBroadcastExtras {
    /// No extras (`MY_PACKAGE_REPLACED` and `PACKAGE_FIRST_LAUNCH`).
    None,
    /// Normal install/update added or replaced extras.
    Install(PackageInstallBroadcastExtras),
    /// Restored-system-package extras.
    SystemPackageRestore(PackageInstallSystemRestoreBroadcastExtras),
}

/// Codec for immutable base install extras.
pub struct PackageInstallBroadcastPayloadCodec;

impl PackageInstallBroadcastPayloadCodec {
    const MAGIC: [u8; 4] = *b"NPIN";
    const VERSION: u8 = 1;
    const NO_EXTRAS: u8 = 0;
    const INSTALL_EXTRAS: u8 = 1;
    const SYSTEM_RESTORE_EXTRAS: u8 = 2;
    const REPLACING_PRESENT: u8 = 1;

    fn encode(
        extras: &PackageInstallDecodedBroadcastExtras,
    ) -> Result<PackageInstallOpaqueBroadcastPayload, String> {
        let mut bytes = Vec::with_capacity(24);
        bytes.extend_from_slice(&Self::MAGIC);
        bytes.push(Self::VERSION);
        match extras {
            PackageInstallDecodedBroadcastExtras::None => bytes.push(Self::NO_EXTRAS),
            PackageInstallDecodedBroadcastExtras::Install(extras) => {
                validate_data_loader_type(extras.data_loader_type)?;
                bytes.push(Self::INSTALL_EXTRAS);
                bytes.extend_from_slice(&extras.uid.to_le_bytes());
                let replacing = extras.replacing;
                if replacing == Some(false) {
                    return Err(
                        "Package install payload cannot encode EXTRA_REPLACING=false".to_owned(),
                    );
                }
                bytes.push(u8::from(replacing.is_some()) * Self::REPLACING_PRESENT);
                if let Some(replacing) = replacing {
                    bytes.push(u8::from(replacing));
                }
                bytes.extend_from_slice(&extras.data_loader_type.to_le_bytes());
            }
            PackageInstallDecodedBroadcastExtras::SystemPackageRestore(extras) => {
                bytes.push(Self::SYSTEM_RESTORE_EXTRAS);
                bytes.extend_from_slice(&extras.uid.to_le_bytes());
            }
        }
        Ok(PackageInstallOpaqueBroadcastPayload(bytes))
    }

    /// Decodes only while constructing the corresponding Android Intent.
    pub fn decode(
        payload: &PackageInstallOpaqueBroadcastPayload,
    ) -> Result<PackageInstallDecodedBroadcastExtras, String> {
        let mut reader = PayloadReader::new(payload.bytes());
        reader.expect_header(&Self::MAGIC, Self::VERSION, "Package install")?;
        let extras = match reader.read_u8()? {
            Self::NO_EXTRAS => PackageInstallDecodedBroadcastExtras::None,
            Self::INSTALL_EXTRAS => {
                let uid = reader.read_i32()?;
                let flags = reader.read_u8()?;
                if flags & !Self::REPLACING_PRESENT != 0 {
                    return Err("Package install payload has unknown extra flags".to_owned());
                }
                let replacing = if flags & Self::REPLACING_PRESENT != 0 {
                    if !reader.read_bool()? {
                        return Err(
                            "Package install payload encoded EXTRA_REPLACING=false".to_owned()
                        );
                    }
                    Some(true)
                } else {
                    None
                };
                let data_loader_type = reader.read_i32()?;
                validate_data_loader_type(data_loader_type)?;
                PackageInstallDecodedBroadcastExtras::Install(PackageInstallBroadcastExtras {
                    uid,
                    replacing,
                    data_loader_type,
                })
            }
            Self::SYSTEM_RESTORE_EXTRAS => {
                PackageInstallDecodedBroadcastExtras::SystemPackageRestore(
                    PackageInstallSystemRestoreBroadcastExtras {
                        uid: reader.read_i32()?,
                    },
                )
            }
            value => return Err(format!("unknown Package install payload kind {value}")),
        };
        reader.finish("Package install")?;
        Ok(extras)
    }
}

/// One immutable PackageSender broadcast in the post-install sequence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallBroadcast {
    action: PackageInstallBroadcastAction,
    package_data_name: Option<String>,
    target_package: Option<String>,
    payload: PackageInstallOpaqueBroadcastPayload,
    receiver_flags: u32,
    targets: PackageInstallBroadcastTargets,
    broadcast_allow_list: Option<BTreeMap<u32, Vec<u32>>>,
    options: PackageInstallBroadcastOptions,
    ordered: bool,
    sticky: bool,
}

impl PackageInstallBroadcast {
    /// Exact Package-selected action.
    pub fn action(&self) -> PackageInstallBroadcastAction {
        self.action
    }

    /// Name in the `package:` data URI, or `None` when API 34 sends no data URI.
    pub fn package_data_name(&self) -> Option<&str> {
        self.package_data_name.as_deref()
    }

    /// Explicit `Intent.setPackage` recipient, if any.
    pub fn target_package(&self) -> Option<&str> {
        self.target_package.as_deref()
    }

    /// Package-owned base extras bytes.
    pub fn payload(&self) -> &PackageInstallOpaqueBroadcastPayload {
        &self.payload
    }

    /// Final receiver flags, including registered-only-before-boot.
    pub fn receiver_flags(&self) -> u32 {
        self.receiver_flags
    }

    /// PackageSender target mode.
    pub fn targets(&self) -> &PackageInstallBroadcastTargets {
        &self.targets
    }

    /// Package-captured AppsFilter queue allow-list, if filtering is required.
    pub fn broadcast_allow_list(&self) -> Option<&BTreeMap<u32, Vec<u32>>> {
        self.broadcast_allow_list.as_ref()
    }

    /// Exact Package temporary allow-list semantics; live duration remains with AMS.
    pub fn options(&self) -> PackageInstallBroadcastOptions {
        self.options
    }

    /// Post-install PackageSender broadcasts have no finished receiver.
    pub fn ordered(&self) -> bool {
        self.ordered
    }

    /// Post-install PackageSender broadcasts are never sticky.
    pub fn sticky(&self) -> bool {
        self.sticky
    }

    /// Produces one concrete-user BroadcastQueue transport projection.
    ///
    /// For `AllRunningUsers`, the broadcast owner obtains the running user from its live owner and
    /// calls this method once. It cannot remap UID, add `EXTRA_USER_HANDLE`, or recreate an
    /// AppsFilter list itself.
    pub fn project_for_user(
        &self,
        user_id: u32,
        recipient: PackageInstallBroadcastRecipient,
    ) -> Result<PackageInstallUserBroadcastProjection, String> {
        match (&self.targets, recipient) {
            (
                PackageInstallBroadcastTargets::AllRunningUsers,
                PackageInstallBroadcastRecipient::Normal,
            ) => {}
            (
                PackageInstallBroadcastTargets::AllRunningUsers,
                PackageInstallBroadcastRecipient::Instant,
            ) => {
                return Err(
                    "PackageSender all-running-user install broadcast has no instant-app path"
                        .to_owned(),
                );
            }
            (
                PackageInstallBroadcastTargets::Explicit(targets),
                PackageInstallBroadcastRecipient::Normal,
            ) if targets.users.contains(&user_id) => {}
            (
                PackageInstallBroadcastTargets::Explicit(targets),
                PackageInstallBroadcastRecipient::Instant,
            ) if targets.instant_users.contains(&user_id) => {}
            (PackageInstallBroadcastTargets::Explicit(_), _) => {
                return Err(format!(
                    "Package install broadcast does not target user {user_id} as {recipient:?}"
                ));
            }
        }
        let queue_allow_list = match (&self.broadcast_allow_list, recipient) {
            (Some(allow_list), PackageInstallBroadcastRecipient::Normal) => {
                allow_list.get(&user_id).cloned()
            }
            _ => None,
        };
        let (payload, extra_uid, extra_replacing) =
            PackageInstallUserBroadcastPayloadCodec::encode(&self.payload, user_id)?;
        Ok(PackageInstallUserBroadcastProjection {
            extra_uid,
            extra_replacing,
            action: self.action,
            package_data_name: self.package_data_name.clone(),
            target_package: self.target_package.clone(),
            payload,
            receiver_flags: self.receiver_flags,
            user_id,
            queue_allow_list,
            required_permission: (recipient == PackageInstallBroadcastRecipient::Instant)
                .then_some(ACCESS_INSTANT_APPS_PERMISSION),
            options: self.options,
            ordered: self.ordered,
            sticky: self.sticky,
        })
    }
}

/// PackageSender's concrete recipient branch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageInstallBroadcastRecipient {
    /// Ordinary delivery, optionally restricted by AppsFilter's queue allow-list.
    Normal,
    /// Instant-app delivery guarded by `ACCESS_INSTANT_APPS`.
    Instant,
}

/// Opaque Package-owned extras transport for exactly one concrete user.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallOpaqueUserBroadcastPayload(Vec<u8>);

impl PackageInstallOpaqueUserBroadcastPayload {
    /// Raw versioned concrete-user payload bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// Fully selected BroadcastQueue delivery for one user.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallUserBroadcastProjection {
    extra_uid: Option<i32>,
    extra_replacing: Option<bool>,
    action: PackageInstallBroadcastAction,
    package_data_name: Option<String>,
    target_package: Option<String>,
    payload: PackageInstallOpaqueUserBroadcastPayload,
    receiver_flags: u32,
    user_id: u32,
    queue_allow_list: Option<Vec<u32>>,
    required_permission: Option<&'static str>,
    options: PackageInstallBroadcastOptions,
    ordered: bool,
    sticky: bool,
}

impl PackageInstallUserBroadcastProjection {
    /// Original EXTRA_UID after this Package owner's concrete-user remap.
    pub fn extra_uid(&self) -> Option<i32> {
        self.extra_uid
    }
    /// Original EXTRA_REPLACING presence/value, not inferred by a receiver from the action.
    pub fn extra_replacing(&self) -> Option<bool> {
        self.extra_replacing
    }
    /// Exact action for this one-user transport.
    pub fn action(&self) -> PackageInstallBroadcastAction {
        self.action
    }

    /// Exact `package:` data URI name, if present.
    pub fn package_data_name(&self) -> Option<&str> {
        self.package_data_name.as_deref()
    }

    /// Explicit target package, if present.
    pub fn target_package(&self) -> Option<&str> {
        self.target_package.as_deref()
    }

    /// Package-generated payload including concrete-user UID and user-handle extras.
    pub fn payload(&self) -> &PackageInstallOpaqueUserBroadcastPayload {
        &self.payload
    }

    /// Final receiver flags.
    pub fn receiver_flags(&self) -> u32 {
        self.receiver_flags
    }

    /// Concrete Android user.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// Per-user AppsFilter queue allow-list, if Package supplied one.
    pub fn queue_allow_list(&self) -> Option<&[u32]> {
        self.queue_allow_list.as_deref()
    }

    /// Instant delivery's required permission, if any.
    pub fn required_permission(&self) -> Option<&'static str> {
        self.required_permission
    }

    /// Package-selected temporary allow-list semantics.
    pub fn options(&self) -> PackageInstallBroadcastOptions {
        self.options
    }

    /// Whether BroadcastQueue must mark this delivery ordered.
    pub fn ordered(&self) -> bool {
        self.ordered
    }

    /// Whether BroadcastQueue must mark this delivery sticky.
    pub fn sticky(&self) -> bool {
        self.sticky
    }
}

/// Decoded concrete-user extras at the Android Intent construction boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallDecodedUserBroadcastPayload {
    extras: PackageInstallDecodedBroadcastExtras,
    user_id: i32,
}

impl PackageInstallDecodedUserBroadcastPayload {
    /// Base Package extras with `EXTRA_UID` already remapped for this user.
    pub fn extras(&self) -> &PackageInstallDecodedBroadcastExtras {
        &self.extras
    }

    /// Exact `Intent.EXTRA_USER_HANDLE` value.
    pub fn user_id(&self) -> i32 {
        self.user_id
    }
}

/// Codec for Package's one-user post-install transport payload.
pub struct PackageInstallUserBroadcastPayloadCodec;

impl PackageInstallUserBroadcastPayloadCodec {
    const MAGIC: [u8; 4] = *b"NPIU";
    const VERSION: u8 = 1;

    fn encode(
        base: &PackageInstallOpaqueBroadcastPayload,
        user_id: u32,
    ) -> Result<
        (
            PackageInstallOpaqueUserBroadcastPayload,
            Option<i32>,
            Option<bool>,
        ),
        String,
    > {
        let user_id_i32 = i32::try_from(user_id)
            .map_err(|_| format!("Android user {user_id} exceeds signed Intent transport"))?;
        let mut extras = PackageInstallBroadcastPayloadCodec::decode(base)?;
        remap_extra_uid(&mut extras, user_id_i32)?;
        let (uid, replacing) = match &extras {
            PackageInstallDecodedBroadcastExtras::None => (None, None),
            PackageInstallDecodedBroadcastExtras::Install(value) => {
                (Some(value.uid()), value.replacing())
            }
            PackageInstallDecodedBroadcastExtras::SystemPackageRestore(value) => {
                (Some(value.uid()), Some(value.replacing()))
            }
        };
        let remapped = PackageInstallBroadcastPayloadCodec::encode(&extras)?;
        let base_length = u32::try_from(remapped.bytes().len())
            .map_err(|_| "Package install one-user payload is too large".to_owned())?;
        let mut bytes = Vec::with_capacity(remapped.bytes().len().saturating_add(16));
        bytes.extend_from_slice(&Self::MAGIC);
        bytes.push(Self::VERSION);
        bytes.extend_from_slice(&user_id_i32.to_le_bytes());
        bytes.extend_from_slice(&base_length.to_le_bytes());
        bytes.extend_from_slice(remapped.bytes());
        Ok((
            PackageInstallOpaqueUserBroadcastPayload(bytes),
            uid,
            replacing,
        ))
    }

    /// Decodes only at the native Intent mapping boundary.
    pub fn decode(
        payload: &PackageInstallOpaqueUserBroadcastPayload,
    ) -> Result<PackageInstallDecodedUserBroadcastPayload, String> {
        let mut reader = PayloadReader::new(payload.bytes());
        reader.expect_header(&Self::MAGIC, Self::VERSION, "Package install one-user")?;
        let user_id = reader.read_i32()?;
        if user_id < 0 {
            return Err("Package install one-user payload has a negative user".to_owned());
        }
        let base_length = usize::try_from(reader.read_u32()?).map_err(|_| {
            "Package install one-user payload has an invalid base length".to_owned()
        })?;
        let extras = PackageInstallBroadcastPayloadCodec::decode(
            &PackageInstallOpaqueBroadcastPayload(reader.take(base_length)?.to_vec()),
        )?;
        reader.finish("Package install one-user")?;
        Ok(PackageInstallDecodedUserBroadcastPayload { extras, user_id })
    }

    /// Decodes the exact opaque bytes after ActivityThread has delivered the Package-owned
    /// payload to a registered framework receiver. Keeping construction of the private carrier
    /// here prevents Integration or a consumer from reproducing Package's wire schema.
    pub fn decode_bytes(
        payload: &[u8],
    ) -> Result<PackageInstallDecodedUserBroadcastPayload, String> {
        Self::decode(&PackageInstallOpaqueUserBroadcastPayload(payload.to_vec()))
    }
}

/// A PackageList observer invocation selected by `handlePackagePostInstall`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageInstallPackageObserverNotification {
    /// `PackageManagerService.notifyPackageAdded(package, appId)`.
    Added {
        /// Package name supplied to `onPackageAdded` observers.
        package_name: String,
        /// AppId supplied to `onPackageAdded` observers.
        app_id: i32,
    },
    /// `PackageManagerService.notifyPackageChanged(package, appId)`.
    Changed {
        /// Package name supplied to `onPackageChanged` observers.
        package_name: String,
        /// AppId supplied to `onPackageChanged` observers.
        app_id: i32,
    },
}

impl PackageInstallPackageObserverNotification {
    /// Package name supplied to PackageList observers.
    pub fn package_name(&self) -> &str {
        match self {
            Self::Added { package_name, .. } | Self::Changed { package_name, .. } => package_name,
        }
    }

    /// AppId/UID supplied to PackageList observers.
    pub fn app_id(&self) -> i32 {
        match self {
            Self::Added { app_id, .. } | Self::Changed { app_id, .. } => *app_id,
        }
    }
}

/// One strict post-install Package effect step.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageInstallBroadcastStep {
    /// Package's no-kill observer has already been armed before replacement broadcasts.
    NoKillObserverArmed(PackageInstallNoKillObserverDispatch),
    /// Dispatch this exact immutable PackageSender broadcast.
    Broadcast(PackageInstallBroadcast),
    /// Deliver missed boot broadcasts for newly installed system/virtual-preload users.
    BootCompleted(PackageInstallBootCompletedDelivery),
    /// Invoke PackageList observers only after the preceding post-install broadcasts.
    NotifyPackageList(PackageInstallPackageObserverNotification),
}

/// Package-selected API-34 boot-completed delivery after first-user PACKAGE_ADDED.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallBootCompletedDelivery {
    package_name: String,
    user_ids: Vec<u32>,
    include_stopped: bool,
}

impl PackageInstallBootCompletedDelivery {
    /// Explicit target package.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// First ordinary users eligible for missed boot broadcasts.
    pub fn user_ids(&self) -> &[u32] {
        &self.user_ids
    }

    /// Whether virtual-preload delivery includes stopped packages.
    pub fn include_stopped(&self) -> bool {
        self.include_stopped
    }
}

/// Immutable API-34 post-install broadcast and PackageList observer sequence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallBroadcastEnvelope {
    steps: Vec<PackageInstallBroadcastStep>,
}

/// Integration's narrow Package-owned observer endpoint.
///
/// The effects adapter invokes these callbacks while consuming `NotifyPackageList` steps. It must
/// not keep its own observer registry or call observers while Package holds a registry lock.
pub trait PackageInstallPackageCallbacks: Send + Sync + 'static {
    /// Invokes PackageList `onPackageAdded` observers.
    fn notify_package_added(&self, package_name: &str, app_id: i32) -> Result<(), String>;

    /// Invokes PackageList `onPackageChanged` observers.
    fn notify_package_changed(&self, package_name: &str, app_id: i32) -> Result<(), String>;
}

/// Integration's immutable post-install broadcast delivery contract.
///
/// The implementation is a narrow adapter over the existing D03 BroadcastQueue/app-thread
/// transport. It must consume every envelope step in order, attach the supplied Package callback
/// endpoint once, and only decode opaque payloads while creating the matching native Intent.
pub trait PackageInstallBroadcastEffects: Send + Sync + 'static {
    /// Retains Package's one observer endpoint before post-install delivery can be ready.
    fn attach_package_install_callbacks(
        &self,
        callbacks: std::sync::Arc<dyn PackageInstallPackageCallbacks>,
    ) -> Result<(), String>;

    /// Delivers one already-committed Package post-install envelope in order.
    fn send_package_install_broadcasts(
        &self,
        envelope: &PackageInstallBroadcastEnvelope,
    ) -> Result<(), String>;
}

struct PackageInstallBroadcastInput {
    action: PackageInstallBroadcastAction,
    package_data_name: Option<String>,
    target_package: Option<String>,
    payload: PackageInstallOpaqueBroadcastPayload,
    receiver_flags: u32,
    targets: PackageInstallBroadcastTargets,
    broadcast_allow_list: Option<BTreeMap<u32, Vec<u32>>>,
    options: PackageInstallBroadcastOptions,
}

impl PackageInstallBroadcastEnvelope {
    fn from_event(event: &PackageInstallPostCommitBroadcastEvent) -> Result<Self, String> {
        let mut steps = Vec::new();
        let app_id = app_id_to_i32(event.broadcast_app_id, "broadcast")?;
        let normal_first_targets = explicit_targets(&event.first_users, &event.first_instant_users);
        let normal_update_targets =
            explicit_targets(&event.update_users, &event.update_instant_users);
        let all_running_targets = PackageInstallBroadcastTargets::AllRunningUsers;
        let ordinary_payload = |replacing: bool| {
            PackageInstallBroadcastPayloadCodec::encode(
                &PackageInstallDecodedBroadcastExtras::Install(PackageInstallBroadcastExtras {
                    uid: app_id,
                    replacing: replacing.then_some(true),
                    data_loader_type: event.data_loader_type,
                }),
            )
        };
        let restored_payload = || {
            PackageInstallBroadcastPayloadCodec::encode(
                &PackageInstallDecodedBroadcastExtras::SystemPackageRestore(
                    PackageInstallSystemRestoreBroadcastExtras { uid: app_id },
                ),
            )
        };
        let no_extras = || {
            PackageInstallBroadcastPayloadCodec::encode(&PackageInstallDecodedBroadcastExtras::None)
        };

        if let Some(dispatch) = event.no_kill_observer_dispatch {
            // `finish_transaction` registered this observer before handing the transaction to
            // `dispatch_post_install`. Keeping the marker before any broadcast prevents a future
            // adapter from moving registration after PACKAGE_REPLACED/app-thread dispatch.
            steps.push(PackageInstallBroadcastStep::NoKillObserverArmed(dispatch));
        }

        if event.kind == PackageInstallBroadcastKind::SystemPackageRestore {
            let payload = restored_payload()?;
            steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                PackageInstallBroadcastInput {
                    action: PackageInstallBroadcastAction::PackageAdded,
                    package_data_name: Some(event.package_name.clone()),
                    target_package: None,
                    payload: payload.clone(),
                    receiver_flags: 0,
                    targets: all_running_targets.clone(),
                    broadcast_allow_list: event.replacement_broadcast_allow_list.clone(),
                    options: PackageInstallBroadcastOptions::None,
                },
            )));
            if let Some(installer_package) = event.effective_installer_package() {
                for action in [
                    PackageInstallBroadcastAction::PackageAdded,
                    PackageInstallBroadcastAction::PackageReplaced,
                ] {
                    steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                        PackageInstallBroadcastInput {
                            action,
                            package_data_name: Some(event.package_name.clone()),
                            target_package: Some(installer_package.to_owned()),
                            payload: payload.clone(),
                            receiver_flags: 0,
                            targets: all_running_targets.clone(),
                            broadcast_allow_list: None,
                            options: PackageInstallBroadcastOptions::None,
                        },
                    )));
                }
            }
            steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                PackageInstallBroadcastInput {
                    action: PackageInstallBroadcastAction::PackageReplaced,
                    package_data_name: Some(event.package_name.clone()),
                    target_package: None,
                    payload,
                    receiver_flags: 0,
                    targets: all_running_targets.clone(),
                    broadcast_allow_list: event.replacement_broadcast_allow_list.clone(),
                    options: PackageInstallBroadcastOptions::None,
                },
            )));
            steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                PackageInstallBroadcastInput {
                    action: PackageInstallBroadcastAction::MyPackageReplaced,
                    package_data_name: None,
                    target_package: Some(event.package_name.clone()),
                    payload: no_extras()?,
                    receiver_flags: 0,
                    targets: all_running_targets,
                    broadcast_allow_list: None,
                    options: PackageInstallBroadcastOptions::TemporaryAllowlist(
                        PackageInstallTemporaryAllowlistRequest::package_replaced(),
                    ),
                },
            )));
            steps.push(PackageInstallBroadcastStep::NotifyPackageList(
                PackageInstallPackageObserverNotification::Changed {
                    package_name: event.package_name.clone(),
                    app_id: app_id_to_i32(event.app_id, "installed")?,
                },
            ));
            return Ok(Self { steps });
        }

        if event.static_shared_library {
            if let Some(installer_package) = event.effective_installer_package() {
                steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                    PackageInstallBroadcastInput {
                        action: PackageInstallBroadcastAction::PackageAdded,
                        package_data_name: Some(event.package_name.clone()),
                        target_package: Some(installer_package.to_owned()),
                        payload: ordinary_payload(event.kind.is_replacing())?,
                        receiver_flags: 0,
                        targets: explicit_targets(&event.static_shared_library_users, &[]),
                        broadcast_allow_list: None,
                        options: PackageInstallBroadcastOptions::None,
                    },
                )));
            }
            steps.push(PackageInstallBroadcastStep::NotifyPackageList(
                event.package_list_notification()?,
            ));
            return Ok(Self { steps });
        }

        if !event.first_users.is_empty() || !event.first_instant_users.is_empty() {
            let first_payload = ordinary_payload(false)?;
            steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                PackageInstallBroadcastInput {
                    action: PackageInstallBroadcastAction::PackageAdded,
                    package_data_name: Some(event.package_name.clone()),
                    target_package: None,
                    payload: first_payload.clone(),
                    receiver_flags: 0,
                    targets: normal_first_targets.clone(),
                    broadcast_allow_list: event.first_user_broadcast_allow_list.clone(),
                    options: PackageInstallBroadcastOptions::None,
                },
            )));
            if event
                .configuration_recipients
                .privacy_safety_label_notifications_enabled
            {
                let permission_controller = event
                    .configuration_recipients
                    .permission_controller_package
                    .as_ref()
                    .expect("validated Privacy Safety Label recipient");
                steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                    PackageInstallBroadcastInput {
                        action: PackageInstallBroadcastAction::PackageAdded,
                        package_data_name: Some(event.package_name.clone()),
                        target_package: Some(permission_controller.clone()),
                        payload: first_payload,
                        receiver_flags: 0,
                        targets: normal_first_targets.clone(),
                        broadcast_allow_list: event.first_user_broadcast_allow_list.clone(),
                        options: PackageInstallBroadcastOptions::None,
                    },
                )));
            }
        }

        if (event.install_system || event.virtual_preload) && !event.first_users.is_empty() {
            // `sendPackageAddedForNewUsers` posts this after its PACKAGE_ADDED and
            // PermissionController notifications. Only ordinary first users are eligible;
            // virtual preloads additionally include stopped receivers.
            steps.push(PackageInstallBroadcastStep::BootCompleted(
                PackageInstallBootCompletedDelivery {
                    package_name: event.package_name.clone(),
                    user_ids: event.first_users.clone(),
                    include_stopped: event.virtual_preload,
                },
            ));
        }

        if !event.update_users.is_empty() || !event.update_instant_users.is_empty() {
            let update_payload = ordinary_payload(event.kind.is_replacing())?;
            steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                PackageInstallBroadcastInput {
                    action: PackageInstallBroadcastAction::PackageAdded,
                    package_data_name: Some(event.package_name.clone()),
                    target_package: None,
                    payload: update_payload.clone(),
                    receiver_flags: 0,
                    targets: normal_update_targets.clone(),
                    broadcast_allow_list: event.update_user_broadcast_allow_list.clone(),
                    options: PackageInstallBroadcastOptions::None,
                },
            )));
            if let Some(installer_package) = event.effective_installer_package() {
                steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                    PackageInstallBroadcastInput {
                        action: PackageInstallBroadcastAction::PackageAdded,
                        package_data_name: Some(event.package_name.clone()),
                        target_package: Some(installer_package.to_owned()),
                        payload: update_payload.clone(),
                        receiver_flags: 0,
                        targets: normal_update_targets.clone(),
                        broadcast_allow_list: None,
                        options: PackageInstallBroadcastOptions::None,
                    },
                )));
            }
            if event
                .configuration_recipients
                .privacy_safety_label_notifications_enabled
            {
                let permission_controller = event
                    .configuration_recipients
                    .permission_controller_package
                    .as_ref()
                    .expect("validated Privacy Safety Label recipient");
                steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                    PackageInstallBroadcastInput {
                        action: PackageInstallBroadcastAction::PackageAdded,
                        package_data_name: Some(event.package_name.clone()),
                        target_package: Some(permission_controller.clone()),
                        payload: update_payload.clone(),
                        receiver_flags: 0,
                        targets: normal_update_targets.clone(),
                        broadcast_allow_list: None,
                        options: PackageInstallBroadcastOptions::None,
                    },
                )));
            }
            for verifier_package in &event.configuration_recipients.required_verifier_packages {
                if Some(verifier_package.as_str()) == event.effective_installer_package() {
                    continue;
                }
                steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                    PackageInstallBroadcastInput {
                        action: PackageInstallBroadcastAction::PackageAdded,
                        package_data_name: Some(event.package_name.clone()),
                        target_package: Some(verifier_package.clone()),
                        payload: update_payload.clone(),
                        receiver_flags: 0,
                        targets: normal_update_targets.clone(),
                        broadcast_allow_list: None,
                        options: PackageInstallBroadcastOptions::None,
                    },
                )));
            }
        }

        if let Some(required_installer) = event
            .configuration_recipients
            .required_installer_package
            .as_ref()
        {
            // API 34 passes first ordinary users and update instant users here (not the
            // first-instant array); retain that exact historical split.
            let required_installer_targets =
                explicit_targets(&event.first_users, &event.update_instant_users);
            if has_any_targets(&required_installer_targets) {
                steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                    PackageInstallBroadcastInput {
                        action: PackageInstallBroadcastAction::PackageAdded,
                        package_data_name: Some(event.package_name.clone()),
                        target_package: Some(required_installer.clone()),
                        payload: ordinary_payload(event.kind.is_replacing())?,
                        receiver_flags: FLAG_RECEIVER_INCLUDE_BACKGROUND,
                        targets: required_installer_targets,
                        broadcast_allow_list: None,
                        options: PackageInstallBroadcastOptions::None,
                    },
                )));
            }
        }

        if event.kind.is_replacing() {
            let replaced_payload = ordinary_payload(true)?;
            if !event.update_users.is_empty() || !event.update_instant_users.is_empty() {
                steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                    PackageInstallBroadcastInput {
                        action: PackageInstallBroadcastAction::PackageReplaced,
                        package_data_name: Some(event.package_name.clone()),
                        target_package: None,
                        payload: replaced_payload.clone(),
                        receiver_flags: 0,
                        targets: normal_update_targets.clone(),
                        broadcast_allow_list: event.replacement_broadcast_allow_list.clone(),
                        options: PackageInstallBroadcastOptions::None,
                    },
                )));
                if let Some(installer_package) = event.effective_installer_package() {
                    steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                        PackageInstallBroadcastInput {
                            action: PackageInstallBroadcastAction::PackageReplaced,
                            package_data_name: Some(event.package_name.clone()),
                            target_package: Some(installer_package.to_owned()),
                            payload: replaced_payload.clone(),
                            receiver_flags: 0,
                            targets: normal_update_targets.clone(),
                            broadcast_allow_list: None,
                            options: PackageInstallBroadcastOptions::None,
                        },
                    )));
                }
                for verifier_package in &event.configuration_recipients.required_verifier_packages {
                    if Some(verifier_package.as_str()) == event.effective_installer_package() {
                        continue;
                    }
                    steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                        PackageInstallBroadcastInput {
                            action: PackageInstallBroadcastAction::PackageReplaced,
                            package_data_name: Some(event.package_name.clone()),
                            target_package: Some(verifier_package.clone()),
                            payload: replaced_payload.clone(),
                            receiver_flags: 0,
                            targets: normal_update_targets.clone(),
                            broadcast_allow_list: None,
                            options: PackageInstallBroadcastOptions::None,
                        },
                    )));
                }
                steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                    PackageInstallBroadcastInput {
                        action: PackageInstallBroadcastAction::MyPackageReplaced,
                        package_data_name: None,
                        target_package: Some(event.package_name.clone()),
                        payload: no_extras()?,
                        receiver_flags: 0,
                        targets: normal_update_targets,
                        broadcast_allow_list: None,
                        options: PackageInstallBroadcastOptions::TemporaryAllowlist(
                            PackageInstallTemporaryAllowlistRequest::package_replaced(),
                        ),
                    },
                )));
            }
        } else if event.launched_for_restore && !event.install_system {
            let first_launch_targets = normal_first_targets;
            if has_any_targets(&first_launch_targets) {
                steps.push(PackageInstallBroadcastStep::Broadcast(Self::broadcast(
                    PackageInstallBroadcastInput {
                        action: PackageInstallBroadcastAction::PackageFirstLaunch,
                        package_data_name: Some(event.package_name.clone()),
                        target_package: event.installer_package.clone(),
                        payload: no_extras()?,
                        receiver_flags: 0,
                        targets: first_launch_targets,
                        broadcast_allow_list: None,
                        options: PackageInstallBroadcastOptions::None,
                    },
                )));
            }
        }

        steps.push(PackageInstallBroadcastStep::NotifyPackageList(
            event.package_list_notification()?,
        ));
        Ok(Self { steps })
    }

    fn broadcast(input: PackageInstallBroadcastInput) -> PackageInstallBroadcast {
        PackageInstallBroadcast {
            action: input.action,
            package_data_name: input.package_data_name,
            target_package: input.target_package,
            payload: input.payload,
            receiver_flags: FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT | input.receiver_flags,
            targets: input.targets,
            broadcast_allow_list: input.broadcast_allow_list,
            options: input.options,
            ordered: false,
            sticky: false,
        }
    }

    /// Ordered PackageSender and PackageList observer steps.
    pub fn steps(&self) -> &[PackageInstallBroadcastStep] {
        &self.steps
    }
}

impl PackageInstallPostCommitBroadcastEvent {
    fn package_list_notification(
        &self,
    ) -> Result<PackageInstallPackageObserverNotification, String> {
        let app_id = app_id_to_i32(self.app_id, "installed")?;
        if self.all_new_users && !self.kind.is_replacing() {
            Ok(PackageInstallPackageObserverNotification::Added {
                package_name: self.package_name.clone(),
                app_id,
            })
        } else {
            Ok(PackageInstallPackageObserverNotification::Changed {
                package_name: self.package_name.clone(),
                app_id,
            })
        }
    }
}

fn explicit_targets(users: &[u32], instant_users: &[u32]) -> PackageInstallBroadcastTargets {
    PackageInstallBroadcastTargets::Explicit(PackageInstallExplicitBroadcastTargets {
        users: users.to_vec(),
        instant_users: instant_users.to_vec(),
    })
}

fn has_any_targets(targets: &PackageInstallBroadcastTargets) -> bool {
    match targets {
        PackageInstallBroadcastTargets::AllRunningUsers => true,
        PackageInstallBroadcastTargets::Explicit(targets) => {
            !targets.users.is_empty() || !targets.instant_users.is_empty()
        }
    }
}

fn remap_extra_uid(
    extras: &mut PackageInstallDecodedBroadcastExtras,
    user_id: i32,
) -> Result<(), String> {
    let uid = match extras {
        PackageInstallDecodedBroadcastExtras::None => return Ok(()),
        PackageInstallDecodedBroadcastExtras::Install(extras) => &mut extras.uid,
        PackageInstallDecodedBroadcastExtras::SystemPackageRestore(extras) => &mut extras.uid,
    };
    if *uid < 0 {
        return Ok(());
    }
    let current_user = i64::from(*uid) / PER_USER_RANGE;
    if current_user == i64::from(user_id) {
        return Ok(());
    }
    let app_id = i64::from(*uid).rem_euclid(PER_USER_RANGE);
    let remapped = i64::from(user_id)
        .checked_mul(PER_USER_RANGE)
        .and_then(|prefix| prefix.checked_add(app_id))
        .ok_or_else(|| "Package install per-user UID remap overflow".to_owned())?;
    *uid = i32::try_from(remapped)
        .map_err(|_| "Package install per-user UID exceeds signed Intent transport".to_owned())?;
    Ok(())
}

fn validate_package_name(package_name: &str, kind: &str) -> Result<(), String> {
    if package_name.is_empty() {
        return Err(format!(
            "Package install broadcast has an empty {kind} package name"
        ));
    }
    Ok(())
}

fn validate_optional_package_name(package_name: Option<&str>, kind: &str) -> Result<(), String> {
    if let Some(package_name) = package_name {
        validate_package_name(package_name, kind)?;
    }
    Ok(())
}

fn validate_app_id(app_id: u32, kind: &str) -> Result<(), String> {
    if i32::try_from(app_id).is_err() {
        return Err(format!(
            "Package install {kind} appId {app_id} exceeds signed Android UID transport"
        ));
    }
    Ok(())
}

fn app_id_to_i32(app_id: u32, kind: &str) -> Result<i32, String> {
    i32::try_from(app_id).map_err(|_| {
        format!("Package install {kind} appId {app_id} exceeds signed Android UID transport")
    })
}

fn validate_data_loader_type(data_loader_type: i32) -> Result<(), String> {
    if !matches!(
        data_loader_type,
        DATA_LOADER_NONE | DATA_LOADER_STREAMING | DATA_LOADER_INCREMENTAL
    ) {
        return Err(format!(
            "Package install broadcast has unknown DataLoader type {data_loader_type}"
        ));
    }
    Ok(())
}

fn validate_user_sets(
    first_users: &[u32],
    first_instant_users: &[u32],
    update_users: &[u32],
    update_instant_users: &[u32],
    static_shared_library_users: &[u32],
) -> Result<(), String> {
    let mut all = BTreeSet::new();
    for (label, users) in [
        ("first", first_users),
        ("first instant", first_instant_users),
        ("update", update_users),
        ("update instant", update_instant_users),
    ] {
        let mut local = BTreeSet::new();
        for user_id in users {
            if i32::try_from(*user_id).is_err() {
                return Err(format!(
                    "Package install {label} user exceeds Android range"
                ));
            }
            if !local.insert(*user_id) {
                return Err(format!("Package install repeats {label} user {user_id}"));
            }
            if !all.insert(*user_id) {
                return Err(format!(
                    "Package install assigns user {user_id} to multiple post-install branches"
                ));
            }
        }
    }
    let mut static_users = BTreeSet::new();
    for user_id in static_shared_library_users {
        if i32::try_from(*user_id).is_err() {
            return Err("Package install static-library user exceeds Android range".to_owned());
        }
        if !static_users.insert(*user_id) {
            return Err(format!(
                "Package install repeats static-library user {user_id}"
            ));
        }
    }
    Ok(())
}

fn validate_allow_list(
    allow_list: Option<&BTreeMap<u32, Vec<u32>>>,
    users: &[u32],
    kind: &str,
) -> Result<(), String> {
    let Some(allow_list) = allow_list else {
        return Ok(());
    };
    let users = users.iter().copied().collect::<BTreeSet<_>>();
    for (user_id, app_ids) in allow_list {
        if !users.contains(user_id) {
            return Err(format!(
                "Package install {kind} visibility allow-list has non-target user {user_id}"
            ));
        }
        let mut seen = BTreeSet::new();
        for app_id in app_ids {
            validate_app_id(*app_id, "visibility")?;
            if !seen.insert(*app_id) {
                return Err(format!(
                    "Package install {kind} visibility allow-list repeats appId {app_id}"
                ));
            }
        }
    }
    Ok(())
}

fn validate_all_running_allow_list(
    allow_list: Option<&BTreeMap<u32, Vec<u32>>>,
    kind: &str,
) -> Result<(), String> {
    let Some(allow_list) = allow_list else {
        return Ok(());
    };
    for (user_id, app_ids) in allow_list {
        if i32::try_from(*user_id).is_err() {
            return Err(format!(
                "Package install {kind} visibility allow-list user exceeds Android range"
            ));
        }
        let mut seen = BTreeSet::new();
        for app_id in app_ids {
            validate_app_id(*app_id, "visibility")?;
            if !seen.insert(*app_id) {
                return Err(format!(
                    "Package install {kind} visibility allow-list repeats appId {app_id}"
                ));
            }
        }
    }
    Ok(())
}

/// Bounded reader shared by Package's install payload codecs.
struct PayloadReader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> PayloadReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn expect_header(&mut self, magic: &[u8], version: u8, kind: &str) -> Result<(), String> {
        if self.take(magic.len())? != magic {
            return Err(format!("invalid {kind} payload magic"));
        }
        if self.read_u8()? != version {
            return Err(format!("unexpected {kind} payload version"));
        }
        Ok(())
    }

    fn read_i32(&mut self) -> Result<i32, String> {
        let bytes: [u8; 4] = self
            .take(4)?
            .try_into()
            .map_err(|_| "invalid Package install i32 payload".to_owned())?;
        Ok(i32::from_le_bytes(bytes))
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        let bytes: [u8; 4] = self
            .take(4)?
            .try_into()
            .map_err(|_| "invalid Package install u32 payload".to_owned())?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        self.take(1).map(|bytes| bytes[0])
    }

    fn read_bool(&mut self) -> Result<bool, String> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            value => Err(format!("invalid Package install bool payload {value}")),
        }
    }

    fn take(&mut self, length: usize) -> Result<&'a [u8], String> {
        let end = self
            .position
            .checked_add(length)
            .ok_or_else(|| "Package install payload length overflow".to_owned())?;
        let bytes = self
            .bytes
            .get(self.position..end)
            .ok_or_else(|| "truncated Package install payload".to_owned())?;
        self.position = end;
        Ok(bytes)
    }

    fn finish(&self, kind: &str) -> Result<(), String> {
        if self.position == self.bytes.len() {
            Ok(())
        } else {
            Err(format!("{kind} payload has trailing bytes"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn readiness() -> PackageInstallPostCommitReadiness {
        PackageInstallPostCommitReadiness::new(true, true, true, true).unwrap()
    }

    fn input(kind: PackageInstallBroadcastKind) -> PackageInstallPostCommitBroadcastInput {
        PackageInstallPostCommitBroadcastInput {
            readiness: readiness(),
            leaf: PackageInstallBroadcastLeaf {
                session_id: 41,
                package_name: "com.example.installed".to_owned(),
                app_id: 10_042,
                broadcast_app_id: 10_042,
                kind,
            },
            installer: PackageInstallBroadcastInstallerFacts {
                installer_package: Some("com.example.installer".to_owned()),
                previous_installer_package: Some("com.example.previous".to_owned()),
                data_loader_type: DATA_LOADER_INCREMENTAL,
            },
            users: PackageInstallBroadcastUserTargets {
                first_users: vec![0],
                first_instant_users: vec![1],
                update_users: vec![10],
                update_instant_users: vec![11],
                static_shared_library_users: Vec::new(),
            },
            visibility: PackageInstallBroadcastVisibility {
                first_user_broadcast_allow_list: Some(BTreeMap::from([(0, vec![10_043])])),
                update_user_broadcast_allow_list: Some(BTreeMap::from([(10, vec![10_043])])),
                replacement_broadcast_allow_list: Some(BTreeMap::from([(
                    10,
                    vec![10_043, 10_044],
                )])),
            },
            behavior: PackageInstallBroadcastBehavior {
                static_shared_library: false,
                launched_for_restore: false,
                install_system: false,
                virtual_preload: false,
                all_new_users: false,
                data_removed: true,
                kill_app: false,
                no_kill_observer_dispatch: Some(
                    PackageInstallNoKillObserverDispatch::new(41).unwrap(),
                ),
            },
            configuration_recipients: PackageInstallBroadcastConfigurationRecipients::new(
                Some("com.example.required-installer".to_owned()),
                None,
                false,
                vec!["com.example.verifier".to_owned()],
            )
            .unwrap(),
        }
    }

    fn broadcast(step: &PackageInstallBroadcastStep) -> &PackageInstallBroadcast {
        match step {
            PackageInstallBroadcastStep::Broadcast(broadcast) => broadcast,
            _ => panic!("expected PackageSender broadcast step"),
        }
    }

    #[test]
    fn update_envelope_keeps_no_kill_then_sender_order_and_one_user_projection() {
        let event =
            PackageInstallPostCommitBroadcastEvent::new(input(PackageInstallBroadcastKind::Update))
                .unwrap();
        assert!(event.data_removed());
        assert!(!event.kill_app());
        assert!(event.replacing());

        let envelope = event.broadcast_envelope().unwrap();
        let steps = envelope.steps();
        assert_eq!(steps.len(), 11);
        assert!(matches!(
            steps[0],
            PackageInstallBroadcastStep::NoKillObserverArmed(dispatch) if dispatch.session_id() == 41
        ));
        assert_eq!(
            broadcast(&steps[1]).action(),
            PackageInstallBroadcastAction::PackageAdded
        );
        assert_eq!(broadcast(&steps[1]).target_package(), None);
        assert_eq!(broadcast(&steps[2]).target_package(), None);
        assert_eq!(
            broadcast(&steps[3]).target_package(),
            Some("com.example.installer")
        );
        assert_eq!(
            broadcast(&steps[4]).target_package(),
            Some("com.example.verifier")
        );
        assert_eq!(
            broadcast(&steps[5]).target_package(),
            Some("com.example.required-installer")
        );
        assert_eq!(broadcast(&steps[5]).receiver_flags(), 0x0500_0000);
        assert_eq!(
            broadcast(&steps[6]).action(),
            PackageInstallBroadcastAction::PackageReplaced
        );
        assert_eq!(
            broadcast(&steps[7]).target_package(),
            Some("com.example.installer")
        );
        assert_eq!(
            broadcast(&steps[8]).target_package(),
            Some("com.example.verifier")
        );
        assert_eq!(
            broadcast(&steps[9]).action(),
            PackageInstallBroadcastAction::MyPackageReplaced
        );
        assert!(matches!(
            broadcast(&steps[9]).options(),
            PackageInstallBroadcastOptions::TemporaryAllowlist(request)
                if request.allowlist_type() == 0
                    && request.reason_code() == 311
                    && request.reason_tag().is_empty()
        ));
        assert!(matches!(
            &steps[10],
            PackageInstallBroadcastStep::NotifyPackageList(
                PackageInstallPackageObserverNotification::Changed { package_name, app_id }
            ) if package_name == "com.example.installed" && *app_id == 10_042
        ));

        let replaced = broadcast(&steps[6]);
        let projection = replaced
            .project_for_user(10, PackageInstallBroadcastRecipient::Normal)
            .unwrap();
        assert_eq!(projection.user_id(), 10);
        assert_eq!(projection.queue_allow_list(), Some(&[10_043, 10_044][..]));
        assert_eq!(projection.required_permission(), None);
        assert_eq!(projection.receiver_flags(), 0x0400_0000);
        let payload =
            PackageInstallUserBroadcastPayloadCodec::decode(projection.payload()).unwrap();
        assert_eq!(payload.user_id(), 10);
        match payload.extras() {
            PackageInstallDecodedBroadcastExtras::Install(extras) => {
                assert_eq!(extras.uid(), 1_010_042);
                assert_eq!(extras.replacing(), Some(true));
                assert_eq!(extras.data_loader_type(), DATA_LOADER_INCREMENTAL);
            }
            _ => panic!("PACKAGE_REPLACED lost install extras"),
        }
        let instant = replaced
            .project_for_user(11, PackageInstallBroadcastRecipient::Instant)
            .unwrap();
        assert_eq!(
            instant.required_permission(),
            Some("android.permission.ACCESS_INSTANT_APPS")
        );
        assert_eq!(instant.queue_allow_list(), None);
    }

    #[test]
    fn restored_new_install_sends_first_launch_then_package_added_observer() {
        let mut input = input(PackageInstallBroadcastKind::NewInstall);
        input.users.update_users.clear();
        input.users.update_instant_users.clear();
        input.visibility.update_user_broadcast_allow_list = None;
        input.visibility.replacement_broadcast_allow_list = None;
        input.behavior.no_kill_observer_dispatch = None;
        input.behavior.launched_for_restore = true;
        input.behavior.all_new_users = true;
        input.configuration_recipients = PackageInstallBroadcastConfigurationRecipients::default();

        let envelope = PackageInstallPostCommitBroadcastEvent::new(input)
            .unwrap()
            .broadcast_envelope()
            .unwrap();
        let steps = envelope.steps();
        assert_eq!(steps.len(), 3);
        assert_eq!(
            broadcast(&steps[0]).action(),
            PackageInstallBroadcastAction::PackageAdded
        );
        assert_eq!(
            broadcast(&steps[1]).action(),
            PackageInstallBroadcastAction::PackageFirstLaunch
        );
        assert_eq!(
            broadcast(&steps[1]).target_package(),
            Some("com.example.installer")
        );
        assert!(matches!(
            PackageInstallBroadcastPayloadCodec::decode(broadcast(&steps[1]).payload()).unwrap(),
            PackageInstallDecodedBroadcastExtras::None
        ));
        assert!(matches!(
            &steps[2],
            PackageInstallBroadcastStep::NotifyPackageList(
                PackageInstallPackageObserverNotification::Added { package_name, app_id }
            ) if package_name == "com.example.installed" && *app_id == 10_042
        ));
    }

    #[test]
    fn system_package_restore_uses_live_users_and_restored_system_payload() {
        let mut input = input(PackageInstallBroadcastKind::SystemPackageRestore);
        input.users = PackageInstallBroadcastUserTargets::default();
        input.visibility.first_user_broadcast_allow_list = None;
        input.visibility.update_user_broadcast_allow_list = None;
        input.visibility.replacement_broadcast_allow_list =
            Some(BTreeMap::from([(42, vec![10_043, 10_044])]));
        input.behavior.no_kill_observer_dispatch = None;

        let envelope = PackageInstallPostCommitBroadcastEvent::new(input)
            .unwrap()
            .broadcast_envelope()
            .unwrap();
        let steps = envelope.steps();
        assert_eq!(steps.len(), 6);
        assert_eq!(
            broadcast(&steps[0]).action(),
            PackageInstallBroadcastAction::PackageAdded
        );
        assert_eq!(broadcast(&steps[0]).target_package(), None);
        assert_eq!(
            broadcast(&steps[1]).target_package(),
            Some("com.example.installer")
        );
        assert_eq!(
            broadcast(&steps[2]).action(),
            PackageInstallBroadcastAction::PackageReplaced
        );
        assert_eq!(
            broadcast(&steps[2]).target_package(),
            Some("com.example.installer")
        );
        assert_eq!(broadcast(&steps[3]).target_package(), None);
        assert_eq!(
            broadcast(&steps[4]).action(),
            PackageInstallBroadcastAction::MyPackageReplaced
        );
        assert!(matches!(
            broadcast(&steps[0]).targets(),
            PackageInstallBroadcastTargets::AllRunningUsers
        ));
        let projection = broadcast(&steps[0])
            .project_for_user(42, PackageInstallBroadcastRecipient::Normal)
            .unwrap();
        assert_eq!(projection.queue_allow_list(), Some(&[10_043, 10_044][..]));
        let payload =
            PackageInstallUserBroadcastPayloadCodec::decode(projection.payload()).unwrap();
        match payload.extras() {
            PackageInstallDecodedBroadcastExtras::SystemPackageRestore(extras) => {
                assert_eq!(extras.uid(), 4_210_042);
                assert!(extras.replacing());
            }
            _ => panic!("restored system PACKAGE_ADDED lost its extras"),
        }
        assert!(matches!(
            &steps[5],
            PackageInstallBroadcastStep::NotifyPackageList(
                PackageInstallPackageObserverNotification::Changed { package_name, app_id }
            ) if package_name == "com.example.installed" && *app_id == 10_042
        ));
    }

    #[test]
    fn uncommitted_or_mismatched_no_kill_input_never_has_an_envelope() {
        assert!(PackageInstallPostCommitReadiness::new(false, true, true, true).is_err());
        let mut downgrade = input(PackageInstallBroadcastKind::Downgrade);
        downgrade.behavior.no_kill_observer_dispatch =
            Some(PackageInstallNoKillObserverDispatch::new(42).unwrap());
        assert!(PackageInstallPostCommitBroadcastEvent::new(downgrade).is_err());

        let mut input = input(PackageInstallBroadcastKind::Update);
        input.behavior.kill_app = true;
        assert!(PackageInstallPostCommitBroadcastEvent::new(input).is_err());
    }
}

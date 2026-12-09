// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow Package-owned facts consumed by DomainVerification.
//!
//! Package owns receiver resolution, package/appId identity, per-user install state, AppsFilter,
//! and the `DomainVerificationProxy.makeProxy` same-package rule. Permission grants and
//! `Settings.Global` remain separate authorities.  This module keeps those two reads as live,
//! typed inputs and retains neither their state nor a second Package snapshot.

use crate::native_package_state::settings::CertificateBytes;
use super::{
    package_signing_facts, package_uid_from_snapshot, PackageSnapshot, PackageSnapshotAuthority,
};
use native_framework::native_intent::{IntentData, IntentFilter};
use crate::native_package_state::component_resolver::{
    ComponentQuery, ComponentResolver, IntentQuery, MATCH_DIRECT_BOOT_AWARE,
    MATCH_DIRECT_BOOT_UNAWARE, MATCH_SYSTEM_ONLY,
};
use crate::native_package_state::manifest::{ComponentKind, DomainVerificationManifestIntentFilter};
use crate::native_package_state::package_list::PER_USER_RANGE;
use crate::native_package_state::settings::PackageDomainVerificationSettingsFragments;
use crate::native_package_state::visibility::PackageVisibility;
use std::sync::Arc;

const SYSTEM_UID: i32 = 1_000;
const SYSTEM_USER_ID: u32 = 0;
const DEFAULT_VERIFICATION_TIMEOUT_MILLIS: i64 = 10_000;

const ACTION_INTENT_FILTER_NEEDS_VERIFICATION: &str =
    "android.intent.action.INTENT_FILTER_NEEDS_VERIFICATION";
const ACTION_DOMAINS_NEED_VERIFICATION: &str = "android.intent.action.DOMAINS_NEED_VERIFICATION";
const PACKAGE_ARCHIVE_MIME_TYPE: &str = "application/vnd.android.package-archive";
const INTENT_FILTER_VERIFICATION_AGENT: &str =
    "android.permission.INTENT_FILTER_VERIFICATION_AGENT";
const DOMAIN_VERIFICATION_AGENT: &str = "android.permission.DOMAIN_VERIFICATION_AGENT";
const ACTION_VIEW: &str = "android.intent.action.VIEW";
const CATEGORY_BROWSABLE: &str = "android.intent.category.BROWSABLE";
const CATEGORY_DEFAULT: &str = "android.intent.category.DEFAULT";

/// Live Permission-owner query used only while Package selects a domain-verification receiver.
///
/// The complete Android UID belongs to the resolved receiver in the system user. The source must
/// fail while Permission's UID authority is not attached; Package must never turn that state into
/// an unqualified verifier.
pub trait PackageDomainVerificationPermissionSource: Send + Sync + 'static {
    /// Mirrors the UID permission result used by PMS's `checkPermission(package, permission, 0)`
    /// after Package has resolved and validated that package's system-user UID.
    fn check_uid_permission(&self, uid: i32, permission: &str) -> Result<bool, String>;
}

/// Live Settings.Global input for `VerificationUtils.getDefaultVerificationTimeout`.
///
/// `None` means the setting is absent, which is distinct from a missing source and therefore
/// receives AOSP's 10-second default.  A present value deliberately remains a raw string so
/// Package can preserve `Settings.Global.getLong(..., default)`'s invalid-value fallback before
/// applying `VerificationUtils`' minimum. A source error is propagated so DomainVerification
/// suppresses the broadcast instead of creating a host-owned timeout default.
pub trait PackageDomainVerificationTimeoutSource: Send + Sync + 'static {
    /// Returns the live raw `Settings.Global.PACKAGE_VERIFIER_TIMEOUT` value when present.
    fn package_verifier_timeout_setting(&self) -> Result<Option<String>, String>;
}

/// One asynchronous Package lifecycle edge that must be delivered to DomainVerification.
///
/// Package owns the names, scan completion point, and verifier selection point, but never
/// retains or mutates DomainVerification state.  The Integration implementation converts these
/// events to the one real `NativeDomainVerificationPackageAdapter` after reading a fresh
/// Package projection on DomainVerification's serialized owner queue.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageDomainVerificationLifecycleEvent {
    /// A newly installed package has atomically replaced Package's published snapshot.
    PackageAdded {
        /// Name of the newly published Package.
        package_name: String,
    },
    /// A package replacement has atomically replaced Package's published snapshot.
    PackageUpdated {
        /// Name of the replacement Package after publication.
        package_name: String,
    },
}

/// Queued local handoff from Package's lifecycle owner to DomainVerification.
///
/// Implementations must enqueue `event` on DomainVerification's one serialized owner queue and
/// preserve FIFO order. They must not invoke DomainVerification inline while Package holds its
/// mutation/read lock or its unpublished-composition mutex. Returning `Ok(())` means the queue
/// accepted the event; a rejected enqueue is a Package construction/lifecycle failure and is
/// never converted into an inferred readiness state.
pub trait PackageDomainVerificationLifecycleAdapter: Send + Sync + 'static {
    /// Accepts one Package lifecycle event for ordered DomainVerification execution.
    fn post_event(&self, event: PackageDomainVerificationLifecycleEvent) -> Result<(), String>;

    /// Runs recovered-scan addPackage, setProxy and completion synchronously on the caller's
    /// original Package Handler. Package holds no snapshot/mutation/composition lock here.
    /// An operation failure is returned before inventory can be announced as complete.
    fn complete_boot_inventory(&self, package_names: Vec<String>) -> Result<(), String>;
}

/// One opaque DomainVerification participant token for a complete Package removal.
///
/// Package obtains this only while holding its mutation monitor and snapshot write lock. It puts
/// [`Self::post_delete_settings_fragments`] into that same outer `packages.xml` durable commit,
/// then consumes the token with [`Self::acknowledge`] before publishing the removed Package
/// snapshot. Dropping the token after a failed Package commit leaves DomainVerification's live
/// state unchanged. The concrete token remains Integration-owned, so Package never links Domain
/// state or retains a second copy of it.
#[must_use = "Package must durably commit the post-delete fragments and acknowledge this token, or drop it after the commit fails"]
pub trait PackageDomainVerificationRemovalSettingsTransaction: Send {
    /// Exact package name for which the DomainVerification fragments were prepared.
    fn package_name(&self) -> &str;

    /// Immutable DomainVerification sections after the matching Package removal.
    fn post_delete_settings_fragments(&self) -> &PackageDomainVerificationSettingsFragments;

    /// Consumes the prepared token after Package durably writes its matching outer settings.
    fn acknowledge(self: Box<Self>) -> Result<(), String>;
}

/// One parser-time handoff for legacy per-package verification status.
///
/// Package invokes this only after a resilient `packages.xml` candidate has fully parsed and
/// before its real outer-settings write attachment is installed. The implementation delegates to
/// DomainVerification's existing legacy adapter; it must retain no Package XML, settings state,
/// or replacement persistence authority.
pub trait PackageDomainVerificationLegacyStatusAdapter: Send + Sync + 'static {
    /// Records the raw legacy status for the enclosing Package settings name.
    fn on_legacy_verification_status(&self, package_name: &str, status: i32) -> Result<(), String>;
}

/// One effective Package-resolved verifier receiver.
///
/// This value is an ephemeral projection of one live Package snapshot. It contains the actual
/// component target needed by the later D03 broadcast owner, but no Domain state, permission
/// grant, user-state cache, or mutable Package object.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageDomainVerificationVerifier {
    package_name: String,
    class_name: String,
}

impl PackageDomainVerificationVerifier {
    /// Receiver package selected by PackageManager resolution.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Fully-qualified receiver class selected by PackageManager resolution.
    pub fn class_name(&self) -> &str {
        &self.class_name
    }
}

/// Effective V1/V2 verifier selection for one current Package snapshot.
///
/// The V1 field is already removed when V1 and V2 resolved to different packages, exactly as
/// `DomainVerificationProxy.makeProxy`. The projection is returned per call and must not be
/// retained as a replacement proxy/cache by the host or Domain owner.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PackageDomainVerificationVerifiers {
    v1: Option<PackageDomainVerificationVerifier>,
    v2: Option<PackageDomainVerificationVerifier>,
}

impl PackageDomainVerificationVerifiers {
    /// Effective legacy intent-filter verifier, if one remains after Package's same-package rule.
    pub fn v1(&self) -> Option<&PackageDomainVerificationVerifier> {
        self.v1.as_ref()
    }

    /// Effective modern domain-verification verifier, if Package resolved one.
    pub fn v2(&self) -> Option<&PackageDomainVerificationVerifier> {
        self.v2.as_ref()
    }

    /// Whether an effective V1 verifier is available.
    pub fn has_v1(&self) -> bool {
        self.v1.is_some()
    }

    /// Whether an effective V2 verifier is available.
    pub fn has_v2(&self) -> bool {
        self.v2.is_some()
    }
}

/// One Package-owned activity-filter projection consumed by DomainVerification.
///
/// This preserves the exact fields read by `DomainVerificationCollector` from a parsed
/// `IntentFilter`. It deliberately does not classify domains, select an owner, or retain a
/// verification result; each of those remains DomainVerification state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageDomainVerificationIntentFilterFacts {
    auto_verify: bool,
    has_default_category: bool,
    handles_web_uris: bool,
    handles_auto_verify_web_uris: bool,
    hosts: Vec<String>,
}

impl PackageDomainVerificationIntentFilterFacts {
    /// Mirrors `IntentFilter.getAutoVerify()`.
    pub fn auto_verify(&self) -> bool {
        self.auto_verify
    }

    /// Mirrors `IntentFilter.hasCategory(Intent.CATEGORY_DEFAULT)`.
    pub fn has_default_category(&self) -> bool {
        self.has_default_category
    }

    /// Mirrors `IntentFilter.handlesWebUris(false)`.
    pub fn handles_web_uris(&self) -> bool {
        self.handles_web_uris
    }

    /// Mirrors `IntentFilter.handlesWebUris(true)`.
    pub fn handles_auto_verify_web_uris(&self) -> bool {
        self.handles_auto_verify_web_uris
    }

    /// Data-authority hosts in parsed activity/filter traversal order.
    pub fn hosts(&self) -> &[String] {
        &self.hosts
    }
}

/// Package-owned state for one existing Android user.
///
/// The enabled value is Package's effective `PackageUserStateUtils.isPackageEnabled` result,
/// rather than a raw restrictions attribute. User existence itself is still supplied by User and
/// is represented here only because the current Package snapshot was built from that owner's
/// authoritative user list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageDomainVerificationUserFacts {
    user_id: i32,
    installed: bool,
    enabled: bool,
    suspended: bool,
    instant_app: bool,
    first_install_time_millis: i64,
}

impl PackageDomainVerificationUserFacts {
    /// Exact Android user ID.
    pub fn user_id(&self) -> i32 {
        self.user_id
    }

    /// Whether the package is installed for this user.
    pub fn installed(&self) -> bool {
        self.installed
    }

    /// Effective Package enabled state for this user.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Whether Package has suspended this package for this user.
    pub fn suspended(&self) -> bool {
        self.suspended
    }

    /// Whether this installation is an instant app.
    pub fn instant_app(&self) -> bool {
        self.instant_app
    }

    /// Per-user Package first-install timestamp.
    pub fn first_install_time_millis(&self) -> i64 {
        self.first_install_time_millis
    }
}

/// Fresh Package-only input for one `NativeDomainPackage` construction.
///
/// This contains precisely the fields for which Package is the authoritative owner: active
/// package identity, domain-set ID persistence, signing details, system-image state, parsed
/// activity filters, and per-user package state. `linkedSystemApp` remains SystemConfig-owned;
/// compatibility change results remain PlatformCompat-owned; legacy verification fields remain
/// DomainVerification-owned. Consumers must obtain this projection anew for every lifecycle
/// event and may not retain it as a second Package snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageDomainVerificationPackageFacts {
    package_name: String,
    domain_set_id: String,
    signature_sha256: Option<String>,
    system_package: bool,
    intent_filters: Vec<PackageDomainVerificationIntentFilterFacts>,
    user_states: Vec<PackageDomainVerificationUserFacts>,
}

impl PackageDomainVerificationPackageFacts {
    /// Active Package setting name.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Persisted Package domain-set UUID. Missing IDs fail the source call rather than becoming
    /// a generated host value.
    pub fn domain_set_id(&self) -> &str {
        &self.domain_set_id
    }

    /// `PackageUtils.computeSignaturesSha256Digest`, or `None` when Package has no current
    /// signing certificates to project.
    pub fn signature_sha256(&self) -> Option<&str> {
        self.signature_sha256.as_deref()
    }

    /// `PackageStateInternal.isSystem()`.
    pub fn system_package(&self) -> bool {
        self.system_package
    }

    /// Parsed activity filters in Package traversal order.
    pub fn intent_filters(&self) -> &[PackageDomainVerificationIntentFilterFacts] {
        &self.intent_filters
    }

    /// Existing users in the Package snapshot's stable user-ID order.
    pub fn user_states(&self) -> &[PackageDomainVerificationUserFacts] {
        &self.user_states
    }
}

/// Package-owned source bound once into DomainVerification's production adapter.
///
/// Cloning this value only clones handles to the one Package snapshot and the two live external
/// owners. It cannot mutate, replace, or cache any of them.
#[derive(Clone)]
pub struct PackageDomainVerificationEffectsSource {
    package: PackageSnapshotAuthority,
    permission: Arc<dyn PackageDomainVerificationPermissionSource>,
    timeout: Arc<dyn PackageDomainVerificationTimeoutSource>,
}

impl PackageDomainVerificationEffectsSource {
    fn new(
        package: PackageSnapshotAuthority,
        permission: Arc<dyn PackageDomainVerificationPermissionSource>,
        timeout: Arc<dyn PackageDomainVerificationTimeoutSource>,
    ) -> Self {
        Self {
            package,
            permission,
            timeout,
        }
    }

    /// Reads effective V1/V2 receiver components from the current Package snapshot.
    pub fn verifier_snapshot(&self) -> Result<PackageDomainVerificationVerifiers, String> {
        self.package
            .domain_verification_verifier_snapshot(self.permission.as_ref())
    }

    /// Tests whether a Binder caller is the currently effective Package-selected verifier.
    pub fn is_approved_verifier(&self, calling_uid: i32) -> Result<bool, String> {
        self.package
            .domain_verification_is_approved_verifier(calling_uid, self.permission.as_ref())
    }

    /// Mirrors `Computer.filterAppAccess(package, uid, user, true)` using the current Package
    /// visibility snapshot.
    pub fn filter_app_access(
        &self,
        package_name: &str,
        calling_uid: i32,
        user_id: i32,
    ) -> Result<bool, String> {
        self.package
            .domain_verification_filter_app_access(package_name, calling_uid, user_id)
    }

    /// Returns effective `(has_v1, has_v2)` after the same-package rule.
    pub fn verifier_versions(&self) -> Result<(bool, bool), String> {
        self.package
            .domain_verification_verifier_versions(self.permission.as_ref())
    }

    /// Reads and clamps the live Package verifier timeout using AOSP's `VerificationUtils` rule.
    pub fn verification_broadcast_timeout_millis(&self) -> Result<i64, String> {
        self.package
            .domain_verification_broadcast_timeout_millis(self.timeout.as_ref())
    }

    /// Emits a DomainVerification diagnostic through Package's system-server log path.
    pub fn diagnostic(&self, message: &str) {
        self.package.domain_verification_diagnostic(message);
    }
}

#[derive(Clone, Debug)]
struct VerifierCandidate {
    verifier: PackageDomainVerificationVerifier,
    system_user_uid: i32,
}

pub(crate) fn domain_verification_package_facts_from_snapshot(
    snapshot: &PackageSnapshot,
    package_name: &str,
) -> Result<PackageDomainVerificationPackageFacts, String> {
    if package_name.is_empty() {
        return Err("DomainVerification cannot project an empty Package name".to_owned());
    }
    let setting = snapshot.settings.package(package_name).ok_or_else(|| {
        format!("DomainVerification package {package_name:?} has no active Package setting")
    })?;
    let record = snapshot.packages.package(package_name).ok_or_else(|| {
        format!("DomainVerification package {package_name:?} has no active Package record")
    })?;
    if setting.app_id() >= PER_USER_RANGE || record.app_id() != setting.app_id() {
        return Err(format!(
            "DomainVerification package {package_name:?} has inconsistent Package appId facts"
        ));
    }
    let manifest = snapshot
        .manifests
        .as_ref()
        .ok_or_else(|| {
            "Package manifest authority is not complete for DomainVerification".to_owned()
        })?
        .package(package_name)
        .ok_or_else(|| {
            format!("DomainVerification package {package_name:?} has no active Package manifest")
        })?;
    let domain_set_id = setting.domain_set_id().ok_or_else(|| {
        format!(
            "DomainVerification package {package_name:?} has no persisted Package domain-set ID"
        )
    })?;
    let signing = package_signing_facts(&snapshot.settings, setting)?;
    let signature_sha256 = package_signatures_sha256_digest(signing.current_signing_certificates())?;
    let manifest_enabled = manifest.application_enabled.unwrap_or(true);
    let mut user_states = Vec::new();
    for user_id in snapshot.user_states.user_ids() {
        let user_id_i32 = i32::try_from(user_id).map_err(|_| {
            format!(
                "DomainVerification package {package_name:?} user ID {user_id} exceeds Android's signed range"
            )
        })?;
        let registry = snapshot.user_states.registry(user_id).ok_or_else(|| {
            format!(
                "DomainVerification package {package_name:?} lost Package user state for user {user_id}"
            )
        })?;
        let state = registry.state(package_name);
        user_states.push(PackageDomainVerificationUserFacts {
            user_id: user_id_i32,
            installed: state.installed,
            enabled: registry.is_application_enabled(package_name, manifest_enabled),
            suspended: state.suspended,
            instant_app: state.instant_app,
            first_install_time_millis: state.first_install_time_millis,
        });
    }
    Ok(PackageDomainVerificationPackageFacts {
        package_name: package_name.to_owned(),
        domain_set_id: domain_set_id.to_owned(),
        signature_sha256,
        system_package: setting.is_system(),
        intent_filters: manifest
            .domain_verification_intent_filters
            .iter()
            .map(domain_verification_intent_filter_facts)
            .collect(),
        user_states,
    })
}

impl PackageSnapshotAuthority {
    /// Binds the single live Package snapshot to DomainVerification's narrow external reads.
    ///
    /// Integration owns the one-time attachment lifecycle. Package keeps the two supplied values
    /// as owner handles only: every method below rereads Package, Permission, or Settings.Global
    /// at the original authority rather than accepting a host-projected answer.
    pub fn domain_verification_effects_source(
        &self,
        permission: Arc<dyn PackageDomainVerificationPermissionSource>,
        timeout: Arc<dyn PackageDomainVerificationTimeoutSource>,
    ) -> PackageDomainVerificationEffectsSource {
        PackageDomainVerificationEffectsSource::new(self.clone(), permission, timeout)
    }

    /// Returns one fresh Package-owned projection needed to construct `NativeDomainPackage`.
    ///
    /// The entire value is assembled while holding one Package snapshot read lock, so settings,
    /// manifest, signing, visibility-independent user state, and package record cannot straddle
    /// two Package publications. No DomainVerification, SystemConfig, PlatformCompat, Permission,
    /// or Settings.Global result is accepted or cached here. Missing Package state is an error,
    /// never a synthetic package or default domain-set ID.
    pub fn domain_verification_package_facts(
        &self,
        package_name: &str,
    ) -> Result<PackageDomainVerificationPackageFacts, String> {
        if package_name.is_empty() {
            return Err("DomainVerification cannot project an empty Package name".to_owned());
        }
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        domain_verification_package_facts_from_snapshot(&snapshot, package_name)
    }

    /// Resolves effective V1/V2 verification receivers from one current Package snapshot.
    ///
    /// Candidate discovery happens under the Package read lock. The lock is released before the
    /// Permission call because the live Permission UID path can itself ask Package for identity;
    /// retaining it would introduce an owner-lock inversion. The copied candidates are scoped to
    /// this call and are never installed as a second Package or verifier cache.
    pub fn domain_verification_verifier_snapshot(
        &self,
        permission: &dyn PackageDomainVerificationPermissionSource,
    ) -> Result<PackageDomainVerificationVerifiers, String> {
        let (v1_candidates, v2_candidates) = {
            let snapshot = self
                .snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
            (
                domain_verification_candidates(
                    &snapshot,
                    ACTION_INTENT_FILTER_NEEDS_VERIFICATION,
                    Some(PACKAGE_ARCHIVE_MIME_TYPE),
                    "legacy intent-filter verifier",
                )?,
                domain_verification_candidates(
                    &snapshot,
                    ACTION_DOMAINS_NEED_VERIFICATION,
                    None,
                    "domain verifier",
                )?,
            )
        };

        let mut v1 =
            first_permitted_verifier(v1_candidates, permission, INTENT_FILTER_VERIFICATION_AGENT)?;
        let v2 = first_permitted_verifier(v2_candidates, permission, DOMAIN_VERIFICATION_AGENT)?;

        // `DomainVerificationProxy.makeProxy` permits the legacy proxy only when both proxy
        // components come from the same package. It does not discard V2 in that case.
        if let (Some(v1_verifier), Some(v2_verifier)) = (v1.as_ref(), v2.as_ref()) {
            if v1_verifier.package_name() != v2_verifier.package_name() {
                v1 = None;
            }
        }

        Ok(PackageDomainVerificationVerifiers { v1, v2 })
    }

    /// Mirrors `DomainVerificationProxy.isCallerVerifier` for the current effective V1/V2 proxy.
    ///
    /// Package first selects V1/V2 using its system-user resolver query, then mirrors
    /// `DomainVerificationConnection.isCallerPackage`: it uses the raw calling UID's user and
    /// requires that exact package to be installed at the same full Android UID. Isolated and SDK
    /// sandbox UIDs are intentionally not normalized here, because AOSP compares the raw Binder
    /// UID to `Computer.getPackageUid` for this identity test.
    pub fn domain_verification_is_approved_verifier(
        &self,
        calling_uid: i32,
        permission: &dyn PackageDomainVerificationPermissionSource,
    ) -> Result<bool, String> {
        let calling_uid = u32::try_from(calling_uid)
            .map_err(|_| "DomainVerification received a negative Binder calling UID".to_owned())?;
        let caller_user_id = calling_uid / PER_USER_RANGE;
        let verifiers = self.domain_verification_verifier_snapshot(permission)?;
        if !verifiers.has_v1() && !verifiers.has_v2() {
            return Ok(false);
        }

        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        for package_name in [verifiers.v1(), verifiers.v2()]
            .into_iter()
            .flatten()
            .map(PackageDomainVerificationVerifier::package_name)
        {
            if package_uid_from_snapshot(&snapshot, package_name, caller_user_id, true)?
                == Some(calling_uid)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Mirrors `Computer.filterAppAccess(package, uid, user, true)` for DomainVerification.
    ///
    /// The target user is deliberately independent from the caller UID's user. The complete
    /// Package visibility wrapper preserves package-installed, instant-app, isolated-owner, SDK
    /// sandbox, AppsFilter, and `filterUninstalled=true` semantics.
    pub fn domain_verification_filter_app_access(
        &self,
        package_name: &str,
        calling_uid: i32,
        user_id: i32,
    ) -> Result<bool, String> {
        let user_id = u32::try_from(user_id).map_err(|_| {
            format!("DomainVerification supplied negative Android user ID {user_id}")
        })?;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for DomainVerification".to_owned()
        })?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
            "Package AppsFilter authority is not complete for DomainVerification".to_owned()
        })?;
        PackageVisibility::new(
            &snapshot.packages,
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            &snapshot.uid_owners,
            apps_filter,
            &snapshot.visibility_state,
        )
        .filter_app_access(package_name, calling_uid, user_id, true)
        .map_err(|error| error.to_string())
    }

    /// Returns effective V1/V2 availability after Package's same-package rule.
    pub fn domain_verification_verifier_versions(
        &self,
        permission: &dyn PackageDomainVerificationPermissionSource,
    ) -> Result<(bool, bool), String> {
        let verifiers = self.domain_verification_verifier_snapshot(permission)?;
        Ok((verifiers.has_v1(), verifiers.has_v2()))
    }

    /// Mirrors `VerificationUtils.getDefaultVerificationTimeout`.
    ///
    /// The timeout value is read from its real Settings.Global owner on every call. Package
    /// applies only the AOSP default/clamp rule; it owns no setting observer, cache, DeviceConfig
    /// substitute, or power allowlist effect.
    pub fn domain_verification_broadcast_timeout_millis(
        &self,
        timeout: &dyn PackageDomainVerificationTimeoutSource,
    ) -> Result<i64, String> {
        // Settings.Global.getLong(..., default) returns its default for an absent or malformed
        // string; `Long.parseLong` and Rust's signed-decimal parser agree on the Android i64
        // range and optional sign accepted here. The later max is VerificationUtils' rule.
        let configured = timeout
            .package_verifier_timeout_setting()?
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(DEFAULT_VERIFICATION_TIMEOUT_MILLIS);
        Ok(configured.max(DEFAULT_VERIFICATION_TIMEOUT_MILLIS))
    }

    /// Emits Package-owned diagnostics for DomainVerification's existing handler path.
    pub fn domain_verification_diagnostic(&self, message: &str) {
        log::warn!("DomainVerification Package fact: {message}");
    }
}

fn domain_verification_candidates(
    snapshot: &PackageSnapshot,
    action: &str,
    mime_type: Option<&str>,
    label: &str,
) -> Result<Vec<VerifierCandidate>, String> {
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
        format!("Package manifest authority is not complete for {label} resolution")
    })?;
    let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
        format!("Package AppsFilter authority is not complete for {label} resolution")
    })?;
    let components = ComponentResolver::new(
        &snapshot.settings,
        manifests,
        &snapshot.user_states,
        apps_filter,
    )
    .query(&ComponentQuery {
        intent: IntentQuery {
            action: Some(action.to_owned()),
            data: IntentData {
                mime_type: mime_type.map(str::to_owned),
                ..IntentData::default()
            },
            ..IntentQuery::default()
        },
        kind: ComponentKind::Receiver,
        flags: MATCH_SYSTEM_ONLY | MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE,
        user_id: SYSTEM_USER_ID,
        // PMS performs these boot-time queries as system_server. This also preserves the direct
        // boot/instant/AppsFilter path used by the original `queryIntentReceiversInternal` call.
        calling_uid: SYSTEM_UID,
    });

    components
        .into_iter()
        .map(|component| verifier_candidate(snapshot, component, label))
        .collect()
}

fn verifier_candidate(
    snapshot: &PackageSnapshot,
    component: crate::native_package_state::component_resolver::ResolvedComponent,
    label: &str,
) -> Result<VerifierCandidate, String> {
    let setting = snapshot
        .settings
        .package(&component.package_name)
        .ok_or_else(|| {
            format!(
                "resolved {label} {:?} has no active Package setting",
                component.package_name
            )
        })?;
    let record = snapshot
        .packages
        .package(&component.package_name)
        .ok_or_else(|| {
            format!(
                "resolved {label} {:?} has no active Package record",
                component.package_name
            )
        })?;
    if setting.app_id() >= PER_USER_RANGE
        || record.app_id() != setting.app_id()
        || component.uid % PER_USER_RANGE != setting.app_id()
    {
        return Err(format!(
            "resolved {label} {:?} has inconsistent Package appId/UID facts",
            component.package_name
        ));
    }
    let system_user_uid = i32::try_from(component.uid).map_err(|_| {
        format!(
            "resolved {label} {:?} UID exceeds Android's signed Binder range",
            component.package_name
        )
    })?;
    Ok(VerifierCandidate {
        verifier: PackageDomainVerificationVerifier {
            package_name: component.package_name,
            class_name: component.class_name,
        },
        system_user_uid,
    })
}

fn first_permitted_verifier(
    candidates: Vec<VerifierCandidate>,
    permission_source: &dyn PackageDomainVerificationPermissionSource,
    permission_name: &str,
) -> Result<Option<PackageDomainVerificationVerifier>, String> {
    for candidate in candidates {
        if permission_source
            .check_uid_permission(candidate.system_user_uid, permission_name)
            .map_err(|error| {
                format!(
                    "read {permission_name} for DomainVerification candidate {:?}: {error}",
                    candidate.verifier.package_name()
                )
            })?
        {
            return Ok(Some(candidate.verifier));
        }
    }
    Ok(None)
}

fn domain_verification_intent_filter_facts(
    source: &DomainVerificationManifestIntentFilter,
) -> PackageDomainVerificationIntentFilterFacts {
    PackageDomainVerificationIntentFilterFacts {
        auto_verify: source.auto_verify,
        has_default_category: source.filter.categories.contains(CATEGORY_DEFAULT),
        handles_web_uris: handles_web_uris(&source.filter, false),
        handles_auto_verify_web_uris: handles_web_uris(&source.filter, true),
        hosts: source
            .filter
            .authorities
            .iter()
            .map(|authority| authority.host.clone())
            .collect(),
    }
}

/// Mirrors `IntentFilter.handlesWebUris`, including its intentionally asymmetric final return.
fn handles_web_uris(filter: &IntentFilter, only_web_schemes: bool) -> bool {
    if !filter.actions.contains(ACTION_VIEW)
        || !filter.categories.contains(CATEGORY_BROWSABLE)
        || filter.schemes.is_empty()
    {
        return false;
    }
    for scheme in &filter.schemes {
        let web_scheme = scheme == "http" || scheme == "https";
        if only_web_schemes {
            if !web_scheme {
                return false;
            }
        } else if web_scheme {
            return true;
        }
    }
    only_web_schemes
}

/// Uses the original shared Framework PackageUtils, with Package retaining its
/// own verified certificate allocations and all signature/lineage authority.
fn package_signatures_sha256_digest(certificates: &[CertificateBytes]) -> Result<Option<String>, String> {
    use native_framework::native_package_utils::{self, SignatureBytes};
    if certificates.is_empty() { return Ok(None); }
    let mut signatures = Vec::new();
    signatures.try_reserve_exact(certificates.len())
        .map_err(|error| error.to_string())?;
    signatures.extend(certificates.iter().map(|certificate| Some(SignatureBytes::new(certificate))));
    native_package_utils::compute_signatures_sha256_digest(Some(&signatures))
        .map(|digest| digest.map(|text| String::from_utf16_lossy(&text)))
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{PackageManagerNativeService, PackageSnapshot};
    use native_intent::DataAuthority;
    use crate::native_package_state::apps_filter::{AppsFilterConfig, AppsFilterState};
    use crate::native_package_state::features::FeatureRegistry;
    use crate::native_package_state::manifest::{
        DomainVerificationManifestIntentFilter, ManifestComponent, PackageManifest,
        PackageManifestRegistry,
    };
    use crate::native_package_state::package_list::PackageRegistry;
    use crate::native_package_state::settings::PackageSettingsRegistry;
    use crate::native_package_state::uid_state::UidOwnerRegistry;
    use crate::native_package_state::user_state::{
        PackageUserState, PackageUserStateRegistry, PackageUserStates,
    };
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakePermissionSource {
        grants: Mutex<BTreeSet<(i32, String)>>,
    }

    impl FakePermissionSource {
        fn grant(&self, uid: i32, permission: &str) {
            self.grants
                .lock()
                .unwrap()
                .insert((uid, permission.to_owned()));
        }
    }

    impl PackageDomainVerificationPermissionSource for FakePermissionSource {
        fn check_uid_permission(&self, uid: i32, permission: &str) -> Result<bool, String> {
            Ok(self
                .grants
                .lock()
                .unwrap()
                .contains(&(uid, permission.to_owned())))
        }
    }

    struct FailingPermissionSource;

    impl PackageDomainVerificationPermissionSource for FailingPermissionSource {
        fn check_uid_permission(&self, _uid: i32, _permission: &str) -> Result<bool, String> {
            Err("Permission UID authority is not attached".to_owned())
        }
    }

    struct FakeTimeoutSource(Result<Option<String>, String>);

    impl PackageDomainVerificationTimeoutSource for FakeTimeoutSource {
        fn package_verifier_timeout_setting(&self) -> Result<Option<String>, String> {
            self.0.clone()
        }
    }

    fn receiver(action: &str, mime_type: Option<&str>, priority: i32) -> ManifestComponent {
        let mut filter = IntentFilter {
            priority,
            ..IntentFilter::default()
        };
        filter.actions.insert(action.to_owned());
        if let Some(mime_type) = mime_type {
            filter.mime_types.push(mime_type.to_owned());
        }
        ManifestComponent {
            kind: ComponentKind::Receiver,
            class_name: format!("{action}.Receiver"),
            process_name: "system".into(),
            enabled: true,
            direct_boot_aware: false,
            flags: 0,
            activity_theme_resource_id: 0,
            activity_launch_mode: 0,
            activity_soft_input_mode: 0,
            activity_config_changes: 0,
            activity_color_mode: 0,
            activity_ui_options: 0,
            activity_required_display_category: None,
            activity_document_launch_mode: 0,
            activity_max_recents: 8,
            activity_persistable_mode: 0,
            activity_screen_orientation: -1,
            activity_resize_mode: 4,
            activity_lock_task_launch_mode: 0,
            activity_requested_vr_component: None,
            activity_task_affinity: None,
            activity_target_activity: None,
            activity_rotation_animation: -1,
            activity_private_flags: 0,
            activity_icon_resource_id: 0,
            activity_window_layout: None, activity_max_aspect_ratio_bits: 0,
            activity_supports_size_changes: false,
            activity_min_aspect_ratio_bits: 0, activity_parent_activity_name: None,
            foreground_service_type: 0,
            service_presentation: None,
            permission: None,
            meta_data: Default::default(),
            label_resource_id: 0,
            non_localized_label: None,
            exported: true,
            visible_to_instant_apps: false,
            authorities: Box::default(),
            provider: None,
            split_name: None,
            attribution_tags: Box::default(),
            intent_filters: vec![filter].into(),
            intent_filter_presentation: vec![Default::default()].into(),
        }
    }

    fn manifest(name: &str, components: Vec<ManifestComponent>) -> PackageManifest {
        PackageManifest {
            package_name: name.to_owned(),
            manifest_package_name: name.to_owned(),
            target_sdk_version: 34,
            components,
            ..PackageManifest::default()
        }
    }

    fn authority(both_installed_for_user_ten: bool) -> PackageSnapshotAuthority {
        let packages = PackageRegistry::parse(
            concat!(
                "com.example.v1 10011 0 /system/v1 default:targetSdkVersion=34 none 0 1 0 @system\n",
                "com.example.v2 10012 0 /system/v2 default:targetSdkVersion=34 none 0 1 0 @system\n",
                "com.example.both 10013 0 /system/both default:targetSdkVersion=34 none 0 1 0 @system\n",
            )
            .as_bytes(),
        )
        .unwrap();
        let settings = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.example.v1" codePath="/system/v1"
                    publicFlags="1" privateFlags="0" userId="10011"/>
                <package name="com.example.v2" codePath="/system/v2"
                    publicFlags="1" privateFlags="0" userId="10012"/>
                <package name="com.example.both" codePath="/system/both"
                    publicFlags="1" privateFlags="0" userId="10013"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        let mut manifests = PackageManifestRegistry::default();
        manifests
            .insert(manifest(
                "com.example.v1",
                vec![receiver(
                    ACTION_INTENT_FILTER_NEEDS_VERIFICATION,
                    Some(PACKAGE_ARCHIVE_MIME_TYPE),
                    10,
                )],
            ))
            .unwrap();
        manifests
            .insert(manifest(
                "com.example.v2",
                vec![receiver(ACTION_DOMAINS_NEED_VERIFICATION, None, 10)],
            ))
            .unwrap();
        manifests
            .insert(manifest(
                "com.example.both",
                vec![
                    receiver(
                        ACTION_INTENT_FILTER_NEEDS_VERIFICATION,
                        Some(PACKAGE_ARCHIVE_MIME_TYPE),
                        5,
                    ),
                    receiver(ACTION_DOMAINS_NEED_VERIFICATION, None, 5),
                ],
            ))
            .unwrap();
        let apps_filter = AppsFilterState::build(
            &packages,
            &settings,
            &manifests,
            AppsFilterConfig::default(),
        )
        .unwrap();
        let mut users = PackageUserStates::default();
        users.insert(0, PackageUserStateRegistry::default());
        let mut user_ten = PackageUserStateRegistry::default();
        if !both_installed_for_user_ten {
            user_ten
                .set_state(
                    "com.example.both",
                    PackageUserState {
                        installed: false,
                        instant_app: false,
                        suspended: false,
                        virtual_preload: false,
                        first_install_time_millis: 0,
                        ce_data_inode: 0,
                    },
                )
                .unwrap();
        }
        users.insert(10, user_ten);
        PackageManagerNativeService::new(
            PackageSnapshot::with_settings(packages, settings, FeatureRegistry::default())
                .with_runtime_state(users, UidOwnerRegistry::default())
                .with_visibility_policy(manifests, apps_filter, Default::default()),
        )
        .snapshot_authority()
    }

    fn facts_authority() -> PackageSnapshotAuthority {
        let packages = PackageRegistry::parse(
            b"com.example.domains 10021 0 /system/domains default:targetSdkVersion=34 none 0 1 0 @system\n"
                .as_slice(),
        )
        .unwrap();
        let settings = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.example.domains" codePath="/system/domains"
                    publicFlags="1" privateFlags="0" userId="10021"
                    domainSetId="00000000-0000-4000-8000-000000000021">
                    <sigs count="1" schemeVersion="3"><cert index="0" key="616263"/></sigs>
                </package>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        let mut verified_filter = IntentFilter::default();
        verified_filter.actions.insert(ACTION_VIEW.to_owned());
        verified_filter
            .categories
            .insert(CATEGORY_BROWSABLE.to_owned());
        verified_filter
            .categories
            .insert(CATEGORY_DEFAULT.to_owned());
        verified_filter.schemes = vec!["http".to_owned(), "https".to_owned()];
        verified_filter.authorities.push(DataAuthority {
            host: "example.com".to_owned(),
            port: None,
        });
        let mut mixed_filter = verified_filter.clone();
        mixed_filter.schemes.push("custom".to_owned());
        mixed_filter.authorities.push(DataAuthority {
            host: "*.example.com".to_owned(),
            port: None,
        });
        let mut manifests = PackageManifestRegistry::default();
        manifests
            .insert(PackageManifest {
                package_name: "com.example.domains".to_owned(),
                manifest_package_name: "com.example.domains".to_owned(),
                target_sdk_version: 34,
                application_enabled: Some(true),
                domain_verification_intent_filters: vec![
                    DomainVerificationManifestIntentFilter {
                        auto_verify: true,
                        filter: verified_filter,
                    },
                    DomainVerificationManifestIntentFilter {
                        auto_verify: false,
                        filter: mixed_filter,
                    },
                ],
                ..PackageManifest::default()
            })
            .unwrap();
        let apps_filter = AppsFilterState::build(
            &packages,
            &settings,
            &manifests,
            AppsFilterConfig::default(),
        )
        .unwrap();
        let mut users = PackageUserStates::default();
        users.insert(0, PackageUserStateRegistry::default());
        let user_ten = PackageUserStateRegistry::parse(
            br#"<package-restrictions>
                <pkg name="com.example.domains" inst="false" instant-app="true"
                    suspended="true" enabled="2" first-install-time="2a"/>
            </package-restrictions>"#
                .as_slice(),
        )
        .unwrap();
        users.insert(10, user_ten);
        PackageManagerNativeService::new(
            PackageSnapshot::with_settings(packages, settings, FeatureRegistry::default())
                .with_runtime_state(users, UidOwnerRegistry::default())
                .with_visibility_policy(manifests, apps_filter, Default::default()),
        )
        .snapshot_authority()
    }

    #[test]
    fn verifier_versions_apply_permission_and_same_package_rule() {
        let authority = authority(true);
        let permissions = Arc::new(FakePermissionSource::default());
        permissions.grant(10_011, INTENT_FILTER_VERIFICATION_AGENT);
        permissions.grant(10_012, DOMAIN_VERIFICATION_AGENT);
        let source = authority.domain_verification_effects_source(
            permissions,
            Arc::new(FakeTimeoutSource(Ok(Some("10000".to_owned())))),
        );

        assert_eq!(source.verifier_versions().unwrap(), (false, true));
        let verifiers = source.verifier_snapshot().unwrap();
        assert_eq!(verifiers.v1(), None);
        assert_eq!(
            verifiers
                .v2()
                .map(PackageDomainVerificationVerifier::package_name),
            Some("com.example.v2")
        );
    }

    #[test]
    fn approved_verifier_uses_raw_caller_uid_and_caller_user_install_state() {
        let permissions = Arc::new(FakePermissionSource::default());
        permissions.grant(10_013, INTENT_FILTER_VERIFICATION_AGENT);
        permissions.grant(10_013, DOMAIN_VERIFICATION_AGENT);
        let permissions: Arc<dyn PackageDomainVerificationPermissionSource> = permissions;
        let source = authority(true).domain_verification_effects_source(
            Arc::clone(&permissions),
            Arc::new(FakeTimeoutSource(Ok(None))),
        );

        assert!(source.is_approved_verifier(10_013).unwrap());
        assert!(source.is_approved_verifier(1_010_013).unwrap());
        assert!(!source.is_approved_verifier(1_110_013).unwrap());
        assert!(source.is_approved_verifier(-1).is_err());

        let uninstalled = authority(false)
            .domain_verification_effects_source(permissions, Arc::new(FakeTimeoutSource(Ok(None))));
        assert!(!uninstalled.is_approved_verifier(1_010_013).unwrap());
    }

    #[test]
    fn unavailable_permission_authority_is_not_converted_to_a_verifier_answer() {
        let source = authority(true).domain_verification_effects_source(
            Arc::new(FailingPermissionSource),
            Arc::new(FakeTimeoutSource(Ok(None))),
        );

        assert!(source.verifier_versions().is_err());
        assert!(source.is_approved_verifier(10_011).is_err());
    }

    #[test]
    fn filter_app_access_keeps_filter_uninstalled_and_target_user_semantics() {
        let permissions = Arc::new(FakePermissionSource::default());
        let source = authority(false)
            .domain_verification_effects_source(permissions, Arc::new(FakeTimeoutSource(Ok(None))));

        // The regular app's target package is not installed for user 10, while system bypasses
        // the uninstalled filter exactly as `Computer.filterAppAccess(..., true)` does.
        assert!(source
            .filter_app_access("com.example.both", 10_013, 10)
            .unwrap());
        assert!(!source
            .filter_app_access("com.example.both", SYSTEM_UID, 10)
            .unwrap());
        assert!(source
            .filter_app_access("com.example.both", 10_013, -1)
            .is_err());
    }

    #[test]
    fn timeout_uses_live_settings_value_and_aosp_minimum() {
        let authority = authority(true);
        let permission = Arc::new(FakePermissionSource::default());
        let permission: Arc<dyn PackageDomainVerificationPermissionSource> = permission;

        let absent = authority.domain_verification_effects_source(
            Arc::clone(&permission),
            Arc::new(FakeTimeoutSource(Ok(None))),
        );
        assert_eq!(
            absent.verification_broadcast_timeout_millis().unwrap(),
            10_000
        );

        let too_small = authority.domain_verification_effects_source(
            Arc::clone(&permission),
            Arc::new(FakeTimeoutSource(Ok(Some("1".to_owned())))),
        );
        assert_eq!(
            too_small.verification_broadcast_timeout_millis().unwrap(),
            10_000
        );

        let larger = authority.domain_verification_effects_source(
            permission,
            Arc::new(FakeTimeoutSource(Ok(Some("20000".to_owned())))),
        );
        assert_eq!(
            larger.verification_broadcast_timeout_millis().unwrap(),
            20_000
        );

        let malformed = authority.domain_verification_effects_source(
            Arc::new(FakePermissionSource::default()),
            Arc::new(FakeTimeoutSource(Ok(Some("not-a-long".to_owned())))),
        );
        assert_eq!(
            malformed.verification_broadcast_timeout_millis().unwrap(),
            10_000
        );

        let failed = authority.domain_verification_effects_source(
            Arc::new(FakePermissionSource::default()),
            Arc::new(FakeTimeoutSource(Err(
                "Settings.Global unavailable".to_owned()
            ))),
        );
        assert_eq!(
            failed.verification_broadcast_timeout_millis(),
            Err("Settings.Global unavailable".to_owned())
        );
    }

    #[test]
    fn package_facts_are_one_snapshot_of_only_package_owned_domain_inputs() {
        let facts = facts_authority()
            .domain_verification_package_facts("com.example.domains")
            .unwrap();

        assert_eq!(facts.package_name(), "com.example.domains");
        assert_eq!(
            facts.domain_set_id(),
            "00000000-0000-4000-8000-000000000021"
        );
        assert_eq!(
            facts.signature_sha256(),
            Some("BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD")
        );
        assert!(facts.system_package());

        let filters = facts.intent_filters();
        assert_eq!(filters.len(), 2);
        assert!(filters[0].auto_verify());
        assert!(filters[0].has_default_category());
        assert!(filters[0].handles_web_uris());
        assert!(filters[0].handles_auto_verify_web_uris());
        assert_eq!(filters[0].hosts(), ["example.com"]);
        assert!(filters[1].handles_web_uris());
        assert!(!filters[1].handles_auto_verify_web_uris());
        assert_eq!(filters[1].hosts(), ["example.com", "*.example.com"]);

        assert_eq!(facts.user_states().len(), 2);
        assert_eq!(facts.user_states()[0].user_id(), 0);
        assert!(facts.user_states()[0].installed());
        assert!(facts.user_states()[0].enabled());
        let user_ten = &facts.user_states()[1];
        assert_eq!(user_ten.user_id(), 10);
        assert!(!user_ten.installed());
        assert!(!user_ten.enabled());
        assert!(user_ten.suspended());
        assert!(user_ten.instant_app());
        assert_eq!(user_ten.first_install_time_millis(), 0x2a);
    }
}

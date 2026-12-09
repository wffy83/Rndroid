// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Serialized DomainVerification runtime, verifier proxy, Shell, and injection boundaries.

use super::{collector::DomainVerificationCollector, error::DomainVerificationError};
use super::persistence::{
    DomainVerificationSettingsAttachment, DomainVerificationSettingsCodec,
    DomainVerificationSettingsFragments,
};
use super::state::{
    DomainAuthority, LegacyState, PackageFacts, APPROVAL_DISABLED, APPROVAL_INSTANT_APP, APPROVAL_LEGACY_ALWAYS,
    APPROVAL_LEGACY_ASK, APPROVAL_NONE, APPROVAL_NOT_INSTALLED, APPROVAL_SELECTION,
    APPROVAL_UNDECLARED, APPROVAL_UNVERIFIED, APPROVAL_VERIFIED, STATE_APPROVED, STATE_DENIED,
    STATE_FIRST_VERIFIER_DEFINED, STATE_LEGACY_FAILURE, STATE_MIGRATED, STATE_NO_RESPONSE,
    STATE_RESTORED, STATE_SUCCESS, STATE_SYS_CONFIG, STATUS_OK,
};
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_monitor_client::{Guard as MonitorGuard, Monitor};
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainCandidate::NativeDomainCandidate;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainIntentFilter::NativeDomainIntentFilter;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainOwner::NativeDomainOwner;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainPackage::NativeDomainPackage;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainPackageUserState::NativeDomainPackageUserState;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainVerificationInfo::NativeDomainVerificationInfo;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainVerificationUserState::NativeDomainVerificationUserState;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeShellResult::NativeShellResult;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub const PHASE_ACTIVITY_MANAGER_READY: i32 = 550;
pub const PHASE_BOOT_COMPLETED: i32 = 1_000;

/// `DomainVerificationCollector.RESTRICT_DOMAINS`.
pub const RESTRICT_DOMAINS_CHANGE_ID: i64 = super::collector::RESTRICT_DOMAINS;
/// `DomainVerificationService.SETTINGS_API_V2`.
pub const SETTINGS_API_V2_CHANGE_ID: i64 = 178_111_421;

/// Exact Android broadcast action selected by the legacy verifier proxy.
pub const ACTION_INTENT_FILTER_NEEDS_VERIFICATION: &str =
    "android.intent.action.INTENT_FILTER_NEEDS_VERIFICATION";
/// Exact Android broadcast action selected by the modern verifier proxy.
pub const ACTION_DOMAINS_NEED_VERIFICATION: &str =
    "android.intent.action.DOMAINS_NEED_VERIFICATION";
/// V1 codec schema: legacy verification token extra.
const EXTRA_INTENT_FILTER_VERIFICATION_ID: &str =
    "android.content.pm.extra.INTENT_FILTER_VERIFICATION_ID";
/// V1 codec schema: legacy URI-scheme extra.
const EXTRA_INTENT_FILTER_VERIFICATION_URI_SCHEME: &str =
    "android.content.pm.extra.INTENT_FILTER_VERIFICATION_URI_SCHEME";
/// V1 codec schema: legacy host-list extra.
const EXTRA_INTENT_FILTER_VERIFICATION_HOSTS: &str =
    "android.content.pm.extra.INTENT_FILTER_VERIFICATION_HOSTS";
/// V1 codec schema: legacy target-package extra.
const EXTRA_INTENT_FILTER_VERIFICATION_PACKAGE_NAME: &str =
    "android.content.pm.extra.INTENT_FILTER_VERIFICATION_PACKAGE_NAME";
/// V2 codec schema: `DomainVerificationRequest` extra.
const EXTRA_VERIFICATION_REQUEST: &str =
    "android.content.pm.verify.domain.extra.VERIFICATION_REQUEST";
pub const FLAG_RECEIVER_FOREGROUND: u32 = 0x1000_0000;
pub const USER_SYSTEM: i32 = 0;
/// `Process.myUid()` for the DomainVerification service's system_server process.
pub const DOMAIN_VERIFICATION_SYSTEM_UID: i32 = 1_000;
pub const TEMPORARY_ALLOWLIST_TYPE_FOREGROUND_SERVICE_ALLOWED: i32 = 0;
pub const REASON_DOMAIN_VERIFICATION_V1: i32 = 307;
pub const REASON_DOMAIN_VERIFICATION_V2: i32 = 308;

/// Package-owned parsed activity-filter facts needed by the Domain collector. This is an
/// ephemeral projection: it is obtained on the Domain owner queue for each Package lifecycle
/// transition and is never retained by the adapter that produced it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DomainVerificationPackageIntentFilter {
    pub auto_verify: bool,
    pub has_default_category: bool,
    pub handles_web_uris: bool,
    pub handles_auto_verify_web_uris: bool,
    pub hosts: Vec<String>,
}

/// Package-owned per-user package state needed by approval-level calculation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DomainVerificationPackageUserState {
    pub user_id: i32,
    pub installed: bool,
    pub enabled: bool,
    pub suspended: bool,
    pub instant_app: bool,
    pub first_install_time_millis: i64,
}

/// One fresh, Package-authoritative input used to create a `NativeDomainPackage`.
///
/// The domain-set ID must already have been allocated by
/// `NativeDomainVerificationPackageAdapter::generate_domain_set_id`; Domain never invents a
/// second UUID in this conversion path. SystemConfig, PlatformCompat, and legacy fields are
/// deliberately absent because their authorities are queried separately at execution time.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DomainVerificationPackageProjection {
    pub package_name: String,
    pub domain_set_id: String,
    pub signature_sha256: Option<String>,
    pub system_package: bool,
    pub intent_filters: Vec<DomainVerificationPackageIntentFilter>,
    pub user_states: Vec<DomainVerificationPackageUserState>,
}

impl DomainVerificationPackageProjection {
    pub fn validate(&self, requested_package_name: &str) -> Result<(), String> {
        if requested_package_name.is_empty() {
            return Err("DomainVerification cannot project an empty Package name".to_owned());
        }
        if self.package_name != requested_package_name {
            return Err(format!(
                "DomainVerification Package projection name mismatch: requested {requested_package_name:?}, received {:?}",
                self.package_name
            ));
        }
        uuid::Uuid::parse_str(&self.domain_set_id)
            .map_err(|error| format!("invalid Package domain-set UUID: {error}"))?;
        Ok(())
    }
}

/// Package-authoritative parsed facts for one side of an install or update transaction.
///
/// Unlike [`DomainVerificationPackageProjection`]'s live-query use, this value describes the
/// exact reconciled generation that Package is about to commit. The target SDK is required so
/// PlatformCompat can evaluate API-34's mock-`ApplicationInfo` gates without querying the old
/// live Package generation. The version is carried as Package's generation identity; Domain does
/// not impose an update direction because Android permits authorized downgrade installs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DomainVerificationParsedPackageInstallFacts {
    pub projection: DomainVerificationPackageProjection,
    pub version_code: i64,
    pub target_sdk_version: i32,
}

impl DomainVerificationParsedPackageInstallFacts {
    fn validate(&self) -> Result<(), String> {
        self.projection.validate(&self.projection.package_name)?;
        if self.version_code < 0 {
            return Err(format!(
                "DomainVerification Package {:?} has negative version code {}",
                self.projection.package_name, self.version_code
            ));
        }
        if self.target_sdk_version < 0 {
            return Err(format!(
                "DomainVerification Package {:?} has negative target SDK {}",
                self.projection.package_name, self.target_sdk_version
            ));
        }
        if !matches!(
            self.projection.signature_sha256.as_deref(),
            Some(signature) if !signature.is_empty()
        ) {
            return Err(format!(
                "DomainVerification Package {:?} is missing its reconciled signing digest",
                self.projection.package_name
            ));
        }
        Ok(())
    }
}

/// One Package install participant transition in an outer atomic install batch.
///
/// Package owns deciding whether reconciliation is a new install or update and owns signing
/// lineage/version acceptance. Domain requires the old parsed generation on update so a stale or
/// incomplete Package transaction fails before fragment serialization. Backup restore and legacy
/// migration remain Domain-owned parts of `NewPackage`; they are not separate Package modes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DomainVerificationPackageInstallOperation {
    NewPackage {
        new_package: DomainVerificationParsedPackageInstallFacts,
    },
    UpdatePackage {
        old_package: DomainVerificationParsedPackageInstallFacts,
        new_package: DomainVerificationParsedPackageInstallFacts,
    },
}

/// An explicit Package-resolved verification receiver component. It is carried unchanged to D03;
/// the broadcast owner must not resolve, replace, or infer this component.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DomainVerificationVerifierComponent {
    package_name: String,
    class_name: String,
}

impl DomainVerificationVerifierComponent {
    pub fn new(package_name: String, class_name: String) -> Result<Self, String> {
        if package_name.is_empty() || class_name.is_empty() {
            return Err("DomainVerification verifier component cannot be empty".to_owned());
        }
        Ok(Self {
            package_name,
            class_name,
        })
    }

    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    pub fn class_name(&self) -> &str {
        &self.class_name
    }
}

/// Fresh Package-selected V1/V2 proxy components after `makeProxy`'s same-package rule.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DomainVerificationVerifierSnapshot {
    pub v1: Option<DomainVerificationVerifierComponent>,
    pub v2: Option<DomainVerificationVerifierComponent>,
}

impl DomainVerificationVerifierSnapshot {
    pub fn has_real_verifier(&self) -> bool {
        self.v1.is_some() || self.v2.is_some()
    }

    /// Validates the result after Package applies
    /// `DomainVerificationProxy.makeProxy()`'s same-package rule.  Domain deliberately does not
    /// repair a bad Package projection by choosing one receiver itself: doing so would create a
    /// second proxy-selection authority.  A mismatched projection therefore suppresses work.
    pub fn validate(&self) -> Result<(), String> {
        if let (Some(v1), Some(v2)) = (&self.v1, &self.v2) {
            if v1.package_name() != v2.package_name() {
                return Err(format!(
                    "Package returned V1 verifier package {:?} alongside distinct V2 verifier package {:?}",
                    v1.package_name(),
                    v2.package_name()
                ));
            }
        }
        Ok(())
    }
}

/// Name-only non-settings handoff from Package's lifecycle owner. These events resolve fresh
/// Package state on the existing PackageManager handler. Runtime add/update/removal values
/// remain solely as fail-closed compatibility inputs for stale adapters.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DomainVerificationPackageLifecycleEvent {
    /// Retained as an explicit rejected input so an old Integration adapter fails closed at
    /// queue acceptance. Runtime install must use the synchronous Package settings transaction.
    PackageAdded {
        package_name: String,
    },
    /// Retained as an explicit rejected input so an old Integration adapter fails closed at
    /// queue acceptance. Runtime update must use the synchronous Package settings transaction.
    PackageUpdated {
        package_name: String,
    },
    /// Retained as an explicit rejected input so an old Integration adapter fails closed at
    /// queue acceptance. Full removal must use the synchronous Package settings transaction API.
    PackageRemoved {
        package_name: String,
    },
    PackageDataCleared {
        package_name: String,
        user_id: i32,
    },
}

/// Serializes Domain-owned mutations against one in-flight Package settings transaction.
///
/// Package commits the returned fragment bytes before acknowledging the matching live mutation.
/// Letting a Binder or lifecycle mutation change Domain state in between those two steps would
/// make the committed `packages.xml` section older than the subsequently acknowledged authority.
/// This owner-local gate makes that window explicit: mutations fail closed until Package either
/// acknowledges the token or drops it after its outer commit fails.  It is not a Package lock,
/// queue, or persistence authority.
#[derive(Debug, Default)]
struct PreparedPackageSettingsTransactions {
    state: Mutex<PreparedPackageSettingsTransactionState>,
}

#[derive(Debug, Default)]
struct PreparedPackageSettingsTransactionState {
    next_id: u64,
    active_id: Option<u64>,
}

impl PreparedPackageSettingsTransactions {
    fn mutation_guard(
        &self,
        operation: &str,
    ) -> Result<MutexGuard<'_, PreparedPackageSettingsTransactionState>, String> {
        let guard = self.lock();
        if let Some(id) = guard.active_id {
            return Err(format!(
                "DomainVerification {operation} is gated by pending Package settings transaction {id}"
            ));
        }
        Ok(guard)
    }

    fn begin(
        self: &Arc<Self>,
        operation: &str,
    ) -> Result<PreparedPackageSettingsTransaction, String> {
        let mut state = self.lock();
        if let Some(id) = state.active_id {
            return Err(format!(
                "DomainVerification {operation} is gated by pending Package settings transaction {id}"
            ));
        }
        let id = state.next_id;
        state.next_id = state.next_id.checked_add(1).ok_or_else(|| {
            "DomainVerification Package settings transaction ID overflow".to_owned()
        })?;
        state.active_id = Some(id);
        Ok(PreparedPackageSettingsTransaction {
            transactions: self.clone(),
            id,
            released: false,
        })
    }

    fn lock(&self) -> MutexGuard<'_, PreparedPackageSettingsTransactionState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// RAII half of one prepared Package settings participant transaction.
///
/// Dropping this value is the explicit failed-outer-commit path.  It reopens Domain mutations
/// without touching live state, exactly as dropping the enclosing opaque Package token does.
#[derive(Debug)]
struct PreparedPackageSettingsTransaction {
    transactions: Arc<PreparedPackageSettingsTransactions>,
    id: u64,
    released: bool,
}

impl PreparedPackageSettingsTransaction {
    fn ensure_active(&self) -> Result<(), String> {
        if self.transactions.lock().active_id == Some(self.id) {
            Ok(())
        } else {
            Err(format!(
                "DomainVerification Package settings transaction {} is no longer active",
                self.id
            ))
        }
    }

    fn finish(&mut self) -> Result<(), String> {
        let mut state = self.transactions.lock();
        if state.active_id != Some(self.id) {
            return Err(format!(
                "DomainVerification Package settings transaction {} is no longer active",
                self.id
            ));
        }
        state.active_id = None;
        self.released = true;
        Ok(())
    }
}

impl Drop for PreparedPackageSettingsTransaction {
    fn drop(&mut self) {
        if self.released {
            return;
        }
        let mut state = self.transactions.lock();
        if state.active_id == Some(self.id) {
            state.active_id = None;
        }
        self.released = true;
    }
}

/// One prepared full-Package removal from DomainVerification's `packages.xml` participant.
///
/// The fields are private so only the Domain owner can acknowledge the transition. Dropping this
/// value after Package's outer commit fails leaves the live Domain authority unchanged; consuming
/// it after a successful commit applies the matching in-memory clear.
#[derive(Debug)]
#[must_use = "Package must commit these fragments and acknowledge, or explicitly drop after commit failure"]
pub struct DomainVerificationPackageRemovalTransaction {
    package_name: String,
    settings_fragments: DomainVerificationSettingsFragments,
    settings_transaction: PreparedPackageSettingsTransaction,
}

/// Prepared DomainVerification participation in one Package install settings transaction.
///
/// The transition payload is intentionally private and short-lived. It is neither a Package
/// registry nor durable state: Package must commit [`Self::settings_fragments`] inside the same
/// outer `packages.xml` transaction, then consume this token on success. Dropping it on commit
/// failure leaves Domain live state, write scheduling, broadcasts, and V1 callback tokens intact.
#[derive(Debug)]
#[must_use = "Package must commit these fragments and acknowledge, or explicitly drop after commit failure"]
pub struct DomainVerificationPackageInstallTransaction {
    operations: Vec<PreparedPackageInstallOperation>,
    package_names: Vec<String>,
    settings_fragments: DomainVerificationSettingsFragments,
    settings_transaction: PreparedPackageSettingsTransaction,
}

impl DomainVerificationPackageInstallTransaction {
    pub fn package_names(&self) -> &[String] {
        &self.package_names
    }

    pub fn settings_fragments(&self) -> &DomainVerificationSettingsFragments {
        &self.settings_fragments
    }
}

#[derive(Debug)]
enum PreparedPackageInstallOperation {
    NewPackage(PackageFacts),
    UpdatePackage {
        old_domain_set_id: String,
        new_package: PackageFacts,
    },
}

impl DomainVerificationPackageRemovalTransaction {
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    pub fn settings_fragments(&self) -> &DomainVerificationSettingsFragments {
        &self.settings_fragments
    }
}

/// Opaque owner-specific extras transported by D03. D03 must not decode Domain state, inspect
/// package names, or synthesize extras; it only carries this byte payload to the exact component.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DomainVerificationOpaqueBroadcastPayload(Vec<u8>);

impl DomainVerificationOpaqueBroadcastPayload {
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// Exact `BroadcastOptions.setTemporaryAppAllowlist` values for one verifier request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DomainVerificationBroadcastOptions {
    pub temporary_allowlist_duration_millis: i64,
    pub temporary_allowlist_type: i32,
    pub temporary_allowlist_reason_code: i32,
    pub temporary_allowlist_reason_tag: String,
}

/// Exact `DeviceIdleInternal.addPowerSaveTempWhitelistApp` handoff for one verifier.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DomainVerificationTemporaryAllowlist {
    /// `Process.myUid()` supplied to `DeviceIdleInternal` by the system_server owner.
    pub calling_uid: i32,
    pub package_name: String,
    pub user_id: i32,
    pub duration_millis: i64,
    /// `addPowerSaveTempWhitelistApp(..., sync = true, ...)` in both API-34 proxies.
    pub sync: bool,
    pub reason_code: i32,
    pub reason_tag: String,
}

pub const DOMAIN_VERIFICATION_AGENT: &str = "android.permission.DOMAIN_VERIFICATION_AGENT";
pub const INTENT_FILTER_VERIFICATION_AGENT: &str =
    "android.permission.INTENT_FILTER_VERIFICATION_AGENT";
pub const QUERY_ALL_PACKAGES: &str = "android.permission.QUERY_ALL_PACKAGES";
pub const UPDATE_DOMAIN_VERIFICATION_USER_SELECTION: &str =
    "android.permission.UPDATE_DOMAIN_VERIFICATION_USER_SELECTION";
pub const INTERACT_ACROSS_USERS: &str = "android.permission.INTERACT_ACROSS_USERS";
pub const INTERACT_ACROSS_USERS_FULL: &str = "android.permission.INTERACT_ACROSS_USERS_FULL";
pub const SET_PREFERRED_APPLICATIONS: &str = "android.permission.SET_PREFERRED_APPLICATIONS";
pub const DUMP: &str = "android.permission.DUMP";

/// A fully composed DomainVerification broadcast. D03 receives this as a transport envelope;
/// component selection, request construction, extras encoding, and allowlist semantics all stay
/// in this owner.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationBroadcast {
    pub action: String,
    pub component: DomainVerificationVerifierComponent,
    pub payload: DomainVerificationOpaqueBroadcastPayload,
    pub user_id: i32,
    pub receiver_flags: u32,
    pub options: DomainVerificationBroadcastOptions,
}

/// One legacy `ACTION_INTENT_FILTER_NEEDS_VERIFICATION` payload. A V1 batch is allowlisted once
/// and then delivers one such payload per package, just as `DomainVerificationProxyV1` does.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LegacyVerificationRequest {
    pub verification_id: i32,
    pub package_name: String,
    pub hosts: String,
}

/// Codec for the two DomainVerification broadcast payload schemas. The byte representation is an
/// owner-local transport envelope; D03 treats it as opaque and delegates unmarshalling to the
/// domain-aware receiving side. V1 field order is exactly
/// `EXTRA_INTENT_FILTER_VERIFICATION_ID`,
/// `EXTRA_INTENT_FILTER_VERIFICATION_URI_SCHEME`,
/// `EXTRA_INTENT_FILTER_VERIFICATION_HOSTS`, and
/// `EXTRA_INTENT_FILTER_VERIFICATION_PACKAGE_NAME`; V2 is one
/// `EXTRA_VERIFICATION_REQUEST` package-name set.
pub struct DomainVerificationBroadcastPayloadCodec;

impl DomainVerificationBroadcastPayloadCodec {
    const MAGIC: [u8; 4] = *b"NDVP";
    const V1: u8 = 1;
    const V2: u8 = 2;

    pub fn encode_v1(
        request: &LegacyVerificationRequest,
    ) -> Result<DomainVerificationOpaqueBroadcastPayload, String> {
        if request.package_name.is_empty() {
            return Err(format!(
                "DomainVerification V1 {EXTRA_INTENT_FILTER_VERIFICATION_PACKAGE_NAME} requires a package name"
            ));
        }
        let mut bytes = Self::header(Self::V1);
        Self::write_i32(
            &mut bytes,
            EXTRA_INTENT_FILTER_VERIFICATION_ID,
            request.verification_id,
        )?;
        Self::write_string(
            &mut bytes,
            EXTRA_INTENT_FILTER_VERIFICATION_URI_SCHEME,
            "https",
        )?;
        Self::write_string(
            &mut bytes,
            EXTRA_INTENT_FILTER_VERIFICATION_HOSTS,
            &request.hosts,
        )?;
        Self::write_string(
            &mut bytes,
            EXTRA_INTENT_FILTER_VERIFICATION_PACKAGE_NAME,
            &request.package_name,
        )?;
        Ok(DomainVerificationOpaqueBroadcastPayload(bytes))
    }

    pub fn encode_v2(
        package_names: &[String],
    ) -> Result<DomainVerificationOpaqueBroadcastPayload, String> {
        let mut seen = BTreeSet::new();
        for package_name in package_names {
            if package_name.is_empty() {
                return Err(format!(
                    "{EXTRA_VERIFICATION_REQUEST} contains an empty package name"
                ));
            }
            if !seen.insert(package_name) {
                return Err(format!(
                    "{EXTRA_VERIFICATION_REQUEST} contains duplicate package {package_name:?}"
                ));
            }
        }
        let mut bytes = Self::header(Self::V2);
        let count = u32::try_from(package_names.len())
            .map_err(|_| format!("too many packages in {EXTRA_VERIFICATION_REQUEST}"))?;
        bytes.extend_from_slice(&count.to_le_bytes());
        for package_name in package_names {
            Self::write_string(&mut bytes, EXTRA_VERIFICATION_REQUEST, package_name)?;
        }
        Ok(DomainVerificationOpaqueBroadcastPayload(bytes))
    }

    /// Decodes the V1 owner payload after the receiver has matched
    /// `ACTION_INTENT_FILTER_NEEDS_VERIFICATION`. D03 never invokes this method.
    pub fn decode_v1(
        payload: &DomainVerificationOpaqueBroadcastPayload,
    ) -> Result<LegacyVerificationRequest, String> {
        let mut reader = PayloadReader::new(payload.bytes());
        reader.expect_header(Self::V1)?;
        let verification_id = reader.read_i32()?;
        let scheme = reader.read_string()?;
        if scheme != "https" {
            return Err(format!(
                "DomainVerification V1 extras has unsupported URI scheme {scheme:?}"
            ));
        }
        let hosts = reader.read_string()?;
        let package_name = reader.read_string()?;
        if package_name.is_empty() {
            return Err("DomainVerification V1 extras has an empty package name".to_owned());
        }
        reader.finish()?;
        Ok(LegacyVerificationRequest {
            verification_id,
            package_name,
            hosts,
        })
    }

    /// Decodes the V2 `DomainVerificationRequest` owner payload after the receiver has matched
    /// `ACTION_DOMAINS_NEED_VERIFICATION`. The returned set follows the Java request's set
    /// semantics; D03 never invokes this method.
    pub fn decode_v2(
        payload: &DomainVerificationOpaqueBroadcastPayload,
    ) -> Result<BTreeSet<String>, String> {
        let mut reader = PayloadReader::new(payload.bytes());
        reader.expect_header(Self::V2)?;
        let count = usize::try_from(reader.read_u32()?)
            .map_err(|_| "invalid DomainVerificationRequest package count".to_owned())?;
        let mut packages = BTreeSet::new();
        for _ in 0..count {
            let package_name = reader.read_string()?;
            if package_name.is_empty() {
                return Err("DomainVerificationRequest contains an empty package name".to_owned());
            }
            if !packages.insert(package_name.clone()) {
                return Err(format!(
                    "DomainVerificationRequest contains duplicate package {package_name:?}"
                ));
            }
        }
        reader.finish()?;
        Ok(packages)
    }

    fn header(version: u8) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(16);
        bytes.extend_from_slice(&Self::MAGIC);
        bytes.push(version);
        bytes
    }

    /// Writes a value in the fixed owner-local order associated with one Android extra name.
    /// Names intentionally annotate this schema without becoming wire bytes: D03 transports an
    /// opaque payload and the selected domain-aware receiver maps each ordered value back to the
    /// corresponding Android extra.
    fn write_i32(bytes: &mut Vec<u8>, extra_name: &str, value: i32) -> Result<(), String> {
        if extra_name.is_empty() {
            return Err("DomainVerification payload has an unnamed integer extra".to_owned());
        }
        bytes.extend_from_slice(&value.to_le_bytes());
        Ok(())
    }

    fn write_string(bytes: &mut Vec<u8>, extra_name: &str, value: &str) -> Result<(), String> {
        if extra_name.is_empty() {
            return Err("DomainVerification payload has an unnamed string extra".to_owned());
        }
        let length = u32::try_from(value.len())
            .map_err(|_| format!("DomainVerification {extra_name} string is too large"))?;
        bytes.extend_from_slice(&length.to_le_bytes());
        bytes.extend_from_slice(value.as_bytes());
        Ok(())
    }
}

/// Bounded reader for DomainVerification's own opaque broadcast envelope. It is deliberately
/// private to this owner: D03 transports bytes, while the selected verification receiver invokes
/// the public action-specific codec above after it has matched the action.
struct PayloadReader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> PayloadReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn expect_header(&mut self, version: u8) -> Result<(), String> {
        let magic = self.take(DomainVerificationBroadcastPayloadCodec::MAGIC.len())?;
        if magic != DomainVerificationBroadcastPayloadCodec::MAGIC {
            return Err("invalid DomainVerification broadcast payload magic".to_owned());
        }
        let received = *self
            .take(1)?
            .first()
            .expect("one byte slice unexpectedly empty");
        if received != version {
            return Err(format!(
                "unexpected DomainVerification broadcast payload version {received}"
            ));
        }
        Ok(())
    }

    fn read_i32(&mut self) -> Result<i32, String> {
        let bytes: [u8; 4] = self
            .take(4)?
            .try_into()
            .map_err(|_| "invalid DomainVerification i32 payload".to_owned())?;
        Ok(i32::from_le_bytes(bytes))
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        let bytes: [u8; 4] = self
            .take(4)?
            .try_into()
            .map_err(|_| "invalid DomainVerification u32 payload".to_owned())?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn read_string(&mut self) -> Result<String, String> {
        let length = usize::try_from(self.read_u32()?)
            .map_err(|_| "invalid DomainVerification string length".to_owned())?;
        let bytes = self.take(length)?;
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| "DomainVerification broadcast payload has non-UTF-8 string".to_owned())
    }

    fn take(&mut self, length: usize) -> Result<&'a [u8], String> {
        let end = self
            .position
            .checked_add(length)
            .ok_or_else(|| "DomainVerification broadcast payload length overflow".to_owned())?;
        let bytes = self
            .bytes
            .get(self.position..end)
            .ok_or_else(|| "truncated DomainVerification broadcast payload".to_owned())?;
        self.position = end;
        Ok(bytes)
    }

    fn finish(&self) -> Result<(), String> {
        if self.position == self.bytes.len() {
            Ok(())
        } else {
            Err("DomainVerification broadcast payload has trailing bytes".to_owned())
        }
    }
}

impl VerificationBroadcast {
    fn v1(
        component: DomainVerificationVerifierComponent,
        request: LegacyVerificationRequest,
        options: DomainVerificationBroadcastOptions,
    ) -> Result<Self, String> {
        Ok(Self {
            action: ACTION_INTENT_FILTER_NEEDS_VERIFICATION.to_owned(),
            component,
            payload: DomainVerificationBroadcastPayloadCodec::encode_v1(&request)?,
            user_id: USER_SYSTEM,
            receiver_flags: FLAG_RECEIVER_FOREGROUND,
            options,
        })
    }

    fn v2(
        component: DomainVerificationVerifierComponent,
        package_names: &[String],
        options: DomainVerificationBroadcastOptions,
    ) -> Result<Self, String> {
        Ok(Self {
            action: ACTION_DOMAINS_NEED_VERIFICATION.to_owned(),
            component,
            payload: DomainVerificationBroadcastPayloadCodec::encode_v2(package_names)?,
            user_id: USER_SYSTEM,
            receiver_flags: FLAG_RECEIVER_FOREGROUND,
            options,
        })
    }
}

fn broadcast_options(
    temporary_allowlist_duration_millis: i64,
    reason_code: i32,
) -> DomainVerificationBroadcastOptions {
    DomainVerificationBroadcastOptions {
        temporary_allowlist_duration_millis,
        temporary_allowlist_type: TEMPORARY_ALLOWLIST_TYPE_FOREGROUND_SERVICE_ALLOWED,
        temporary_allowlist_reason_code: reason_code,
        // `BroadcastOptions.setTemporaryAppAllowlist(..., "")` uses an empty reason tag while
        // DeviceIdle's separate API receives the human-readable tag below.
        temporary_allowlist_reason_tag: String::new(),
    }
}

fn temporary_allowlist(
    component: &DomainVerificationVerifierComponent,
    duration_millis: i64,
    reason_code: i32,
) -> DomainVerificationTemporaryAllowlist {
    DomainVerificationTemporaryAllowlist {
        calling_uid: DOMAIN_VERIFICATION_SYSTEM_UID,
        package_name: component.package_name().to_owned(),
        user_id: USER_SYSTEM,
        duration_millis,
        sync: true,
        reason_code,
        reason_tag: "domain verification agent".to_owned(),
    }
}

/// Fallible work on the existing Package Handler; failures leave the current dispatch.
pub type DomainVerificationTask = Box<dyn FnOnce() -> Result<(), Box<dyn std::error::Error + Send + Sync>> + Send>;

pub trait DomainVerificationScheduler: Send + Sync {
    /// Posts to the existing serialized PackageManager handler. Implementations must preserve
    /// posting order and execute no task concurrently with another task from this owner; this
    /// owner creates no replacement thread or Looper.
    fn post(&self, task: DomainVerificationTask) -> Result<(), String>;
}

/// Runtime-private aggregate of the owner-specific production adapters.
///
/// [`crate::system_server`] is the only production construction path.  Keeping this aggregate
/// crate-private prevents a host from replacing Package, Permission, User, or ActivityManager
/// with one broad catch-all dependency.
pub(crate) trait DomainVerificationEffects: Send + Sync {
    /// Reads one current Package projection at operation execution. Lifecycle work calls this on
    /// the PackageManager handler; other Domain operations take the projection before locking
    /// Domain state. The projection must not be cached by this adapter or host.
    fn package_projection(
        &self,
        package_name: &str,
    ) -> Result<DomainVerificationPackageProjection, String>;
    /// Reads `SystemConfig.getLinkedApps()` for this exact package at lifecycle execution time.
    fn is_linked_system_app(&self, package_name: &str) -> Result<bool, String>;
    /// Reads one per-package PlatformCompat change gate at lifecycle execution time.
    fn is_compat_change_enabled(&self, package_name: &str, change_id: i64) -> Result<bool, String>;
    /// Evaluates a gate against Package's incoming parsed generation. API-34 deliberately builds
    /// a mock `ApplicationInfo(packageName, targetSdkVersion)` during install because asking
    /// PlatformCompat by package name would resolve the old live generation or deadlock on the
    /// Package settings lock.
    fn is_compat_change_enabled_for_parsed_package(
        &self,
        package_name: &str,
        target_sdk_version: i32,
        change_id: i64,
    ) -> Result<bool, String>;
    /// Uses the Permission authority with the supplied Binder caller identity.
    fn has_permission(&self, uid: i32, pid: i32, permission: &str) -> Result<bool, String>;
    /// Tests the currently selected V1/V2 verifier package, not merely possession of a permission.
    fn is_approved_verifier(&self, uid: i32) -> Result<bool, String>;
    /// Uses the Package visibility authority; true means the package must appear unavailable.
    fn filter_app_access(&self, package_name: &str, uid: i32, user_id: i32)
        -> Result<bool, String>;
    fn user_exists(&self, user_id: i32) -> Result<bool, String>;
    fn all_user_ids(&self) -> Result<Vec<i32>, String>;
    /// Returns exact current V1/V2 verifier components after Package's `makeProxy` same-package
    /// rule. The result is read again for every handler broadcast rather than retained as a proxy
    /// or receiver cache.
    fn verifier_snapshot(&self) -> Result<DomainVerificationVerifierSnapshot, String>;
    /// Reads the live Settings.Global verification timeout. A failure must suppress the broadcast
    /// rather than substituting an owner-local timeout.
    fn verification_broadcast_timeout_millis(&self) -> Result<i64, String>;
    /// Invokes D06's one real DeviceIdle temporary-allowlist effect. It is called with cleared
    /// Binder identity on the existing Package handler before the corresponding D03 broadcast.
    fn add_temporary_allowlist(
        &self,
        request: DomainVerificationTemporaryAllowlist,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;
    /// Invokes D03 with an already-composed, opaque Domain broadcast envelope. D03 only carries
    /// its component, byte payload, flags, user, and options; it does not parse Domain state.
    fn send_verification_broadcast(&self, request: VerificationBroadcast) -> Result<(), String>;
    /// Delegates exactly to ActivityManager.handleIncomingUser for shell's user grammar.
    fn translate_shell_user(
        &self,
        calling_uid: i32,
        calling_pid: i32,
        requested_user_id: i32,
        allow_all: bool,
        operation: &str,
    ) -> Result<i32, String>;
    fn diagnostic(&self, message: &str);
}

#[derive(Clone, Debug)]
struct LegacyRequest {
    domain_set_id: String,
    package_name: String,
}

#[derive(Default)]
struct LegacyRequests {
    next_token: i32,
    requests: BTreeMap<i32, LegacyRequest>,
}

#[derive(Default)]
struct PackageSettingsConnection {
    attachment: Option<Arc<dyn DomainVerificationSettingsAttachment>>,
}

struct AuthorityGuard<'a> {
    // Field order retires the short data borrow before either original Android monitor.
    fields: MutexGuard<'a, DomainAuthority>,
    _legacy: Option<MonitorGuard<'a>>,
    _service: Option<MonitorGuard<'a>>,
}
impl std::ops::Deref for AuthorityGuard<'_> {
    type Target = DomainAuthority;
    fn deref(&self) -> &DomainAuthority { &self.fields }
}
impl std::ops::DerefMut for AuthorityGuard<'_> {
    fn deref_mut(&mut self) -> &mut DomainAuthority { &mut self.fields }
}

pub(crate) struct DomainVerificationRuntime {
    // Original Service.mLock and LegacySettings.mLock. The Mutex below is only the short
    // Rust field borrow; neither parsing nor a callback is performed while it is held.
    service_monitor: Monitor,
    legacy_monitor: Monitor,
    authority: Mutex<DomainAuthority>,
    // Same Collector / shared ownership with state/settings/debug / original V1 outside mLock / service exit.
    collector: Arc<DomainVerificationCollector>,
    package_settings: Mutex<PackageSettingsConnection>,
    prepared_package_settings_transactions: Arc<PreparedPackageSettingsTransactions>,
    scheduler: Arc<dyn DomainVerificationScheduler>,
    effects: Arc<dyn DomainVerificationEffects>,
    legacy_requests: Mutex<LegacyRequests>,
    // The exact owner-local equivalent of `DomainVerificationService.mProxy instanceof
    // DomainVerificationProxyUnavailable`, refreshed only by Package's setProxy edge.
    has_real_verifier: AtomicBool,
    can_send_broadcasts: AtomicBool,
}

impl DomainVerificationRuntime {
    /// Creates the AOSP `onStart()` state: the Binder authority exists before Package has parsed
    /// `packages.xml` or attached its `DomainVerificationConnection` write edge.
    pub(crate) fn new_unattached(
        scheduler: Arc<dyn DomainVerificationScheduler>,
        effects: Arc<dyn DomainVerificationEffects>,
    ) -> Result<Arc<Self>, native_framework::native_handler_runtime::CallbackFailure> {
        let collector = Arc::new(DomainVerificationCollector::new()?);
        Ok(Arc::new(Self {
            service_monitor: Monitor::new(),
            legacy_monitor: Monitor::new(),
            authority: Mutex::new(DomainAuthority::new(collector.clone())),
            collector,
            package_settings: Mutex::new(PackageSettingsConnection::default()),
            prepared_package_settings_transactions: Arc::new(
                PreparedPackageSettingsTransactions::default(),
            ),
            scheduler,
            effects,
            legacy_requests: Mutex::new(LegacyRequests::default()),
            has_real_verifier: AtomicBool::new(false),
            can_send_broadcasts: AtomicBool::new(false),
        }))
    }

    /// Replays one completed settings section without discarding a previous candidate's
    /// already-published Domain state. Package retains the original startup locks.
    pub(crate) fn restore_package_settings(
        &self,
        state: super::state::PersistedDomainState,
    ) -> Result<(), String> {
        self.check_package_settings_read()?;
        self.authority_with_legacy().read_package_settings(state);
        Ok(())
    }

    pub(crate) fn check_package_settings_read(&self) -> Result<(), String> {
        if self.settings_connection().attachment.is_some() {
            return Err(
                "DomainVerification Package settings were restored after the Package write attachment"
                    .to_owned(),
            );
        }
        Ok(())
    }

    pub(crate) fn read_legacy_user_states(&self, package_name: Option<String>,
        user_state: Option<(i32, i32)>) -> Result<(), String> {
        self.check_package_settings_read()?;
        self.legacy_authority().read_legacy_user_state(package_name, user_state);
        Ok(())
    }

    /// Records the legacy `IntentFilterVerificationInfo` status read by Package's existing outer
    /// `packages.xml` parser. This is a parser-time Domain state handoff, not a live Package fact
    /// and not a second persistence authority. It may arrive before or after the sibling-fragment
    /// replay, but never after the real Package write attachment.
    pub(crate) fn record_legacy_verification_status(
        &self,
        package_name: String,
        status: i32,
    ) -> Result<(), String> {
        if package_name.is_empty() {
            return Err("DomainVerification legacy package name cannot be empty".to_owned());
        }
        self.check_package_settings_read()?;
        self.legacy_authority().set_legacy_verification_status(package_name, status);
        Ok(())
    }

    /// One-shot post-parse handoff of Package's real `scheduleWriteSettings()` edge.
    pub(crate) fn attach_package_settings_attachment(
        &self,
        attachment: Arc<dyn DomainVerificationSettingsAttachment>,
    ) -> Result<(), String> {
        let mut package_settings = self.settings_connection();
        if package_settings.attachment.is_some() {
            return Err(
                "DomainVerification Package settings write attachment was installed more than once"
                    .to_owned(),
            );
        }
        package_settings.attachment = Some(attachment);
        Ok(())
    }

    pub(crate) fn package_settings_state(
        &self,
    ) -> Result<super::state::PersistedDomainState, String> {
        Ok(self.authority_with_legacy().persisted())
    }

    pub(crate) fn settings_read_scope(&self) -> MonitorGuard<'_> {
        self.service_monitor.enter()
    }

    pub(crate) fn legacy_read_scope(&self) -> MonitorGuard<'_> {
        self.legacy_monitor.enter()
    }

    fn authority(&self) -> AuthorityGuard<'_> {
        let service = Some(self.service_monitor.enter());
        self.authority_fields(service, None)
    }

    fn legacy_authority(&self) -> AuthorityGuard<'_> {
        let legacy = Some(self.legacy_monitor.enter());
        self.authority_fields(None, legacy)
    }

    fn authority_with_legacy(&self) -> AuthorityGuard<'_> {
        let service = Some(self.service_monitor.enter());
        let legacy = Some(self.legacy_monitor.enter());
        self.authority_fields(service, legacy)
    }

    fn authority_fields<'a>(&'a self, service: Option<MonitorGuard<'a>>,
        legacy: Option<MonitorGuard<'a>>) -> AuthorityGuard<'a> {
        AuthorityGuard {
            fields: self.authority.lock().unwrap_or_else(|poisoned| poisoned.into_inner()),
            _legacy: legacy, _service: service,
        }
    }

    fn requests(&self) -> MutexGuard<'_, LegacyRequests> {
        self.legacy_requests
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn settings_connection(&self) -> MutexGuard<'_, PackageSettingsConnection> {
        self.package_settings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Prevents a normal Domain mutation from interleaving with Package's prepared outer
    /// settings commit. The returned owner-local guard is held only while Domain state changes;
    /// callers must acquire Package/User/Compat projections before this edge to preserve the
    /// existing Package-to-Domain lock order.
    fn package_settings_mutation_guard(
        &self,
        operation: &str,
    ) -> Result<MutexGuard<'_, PreparedPackageSettingsTransactionState>, String> {
        match self
            .prepared_package_settings_transactions
            .mutation_guard(operation)
        {
            Ok(guard) => Ok(guard),
            Err(error) => {
                self.effects.diagnostic(&error);
                Err(error)
            }
        }
    }

    /// Begins the owner-local fail-closed window held by one opaque Package transaction token.
    /// Package holds its own mutation lock around the outer persistence commit; this gate has no
    /// Package state and only prevents independent Domain mutations from making that fragment
    /// stale before acknowledgement.
    fn begin_package_settings_transaction(
        &self,
        operation: &str,
    ) -> Result<PreparedPackageSettingsTransaction, String> {
        match self.prepared_package_settings_transactions.begin(operation) {
            Ok(transaction) => Ok(transaction),
            Err(error) => {
                self.effects.diagnostic(&error);
                Err(error)
            }
        }
    }

    fn require_settings_attachment(
        &self,
        operation: &str,
    ) -> Result<Arc<dyn DomainVerificationSettingsAttachment>, String> {
        let attachment = self.settings_connection().attachment.clone();
        attachment.ok_or_else(|| {
            let message = format!(
                "DomainVerification {operation} before Package Settings attachment is ready"
            );
            self.effects.diagnostic(&message);
            message
        })
    }

    fn persist(&self, attachment: &Arc<dyn DomainVerificationSettingsAttachment>) {
        if let Err(error) = attachment.schedule_write_settings() {
            self.effects.diagnostic(&format!(
                "schedule Package domain verification settings: {error}"
            ));
        }
    }

    pub fn package_for_id(&self, domain_set_id: &str) -> Option<String> {
        self.authority()
            .state_by_id(domain_set_id)
            .map(|state| state.package_name.clone())
    }

    pub fn query_valid_packages(&self) -> Vec<String> {
        self.authority().query_valid_packages()
    }

    pub fn info(&self, package_name: &str) -> Result<Option<NativeDomainVerificationInfo>, DomainVerificationError> {
        let projection = self.fresh_package_projection(package_name)?;
        if self.authority().state(package_name).is_none() {
            return Ok(None);
        }
        let facts =
            PackageFacts::from_aidl(&self.compose_live_package_from_projection(projection)?)?;
        // API 34 distinguishes an installed Package with no attached Domain state (nullable
        // result) from an unavailable Package projection (error). Do not turn the former into
        // a NameNotFound-style failure merely because boot/install attachment has not happened.
        self.authority().info(package_name, &facts)
    }

    pub fn user_info(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<Option<NativeDomainVerificationUserState>, DomainVerificationError> {
        let projection = self.fresh_package_projection(package_name)?;
        if self.authority().state(package_name).is_none() {
            return Ok(None);
        }
        let facts =
            PackageFacts::from_aidl(&self.compose_live_package_from_projection(projection)?)?;
        // Match `getDomainVerificationUserState()`: an existing Package without an attached
        // Domain state yields null, while a missing live Package projection remains fail-closed.
        self.authority().user_info(package_name, user_id, &facts)
    }

    pub fn set_status(
        self: &Arc<Self>,
        domain_set_id: &str,
        domains: &[String],
        state: i32,
    ) -> Result<i32, DomainVerificationError> {
        uuid::Uuid::parse_str(domain_set_id)
            .map_err(|error| format!("invalid domain-set UUID: {error}"))?;
        if domains.is_empty() {
            return Err("Provided domain set cannot be empty".to_owned().into());
        }
        if state < STATE_FIRST_VERIFIER_DEFINED && state != STATE_SUCCESS {
            return Err(format!("caller is not allowed to set state code {state}").into());
        }
        let attachment = self.require_settings_attachment("set domain verification status")?;
        let package_name = self
            .package_for_id(domain_set_id)
            .ok_or_else(|| "DomainVerification domain-set ID is unavailable".to_owned())?;
        let facts = self.fresh_package_facts(&package_name)?;
        let result = {
            let _mutation =
                self.package_settings_mutation_guard("set domain verification status")?;
            self.authority()
                .set_status(domain_set_id, domains, state, &facts)?
        };
        if result == STATUS_OK {
            self.persist(&attachment);
        }
        Ok(result)
    }

    pub fn set_link_handling(
        self: &Arc<Self>,
        package_name: &str,
        allowed: bool,
        user_id: i32,
    ) -> Result<(), String> {
        let attachment = self.require_settings_attachment("set link handling")?;
        let changed = {
            let _mutation = self.package_settings_mutation_guard("set link handling")?;
            self.authority()
                .set_link_handling(package_name, user_id, allowed)
        };
        if !changed {
            return Err(format!("Package {package_name} unavailable"));
        }
        self.persist(&attachment);
        Ok(())
    }

    pub fn set_user_selection(
        self: &Arc<Self>,
        domain_set_id: &str,
        domains: &[String],
        enabled: bool,
        user_id: i32,
    ) -> Result<i32, DomainVerificationError> {
        let attachment = self.require_settings_attachment("set user selection")?;
        let facts = self.fresh_attached_package_facts()?;
        let result = {
            let _mutation = self.package_settings_mutation_guard("set user selection")?;
            self.authority_with_legacy()
                .set_user_selection(domain_set_id, domains, enabled, user_id, &facts)?
        };
        if result == STATUS_OK {
            self.persist(&attachment);
        }
        Ok(result)
    }

    pub fn owners(&self, domain: &str, user_id: i32) -> Result<Vec<NativeDomainOwner>, DomainVerificationError> {
        let facts = self.fresh_attached_package_facts()?;
        self.authority_with_legacy().owners(domain, user_id, &facts)
    }

    pub fn set_legacy_user_state(
        self: &Arc<Self>,
        package_name: &str,
        user_id: i32,
        state: i32,
    ) -> Result<(), String> {
        let attachment = self.require_settings_attachment("set legacy user state")?;
        {
            let _mutation = self.package_settings_mutation_guard("set legacy user state")?;
            self.legacy_authority()
                .set_legacy_user_state(package_name, user_id, state);
        }
        self.persist(&attachment);
        Ok(())
    }

    pub fn legacy_user_state(&self, package_name: &str, user_id: i32) -> i32 {
        self.legacy_authority().legacy_user_state(package_name, user_id)
    }

    pub fn generate_id(&self) -> String {
        DomainAuthority::generate_id()
    }

    /// Creates the only `NativeDomainPackage` accepted by the production Package lifecycle path.
    ///
    /// All non-Domain inputs are reread at execution time, without holding the Domain authority
    /// lock: Package supplies identity/manifest/signing/user facts, SystemConfig supplies linked
    /// app membership, and PlatformCompat supplies both gates. Domain then snapshots only its own
    /// legacy state to finish the AOSP-shaped object. A missing source is an error, never a
    /// default flag or synthesized package.
    fn compose_live_package(&self, package_name: &str) -> Result<NativeDomainPackage, String> {
        let projection = self.fresh_package_projection(package_name)?;
        self.compose_live_package_from_projection(projection)
    }

    /// Gets exactly the live Package-owned portion of one projection. Public nullable info
    /// queries need this before checking whether Domain has attached state: API 34 verifies that
    /// the Package exists first, but does not ask SystemConfig or PlatformCompat when the Domain
    /// state itself is absent.
    fn fresh_package_projection(
        &self,
        package_name: &str,
    ) -> Result<DomainVerificationPackageProjection, String> {
        let projection = self.effects.package_projection(package_name)?;
        projection.validate(package_name)?;
        Ok(projection)
    }

    fn compose_live_package_from_projection(
        &self,
        projection: DomainVerificationPackageProjection,
    ) -> Result<NativeDomainPackage, String> {
        let package_name = &projection.package_name;
        let linked_system_app = self.effects.is_linked_system_app(package_name)?;
        let restrict_domains = self
            .effects
            .is_compat_change_enabled(package_name, RESTRICT_DOMAINS_CHANGE_ID)?;
        let settings_api_v2 = self
            .effects
            .is_compat_change_enabled(package_name, SETTINGS_API_V2_CHANGE_ID)?;
        let legacy = self.legacy_authority().legacy_state(package_name);
        compose_native_domain_package(
            projection,
            linked_system_app,
            restrict_domains,
            settings_api_v2,
            legacy,
        )
    }

    /// Resolves the non-Package inputs for a reconciled generation without consulting Package's
    /// live registry. `DomainVerificationUtils.buildMockAppInfo()` in API-34 exists specifically
    /// for this install-lock window; querying by package name here would evaluate the generation
    /// being replaced. Legacy state is injected later under the one Domain authority lock.
    fn compose_parsed_install_package_facts(
        &self,
        package: &DomainVerificationParsedPackageInstallFacts,
    ) -> Result<PackageFacts, String> {
        package.validate()?;
        let package_name = &package.projection.package_name;
        let linked_system_app = self.effects.is_linked_system_app(package_name)?;
        let restrict_domains = self.effects.is_compat_change_enabled_for_parsed_package(
            package_name,
            package.target_sdk_version,
            RESTRICT_DOMAINS_CHANGE_ID,
        )?;
        let settings_api_v2 = self.effects.is_compat_change_enabled_for_parsed_package(
            package_name,
            package.target_sdk_version,
            SETTINGS_API_V2_CHANGE_ID,
        )?;
        PackageFacts::from_aidl(&compose_native_domain_package(
            package.projection.clone(),
            linked_system_app,
            restrict_domains,
            settings_api_v2,
            LegacyState::default(),
        )?)
    }

    /// Produces one ephemeral Package projection for a single Domain operation. The result never
    /// enters `DomainAuthority`: that authority retains only Domain state, while Package,
    /// SystemConfig, and PlatformCompat remain the live fact owners.
    fn fresh_package_facts(&self, package_name: &str) -> Result<PackageFacts, String> {
        PackageFacts::from_aidl(&self.compose_live_package(package_name)?)
    }

    /// Obtains every requested Package projection before an operation takes the Domain state
    /// lock. The map is scoped to this call and dropped immediately after the state transition;
    /// it is not a Domain package registry or a cache.
    fn fresh_package_facts_for_names(
        &self,
        package_names: impl IntoIterator<Item = String>,
    ) -> Result<BTreeMap<String, PackageFacts>, String> {
        let mut result = BTreeMap::new();
        for package_name in package_names {
            if package_name.is_empty() {
                return Err("DomainVerification cannot read an empty Package name".to_owned());
            }
            if result.contains_key(&package_name) {
                continue;
            }
            let facts = self.fresh_package_facts(&package_name)?;
            result.insert(package_name, facts);
        }
        Ok(result)
    }

    fn fresh_attached_package_facts(&self) -> Result<BTreeMap<String, PackageFacts>, String> {
        let package_names = self.authority().package_names();
        self.fresh_package_facts_for_names(package_names)
    }

    /// Backup serialization reads only Package signing data. It must not make backup depend on
    /// collector-only SystemConfig or PlatformCompat gates that AOSP never consults on this path.
    fn fresh_attached_package_signatures(
        &self,
    ) -> Result<BTreeMap<String, Option<String>>, String> {
        let package_names = self.authority().package_names();
        let mut signatures = BTreeMap::new();
        for package_name in package_names {
            let projection = self.fresh_package_projection(&package_name)?;
            signatures.insert(package_name, projection.signature_sha256);
        }
        Ok(signatures)
    }

    pub(crate) fn package_added_from_live_projection(
        self: &Arc<Self>,
        package_name: &str,
    ) -> Result<(), DomainVerificationError> {
        let package = self.compose_live_package(package_name)?;
        self.package_added(&package)
    }

    /// Queues one non-settings lifecycle edge on API-34's existing PackageManager handler.
    /// Package has released its own lock before this method is called; every fresh Package read is
    /// deliberately delayed until this task executes, preserving the one serialized owner order.
    pub(crate) fn post_package_lifecycle(
        self: &Arc<Self>,
        event: DomainVerificationPackageLifecycleEvent,
    ) -> Result<(), String> {
        // Do the only pre-enqueue readiness check here. This is Package's true write endpoint, not
        // a fabricated host readiness bit; events before settings attachment cannot mutate or be
        // silently retained for a later authority.
        self.require_settings_attachment("queue Package lifecycle event")?;
        if matches!(
            event,
            DomainVerificationPackageLifecycleEvent::PackageAdded { .. }
                | DomainVerificationPackageLifecycleEvent::PackageUpdated { .. }
                | DomainVerificationPackageLifecycleEvent::PackageRemoved { .. }
        ) {
            return Err(
                "Package install, update, and removal must use synchronous DomainVerification prepare/commit/ack settings transactions"
                    .to_owned(),
            );
        }
        let runtime = self.clone();
        let effects = self.effects.clone();
        self.scheduler.post(Box::new(move || {
            let _identity = BinderCallingIdentity::clear();
            let result = match event {
                DomainVerificationPackageLifecycleEvent::PackageAdded { .. }
                | DomainVerificationPackageLifecycleEvent::PackageUpdated { .. }
                | DomainVerificationPackageLifecycleEvent::PackageRemoved { .. } => Err(
                    "asynchronous DomainVerification Package settings mutation bypassed queue rejection"
                        .to_owned().into(),
                ),
                DomainVerificationPackageLifecycleEvent::PackageDataCleared {
                    package_name,
                    user_id,
                } => runtime.package_data_cleared(&package_name, user_id).map_err(Into::into),
            };
            match result {
                Err(DomainVerificationError::Original(failure)) => return Err(Box::new(failure)),
                Err(DomainVerificationError::Existing(error)) => effects.diagnostic(&format!(
                    "process DomainVerification Package lifecycle: {error}")),
                Ok(()) => (),
            }
            Ok(())
        }))
    }

    pub fn package_added(self: &Arc<Self>, package: &NativeDomainPackage) -> Result<(), DomainVerificationError> {
        let attachment = self.require_settings_attachment("add package")?;
        let facts = PackageFacts::from_aidl(package)?;
        let package_name = facts.package_name.clone();
        let send = {
            let _mutation = self.package_settings_mutation_guard("add package")?;
            self.authority_with_legacy().add_package(facts)?
        };
        self.persist(&attachment);
        if send {
            self.send_broadcasts(vec![package_name]);
        }
        Ok(())
    }

    /// Prepares DomainVerification's sibling sections for Package's one outer install commit.
    ///
    /// Package must call this after scan/reconcile has produced authoritative old/new parsed
    /// generations but before it publishes either its Settings or live registry. All external
    /// facts are resolved before the Domain lock is taken. State transitions run on a clone, so
    /// any validation/codec/outer-commit failure can drop the returned token without observable
    /// Domain mutation. A multi-package install supplies its complete batch in Package commit
    /// order and receives one matching fragment snapshot.
    pub(crate) fn prepare_package_install_settings_transaction(
        &self,
        operations: Vec<DomainVerificationPackageInstallOperation>,
    ) -> Result<DomainVerificationPackageInstallTransaction, DomainVerificationError> {
        self.require_settings_attachment("prepare package install")?;
        if operations.is_empty() {
            return Err(
                "DomainVerification Package install transaction cannot be empty".to_owned().into());
        }

        let mut package_names = Vec::with_capacity(operations.len());
        let mut seen_package_names = BTreeSet::new();
        let mut prepared = Vec::with_capacity(operations.len());
        for operation in operations {
            match operation {
                DomainVerificationPackageInstallOperation::NewPackage { new_package } => {
                    let package_name = new_package.projection.package_name.clone();
                    new_package.validate()?;
                    if !seen_package_names.insert(package_name.clone()) {
                        return Err(format!(
                            "DomainVerification Package install batch repeats {package_name:?}"
                        ).into());
                    }
                    let facts = self.compose_parsed_install_package_facts(&new_package)?;
                    package_names.push(package_name);
                    prepared.push(PreparedPackageInstallOperation::NewPackage(facts));
                }
                DomainVerificationPackageInstallOperation::UpdatePackage {
                    old_package,
                    new_package,
                } => {
                    old_package.validate()?;
                    new_package.validate()?;
                    let package_name = new_package.projection.package_name.clone();
                    if old_package.projection.package_name != package_name {
                        return Err(format!(
                            "DomainVerification update Package name changed from {:?} to {:?}",
                            old_package.projection.package_name, package_name
                        ).into());
                    }
                    if old_package.projection.domain_set_id == new_package.projection.domain_set_id
                    {
                        return Err(format!(
                            "DomainVerification update for {package_name:?} reused domain-set ID {}; API-34 scan must allocate a new ID",
                            new_package.projection.domain_set_id
                        ).into());
                    }
                    if !seen_package_names.insert(package_name.clone()) {
                        return Err(format!(
                            "DomainVerification Package install batch repeats {package_name:?}"
                        ).into());
                    }
                    // Package reconciliation has already accepted the update's signing lineage
                    // and version policy. Domain needs the new current signer for backup-restore
                    // matching, but must not invent a second signing-lineage authority.
                    let facts = self.compose_parsed_install_package_facts(&new_package)?;
                    package_names.push(package_name);
                    prepared.push(PreparedPackageInstallOperation::UpdatePackage {
                        old_domain_set_id: old_package.projection.domain_set_id,
                        new_package: facts,
                    });
                }
            }
        }

        // All Package/SystemConfig/PlatformCompat facts above were obtained before crossing the
        // Domain mutation gate, so this cannot invert Package's outer transaction lock. Once the
        // opaque token exists, independent Domain mutations fail closed until it is consumed or
        // dropped.
        let settings_transaction =
            self.begin_package_settings_transaction("prepare package install")?;
        let mut prospective = self.authority_with_legacy().clone();
        for operation in &mut prepared {
            match operation {
                PreparedPackageInstallOperation::NewPackage(facts) => {
                    if prospective.state(&facts.package_name).is_some() {
                        return Err(format!(
                            "DomainVerification new install {:?} already has attached state",
                            facts.package_name
                        ).into());
                    }
                    inject_legacy_facts(&prospective, facts);
                    prospective.add_package(facts.clone())?;
                }
                PreparedPackageInstallOperation::UpdatePackage {
                    old_domain_set_id,
                    new_package,
                } => {
                    let old_state =
                        prospective
                            .state(&new_package.package_name)
                            .ok_or_else(|| {
                                format!(
                                    "DomainVerification update {:?} is missing attached old state",
                                    new_package.package_name
                                )
                            })?;
                    if old_state.domain_set_id != *old_domain_set_id {
                        return Err(format!(
                            "DomainVerification update {:?} expected old domain-set ID {:?}, found {:?}",
                            new_package.package_name,
                            old_domain_set_id,
                            old_state.domain_set_id
                        ).into());
                    }
                    prospective.update_package(new_package.clone())?;
                }
            }
        }
        let settings_fragments =
            DomainVerificationSettingsCodec::encode_package_settings(&prospective.persisted())?;
        Ok(DomainVerificationPackageInstallTransaction {
            operations: prepared,
            package_names,
            settings_fragments,
            settings_transaction,
        })
    }

    /// Publishes Domain's live half only after Package's outer settings transaction succeeded.
    /// The token is consumed so a caller cannot acknowledge bytes from a different preparation.
    pub(crate) fn acknowledge_package_install_settings_transaction(
        self: &Arc<Self>,
        transaction: DomainVerificationPackageInstallTransaction,
    ) -> Result<(), DomainVerificationError> {
        let attachment = self.require_settings_attachment("acknowledge package install")?;
        let DomainVerificationPackageInstallTransaction {
            operations,
            package_names: _,
            settings_fragments: _,
            mut settings_transaction,
        } = transaction;
        settings_transaction.ensure_active()?;
        let mut broadcasts = Vec::new();
        let mut authority = self.authority_with_legacy();
        for operation in operations {
            match operation {
                PreparedPackageInstallOperation::NewPackage(mut facts) => {
                    inject_legacy_facts(&authority, &mut facts);
                    let package_name = facts.package_name.clone();
                    if authority.add_package(facts)? {
                        broadcasts.push(package_name);
                    }
                }
                PreparedPackageInstallOperation::UpdatePackage { new_package, .. } => {
                    let package_name = new_package.package_name.clone();
                    if authority.update_package(new_package)? {
                        broadcasts.push(package_name);
                    }
                }
            }
        }
        drop(authority);
        settings_transaction.finish()?;
        // This is AOSP's caller-owned `scheduleWriteSettings()`. The prepared-token gate above
        // kept the committed fragment coherent with live Domain state; this coalesced edge
        // persists mutations that occur only after acknowledgement.
        self.persist(&attachment);
        self.send_broadcasts(broadcasts);
        Ok(())
    }

    /// API-34 clearPackage at PMS boot removal: mutate the live authority immediately,
    /// then request the existing Package settings write outside the Domain lock. Even an
    /// absent package requests that write; failure does not restore the cleared prefix.
    pub(crate) fn clear_package_for_boot_removal(
        &self,
        package_name: &str,
    ) -> Result<(), String> {
        {
            self.authority().remove_package(package_name);
        }
        // remove_package clears attached/pending/restored, not legacy user state or requests.
        // Do not enter the ordinary removal's prepared transaction or add boot-ready gates.
        let attachment = self.require_settings_attachment("schedule boot package removal")?;
        attachment.schedule_write_settings()
    }

    /// Prepares the DomainVerification sibling sections for a Package removal's outer
    /// `packages.xml` commit without yet changing the live authority.
    ///
    /// Unlike add/update notifications, removal cannot be deferred on the Package handler: the
    /// Package setting and Domain state are participants in one resilient settings document. A
    /// caller must invoke this while its Package removal transaction is serialized and commit the
    /// returned fragments with that same outer write. If the outer write fails, dropping the
    /// transaction preserves both live participants. After a successful commit the caller must
    /// synchronously acknowledge the transaction before releasing its Package mutation lock.
    /// Neither phase reads Package facts, preserving AOSP's Package-lock -> Domain-lock order.
    pub(crate) fn prepare_package_removal_settings_transaction(
        &self,
        package_name: &str,
    ) -> Result<DomainVerificationPackageRemovalTransaction, String> {
        if package_name.is_empty() {
            return Err("DomainVerification cannot remove an empty Package name".to_owned());
        }
        self.require_settings_attachment("prepare package removal")?;
        let settings_transaction =
            self.begin_package_settings_transaction("prepare package removal")?;
        let mut persisted = self.authority_with_legacy().persisted();
        persisted.active.remove(package_name);
        persisted.restored.remove(package_name);
        let settings_fragments =
            DomainVerificationSettingsCodec::encode_package_settings(&persisted)?;
        Ok(DomainVerificationPackageRemovalTransaction {
            package_name: package_name.to_owned(),
            settings_fragments,
            settings_transaction,
        })
    }

    /// Applies the live half of a successfully committed Package removal.
    pub(crate) fn acknowledge_package_removal_settings_transaction(
        &self,
        transaction: DomainVerificationPackageRemovalTransaction,
    ) -> Result<(), String> {
        let attachment = self.require_settings_attachment("acknowledge package removal")?;
        let DomainVerificationPackageRemovalTransaction {
            package_name,
            settings_fragments: _,
            mut settings_transaction,
        } = transaction;
        settings_transaction.ensure_active()?;
        self.authority().remove_package(&package_name);
        self.requests()
            .requests
            .retain(|_, request| request.package_name.as_str() != package_name.as_str());
        settings_transaction.finish()?;
        // AOSP clearPackage() always schedules Package settings after the synchronous in-memory
        // clear. Keep that coalesced edge even though Package has just performed the immediate
        // outer commit; the prepared-token gate prevented a concurrent mutation from making its
        // fragment stale before this acknowledgement.
        self.persist(&attachment);
        Ok(())
    }

    pub fn package_data_cleared(
        self: &Arc<Self>,
        package_name: &str,
        user_id: i32,
    ) -> Result<(), String> {
        let attachment = self.require_settings_attachment("clear package user state")?;
        {
            let _mutation = self.package_settings_mutation_guard("clear package user state")?;
            self.authority().clear_package_user(package_name, user_id);
        }
        self.persist(&attachment);
        Ok(())
    }

    /// PackageManager invokes this only on the AOSP new-user path that clears inherited package
    /// state. It intentionally has the same modern-state effect as user removal.
    pub fn user_created(self: &Arc<Self>, user_id: i32) -> Result<(), String> {
        let attachment = self.require_settings_attachment("create user")?;
        {
            let _mutation = self.package_settings_mutation_guard("create user")?;
            self.authority().clear_user(user_id);
        }
        self.persist(&attachment);
        Ok(())
    }

    pub fn user_removed(self: &Arc<Self>, user_id: i32) -> Result<(), String> {
        let attachment = self.require_settings_attachment("remove user")?;
        {
            let _mutation = self.package_settings_mutation_guard("remove user")?;
            self.authority().clear_user(user_id);
        }
        self.persist(&attachment);
        Ok(())
    }

    pub fn boot_phase(self: &Arc<Self>, phase: i32) {
        // `DomainVerificationService.onBootPhase()` returns before either 550 or 1000 when its
        // current proxy is `DomainVerificationProxyUnavailable`.
        if !self.has_real_verifier.load(Ordering::Acquire) {
            return;
        }
        if phase == PHASE_ACTIVITY_MANAGER_READY {
            self.can_send_broadcasts.store(true, Ordering::Release);
        } else if phase == PHASE_BOOT_COMPLETED {
            self.verify_packages(None, false);
        }
    }

    pub fn user_unlocked(self: &Arc<Self>, _user_id: i32) {
        self.verify_packages(None, false);
    }

    /// `DomainVerificationService.setProxy()` replaces the proxy owned by this authority. Refresh
    /// the exact unavailable/real distinction on Package's edge and invalidate V1 callback tokens
    /// before accepting a result from a replacement proxy.
    pub fn verifier_changed(&self) -> Result<(), String> {
        self.requests().requests.clear();
        self.has_real_verifier.store(false, Ordering::Release);
        let verifiers = self.effects.verifier_snapshot()?;
        verifiers.validate()?;
        self.has_real_verifier
            .store(verifiers.has_real_verifier(), Ordering::Release);
        Ok(())
    }

    pub fn verify_packages(self: &Arc<Self>, package_names: Option<&[String]>, reverify: bool) {
        let authority = self.authority();
        let names = package_names.map_or_else(|| authority.package_names(), <[String]>::to_vec);
        let mut seen = BTreeSet::new();
        let packages = names
            .into_iter()
            .filter(|name| authority.should_broadcast(name, reverify))
            .filter(|name| seen.insert(name.clone()))
            .collect();
        drop(authority);
        self.send_broadcasts(packages);
    }

    fn send_broadcasts(self: &Arc<Self>, package_names: Vec<String>) {
        if package_names.is_empty() || !self.can_send_broadcasts.load(Ordering::Acquire) {
            return;
        }
        // DomainVerificationProxyV1 invalidates prior tokens synchronously in
        // sendBroadcastForPackages(), before its handler message is posted. Do this before our
        // handler work too, otherwise a late V1 result can race a re-verification request.
        self.invalidate_legacy_requests(&package_names);
        let runtime = self.clone();
        let effects = self.effects.clone();
        if let Err(error) = self.scheduler.post(Box::new(move || {
            let _identity = BinderCallingIdentity::clear();
            let verifiers = match effects.verifier_snapshot() {
                Ok(verifiers) => verifiers,
                Err(error) => {
                    effects.diagnostic(&format!(
                        "read domain verification verifier selection: {error}"
                    ));
                    return Ok(());
                }
            };
            if let Err(error) = verifiers.validate() {
                effects.diagnostic(&format!(
                    "validate domain verification verifier selection: {error}"
                ));
                return Ok(());
            }
            if !verifiers.has_real_verifier() {
                return Ok(());
            }
            let timeout = match effects.verification_broadcast_timeout_millis() {
                Ok(timeout) if timeout >= 0 => timeout,
                Ok(timeout) => {
                    effects.diagnostic(&format!(
                        "invalid domain verification temporary allowlist duration: {timeout}"
                    ));
                    return Ok(());
                }
                Err(error) => {
                    effects.diagnostic(&format!(
                        "read domain verification temporary allowlist duration: {error}"
                    ));
                    return Ok(());
                }
            };
            if let Some(component) = verifiers.v2 {
                let options = broadcast_options(timeout, REASON_DOMAIN_VERIFICATION_V2);
                let allowlist =
                    temporary_allowlist(&component, timeout, REASON_DOMAIN_VERIFICATION_V2);
                let broadcast = match VerificationBroadcast::v2(component, &package_names, options)
                {
                    Ok(broadcast) => broadcast,
                    Err(error) => {
                        effects
                            .diagnostic(&format!("encode DomainVerification V2 request: {error}"));
                        return Ok(());
                    }
                };
                effects.add_temporary_allowlist(allowlist)?;
                if let Err(error) = effects.send_verification_broadcast(broadcast) {
                    effects.diagnostic(&format!("send DomainVerification V2 broadcast: {error}"));
                }
            }
            if let Some(component) = verifiers.v1 {
                runtime.send_v1_requests(&package_names, component, timeout)?;
            }
            Ok(())
        })) {
            self.effects
                .diagnostic(&format!("schedule domain verification broadcast: {error}"));
        }
    }

    fn send_v1_requests(
        &self,
        package_names: &[String],
        component: DomainVerificationVerifierComponent,
        temporary_allowlist_duration_millis: i64,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let requests_to_send = {
            let mut requests = self.requests();
            let mut selected = Vec::new();
            for package_name in package_names {
                // Original ProxyV1 request lock precedes each Service ID lookup lock.
                let Some(domain_set_id) = self.authority().state(package_name)
                    .map(|state| state.domain_set_id.clone()) else { continue; };
                let token = requests.next_token;
                requests.next_token = requests.next_token.wrapping_add(1);
                requests.requests.insert(token, LegacyRequest {
                    domain_set_id, package_name: package_name.clone(),
                });
                selected.push((token, package_name.clone()));
            }
            selected
        };
        let reason = REASON_DOMAIN_VERIFICATION_V1;
        // Original V1 tokens remain in mRequests if this call throws; there is no rollback.
        self.effects.add_temporary_allowlist(temporary_allowlist(
            &component, temporary_allowlist_duration_millis, reason,
        ))?;
        let options = broadcast_options(temporary_allowlist_duration_millis, reason);
        for (verification_id, package_name) in requests_to_send {
            let facts = match self.fresh_package_facts(&package_name) {
                Ok(facts) => facts,
                Err(error) => {
                    self.effects.diagnostic(&format!(
                        "read fresh Package facts for DomainVerification V1 request: {error}"));
                    return Ok(());
                }
            };
            let domains = self.collector.collect_valid_auto_verify_domains(&facts)?;
            let hosts = domains.iter().map(|domain| domain.strip_prefix("*.").unwrap_or(domain))
                .collect::<Vec<_>>().join(" ");
            let request = LegacyVerificationRequest { verification_id, package_name, hosts };
            let broadcast =
                match VerificationBroadcast::v1(component.clone(), request, options.clone()) {
                    Ok(broadcast) => broadcast,
                    Err(error) => {
                        self.requests().requests.remove(&verification_id);
                        self.effects
                            .diagnostic(&format!("encode DomainVerification V1 extras: {error}"));
                        continue;
                    }
                };
            if let Err(error) = self.effects.send_verification_broadcast(broadcast) {
                // D03 is an explicit live attachment in the Native graph. Unlike Java's void
                // Context call, an error means no recipient accepted this request, so leave no
                // predictable V1 token for a result that was never dispatched.
                self.requests().requests.remove(&verification_id);
                self.effects
                    .diagnostic(&format!("send DomainVerification V1 broadcast: {error}"));
            }
        }
        Ok(())
    }

    pub fn report_legacy(
        self: &Arc<Self>,
        calling_uid: i32,
        verification_id: i32,
        _verification_code: i32,
        failed_domains: &[String],
    ) {
        let attachment = match self.require_settings_attachment("report legacy verification") {
            Ok(attachment) => attachment,
            Err(_) => return,
        };
        let runtime = self.clone();
        let failed = failed_domains.to_vec();
        let effects = self.effects.clone();
        if let Err(error) = self.scheduler.post(Box::new(move || {
            let _identity = BinderCallingIdentity::clear();
            match effects.is_approved_verifier(calling_uid) {
                Ok(true) => {}
                Ok(false) => return Ok(()),
                Err(error) => {
                    effects.diagnostic(&format!(
                        "read domain verification verifier identity: {error}"
                    ));
                    return Ok(());
                }
            }
            // Resolve the token on the serialized handler, not at Binder receipt. A new
            // verification invalidates prior V1 tokens synchronously before posting its request.
            let request = runtime.requests().requests.get(&verification_id).cloned();
            let Some(request) = request else { return Ok(()) };
            let facts = match runtime.fresh_package_facts(&request.package_name) {
                Ok(facts) => facts,
                Err(error) => {
                    effects.diagnostic(&format!(
                        "read fresh Package facts for legacy verification result: {error}"
                    ));
                    return Ok(());
                }
            };
            let info = runtime.authority().info(&request.package_name, &facts)
                .map_err(|error| match error {
                    DomainVerificationError::Original(failure) => Box::new(failure) as Box<dyn std::error::Error + Send + Sync>,
                    error => Box::new(error),
                })?;
            let Some(info) = info else { return Ok(()) };
            if info.domainSetId != request.domain_set_id {
                return Ok(());
            }
            let declared: BTreeSet<_> = info.hosts.into_iter().collect();
            let mut failed: BTreeSet<_> = failed.into_iter().collect();
            let mut successful = declared.clone();
            successful.retain(|domain| !failed.contains(domain));
            for wildcard in declared.iter().filter(|domain| domain.starts_with("*.")) {
                let root = &wildcard[2..];
                if failed.contains(root) {
                    failed.insert(wildcard.clone());
                    successful.remove(wildcard);
                    if !declared.contains(root) {
                        failed.remove(root);
                    }
                }
            }
            let successful: Vec<_> = successful.into_iter().collect();
            let failed: Vec<_> = failed
                .into_iter()
                .filter(|item| declared.contains(item))
                .collect();
            for (domains, state, label) in [
                (&successful, STATE_SUCCESS, "successful"),
                (&failed, STATE_LEGACY_FAILURE, "failed"),
            ] {
                if domains.is_empty() { continue; }
                // The original manager releases its lock before the ProxyV1 catch/log.
                let result = {
                    let _mutation = match runtime.package_settings_mutation_guard("report legacy verification") {
                        Ok(mutation) => mutation,
                        Err(_) => return Ok(()),
                    };
                    runtime.authority().set_status(&request.domain_set_id, domains, state, &facts)
                };
                match result {
                    Ok(STATUS_OK) => runtime.persist(&attachment),
                    Ok(_) => effects.diagnostic(&format!(
                        "Failure reporting {label} domains for {}", request.package_name)),
                    Err(DomainVerificationError::Existing(error)) => effects.diagnostic(&format!(
                        "Failure reporting {label} domains for {}: {error}", request.package_name)),
                    Err(DomainVerificationError::Original(original)) => {
                        // ProxyV1 catches Exception, never Error or an unknown native failure.
                        if !native_framework::native_throwable_sdk::is_exception(&original) {
                            return Err(Box::new(original));
                        }
                        let Some(readout) = native_framework::native_throwable_sdk::borrowed_readout(&original)
                            else { return Err(Box::new(original)); };
                        let tag = "DomainVerificationProxyV1".encode_utf16().collect::<Vec<_>>();
                        let message = format!("Failure reporting {label} domains for {}", request.package_name)
                            .encode_utf16().collect::<Vec<_>>();
                        unsafe { native_framework::native_log_output::printlns(
                            native_framework::native_log_output::SYSTEM, 6,
                            Some(&tag), Some(&message), Some(readout)) }
                            .map_err(native_framework::native_throwable_sdk::callback_failure_from_print_completion)?;
                    }
                }
            }
            Ok(())
        })) {
            self.effects
                .diagnostic(&format!("schedule legacy verification result: {error}"));
        }
    }

    fn invalidate_legacy_requests(&self, package_names: &[String]) {
        self.requests()
            .requests
            .retain(|_, request| !package_names.contains(&request.package_name));
    }

    pub fn approval_level(
        &self,
        package_name: &str,
        host: &str,
        user_id: i32,
        include_negative: bool,
    ) -> Result<i32, DomainVerificationError> {
        let facts = self.fresh_package_facts(package_name)?;
        self.authority_with_legacy().approval_level_with_negative(
            package_name,
            host,
            user_id,
            include_negative,
            &facts,
        )
    }

    pub fn filter_candidates(
        &self,
        host: &str,
        candidates: &[NativeDomainCandidate],
        user_id: i32,
    ) -> Result<Vec<NativeDomainCandidate>, DomainVerificationError> {
        let package_names = candidates
            .iter()
            .filter(|candidate| candidate.autoResolutionAllowed)
            .map(|candidate| candidate.packageName.clone())
            .collect::<Vec<_>>();
        let facts_by_package = self.fresh_package_facts_for_names(package_names)?;
        let authority = self.authority_with_legacy();
        let mut levels = BTreeMap::new();
        let mut highest = APPROVAL_NONE;
        for candidate in candidates.iter().filter(|candidate| candidate.autoResolutionAllowed) {
            let level = if let Some(level) = levels.get(&candidate.packageName) { *level } else {
                let level = match facts_by_package.get(&candidate.packageName) {
                    Some(facts) => authority.approval_level(&candidate.packageName, host, user_id, facts)?,
                    None => APPROVAL_NONE,
                };
                levels.insert(candidate.packageName.clone(), level);
                level
            };
            highest = highest.max(level);
        }
        if highest <= APPROVAL_NONE {
            return Ok(Vec::new());
        }
        let mut result: Vec<_> = candidates
            .iter()
            .filter(|candidate| candidate.autoResolutionAllowed)
            .filter(|candidate| levels.get(&candidate.packageName) == Some(&highest))
            .map(|candidate| NativeDomainCandidate {
                packageName: candidate.packageName.clone(),
                componentName: candidate.componentName.clone(),
                declarationOrder: candidate.declarationOrder,
                autoResolutionAllowed: candidate.autoResolutionAllowed,
            })
            .collect();
        if highest != APPROVAL_LEGACY_ASK {
            // Android keeps the first package encountered when first-install times tie.
            let mut target_package = None;
            let mut latest = i64::MIN;
            for candidate in &result {
                let install = authority
                    .state(&candidate.packageName)
                    .and_then(|_| facts_by_package.get(&candidate.packageName))
                    .map_or(0, PackageFacts::earliest_first_install_time);
                if install > latest {
                    latest = install;
                    target_package = Some(candidate.packageName.clone());
                }
            }
            result.retain(|candidate| target_package.as_ref() == Some(&candidate.packageName));
            retain_last_declared(&mut result);
        }
        Ok(result)
    }

    pub fn backup(&self, user_id: i32) -> Result<Vec<u8>, String> {
        let signatures = self.fresh_attached_package_signatures()?;
        DomainVerificationSettingsCodec::encode_backup(
            &self.authority_with_legacy().persisted_with_signatures(&signatures),
            user_id,
        )
    }

    pub fn restore(self: &Arc<Self>, bytes: &[u8], user_id: i32) -> Result<(), DomainVerificationError> {
        let mut restored = DomainVerificationSettingsCodec::decode_backup(bytes)?;
        restored.retain_user(user_id);
        let attachment = self.require_settings_attachment("restore backup state")?;
        let facts = self.fresh_attached_package_facts()?;
        {
            let _mutation = self.package_settings_mutation_guard("restore backup state")?;
            self.authority().restore(restored, &facts)?;
        }
        self.persist(&attachment);
        Ok(())
    }

    pub fn execute_shell(
        self: &Arc<Self>,
        command: &str,
        arguments: &[String],
        calling_uid: i32,
        calling_pid: i32,
    ) -> Result<NativeShellResult, native_framework::native_handler_runtime::CallbackFailure> {
        match self.execute_shell_inner(command, arguments, calling_uid, calling_pid) {
            Ok(stdout) => Ok(shell_result(0, stdout, String::new())),
            Err(DomainVerificationError::Existing(stderr)) => Ok(shell_result(1, String::new(), stderr)),
            Err(DomainVerificationError::Original(failure)) => Err(failure),
        }
    }

    fn execute_shell_inner(
        self: &Arc<Self>,
        command: &str,
        arguments: &[String],
        calling_uid: i32,
        calling_pid: i32,
    ) -> Result<String, DomainVerificationError> {
        match command {
            "set-app-links" => self.shell_set_status(arguments),
            "set-app-links-user-selection" => {
                self.shell_set_user(arguments, calling_uid, calling_pid)
            }
            "set-app-links-allowed" => self.shell_set_allowed(arguments, calling_uid, calling_pid).map_err(Into::into),
            "get-app-links" => self.shell_get(arguments, calling_uid, calling_pid),
            "reset-app-links" => self.shell_reset(arguments, calling_uid, calling_pid),
            "verify-app-links" => self.shell_verify(arguments).map_err(Into::into),
            "get-app-link-owners" => self.shell_owners(arguments, calling_uid, calling_pid),
            _ => Err(format!("unknown domain verification command: {command}").into()),
        }
    }

    fn shell_set_status(self: &Arc<Self>, args: &[String]) -> Result<String, DomainVerificationError> {
        let (options, remaining) = split_options(args, &["--package"])?;
        let package = options
            .get("--package")
            .ok_or_else(|| "Error: no package specified".to_owned())?;
        if remaining.len() < 2 {
            return Err("No state or domains specified".to_owned().into());
        }
        let state = parse_state(&remaining[0])?;
        let domains = parse_domains(&remaining[1..]);
        let package = if package.eq_ignore_ascii_case("all") {
            None
        } else {
            Some(package.as_str())
        };
        let attachment = self.require_settings_attachment("shell set app links")?;
        let facts = self.fresh_attached_package_facts()?;
        {
            let _mutation = self.package_settings_mutation_guard("shell set app links")?;
            self.authority()
                .set_status_internal(package, domains.as_ref(), state, &facts)?;
        }
        self.persist(&attachment);
        Ok(String::new())
    }

    fn shell_set_user(
        self: &Arc<Self>,
        args: &[String],
        uid: i32,
        pid: i32,
    ) -> Result<String, DomainVerificationError> {
        let (options, remaining) = split_options(args, &["--user", "--package"])?;
        let package = options
            .get("--package")
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "Error: no package specified".to_owned())?;
        let user = parse_shell_user(
            &options,
            self.effects.as_ref(),
            uid,
            pid,
            true,
            "set-app-links-user-selection",
        )?;
        if remaining.len() < 2 {
            return Err("Error: enabled or domains not specified".to_owned().into());
        }
        let enabled = parse_bool(&remaining[0])?;
        let domains = parse_domains(&remaining[1..]);
        let users = if user == -1 {
            self.effects.all_user_ids()?
        } else {
            vec![user]
        };
        let attachment = self.require_settings_attachment("shell set user selection")?;
        let facts = self.fresh_attached_package_facts()?;
        {
            let _mutation = self.package_settings_mutation_guard("shell set user selection")?;
            let mut authority = self.authority();
            authority.set_user_selection_internal(
                package, domains.as_ref(), enabled, &users, &facts)?;
        }
        self.persist(&attachment);
        Ok(String::new())
    }

    fn shell_set_allowed(
        self: &Arc<Self>,
        args: &[String],
        uid: i32,
        pid: i32,
    ) -> Result<String, String> {
        let (options, remaining) = split_options(args, &["--user", "--package"])?;
        let package = options
            .get("--package")
            .ok_or_else(|| "Error: no package specified".to_owned())?;
        let user = parse_shell_user(
            &options,
            self.effects.as_ref(),
            uid,
            pid,
            true,
            "set-app-links-allowed",
        )?;
        let allowed = remaining
            .first()
            .ok_or_else(|| "Error: allowed setting not specified".to_owned())
            .and_then(|value| parse_bool(value))?;
        let names = if package.eq_ignore_ascii_case("all") {
            self.authority().package_names()
        } else {
            vec![package.clone()]
        };
        let users = if user == -1 {
            self.effects.all_user_ids()?
        } else {
            vec![user]
        };
        let attachment = self.require_settings_attachment("shell set link handling")?;
        {
            let _mutation = self.package_settings_mutation_guard("shell set link handling")?;
            let mut authority = self.authority();
            for name in names {
                for &user_id in &users {
                    if !authority.set_link_handling(&name, user_id, allowed) {
                        return Err(format!("Package not found: {name}"));
                    }
                }
            }
        }
        self.persist(&attachment);
        Ok(String::new())
    }

    fn shell_get(&self, args: &[String], uid: i32, pid: i32) -> Result<String, DomainVerificationError> {
        let (options, remaining) = split_options(args, &["--user"])?;
        let user = options
            .get("--user")
            .map(|_| {
                parse_shell_user(
                    &options,
                    self.effects.as_ref(),
                    uid,
                    pid,
                    true,
                    "get-app-links",
                )
            })
            .transpose()?;
        let names = if let Some(package) = remaining.first() {
            vec![package.clone()]
        } else {
            self.authority().package_names()
        };
        let facts_by_package = self.fresh_package_facts_for_names(names.clone())?;
        let authority = self.authority();
        let mut output = String::new();
        for name in names {
            let state = authority
                .state(&name)
                .ok_or_else(|| format!("Error: package {name} unavailable"))?;
            let facts = facts_by_package
                .get(&name)
                .ok_or_else(|| format!("Error: package {name} unavailable"))?;
            let mut domain_states = state.state_map.clone();
            for domain in authority.collector.collect_valid_auto_verify_domains(facts)?.iter() {
                domain_states.entry(domain.to_owned()).or_insert(STATE_NO_RESPONSE);
            }
            let mut header_printed = false;
            if !domain_states.is_empty() {
                let signatures = facts
                    .signature_sha256
                    .as_ref()
                    .map(|digest| format!("[{digest}]"))
                    .unwrap_or_else(|| "null".to_owned());
                output.push_str(&format!(
                    "  {name}:\n    ID: {}\n    Signatures: {signatures}\n",
                    state.domain_set_id
                ));
                header_printed = true;
                let invalid_domains = authority.collector.collect_invalid_auto_verify_domains(facts)?;
                if !invalid_domains.is_empty() {
                    output.push_str("    Invalid autoVerify domains:\n");
                    for domain in invalid_domains.iter() {
                        output.push_str(&format!("      {domain}\n"));
                    }
                }
                output.push_str("    Domain verification state:\n");
                for (domain, value) in domain_states {
                    output.push_str(&format!("      {domain}: {}\n", state_debug(value)));
                }
            }
            if let Some(user) = user {
                let users = if user == -1 {
                    if state.user_states.is_empty() {
                        vec![-1]
                    } else {
                        state.user_states.keys().copied().collect()
                    }
                } else {
                    vec![user]
                };
                let all_domains = authority.collector.collect_all_web_domains(facts)?;
                for user_id in users {
                    let selection = state.user_states.get(&user_id);
                    let enabled = selection
                        .map(|item| item.enabled_hosts.clone())
                        .unwrap_or_default();
                    let disabled: BTreeSet<_> = all_domains.iter().filter(|domain| !enabled.contains(*domain)).map(str::to_owned).collect();
                    if enabled.is_empty() && disabled.is_empty() {
                        continue;
                    }
                    if !header_printed {
                        output.push_str(&format!("  {name} {}:\n", state.domain_set_id));
                        header_printed = true;
                    }
                    let user_label = if user_id == -1 {
                        "all".to_owned()
                    } else {
                        user_id.to_string()
                    };
                    output.push_str(&format!(
                        "    User {user_label}:\n      Verification link handling allowed: {}\n      Selection state:\n",
                        selection.map_or(true, |item| item.link_handling_allowed)
                    ));
                    if !enabled.is_empty() {
                        output.push_str("        Enabled:\n");
                        for domain in enabled {
                            output.push_str(&format!("          {domain}\n"));
                        }
                    }
                    if !disabled.is_empty() {
                        output.push_str("        Disabled:\n");
                        for domain in disabled {
                            output.push_str(&format!("          {domain}\n"));
                        }
                    }
                }
            }
        }
        Ok(output)
    }

    fn shell_reset(
        self: &Arc<Self>,
        args: &[String],
        uid: i32,
        pid: i32,
    ) -> Result<String, DomainVerificationError> {
        let (options, remaining) = split_options(args, &["--user"])?;
        let first = remaining
            .first()
            .ok_or_else(|| "Error: no package specified".to_owned())?;
        let packages = if first.eq_ignore_ascii_case("all") {
            None
        } else {
            Some(remaining.to_vec())
        };
        let selected_user = if options.contains_key("--user") {
            Some(parse_shell_user(
                &options,
                self.effects.as_ref(),
                uid,
                pid,
                true,
                "reset-app-links",
            )?)
        } else {
            None
        };
        let attachment = self.require_settings_attachment("shell reset app links")?;
        // A user-selection reset is a Domain-only clear. The no-user branch below is the one
        // that recomputes immutable states from Package/SystemConfig/PlatformCompat facts.
        let facts = if selected_user.is_none() {
            Some(self.fresh_attached_package_facts()?)
        } else {
            None
        };
        {
            let _mutation = self.package_settings_mutation_guard("shell reset app links")?;
            let mut authority = self.authority();
            if let Some(user) = selected_user {
                authority.clear_user_states(packages.as_deref(), user);
            } else if let Some(facts) = facts.as_ref() {
                authority.clear_domain_states(packages.as_deref(), facts)?;
            } else {
                return Err(
                    "DomainVerification shell domain-state reset lost its Package facts gate"
                        .to_owned().into());
            }
        }
        self.persist(&attachment);
        Ok(String::new())
    }

    fn shell_verify(self: &Arc<Self>, args: &[String]) -> Result<String, String> {
        let mut reverify = false;
        let mut package = None;
        for arg in args {
            if arg == "--re-verify" {
                reverify = true;
            } else if arg.starts_with('-') {
                return Err(format!("Error: unknown option: {arg}"));
            } else {
                // BasicShellCommandHandler consumes a single package argument and leaves any
                // trailing arguments untouched. Preserve that legacy pm command behavior.
                package = Some(arg.clone());
                break;
            }
        }
        let packages = package.map(|package| vec![package]);
        self.verify_packages(packages.as_deref(), reverify);
        Ok(String::new())
    }

    fn shell_owners(&self, args: &[String], uid: i32, pid: i32) -> Result<String, DomainVerificationError> {
        let (options, domains) = split_options(args, &["--user", "--package"])?;
        let user = if options.contains_key("--user") {
            parse_shell_user(
                &options,
                self.effects.as_ref(),
                uid,
                pid,
                true,
                "get-app-link-owners",
            )?
        } else {
            -1
        };
        let users = if user == -1 {
            self.effects.all_user_ids()?
        } else {
            vec![user]
        };
        let queried: BTreeSet<String> = domains.into_iter().collect();
        let facts_by_package = self.fresh_attached_package_facts()?;
        let authority = self.authority_with_legacy();
        let mut output = String::new();
        if let Some(package) = options.get("--package") {
            let names = if package == "all" {
                authority.package_names()
            } else {
                if authority.state(package).is_none() || !facts_by_package.contains_key(package) {
                    return Err(format!("Error: package not found: {package}").into());
                }
                vec![package.clone()]
            };
            for name in names {
                output.push_str(&format!("  {name}:\n"));
                let facts = facts_by_package
                    .get(&name)
                    .ok_or_else(|| format!("Error: package {name} unavailable"))?;
                for domain in authority.collector.collect_all_web_domains(facts)?.iter() {
                    append_debug_owners(
                        &mut output,
                        &authority,
                        &facts_by_package,
                        &domain,
                        &users,
                        4,
                    )?;
                }
            }
        } else if queried.is_empty() {
            return Err("Error: no package name or domain specified".to_owned().into());
        }
        for domain in queried {
            append_debug_owners(
                &mut output,
                &authority,
                &facts_by_package,
                &domain,
                &users,
                2,
            )?;
        }
        Ok(output)
    }
}

fn inject_legacy_facts(authority: &DomainAuthority, facts: &mut PackageFacts) {
    let legacy = authority.legacy_state(&facts.package_name);
    facts.legacy_verification_status = legacy
        .verification_status
        .unwrap_or(super::state::LEGACY_UNDEFINED);
    facts.legacy_user_states = legacy.user_states;
}

/// Composes the Domain-owned transport value from one fresh Package projection and independent
/// live SystemConfig/PlatformCompat/legacy inputs. This remains crate-local so Integration can
/// provide only live traits; it cannot construct a Package registry, a SystemConfig copy, or a
/// second PlatformCompat cache around a synthetic `NativeDomainPackage`.
pub(crate) fn compose_native_domain_package(
    projection: DomainVerificationPackageProjection,
    linked_system_app: bool,
    restrict_domains: bool,
    settings_api_v2: bool,
    legacy: LegacyState,
) -> Result<NativeDomainPackage, String> {
    projection.validate(&projection.package_name)?;
    let mut seen_users = BTreeSet::new();
    let mut user_states = Vec::with_capacity(projection.user_states.len());
    for user in projection.user_states {
        if !seen_users.insert(user.user_id) {
            return Err(format!(
                "DomainVerification Package projection has duplicate user ID {}",
                user.user_id
            ));
        }
        user_states.push(NativeDomainPackageUserState {
            userId: user.user_id,
            installed: user.installed,
            enabled: user.enabled,
            suspended: user.suspended,
            instantApp: user.instant_app,
            firstInstallTimeMillis: user.first_install_time_millis,
        });
    }
    let (legacy_user_ids, legacy_user_states): (Vec<_>, Vec<_>) =
        legacy.user_states.into_iter().unzip();
    Ok(NativeDomainPackage {
        packageName: projection.package_name,
        domainSetId: projection.domain_set_id,
        signatureSha256: projection.signature_sha256,
        systemPackage: projection.system_package,
        linkedSystemApp: linked_system_app,
        restrictDomains: restrict_domains,
        settingsApiV2: settings_api_v2,
        intentFilters: projection
            .intent_filters
            .into_iter()
            .map(|filter| NativeDomainIntentFilter {
                autoVerify: filter.auto_verify,
                hasDefaultCategory: filter.has_default_category,
                handlesWebUris: filter.handles_web_uris,
                handlesAutoVerifyWebUris: filter.handles_auto_verify_web_uris,
                hosts: filter.hosts,
            })
            .collect(),
        userStates: user_states,
        legacyVerificationStatus: legacy
            .verification_status
            .unwrap_or(super::state::LEGACY_UNDEFINED),
        legacyUserIds: legacy_user_ids,
        legacyUserStates: legacy_user_states,
    })
}

/// Mirrors `DomainVerificationService.filterToLastDeclared()` after the earlier install-time
/// filtering has reduced candidates to one package. AOSP only updates on a strictly later
/// declaration, so equal declaration indexes retain their first resolver candidate.
fn retain_last_declared(candidates: &mut Vec<NativeDomainCandidate>) {
    let Some(mut selected) = (!candidates.is_empty()).then_some(0usize) else {
        return;
    };
    for index in 1..candidates.len() {
        if candidates[index].declarationOrder > candidates[selected].declarationOrder {
            selected = index;
        }
    }
    let candidate = candidates.remove(selected);
    candidates.clear();
    candidates.push(candidate);
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::persistence::DomainVerificationSettingsAttachment;
    use super::super::state::{PackageDomainState, PersistedDomainState};
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

    #[derive(Default)]
    struct CountingScheduler {
        posts: AtomicUsize,
    }

    impl DomainVerificationScheduler for CountingScheduler {
        fn post(&self, _task: DomainVerificationTask) -> Result<(), String> {
            self.posts.fetch_add(1, AtomicOrdering::Relaxed);
            Ok(())
        }
    }

    #[derive(Default)]
    struct CountingSettingsAttachment {
        writes: AtomicUsize,
    }

    impl DomainVerificationSettingsAttachment for CountingSettingsAttachment {
        fn schedule_write_settings(&self) -> Result<(), String> {
            self.writes.fetch_add(1, AtomicOrdering::Relaxed);
            Ok(())
        }
    }

    struct RemovalTestEffects;

    impl DomainVerificationEffects for RemovalTestEffects {
        fn package_projection(
            &self,
            _package_name: &str,
        ) -> Result<DomainVerificationPackageProjection, String> {
            Err("Package projection must not be read by synchronous removal".to_owned())
        }

        fn is_linked_system_app(&self, _package_name: &str) -> Result<bool, String> {
            Err("SystemConfig must not be read by synchronous removal".to_owned())
        }

        fn is_compat_change_enabled(
            &self,
            _package_name: &str,
            _change_id: i64,
        ) -> Result<bool, String> {
            Err("PlatformCompat must not be read by synchronous removal".to_owned())
        }

        fn is_compat_change_enabled_for_parsed_package(
            &self,
            _package_name: &str,
            _target_sdk_version: i32,
            _change_id: i64,
        ) -> Result<bool, String> {
            Err("PlatformCompat must not be read by synchronous removal".to_owned())
        }

        fn has_permission(&self, _uid: i32, _pid: i32, _permission: &str) -> Result<bool, String> {
            Err("Permission must not be read by synchronous removal".to_owned())
        }

        fn is_approved_verifier(&self, _uid: i32) -> Result<bool, String> {
            Err("verifier identity must not be read by synchronous removal".to_owned())
        }

        fn filter_app_access(
            &self,
            _package_name: &str,
            _uid: i32,
            _user_id: i32,
        ) -> Result<bool, String> {
            Err("Package visibility must not be read by synchronous removal".to_owned())
        }

        fn user_exists(&self, _user_id: i32) -> Result<bool, String> {
            Err("User state must not be read by synchronous removal".to_owned())
        }

        fn all_user_ids(&self) -> Result<Vec<i32>, String> {
            Err("User state must not be read by synchronous removal".to_owned())
        }

        fn verifier_snapshot(&self) -> Result<DomainVerificationVerifierSnapshot, String> {
            Err("verifier selection must not be read by synchronous removal".to_owned())
        }

        fn verification_broadcast_timeout_millis(&self) -> Result<i64, String> {
            Err("Settings.Global must not be read by synchronous removal".to_owned())
        }

        fn add_temporary_allowlist(
            &self,
            _request: DomainVerificationTemporaryAllowlist,
        ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            Err("DeviceIdle must not be called by synchronous removal".into())
        }

        fn send_verification_broadcast(
            &self,
            _request: VerificationBroadcast,
        ) -> Result<(), String> {
            Err("Broadcast must not be called by synchronous removal".to_owned())
        }

        fn translate_shell_user(
            &self,
            _calling_uid: i32,
            _calling_pid: i32,
            _requested_user_id: i32,
            _allow_all: bool,
            _operation: &str,
        ) -> Result<i32, String> {
            Err("ActivityManager must not be called by synchronous removal".to_owned())
        }

        fn diagnostic(&self, _message: &str) {}
    }

    struct InstallTestEffects;

    impl DomainVerificationEffects for InstallTestEffects {
        fn package_projection(
            &self,
            _package_name: &str,
        ) -> Result<DomainVerificationPackageProjection, String> {
            Err("install transaction must not query Package live state".to_owned())
        }

        fn is_linked_system_app(&self, _package_name: &str) -> Result<bool, String> {
            Ok(false)
        }

        fn is_compat_change_enabled(
            &self,
            _package_name: &str,
            _change_id: i64,
        ) -> Result<bool, String> {
            Err("install transaction must not evaluate compat against live Package".to_owned())
        }

        fn is_compat_change_enabled_for_parsed_package(
            &self,
            _package_name: &str,
            target_sdk_version: i32,
            change_id: i64,
        ) -> Result<bool, String> {
            if target_sdk_version != 34 {
                return Err("test expected the incoming target SDK".to_owned());
            }
            Ok(change_id == RESTRICT_DOMAINS_CHANGE_ID)
        }

        fn has_permission(&self, _uid: i32, _pid: i32, _permission: &str) -> Result<bool, String> {
            Err("Permission must not be read by install preparation".to_owned())
        }

        fn is_approved_verifier(&self, _uid: i32) -> Result<bool, String> {
            Err("verifier identity must not be read by install preparation".to_owned())
        }

        fn filter_app_access(
            &self,
            _package_name: &str,
            _uid: i32,
            _user_id: i32,
        ) -> Result<bool, String> {
            Err("Package visibility must not be read by install preparation".to_owned())
        }

        fn user_exists(&self, _user_id: i32) -> Result<bool, String> {
            Err("User state must not be read by install preparation".to_owned())
        }

        fn all_user_ids(&self) -> Result<Vec<i32>, String> {
            Err("User state must not be read by install preparation".to_owned())
        }

        fn verifier_snapshot(&self) -> Result<DomainVerificationVerifierSnapshot, String> {
            Err("verifier selection must not run before install acknowledgement".to_owned())
        }

        fn verification_broadcast_timeout_millis(&self) -> Result<i64, String> {
            Err("Settings.Global must not run before install acknowledgement".to_owned())
        }

        fn add_temporary_allowlist(
            &self,
            _request: DomainVerificationTemporaryAllowlist,
        ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            Err("DeviceIdle must not run before install acknowledgement".into())
        }

        fn send_verification_broadcast(
            &self,
            _request: VerificationBroadcast,
        ) -> Result<(), String> {
            Err("Broadcast must not run before install acknowledgement".to_owned())
        }

        fn translate_shell_user(
            &self,
            _calling_uid: i32,
            _calling_pid: i32,
            _requested_user_id: i32,
            _allow_all: bool,
            _operation: &str,
        ) -> Result<i32, String> {
            Err("ActivityManager must not be read by install preparation".to_owned())
        }

        fn diagnostic(&self, _message: &str) {}
    }

    fn persisted_package(package_name: &str, domain_set_id: &str) -> PackageDomainState {
        PackageDomainState {
            package_name: package_name.to_owned(),
            domain_set_id: domain_set_id.to_owned(),
            has_auto_verify_domains: true,
            state_map: BTreeMap::from([("example.com".to_owned(), STATE_SUCCESS)]),
            unnamed_domain_state: None,
            user_states: BTreeMap::new(),
            backup_signature_hash: None,
        }
    }

    fn removal_runtime(
        state: PersistedDomainState,
    ) -> (
        Arc<DomainVerificationRuntime>,
        Arc<CountingScheduler>,
        Arc<CountingSettingsAttachment>,
    ) {
        let scheduler = Arc::new(CountingScheduler::default());
        let attachment = Arc::new(CountingSettingsAttachment::default());
        let runtime = DomainVerificationRuntime::new_unattached(
            scheduler.clone(),
            Arc::new(RemovalTestEffects),
        ).unwrap();
        runtime.restore_package_settings(state).unwrap();
        runtime
            .attach_package_settings_attachment(attachment.clone())
            .unwrap();
        (runtime, scheduler, attachment)
    }

    fn install_runtime(
        state: PersistedDomainState,
    ) -> (
        Arc<DomainVerificationRuntime>,
        Arc<CountingScheduler>,
        Arc<CountingSettingsAttachment>,
    ) {
        let scheduler = Arc::new(CountingScheduler::default());
        let attachment = Arc::new(CountingSettingsAttachment::default());
        let runtime = DomainVerificationRuntime::new_unattached(
            scheduler.clone(),
            Arc::new(InstallTestEffects),
        ).unwrap();
        runtime.restore_package_settings(state).unwrap();
        runtime
            .attach_package_settings_attachment(attachment.clone())
            .unwrap();
        (runtime, scheduler, attachment)
    }

    fn parsed_install_facts(
        package_name: &str,
        domain_set_id: &str,
        signature: Option<&str>,
        version_code: i64,
        hosts: &[&str],
    ) -> DomainVerificationParsedPackageInstallFacts {
        DomainVerificationParsedPackageInstallFacts {
            projection: DomainVerificationPackageProjection {
                package_name: package_name.to_owned(),
                domain_set_id: domain_set_id.to_owned(),
                signature_sha256: signature.map(str::to_owned),
                system_package: false,
                intent_filters: vec![DomainVerificationPackageIntentFilter {
                    auto_verify: true,
                    has_default_category: true,
                    handles_web_uris: true,
                    handles_auto_verify_web_uris: true,
                    hosts: hosts.iter().map(|host| (*host).to_owned()).collect(),
                }],
                user_states: vec![DomainVerificationPackageUserState {
                    user_id: 10,
                    installed: true,
                    enabled: true,
                    suspended: false,
                    instant_app: false,
                    first_install_time_millis: 123,
                }],
            },
            version_code,
            target_sdk_version: 34,
        }
    }

    fn candidate(component: &str, declaration_order: i32) -> NativeDomainCandidate {
        NativeDomainCandidate {
            packageName: "com.android.test.links".to_owned(),
            componentName: component.to_owned(),
            declarationOrder: declaration_order,
            autoResolutionAllowed: true,
        }
    }

    #[test]
    fn last_declared_keeps_first_resolver_candidate_when_indexes_tie() {
        let mut candidates = vec![
            candidate("com.android.test.links/.First", 7),
            candidate("com.android.test.links/.Second", 7),
            candidate("com.android.test.links/.Earlier", 3),
        ];

        retain_last_declared(&mut candidates);

        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].componentName, "com.android.test.links/.First");
        assert_eq!(candidates[0].declarationOrder, 7);
    }

    #[test]
    fn compose_live_projection_keeps_each_owner_input_separate() {
        let mut legacy_users = BTreeMap::new();
        legacy_users.insert(10, super::super::state::LEGACY_ALWAYS);
        let package = compose_native_domain_package(
            DomainVerificationPackageProjection {
                package_name: "com.android.test.links".to_owned(),
                domain_set_id: "01234567-89ab-cdef-0123-456789abcdef".to_owned(),
                signature_sha256: Some("signing-digest".to_owned()),
                system_package: true,
                intent_filters: vec![DomainVerificationPackageIntentFilter {
                    auto_verify: true,
                    has_default_category: true,
                    handles_web_uris: true,
                    handles_auto_verify_web_uris: true,
                    hosts: vec!["example.com".to_owned()],
                }],
                user_states: vec![DomainVerificationPackageUserState {
                    user_id: 10,
                    installed: true,
                    enabled: true,
                    suspended: false,
                    instant_app: false,
                    first_install_time_millis: 123,
                }],
            },
            true,
            true,
            false,
            LegacyState {
                verification_status: Some(super::super::state::LEGACY_ALWAYS),
                user_states: legacy_users,
                attached: false,
            },
        )
        .unwrap();

        assert!(package.systemPackage);
        assert!(package.linkedSystemApp);
        assert!(package.restrictDomains);
        assert!(!package.settingsApiV2);
        assert_eq!(
            package.legacyVerificationStatus,
            super::super::state::LEGACY_ALWAYS
        );
        assert_eq!(package.legacyUserIds, vec![10]);
        assert_eq!(package.legacyUserStates, vec![super::super::state::LEGACY_ALWAYS]);
        assert_eq!(
            package.intentFilters[0].hosts,
            vec!["example.com".to_owned()]
        );
        assert_eq!(package.userStates[0].firstInstallTimeMillis, 123);
    }

    #[test]
    fn verifier_snapshot_rejects_proxy_components_from_different_packages() {
        let snapshot = DomainVerificationVerifierSnapshot {
            v1: Some(
                DomainVerificationVerifierComponent::new(
                    "com.android.v1".to_owned(),
                    "com.android.v1.Verifier".to_owned(),
                )
                .unwrap(),
            ),
            v2: Some(
                DomainVerificationVerifierComponent::new(
                    "com.android.v2".to_owned(),
                    "com.android.v2.Verifier".to_owned(),
                )
                .unwrap(),
            ),
        };

        assert!(snapshot.validate().is_err());
    }

    #[test]
    fn package_removal_prepare_and_ack_keep_outer_settings_and_live_state_coherent() {
        let package_name = "com.android.test.links";
        let mut state = PersistedDomainState::default();
        state.active.insert(
            package_name.to_owned(),
            persisted_package(package_name, "01234567-89ab-cdef-0123-456789abcdef"),
        );
        state.restored.insert(
            package_name.to_owned(),
            persisted_package(package_name, "fedcba98-7654-3210-fedc-ba9876543210"),
        );
        state.legacy.insert(
            Some(package_name.to_owned()),
            LegacyState {
                verification_status: None,
                user_states: BTreeMap::from([(10, super::super::state::LEGACY_ALWAYS)]),
                attached: false,
            },
        );
        let (runtime, scheduler, attachment) = removal_runtime(state);

        let transaction = runtime
            .prepare_package_removal_settings_transaction(package_name)
            .unwrap();
        assert_eq!(transaction.package_name(), package_name);
        let committed = DomainVerificationSettingsCodec::decode_package_settings(
            transaction.settings_fragments(),
        )
        .expect("post-delete fragments must remain valid Package settings sections");

        assert!(!committed.active.contains_key(package_name));
        assert!(!committed.restored.contains_key(package_name));
        // API-34 clearPackage deliberately leaves the separate legacy per-user store intact.
        assert!(committed.legacy.contains_key(&Some(package_name.to_owned())));
        let live_before_ack = runtime.package_settings_state().unwrap();
        assert!(live_before_ack.active.contains_key(package_name));
        assert!(live_before_ack.restored.contains_key(package_name));
        assert!(live_before_ack.legacy.contains_key(&Some(package_name.to_owned())));
        assert_eq!(attachment.writes.load(AtomicOrdering::Relaxed), 0);

        runtime
            .acknowledge_package_removal_settings_transaction(transaction)
            .unwrap();
        let live = runtime.package_settings_state().unwrap();
        assert!(!live.active.contains_key(package_name));
        assert!(!live.restored.contains_key(package_name));
        assert!(live.legacy.contains_key(&Some(package_name.to_owned())));
        assert_eq!(attachment.writes.load(AtomicOrdering::Relaxed), 1);
        assert_eq!(scheduler.posts.load(AtomicOrdering::Relaxed), 0);
    }

    #[test]
    fn failed_outer_package_commit_drops_removal_without_changing_live_domain_state() {
        let package_name = "com.android.test.links";
        let mut state = PersistedDomainState::default();
        state.active.insert(
            package_name.to_owned(),
            persisted_package(package_name, "01234567-89ab-cdef-0123-456789abcdef"),
        );
        let (runtime, scheduler, attachment) = removal_runtime(state);

        let transaction = runtime
            .prepare_package_removal_settings_transaction(package_name)
            .unwrap();
        drop(transaction);

        assert!(runtime
            .package_settings_state()
            .unwrap()
            .active
            .contains_key(package_name));
        assert_eq!(attachment.writes.load(AtomicOrdering::Relaxed), 0);
        assert_eq!(scheduler.posts.load(AtomicOrdering::Relaxed), 0);
    }

    #[test]
    fn new_install_prepare_restores_and_trims_state_but_only_ack_publishes_live() {
        let package_name = "com.android.test.links";
        let domain_set_id = "01234567-89ab-cdef-0123-456789abcdef";
        let mut restored = persisted_package(package_name, "fedcba98-7654-3210-fedc-ba9876543210");
        restored.backup_signature_hash = Some("current-signature".to_owned());
        restored
            .state_map
            .insert("removed.example".to_owned(), STATE_DENIED);
        let mut state = PersistedDomainState::default();
        state.restored.insert(package_name.to_owned(), restored);
        let (runtime, scheduler, attachment) = install_runtime(state);
        let operation = DomainVerificationPackageInstallOperation::NewPackage {
            new_package: parsed_install_facts(
                package_name,
                domain_set_id,
                Some("current-signature"),
                7,
                &["example.com"],
            ),
        };

        let dropped = runtime
            .prepare_package_install_settings_transaction(vec![operation.clone()])
            .unwrap();
        drop(dropped);
        let live_after_drop = runtime.package_settings_state().unwrap();
        assert!(live_after_drop.restored.contains_key(package_name));
        assert!(!live_after_drop.active.contains_key(package_name));
        assert_eq!(attachment.writes.load(AtomicOrdering::Relaxed), 0);
        assert_eq!(scheduler.posts.load(AtomicOrdering::Relaxed), 0);

        let transaction = runtime
            .prepare_package_install_settings_transaction(vec![operation])
            .unwrap();
        assert_eq!(transaction.package_names(), &[package_name.to_owned()]);
        let committed = DomainVerificationSettingsCodec::decode_package_settings(
            transaction.settings_fragments(),
        )
        .unwrap();
        let committed_package = committed.active.get(package_name).unwrap();
        assert_eq!(committed_package.domain_set_id, domain_set_id);
        assert_eq!(
            committed_package.state_map.get("example.com"),
            Some(&STATE_SUCCESS)
        );
        assert!(!committed_package.state_map.contains_key("removed.example"));
        assert!(!committed.restored.contains_key(package_name));
        assert!(runtime
            .package_settings_state()
            .unwrap()
            .restored
            .contains_key(package_name));

        runtime
            .acknowledge_package_install_settings_transaction(transaction)
            .unwrap();
        let live = runtime.package_settings_state().unwrap();
        assert_eq!(
            live.active.get(package_name).unwrap().domain_set_id,
            domain_set_id
        );
        assert!(!live.restored.contains_key(package_name));
        assert_eq!(attachment.writes.load(AtomicOrdering::Relaxed), 1);
        assert_eq!(scheduler.posts.load(AtomicOrdering::Relaxed), 0);
    }

    #[test]
    fn fresh_install_rejects_mismatched_restore_and_applies_legacy_migration() {
        let package_name = "com.android.test.links";
        let domain_set_id = "01234567-89ab-cdef-0123-456789abcdef";
        let mut restored = persisted_package(package_name, "fedcba98-7654-3210-fedc-ba9876543210");
        restored.backup_signature_hash = Some("different-signature".to_owned());
        restored
            .state_map
            .insert("example.com".to_owned(), STATE_DENIED);
        let mut state = PersistedDomainState::default();
        state.restored.insert(package_name.to_owned(), restored);
        state.legacy.insert(
            Some(package_name.to_owned()),
            LegacyState {
                verification_status: Some(super::super::state::LEGACY_ALWAYS),
                user_states: BTreeMap::from([(10, super::super::state::LEGACY_ALWAYS)]),
                attached: false,
            },
        );
        let (runtime, scheduler, attachment) = install_runtime(state);

        let transaction = runtime
            .prepare_package_install_settings_transaction(vec![
                DomainVerificationPackageInstallOperation::NewPackage {
                    new_package: parsed_install_facts(
                        package_name,
                        domain_set_id,
                        Some("current-signature"),
                        7,
                        &["example.com"],
                    ),
                },
            ])
            .unwrap();
        let committed = DomainVerificationSettingsCodec::decode_package_settings(
            transaction.settings_fragments(),
        )
        .unwrap();
        let package = committed.active.get(package_name).unwrap();
        assert_eq!(package.state_map.get("example.com"), Some(&STATE_MIGRATED));
        assert!(package
            .user_states
            .get(&10)
            .unwrap()
            .enabled_hosts
            .contains("example.com"));
        assert!(!committed.restored.contains_key(package_name));
        drop(transaction);
        assert!(runtime
            .package_settings_state()
            .unwrap()
            .restored
            .contains_key(package_name));
        assert_eq!(attachment.writes.load(AtomicOrdering::Relaxed), 0);
        assert_eq!(scheduler.posts.load(AtomicOrdering::Relaxed), 0);
    }

    #[test]
    fn update_prepare_migrates_only_aosp_states_and_web_choices_with_new_id() {
        let package_name = "com.android.test.links";
        let old_id = "01234567-89ab-cdef-0123-456789abcdef";
        let new_id = "fedcba98-7654-3210-fedc-ba9876543210";
        let mut old_state = persisted_package(package_name, old_id);
        old_state
            .state_map
            .insert("removed.example".to_owned(), STATE_DENIED);
        old_state.user_states.insert(
            10,
            super::super::state::UserSelectionState {
                user_id: 10,
                enabled_hosts: BTreeSet::from([
                    "example.com".to_owned(),
                    "removed.example".to_owned(),
                ]),
                link_handling_allowed: false,
            },
        );
        let mut state = PersistedDomainState::default();
        state.active.insert(package_name.to_owned(), old_state);
        let (runtime, scheduler, attachment) = install_runtime(state);
        let old_package = parsed_install_facts(
            package_name,
            old_id,
            Some("old-signature"),
            6,
            &["example.com", "removed.example"],
        );
        let mut old_facts = runtime
            .compose_parsed_install_package_facts(&old_package)
            .unwrap();
        inject_legacy_facts(&runtime.authority(), &mut old_facts);
        runtime.authority().add_package(old_facts).unwrap();

        let transaction = runtime
            .prepare_package_install_settings_transaction(vec![
                DomainVerificationPackageInstallOperation::UpdatePackage {
                    old_package,
                    new_package: parsed_install_facts(
                        package_name,
                        new_id,
                        Some("rotated-signature"),
                        7,
                        &["example.com", "new.example"],
                    ),
                },
            ])
            .unwrap();
        let committed = DomainVerificationSettingsCodec::decode_package_settings(
            transaction.settings_fragments(),
        )
        .unwrap();
        let next = committed.active.get(package_name).unwrap();
        assert_eq!(next.domain_set_id, new_id);
        assert_eq!(next.state_map.get("example.com"), Some(&STATE_SUCCESS));
        assert_eq!(next.state_map.get("new.example"), Some(&STATE_NO_RESPONSE));
        assert!(!next.state_map.contains_key("removed.example"));
        let user = next.user_states.get(&10).unwrap();
        assert_eq!(
            user.enabled_hosts,
            BTreeSet::from(["example.com".to_owned()])
        );
        assert!(!user.link_handling_allowed);
        assert_eq!(
            runtime
                .package_settings_state()
                .unwrap()
                .active
                .get(package_name)
                .unwrap()
                .domain_set_id,
            old_id
        );

        runtime
            .acknowledge_package_install_settings_transaction(transaction)
            .unwrap();
        let live = runtime.package_settings_state().unwrap();
        assert_eq!(live.active.get(package_name).unwrap().domain_set_id, new_id);
        assert_eq!(attachment.writes.load(AtomicOrdering::Relaxed), 1);
        assert_eq!(scheduler.posts.load(AtomicOrdering::Relaxed), 0);
    }

    #[test]
    fn install_prepare_fails_closed_on_missing_signing_or_stale_update_generation() {
        let package_name = "com.android.test.links";
        let old_id = "01234567-89ab-cdef-0123-456789abcdef";
        let new_id = "fedcba98-7654-3210-fedc-ba9876543210";
        let (runtime, scheduler, attachment) = install_runtime(PersistedDomainState::default());
        let missing_signing = runtime.prepare_package_install_settings_transaction(vec![
            DomainVerificationPackageInstallOperation::NewPackage {
                new_package: parsed_install_facts(package_name, new_id, None, 7, &["example.com"]),
            },
        ]);
        assert!(matches!(missing_signing.unwrap_err(),
            DomainVerificationError::Existing(message) if message.contains("signing digest")));

        let missing_old_state = runtime.prepare_package_install_settings_transaction(vec![
            DomainVerificationPackageInstallOperation::UpdatePackage {
                old_package: parsed_install_facts(
                    package_name,
                    old_id,
                    Some("old-signature"),
                    6,
                    &["example.com"],
                ),
                new_package: parsed_install_facts(
                    package_name,
                    new_id,
                    Some("new-signature"),
                    7,
                    &["example.com"],
                ),
            },
        ]);
        assert!(matches!(missing_old_state.unwrap_err(),
            DomainVerificationError::Existing(message) if message.contains("missing attached old state")));
        assert_eq!(attachment.writes.load(AtomicOrdering::Relaxed), 0);
        assert_eq!(scheduler.posts.load(AtomicOrdering::Relaxed), 0);
        assert!(runtime.package_settings_state().unwrap().active.is_empty());
    }

    #[test]
    fn asynchronous_package_settings_mutations_are_rejected_before_queue_acceptance() {
        let (runtime, scheduler, attachment) = removal_runtime(PersistedDomainState::default());

        for event in [
            DomainVerificationPackageLifecycleEvent::PackageAdded {
                package_name: "com.android.test.links".to_owned(),
            },
            DomainVerificationPackageLifecycleEvent::PackageUpdated {
                package_name: "com.android.test.links".to_owned(),
            },
            DomainVerificationPackageLifecycleEvent::PackageRemoved {
                package_name: "com.android.test.links".to_owned(),
            },
        ] {
            let error = runtime
                .post_package_lifecycle(event)
                .unwrap_err();
            assert!(error.contains("prepare/commit/ack settings transaction"));
        }
        assert_eq!(scheduler.posts.load(AtomicOrdering::Relaxed), 0);
        assert_eq!(attachment.writes.load(AtomicOrdering::Relaxed), 0);
    }

    #[test]
    fn verification_payloads_preserve_distinct_v1_extras_and_v2_request_shapes() {
        let component = DomainVerificationVerifierComponent::new(
            "com.android.verifier".to_owned(),
            "com.android.verifier.DomainReceiver".to_owned(),
        )
        .unwrap();
        let v1 = LegacyVerificationRequest {
            verification_id: 42,
            package_name: "com.android.test.links".to_owned(),
            hosts: "example.com wild.example.com".to_owned(),
        };
        let v1_payload = DomainVerificationBroadcastPayloadCodec::encode_v1(&v1).unwrap();
        let mut expected_v1 = b"NDVP\x01".to_vec();
        expected_v1.extend_from_slice(&42_i32.to_le_bytes());
        for value in [
            "https",
            "example.com wild.example.com",
            "com.android.test.links",
        ] {
            expected_v1.extend_from_slice(&(value.len() as u32).to_le_bytes());
            expected_v1.extend_from_slice(value.as_bytes());
        }
        assert_eq!(v1_payload.bytes(), expected_v1);
        assert_eq!(
            DomainVerificationBroadcastPayloadCodec::decode_v1(&v1_payload).unwrap(),
            v1
        );
        let v1_broadcast = VerificationBroadcast::v1(
            component.clone(),
            v1,
            broadcast_options(10_000, REASON_DOMAIN_VERIFICATION_V1),
        )
        .unwrap();
        assert_eq!(v1_broadcast.action, ACTION_INTENT_FILTER_NEEDS_VERIFICATION);
        assert_eq!(v1_broadcast.component, component);
        assert_eq!(v1_broadcast.user_id, USER_SYSTEM);
        assert_eq!(v1_broadcast.receiver_flags, FLAG_RECEIVER_FOREGROUND);
        assert_eq!(
            v1_broadcast.options.temporary_allowlist_reason_code,
            REASON_DOMAIN_VERIFICATION_V1
        );
        let v1_allowlist = temporary_allowlist(&component, 10_000, REASON_DOMAIN_VERIFICATION_V1);
        assert_eq!(v1_allowlist.calling_uid, DOMAIN_VERIFICATION_SYSTEM_UID);
        assert_eq!(v1_allowlist.user_id, USER_SYSTEM);
        assert!(v1_allowlist.sync);
        assert_eq!(v1_allowlist.reason_tag, "domain verification agent");

        let v2_names = vec![
            "com.android.test.one".to_owned(),
            "com.android.test.two".to_owned(),
        ];
        let v2_payload = DomainVerificationBroadcastPayloadCodec::encode_v2(&v2_names).unwrap();
        let mut expected_v2 = b"NDVP\x02".to_vec();
        expected_v2.extend_from_slice(&2_u32.to_le_bytes());
        for value in &v2_names {
            expected_v2.extend_from_slice(&(value.len() as u32).to_le_bytes());
            expected_v2.extend_from_slice(value.as_bytes());
        }
        assert_eq!(v2_payload.bytes(), expected_v2);
        assert_eq!(
            DomainVerificationBroadcastPayloadCodec::decode_v2(&v2_payload).unwrap(),
            v2_names.iter().cloned().collect()
        );
        let v2_broadcast = VerificationBroadcast::v2(
            DomainVerificationVerifierComponent::new(
                "com.android.verifier".to_owned(),
                "com.android.verifier.DomainReceiver".to_owned(),
            )
            .unwrap(),
            &v2_names,
            broadcast_options(10_000, REASON_DOMAIN_VERIFICATION_V2),
        )
        .unwrap();
        assert_eq!(v2_broadcast.action, ACTION_DOMAINS_NEED_VERIFICATION);
        assert_eq!(
            v2_broadcast.options.temporary_allowlist_reason_code,
            REASON_DOMAIN_VERIFICATION_V2
        );
    }
}

fn append_debug_owners(
    output: &mut String,
    authority: &DomainAuthority,
    facts_by_package: &BTreeMap<String, PackageFacts>,
    domain: &str,
    users: &[i32],
    indent: usize,
) -> Result<(), DomainVerificationError> {
    let prefix = " ".repeat(indent);
    output.push_str(&format!("{prefix}{domain}:\n"));
    if users.is_empty() {
        output.push_str(&format!("{prefix}  none\n"));
        return Ok(());
    }
    for &user_id in users {
        let grouped = authority.debug_owners(domain, user_id, facts_by_package)?;
        if grouped.is_empty() {
            continue;
        }
        output.push_str(&format!("{prefix}  User {user_id}:\n"));
        for (level, packages) in grouped {
            output.push_str(&format!(
                "{prefix}    {}[{level}]:\n",
                approval_debug(level)
            ));
            if packages.is_empty() {
                output.push_str(&format!("{prefix}      none\n"));
            } else {
                for package in packages {
                    output.push_str(&format!("{prefix}      {package}\n"));
                }
            }
        }
    }
    Ok(())
}

fn approval_debug(level: i32) -> &'static str {
    match level {
        APPROVAL_NOT_INSTALLED => "NOT_INSTALLED",
        APPROVAL_DISABLED => "DISABLED",
        APPROVAL_UNDECLARED => "UNDECLARED",
        APPROVAL_UNVERIFIED => "UNVERIFIED",
        APPROVAL_NONE => "NONE",
        APPROVAL_LEGACY_ASK => "LEGACY_ASK",
        APPROVAL_LEGACY_ALWAYS => "LEGACY_ALWAYS",
        APPROVAL_SELECTION => "USER_SELECTION",
        APPROVAL_VERIFIED => "VERIFIED",
        APPROVAL_INSTANT_APP => "INSTANT_APP",
        _ => "UNKNOWN",
    }
}

fn shell_result(exit_code: i32, stdout: String, stderr: String) -> NativeShellResult {
    NativeShellResult {
        exitCode: exit_code,
        stdout,
        stderr,
    }
}

fn split_options(
    args: &[String],
    valued_options: &[&str],
) -> Result<(BTreeMap<String, String>, Vec<String>), String> {
    let mut options = BTreeMap::new();
    let mut remaining = Vec::new();
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        if valued_options.contains(&arg.as_str()) {
            index += 1;
            let value = args
                .get(index)
                .ok_or_else(|| format!("Error: {arg} requires value"))?;
            options.insert(arg.clone(), value.clone());
        } else if arg.starts_with('-') {
            return Err(format!("Error: unknown option: {arg}"));
        } else {
            remaining.extend_from_slice(&args[index..]);
            break;
        }
        index += 1;
    }
    Ok((options, remaining))
}

fn parse_shell_user(
    options: &BTreeMap<String, String>,
    effects: &dyn DomainVerificationEffects,
    uid: i32,
    pid: i32,
    allow_all: bool,
    operation: &str,
) -> Result<i32, String> {
    let value = options
        .get("--user")
        .ok_or_else(|| "Error: User ID not specified".to_owned())?;
    let requested = match value.as_str() {
        "all" => -1,
        "current" | "cur" => -2,
        _ => value
            .parse()
            .map_err(|_| format!("invalid user: {value}"))?,
    };
    effects.translate_shell_user(uid, pid, requested, allow_all, operation)
}

fn parse_bool(value: &str) -> Result<bool, String> {
    match value.to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("{value} is not a valid boolean")),
    }
}

fn parse_state(value: &str) -> Result<i32, String> {
    match value {
        "STATE_NO_RESPONSE" | "0" => Ok(STATE_NO_RESPONSE),
        "STATE_SUCCESS" | "1" => Ok(STATE_SUCCESS),
        "STATE_APPROVED" | "2" => Ok(STATE_APPROVED),
        "STATE_DENIED" | "3" => Ok(STATE_DENIED),
        _ => Err(format!("Invalid state option: {value}")),
    }
}

fn parse_domains(values: &[String]) -> Option<BTreeSet<String>> {
    let domains: BTreeSet<_> = values.iter().cloned().collect();
    if domains.len() == 1 && domains.contains("all") {
        None
    } else {
        Some(domains)
    }
}

fn state_debug(state: i32) -> String {
    match state {
        STATE_NO_RESPONSE => "none".to_owned(),
        STATE_SUCCESS => "verified".to_owned(),
        STATE_APPROVED => "approved".to_owned(),
        STATE_DENIED => "denied".to_owned(),
        STATE_MIGRATED => "migrated".to_owned(),
        STATE_RESTORED => "restored".to_owned(),
        STATE_LEGACY_FAILURE => "legacy_failure".to_owned(),
        STATE_SYS_CONFIG => "system_configured".to_owned(),
        value => value.to_string(),
    }
}

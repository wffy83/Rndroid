// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned API-34 `PermissionPolicyService` projection.
//!
//! This is intentionally a narrow local authority: Package keeps the live snapshot, PackageList
//! observer registry, PackageSender order, and Settings persistence order.  It has no Permission
//! grants, AppOps modes, User lifecycle, Storage policy, broadcast queue, or PermissionController
//! state.  The system-server host can adapt these types to PermissionPolicy's traits without
//! making the Package crate depend back on the Permission crate.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{
    ManifestRequestedPermissions, PackageListObserver, PackageMutationLock, PackageSnapshotAuthority,
    PackageSystemDataLoaderRemovalPackageCallbacksEndpoint,
};
use native_framework::native_atomic_file::open_atomic_read;
use native_framework::native_handler_runtime::{
    uptime_millis, CallbackFailure, Handler, MessageOptions, ObjectToken, TypedEventDispatcher, TypedHandler,
};
use native_permission_persistence::{
    RuntimePermissionRecord, RuntimePermissionsDocument, RuntimePermissionsPersistence,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
#[cfg(not(target_os = "android"))]
use xml::reader::{EventReader, XmlEvent as ReaderEvent};

const PER_USER_RANGE: i32 = 100_000;
const INITIAL_RUNTIME_PERMISSIONS_VERSION: i32 = 0;
const UPGRADE_RUNTIME_PERMISSIONS_VERSION: i32 = -1;
const RUNTIME_PERMISSION_WRITE_DELAY_MIN_MILLIS: u64 = 700;
const RUNTIME_PERMISSION_WRITE_DELAY_SPAN_MILLIS: u64 = 600;
const RUNTIME_PERMISSION_WRITE_MAX_DELAY_MILLIS: u64 = 2_000;
const WHAT_RUNTIME_PERMISSION_DEBOUNCE: i32 = 1;
const WHAT_RUNTIME_PERMISSION_PACKAGE_SNAPSHOT: i32 = 2;
const WHAT_RUNTIME_PERMISSION_PERSIST: i32 = 3;

static RUNTIME_PERMISSION_WRITE_JITTER: AtomicU64 = AtomicU64::new(0x9e37_79b9_7f4a_7c15);

fn runtime_permissions_diagnostic(message: String) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, message))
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


/// Package facts for one installed package/user pair used by PermissionPolicy.
///
/// The fields are copied from one live Package snapshot query only.  A caller must not cache the
/// value across a Package mutation; it owns no registry or Permission state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackagePermissionPolicyPackageSnapshot {
    package_name: String,
    user_id: u32,
    uid: u32,
    app_id: u32,
    target_sdk_version: i32,
    requested_permissions: ManifestRequestedPermissions,
    request_legacy_external_storage: Option<bool>,
    preserve_legacy_external_storage: Option<bool>,
}

impl PackagePermissionPolicyPackageSnapshot {
    pub(crate) fn from_live_package(
        package_name: String,
        user_id: u32,
        uid: u32,
        app_id: u32,
        target_sdk_version: i32,
        requested_permissions: ManifestRequestedPermissions,
        legacy_external_storage_declarations: (Option<bool>, Option<bool>),
    ) -> Self {
        let (request_legacy_external_storage, preserve_legacy_external_storage) =
            legacy_external_storage_declarations;
        Self {
            package_name,
            user_id,
            uid,
            app_id,
            target_sdk_version,
            requested_permissions,
            request_legacy_external_storage,
            preserve_legacy_external_storage,
        }
    }
    /// Exact Package name from the active Package record.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Android user that scoped the Package query.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// Full Android UID for this package/user pair.
    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// Package Settings appId, including a shared-user appId when applicable.
    pub fn app_id(&self) -> u32 {
        self.app_id
    }

    /// Exact manifest target SDK.
    pub fn target_sdk_version(&self) -> i32 {
        self.target_sdk_version
    }

    /// Manifest-requested permissions in declaration order.
    pub fn requested_permissions(&self) -> &[String] {
        self.requested_permissions.names()
    }

    /// Moves the package-owned projection data into the policy operation.
    pub(crate) fn into_package_name_and_permissions(self)
        -> (String, ManifestRequestedPermissions) {
        (self.package_name, self.requested_permissions)
    }

    /// Raw `android:requestLegacyExternalStorage` declaration; `None` means absent.
    ///
    /// Package exposes the declaration rather than resolving D05's scoped-storage policy.  A
    /// PermissionPolicy bridge which needs API-34 `ApplicationInfo` flag semantics can use
    /// [`Self::requested_legacy_external_storage`], while Storage retains all mount, FBE,
    /// forced-scoped-storage, and legacy-mode truth.
    pub fn request_legacy_external_storage(&self) -> Option<bool> {
        self.request_legacy_external_storage
    }

    /// API-34 `ApplicationInfo.hasRequestedLegacyExternalStorage()` manifest flag.
    pub fn requested_legacy_external_storage(&self) -> bool {
        self.request_legacy_external_storage == Some(true)
    }

    /// Raw `android:preserveLegacyExternalStorage` declaration; `None` means absent.
    pub fn preserve_legacy_external_storage_declaration(&self) -> Option<bool> {
        self.preserve_legacy_external_storage
    }

    /// API-34 `ApplicationInfo` preserve-legacy manifest flag.
    pub fn preserve_legacy_external_storage(&self) -> bool {
        self.preserve_legacy_external_storage == Some(true)
    }
}

/// PackageList callback registered by the PermissionPolicy adapter.
///
/// Package invokes these on the existing PackageSender/PMS callback path.  It does not route
/// through a new queue, Handler, broadcast transport, or Permission-owned observer map.
pub trait PackagePermissionPolicyPackageObserver: Send + Sync + 'static {
    /// Reports an installed package after Package's added lifecycle has committed.
    fn on_package_added(&self, package_name: &str, app_id: u32) -> Result<(), String>;
    /// Reports a changed package after Package's replacement lifecycle has committed.
    fn on_package_changed(&self, package_name: &str, app_id: u32) -> Result<(), String>;
    /// Reports a removed package at Package's original post-broadcast observer point.
    fn on_package_removed(&self, package_name: &str, app_id: u32) -> Result<(), String>;
}

/// Receiver callback for a real D03-delivered package broadcast.
///
/// PermissionPolicy registers one receiver for `ACTION_PACKAGE_ADDED` and
/// `ACTION_PACKAGE_CHANGED`.  This is not a general broadcast registry: the original D03
/// BroadcastQueue remains the only delivery owner.
pub trait PackagePermissionPolicyPackageBroadcastObserver: Send + Sync + 'static {
    /// Consumes one D03-delivered added/changed broadcast UID.
    fn on_package_added_or_changed_broadcast(&self, uid: u32) -> Result<(), String>;
}

/// One PackageSetting/shared-user identity supplied to Permission's runtime-grant projection.
///
/// Package creates this only while it holds its live snapshot under the PMS mutation monitor.
/// Permission may validate and consume it, but neither the bridge nor Package may infer a
/// package from a UID or retain it across a Package generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageRuntimePermissionIdentity {
    package_name: String,
    app_id: u32,
    shared_user_name: Option<String>,
}

impl PackageRuntimePermissionIdentity {
    pub(crate) fn package(package_name: &str, app_id: u32) -> Result<Self, String> {
        if package_name.is_empty() {
            return Err("runtime-permission Package identity has an empty package name".to_owned());
        }
        if app_id >= PER_USER_RANGE as u32 {
            return Err(format!(
                "runtime-permission Package identity {package_name:?} has invalid appId {app_id}"
            ));
        }
        Ok(Self {
            package_name: package_name.to_owned(),
            app_id,
            shared_user_name: None,
        })
    }

    pub(crate) fn shared(
        package_name: &str,
        app_id: u32,
        shared_user_name: &str,
    ) -> Result<Self, String> {
        let mut identity = Self::package(package_name, app_id)?;
        if shared_user_name.is_empty() {
            return Err(format!(
                "runtime-permission Package identity {package_name:?} has an empty shared-user name"
            ));
        }
        identity.shared_user_name = Some(shared_user_name.to_owned());
        Ok(identity)
    }

    /// Exact PackageSetting package name.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Exact PackageSetting appId, including the shared-user appId when applicable.
    pub fn app_id(&self) -> u32 {
        self.app_id
    }

    /// Package Settings shared-user name, if this package belongs to one.
    pub fn shared_user_name(&self) -> Option<&str> {
        self.shared_user_name.as_deref()
    }
}

/// Permission-owned runtime-grant state copied only across one Package generation callback.
///
/// This deliberately excludes Package Settings' version, fingerprint, file location, recovery
/// receipts and write scheduling.  Package's physical writer may turn it into an XML document
/// for the duration of one pending write, but it never retains a Permission projection cache.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageRuntimePermissionGrantSnapshot {
    package_generation: u64,
    user_id: u32,
    package_permissions: BTreeMap<String, Vec<RuntimePermissionRecord>>,
    shared_user_permissions: BTreeMap<String, Vec<RuntimePermissionRecord>>,
}

impl PackageRuntimePermissionGrantSnapshot {
    /// Creates one Permission-owned grant snapshot returned through Integration's zero-state
    /// adapter. Package validates the generation and user again before staging a physical write.
    pub fn new(
        package_generation: u64,
        user_id: u32,
        package_permissions: BTreeMap<String, Vec<RuntimePermissionRecord>>,
        shared_user_permissions: BTreeMap<String, Vec<RuntimePermissionRecord>>,
    ) -> Result<Self, String> {
        if package_generation == 0 {
            return Err(
                "runtime-permission grant snapshot requires a non-zero Package generation"
                    .to_owned(),
            );
        }
        Ok(Self {
            package_generation,
            user_id,
            package_permissions,
            shared_user_permissions,
        })
    }

    pub(crate) fn from_document(
        package_generation: u64,
        user_id: u32,
        document: &RuntimePermissionsDocument,
    ) -> Result<Self, String> {
        if package_generation == 0 {
            return Err(
                "runtime-permission grant snapshot requires a non-zero Package generation"
                    .to_owned(),
            );
        }
        Ok(Self {
            package_generation,
            user_id,
            package_permissions: document.package_permissions().clone(),
            shared_user_permissions: document.shared_user_permissions().clone(),
        })
    }

    /// Package generation under which every identity and grant row was selected.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    /// Android user whose grant state this represents.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// Permission-owned package grant/flag rows.
    pub fn package_permissions(&self) -> &BTreeMap<String, Vec<RuntimePermissionRecord>> {
        &self.package_permissions
    }

    /// Permission-owned shared-user grant/flag rows.
    pub fn shared_user_permissions(&self) -> &BTreeMap<String, Vec<RuntimePermissionRecord>> {
        &self.shared_user_permissions
    }
}

/// One zero-state consumer of Permission's live runtime-grant projection.
///
/// The system-server bridge wraps exactly one
/// `PermissionRuntimePermissionPersistenceProjection`.  It holds no Package data, grant cache,
/// file state, lock or generation of its own: each callback receives the current Package
/// generation and identity list, and returns/consumes only one grant snapshot.
pub trait PackageRuntimePermissionGrantStateConsumer: Send + Sync + 'static {
    /// Snapshots Permission-owned grants for the exact Package generation and identity set.
    fn snapshot_for_package_generation(
        &self,
        user_id: u32,
        package_generation: u64,
        identities: &[PackageRuntimePermissionIdentity],
    ) -> Result<PackageRuntimePermissionGrantSnapshot, String>;

    /// Applies recovered Permission-owned grants only if the Package generation remains current.
    fn apply_for_package_generation(
        &self,
        snapshot: PackageRuntimePermissionGrantSnapshot,
        identities: &[PackageRuntimePermissionIdentity],
        upgrade_from_pre_r: bool,
    ) -> Result<(), String>;
}

/// Package-private live request assembled under the Package mutation monitor immediately before
/// a Permission callback.  Its fields cannot be supplied by Integration or cached in Package.
#[derive(Clone, Debug)]
pub(crate) struct PackageRuntimePermissionGrantStateRequest {
    user_id: u32,
    package_generation: u64,
    identities: Vec<PackageRuntimePermissionIdentity>,
    upgrade_from_pre_r: bool,
}

impl PackageRuntimePermissionGrantStateRequest {
    pub(crate) fn new(
        user_id: u32,
        package_generation: u64,
        identities: Vec<PackageRuntimePermissionIdentity>,
        upgrade_from_pre_r: bool,
    ) -> Result<Self, String> {
        if package_generation == 0 {
            return Err(
                "runtime-permission grant request requires a non-zero Package generation"
                    .to_owned(),
            );
        }
        Ok(Self {
            user_id,
            package_generation,
            identities,
            upgrade_from_pre_r,
        })
    }

    fn user_id(&self) -> u32 {
        self.user_id
    }

    fn package_generation(&self) -> u64 {
        self.package_generation
    }

    fn identities(&self) -> &[PackageRuntimePermissionIdentity] {
        &self.identities
    }

    fn upgrade_from_pre_r(&self) -> bool {
        self.upgrade_from_pre_r
    }
}

/// Package-owned metadata carried by one API-34 `runtime-permissions.xml` document.
///
/// Runtime grants and flags remain Permission authority.  This is the distinct Settings
/// `RuntimePermissionPersistence` portion: version and fingerprint are read and written with
/// the same document, but their comparison and upgrade decision remain in Package.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PackagePermissionPolicyRuntimePermissionsMetadata {
    version: i32,
    fingerprint: Option<String>,
}

impl PackagePermissionPolicyRuntimePermissionsMetadata {
    /// Creates metadata after the raw runtime-permissions reader has applied Android's version
    /// normalization.  `fingerprint = None` is a real absent attribute, not a replacement build
    /// fingerprint.
    pub(crate) fn new(version: i32, fingerprint: Option<String>) -> Self {
        Self {
            version,
            fingerprint,
        }
    }

    /// Runtime-permissions document version.
    pub(crate) fn version(&self) -> i32 {
        self.version
    }

    /// Previously persisted extended fingerprint, if the document contained one.
    pub(crate) fn fingerprint(&self) -> Option<&str> {
        self.fingerprint.as_deref()
    }
}

/// Metadata result of Package Settings' synchronous per-user runtime-permission restore.
///
/// The raw reader applies Permission's package/shared-UID grant entries to its real state before
/// returning this narrow Settings result.  Package never receives or copies those entries.
#[derive(Clone, Debug, Eq, PartialEq)]
enum PackagePermissionPolicyRuntimePermissionsRecoveredState {
    /// The modern runtime-permissions document existed. The Package-owned parser already
    /// normalizes Android's absent version attribute to the API-34 P-to-Q upgrade marker.
    RuntimeState {
        version: i32,
        fingerprint: Option<String>,
    },
    /// The modern document was absent and the real raw reader consumed a legacy permissions
    /// file.  Android schedules one modern asynchronous rewrite after this recovery.
    LegacyState,
    /// Neither modern nor legacy state existed.  Android still schedules an empty modern
    /// document write for this known user.
    Missing,
}

/// Current Package Settings fields needed when Package's runtime-permissions writer runs.
///
/// The production file owner obtains this at dispatch time, after its original debounce, so a
/// write never commits a stale fingerprint captured when a message was first scheduled.
#[derive(Clone, Debug, Eq, PartialEq)]
struct PackagePermissionPolicyRuntimePermissionsWrite {
    metadata: PackagePermissionPolicyRuntimePermissionsMetadata,
}

impl PackagePermissionPolicyRuntimePermissionsWrite {
    fn new(metadata: PackagePermissionPolicyRuntimePermissionsMetadata) -> Self {
        Self { metadata }
    }

    /// Current version/fingerprint sampled at write dispatch, not at schedule time.
    fn metadata(&self) -> &PackagePermissionPolicyRuntimePermissionsMetadata {
        &self.metadata
    }
}

/// Replaces only the two Settings-owned fields after Permission's generation-bound grant
/// snapshot has completed. The records survive only in this one Package writer payload; Package
/// never retains them as a second Permission cache.
fn runtime_permissions_document_with_metadata(
    grant_snapshot: PackageRuntimePermissionGrantSnapshot,
    write: &PackagePermissionPolicyRuntimePermissionsWrite,
) -> RuntimePermissionsDocument {
    let metadata = write.metadata();
    let mut document = RuntimePermissionsDocument::new(
        metadata.version(),
        metadata.fingerprint().map(str::to_owned),
    );
    for (package_name, records) in grant_snapshot.package_permissions {
        document.set_package_permissions(package_name, records);
    }
    for (shared_user_name, records) in grant_snapshot.shared_user_permissions {
        document.set_shared_user_permissions(shared_user_name, records);
    }
    document
}

/// Package scan facts used exactly once after Settings has recovered per-user permission state.
///
/// The Package snapshot resolves the configured PermissionController and contains the validated
/// PackagePartitions fingerprint; no controller package name or build fingerprint is injected by
/// a host.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PackagePermissionPolicyRuntimePermissionsBootFacts {
    user_ids: Vec<u32>,
    package_generation: u64,
    package_partitions_fingerprint: String,
    permission_controller_version: i64,
}

impl PackagePermissionPolicyRuntimePermissionsBootFacts {
    pub(crate) fn new(
        user_ids: Vec<u32>,
        package_generation: u64,
        package_partitions_fingerprint: String,
        permission_controller_version: i64,
    ) -> Self {
        Self {
            user_ids,
            package_generation,
            package_partitions_fingerprint,
            permission_controller_version,
        }
    }

    fn user_ids(&self) -> &[u32] {
        &self.user_ids
    }

    fn package_generation(&self) -> u64 {
        self.package_generation
    }

    fn extended_fingerprint(&self) -> String {
        format!(
            "{}?pc_version={}",
            self.package_partitions_fingerprint, self.permission_controller_version
        )
    }
}

/// The two package actions received by API-34 `PermissionPolicyService`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackagePermissionPolicyBroadcastAction {
    /// `Intent.ACTION_PACKAGE_ADDED`.
    PackageAdded,
    /// `Intent.ACTION_PACKAGE_CHANGED`.
    PackageChanged,
}

/// One D03-delivered package broadcast already filtered by the original receiver contract.
///
/// `package_name` is retained to prove the `package:` data-scheme filter was applied. Policy's
/// receiver itself uses `uid` and re-queries Package at execution time, so this projection never
/// maps a UID back to a guessed package.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackagePermissionPolicyDeliveredBroadcast {
    action: PackagePermissionPolicyBroadcastAction,
    package_name: String,
    uid: u32,
}

impl PackagePermissionPolicyDeliveredBroadcast {
    /// Creates an event only for the two actions and package-data form registered by
    /// PermissionPolicyService.
    pub fn new(
        action: PackagePermissionPolicyBroadcastAction,
        package_name: impl Into<String>,
        uid: u32,
    ) -> Result<Self, String> {
        let package_name = package_name.into();
        if package_name.is_empty() {
            return Err(
                "PermissionPolicy package broadcast has no package: data-scheme name".to_owned(),
            );
        }
        if uid > i32::MAX as u32 {
            return Err(format!(
                "PermissionPolicy package broadcast UID {uid} exceeds Android's signed UID range"
            ));
        }
        Ok(Self {
            action,
            package_name,
            uid,
        })
    }

    /// Original PackageSender action accepted by the D03 receiver filter.
    pub fn action(&self) -> PackagePermissionPolicyBroadcastAction {
        self.action
    }

    /// Package name in the original `package:` data URI.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Original `Intent.EXTRA_UID`, not a Package-derived replacement.
    pub fn uid(&self) -> u32 {
        self.uid
    }
}

/// The one D03-to-PermissionPolicy receiver ingress handed out by Package composition.
///
/// D03 calls this only after its real BroadcastQueue has selected the registered system-server
/// receiver for a delivered `PACKAGE_ADDED` or `PACKAGE_CHANGED` broadcast.  It does not send a
/// broadcast, synthesize a receiver event from PackageList, or retain D03 state.
#[derive(Clone)]
pub struct PackagePermissionPolicyBroadcastDeliveryEndpoint {
    inner: Arc<PackagePermissionPolicyBroadcastDelivery>,
}

impl PackagePermissionPolicyBroadcastDeliveryEndpoint {
    /// Forwards one actual D03 receiver delivery to the one registered PermissionPolicy
    /// observer. Before PermissionPolicy starts, no receiver is registered and the original
    /// broadcast simply has no such system-server recipient.
    pub fn dispatch(
        &self,
        broadcast: PackagePermissionPolicyDeliveredBroadcast,
    ) -> Result<(), String> {
        self.inner.dispatch(broadcast)
    }
}

struct PackagePermissionPolicyBroadcastDelivery {
    observer: Mutex<Option<Arc<dyn PackagePermissionPolicyPackageBroadcastObserver>>>,
    attached_to_d03: AtomicBool,
}

impl PackagePermissionPolicyBroadcastDelivery {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            observer: Mutex::new(None),
            attached_to_d03: AtomicBool::new(false),
        })
    }

    fn endpoint(self: &Arc<Self>) -> PackagePermissionPolicyBroadcastDeliveryEndpoint {
        PackagePermissionPolicyBroadcastDeliveryEndpoint {
            inner: Arc::clone(self),
        }
    }

    fn acknowledge_d03_attachment(&self) -> Result<(), String> {
        self.attached_to_d03
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| {
                "PermissionPolicy package-broadcast delivery was acknowledged more than once"
                    .to_owned()
            })?;
        Ok(())
    }

    fn is_attached_to_d03(&self) -> bool {
        self.attached_to_d03.load(Ordering::Acquire)
    }

    fn register(
        &self,
        observer: Arc<dyn PackagePermissionPolicyPackageBroadcastObserver>,
    ) -> Result<(), String> {
        if !self.is_attached_to_d03() {
            return Err(
                "PermissionPolicy package-broadcast receiver is blocked until the real D03 BroadcastQueue delivery endpoint attaches"
                    .to_owned(),
            );
        }
        let mut slot = self
            .observer
            .lock()
            .map_err(|_| "PermissionPolicy package-broadcast receiver lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err(
                "PermissionPolicy package-broadcast receiver was registered more than once"
                    .to_owned(),
            );
        }
        *slot = Some(observer);
        Ok(())
    }

    fn dispatch(&self, broadcast: PackagePermissionPolicyDeliveredBroadcast) -> Result<(), String> {
        if !self.is_attached_to_d03() {
            return Err(
                "PermissionPolicy package-broadcast delivery was invoked before the D03 attachment gate"
                    .to_owned(),
            );
        }
        let observer = self
            .observer
            .lock()
            .map_err(|_| "PermissionPolicy package-broadcast receiver lock poisoned".to_owned())?
            .clone();
        if let Some(observer) = observer {
            observer.on_package_added_or_changed_broadcast(broadcast.uid())
        } else {
            // Before PermissionPolicyService.onStart there is no Context receiver, so Android's
            // broadcast path has no policy callback to invoke.
            Ok(())
        }
    }
}

/// The concrete Package sub-owner corresponding to API-34
/// `Settings.RuntimePermissionPersistence`.
///
/// It owns the extended fingerprint, the per-user version/fingerprint/upgrade-needed maps, and
/// the recovery-to-write ordering.  Its raw `runtime-permissions.xml` reader, atomic writer and
/// two existing-Looper Handler identities are Package implementation details, not host-injected
/// persistence authority.
struct PackagePermissionPolicyRuntimePermissionsPersistence {
    snapshot_authority: PackageSnapshotAuthority,
    package_mutation_lock: PackageMutationLock,
    file_store: Arc<PackageRuntimePermissionsFileStore>,
    // Java serializes RuntimePermissionPersistence lifecycle calls through Settings/PMS state.
    // Native keeps raw-file reads outside its short metadata mutex, so this owner gate prevents
    // user removal or policy access from crossing a file/apply/generation-ack sequence.
    lifecycle_lock: Mutex<()>,
    state: Mutex<PackagePermissionPolicyRuntimePermissionsPersistenceState>,
}

enum PackagePermissionPolicyRuntimePermissionsPersistencePhase {
    WaitingForPermissionGrantStateProjection,
    Restoring,
    FilesRestored,
    Ready,
    Failed(CallbackFailure),
}

struct PackagePermissionPolicyRuntimePermissionsPersistenceState {
    phase: PackagePermissionPolicyRuntimePermissionsPersistencePhase,
    extended_fingerprint: Option<String>,
    versions: BTreeMap<u32, i32>,
    // A map entry with a `None` value is meaningful: Java's SparseArray contains that user with
    // a null persisted fingerprint, and `setPermissionControllerVersion` must compare it.
    fingerprints: BTreeMap<u32, Option<String>>,
    permission_upgrade_needed: BTreeMap<u32, bool>,
    recovered_users: BTreeSet<u32>,
    recovering_users: BTreeSet<u32>,
    failed_user_recoveries: BTreeMap<u32, CallbackFailure>,
    write_scheduled: BTreeSet<u32>,
    // The Package generation acknowledged after file recovery, then after boot scan completion.
    // It is not a second generation source; scan completion updates this receipt without
    // rereading files or reviving grants removed by the scan.
    acknowledged_recovery_generation: Option<u64>,
}

fn restore_runtime_permissions_fingerprint_state(
    state: &mut PackagePermissionPolicyRuntimePermissionsPersistenceState,
    user_id: u32,
    fingerprint: Option<Option<String>>,
    upgrade_needed: Option<bool>,
) {
    match fingerprint {
        Some(fingerprint) => {
            state.fingerprints.insert(user_id, fingerprint);
        }
        None => {
            state.fingerprints.remove(&user_id);
        }
    }
    match upgrade_needed {
        Some(upgrade_needed) => {
            state
                .permission_upgrade_needed
                .insert(user_id, upgrade_needed);
        }
        None => {
            state.permission_upgrade_needed.remove(&user_id);
        }
    }
}

impl PackagePermissionPolicyRuntimePermissionsPersistence {
    fn new(
        snapshot_authority: PackageSnapshotAuthority,
        package_mutation_lock: PackageMutationLock,
        background_handler: Handler,
        package_handler: Handler,
        data_directory: PathBuf,
        persistence: Arc<dyn RuntimePermissionsPersistence>,
    ) -> Result<Arc<Self>, String> {
        let file_store = PackageRuntimePermissionsFileStore::new(
            background_handler,
            package_handler,
            data_directory,
            persistence,
        )?;
        let persistence = Arc::new(Self {
            snapshot_authority,
            package_mutation_lock,
            file_store: Arc::clone(&file_store),
            lifecycle_lock: Mutex::new(()),
            state: Mutex::new(PackagePermissionPolicyRuntimePermissionsPersistenceState {
                phase:
                    PackagePermissionPolicyRuntimePermissionsPersistencePhase::WaitingForPermissionGrantStateProjection,
                extended_fingerprint: None,
                versions: BTreeMap::new(),
                fingerprints: BTreeMap::new(),
                permission_upgrade_needed: BTreeMap::new(),
                recovered_users: BTreeSet::new(),
                recovering_users: BTreeSet::new(),
                failed_user_recoveries: BTreeMap::new(),
                write_scheduled: BTreeSet::new(),
                acknowledged_recovery_generation: None,
            }),
        });
        file_store.bind_runtime_persistence(Arc::downgrade(&persistence))?;
        Ok(persistence)
    }

    fn restore_permission_grants_before_scan(
        self: &Arc<Self>,
        grant_state: Arc<dyn PackageRuntimePermissionGrantStateConsumer>,
    ) -> Result<(), CallbackFailure> {
        self.package_mutation_lock.with_lock(|| {
            self.restore_permission_grants_before_scan_locked(grant_state)
        })
    }

    fn restore_permission_grants_before_scan_locked(
        self: &Arc<Self>,
        grant_state: Arc<dyn PackageRuntimePermissionGrantStateConsumer>,
    ) -> Result<(), CallbackFailure> {
        let _lifecycle = self.lock_lifecycle().map_err(runtime_permissions_diagnostic)?;
        {
            let mut state = self.lock_state().map_err(runtime_permissions_diagnostic)?;
            match &state.phase {
                PackagePermissionPolicyRuntimePermissionsPersistencePhase::WaitingForPermissionGrantStateProjection => {}
                PackagePermissionPolicyRuntimePermissionsPersistencePhase::Failed(error) => {
                    return Err(error.clone());
                }
                _ => {
                    return Err(runtime_permissions_diagnostic(
                        "Package Settings RuntimePermissionPersistence Permission grant projection was attached more than once"
                            .to_owned(),
                    ));
                }
            }
            state.phase = PackagePermissionPolicyRuntimePermissionsPersistencePhase::Restoring;
        }
        if let Err(error) = self
            .file_store
            .attach_permission_grant_state_consumer(grant_state)
        {
            return Err(runtime_permissions_diagnostic(self.fail_recovery(format!(
                "attach Permission grant projection to Package runtime-permissions persistence: {error}"
            ))));
        }

        // Settings reads these files while holding PMS's lock, before scanning packages. The
        // authority here is that same loaded Settings generation, not the later scan result.
        let recovery_generation = match self
            .snapshot_authority
            .permission_policy_runtime_permissions_generation()
        {
            Ok(generation) => generation,
            Err(error) => return Err(runtime_permissions_diagnostic(self.fail_recovery(error))),
        };
        let user_ids = match self
            .snapshot_authority
            .permission_policy_runtime_permissions_user_ids()
        {
            Ok(user_ids) => user_ids,
            Err(error) => return Err(runtime_permissions_diagnostic(self.fail_recovery(error))),
        };
        for &user_id in &user_ids {
            let grant_request = match self
                .snapshot_authority
                .permission_policy_runtime_permissions_grant_state_request(user_id)
            {
                Ok(request) => request,
                Err(error) => return Err(runtime_permissions_diagnostic(self.fail_recovery(error))),
            };
            if grant_request.package_generation() != recovery_generation {
                return Err(runtime_permissions_diagnostic(self.fail_recovery(format!(
                    "Package generation changed from {recovery_generation} to {} before recovering runtime-permissions state for user {user_id}",
                    grant_request.package_generation()
                ))));
            }
            let recovered = match self
                .file_store
                .restore_runtime_permissions_state(user_id, |document, modern| {
                    if modern {
                        self.snapshot_authority.record_boot_legacy_permission_document(
                            user_id, document,
                        )?;
                    }
                    self.apply_permission_grant_document(&grant_request, document)
                }) {
                Ok(recovered) => recovered,
                Err(error) => {
                    self.lock_state().map_err(runtime_permissions_diagnostic)?.phase =
                        PackagePermissionPolicyRuntimePermissionsPersistencePhase::Failed(error.clone());
                    return Err(error);
                }
            };
            let requires_write = match self.accept_recovered_state(user_id, recovered) {
                Ok(requires_write) => requires_write,
                Err(error) => return Err(runtime_permissions_diagnostic(self.fail_recovery(error))),
            };
            if requires_write {
                if let Err(error) = self.write_state_for_user_async(user_id) {
                    return Err(runtime_permissions_diagnostic(self.fail_recovery(format!(
                        "schedule recovered runtime-permissions rewrite for user {user_id}: {error}"
                    ))));
                }
            }
        }

        if let Err(error) = self.snapshot_authority
            .permission_policy_runtime_permissions_assert_generation(recovery_generation) {
            return Err(runtime_permissions_diagnostic(self.fail_recovery(error)));
        }
        let mut state = self.lock_state().map_err(runtime_permissions_diagnostic)?;
        state.acknowledged_recovery_generation = Some(recovery_generation);
        state.phase = PackagePermissionPolicyRuntimePermissionsPersistencePhase::FilesRestored;
        Ok(())
    }

    fn complete_runtime_permissions_boot_restore(&self) -> Result<(), CallbackFailure> {
        self.package_mutation_lock.with_lock(|| {
            self.complete_runtime_permissions_boot_restore_locked()
        }).map_err(runtime_permissions_diagnostic)
    }

    fn complete_runtime_permissions_boot_restore_locked(&self) -> Result<(), String> {
        let _lifecycle = self.lock_lifecycle()?;
        {
            let state = self.lock_state()?;
            match &state.phase {
                PackagePermissionPolicyRuntimePermissionsPersistencePhase::FilesRestored => {},
                PackagePermissionPolicyRuntimePermissionsPersistencePhase::Failed(error) => {
                    return Err(format!(
                        "Package Settings RuntimePermissionPersistence recovery failed: {error}"
                    ));
                },
                _ => return Err(
                    "Package Settings RuntimePermissionPersistence boot completion requires its existing restored files"
                        .to_owned(),
                ),
            }
        }
        // PMS resolves the scanned PermissionController only after scanning. Do not read or
        // reapply any file here: the scan may already have removed old package grant state.
        let boot_facts = match self
            .snapshot_authority
            .permission_policy_runtime_permissions_boot_facts()
        {
            Ok(facts) => facts,
            Err(error) => return Err(self.fail_recovery(error)),
        };
        let recovery_generation = boot_facts.package_generation();
        let recovered_users = self.lock_state()?.recovered_users.clone();
        if boot_facts.user_ids().iter().copied().collect::<BTreeSet<_>>() != recovered_users {
            return Err(self.fail_recovery(
                "Package user set changed while Settings runtime-permissions state was recovering"
                    .to_owned(),
            ));
        }
        if let Err(error) = self.set_permission_controller_version(boot_facts) {
            return Err(self.fail_recovery(error));
        }
        let mut state = self.lock_state()?;
        match &state.phase {
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::FilesRestored => {
                state.acknowledged_recovery_generation = Some(recovery_generation);
                state.phase = PackagePermissionPolicyRuntimePermissionsPersistencePhase::Ready;
                Ok(())
            }
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::Failed(ref error) => Err(
                format!("Package Settings RuntimePermissionPersistence recovery failed: {error}"),
            ),
            _ => Err(
                "Package Settings RuntimePermissionPersistence changed phase during recovery"
                    .to_owned(),
            ),
        }
    }

    fn is_permission_upgrade_needed(&self, user_id: u32) -> Result<bool, String> {
        let _lifecycle = self.lock_lifecycle()?;
        let state = self.lock_state()?;
        Self::ensure_user_ready(&state, user_id)?;
        // SparseBooleanArray#get(user, true): new users, absent state, and fingerprints not
        // touched by the boot comparison all need policy work.
        Ok(state
            .permission_upgrade_needed
            .get(&user_id)
            .copied()
            .unwrap_or(true))
    }

    fn update_runtime_permissions_fingerprint(&self, user_id: u32) -> Result<(), String> {
        let previous;
        let _lifecycle = self.lock_lifecycle()?;
        {
            let mut state = self.lock_state()?;
            Self::ensure_user_ready(&state, user_id)?;
            let fingerprint = state.extended_fingerprint.clone().ok_or_else(|| {
                "Package Settings RuntimePermissionPersistence has no PermissionController version before fingerprint update"
                    .to_owned()
            })?;
            previous = (
                state.fingerprints.get(&user_id).cloned(),
                state.permission_upgrade_needed.get(&user_id).copied(),
            );
            state.fingerprints.insert(user_id, Some(fingerprint));
            state.permission_upgrade_needed.insert(user_id, false);
        }
        if let Err(error) = self.write_state_for_user_async(user_id) {
            let mut state = self.lock_state()?;
            restore_runtime_permissions_fingerprint_state(
                &mut state, user_id, previous.0, previous.1,
            );
            return Err(error);
        }
        Ok(())
    }

    fn set_runtime_permissions_version(&self, user_id: u32, version: i32) -> Result<(), String> {
        let previous;
        let _lifecycle = self.lock_lifecycle()?;
        {
            let mut state = self.lock_state()?;
            Self::ensure_user_ready(&state, user_id)?;
            previous = state.versions.get(&user_id).copied();
            state.versions.insert(user_id, version);
        }
        if let Err(error) = self.write_state_for_user_async(user_id) {
            let mut state = self.lock_state()?;
            match previous {
                Some(version) => {
                    state.versions.insert(user_id, version);
                }
                None => {
                    state.versions.remove(&user_id);
                }
            }
            return Err(error);
        }
        Ok(())
    }

    fn runtime_permissions_version(&self, user_id: u32) -> Result<i32, String> {
        // Settings.RuntimePermissionPersistence.getVersion: only its own mLock and the
        // SparseIntArray default; neither Package generation nor User existence is consulted.
        // A streaming legacy read commits metadata before its last item. Join the existing
        // owner scope so this public reader cannot observe that prefix before read/close ends.
        let _lifecycle = self.lock_lifecycle()?;
        Ok(self
            .lock_state()?
            .versions
            .get(&user_id)
            .copied()
            .unwrap_or(INITIAL_RUNTIME_PERMISSIONS_VERSION))
    }

    /// Mirrors `Settings.readPermissionStateForUserSyncLPr` for a newly created/restored user.
    /// A user is recovered before any future policy query; no caller can create a local default
    /// fingerprint or infer a value from the UID.
    fn restore_runtime_permissions_state_for_user(&self, user_id: u32) -> Result<(), CallbackFailure> {
        // PackageManagerService enters `readPermissionStateForUser` under mLock. Reuse the one
        // real Package monitor instead of trying to make generation checking a replacement lock.
        self.package_mutation_lock
            .with_lock(|| self.restore_runtime_permissions_state_for_user_locked(user_id))
    }

    fn restore_runtime_permissions_state_for_user_locked(
        &self,
        user_id: u32,
    ) -> Result<(), CallbackFailure> {
        let _lifecycle = self.lock_lifecycle().map_err(runtime_permissions_diagnostic)?;
        {
            let mut state = self.lock_state().map_err(runtime_permissions_diagnostic)?;
            Self::ensure_ready(&state).map_err(runtime_permissions_diagnostic)?;
            if state.recovered_users.contains(&user_id) {
                return Err(runtime_permissions_diagnostic(format!(
                    "Package Settings RuntimePermissionPersistence user {user_id} was restored more than once"
                )));
            }
            if let Some(error) = state.failed_user_recoveries.get(&user_id) {
                return Err(error.clone());
            }
            if !state.recovering_users.insert(user_id) {
                return Err(runtime_permissions_diagnostic(format!(
                    "Package Settings RuntimePermissionPersistence user {user_id} is already recovering"
                )));
            }
        }
        let result = (|| {
            // This owner gate stays held through the physical read, Permission projection apply,
            // and re-read Package generation. `is/update/set` take it too, so their SparseArray
            // default cannot escape while a user has unresolved persisted state.
            let grant_request = self
                .snapshot_authority
                .permission_policy_runtime_permissions_grant_state_request(user_id)
                .map_err(runtime_permissions_diagnostic)?;
            let recovery_generation = grant_request.package_generation();
            let recovered = self
                .file_store
                .restore_runtime_permissions_state(user_id, |document, _modern| {
                    self.apply_permission_grant_document(&grant_request, document)
                })?;
            self.ensure_grant_request_is_current(&grant_request).map_err(runtime_permissions_diagnostic)?;
            let acknowledged_generation = self
                .snapshot_authority
                .permission_policy_runtime_permissions_generation().map_err(runtime_permissions_diagnostic)?;
            if acknowledged_generation != recovery_generation {
                return Err(runtime_permissions_diagnostic(format!(
                    "Package generation changed from {recovery_generation} to {acknowledged_generation} while recovering runtime-permissions state for user {user_id}"
                )));
            }
            let requires_write = self.accept_recovered_state(user_id, recovered).map_err(runtime_permissions_diagnostic)?;
            self.acknowledge_recovery_generation(acknowledged_generation).map_err(runtime_permissions_diagnostic)?;
            if requires_write {
                self.write_state_for_user_async(user_id).map_err(runtime_permissions_diagnostic)?;
            }
            self.complete_user_recovery(user_id).map_err(runtime_permissions_diagnostic)
        })();
        result.map_err(|error| self.fail_user_recovery(user_id, error))
    }

    /// Mirrors Settings' runtime-permission half of user removal: cancel only the debounce,
    /// drop Package metadata, then delete Package's physical file pair. In particular, Settings
    /// leaves its pending-state and first-mutation bookkeeping intact; a previously posted
    /// PackageHandler/PersistenceHandler write retains the original source behavior.
    fn remove_runtime_permissions_state_for_user(&self, user_id: u32) -> Result<(), String> {
        self.package_mutation_lock
            .with_lock(|| self.remove_runtime_permissions_state_for_user_locked(user_id))
    }

    fn remove_runtime_permissions_state_for_user_locked(&self, user_id: u32) -> Result<(), String> {
        let _lifecycle = self.lock_lifecycle()?;
        {
            let mut state = self.lock_state()?;
            // Settings' `onUserRemoved` is cleanup, not a policy query. Keep it available if
            // another user's recovery has failed; policy reads and mutations remain fail-closed.
            state.permission_upgrade_needed.remove(&user_id);
            state.versions.remove(&user_id);
            state.fingerprints.remove(&user_id);
            state.recovered_users.remove(&user_id);
            state.recovering_users.remove(&user_id);
            state.failed_user_recoveries.remove(&user_id);
        }
        self.file_store
            .cancel_runtime_permissions_state_write(user_id)
            .map_err(|error| {
                format!("cancel runtime-permissions write for removed user {user_id}: {error}")
            })?;
        self.file_store
            .delete_runtime_permissions_state(user_id)
            .map_err(|error| {
                format!("delete runtime-permissions state for removed user {user_id}: {error}")
            })
    }

    /// BackgroundThread's `MyHandler` first consumes the scheduled-write bit, then invokes the
    /// PackageHandler callback. This is deliberately separate from metadata sampling below.
    fn begin_async_write(&self, user_id: u32) -> Result<(), String> {
        let mut state = self.lock_state()?;
        match &state.phase {
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::Restoring
            | PackagePermissionPolicyRuntimePermissionsPersistencePhase::FilesRestored
            | PackagePermissionPolicyRuntimePermissionsPersistencePhase::Ready => {}
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::WaitingForPermissionGrantStateProjection => {
                return Err(
                    "Package Settings RuntimePermissionPersistence writer ran before Permission grant state attachment"
                        .to_owned(),
                );
            }
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::Failed(ref error) => {
                return Err(format!(
                    "Package Settings RuntimePermissionPersistence writer is blocked by failed recovery: {error}"
                ));
            }
        }
        state.write_scheduled.remove(&user_id);
        Ok(())
    }

    fn prepare_write(
        &self,
        user_id: u32,
    ) -> Result<
        (
            PackageRuntimePermissionGrantSnapshot,
            PackagePermissionPolicyRuntimePermissionsWrite,
        ),
        String,
    > {
        self.package_mutation_lock
            .with_lock(|| self.prepare_write_locked(user_id))
    }

    fn prepare_write_locked(
        &self,
        user_id: u32,
    ) -> Result<
        (
            PackageRuntimePermissionGrantSnapshot,
            PackagePermissionPolicyRuntimePermissionsWrite,
        ),
        String,
    > {
        // The PackageHandler half waits for the native Package Settings lifecycle gate through
        // synchronous file/apply/controller-version recovery. It is also under the one real PMS
        // monitor, exactly like `writeStateForUser`'s mHandler callback. It remains eligible
        // after user removal because Settings retains already-posted work.
        let _lifecycle = self.lock_lifecycle()?;
        {
            let state = self.lock_state()?;
            match &state.phase {
                PackagePermissionPolicyRuntimePermissionsPersistencePhase::Restoring
                | PackagePermissionPolicyRuntimePermissionsPersistencePhase::FilesRestored
                | PackagePermissionPolicyRuntimePermissionsPersistencePhase::Ready => {}
                PackagePermissionPolicyRuntimePermissionsPersistencePhase::WaitingForPermissionGrantStateProjection => {
                    return Err(
                        "Package Settings RuntimePermissionPersistence writer ran before the Permission grant projection attached"
                            .to_owned(),
                    );
                }
                PackagePermissionPolicyRuntimePermissionsPersistencePhase::Failed(ref error) => {
                    return Err(format!(
                        "Package Settings RuntimePermissionPersistence writer is blocked by failed recovery: {error}"
                    ));
                }
            }
        }
        // `writeStateForUser` materializes grants while it holds PMS's mLock, then rechecks the
        // same Package generation before it samples Settings metadata. The foreign projection is
        // therefore never handed a stale or zero Package generation.
        let grant_request = self
            .snapshot_authority
            .permission_policy_runtime_permissions_grant_state_request(user_id)?;
        let grant_snapshot = self
            .file_store
            .snapshot_permission_grant_state(&grant_request)?;
        self.ensure_grant_request_is_current(&grant_request)?;
        let state = self.lock_state()?;
        // AOSP samples mVersions/mFingerprints after it has captured the Package/Permission
        // records. Do not carry metadata from `writeStateForUserAsync` into this callback.
        let metadata = PackagePermissionPolicyRuntimePermissionsMetadata::new(
            state
                .versions
                .get(&user_id)
                .copied()
                .unwrap_or(INITIAL_RUNTIME_PERMISSIONS_VERSION),
            state.fingerprints.get(&user_id).cloned().flatten(),
        );
        Ok((
            grant_snapshot,
            PackagePermissionPolicyRuntimePermissionsWrite::new(metadata),
        ))
    }

    /// Applies one Package-owned physical document through Permission's narrow projection while
    /// the caller holds the one PMS mutation monitor.  The immediately following generation
    /// recheck prevents a successful foreign callback from acknowledging mixed Package state.
    fn apply_permission_grant_document(
        &self,
        request: &PackageRuntimePermissionGrantStateRequest,
        document: &RuntimePermissionsDocument,
    ) -> Result<(), String> {
        let snapshot = PackageRuntimePermissionGrantSnapshot::from_document(
            request.package_generation(),
            request.user_id(),
            document,
        )?;
        self.file_store.apply_permission_grant_state(
            snapshot,
            request.identities(),
            request.upgrade_from_pre_r(),
        )?;
        self.ensure_grant_request_is_current(request)
    }

    fn ensure_grant_request_is_current(
        &self,
        request: &PackageRuntimePermissionGrantStateRequest,
    ) -> Result<(), String> {
        self.snapshot_authority
            .permission_policy_runtime_permissions_assert_generation(request.package_generation())
    }

    fn accept_recovered_state(
        &self,
        user_id: u32,
        recovered: PackagePermissionPolicyRuntimePermissionsRecoveredState,
    ) -> Result<bool, String> {
        let mut state = self.lock_state()?;
        match &state.phase {
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::Restoring
            | PackagePermissionPolicyRuntimePermissionsPersistencePhase::FilesRestored
            | PackagePermissionPolicyRuntimePermissionsPersistencePhase::Ready => {}
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::WaitingForPermissionGrantStateProjection => {
                return Err(
                    "Package Settings RuntimePermissionPersistence recovered state before Permission grant state attachment"
                        .to_owned(),
                );
            }
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::Failed(ref error) => {
                return Err(format!(
                    "Package Settings RuntimePermissionPersistence cannot accept recovery after failure: {error}"
                ));
            }
        }
        if !state.recovered_users.insert(user_id) {
            return Err(format!(
                "Package Settings RuntimePermissionPersistence recovered user {user_id} more than once"
            ));
        }
        let requires_write = match recovered {
            PackagePermissionPolicyRuntimePermissionsRecoveredState::RuntimeState {
                version,
                fingerprint,
            } => {
                state.versions.insert(user_id, version);
                state.fingerprints.insert(user_id, fingerprint);
                false
            }
            // The legacy parser committed metadata at its original START_TAG. Do not
            // defer it to this successful footer, or invent metadata for a file without it.
            PackagePermissionPolicyRuntimePermissionsRecoveredState::LegacyState => true,
            PackagePermissionPolicyRuntimePermissionsRecoveredState::Missing => true,
        };
        // API-34 calls `setPermissionControllerVersion` once after the boot-wide user recovery.
        // A later `readPermissionStateForUserSyncLPr` stores its version/fingerprint but does not
        // rerun that comparison, so `SparseBooleanArray#get(user, true)` remains the source
        // answer for this newly created/restored user.  Do not turn a matching file fingerprint
        // into a local false decision.
        if matches!(
            &state.phase,
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::Ready
        ) {
            state.permission_upgrade_needed.remove(&user_id);
        }
        Ok(requires_write)
    }

    fn set_permission_controller_version(
        &self,
        facts: PackagePermissionPolicyRuntimePermissionsBootFacts,
    ) -> Result<(), String> {
        let mut state = self.lock_state()?;
        match &state.phase {
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::FilesRestored => {}
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::Failed(ref error) => {
                return Err(format!(
                    "Package Settings RuntimePermissionPersistence cannot set PermissionController version after failure: {error}"
                ));
            }
            _ => {
                return Err(
                    "Package Settings RuntimePermissionPersistence PermissionController version was set outside Settings recovery"
                        .to_owned(),
                );
            }
        }
        if state.extended_fingerprint.is_some() {
            return Err(
                "Package Settings RuntimePermissionPersistence PermissionController version was set more than once"
                    .to_owned(),
            );
        }
        let extended_fingerprint = facts.extended_fingerprint();
        let persisted_fingerprints = state
            .fingerprints
            .iter()
            .map(|(&user_id, fingerprint)| (user_id, fingerprint.clone()))
            .collect::<Vec<_>>();
        for (user_id, fingerprint) in persisted_fingerprints {
            state.permission_upgrade_needed.insert(
                user_id,
                fingerprint.as_deref() != Some(extended_fingerprint.as_str()),
            );
        }
        state.extended_fingerprint = Some(extended_fingerprint);
        Ok(())
    }

    fn write_state_for_user_async(&self, user_id: u32) -> Result<(), String> {
        {
            let mut state = self.lock_state()?;
            match &state.phase {
                PackagePermissionPolicyRuntimePermissionsPersistencePhase::Restoring
                | PackagePermissionPolicyRuntimePermissionsPersistencePhase::FilesRestored
                | PackagePermissionPolicyRuntimePermissionsPersistencePhase::Ready => {}
                PackagePermissionPolicyRuntimePermissionsPersistencePhase::WaitingForPermissionGrantStateProjection => {
                    return Err(
                        "Package Settings RuntimePermissionPersistence write was requested before Permission grant state attachment"
                            .to_owned(),
                    );
                }
                PackagePermissionPolicyRuntimePermissionsPersistencePhase::Failed(ref error) => {
                    return Err(format!(
                        "Package Settings RuntimePermissionPersistence write is blocked by failed recovery: {error}"
                    ));
                }
            }
            state.write_scheduled.insert(user_id);
        }
        match self
            .file_store
            .schedule_runtime_permissions_state_write(user_id)
        {
            Ok(()) => Ok(()),
            Err(error) => {
                // Java's Handler enqueue cannot report failure. Native must not retain a false
                // `mWriteScheduled` acknowledgement when its real android.bg queue rejected
                // the only write, or a later mutation could be treated as already durable.
                if let Ok(mut state) = self.lock_state() {
                    state.write_scheduled.remove(&user_id);
                }
                Err(format!(
                    "schedule runtime-permissions state write for user {user_id}: {error}"
                ))
            }
        }
    }

    /// Mirrors `Settings.RuntimePermissionPersistence.writeStateForUser(..., sync=true)`.
    /// The caller stays on its original thread; no PackageHandler or extra worker is involved.
    fn write_state_for_user_sync(&self, user_id: u32) -> Result<(), CallbackFailure> {
        self.file_store
            .cancel_runtime_permissions_state_write(user_id).map_err(runtime_permissions_diagnostic)?;
        self.begin_async_write(user_id).map_err(runtime_permissions_diagnostic)?;
        let (grant_snapshot, write) = self.prepare_write(user_id).map_err(runtime_permissions_diagnostic)?;
        let document = runtime_permissions_document_with_metadata(grant_snapshot, &write);
        self.file_store
            .write_runtime_permissions_state_sync(user_id, document)
    }

    /// Scheduler-facing idempotent recovery gate. Boot attachment has already recovered every
    /// known user; a newly created user enters the same synchronous Settings reader once.
    fn ensure_runtime_permissions_state_recovered(&self, user_id: u32) -> Result<(), CallbackFailure> {
        {
            let state = self.lock_state().map_err(runtime_permissions_diagnostic)?;
            if !matches!(&state.phase,
                PackagePermissionPolicyRuntimePermissionsPersistencePhase::FilesRestored) {
                Self::ensure_ready(&state).map_err(runtime_permissions_diagnostic)?;
            }
            if let Some(error) = state.failed_user_recoveries.get(&user_id) {
                return Err(error.clone());
            }
            if state.recovered_users.contains(&user_id) {
                return Ok(());
            }
            // A newly created user still follows the existing post-boot reader. An early
            // scheduler cannot use that reader to create a second boot file recovery.
            Self::ensure_ready(&state).map_err(runtime_permissions_diagnostic)?;
        }
        self.restore_runtime_permissions_state_for_user(user_id)
    }

    fn lock_state(
        &self,
    ) -> Result<
        std::sync::MutexGuard<'_, PackagePermissionPolicyRuntimePermissionsPersistenceState>,
        String,
    > {
        self.state
            .lock()
            .map_err(|_| "Package Settings RuntimePermissionPersistence lock poisoned".to_owned())
    }

    fn ensure_ready(
        state: &PackagePermissionPolicyRuntimePermissionsPersistenceState,
    ) -> Result<(), String> {
        match &state.phase {
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::Ready
                if state.acknowledged_recovery_generation.is_some() =>
            {
                Ok(())
            }
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::Ready => Err(
                "Package Settings RuntimePermissionPersistence reached ready without acknowledging one Package recovery generation"
                    .to_owned(),
            ),
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::WaitingForPermissionGrantStateProjection => Err(
                "Package Settings RuntimePermissionPersistence is blocked until Package's physical persistence receives the one real Permission grant-state attachment, restores all users, and Package resolves PermissionController version"
                    .to_owned(),
            ),
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::Restoring => Err(
                "Package Settings RuntimePermissionPersistence is blocked while per-user recovery is in progress"
                    .to_owned(),
            ),
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::FilesRestored => Err(
                "Package Settings RuntimePermissionPersistence files are restored before Package resolves PermissionController version"
                    .to_owned(),
            ),
            PackagePermissionPolicyRuntimePermissionsPersistencePhase::Failed(error) => Err(
                format!(
                    "Package Settings RuntimePermissionPersistence is blocked by failed recovery: {error}"
                )
            ),
        }
    }

    fn ensure_user_ready(
        state: &PackagePermissionPolicyRuntimePermissionsPersistenceState,
        user_id: u32,
    ) -> Result<(), String> {
        Self::ensure_ready(state)?;
        if let Some(error) = state.failed_user_recoveries.get(&user_id) {
            return Err(format!(
                "Package Settings RuntimePermissionPersistence is fail-closed for user {user_id} after recovery failure: {error}"
            ));
        }
        if state.recovering_users.contains(&user_id) {
            return Err(format!(
                "Package Settings RuntimePermissionPersistence is fail-closed while user {user_id} runtime-permissions state is being recovered"
            ));
        }
        if !state.recovered_users.contains(&user_id) {
            return Err(format!(
                "Package Settings RuntimePermissionPersistence is fail-closed until user {user_id} has Package-owned runtime-permissions recovery and generation acknowledgement"
            ));
        }
        Ok(())
    }

    fn acknowledge_recovery_generation(&self, generation: u64) -> Result<(), String> {
        let mut state = self.lock_state()?;
        Self::ensure_ready(&state)?;
        state.acknowledged_recovery_generation = Some(generation);
        Ok(())
    }

    fn complete_user_recovery(&self, user_id: u32) -> Result<(), String> {
        let mut state = self.lock_state()?;
        Self::ensure_ready(&state)?;
        if !state.recovered_users.contains(&user_id) {
            return Err(format!(
                "Package Settings RuntimePermissionPersistence cannot acknowledge un-restored user {user_id}"
            ));
        }
        if !state.recovering_users.remove(&user_id) {
            return Err(format!(
                "Package Settings RuntimePermissionPersistence lost recovery gate for user {user_id}"
            ));
        }
        state.failed_user_recoveries.remove(&user_id);
        Ok(())
    }

    fn fail_user_recovery(&self, user_id: u32, error: CallbackFailure) -> CallbackFailure {
        if let Ok(mut state) = self.state.lock() {
            state.recovering_users.remove(&user_id);
            state.failed_user_recoveries.insert(user_id, error.clone());
        }
        error
    }

    fn lock_lifecycle(&self) -> Result<std::sync::MutexGuard<'_, ()>, String> {
        self.lifecycle_lock.lock().map_err(|_| {
            "Package Settings RuntimePermissionPersistence lifecycle lock poisoned".to_owned()
        })
    }

    fn fail_recovery(&self, error: String) -> String {
        if let Ok(mut state) = self.state.lock() {
            state.phase =
                PackagePermissionPolicyRuntimePermissionsPersistencePhase::Failed(runtime_permissions_diagnostic(error.clone()));
        }
        format!("Package Settings RuntimePermissionPersistence recovery failed: {error}")
    }
}

/// Settings' locks and scheduling around the injected Permission-module persistence.
///
/// Package owns `android.bg` debounce -> PackageHandler snapshot -> `android.bg` persistence,
/// pending documents, and its legacy Settings reader. Only that legacy reader uses data_root;
/// modern paths, AtomicFile, reserve and verity remain in the original Permission factory.
/// The grant projection remains foreign; Package never owns Permission's canonical store.
struct PackageRuntimePermissionsFileStore {
    data_root: PathBuf,
    persistence: Arc<dyn RuntimePermissionsPersistence>,
    grant_state: Mutex<Option<Arc<dyn PackageRuntimePermissionGrantStateConsumer>>>,
    runtime_persistence: Mutex<Option<Weak<PackagePermissionPolicyRuntimePermissionsPersistence>>>,
    queue: Mutex<PackageRuntimePermissionsFileQueue>,
    persistence_lock: Mutex<()>,
    debounce_handler: TypedHandler<RuntimePermissionsDebounceEvent>,
    package_handler: TypedHandler<RuntimePermissionsPackageEvent>,
    persistence_handler: TypedHandler<RuntimePermissionsPersistEvent>,
    debounce_token: ObjectToken,
    package_token: ObjectToken,
    persistence_token: ObjectToken,
}

#[derive(Default)]
struct PackageRuntimePermissionsFileQueue {
    initial_mutations: BTreeMap<u32, u64>,
    pending_documents: BTreeMap<u32, RuntimePermissionsDocument>,
}

#[derive(Clone, Copy, Debug)]
enum RuntimePermissionsDebounceEvent {
    InvokePackageWrite { user_id: u32 },
}

#[derive(Clone, Copy, Debug)]
enum RuntimePermissionsPackageEvent {
    SnapshotPermissionState { user_id: u32 },
}

#[derive(Clone, Copy, Debug)]
enum RuntimePermissionsPersistEvent {
    PersistPending,
}

struct RuntimePermissionsDebounceDispatcher {
    store: Weak<PackageRuntimePermissionsFileStore>,
}

impl TypedEventDispatcher<RuntimePermissionsDebounceEvent>
    for RuntimePermissionsDebounceDispatcher
{
    fn dispatch(&self, event: RuntimePermissionsDebounceEvent) {
        let Some(store) = self.store.upgrade() else {
            return;
        };
        let RuntimePermissionsDebounceEvent::InvokePackageWrite { user_id } = event;
        store.dispatch_debounce(user_id);
    }
}

struct RuntimePermissionsPackageDispatcher {
    store: Weak<PackageRuntimePermissionsFileStore>,
}

impl TypedEventDispatcher<RuntimePermissionsPackageEvent> for RuntimePermissionsPackageDispatcher {
    fn dispatch(&self, event: RuntimePermissionsPackageEvent) {
        let Some(store) = self.store.upgrade() else {
            return;
        };
        let RuntimePermissionsPackageEvent::SnapshotPermissionState { user_id } = event;
        store.dispatch_package_snapshot(user_id);
    }
}

struct RuntimePermissionsPersistDispatcher {
    store: Weak<PackageRuntimePermissionsFileStore>,
}

impl TypedEventDispatcher<RuntimePermissionsPersistEvent> for RuntimePermissionsPersistDispatcher {
    fn dispatch(&self, event: RuntimePermissionsPersistEvent) {
        if let Err(failure) = self.try_dispatch(event) {
            unsafe { native_framework::native_handler_runtime_owner::pend_callback_failure(failure.into_owned_handle()); }
        }
    }

    fn try_dispatch(&self, event: RuntimePermissionsPersistEvent) -> Result<(), CallbackFailure> {
        let Some(store) = self.store.upgrade() else {
            return Ok(());
        };
        let RuntimePermissionsPersistEvent::PersistPending = event;
        store.dispatch_persist_pending()
    }
}

impl PackageRuntimePermissionsFileStore {
    fn new(
        background_handler: Handler,
        package_handler: Handler,
        data_root: PathBuf,
        persistence: Arc<dyn RuntimePermissionsPersistence>,
    ) -> Result<Arc<Self>, String> {
        if data_root.as_os_str().is_empty() {
            return Err("Package runtime-permissions data root is empty".to_owned());
        }
        if background_handler.is_same_looper(&package_handler) {
            return Err(
                "Package Settings RuntimePermissionPersistence requires the real shared android.bg Looper, distinct from PackageHandler"
                    .to_owned(),
            );
        }
        Ok(Arc::new_cyclic(|weak| {
            // Settings.java creates two different Handler identities on BackgroundThread's one
            // Looper.  The middle callback is the existing PackageManagerService mHandler.
            let debounce_handler = background_handler
                .create_handler(false, false)
                .typed(Arc::new(RuntimePermissionsDebounceDispatcher {
                    store: weak.clone(),
                }));
            let persistence_handler =
                background_handler
                    .create_handler(false, false)
                    .typed(Arc::new(RuntimePermissionsPersistDispatcher {
                        store: weak.clone(),
                    }));
            let package_handler =
                package_handler.typed(Arc::new(RuntimePermissionsPackageDispatcher {
                    store: weak.clone(),
                }));
            Self {
                data_root,
                persistence,
                grant_state: Mutex::new(None),
                runtime_persistence: Mutex::new(None),
                queue: Mutex::new(PackageRuntimePermissionsFileQueue::default()),
                persistence_lock: Mutex::new(()),
                debounce_handler,
                package_handler,
                persistence_handler,
                debounce_token: ObjectToken::new(),
                package_token: ObjectToken::new(),
                persistence_token: ObjectToken::new(),
            }
        }))
    }

    fn bind_runtime_persistence(
        &self,
        persistence: Weak<PackagePermissionPolicyRuntimePermissionsPersistence>,
    ) -> Result<(), String> {
        let mut slot = self.runtime_persistence.lock().map_err(|_| {
            "Package runtime-permissions persistence attachment lock poisoned".to_owned()
        })?;
        if slot.is_some() {
            return Err(
                "Package runtime-permissions persistence was bound more than once".to_owned(),
            );
        }
        *slot = Some(persistence);
        Ok(())
    }

    fn attach_permission_grant_state_consumer(
        &self,
        grant_state: Arc<dyn PackageRuntimePermissionGrantStateConsumer>,
    ) -> Result<(), String> {
        let mut slot = self.grant_state.lock().map_err(|_| {
            "Package runtime-permissions grant projection attachment lock poisoned".to_owned()
        })?;
        if slot.is_some() {
            return Err(
                "Package runtime-permissions grant projection was attached more than once"
                    .to_owned(),
            );
        }
        *slot = Some(grant_state);
        Ok(())
    }

    fn restore_runtime_permissions_state<F>(
        &self,
        user_id: u32,
        mut apply: F,
    ) -> Result<PackagePermissionPolicyRuntimePermissionsRecoveredState, CallbackFailure>
    where
        F: FnMut(&RuntimePermissionsDocument, bool) -> Result<(), String>,
    {
        if let Some(document) = self.read_modern_document(user_id)? {
            apply(&document, true).map_err(runtime_permissions_diagnostic)?;
            return Ok(
                PackagePermissionPolicyRuntimePermissionsRecoveredState::RuntimeState {
                    version: document.version(),
                    fingerprint: document.fingerprint().map(str::to_owned),
                },
            );
        }

        let Some(document) = self.read_legacy_document(user_id)? else {
            return Ok(PackagePermissionPolicyRuntimePermissionsRecoveredState::Missing);
        };
        apply(&document, false).map_err(runtime_permissions_diagnostic)?;
        Ok(PackagePermissionPolicyRuntimePermissionsRecoveredState::LegacyState)
    }

    fn schedule_runtime_permissions_state_write(&self, user_id: u32) -> Result<(), String> {
        let now = uptime_millis();
        let delay = next_runtime_permissions_write_delay_millis();
        let deadline = {
            let mut queue = self.lock_queue()?;
            self.debounce_handler
                .handler()
                .remove_equal_messages(WHAT_RUNTIME_PERMISSION_DEBOUNCE, Some(u64::from(user_id)))
                .map_err(|error| {
                    format!(
                        "Package runtime-permissions android.bg debounce removal failed for user {user_id}: {error}"
                    )
                })?;
            if let Some(initial) = queue.initial_mutations.get(&user_id).copied() {
                let latest = initial.saturating_add(RUNTIME_PERMISSION_WRITE_MAX_DELAY_MILLIS);
                if now.saturating_sub(initial) >= RUNTIME_PERMISSION_WRITE_MAX_DELAY_MILLIS {
                    now
                } else {
                    now.saturating_add(delay).min(latest)
                }
            } else {
                queue.initial_mutations.insert(user_id, now);
                now.saturating_add(delay)
            }
        };
        if let Err(error) = self.debounce_handler.send_at_time(
            RuntimePermissionsDebounceEvent::InvokePackageWrite { user_id },
            deadline,
            MessageOptions {
                what: WHAT_RUNTIME_PERMISSION_DEBOUNCE,
                object_token: Some(self.debounce_token),
                object_equality_key: Some(u64::from(user_id)),
                ..MessageOptions::default()
            },
        ) {
            if let Ok(mut queue) = self.queue.lock() {
                queue.initial_mutations.remove(&user_id);
            }
            return Err(format!(
                "Package runtime-permissions android.bg debounce rejected user {user_id}: {error}"
            ));
        }
        Ok(())
    }

    /// Mirrors `RuntimePermissionPersistence.onUserRemoved`: only the debounce message is
    /// cancelled. Its first-mutation and pending-document bookkeeping is intentionally retained,
    /// just as Settings leaves `mLastNotWrittenMutationTimesMillis`, `mWriteScheduled`, and its
    /// pending states untouched. Already-posted PackageHandler/PersistenceHandler work keeps the
    /// original handler semantics.
    fn cancel_runtime_permissions_state_write(&self, user_id: u32) -> Result<(), String> {
        self.debounce_handler
            .handler()
            .remove_equal_messages(WHAT_RUNTIME_PERMISSION_DEBOUNCE, Some(u64::from(user_id)))
            .map_err(|error| {
                format!(
                    "Package runtime-permissions android.bg debounce cancellation failed for user {user_id}: {error}"
                )
            })?;
        Ok(())
    }

    fn delete_runtime_permissions_state(&self, user_id: u32) -> Result<(), String> {
        self.persistence.delete_for_user(user_id).map_err(|error|
            format!("Package runtime-permissions delete for user {user_id}: {error}"))
    }

    fn dispatch_debounce(&self, user_id: u32) {
        match self.lock_queue() {
            Ok(mut queue) => {
                queue.initial_mutations.remove(&user_id);
            }
            Err(error) => {
                log::error!(
                    "Package runtime-permissions lost android.bg debounce for user {user_id}: {error}"
                );
                return;
            }
        }
        let persistence = match self.runtime_persistence() {
            Ok(persistence) => persistence,
            Err(error) => {
                log::error!(
                    "Package runtime-permissions lost android.bg write state for user {user_id}: {error}"
                );
                return;
            }
        };
        if let Err(error) = persistence.begin_async_write(user_id) {
            log::error!(
                "Package runtime-permissions android.bg write preparation failed for user {user_id}: {error}"
            );
            return;
        }
        if let Err(error) = self.package_handler.send(
            RuntimePermissionsPackageEvent::SnapshotPermissionState { user_id },
            MessageOptions {
                what: WHAT_RUNTIME_PERMISSION_PACKAGE_SNAPSHOT,
                object_token: Some(self.package_token),
                object_equality_key: Some(u64::from(user_id)),
                ..MessageOptions::default()
            },
        ) {
            log::error!(
                "PackageHandler rejected runtime-permissions snapshot for user {user_id}: {error}"
            );
        }
    }

    fn dispatch_package_snapshot(&self, user_id: u32) {
        let result = (|| {
            let persistence = self.runtime_persistence()?;
            // Package has already assembled the current generation and exact Package/shared-user
            // identities under its mutation monitor. Permission returns only its live grant rows.
            let (grant_snapshot, write) = persistence.prepare_write(user_id)?;
            // `writeStateForUser` samples version/fingerprint after the Package/Permission
            // records, then stages `mPendingStatesToWrite` for the second android.bg Handler.
            let document = runtime_permissions_document_with_metadata(grant_snapshot, &write);
            {
                let mut queue = self.lock_queue()?;
                queue.pending_documents.insert(user_id, document);
            }
            self.persistence_handler
                .send(
                    RuntimePermissionsPersistEvent::PersistPending,
                    MessageOptions {
                        what: WHAT_RUNTIME_PERMISSION_PERSIST,
                        object_token: Some(self.persistence_token),
                        ..MessageOptions::default()
                    },
                )
                .map_err(|error| {
                    format!(
                        "Package runtime-permissions android.bg persistence handler rejected user {user_id}: {error}"
                    )
                })
        })();
        if let Err(error) = result {
            log::error!("Package runtime-permissions snapshot failed for user {user_id}: {error}");
        }
    }

    fn dispatch_persist_pending(&self) -> Result<(), CallbackFailure> {
        self.write_pending_documents()
    }

    fn write_runtime_permissions_state_sync(
        &self,
        user_id: u32,
        document: RuntimePermissionsDocument,
    ) -> Result<(), CallbackFailure> {
        self.lock_queue().map_err(runtime_permissions_diagnostic)?.pending_documents.insert(user_id, document);
        self.write_pending_documents()
    }

    fn write_pending_documents(
        &self,
    ) -> Result<(), CallbackFailure> {
        loop {
            // SparseArray.keyAt(0)/removeAt(0), not take-all: a thrown reporter, failWrite
            // or uncaught Error leaves every not-yet-popped user in the same pending map.
            let next = {
                let mut queue = self.lock_queue().map_err(runtime_permissions_diagnostic)?;
                let user_id = queue.pending_documents.keys().next().copied();
                user_id.map(|user_id| (user_id, queue.pending_documents.remove(&user_id).expect("same pending key")))
            };
            let Some((user_id, document)) = next else { return Ok(()); };
            let _persistence_lock = self.persistence_lock.lock().map_err(|_|
                runtime_permissions_diagnostic("Package runtime-permissions persistence lock poisoned".to_owned()))?;
            self.persistence.write_for_user(&document, user_id)?;
        }
    }

    fn snapshot_permission_grant_state(
        &self,
        request: &PackageRuntimePermissionGrantStateRequest,
    ) -> Result<PackageRuntimePermissionGrantSnapshot, String> {
        let grant_state = self.grant_state()?;
        let snapshot = grant_state.snapshot_for_package_generation(
            request.user_id(),
            request.package_generation(),
            request.identities(),
        )?;
        if snapshot.package_generation() != request.package_generation()
            || snapshot.user_id() != request.user_id()
        {
            return Err(
                "Permission returned runtime-permission grants for a different Package generation or user"
                    .to_owned(),
            );
        }
        Ok(snapshot)
    }

    fn apply_permission_grant_state(
        &self,
        snapshot: PackageRuntimePermissionGrantSnapshot,
        identities: &[PackageRuntimePermissionIdentity],
        upgrade_from_pre_r: bool,
    ) -> Result<(), String> {
        self.grant_state()?
            .apply_for_package_generation(snapshot, identities, upgrade_from_pre_r)
    }

    fn read_modern_document(
        &self,
        user_id: u32,
    ) -> Result<Option<RuntimePermissionsDocument>, CallbackFailure> {
        let _persistence_lock = self.persistence_lock.lock().map_err(|_|
            runtime_permissions_diagnostic("Package runtime-permissions persistence lock poisoned".to_owned()))?;
        self.persistence.read_for_user(user_id)
    }

    fn read_legacy_document(
        &self,
        user_id: u32,
    ) -> Result<Option<RuntimePermissionsDocument>, CallbackFailure> {
        let path = self
            .data_root
            .join("system")
            .join("users")
            .join(user_id.to_string())
            .join("runtime-permissions.xml");
        #[cfg(target_os = "android")]
        {
            let file = native_file_path_client::FilePath::from_native_path(&path).map_err(runtime_permissions_io_failure)?;
            if !file.exists().map_err(|error| runtime_permissions_io_failure(error.into()))? { return Ok(None); }
            let input = match open_atomic_read(&path) {
                Ok(input) => input,
                Err(error) if native_framework::native_atomic_file::is_file_not_found(&error) => {
                    native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
                        "PackageManager", "No permissions state");
                    return Ok(None);
                }
                Err(error) => return Err(runtime_permissions_io_failure(error)),
            };
            // Both real callers hold the same PMS mutation monitor across existence,
            // open/read, these synchronous writes and closeQuietly. Short field loans
            // end before the parser advances or any checked failure is constructed.
            let parsed = parse_legacy_runtime_permissions_android(&input.0,
                |package, name| {
                    let Some(name) = name else { return Ok(false); };
                    let persistence = self.runtime_persistence().map_err(runtime_permissions_diagnostic)?;
                    let state = persistence.snapshot_authority.snapshot.read().map_err(|_|
                        runtime_permissions_diagnostic("Package snapshot read lock poisoned".to_owned()))?;
                    Ok(if package { state.settings.package(name).is_some() }
                        else { state.settings.shared_user(name).is_some() })
                },
                |version, fingerprint| self.record_legacy_metadata(user_id, version, fingerprint),
                |package, name, permission| {
                    use crate::native_package_state::settings::{
                        PackageLegacyPermissionGrant, PackageLegacyPermissionOwner,
                    };
                    let owner = if package { PackageLegacyPermissionOwner::Package(name.to_owned()) }
                        else { PackageLegacyPermissionOwner::SharedUser(name.to_owned()) };
                    let record = PackageLegacyPermissionGrant {
                        name: permission.name().map(str::to_owned),
                        granted: permission.is_granted(), flags: permission.flags(),
                    };
                    let persistence = self.runtime_persistence().map_err(runtime_permissions_diagnostic)?;
                    let mut state = persistence.snapshot_authority.snapshot.write().map_err(|_|
                        runtime_permissions_diagnostic("Package snapshot write lock poisoned".to_owned()))?;
                    // This is PackageSetting/SharedUserSetting's original transient
                    // LegacyPermissionState, not Permission's canonical grant authority.
                    state.settings.record_legacy_permission_state(owner, user_id,
                        Some(vec![record]), false);
                    Ok(())
                });
            let result = match parsed {
                Err(error) if native_framework::native_throwable_sdk::has_catch_membership(&error,
                        native_framework::native_throwable_sdk::CatchMembership::IOException)
                    || native_framework::native_throwable_sdk::has_catch_membership(&error,
                        native_framework::native_throwable_sdk::CatchMembership::XmlPullParser) => {
                    let cause = native_framework::native_throwable_sdk::retained_cause(&error)
                        .expect("original checked parser failure");
                    Err(native_framework::native_throwable_sdk::illegal_state_message_cause(
                        Some(&format!("Failed parsing permissions file: {}", path.display())
                            .to_utf16_vec()), cause))
                }
                result => result,
            };
            if let Err(error) = input.close() {
                if !error.is_io() { return Err(runtime_permissions_io_failure(error.into_io())); }
            }
            result.map(Some)
        }
        #[cfg(not(target_os = "android"))]
        let input = match open_atomic_read(&path) {
            Ok(input) => input,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(runtime_permissions_diagnostic(format!(
                    "open legacy Package Settings runtime-permissions file {}: {error}",
                    path.display()
                )));
            }
        };
        #[cfg(not(target_os = "android"))]
        {
        let document = parse_legacy_runtime_permissions(input)
            .map_err(|error| {
                runtime_permissions_diagnostic(format!(
                    "parse legacy Package Settings runtime-permissions file {}: {error}",
                    path.display()
                ))
            })?;
        // Portable host codec remains a complete-document helper; Android above
        // commits at the real streaming parser's metadata/item boundaries.
        self.record_legacy_metadata(user_id, document.version(),
            document.fingerprint().map(str::to_owned))?;
        Ok(Some(document))
        }
    }

    fn record_legacy_metadata(&self, user_id: u32, version: i32, fingerprint: Option<String>)
        -> Result<(), CallbackFailure> {
        let persistence = self.runtime_persistence().map_err(runtime_permissions_diagnostic)?;
        let mut state = persistence.lock_state().map_err(runtime_permissions_diagnostic)?;
        state.versions.insert(user_id, version);
        state.fingerprints.insert(user_id, fingerprint);
        Ok(())
    }

    fn runtime_persistence(
        &self,
    ) -> Result<Arc<PackagePermissionPolicyRuntimePermissionsPersistence>, String> {
        let slot = self.runtime_persistence.lock().map_err(|_| {
            "Package runtime-permissions persistence attachment lock poisoned".to_owned()
        })?;
        slot.as_ref().and_then(Weak::upgrade).ok_or_else(|| {
            "Package runtime-permissions persistence is unavailable during handler dispatch"
                .to_owned()
        })
    }

    fn grant_state(&self) -> Result<Arc<dyn PackageRuntimePermissionGrantStateConsumer>, String> {
        self.grant_state
            .lock()
            .map_err(|_| {
                "Package runtime-permissions grant projection attachment lock poisoned".to_owned()
            })?
            .clone()
            .ok_or_else(|| {
                "Package runtime-permissions handler ran before Permission's grant projection attached"
                    .to_owned()
            })
    }

    fn lock_queue(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, PackageRuntimePermissionsFileQueue>, String> {
        self.queue
            .lock()
            .map_err(|_| "Package runtime-permissions queue lock poisoned".to_owned())
    }
}


fn next_runtime_permissions_write_delay_millis() -> u64 {
    let value = RUNTIME_PERMISSION_WRITE_JITTER.fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed);
    let mixed = value ^ (value >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    RUNTIME_PERMISSION_WRITE_DELAY_MIN_MILLIS + mixed % RUNTIME_PERMISSION_WRITE_DELAY_SPAN_MILLIS
}

#[derive(Clone, Copy)]
#[cfg(not(target_os = "android"))]
enum LegacyRuntimePermissionOwner {
    Package,
    SharedUser,
}

#[cfg(target_os = "android")]
fn parse_legacy_runtime_permissions_android(
    input: &impl native_framework::native_xml::FileInput,
    mut is_known: impl FnMut(bool, Option<&str>) -> Result<bool, CallbackFailure>,
    mut record_metadata: impl FnMut(i32, Option<String>) -> Result<(), CallbackFailure>,
    mut put_permission: impl FnMut(bool, &str, &RuntimePermissionRecord) -> Result<(), CallbackFailure>,
) -> Result<RuntimePermissionsDocument, CallbackFailure> {
    use native_framework::native_xml::{Event, ResolvedReader};
    let mut parser = ResolvedReader::resolve_pull_parser(input).map_err(runtime_permissions_io_failure)?;
    let mut version = UPGRADE_RUNTIME_PERMISSIONS_VERSION;
    let mut fingerprint = None;
    let mut packages = BTreeMap::<String, Vec<RuntimePermissionRecord>>::new();
    let mut shared_users = BTreeMap::<String, Vec<RuntimePermissionRecord>>::new();
    loop {
        match parser.next_event().map_err(runtime_permissions_io_failure)? {
            Event::Start(element) if element.name == "runtime-permissions" => {
                version = match element.strict_integer_exception("version") {
                    Ok(version) => version,
                    Err(error) => {
                        let error = runtime_permissions_io_failure(error);
                        if !native_framework::native_throwable_sdk::is_exception(&error) { return Err(error); }
                        UPGRADE_RUNTIME_PERMISSIONS_VERSION
                    }
                };
                fingerprint = element.string("fingerprint");
                record_metadata(version, fingerprint.clone())?;
            }
            Event::Start(owner) if owner.name == "package" || owner.name == "shared-user" => {
                let package = owner.name == "package";
                let owner_name = owner.string("name");
                let known = is_known(package, owner_name.as_deref())?;
                if !known {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                        "PackageManager", &format!("Unknown {}:{}",
                            if owner.name == "package" { "package" } else { "shared user" },
                            owner_name.as_deref().unwrap_or("null")));
                }
                // Repeated owner sections merge into the SAME LegacyPermissionState;
                // an empty later section must not erase an earlier committed item.
                let known_name = owner_name.as_deref().filter(|_| known);
                if let Some(name) = known_name {
                    if package { packages.entry(name.to_owned()).or_default(); }
                    else { shared_users.entry(name.to_owned()).or_default(); }
                }
                loop {
                    match parser.next_event().map_err(runtime_permissions_io_failure)? {
                        Event::Start(item) if item.name == "item" => {
                            let Some(owner_name) = known_name else { continue; };
                            let name = item.string("name");
                            let granted = item.boolean("granted", true);
                            let flags = match item.strict_integer_hex_exception("flags") {
                                Ok(flags) => flags as u32,
                                Err(error) => {
                                    let error = runtime_permissions_io_failure(error);
                                    if !native_framework::native_throwable_sdk::is_exception(&error) { return Err(error); }
                                    0
                                }
                            };
                            let permission = RuntimePermissionRecord::from_nullable_name(name, granted, flags);
                            // The actual Package/SharedUser lookup precedes all item attributes.
                            // Commit before advancing the parser: a later XML/IO failure keeps
                            // this item, including null-name and same-name replacement.
                            put_permission(package, owner_name, &permission)?;
                            let permissions = if package {
                                packages.entry(owner_name.to_owned()).or_default()
                            } else {
                                shared_users.entry(owner_name.to_owned()).or_default()
                            };
                            if let Some(previous) = permissions.iter_mut()
                                .find(|previous| previous.name() == permission.name()) {
                                *previous = permission;
                            } else { permissions.push(permission); }
                        }
                        Event::End { depth, .. } if depth == owner.depth => break,
                        Event::EndDocument => break,
                        _ => {}
                    }
                }
            }
            Event::EndDocument => {
                let mut document = RuntimePermissionsDocument::new(version, fingerprint);
                for (name, permissions) in packages { document.set_package_permissions(name, permissions); }
                for (name, permissions) in shared_users { document.set_shared_user_permissions(name, permissions); }
                return Ok(document);
            }
            _ => {}
        }
    }
}

#[cfg(not(target_os = "android"))]
fn parse_legacy_runtime_permissions(
    reader: impl io::Read,
) -> Result<RuntimePermissionsDocument, String> {
    let parser = EventReader::new(reader);
    let mut stack = Vec::<String>::new();
    let mut metadata = PackagePermissionPolicyRuntimePermissionsMetadata::new(
        UPGRADE_RUNTIME_PERMISSIONS_VERSION,
        None,
    );
    let mut packages = BTreeMap::<String, Vec<RuntimePermissionRecord>>::new();
    let mut shared_users = BTreeMap::<String, Vec<RuntimePermissionRecord>>::new();
    let mut current_owner: Option<(LegacyRuntimePermissionOwner, String)> = None;
    let mut saw_root = false;

    for event in parser {
        match event.map_err(|error| error.to_string())? {
            ReaderEvent::StartElement {
                name, attributes, ..
            } => {
                let local_name = name.local_name;
                let parent = stack.last().map(String::as_str);
                if stack.is_empty() {
                    if local_name != "runtime-permissions" {
                        return Err(format!(
                            "unexpected legacy runtime-permissions root <{local_name}>"
                        ));
                    }
                    if saw_root {
                        return Err("multiple legacy runtime-permissions roots".to_owned());
                    }
                    saw_root = true;
                    let version = legacy_attribute(&attributes, "version")
                        .map(|value| {
                            value.parse::<i32>().map_err(|error| {
                                format!(
                                    "invalid legacy runtime-permissions version {value:?}: {error}"
                                )
                            })
                        })
                        .transpose()?
                        .unwrap_or(UPGRADE_RUNTIME_PERMISSIONS_VERSION);
                    metadata = PackagePermissionPolicyRuntimePermissionsMetadata::new(
                        version,
                        legacy_attribute(&attributes, "fingerprint").map(str::to_owned),
                    );
                } else if parent == Some("runtime-permissions")
                    && (local_name == "package" || local_name == "shared-user")
                {
                    let name = legacy_required_attribute(&attributes, "name", &local_name)?;
                    let owner = if local_name == "package" {
                        LegacyRuntimePermissionOwner::Package
                    } else {
                        LegacyRuntimePermissionOwner::SharedUser
                    };
                    match owner {
                        LegacyRuntimePermissionOwner::Package => {
                            packages.entry(name.clone()).or_default();
                        }
                        LegacyRuntimePermissionOwner::SharedUser => {
                            shared_users.entry(name.clone()).or_default();
                        }
                    }
                    current_owner = Some((owner, name));
                } else if (parent == Some("package") || parent == Some("shared-user"))
                    && local_name == "item"
                {
                    let permission_name = legacy_required_attribute(&attributes, "name", "item")?;
                    let granted = legacy_attribute(&attributes, "granted")
                        .map(|value| value.eq_ignore_ascii_case("true"))
                        .unwrap_or(true);
                    let flags = legacy_attribute(&attributes, "flags")
                        .map(|value| {
                            let value = value.strip_prefix("0x").unwrap_or(value);
                            u32::from_str_radix(value, 16).map_err(|error| {
                                format!("invalid legacy permission flags {value:?}: {error}")
                            })
                        })
                        .transpose()?
                        .unwrap_or(0);
                    let record = RuntimePermissionRecord::new(permission_name, granted, flags);
                    let (owner, name) = current_owner.as_ref().ok_or_else(|| {
                        "legacy permission item has no package/shared-user owner".to_owned()
                    })?;
                    match owner {
                        LegacyRuntimePermissionOwner::Package => packages
                            .get_mut(name)
                            .ok_or_else(|| {
                                "legacy package owner disappeared while parsing".to_owned()
                            })?
                            .push(record),
                        LegacyRuntimePermissionOwner::SharedUser => shared_users
                            .get_mut(name)
                            .ok_or_else(|| {
                                "legacy shared-user owner disappeared while parsing".to_owned()
                            })?
                            .push(record),
                    }
                }
                stack.push(local_name);
            }
            ReaderEvent::EndElement { name } => {
                let actual = stack.pop().ok_or_else(|| {
                    "legacy runtime-permissions end element has no start".to_owned()
                })?;
                if actual != name.local_name {
                    return Err(format!(
                        "legacy runtime-permissions close </{}> does not match <{actual}>",
                        name.local_name
                    ));
                }
                if actual == "package" || actual == "shared-user" {
                    current_owner = None;
                }
            }
            _ => {}
        }
    }
    if !saw_root || !stack.is_empty() {
        return Err("incomplete legacy runtime-permissions XML".to_owned());
    }
    let mut document = RuntimePermissionsDocument::new(
        metadata.version(),
        metadata.fingerprint().map(str::to_owned),
    );
    for (name, records) in packages {
        document.set_package_permissions(name, records);
    }
    for (name, records) in shared_users {
        document.set_shared_user_permissions(name, records);
    }
    Ok(document)
}

#[cfg(not(target_os = "android"))]
fn legacy_attribute<'a>(
    attributes: &'a [xml::attribute::OwnedAttribute],
    name: &str,
) -> Option<&'a str> {
    attributes
        .iter()
        .find(|attribute| attribute.name.local_name == name)
        .map(|attribute| attribute.value.as_str())
}

#[cfg(not(target_os = "android"))]
fn legacy_required_attribute(
    attributes: &[xml::attribute::OwnedAttribute],
    name: &str,
    element: &str,
) -> Result<String, String> {
    legacy_attribute(attributes, name)
        .map(str::to_owned)
        .ok_or_else(|| format!("legacy <{element}> is missing {name:?}"))
}

/// Live, Package-owned source for the narrow PermissionPolicy adapter.
///
/// It holds only handles to Package's existing snapshot and PackageSender callback endpoint. No
/// registry/cache is copied: every query takes a fresh Package snapshot, and lifecycle callbacks
/// register directly in Package's existing observer endpoint at the adapter's real registration
/// point.
pub struct PackagePermissionPolicyProjection {
    snapshot_authority: PackageSnapshotAuthority,
    package_observer_endpoint: Arc<PackageSystemDataLoaderRemovalPackageCallbacksEndpoint>,
    broadcast_delivery: Arc<PackagePermissionPolicyBroadcastDelivery>,
    runtime_permissions_persistence: Arc<PackagePermissionPolicyRuntimePermissionsPersistence>,
}

impl super::settings_persistence::RuntimePermissionsWriter for PackagePermissionPolicyProjection {
    fn schedule(&self, user_id: u32) -> Result<(), String> {
        self.schedule_runtime_permissions_write(user_id)
    }
    fn write_sync(&self, user_id: u32) -> Result<(), CallbackFailure> {
        self.write_runtime_permissions_sync(user_id)
    }
    fn ensure_recovered(&self, user_id: u32) -> Result<(), CallbackFailure> {
        self.ensure_runtime_permissions_recovered(user_id)
    }
    fn cancel_user(&self, user_id: u32) -> Result<(), String> {
        self.cancel_runtime_permissions_user(user_id)
    }
}

impl PackagePermissionPolicyProjection {
    pub(crate) fn new(
        snapshot_authority: PackageSnapshotAuthority,
        package_observer_endpoint: Arc<PackageSystemDataLoaderRemovalPackageCallbacksEndpoint>,
        package_mutation_lock: PackageMutationLock,
        runtime_permissions_background_handler: Handler,
        package_handler: Handler,
        runtime_permissions_data_root: PathBuf,
        persistence: Arc<dyn RuntimePermissionsPersistence>,
    ) -> Result<Arc<Self>, String> {
        let runtime_permissions_persistence =
            PackagePermissionPolicyRuntimePermissionsPersistence::new(
                snapshot_authority.clone(),
                package_mutation_lock,
                runtime_permissions_background_handler,
                package_handler,
                runtime_permissions_data_root,
                persistence,
            )?;
        Ok(Arc::new(Self {
            runtime_permissions_persistence,
            snapshot_authority,
            package_observer_endpoint,
            broadcast_delivery: PackagePermissionPolicyBroadcastDelivery::new(),
        }))
    }

    /// Registers PermissionPolicy's one long-lived API-34 PackageList observer.
    ///
    /// Original onStart registers this before its later broadcast receiver; the latter is not
    /// a prerequisite for the PackageList registration. Added/changed callbacks enter at the
    /// `NotifyPackageList` step after PackageSender broadcast acceptance; removed callbacks enter
    /// only at the existing post-`PACKAGE_FULLY_REMOVED` PackageSender notification point.
    pub fn register_package_observer(
        &self,
        observer: Arc<dyn PackagePermissionPolicyPackageObserver>,
    ) -> Result<(), String> {
        self.package_observer_endpoint
            .get_package_list(Some(Arc::new(PackagePermissionPolicyPackageListAdapter {
                observer,
            })))?;
        Ok(())
    }

    /// Registers PermissionPolicy's one package-broadcast receiver edge.
    pub fn register_package_broadcast_observer(
        &self,
        observer: Arc<dyn PackagePermissionPolicyPackageBroadcastObserver>,
    ) -> Result<(), String> {
        self.broadcast_delivery.register(observer)
    }

    /// Fresh PackageInfo-equivalent facts for one package and Android user.
    pub fn package_for_user(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<PackagePermissionPolicyPackageSnapshot>, String> {
        if package_name.is_empty() {
            return Err("PermissionPolicy Package query has an empty package name".to_owned());
        }
        self.snapshot_authority
            .permission_policy_package_for_user(package_name, user_id)
    }

    /// Final Package boot scan order used by PermissionPolicy's all-package reconciliation.
    pub fn package_names_in_scan_order(&self) -> Result<Vec<String>, String> {
        self.snapshot_authority
            .permission_policy_package_names_in_scan_order()
    }

    /// Current installed shared-UID members for one package/user in Package Settings membership
    /// order. A non-shared or absent package returns an empty list, exactly as `Computer`.
    pub fn shared_uid_packages_for_package(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Vec<String>, String> {
        self.snapshot_authority
            .permission_policy_shared_uid_package_names_for_package(package_name, user_id)
    }

    /// Complete Package names for one UID in Package Settings shared-member order.
    ///
    /// This intentionally has no `package_for_uid` convenience selection. Callers that need a
    /// package must use a name from this complete result and re-query it for the relevant user.
    pub fn package_names_for_uid(&self, uid: u32) -> Result<Vec<String>, String> {
        self.snapshot_authority
            .permission_policy_package_names_for_uid(uid)
    }

    /// API-34 `PackageManagerInternal.getPackage(uid) != null` presence test without exposing a
    /// selected package identity.
    pub fn has_package_for_uid(&self, uid: u32) -> Result<bool, String> {
        self.snapshot_authority
            .permission_policy_has_package_for_uid(uid)
    }

    /// API-34 `PackageManagerInternal.isPermissionUpgradeNeeded(userId)` from Package Settings'
    /// live runtime-permission sub-owner.  It is unavailable until raw state recovery and the
    /// Package-resolved PermissionController version comparison have both completed.
    pub fn is_runtime_permissions_upgrade_needed(&self, user_id: u32) -> Result<bool, String> {
        self.runtime_permissions_persistence
            .is_permission_upgrade_needed(user_id)
    }

    /// API-34 `PackageManagerInternal.updateRuntimePermissionsFingerprint(userId)`.
    ///
    /// PermissionPolicy calls this only after a successful Controller grant/upgrade followed by
    /// `updateUserSensitive`.  Package stores its current extended fingerprint, clears this
    /// user's upgrade-needed bit, and asks the real raw writer to make the asynchronous write.
    pub fn update_runtime_permissions_fingerprint(&self, user_id: u32) -> Result<(), String> {
        self.runtime_permissions_persistence
            .update_runtime_permissions_fingerprint(user_id)
    }

    /// Package Settings' `setVersion(version, userId)` counterpart for the Permission owner.
    /// The raw writer samples the current value later on its attached queue.
    pub fn set_runtime_permissions_version(
        &self,
        user_id: u32,
        version: i32,
    ) -> Result<(), String> {
        self.runtime_permissions_persistence
            .set_runtime_permissions_version(user_id, version)
    }

    /// Package Settings' original getVersion, independent of package-list/boot-state queries.
    pub fn runtime_permissions_version(&self, user_id: u32) -> Result<i32, String> {
        self.runtime_permissions_persistence
            .runtime_permissions_version(user_id)
    }

    /// Performs the original synchronous per-user Settings recovery before any policy work for a
    /// newly created/restored user.
    pub fn restore_runtime_permissions_state_for_user(&self, user_id: u32) -> Result<(), CallbackFailure> {
        self.runtime_permissions_persistence
            .restore_runtime_permissions_state_for_user(user_id)
    }

    /// Performs Package Settings' runtime-permission user-removal half and deletes its own
    /// modern file authority.
    pub fn remove_runtime_permissions_state_for_user(&self, user_id: u32) -> Result<(), String> {
        self.runtime_permissions_persistence
            .remove_runtime_permissions_state_for_user(user_id)
    }

    /// Permission's asynchronous persistence scheduler endpoint. Package retains both Handler
    /// identities, debounce state, metadata and physical files.
    pub fn schedule_runtime_permissions_write(&self, user_id: u32) -> Result<(), String> {
        self.runtime_permissions_persistence
            .write_state_for_user_async(user_id)
    }

    /// Permission's synchronous persistence endpoint. Package snapshots grants through the one
    /// attached generation-bound projection and drains its real pending-state map inline.
    pub fn write_runtime_permissions_sync(&self, user_id: u32) -> Result<(), CallbackFailure> {
        self.runtime_permissions_persistence
            .write_state_for_user_sync(user_id)
    }

    /// Ensures Package Settings has synchronously recovered this user, accepting an already
    /// acknowledged current boot recovery as success.
    pub fn ensure_runtime_permissions_recovered(&self, user_id: u32) -> Result<(), CallbackFailure> {
        self.runtime_permissions_persistence
            .ensure_runtime_permissions_state_recovered(user_id)
    }

    /// Permission's user-removal scheduler endpoint. Package cancels the original debounce,
    /// clears Settings metadata and deletes its physical runtime-permissions files.
    pub fn cancel_runtime_permissions_user(&self, user_id: u32) -> Result<(), String> {
        self.runtime_permissions_persistence
            .remove_runtime_permissions_state_for_user(user_id)
    }

    pub(crate) fn broadcast_delivery_endpoint(
        &self,
    ) -> PackagePermissionPolicyBroadcastDeliveryEndpoint {
        self.broadcast_delivery.endpoint()
    }

    pub(crate) fn acknowledge_broadcast_delivery_attachment(&self) -> Result<(), String> {
        self.broadcast_delivery.acknowledge_d03_attachment()
    }

    /// Attach Permission's existing grant projection and restore each known user's file at
    /// Settings.readLPw's original pre-scan slot. Later Policy composition reuses this writer.
    /// This stage does not query the scanned PermissionController or mark Policy ready.
    pub fn restore_permission_grants_before_scan(
        &self,
        grant_state: Arc<dyn PackageRuntimePermissionGrantStateConsumer>,
    ) -> Result<(), CallbackFailure> {
        self.runtime_permissions_persistence.restore_permission_grants_before_scan(grant_state)
    }

    /// Complete PMS's post-scan PermissionController version comparison on the same restored
    /// persistence. Acknowledge the current scan generation without another read or apply.
    pub(crate) fn complete_runtime_permissions_boot_restore(&self) -> Result<(), CallbackFailure> {
        self.runtime_permissions_persistence.complete_runtime_permissions_boot_restore()
    }
}

/// One wrapped observer in PackageObserverHelper's shared active snapshot.
struct PackagePermissionPolicyPackageListAdapter {
    observer: Arc<dyn PackagePermissionPolicyPackageObserver>,
}

impl PackageListObserver for PackagePermissionPolicyPackageListAdapter {
    fn on_package_added(&self, package_name: &str, app_id: i32) -> Result<(), String> {
        self.observer
            .on_package_added(package_name, package_observer_app_id(app_id, "added")?)
    }

    fn on_package_changed(&self, package_name: &str, app_id: i32) -> Result<(), String> {
        self.observer
            .on_package_changed(package_name, package_observer_app_id(app_id, "changed")?)
    }
    fn on_package_removed(&self, package_name: &str, uid: i32) -> Result<(), String> {
        if uid < 0 {
            return Err(format!(
                "PermissionPolicy removed PackageList notification has negative UID {uid}"
            ));
        }
        let app_id = u32::try_from(uid.rem_euclid(PER_USER_RANGE)).map_err(|_| {
            format!("PermissionPolicy removed PackageList UID {uid} has an invalid appId")
        })?;
        self.observer.on_package_removed(package_name, app_id)
    }
}

fn package_observer_app_id(app_id: i32, event: &str) -> Result<u32, String> {
    let app_id = u32::try_from(app_id).map_err(|_| {
        format!("PermissionPolicy {event} PackageList notification has negative appId {app_id}")
    })?;
    if app_id >= PER_USER_RANGE as u32 {
        return Err(format!(
            "PermissionPolicy {event} PackageList notification appId {app_id} is outside Android's appId range"
        ));
    }
    Ok(app_id)
}

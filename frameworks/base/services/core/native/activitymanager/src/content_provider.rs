// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 `ContentProviderHelper` lifecycle and publication authority.
//!
//! `ProviderMap`, provider records, connections and launching-provider state remain AMS-owned.
//! Package, permission/AppOps/URI-grant, user and process facts are read from their live owners at
//! each acquisition boundary.  Provider data remains entirely in the D05 endpoint.

#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::broadcast_policy::BroadcastPolicyPermissionSource;
use super::permission::ActivityManagerPermissionAuthority;
use super::user_controller::{ActivityManagerIncomingUserError, UserControllerAuthority};
use super::process::{
    HostingRecord, HostingType, ProcessKey, ProcessListAuthority, ProcessSnapshot,
    ProcessServiceReference, ProcessRecordReportReference,
    ProcessStartDisposition, ProcessStartSpec, SCHED_GROUP_BACKGROUND,
};
use binder::SpIBinder;
use native_framework::native_content_adapter::{
    ContentProviderAcquireAuthority, ContentProviderAcquireResult,
    ContentProviderLoadedPackageInfo, ContentProviderPublicationFactsAuthority,
    ContentProviderPublicationInfo, ContentProviderPublicationProcessRegistration,
    ContentProviderPublicationProcessRegistry, LocalContentProviderAcquireResult,
    RemoteContentProviderAcquireResult, PendingContentProviderAcquireResult,
};
use native_framework::native_content_runtime::{
    AcquiredExternalProvider, AcquiredProvider, ContentError, ContentProviderConnection,
    ContentProviderEndpoint, ContentProviderLaunchSpec, ContentProviderLifecycleAuthority,
    ContentProviderProcessToken, ContentProviderPublicationAuthority, ExternalProviderToken,
    ProviderReference, PublishedContentProvider,
};
use native_framework::native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, MessageOptions, ObjectToken, TypedEventDispatcher, TypedHandler,
};

// Only explicit original permission-denial decisions use this constructor. Native stale/
// generation diagnostics and erased dependency errors must not acquire its catch membership.
fn security_failure(message: String) -> ContentError {
    #[cfg(target_os = "android")]
    { ContentError::Original(native_throwable_sdk::security_message(
        Some(&message.to_utf16_vec()))) }
    #[cfg(not(target_os = "android"))]
    { ContentError::PermissionDenied(message) }
}
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

fn handler_failure(error: HandlerError) -> CallbackFailure {
    match error {
        HandlerError::CallbackFailed(failure) => failure,
        other => CallbackFailure::new(other),
    }
}

const USER_SYSTEM: i32 = 0;
const USER_ALL: i32 = -1;
const PER_USER_RANGE: u32 = 100_000;
const AID_ROOT: u32 = 0;
const AID_SYSTEM: u32 = 1_000;
const MAX_PROVIDER_RESTARTS: u8 = 3;
pub const CONTENT_PROVIDER_PUBLISH_TIMEOUT_MILLIS: u64 = 20_000;
pub const CONTENT_PROVIDER_REMOVE_DELAY_MILLIS: u64 = 5_000;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn valid_provider_segment(value: &str) -> bool {
    !value.as_bytes().contains(&0) && !value.as_bytes().contains(&b';')
}

fn valid_pattern_kind(kind: i32) -> bool {
    matches!(kind, 0 | 1 | 2 | 3 | 4)
}

fn canonical_absolute_path(value: &str) -> bool {
    if value.is_empty() || value.contains('\0') {
        return false;
    }
    let mut components = Path::new(value).components();
    matches!(components.next(), Some(Component::RootDir))
        && components.all(|component| matches!(component, Component::Normal(_)))
}

fn same_external_token_allocation(
    left: &Arc<dyn ExternalProviderToken>,
    right: &Arc<dyn ExternalProviderToken>,
) -> bool {
    // Callers first match binder_identity. The allocation address then rejects an in-process
    // capability object replacement without treating a trait-object vtable as identity.
    std::ptr::eq(
        Arc::as_ptr(left) as *const (),
        Arc::as_ptr(right) as *const (),
    )
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderCallingIdentity {
    pub pid: i32,
    pub uid: u32,
}

#[derive(Clone, Copy)]
enum ExternalProviderAccess {
    Caller,
    MimeFilter { across_users: bool },
}

struct MimeProviderToken(ObjectToken);

impl ExternalProviderToken for MimeProviderToken {
    fn binder_identity(&self) -> u64 { self.0.as_raw() }
    fn is_alive(&self) -> bool { true }
}

/// Narrow `ActivityManagerInternal` projection consumed only by ContentService. It retains the
/// canonical ContentProviderHelper authority and exposes no ProviderMap mutation surface.
#[derive(Clone)]
pub struct ActivityManagerContentServiceProjection {
    authority: ActivityManagerContentProviderAuthority,
    users: Arc<UserControllerAuthority>,
}

impl ActivityManagerContentServiceProjection {
    pub fn new(authority: ActivityManagerContentProviderAuthority,
        users: Arc<UserControllerAuthority>) -> Self {
        Self { authority, users }
    }

    pub fn check_content_provider_access(
        &self,
        authority: &str,
        requested_user_id: i32,
        caller_pid: i32,
        caller_uid: u32,
    ) -> Result<Option<String>, CallbackFailure> {
        self.authority.check_content_provider_access(
            authority,
            requested_user_id,
            &self.users,
            &ProviderCallingIdentity {
                pid: caller_pid,
                uid: caller_uid,
            },
        )
    }
}

/// The Binder service adapter captures this before clearing identity.  Package names supplied by
/// a client are never used as identity.
pub trait ContentProviderCallingIdentitySource: Send + Sync + 'static {
    fn calling_identity(&self) -> Result<ProviderCallingIdentity, String>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderPathPermission {
    pub pattern: String,
    pub kind: i32,
    pub read_permission: Option<String>,
    pub write_permission: Option<String>,
}

/// Metadata-only ProviderInfo used by checkContentProviderAccess, never an acquire candidate.
pub struct ContentProviderAccessInfo {
    pub class_name: String,
    pub authority: Option<String>,
    pub uid: u32,
    pub exported: bool,
    pub read_permission: Option<String>,
    pub write_permission: Option<String>,
    pub path_permissions: Vec<ProviderPathPermission>,
}

/// Package-owned immutable code/shared-UID facts from the same snapshot as ProviderInfo.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentProviderLoadedPackageFacts {
    pub shared_uid: bool,
    pub base_code_path: String,
    pub split_code_paths: BTreeMap<String, String>,
    pub data_dir: String,
    pub credential_protected_data_dir: Option<String>,
    pub device_protected_data_dir: Option<String>,
    pub default_to_device_protected_storage: bool,
    pub selected_isa: String,
    pub native_image_path: Option<String>,
    pub native_image_id: Option<[u8; 32]>,
    pub base_resource_path: String,
    pub split_resource_paths: Vec<String>,
    pub shared_library_resource_paths: Vec<String>,
    pub overlay_paths: Vec<String>,
    pub base_configuration_split_indices: Option<Vec<usize>>,
}

/// One ProviderInfo from the exact per-package PackageInfo read performed on user unlock.
/// Storage's cross-package LoadedApk join is deliberately deferred until AMS selects this row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EncryptionUnawareProviderCandidate {
    pub publication_info: ContentProviderPublicationInfo,
    pub loaded_package: ContentProviderLoadedPackageFacts,
}

/// `installEncryptionUnawareProviders` catches only RemoteException around each whole package.
/// The source decides the class at its Binder boundary; AMS never guesses from text.
#[derive(Clone, Debug)]
pub enum EncryptionUnawareProviderCallError {
    Remote(CallbackFailure),
    Runtime(CallbackFailure),
}

impl std::fmt::Display for EncryptionUnawareProviderCallError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Remote(error) | Self::Runtime(error) => std::fmt::Display::fmt(error, output),
        }
    }
}

impl std::error::Error for EncryptionUnawareProviderCallError {}

/// Immutable ProviderInfo/ApplicationInfo projection from Package's current generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentProviderPackageFacts {
    pub package_generation: u64,
    pub package_name: String,
    pub class_name: String,
    pub process_name: String,
    pub authorities: Vec<String>,
    pub user_id: i32,
    pub uid: u32,
    pub exported: bool,
    pub installed: bool,
    pub hidden: bool,
    pub suspended: bool,
    pub component_enabled: bool,
    pub application_enabled: bool,
    pub direct_boot_aware: bool,
    pub visible_to_instant_apps: bool,
    pub read_permission: Option<String>,
    pub write_permission: Option<String>,
    pub path_permissions: Vec<ProviderPathPermission>,
    pub multiprocess: bool,
    pub init_order: i32,
    pub system_app: bool,
    pub singleton_candidate: bool,
    pub loaded_package: ContentProviderLoadedPackageFacts,
    pub process_start: ProcessStartSpec,
    /// Complete ProviderInfo from the same Package snapshot as every fact above. Warm
    /// scheduleInstallProvider and publication validation must use this value unchanged.
    pub publication_info: ContentProviderPublicationInfo,
}

impl ContentProviderPackageFacts {
    fn validate(&self, requested_authority: &str, requested_user: i32) -> Result<(), String> {
        self.validate_for_bind(requested_user)?;
        if !self
            .authorities
            .iter()
            .any(|item| item == requested_authority)
        {
            return Err("Package resolution did not own the requested authority".to_owned());
        }
        Ok(())
    }

    fn validate_for_bind(&self, expected_user: i32) -> Result<(), String> {
        let distinct_authorities: BTreeSet<&str> =
            self.authorities.iter().map(String::as_str).collect();
        if self.package_generation == 0
            || self.package_name.is_empty()
            || self.class_name.is_empty()
            || self.process_name.is_empty()
            || distinct_authorities.len() != self.authorities.len()
            || !self
                .authorities
                .iter()
                .all(|authority| valid_provider_segment(authority))
            || self.user_id != expected_user
            || !self.installed
            || self.hidden
            || self.suspended
            || !self.component_enabled
            || !self.application_enabled
            || self.path_permissions.iter().any(|permission| {
                permission.pattern.as_bytes().contains(&0) || !valid_pattern_kind(permission.kind)
            })
            || !canonical_absolute_path(&self.loaded_package.base_code_path)
            || self
                .loaded_package
                .split_code_paths
                .iter()
                .any(|(name, path)| name.is_empty() || !canonical_absolute_path(path))
            || self
                .publication_info
                .split_name
                .as_ref()
                .map_or(false, |name| {
                    !self.loaded_package.split_code_paths.contains_key(name)
                })
            || self.publication_info.loaded_package.is_some()
            || self.process_start.key.process_name != self.process_name
            || self.process_start.package_name != self.package_name
            || self.process_start.package_uid != self.uid
            || i32::try_from(self.process_start.user_id).unwrap_or(-1) != self.user_id
            || !provider_fact_matches_publication_info(self, &self.publication_info)
        {
            return Err("Package returned inconsistent ProviderInfo facts".to_owned());
        }
        Ok(())
    }
}

/// Joins the already-resolved Package row to Storage's current application-bind projection.
/// Implementations retain no projection and must perform the final Package/Storage generation
/// check immediately before returning.
pub trait ContentProviderLoadedPackageSource: Send + Sync + 'static {
    /// Original generateApplicationProviders/installProvider cross-package member
    /// of this same UID/process, not the separate multiprocess canRunHere case.
    fn loaded_package_for_bind(
        &self, process: &ProcessSnapshot, provider: &ContentProviderPackageFacts,
    ) -> Result<ContentProviderLoadedPackageInfo, String>;

    fn loaded_package_for_process(
        &self,
        process: &ProcessSnapshot,
        provider: &ContentProviderPackageFacts,
    ) -> Result<ContentProviderLoadedPackageInfo, String>;

    fn loaded_package_for_unlocked_provider(
        &self,
        process: &ProcessSnapshot,
        provider: &EncryptionUnawareProviderCandidate,
    ) -> Result<ContentProviderLoadedPackageInfo, CallbackFailure>;
}

pub trait ContentProviderPackageSource: Send + Sync + 'static {
    fn notify_provider_package_use(&self, package: &str) -> Result<(), String>;
    fn resolve_provider_for_access(&self, _authority: &str, _user_id: i32, _calling_uid: i32)
        -> Result<Option<ContentProviderAccessInfo>, String> {
        Err("Package observer ProviderInfo metadata source is unavailable".to_owned())
    }
    fn encryption_unaware_package_providers(
        &self,
        process: &ProcessSnapshot,
        package_name: &str,
    ) -> Result<Option<Vec<EncryptionUnawareProviderCandidate>>,
        EncryptionUnawareProviderCallError>;

    fn resolve_provider(
        &self,
        authority: &str,
        user_id: i32,
    ) -> Result<Option<ContentProviderPackageFacts>, String>;

    /// Performs one generation-bound Package snapshot read and returns the complete, already
    /// stably initOrder-sorted ProviderInfo batch plus AMS process-start facts. Both vectors have
    /// identical component order and generation and are produced under that one snapshot lock.
    fn provider_bind_batch(
        &self,
        process: &ProcessSnapshot,
        expected_package_generation: Option<u64>,
    ) -> Result<
        (
            u64,
            Vec<ContentProviderPackageFacts>,
            Vec<ContentProviderPublicationInfo>,
        ),
        String,
    >;

    /// Consumes Package's one boot-time `installSystemProviders` batch for the exact installed
    /// system ProcessRecord. The source alone retains Package's original
    /// `SystemProcessStartProjection`; AMS receives only the already-mapped, move-only
    /// ProviderInfo facts needed to construct the matching ProviderRecords.
    fn take_system_provider_bind_batch(
        &self,
        process: &ProcessSnapshot,
    ) -> Result<
        (
            u64,
            Vec<ContentProviderPackageFacts>,
            Vec<ContentProviderPublicationInfo>,
        ),
        String,
    >;

    /// Rechecks the Package generation consumed by the system-provider batch without issuing a
    /// second provider query or reconstructing its rows.
    fn system_provider_batch_is_current(
        &self,
        process: &ProcessSnapshot,
        package_generation: u64,
    ) -> Result<bool, String>;

    fn filter_app_access(
        &self,
        provider_package: &str,
        calling_uid: u32,
        user_id: i32,
    ) -> Result<bool, String>;
}

/// D02/D05/User facts used by `checkContentProviderPermission`.  Implementations must perform
/// checks against live permission/AppOps/URI-grant state and must fail closed when unavailable.
pub trait ContentProviderAccessSource: Send + Sync + 'static {
    fn verify_calling_package(&self, uid: u32, package_name: &str) -> Result<bool, String>;
    fn reject_isolated(&self, uid: u32) -> Result<(), String>;
    /// Returns true for ordinary UIDs; SDK-sandbox UIDs consult SdkSandboxManagerLocal.
    fn sdk_sandbox_may_access(
        &self,
        uid: u32,
        provider: &ContentProviderPackageFacts,
    ) -> Result<bool, String>;
    fn is_instant_app(&self, uid: u32) -> Result<bool, String>;
    fn is_user_unlocked(&self, user_id: i32) -> Result<bool, String>;
    fn enforce_external_provider_access(&self, pid: i32, uid: u32) -> Result<(), String>;
    fn enforce_provider_anr_access(&self, pid: i32, uid: u32) -> Result<(), String>;
    /// `UserController.unsafeConvertIncomingUser`, used only to select facts for the URI-grant
    /// check which must precede cross-user enforcement.
    fn unsafe_convert_incoming_user(&self, requested_user_id: i32) -> Result<i32, String>;
    fn handle_incoming_user(
        &self,
        pid: i32,
        uid: u32,
        requested_user_id: i32,
        authority: &str,
    ) -> Result<i32, String>;
    fn is_user_running(&self, user_id: i32) -> Result<bool, String>;
    fn check_component_permission(
        &self,
        permission: Option<&str>,
        calling_pid: i32,
        calling_uid: u32,
        owning_uid: u32,
        exported: bool,
    ) -> Result<bool, String>;
    fn check_authority_grant(
        &self,
        calling_uid: u32,
        provider: &ContentProviderPackageFacts,
        user_id: i32,
        check_cross_user: bool,
    ) -> Result<bool, String>;
    /// The same UGM authority query for the metadata-only observer check. Resolving a
    /// ProviderInfo must not turn into acquisition, Storage/LoadedApk validation or launch.
    fn check_observer_authority_grant(
        &self,
        calling_uid: u32,
        provider: &ContentProviderAccessInfo,
        user_id: i32,
        check_cross_user: bool,
    ) -> Result<bool, CallbackFailure>;
    /// Original provider-use report before, and outside, package-unstop's IllegalArgument catch.
    fn report_provider_component_used(
        &self,
        provider: &ContentProviderPackageFacts,
        calling_package: Option<&str>,
    ) -> Result<(), CallbackFailure>;
    /// Calls PackageManagerInternal's public PMS stopped-state operation. The caller alone
    /// owns ContentProviderHelper's IllegalArgument catch; all other failures keep their owner.
    fn ensure_provider_launch_allowed(
        &self,
        provider: &ContentProviderPackageFacts,
        calling_package: Option<&str>,
    ) -> Result<(), CallbackFailure>;
    fn association_allowed(
        &self,
        calling_uid: u32,
        calling_process: Option<&ProcessSnapshot>,
        provider: &ContentProviderPackageFacts,
    ) -> Result<bool, String>;
}

/// D02's legacy runtime-permission-review state at the API-34 provider launch boundary.
pub trait ContentProviderPermissionReviewStateSource: Send + Sync + 'static {
    fn is_permissions_review_required(
        &self,
        provider_uid: u32,
        target_sdk_version: i32,
    ) -> Result<bool, String>;
}

impl<T> ContentProviderPermissionReviewStateSource for T
where
    T: BroadcastPolicyPermissionSource + ?Sized,
{
    fn is_permissions_review_required(
        &self,
        provider_uid: u32,
        target_sdk_version: i32,
    ) -> Result<bool, String> {
        BroadcastPolicyPermissionSource::is_permissions_review_required(
            self,
            provider_uid,
            target_sdk_version,
        )
    }
}

/// D04-owned permission-review Activity handoff. Implementations enqueue the Activity on AMS's
/// existing main Handler; D03 never constructs an Activity, Context, or UI substitute.
pub trait ContentProviderPermissionReviewLauncher: Send + Sync + 'static {
    fn request_review(&self, request: ContentProviderPermissionReviewRequest)
        -> Result<(), String>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentProviderPermissionReviewRequest {
    pub package_name: String,
    pub user_id: i32,
    pub calling_pid: i32,
    pub calling_uid: u32,
}

/// Singleton eligibility belongs to AMS/D04-compatible component policy, not ProviderMap.
pub trait ContentProviderSingletonSource: Send + Sync + 'static {
    fn is_singleton(&self, provider: &ContentProviderPackageFacts) -> Result<bool, String>;
    fn is_singleton_for_unlock(
        &self,
        provider: &ContentProviderPublicationInfo,
    ) -> Result<bool, CallbackFailure>;
    fn is_valid_singleton_call(&self, calling_uid: u32, provider_uid: u32) -> bool;
}

/// Process callbacks performed on the real ProcessRecord/ApplicationThread and OOM adjuster.
/// Attach and publish Binder entries invoke their synchronous callbacks on the calling Binder
/// thread; timeout and delayed-removal messages retain AMS's existing Handlers. Implementations
/// must not own or mirror a process map.
pub trait ContentProviderProcessEffects: Send + Sync + 'static {
    fn add_provider_package(&self, process: &ProcessRecordReportReference,
        package: &str, version: i64) -> Result<(), CallbackFailure>;
    fn start_process_stats_association(&self, client: &ProcessRecordReportReference,
        provider: &ProcessRecordReportReference, provider_package: &str,
        provider_class: &str, client_package: &str)
        -> Result<Option<Arc<dyn ProviderProcessStatsAssociation>>, CallbackFailure>;
    fn update_removed_provider_oom(&self, provider: Option<&ProcessRecordReportReference>)
        -> Result<(), CallbackFailure>;
    fn notify_content_provider_publish_status(&self, client: &ProcessSnapshot,
        status: ContentProviderPublishStatus) -> Result<(), CallbackFailure>;
    fn process_for_token(
        &self,
        token: &Arc<dyn ContentProviderProcessToken>,
    ) -> Result<Option<ProcessSnapshot>, String>;
    fn process_generation(
        &self,
        key: &ProcessKey,
        pid: i32,
        start_seq: u64,
    ) -> Option<ProcessSnapshot>;
    fn schedule_install_provider(
        &self,
        process: &ProcessSnapshot,
        provider: &ContentProviderPublicationInfo,
    ) -> Result<(), CallbackFailure>;
    fn schedule_install_provider_from_unlock(
        &self,
        thread: &SpIBinder,
        provider: &ContentProviderPublicationInfo,
    ) -> Result<(), EncryptionUnawareProviderCallError>;
    fn notify_unstable_provider_died(
        &self,
        client: &ProcessSnapshot,
        endpoint: Arc<dyn ContentProviderEndpoint>,
    ) -> Result<(), String>;
    fn kill_stable_provider_client(&self, client: &ProcessSnapshot, provider_component: &str)
        -> Result<(), CallbackFailure>;
    fn app_not_responding_via_provider(&self, process_root: super::process::ProcessAnrReference,
        timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>)
        -> Result<(), CallbackFailure>;
    fn provider_publish_timed_out(&self, provider_process: &ProcessSnapshot)
        -> Result<(), CallbackFailure>;
    fn connection_started(
        &self,
        client: &ProcessSnapshot,
        provider: &ProcessSnapshot,
        client_package: &str,
    );
    fn connection_stopped(&self, client: &ProcessSnapshot, provider: &ProcessSnapshot);
    fn external_connection_started(
        &self,
        owner_uid: u32,
        owner_process_name: &str,
        provider: &ProcessSnapshot,
    );
    fn external_connection_stopped(
        &self,
        owner_uid: u32,
        owner_process_name: &str,
        provider: &ProcessSnapshot,
    );
    /// The same CPR.proc captured before dropping the ProviderMap data borrow.
    /// A real OOM failure is distinct from its false/dead-provider return.
    fn update_provider_oom(&self, provider: &ProcessServiceReference,
        reason: i32) -> Result<bool, CallbackFailure>;
    /// publishContentProviders uses the already-retained original ProcessRecord and reason 7.
    fn update_published_provider_oom(&self, provider: &ProcessServiceReference)
        -> Result<(), CallbackFailure>;
    /// CPH.maybeUpdateProviderUsageStatsLocked after its live ProcessState gate.
    fn report_published_provider_usage(&self, user_id: u32, package: &str, authority: &str)
        -> Result<(), CallbackFailure>;
}

pub trait ProviderEndpointDeathRegistration: Send + 'static {}

pub trait ContentProviderEndpointDeathSource: Send + Sync + 'static {
    fn link_death(
        &self,
        endpoint: Arc<dyn ContentProviderEndpoint>,
        callback: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>,
    ) -> Result<Option<Box<dyn ProviderEndpointDeathRegistration>>, ContentError>;
}

/// One ActivityThread-owned release capability for one already-published system provider.
///
/// AMS retains this only beside the matching [`ProviderRecord`]. It takes the capability while
/// holding the ProviderMap lock, then invokes the potentially blocking implementation after that
/// lock has been released. Implementations must consume their underlying release capability even
/// when their owner-local resource release reports an error.
pub trait SystemProviderDetachReceipt: Send + 'static {
    /// The nonzero AMS publication-adapter identity for the original provider Binder.
    fn endpoint_id(&self) -> u64;

    /// Makes the exact endpoint unavailable before AMS removes or unloads its provider record.
    fn detach_before_provider_death_or_record_removal(&mut self) -> Result<(), String>;
}

/// Adapter over AOSP's existing shared `BackgroundThread` Handler. It must not create a thread.
pub trait ContentProviderRemovalScheduler: Send + Sync + 'static {
    fn schedule(&self, delay_millis: u64,
        task: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>)
        -> Result<bool, CallbackFailure>;
}

/// Generation-bound bindApplication payload. ActivityThread must consume this ordered batch and
/// return the same ProviderInfo values and generations with the original provider Binders.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentProviderBindBatch {
    pub process_generation: u64,
    pub package_generation: u64,
    pub providers: Vec<ContentProviderPublicationInfo>,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct ComponentKey {
    package: String,
    class_name: String,
    user_id: i32,
}

impl ComponentKey {
    fn from_facts(facts: &ContentProviderPackageFacts, singleton: bool) -> Self {
        Self {
            package: facts.package_name.clone(),
            class_name: facts.class_name.clone(),
            user_id: if singleton {
                USER_SYSTEM
            } else {
                facts.user_id
            },
        }
    }

    fn flattened_short(&self) -> String {
        let class = self.class_name.strip_prefix(&self.package)
            .filter(|suffix| suffix.starts_with('.')).unwrap_or(&self.class_name);
        format!("{}/{}", self.package, class)
    }

    fn flattened(&self) -> String {
        format!("{}/{}", self.package, self.class_name)
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct ProcessGeneration {
    key: ProcessKey,
    pid: i32,
    start_seq: u64,
}

impl From<&ProcessSnapshot> for ProcessGeneration {
    fn from(process: &ProcessSnapshot) -> Self {
        Self {
            key: process.key.clone(),
            pid: process.pid,
            start_seq: process.start_seq,
        }
    }
}

struct ProviderRecord {
    id: u64,
    component: ComponentKey,
    facts: ContentProviderPackageFacts,
    publication_info: Option<ContentProviderPublicationInfo>,
    singleton: bool,
    endpoint: Option<Arc<dyn ContentProviderEndpoint>>,
    endpoint_id: Option<u64>,
    endpoint_death: Option<Box<dyn ProviderEndpointDeathRegistration>>,
    system_provider_detach: Option<SystemProviderDetachBinding>,
    system_provider_detach_pending: Option<SystemProviderDetachPending>,
    host: Option<ProcessGeneration>,
    // The one ContentProviderRecord.proc field, shared with its connection readers.
    // The generation above remains only this Native transport's routing receipt.
    host_record: Arc<Mutex<Option<ProcessServiceReference>>>,
    launching: Option<ProcessGeneration>,
    launching_record: Option<ProcessServiceReference>,
    launch_generation: u64,
    publish_timeout_token: Option<ObjectToken>,
    ready_timeout_tokens: Vec<ObjectToken>,
    restart_count: u8,
    no_release_needed: bool,
    // These are ContentProviderRecord's original connections/handle members. The
    // same component allocation is retained by ProcessProviderRecord.mPubProviders;
    // it is not an OOM snapshot or a second membership table.
    oom: Arc<ProviderOomReference>,
}

pub(crate) struct ProviderOomReference {
    component: String,
    // Inward location of the actual PPR member, never an independent alive bit.
    // Reading that original slot decides whether it still owns this allocation.
    ppr_owner: Mutex<Option<super::process::ProcessServiceBinding>>,
    connections: Mutex<Vec<Arc<ProviderConnectionReference>>>,
    external_handles: Mutex<BTreeSet<(u64, u64)>>,
}

impl ProviderOomReference {
    pub(crate) fn set_ppr_owner(&self, owner: super::process::ProcessServiceBinding) {
        let previous = std::mem::replace(&mut *lock_unpoisoned(&self.ppr_owner), Some(owner));
        drop(previous);
    }
    fn has_ppr_owner(self: &Arc<Self>) -> bool {
        let owner = lock_unpoisoned(&self.ppr_owner).clone();
        owner.map_or(false, |owner| owner.owns_published_provider(self))
    }
    pub(crate) fn component(&self) -> &str { &self.component }
    pub(crate) fn connection_count(&self) -> usize {
        lock_unpoisoned(&self.connections).len()
    }
    pub(crate) fn connection_at(&self, index: usize)
        -> Result<Arc<ProviderConnectionReference>, CallbackFailure> {
        lock_unpoisoned(&self.connections).get(index).cloned().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "ContentProviderRecord connection index changed outside its AMS lock")))
    }
    fn connection_ids(&self) -> Vec<u64> {
        lock_unpoisoned(&self.connections).iter().map(|connection| connection.id).collect()
    }
    fn add_connection(&self, connection: &Arc<ProviderConnectionReference>) {
        lock_unpoisoned(&self.connections).push(Arc::clone(connection));
    }
    fn remove_connection(&self, id: u64) {
        let removed = {
            let mut connections = lock_unpoisoned(&self.connections);
            connections.iter().position(|connection| connection.id == id)
                .map(|index| connections.remove(index))
        };
        drop(removed);
    }
    pub(crate) fn has_external_process_handles(&self) -> bool {
        !lock_unpoisoned(&self.external_handles).is_empty()
    }
    fn external_handle_keys(&self) -> BTreeSet<(u64, u64)> {
        lock_unpoisoned(&self.external_handles).clone()
    }
}

/// The one ActivityThread release receipt attached to a successfully published system provider.
///
/// This is stored in the same `ProviderRecord` as its endpoint instead of an Integration-owned
/// map so ProcessRecord death, endpoint death, package replacement, and record eviction consume
/// exactly the receipt that belongs to their current generation.
struct SystemProviderDetachBinding {
    launch_generation: u64,
    endpoint_id: u64,
    host: ProcessGeneration,
    receipt: Box<dyn SystemProviderDetachReceipt>,
}

/// Immutable ProviderMap marker retained while its ActivityThread endpoint is detaching.
///
/// Keeping this beside the still-live record blocks a second removal, republish, or replacement
/// until AMS has invoked the receipt outside its lock. The marker is also the exact guard used
/// when the lock is reacquired, so an old callback cannot remove a newer generation.
#[derive(Clone, Debug, Eq, PartialEq)]
struct SystemProviderDetachPending {
    launch_generation: u64,
    endpoint_id: u64,
    host: ProcessGeneration,
}

/// A receipt removed atomically from AMS state and ready for the required lock-free callback.
struct SystemProviderDetachAction {
    provider_id: u64,
    component: String,
    launch_generation: u64,
    endpoint_id: u64,
    receipt: Box<dyn SystemProviderDetachReceipt>,
}

/// The one ProviderMap transition that may run only after a system-provider receipt is consumed.
struct SystemProviderDetachTransition {
    provider_id: u64,
    pending: SystemProviderDetachPending,
    always_remove: bool,
}

#[derive(Default)]
struct SystemProviderDetachCompletion {
    post_actions: Vec<ProviderPostAction>,
}

struct ConnectionRecord {
    id: u64,
    provider_id: u64,
    identity: Arc<ProviderConnectionReference>,
    client: ProcessGeneration,
    client_snapshot: ProcessSnapshot,
    client_package: String,
    _expected_user_id: i32,
    waiting: bool,
    dead: bool,
    association_started: bool,
    /// Exact host generation used to start ProcessStats/OOM association. This is a projection,
    /// not provider authority: ProviderMap still owns the connection and uses the snapshot only
    /// to stop the same association after host death has removed ProcessRecord.
    association_provider: Option<ProcessSnapshot>,
}

// Only the original incProviderCountLocked stack-local before initializeCount/list insertion.
enum PreparedProviderConnection {
    Existing { id: u64, identity: Arc<ProviderConnectionReference> },
    New(ConnectionRecord),
}

// Original immutable connection relationship, rooted by this same ProviderMap row.
// Escaped traversals retain it; the client's inward PPR list alone is weak.
pub(crate) struct ProviderConnectionReference {
    id: u64,
    client: ProcessServiceReference,
    provider: Arc<Mutex<Option<ProcessServiceReference>>>,
    component: String,
    provider_package: String,
    provider_class: String,
    client_package: String,
    association: Mutex<Option<Arc<dyn ProviderProcessStatsAssociation>>>,
    // ContentProviderConnection.mLock guards these original counters, including
    // after routing membership is removed while a delayed Runnable retains conn.
    counts: Mutex<ProviderConnectionCounts>,
}

#[derive(Default)]
struct ProviderConnectionCounts {
    stable: i32,
    unstable: i32,
    stable_increments: i32,
    unstable_increments: i32,
}

/// The exact ProcessStats AssociationState.SourceState captured by this original
/// connection. Its owner, target tracker and monitor remain in ProcessStatsService.
pub use super::app_profiler::ProcessStatsAssociation as ProviderProcessStatsAssociation;

impl ProviderConnectionReference {
    fn initialize_count(&self, reference: ProviderReference) {
        let mut counts = lock_unpoisoned(&self.counts);
        *counts = match reference {
            ProviderReference::Stable => ProviderConnectionCounts {
                stable: 1, stable_increments: 1, ..ProviderConnectionCounts::default() },
            ProviderReference::Unstable => ProviderConnectionCounts {
                unstable: 1, unstable_increments: 1, ..ProviderConnectionCounts::default() },
        };
    }
    fn total_ref_count(&self) -> i32 {
        let counts = lock_unpoisoned(&self.counts);
        counts.stable.wrapping_add(counts.unstable)
    }
    fn stable_count(&self) -> i32 { lock_unpoisoned(&self.counts).stable }
    fn increment_count(&self, reference: ProviderReference) -> i32 {
        let mut counts = lock_unpoisoned(&self.counts);
        match reference {
            ProviderReference::Stable => {
                counts.stable = counts.stable.wrapping_add(1);
                counts.stable_increments = counts.stable_increments.wrapping_add(1);
            }
            ProviderReference::Unstable => {
                counts.unstable = counts.unstable.wrapping_add(1);
                counts.unstable_increments = counts.unstable_increments.wrapping_add(1);
            }
        }
        counts.stable.wrapping_add(counts.unstable)
    }
    fn decrement_count(&self, stable: bool) -> i32 {
        let mut counts = lock_unpoisoned(&self.counts);
        if stable { counts.stable = counts.stable.wrapping_sub(1); }
        else { counts.unstable = counts.unstable.wrapping_sub(1); }
        counts.stable.wrapping_add(counts.unstable)
    }
    fn adjust_counts(&self, stable_delta: i32, unstable_delta: i32)
        -> Result<(), CallbackFailure> {
        let failure = |message: String| native_framework::native_throwable_sdk::illegal_state_message(
            Some(&message.to_utf16_vec()));
        let mut counts = lock_unpoisoned(&self.counts);
        if stable_delta > 0 {
            counts.stable_increments = counts.stable_increments.wrapping_add(stable_delta);
        }
        let stable = counts.stable.wrapping_add(stable_delta);
        if stable < 0 { return Err(failure(format!("stableCount < 0: {stable}"))); }
        if unstable_delta > 0 {
            counts.unstable_increments = counts.unstable_increments.wrapping_add(unstable_delta);
        }
        let unstable = counts.unstable.wrapping_add(unstable_delta);
        if unstable < 0 { return Err(failure(format!("unstableCount < 0: {unstable}"))); }
        if stable.wrapping_add(unstable) <= 0 {
            return Err(failure(format!("ref counts can't go to zero here: stable={stable} unstable={unstable}")));
        }
        counts.stable = stable;
        counts.unstable = unstable;
        Ok(())
    }
    pub(crate) fn client_for_oom(&self) -> ProcessServiceReference { self.client.clone() }
    pub(crate) fn track_proc_state(&self, proc_state: i32, sequence: i64)
        -> Result<(), CallbackFailure> {
        let association = lock_unpoisoned(&self.association).clone();
        if let Some(association) = association { association.track_proc_state(proc_state, sequence)?; }
        Ok(())
    }
    fn start_association_if_needed(&self, effects: &dyn ContentProviderProcessEffects)
        -> Result<(), CallbackFailure> {
        if lock_unpoisoned(&self.association).is_some() { return Ok(()); }
        let Some(provider) = self.server() else { return Ok(()); };
        if provider.application_uid() == self.client.application_uid()
            && provider.process_name() == self.client.process_name() { return Ok(()); }
        let association = effects.start_process_stats_association(&self.client.report_reference(),
            &provider.report_reference(), &self.provider_package, &self.provider_class, &self.client_package)?;
        let previous = std::mem::replace(&mut *lock_unpoisoned(&self.association), association);
        drop(previous);
        Ok(())
    }
    fn stop_association(&self) -> Result<(), CallbackFailure> {
        let association = lock_unpoisoned(&self.association).clone();
        if let Some(association) = association {
            association.stop()?;
            let previous = lock_unpoisoned(&self.association).take();
            drop(previous);
        }
        Ok(())
    }
    pub(crate) fn server(&self) -> Option<ProcessServiceReference> {
        lock_unpoisoned(&self.provider).clone()
    }
    pub(crate) fn diagnostic(&self) -> String {
        format!("ContentProviderConnection{{{} {}}}", self.id, self.component)
    }
}

struct ExternalHandleRecord {
    provider_id: u64,
    token_id: u64,
    token: Weak<dyn ExternalProviderToken>,
    owner: ProviderCallingIdentity,
    authority: String,
    user_id: i32,
    calling_tag: String,
    generation: u64,
    association_owner: Option<(u32, String)>,
    association_provider: Option<ProcessSnapshot>,
}

enum ProviderPostAction {
    ReleaseProviderRecord(Box<ProviderRecord>),
    ReleaseHostRecord(ProcessServiceReference),
    ClearHostRecord {
        provider_id: u64,
        field: Arc<Mutex<Option<ProcessServiceReference>>>,
        provider: Arc<ProviderOomReference>,
    },
    ReleaseConnectionReference(Arc<ProviderConnectionReference>),
    ConnectionStopped {
        client: ProcessSnapshot,
        provider: Box<ProcessSnapshot>,
        connection: Arc<ProviderConnectionReference>,
    },
    KillStableClient {
        client: ProcessSnapshot,
        component: String,
    },
    NotifyUnstableClient {
        client: ProcessSnapshot,
        endpoint: Arc<dyn ContentProviderEndpoint>,
    },
    ExternalConnectionStarted {
        owner_uid: u32,
        owner_process_name: String,
        provider: ProcessSnapshot,
    },
    ExternalConnectionStopped {
        owner_uid: u32,
        owner_process_name: String,
        provider: ProcessSnapshot,
    },
}

#[derive(Default)]
struct ProviderRemoval {
    post_actions: Vec<ProviderPostAction>,
    system_provider_detaches: Vec<SystemProviderDetachAction>,
    system_provider_detach_transitions: Vec<SystemProviderDetachTransition>,
}

struct ExternalHandleRemoval {
    post_actions: Vec<ProviderPostAction>,
}

fn run_provider_post_actions(
    inner: &ProviderInner,
    actions: Vec<ProviderPostAction>,
) -> Result<(), CallbackFailure> {
    let effects = &*inner.effects;
    for action in actions {
        match action {
            ProviderPostAction::ReleaseProviderRecord(record) => drop(record),
            ProviderPostAction::ReleaseHostRecord(record) => drop(record),
            ProviderPostAction::ClearHostRecord { provider_id, field, provider } => {
                // ProcessProviderRecord cleanup calls setProcess(null) only after
                // removeDyingProviderLocked's synchronous connection callbacks.
                let retired = lock_unpoisoned(&field).take();
                let count = provider.connection_count();
                for index in (0..count).rev() {
                    provider.connection_at(index)?.stop_association()?;
                }
                drop(retired);
                let retired = take_unrouted_provider_record_locked(
                    &mut lock_unpoisoned(&inner.state), provider_id);
                drop(retired); // final record/source release outside ProviderState
            }
            ProviderPostAction::ReleaseConnectionReference(connection) => drop(connection),
            ProviderPostAction::ConnectionStopped { client, provider, connection } => {
                effects.connection_stopped(&client, &provider);
                // PPR death, dying-provider cleanup and acquire rollback only stop
                // this association. Normal handleProviderRemoval owns its explicit
                // update_removed_provider_oom; appDied owns the later PROCESS_END pass.
                drop(connection);
            }
            ProviderPostAction::KillStableClient { client, component } => {
                effects.kill_stable_provider_client(&client, &component)?;
            }
            ProviderPostAction::NotifyUnstableClient { client, endpoint } => {
                let _ = effects.notify_unstable_provider_died(&client, endpoint);
            }
            ProviderPostAction::ExternalConnectionStarted {
                owner_uid,
                owner_process_name,
                provider,
            } => {
                effects.external_connection_started(owner_uid, &owner_process_name, &provider);
            }
            ProviderPostAction::ExternalConnectionStopped {
                owner_uid,
                owner_process_name,
                provider,
            } => {
                effects.external_connection_stopped(owner_uid, &owner_process_name, &provider);
            }
        }
    }
    Ok(())
}

/// Original ContentProviderRecord.newHolder/onProviderPublishStatusLocked projection.
pub struct ContentProviderPublishStatus {
    pub holder: Option<RemoteContentProviderAcquireResult>,
    pub authorities: Vec<String>,
    pub user_id: i32,
    pub no_release_needed: bool,
}

fn provider_publish_status_locked(state: &mut ProviderState,
    effects: &dyn ContentProviderProcessEffects, provider_id: u64,
    published: bool) -> Result<(), CallbackFailure> {
    let Some(record) = state.records.get(&provider_id) else { return Ok(()); };
    let authorities = record.facts.authorities.clone();
    let no_release_needed = record.no_release_needed;
    let endpoint = record.endpoint.clone();
    let package = record.facts.package_name.clone();
    let uid = record.facts.uid;
    let launching = record.launching.is_some();
    let connections = record.oom.connection_ids();
    for id in connections {
        let Some(connection) = state.connections.get_mut(&id) else { continue; };
        if connection.waiting {
            if !published {
                let name = authorities.join(";");
                if !launching {
                    native_framework::native_log_output::warning(
                        native_framework::native_log_output::SYSTEM, "ActivityManager",
                        &format!("Unable to launch app {package}/{uid} for provider {name}: launching app became null"));
                    use native_framework::native_event_log_client::{write_event_array, EventItem};
                    write_event_array(30036, Some(&[EventItem::Int32((uid / 100000) as i32),
                        EventItem::String(&package), EventItem::Int32(uid as i32), EventItem::String(&name)]));
                } else {
                    let message = format!("Timeout waiting for provider {package}/{uid} for provider {name} caller=ProcessRecord{{{}:{} uid={}}}",
                        connection.client_snapshot.pid, connection.client_snapshot.key.process_name,
                        connection.client_snapshot.key.uid);
                    let result = native_framework::native_log_wtf::wtf_message(
                        native_framework::native_log_wtf::SYSTEM, "ActivityManager", &message);
                    #[cfg(target_os = "android")]
                    result.map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
                    #[cfg(not(target_os = "android"))]
                    result.map_err(CallbackFailure::new)?;
                }
            }
            let reference = if connection.identity.stable_count() > 0 { ProviderReference::Stable }
                else { ProviderReference::Unstable };
            let holder = if published { endpoint.clone().map(|endpoint|
                RemoteContentProviderAcquireResult {
                    acquired: AcquiredProvider { endpoint, authorities: authorities.clone(),
                        connection: (!no_release_needed).then(|| Arc::new(ActivityManagerProviderConnection { id })
                            as Arc<dyn ContentProviderConnection>),
                        no_release_needed },
                    reference: (!no_release_needed).then_some(reference),
                    connection_generation: (!no_release_needed).then_some(id),
                }) } else { None };
            effects.notify_content_provider_publish_status(&connection.client_snapshot,
                ContentProviderPublishStatus { holder, authorities: authorities.clone(),
                    user_id: connection._expected_user_id, no_release_needed })?;
        }
        // An uncaught local failure leaves this and the remaining waiting flags untouched.
        connection.waiting = false;
    }
    Ok(())
}

fn take_system_provider_detach_locked(
    record: &mut ProviderRecord,
) -> Option<(SystemProviderDetachAction, SystemProviderDetachPending)> {
    if record.system_provider_detach_pending.is_some() {
        return None;
    }
    let binding = record.system_provider_detach.take()?;
    if binding.launch_generation != record.launch_generation
        || record.endpoint_id != Some(binding.endpoint_id)
        || record.host.as_ref() != Some(&binding.host)
    {
        log::error!(
            "system-provider detach receipt no longer matches AMS ProviderRecord id={} component={} generation={} endpoint={}",
            record.id,
            record.component.flattened(),
            binding.launch_generation,
            binding.endpoint_id,
        );
    }
    let pending = SystemProviderDetachPending {
        launch_generation: binding.launch_generation,
        endpoint_id: binding.endpoint_id,
        host: binding.host,
    };
    record.system_provider_detach_pending = Some(pending.clone());
    Some((
        SystemProviderDetachAction {
            provider_id: record.id,
            component: record.component.flattened(),
            launch_generation: pending.launch_generation,
            endpoint_id: pending.endpoint_id,
            receipt: binding.receipt,
        },
        pending,
    ))
}

fn unattached_system_provider_detach_action(
    endpoint_id: u64,
    receipt: Box<dyn SystemProviderDetachReceipt>,
) -> SystemProviderDetachAction {
    SystemProviderDetachAction {
        provider_id: 0,
        component: "unattached system provider".to_owned(),
        launch_generation: 0,
        endpoint_id,
        receipt,
    }
}

fn run_system_provider_detach_actions(
    actions: Vec<SystemProviderDetachAction>,
) -> Result<(), String> {
    let mut failures = Vec::new();
    for mut action in actions {
        let receipt_endpoint_id = action.receipt.endpoint_id();
        if receipt_endpoint_id != action.endpoint_id {
            failures.push(format!(
                "ProviderRecord id={} component={} generation={} expected endpoint={} but receipt names endpoint={}",
                action.provider_id,
                action.component,
                action.launch_generation,
                action.endpoint_id,
                receipt_endpoint_id,
            ));
        }
        if let Err(error) = action
            .receipt
            .detach_before_provider_death_or_record_removal()
        {
            failures.push(format!(
                "ProviderRecord id={} component={} generation={} endpoint={} detach failed: {error}",
                action.provider_id,
                action.component,
                action.launch_generation,
                action.endpoint_id,
            ));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; "))
    }
}

fn is_system_provider_record(record: &ProviderRecord) -> bool {
    record.facts.system_app
        && record.facts.user_id == USER_SYSTEM
        && record.facts.uid == AID_SYSTEM
        && record.facts.process_name == "system"
        && record.host.as_ref().map_or(false, |host| {
            host.pid > 0 && host.key.uid == AID_SYSTEM && host.key.process_name == "system"
        })
}

fn is_installed_system_provider_process(process: &ProcessSnapshot) -> bool {
    process.start_seq == 0
        && process.pid > 0
        && process.attached
        && process.application_thread.is_some()
        && process.key.process_name == "system"
        && process.key.uid == AID_SYSTEM
        && process.package_name == "android"
        && process.package_uid == AID_SYSTEM
        && process.user_id == USER_SYSTEM as u32
        && process.persistent
        && !process.isolated
        && !process.sdk_sandbox
}

enum SystemProviderReceiptAttachOutcome {
    Attached,
    Rejected {
        error: ContentError,
        removal: ProviderRemoval,
    },
}

// Name lookups borrow the caller's authority string. Routes change only when
// publishing or retiring a provider; keep the small index together in key order.
#[derive(Default)]
struct ProviderAuthorities(Vec<(String, i32, u64)>);

impl ProviderAuthorities {
    fn position(&self, authority: &str, user: i32) -> Result<usize, usize> {
        self.0.binary_search_by(|(name, route_user, _)| {
            (name.as_str(), *route_user).cmp(&(authority, user))
        })
    }

    fn get(&self, authority: &str, user: i32) -> Option<&u64> {
        self.position(authority, user).ok().map(|index| &self.0[index].2)
    }

    fn insert(&mut self, authority: &str, user: i32, id: u64) {
        match self.position(authority, user) {
            Ok(index) => self.0[index].2 = id,
            Err(index) => self.0.insert(index, (authority.to_owned(), user, id)),
        }
    }

    fn values(&self) -> impl Iterator<Item = &u64> {
        self.0.iter().map(|(_, _, id)| id)
    }

    fn remove_provider(&mut self, id: u64) {
        self.0.retain(|(_, _, provider)| *provider != id);
        if self.0.len() < self.0.capacity() / 4 {
            self.0.shrink_to(self.0.len() * 2);
        }
    }
}

#[derive(Default)]
struct ProviderState {
    by_authority: ProviderAuthorities,
    by_component: BTreeMap<ComponentKey, u64>,
    // Keep each large CPR uniquely owned, rather than reserving eleven inline
    // records per BTree node. Retirement moves this same Box outside the lock.
    records: BTreeMap<u64, Box<ProviderRecord>>,
    connections: BTreeMap<u64, ConnectionRecord>,
    connection_by_client_provider: BTreeMap<(ProcessGeneration, u64), u64>,
    external_handles: BTreeMap<(u64, u64), ExternalHandleRecord>,
    external_token_identity: BTreeMap<u64, Weak<dyn ExternalProviderToken>>,
    launching: BTreeSet<u64>,
    system_provider_receipt_batch_attached: bool,
}

#[derive(Clone)]
struct PublishTimeout {
    provider_id: u64,
    launch_generation: u64,
    _token: ObjectToken,
}

struct ReadyTimeout {
    provider_id: u64,
    token: ObjectToken,
}

enum ProviderTimeout {
    Publish(PublishTimeout),
    Ready(ReadyTimeout),
}

struct MainMutation(Option<Box<dyn FnOnce(&ProviderInner) + Send>>);

struct ProviderInner {
    state: Mutex<ProviderState>,
    changed: Condvar,
    processes: ProcessListAuthority,
    packages: Arc<dyn ContentProviderPackageSource>,
    permissions: Arc<ActivityManagerPermissionAuthority>,
    loaded_packages: Arc<dyn ContentProviderLoadedPackageSource>,
    access: Arc<dyn ContentProviderAccessSource>,
    permission_review_state: Arc<dyn ContentProviderPermissionReviewStateSource>,
    permission_review_launcher: Mutex<Option<Arc<dyn ContentProviderPermissionReviewLauncher>>>,
    singleton: Arc<dyn ContentProviderSingletonSource>,
    effects: Arc<dyn ContentProviderProcessEffects>,
    identity: Arc<dyn ContentProviderCallingIdentitySource>,
    endpoint_death: Arc<dyn ContentProviderEndpointDeathSource>,
    removal_scheduler: Arc<dyn ContentProviderRemovalScheduler>,
    publication_processes: ContentProviderPublicationProcessRegistry,
    timeout_handler: Mutex<Option<TypedHandler<ProviderTimeout>>>,
    mutation_handler: Mutex<Option<TypedHandler<MainMutation>>>,
    next_provider_id: AtomicU64,
    next_connection_id: AtomicU64,
    next_launch_generation: AtomicU64,
    next_external_generation: AtomicU64,
}

/// One ProcessRecord-owned publication registration. The adapter registry keeps only a weak
/// process token, so retaining this token alongside its exact registration is required for the
/// entire ProcessRecord attachment lifetime. Process death/removal drops this pair together.
struct ProcessProviderPublicationRegistration {
    _token: Arc<dyn ContentProviderProcessToken>,
    _registration: ContentProviderPublicationProcessRegistration,
}

struct PublishTimeoutDispatcher {
    inner: Weak<ProviderInner>,
}

struct MainMutationDispatcher {
    inner: Weak<ProviderInner>,
}

impl TypedEventDispatcher<ProviderTimeout> for PublishTimeoutDispatcher {
    fn dispatch(&self, timeout: ProviderTimeout) {
        if let Err(error) = self.try_dispatch(timeout) {
            std::panic::panic_any(error);
        }
    }

    fn try_dispatch(&self, timeout: ProviderTimeout) -> Result<(), CallbackFailure> {
        let Some(inner) = self.inner.upgrade() else { return Ok(()); };
        match timeout {
            ProviderTimeout::Publish(timeout) => inner.handle_publish_timeout(timeout),
            ProviderTimeout::Ready(timeout) => inner.handle_ready_timeout(timeout),
        }
    }
}

impl TypedEventDispatcher<MainMutation> for MainMutationDispatcher {
    fn dispatch(&self, mut mutation: MainMutation) {
        if let (Some(inner), Some(operation)) = (self.inner.upgrade(), mutation.0.take()) {
            operation(&inner);
        }
    }
}

impl ProviderInner {
    /// Applies lock-protected ProviderMap state only after the matching receipt was consumed.
    ///
    /// The exact pending tuple is rechecked before every transition. A stale callback therefore
    /// cannot clear, restart, or remove a record that has since advanced to another generation.
    fn complete_system_provider_detach_transitions(
        &self,
        transitions: Vec<SystemProviderDetachTransition>,
    ) -> Result<SystemProviderDetachCompletion, CallbackFailure> {
        if transitions.is_empty() {
            return Ok(SystemProviderDetachCompletion::default());
        }
        let mut state = lock_unpoisoned(&self.state);
        let mut completion = SystemProviderDetachCompletion::default();
        let mut changed = false;
        for transition in transitions {
            let pending_matches =
                state
                    .records
                    .get(&transition.provider_id)
                    .map_or(false, |record| {
                        record.system_provider_detach_pending.as_ref() == Some(&transition.pending)
                    });
            if !pending_matches {
                log::error!(
                    "system-provider detach completion ignored stale ProviderRecord id={} generation={} endpoint={}",
                    transition.provider_id,
                    transition.pending.launch_generation,
                    transition.pending.endpoint_id,
                );
                continue;
            }
            let current_generation_matches =
                state
                    .records
                    .get(&transition.provider_id)
                    .map_or(false, |record| {
                        record.launch_generation == transition.pending.launch_generation
                            && record.endpoint_id == Some(transition.pending.endpoint_id)
                            && record.host.as_ref() == Some(&transition.pending.host)
                    });
            if !current_generation_matches {
                // The receipt has already been consumed, but it names an earlier tuple. Clear
                // only its pending marker and leave the newer ProviderRecord untouched.
                state
                    .records
                    .get_mut(&transition.provider_id)
                    .expect(
                        "validated system-provider record disappeared before stale detach cleanup",
                    )
                    .system_provider_detach_pending = None;
                log::error!(
                    "system-provider detach completion refused to remove newer ProviderRecord id={} old_generation={} old_endpoint={}",
                    transition.provider_id,
                    transition.pending.launch_generation,
                    transition.pending.endpoint_id,
                );
                changed = true;
                continue;
            }
            state
                .records
                .get_mut(&transition.provider_id)
                .expect("validated system-provider record disappeared before detach completion")
                .system_provider_detach_pending = None;
            let removal = remove_dying_provider_after_detach_locked(
                self, &mut state, transition.provider_id, transition.always_remove)?;
            debug_assert!(removal.system_provider_detaches.is_empty());
            debug_assert!(removal.system_provider_detach_transitions.is_empty());
            completion.post_actions.extend(removal.post_actions);
            changed = true;
        }
        if changed {
            self.changed.notify_all();
        }
        Ok(completion)
    }

    fn notify_publish_status_locked(&self, state: &mut ProviderState,
        provider_id: u64, published: bool) -> Result<(), CallbackFailure> {
        if published {
            self.cancel_ready_timeouts_locked(state, provider_id)?;
        }
        provider_publish_status_locked(state, &*self.effects, provider_id, published)?;
        if !published {
            self.cancel_ready_timeouts_locked(state, provider_id)?;
        }
        Ok(())
    }

    fn cancel_ready_timeouts_locked(&self, state: &mut ProviderState,
        provider_id: u64) -> Result<(), CallbackFailure> {
        let tokens = state.records.get_mut(&provider_id)
            .map(|record| std::mem::take(&mut record.ready_timeout_tokens))
            .unwrap_or_default();
        let handler = lock_unpoisoned(&self.timeout_handler).clone();
        if let Some(handler) = handler {
            for token in tokens {
                handler.handler().remove_callbacks_and_messages(Some(token))
                    .map_err(handler_failure)?;
            }
        }
        Ok(())
    }

    fn handle_ready_timeout(&self, timeout: ReadyTimeout) -> Result<(), CallbackFailure> {
        let shared = self.processes.shared_state();
        let _owner = shared.lock_owner();
        let mut state = lock_unpoisoned(&self.state);
        let valid = state.records.get(&timeout.provider_id).map_or(false,
            |record| record.ready_timeout_tokens.contains(&timeout.token));
        if valid {
            // WAIT_FOR_CONTENT_PROVIDER_TIMEOUT_MSG only reports failed publication;
            // it is not the independent process publish timeout/kill operation.
            provider_publish_status_locked(&mut state, &*self.effects, timeout.provider_id, false)?;
            if let Some(record) = state.records.get_mut(&timeout.provider_id) {
                record.ready_timeout_tokens.retain(|token| *token != timeout.token);
            }
        }
        Ok(())
    }

    fn handle_publish_timeout(&self, timeout: PublishTimeout) -> Result<(), CallbackFailure> {
        let shared = self.processes.shared_state();
        let _owner = shared.lock_owner();
        let mut state = lock_unpoisoned(&self.state);
        let valid = state
            .records
            .get(&timeout.provider_id)
            .map_or(false, |record| {
                record.endpoint.is_none()
                    && record.launch_generation == timeout.launch_generation
                    && record.publish_timeout_token == Some(timeout._token)
                    && state.launching.contains(&record.id)
            });
        if !valid {
            return Ok(());
        }
        let launching = state
            .records
            .get(&timeout.provider_id)
            .and_then(|record| record.launching.clone());
        let removal = begin_dying_provider_removal_locked(self, &mut state, timeout.provider_id, true)?;
        self.changed.notify_all();
        drop(state);
        let detach_transitions = removal.system_provider_detach_transitions;
        if let Err(error) = run_system_provider_detach_actions(removal.system_provider_detaches) {
            log::error!(
                "system-provider detach after publish timeout failed for provider id={}: {error}",
                timeout.provider_id,
            );
        }
        let completion = self.complete_system_provider_detach_transitions(detach_transitions)?;
        let mut post_actions = removal.post_actions;
        post_actions.extend(completion.post_actions);
        run_provider_post_actions(self, post_actions)?;
        if let Some(launching) = launching.and_then(|launching| {
            self.effects
                .process_generation(&launching.key, launching.pid, launching.start_seq)
        }) {
            self.effects.provider_publish_timed_out(&launching)?;
        }
        Ok(())
    }
}

/// AMS's single ContentProviderHelper authority.  Its state is not a D05 cache: this is the Native
/// ProviderMap/ContentProviderRecord/Connection authority itself.
#[derive(Clone)]
pub struct ActivityManagerContentProviderAuthority {
    inner: Arc<ProviderInner>,
}

impl ActivityManagerContentProviderAuthority {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        main_handler: &Handler,
        processes: ProcessListAuthority,
        packages: Arc<dyn ContentProviderPackageSource>,
        permissions: Arc<ActivityManagerPermissionAuthority>,
        loaded_packages: Arc<dyn ContentProviderLoadedPackageSource>,
        access: Arc<dyn ContentProviderAccessSource>,
        permission_review_state: Arc<dyn ContentProviderPermissionReviewStateSource>,
        singleton: Arc<dyn ContentProviderSingletonSource>,
        effects: Arc<dyn ContentProviderProcessEffects>,
        identity: Arc<dyn ContentProviderCallingIdentitySource>,
        endpoint_death: Arc<dyn ContentProviderEndpointDeathSource>,
        removal_scheduler: Arc<dyn ContentProviderRemovalScheduler>,
    ) -> Self {
        let inner = Arc::new(ProviderInner {
            state: Mutex::new(ProviderState::default()),
            changed: Condvar::new(),
            processes,
            packages,
            permissions,
            loaded_packages,
            access,
            permission_review_state,
            permission_review_launcher: Mutex::new(None),
            singleton,
            effects,
            identity,
            endpoint_death,
            removal_scheduler,
            publication_processes: ContentProviderPublicationProcessRegistry::new(),
            timeout_handler: Mutex::new(None),
            mutation_handler: Mutex::new(None),
            next_provider_id: AtomicU64::new(1),
            next_connection_id: AtomicU64::new(1),
            next_launch_generation: AtomicU64::new(1),
            next_external_generation: AtomicU64::new(1),
        });
        *lock_unpoisoned(&inner.timeout_handler) =
            Some(main_handler.typed(Arc::new(PublishTimeoutDispatcher {
                inner: Arc::downgrade(&inner),
            })));
        *lock_unpoisoned(&inner.mutation_handler) =
            Some(main_handler.typed(Arc::new(MainMutationDispatcher {
                inner: Arc::downgrade(&inner),
            })));
        Self { inner }
    }

    /// API-34 `ContentProviderHelper.checkContentProviderAccess` for ContentService callers.
    /// Null permits registration; a returned message remains AMS-owned. This does not acquire,
    /// bind, unstop or launch the provider. All checks retain the original Binder identity.
    pub fn check_content_provider_access(
        &self,
        authority: &str,
        requested_user_id: i32,
        users: &UserControllerAuthority,
        caller: &ProviderCallingIdentity,
    ) -> Result<Option<String>, CallbackFailure> {
        let unavailable = |message: String| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, message));
        let incoming_error = |error| match error {
            ActivityManagerIncomingUserError::Security(message) =>
                native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::SECURITY, Some(&message))),
            ActivityManagerIncomingUserError::IllegalArgument(message) =>
                native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT, Some(&message))),
            ActivityManagerIncomingUserError::Unavailable(message) => unavailable(message),
        };
        let calling_uid = i32::try_from(caller.uid)
            .map_err(|_| unavailable("ContentService caller UID exceeds Android range".to_owned()))?;
        let calling_user_id = (caller.uid / PER_USER_RANGE) as i32;
        let mut user_id = requested_user_id;

        if user_id == USER_ALL {
            if !self.inner.permissions.check_component_permission(
                Some("android.permission.INTERACT_ACROSS_USERS_FULL"),
                caller.pid, calling_uid, -1, true,
            ).map_err(unavailable)? {
                // Context.enforceCallingOrSelfPermission throws; this is not the nullable
                // permission-denial message returned by checkContentProviderPermission.
                return Err(native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                        Some(&format!("ContentProviderHelper: Neither user {} nor current process has android.permission.INTERACT_ACROSS_USERS_FULL.", caller.uid)))));
            }
            user_id = calling_user_id;
        }
        let check_user = if authority == "media" {
            let parent = users.content_provider_clone_parent(user_id).map_err(unavailable)?;
            if let Some(parent) = parent { user_id = parent; false } else { true }
        } else { true };

        let Some(provider) = self.inner.packages.resolve_provider_for_access(
            authority, user_id, calling_uid).map_err(unavailable)? else {
            return Ok(Some(format!("Failed to find provider {authority} for user {user_id}; expected to find a valid ContentProvider for this authority")));
        };
        // The original mPidsSelfLocked lookup ends before any user/permission call. It does
        // not require package android, enabled provider state, or an application launch image.
        let Some(app_name) = self.inner.processes.content_provider_process_description(caller.pid) else {
            return Ok(Some(format!("Failed to find PID {}", caller.pid)));
        };
        // Original enforceContentProviderRestrictionsForSdkSandbox follows the PID lookup,
        // before any permission/grant check. This distinct advanced caller still needs its
        // real SdkSandboxManagerLocal; ordinary applications must not hit that boundary.
        if (20_000..=29_999).contains(&(caller.uid % PER_USER_RANGE)) {
            return Err(unavailable(
                "SdkSandboxManagerLocal observer provider access is not implemented".to_owned()));
        }
        let mut checked_grants = false;
        if check_user {
            let target = users.content_provider_unsafe_convert_incoming_user(user_id);
            if target != calling_user_id {
                if self.inner.access.check_observer_authority_grant(
                    caller.uid, &provider, target, true)? {
                    return Ok(None);
                }
                checked_grants = true;
            }
            user_id = users.handle_incoming_user_for_content_provider_typed(
                caller.pid, caller.uid, user_id,
                provider.authority.as_deref().unwrap_or("null"),
            ).map_err(incoming_error)?;
            if user_id != target { checked_grants = false; }
        }

        let permission_granted = |permission: Option<&str>| {
            self.inner.permissions.check_component_permission(
                permission, caller.pid, calling_uid,
                i32::try_from(provider.uid)
                    .map_err(|_| unavailable("ContentProvider owner UID exceeds Android range".to_owned()))?,
                provider.exported,
            ).map_err(unavailable)
        };
        if permission_granted(provider.read_permission.as_deref())?
            || permission_granted(provider.write_permission.as_deref())?
        {
            return Ok(None);
        }
        for path in provider.path_permissions.iter().rev() {
            if path.read_permission.as_deref().is_some()
                && permission_granted(path.read_permission.as_deref())?
                || path.write_permission.as_deref().is_some()
                    && permission_granted(path.write_permission.as_deref())?
            {
                return Ok(None);
            }
        }

        if !checked_grants && self.inner.access.check_observer_authority_grant(
            caller.uid, &provider, user_id, check_user)? {
            return Ok(None);
        }
        let suffix = if !provider.exported {
            format!(" that is not exported from UID {}", provider.uid)
        } else if provider.read_permission.as_deref() == Some("android.permission.MANAGE_DOCUMENTS") {
            " requires that you obtain access using ACTION_OPEN_DOCUMENT or related APIs".to_owned()
        } else {
            format!(" requires {} or {}", provider.read_permission.as_deref().unwrap_or("null"),
                provider.write_permission.as_deref().unwrap_or("null"))
        };
        let message = format!("Permission Denial: opening provider {} from {} (pid={}, uid={}){}",
            provider.class_name, app_name, caller.pid, caller.uid, suffix);
        native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
            "ContentProviderHelper", &message);
        Ok(Some(message))
    }

    /// Attaches D04's real permission-review Activity launcher exactly once.
    pub fn attach_permission_review_launcher(
        &self,
        launcher: Arc<dyn ContentProviderPermissionReviewLauncher>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.permission_review_launcher);
        if slot.is_some() {
            return Err(
                "ContentProvider permission-review launcher is already attached".to_owned(),
            );
        }
        *slot = Some(launcher);
        Ok(())
    }

    /// API-34 `ProviderMap.collectPackageProvidersLocked(..., doit=false)`. The receiver holds
    /// the AMS monitor and reads this same ProviderMap on its own callback thread. A provider
    /// with no attached `proc` matches even if its process is persistent or still launching.
    /// This check does not post to AMS's main Handler or detach a provider.
    pub fn query_disabled_package_providers(
        &self,
        package_name: Option<&str>,
        filter_by_classes: Option<&BTreeSet<String>>,
        user_id: i32,
        even_persistent: bool,
    ) -> Result<bool, ContentError> {
        if user_id < USER_ALL {
            return Err(ContentError::Operation(
                "invalid ContentProvider package cleanup selection".to_owned(),
            ));
        }
        let state = lock_unpoisoned(&self.inner.state);
        let matches = |record: &ProviderRecord| {
            let same_component = package_name.map_or(true, |name| {
                record.facts.package_name == name
                    && filter_by_classes.map_or(true, |classes| {
                        classes.contains(&record.facts.class_name)
                    })
            });
            let persistent_proc = record.host.is_some()
                && record.facts.process_start.persistent;
            same_component && (even_persistent || !persistent_proc)
        };
        // ProviderMap probes mSingletonByClass before mProvidersByClassPerUser and returns at
        // the first match. Its HashMap order within either group cannot affect this pure query.
        if (user_id == USER_SYSTEM || user_id == USER_ALL)
            && state.by_component.values().filter_map(|id| state.records.get(id))
                .any(|record| record.singleton && matches(record)) {
            return Ok(true);
        }
        Ok(state.by_component.values().filter_map(|id| state.records.get(id)).any(|record| {
            !record.singleton
                && (user_id == USER_ALL || record.component.user_id == user_id)
                && matches(record)
        }))
    }

    /// API-34 `ProviderMap.collectPackageProvidersLocked` followed by
    /// `ContentProviderHelper.removeDyingProviderLocked(..., always=true)`.
    ///
    /// Package/User invoke this through AMS's existing lifecycle fan-out. Selection is performed
    /// against the canonical ProviderMap, and endpoint detach/process callbacks remain outside
    /// its lock. `do_it=false` is the AOSP query-only pass and cannot mutate provider state.
    pub fn cleanup_disabled_package_providers(
        &self,
        package_name: Option<&str>,
        filter_by_classes: Option<&BTreeSet<String>>,
        user_id: i32,
        even_persistent: bool,
        do_it: bool,
    ) -> Result<bool, ContentError> {
        if user_id < USER_ALL
            || (package_name.is_none() && (filter_by_classes.is_some() || user_id == USER_ALL))
        {
            return Err(ContentError::Operation(
                "invalid ContentProvider package cleanup selection".to_owned(),
            ));
        }
        let package_name = package_name.map(str::to_owned);
        let filter_by_classes = filter_by_classes.cloned();
        let shared = self.inner.processes.shared_state();
        let _owner = shared.lock_owner();
        let (found, removal) = (|| {
            let inner = &self.inner;
            let mut state = lock_unpoisoned(&inner.state);
            let selected: Vec<u64> = state
                .by_component
                .values()
                .filter_map(|id| state.records.get(id))
                .filter(|record| {
                    let same_user = user_id == USER_ALL
                        || record.component.user_id == user_id
                        || (record.singleton && user_id == USER_SYSTEM);
                    let same_component = package_name.as_ref().map_or(true, |package_name| {
                        record.facts.package_name == package_name.as_str()
                            && filter_by_classes
                                .as_ref()
                                .map_or(true, |classes| classes.contains(&record.facts.class_name))
                    });
                    let hosted_persistent = (record.host.is_some() || record.launching.is_some())
                        && record.facts.process_start.persistent;
                    same_user && same_component && (even_persistent || !hosted_persistent)
                })
                .map(|record| record.id)
                .collect();
            if selected.is_empty() || !do_it {
                return Ok((!selected.is_empty(), ProviderRemoval::default()));
            }
            let mut removal = ProviderRemoval::default();
            for provider_id in selected {
                let provider_removal =
                    begin_dying_provider_removal_locked(inner, &mut state, provider_id, true)
                        .map_err(ContentError::Original)?;
                removal.post_actions.extend(provider_removal.post_actions);
                removal
                    .system_provider_detaches
                    .extend(provider_removal.system_provider_detaches);
                removal
                    .system_provider_detach_transitions
                    .extend(provider_removal.system_provider_detach_transitions);
            }
            inner.changed.notify_all();
            Ok::<_, ContentError>((true, removal))
        })()?;
        if !do_it || !found {
            return Ok(found);
        }
        if let Err(error) = run_system_provider_detach_actions(removal.system_provider_detaches) {
            log::error!("system-provider detach during package/user cleanup failed: {error}");
        }
        let completion = self.complete_system_provider_detach_transitions(
            removal.system_provider_detach_transitions,
        ).map_err(ContentError::Original)?;
        let mut post_actions = removal.post_actions;
        post_actions.extend(completion.post_actions);
        self.run_post_actions(post_actions).map_err(ContentError::Original)?;
        Ok(true)
    }

    fn mutate_on_main<R: Send + 'static>(
        &self,
        operation: impl FnOnce(&ProviderInner) -> R + Send + 'static,
    ) -> Result<R, ContentError> {
        let handlers = lock_unpoisoned(&self.inner.mutation_handler);
        let handler = handlers.as_ref().ok_or_else(|| {
            ContentError::Operation("AMS main mutation Handler is unavailable".to_owned())
        })?;
        if handler.handler().is_current_thread() {
            drop(handlers);
            return Ok(operation(&self.inner));
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        handler
            .send(
                MainMutation(Some(Box::new(move |inner| {
                    let _ = sender.send(operation(inner));
                }))),
                MessageOptions::default(),
            )
            .map_err(|error| {
                ContentError::Operation(format!("AMS main Handler rejected mutation: {error}"))
            })?;
        drop(handlers);
        receiver.recv().map_err(|_| {
            ContentError::Operation("AMS main Handler dropped provider mutation".to_owned())
        })
    }

    fn caller(
        &self,
        calling_package: &str,
    ) -> Result<(ProviderCallingIdentity, ProcessSnapshot), ContentError> {
        let caller = self
            .inner
            .identity
            .calling_identity()
            .map_err(ContentError::PermissionDenied)?;
        self.inner
            .access
            .reject_isolated(caller.uid)
            .map_err(ContentError::PermissionDenied)?;
        if !self
            .inner
            .access
            .verify_calling_package(caller.uid, calling_package)
            .map_err(ContentError::PermissionDenied)?
        {
            return Err(security_failure(format!(
                "package {calling_package:?} does not belong to UID {}",
                caller.uid
            )));
        }
        let process = self
            .inner
            .processes
            .snapshot_for_pid(caller.pid)
            .filter(|process| process.key.uid == caller.uid && process.attached)
            .ok_or_else(|| {
                ContentError::PermissionDenied(format!(
                    "no live ProcessRecord for pid={} uid={}",
                    caller.pid, caller.uid
                ))
            })?;
        Ok((caller, process))
    }

    fn live_caller_generation(
        &self,
        caller: &ProviderCallingIdentity,
    ) -> Result<ProcessGeneration, ContentError> {
        self.inner
            .processes
            .snapshot_for_pid(caller.pid)
            .filter(|process| {
                process.key.uid == caller.uid && process.attached && !process.isolated
            })
            .map(|process| ProcessGeneration::from(&process))
            .ok_or_else(|| {
                ContentError::PermissionDenied(
                    "caller has no eligible live ProcessRecord generation".to_owned(),
                )
            })
    }

    fn any_path_permission_granted(
        &self,
        caller: &ProviderCallingIdentity,
        facts: &ContentProviderPackageFacts,
    ) -> Result<bool, ContentError> {
        for permission in &facts.path_permissions {
            let read = match permission.read_permission.as_deref() {
                Some(permission) => self
                    .inner
                    .access
                    .check_component_permission(
                        Some(permission),
                        caller.pid,
                        caller.uid,
                        facts.uid,
                        facts.exported,
                    )
                    .map_err(ContentError::PermissionDenied)?,
                None => false,
            };
            let write = match permission.write_permission.as_deref() {
                Some(permission) => self
                    .inner
                    .access
                    .check_component_permission(
                        Some(permission),
                        caller.pid,
                        caller.uid,
                        facts.uid,
                        facts.exported,
                    )
                    .map_err(ContentError::PermissionDenied)?,
                None => false,
            };
            if read || write {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Returns true when API-34 suppresses this cold acquisition for permission review.
    ///
    /// Original by-class CPR.proc versus the already retained dyingProc decides firstClass.
    /// ProviderMap field borrows end before the D04 call; no by-name reroute changes that input.
    fn gate_permission_review_for_launch(
        &self,
        caller: &ProviderCallingIdentity,
        calling_process: Option<&ProcessServiceReference>,
        facts: &ContentProviderPackageFacts,
        singleton: bool,
        resolved_user: i32,
        dying_process: Option<&ProcessServiceReference>,
    ) -> Result<bool, ContentError> {
        let lookup_user = if singleton {
            USER_SYSTEM
        } else {
            resolved_user
        };
        let first_class = {
            let state = lock_unpoisoned(&self.inner.state);
            let component = ComponentKey::from_facts(facts, singleton);
            state.by_component.get(&component).and_then(|id| state.records.get(id))
                .map_or(true, |record| dying_process.map_or(false, |dying|
                    lock_unpoisoned(&record.host_record).as_ref()
                        .map_or(false, |process| process.same_record(dying))))
        };
        if !first_class
            || !self
                .inner
                .permission_review_state
                .is_permissions_review_required(facts.uid, facts.process_start.target_sdk_version)
                .map_err(ContentError::Operation)?
        {
            return Ok(false);
        }
        if calling_process.map_or(false, |process| {
            process.oom_state().set_sched_group == SCHED_GROUP_BACKGROUND
        }) {
            return Ok(true);
        }
        let launcher = lock_unpoisoned(&self.inner.permission_review_launcher)
            .clone()
            .ok_or_else(|| {
                ContentError::Operation(
                    "D04 ContentProvider permission-review launcher is not attached".to_owned(),
                )
            })?;
        let request = ContentProviderPermissionReviewRequest {
            package_name: facts.package_name.clone(),
            user_id: lookup_user,
            calling_pid: caller.pid,
            calling_uid: caller.uid,
        };
        // Original helper runs on this AMS caller. The existing launcher owns
        // its Handler.post(startActivity); no synchronous MainHandler roundtrip
        // or second ProviderMap selection belongs before that enqueue.
        launcher.request_review(request).map_err(ContentError::Operation)?;
        Ok(true)
    }

    fn resolve_and_authorize(
        &self,
        caller: &ProviderCallingIdentity,
        process: &ProcessSnapshot,
        calling_package: &str,
        authority: &str,
        requested_user: i32,
    ) -> Result<Option<(ContentProviderPackageFacts, bool, i32)>, ContentError> {
        let mut user_id = self
            .inner
            .access
            .unsafe_convert_incoming_user(requested_user)
            .map_err(ContentError::PermissionDenied)?;
        // getContentProviderImpl returns a null holder for an unresolvable or
        // invisible provider; that is not an exception from a live provider.
        let Some(mut facts) = self
            .inner
            .packages
            .resolve_provider(authority, user_id)
            .map_err(ContentError::Operation)? else { return Ok(None); };
        facts
            .validate(authority, user_id)
            .map_err(ContentError::Operation)?;
        let singleton_declared = self
            .inner
            .singleton
            .is_singleton(&facts)
            .map_err(ContentError::PermissionDenied)?;
        let singleton = singleton_declared
            && self
                .inner
                .singleton
                .is_valid_singleton_call(caller.uid, facts.uid);
        let mut grant = false;
        if singleton {
            user_id = USER_SYSTEM;
            if facts.user_id != USER_SYSTEM {
                let Some(resolved) = self
                    .inner
                    .packages
                    .resolve_provider(authority, USER_SYSTEM)
                    .map_err(ContentError::Operation)? else { return Ok(None); };
                facts = resolved;
                facts
                    .validate(authority, USER_SYSTEM)
                    .map_err(ContentError::Operation)?;
            }
        } else {
            let calling_user = i32::try_from(caller.uid / PER_USER_RANGE).unwrap_or(-1);
            if user_id != calling_user {
                grant = self
                    .inner
                    .access
                    .check_authority_grant(caller.uid, &facts, user_id, true)
                    .map_err(ContentError::PermissionDenied)?;
            }
            if !grant {
                let checked_user = self
                    .inner
                    .access
                    .handle_incoming_user(caller.pid, caller.uid, requested_user, authority)
                    .map_err(ContentError::PermissionDenied)?;
                if checked_user != user_id {
                    user_id = checked_user;
                    let Some(resolved) = self
                        .inner
                        .packages
                        .resolve_provider(authority, user_id)
                        .map_err(ContentError::Operation)? else { return Ok(None); };
                    facts = resolved;
                    facts
                        .validate(authority, user_id)
                        .map_err(ContentError::Operation)?;
                }
            }
        }
        if self
            .inner
            .packages
            .filter_app_access(&facts.package_name, caller.uid, user_id)
            .map_err(ContentError::PermissionDenied)?
        {
            return Ok(None);
        }
        if !self
            .inner
            .access
            .association_allowed(caller.uid, Some(process), &facts)
            .map_err(ContentError::PermissionDenied)?
        {
            return Err(security_failure(format!(
                "package association is not allowed for calling package {calling_package}"
            )));
        }
        if self
            .inner
            .access
            .is_instant_app(caller.uid)
            .map_err(ContentError::PermissionDenied)?
            && !facts.visible_to_instant_apps
            && facts.uid != caller.uid
        {
            return Ok(None);
        }
        // Direct-boot matching belongs to PMS's ProviderInfo query. Its UMS state read must
        // not be repeated here against UserController's separately committed started-users.
        let read = self
            .inner
            .access
            .check_component_permission(
                facts.read_permission.as_deref(),
                caller.pid,
                caller.uid,
                facts.uid,
                facts.exported,
            )
            .map_err(ContentError::PermissionDenied)?;
        let write = self
            .inner
            .access
            .check_component_permission(
                facts.write_permission.as_deref(),
                caller.pid,
                caller.uid,
                facts.uid,
                facts.exported,
            )
            .map_err(ContentError::PermissionDenied)?;
        let path = self.any_path_permission_granted(caller, &facts)?;
        if !grant {
            grant = self
                .inner
                .access
                .check_authority_grant(caller.uid, &facts, user_id, !singleton)
                .map_err(ContentError::PermissionDenied)?;
        }
        if !(read || write || path || grant) {
            return Err(security_failure(format!(
                "opening provider {}/{} from package {} (pid={}, uid={}) is not permitted",
                facts.package_name, facts.class_name, calling_package, caller.pid, caller.uid
            )));
        }
        if process.sdk_sandbox
            && !self
                .inner
                .access
                .sdk_sandbox_may_access(caller.uid, &facts)
                .map_err(ContentError::PermissionDenied)?
        {
            return Err(security_failure(
                "SDK sandbox may not access this provider".to_owned(),
            ));
        }
        if !self
            .inner
            .access
            .is_user_running(user_id)
            .map_err(ContentError::Operation)?
        {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM, "ContentProviderHelper",
                &format!("Unable to launch app {}/{} for provider {authority}: user {user_id} is stopped",
                    facts.package_name, facts.uid));
            return Ok(None);
        }
        Ok(Some((facts, singleton, user_id)))
    }

    fn resolve_external_and_authorize(
        &self,
        caller: &ProviderCallingIdentity,
        authority: &str,
        requested_user: i32,
        access: ExternalProviderAccess,
    ) -> Result<(ContentProviderPackageFacts, bool, i32), ContentError> {
        if matches!(access, ExternalProviderAccess::Caller) {
            self.inner.access.enforce_external_provider_access(caller.pid, caller.uid)
                .map_err(ContentError::PermissionDenied)?;
        }
        let mut user_id = self
            .inner
            .access
            .unsafe_convert_incoming_user(requested_user)
            .map_err(ContentError::PermissionDenied)?;
        let cleared_for_mime = matches!(access, ExternalProviderAccess::MimeFilter { across_users }
            if across_users || user_id == (caller.uid / PER_USER_RANGE) as i32);
        let mut facts = self
            .inner
            .packages
            .resolve_provider(authority, user_id)
            .map_err(ContentError::Operation)?
            .ok_or_else(|| ContentError::ProviderNotFound {
                authority: authority.to_owned(),
                user_id,
            })?;
        facts
            .validate(authority, user_id)
            .map_err(ContentError::Operation)?;
        let singleton = self
            .inner
            .singleton
            .is_singleton(&facts)
            .map_err(ContentError::PermissionDenied)?
            && self
                .inner
                .singleton
                .is_valid_singleton_call(caller.uid, facts.uid);
        let mut grant = false;
        if singleton {
            user_id = USER_SYSTEM;
            if facts.user_id != USER_SYSTEM {
                facts = self
                    .inner
                    .packages
                    .resolve_provider(authority, USER_SYSTEM)
                    .map_err(ContentError::Operation)?
                    .ok_or_else(|| ContentError::ProviderNotFound {
                        authority: authority.to_owned(),
                        user_id: USER_SYSTEM,
                    })?;
                facts
                    .validate(authority, USER_SYSTEM)
                    .map_err(ContentError::Operation)?;
            }
        } else {
            let calling_user = i32::try_from(caller.uid / PER_USER_RANGE).unwrap_or(-1);
            if user_id != calling_user {
                grant = self
                    .inner
                    .access
                    .check_authority_grant(caller.uid, &facts, user_id, true)
                    .map_err(ContentError::PermissionDenied)?;
            }
            if !grant && !cleared_for_mime {
                user_id = self
                    .inner
                    .access
                    .handle_incoming_user(caller.pid, caller.uid, requested_user, authority)
                    .map_err(ContentError::PermissionDenied)?;
            }
        }
        if facts.user_id != user_id {
            facts = self
                .inner
                .packages
                .resolve_provider(authority, user_id)
                .map_err(ContentError::Operation)?
                .ok_or_else(|| ContentError::ProviderNotFound {
                    authority: authority.to_owned(),
                    user_id,
                })?;
            facts
                .validate(authority, user_id)
                .map_err(ContentError::Operation)?;
        }
        if self
            .inner
            .packages
            .filter_app_access(&facts.package_name, caller.uid, user_id)
            .map_err(ContentError::PermissionDenied)?
        {
            return Err(ContentError::ProviderNotFound {
                authority: authority.to_owned(),
                user_id,
            });
        }
        if !self
            .inner
            .access
            .association_allowed(caller.uid, None, &facts)
            .map_err(ContentError::PermissionDenied)?
        {
            return Err(ContentError::PermissionDenied(
                "external provider association is not allowed".to_owned(),
            ));
        }
        if self
            .inner
            .access
            .is_instant_app(caller.uid)
            .map_err(ContentError::PermissionDenied)?
            && !facts.visible_to_instant_apps
            && facts.uid != caller.uid
        {
            return Err(ContentError::ProviderNotFound {
                authority: authority.to_owned(),
                user_id,
            });
        }
        // Only the dedicated MIME entry may use cleared provider permissions. The
        // original caller still owns package visibility, association and the lease.
        if !cleared_for_mime {
            let read = self.inner.access.check_component_permission(
                facts.read_permission.as_deref(),
                caller.pid,
                caller.uid,
                facts.uid,
                facts.exported,
            ).map_err(ContentError::PermissionDenied)?;
            let write = self.inner.access.check_component_permission(
                facts.write_permission.as_deref(),
                caller.pid,
                caller.uid,
                facts.uid,
                facts.exported,
            ).map_err(ContentError::PermissionDenied)?;
            let path = self.any_path_permission_granted(caller, &facts)?;
            if !grant {
                grant = self.inner.access.check_authority_grant(caller.uid, &facts, user_id, !singleton)
                    .map_err(ContentError::PermissionDenied)?;
            }
            if !(read || write || path || grant) {
                return Err(ContentError::PermissionDenied(format!(
                    "opening external provider {}/{} from pid={} uid={} is not permitted",
                    facts.package_name, facts.class_name, caller.pid, caller.uid
                )));
            }
        }
        if !self
            .inner
            .access
            .sdk_sandbox_may_access(caller.uid, &facts)
            .map_err(ContentError::PermissionDenied)?
        {
            return Err(ContentError::PermissionDenied(
                "SDK sandbox may not access this provider".to_owned(),
            ));
        }
        if !self
            .inner
            .access
            .is_user_running(user_id)
            .map_err(ContentError::Operation)?
        {
            return Err(ContentError::ProviderNotFound {
                authority: authority.to_owned(),
                user_id,
            });
        }
        Ok((facts, singleton, user_id))
    }

    pub(crate) fn mime_type_filter(&self, uri: &Arc<native_framework::native_uri::Uri>,
        user_id: i32, caller: ProviderCallingIdentity, across_users: bool, get_any_type: bool)
        -> Result<Option<Vec<u16>>, ContentError> {
        let Some(authority) = uri.authority().map_err(ContentError::Original)? else { return Ok(None); };
        let authority = String::from_utf16(&authority).map_err(|error| ContentError::Operation(error.to_string()))?;
        if authority.is_empty() { return Ok(None); }
        let token: Arc<dyn ExternalProviderToken> = Arc::new(MimeProviderToken(ObjectToken::new()));
        let ready_timeout = native_framework::native_content_runtime::CONTENT_PROVIDER_READY_TIMEOUT_BASE_MILLIS
            .saturating_mul(rustutils::system_properties::read("ro.hw_timeout_multiplier")
                .ok().flatten().and_then(|value| value.parse::<u64>().ok())
                .filter(|value| *value > 0).unwrap_or(1));
        let acquired = self.acquire_external_for(&authority, user_id, "*getmimetype*", &token,
            ready_timeout, caller.clone(), ExternalProviderAccess::MimeFilter { across_users });
        let Some(acquired) = (match acquired {
            Ok(acquired) => acquired,
            Err(ContentError::ProviderNotFound { .. }) => None,
            Err(error) => return Err(error),
        }) else { return Ok(None); };
        let uri = native_framework::native_uri::sdk_reference(uri.clone());
        let result = if get_any_type {
            use native_framework::native_attribution_source_client::{from_uid, StateObject};
            let attribution = native_framework::native_content_runtime::ContentAttribution {
                calling_pid: -1, calling_uid: caller.uid, calling_package: String::new(),
                attribution_tag: None,
                attribution_source: Some(StateObject::from_wire(from_uid(caller.uid as i32, None, None))),
            };
            acquired.endpoint.get_type_utf16(&attribution, &uri)
        } else {
            acquired.endpoint.get_type_anonymous(&uri)
        };
        self.remove_external_for(&token, &authority, acquired.user_id, acquired.generation, caller)?;
        result.map_err(|error| ContentError::Original(error.original))
    }

    fn next_id(counter: &AtomicU64, kind: &str) -> Result<u64, ContentError> {
        counter
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |value| {
                value.checked_add(1).filter(|next| *next != 0)
            })
            .map_err(|_| ContentError::Operation(format!("{kind} identity exhausted")))
    }

    fn rollback_acquire(
        &self,
        connection_id: u64,
        reference: ProviderReference,
    ) -> Vec<ProviderPostAction> {
        let shared = self.inner.processes.shared_state();
        let _owner = shared.lock_owner();
        let mut state = lock_unpoisoned(&self.inner.state);
        rollback_acquire_locked(&mut state, connection_id, reference)
    }

    fn detach_failed_provider_acquire(&self, identity: &Arc<ProviderConnectionReference>,
        provider: &Arc<ProviderOomReference>, reference: ProviderReference)
        -> Result<bool, CallbackFailure> {
        if identity.total_ref_count() > 1 {
            identity.decrement_count(reference == ProviderReference::Stable);
            return Ok(false);
        }
        self.complete_delayed_removal(identity, provider,
            reference == ProviderReference::Stable, false)?;
        Ok(true)
    }

    fn run_post_actions(&self, actions: Vec<ProviderPostAction>) -> Result<(), CallbackFailure> {
        // These are the synchronous ContentProviderHelper caller's effects, not a
        // posted-and-waited MainHandler RPC. The timeout entry already runs on AMS H.
        let shared = self.inner.processes.shared_state();
        let _owner = shared.lock_owner();
        run_provider_post_actions(&self.inner, actions)
    }

    fn complete_system_provider_detach_transitions(
        &self,
        transitions: Vec<SystemProviderDetachTransition>,
    ) -> Result<SystemProviderDetachCompletion, CallbackFailure> {
        let shared = self.inner.processes.shared_state();
        let _owner = shared.lock_owner();
        self.inner.complete_system_provider_detach_transitions(transitions)
    }

    fn schedule_ready_timeout_locked(&self, state: &mut ProviderState,
        provider_id: u64, delay: u64) -> Result<(), ContentError> {
        let token = ObjectToken::new();
        state.records.get_mut(&provider_id).expect("acquired provider disappeared")
            .ready_timeout_tokens.push(token);
        let handler = lock_unpoisoned(&self.inner.timeout_handler).clone()
            .ok_or_else(|| ContentError::Operation("AMS main Handler is unavailable".to_owned()))?;
        match handler.send_delayed(ProviderTimeout::Ready(ReadyTimeout { provider_id, token }),
            delay, MessageOptions { object_token: Some(token), ..MessageOptions::default() }) {
            // The original sendMessageDelayed boolean is not checked by getContentProvider.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(ContentError::Original(handler_failure(error))),
        }
    }

    /// UserController's synchronous unlock-before-broadcast call. AMS holds mProcLock while
    /// traversing the original ProcessMap order; each running ProcessRecord retains its
    /// attach-time mUnlocked value and current pkgList insertion order.
    pub fn install_encryption_unaware_providers(
        &self,
        user_id: i32,
    ) -> Result<(), CallbackFailure> {
        self.inner.processes.for_each_encryption_unaware_provider_process(user_id, |process| {
            let thread = process.application_thread.as_ref()
                .expect("selected unlock Provider process lost its ApplicationThread");
            'packages: for package_name in &process.package_names {
                let providers = match self.inner.packages
                    .encryption_unaware_package_providers(process, package_name) {
                    Ok(Some(providers)) => providers,
                    Ok(None) | Err(EncryptionUnawareProviderCallError::Remote(_)) => continue,
                    Err(EncryptionUnawareProviderCallError::Runtime(error)) => return Err(error),
                };
                for candidate in providers {
                    let info = &candidate.publication_info;
                    // Java computes isSingleton for every ProviderInfo before the final
                    // conjunction, including rows whose process name will not match.
                    let process_match = info.process_name == process.key.process_name
                        || info.multiprocess;
                    let user_match = !self.inner.singleton.is_singleton_for_unlock(info)?
                        || process.user_id == USER_SYSTEM as u32;
                    let is_instant_app = info.instant_app;
                    let split_installed = info.split_name.as_ref().map_or(true, |split| {
                        candidate.loaded_package.split_code_paths.contains_key(split)
                    });
                    if !(process_match && user_match && (!is_instant_app || split_installed)) {
                        continue;
                    }
                    let mut installed_info = info.clone();
                    if installed_info.package_name != process.package_name {
                        installed_info.loaded_package = Some(self.inner.loaded_packages
                            .loaded_package_for_unlocked_provider(process, &candidate)?);
                    }
                    match self.inner.effects
                        .schedule_install_provider_from_unlock(thread, &installed_info) {
                        Ok(()) => (),
                        // The original try/catch encloses the entire package lambda, not one
                        // provider; skip the remaining declarations from this package.
                        Err(EncryptionUnawareProviderCallError::Remote(_)) => continue 'packages,
                        Err(EncryptionUnawareProviderCallError::Runtime(error)) => {
                            return Err(error);
                        }
                    }
                }
            }
            Ok(())
        })
    }

    pub fn providers_for_process_bind(
        &self,
        process_token: &Arc<dyn ContentProviderProcessToken>,
    ) -> Result<ContentProviderBindBatch, ContentError> {
        self.providers_for_process_bind_from_package(process_token, false)
    }

    /// Generates API-34's `installSystemProviders` ProviderInfo batch from the exact installed
    /// system ProcessRecord. This consumes Package's exact one-time batch, then shares the
    /// ordinary record path so Package currentness, pkgList and ProviderMap records retain
    /// the same owner. The system-thread install is not an application-process launch and
    /// does not create its publish watchdog. Package owns the complete ordered
    /// ProviderInfo list; AMS neither synthesizes nor applies a second filter.
    pub fn providers_for_system_process_bind(
        &self,
        process_token: &Arc<dyn ContentProviderProcessToken>,
    ) -> Result<ContentProviderBindBatch, ContentError> {
        self.providers_for_process_bind_from_package(process_token, true)
    }

    fn providers_for_process_bind_from_package(
        &self,
        process_token: &Arc<dyn ContentProviderProcessToken>,
        take_system_package_batch: bool,
    ) -> Result<ContentProviderBindBatch, ContentError> {
        let process = self
            .inner
            .effects
            .process_for_token(process_token)
            .map_err(ContentError::PermissionDenied)?
            .ok_or_else(|| {
                ContentError::PermissionDenied("unknown application process token".to_owned())
            })?;
        if (!process.attached && !process.pending_finish_attach)
            || process.isolated
            || process.sdk_sandbox
        {
            return Err(ContentError::PermissionDenied(
                "bind provider process token does not match an eligible ProcessRecord generation"
                    .to_owned(),
            ));
        }
        if take_system_package_batch && !is_installed_system_provider_process(&process) {
            return Err(ContentError::PermissionDenied(
                "system-provider bind token does not name the installed system ProcessRecord"
                    .to_owned(),
            ));
        }
        let (package_generation, facts, infos) = if take_system_package_batch {
            self.inner
                .packages
                .take_system_provider_bind_batch(&process)
                .map_err(ContentError::Operation)?
        } else {
            self.inner
                .packages
                .provider_bind_batch(&process, Some(process.launch_package_generation))
                .map_err(ContentError::Operation)?
        };
        if package_generation != process.launch_package_generation {
            return Err(ContentError::PermissionDenied(
                "bind provider Package generation differs from ProcessRecord launch receipt"
                    .to_owned(),
            ));
        }
        validate_bind_batch(&process, package_generation, &facts, &infos)?;
        // Deferral applies before ProviderRecord allocation. Keep PackageManager
        // selection and the provider's authority at their existing owners.
        let system_ui_profile = system_ui_bind_profile(&process)?;
        let mut selected_facts = Vec::with_capacity(facts.len());
        let mut selected_infos = Vec::with_capacity(infos.len());
        for (fact, mut info) in facts.into_iter().zip(infos) {
            // Preserve the PMS-selected batch, as generateApplicationProvidersLocked does;
            // a later Controller state read is not the original component-matching authority.
            let singleton = self
                .inner
                .singleton
                .is_singleton(&fact)
                .map_err(ContentError::PermissionDenied)?;
            if singleton && process.user_id != USER_SYSTEM as u32 {
                continue;
            }
            if let Some(reason) = system_ui_profile.deferral_reason(&fact) {
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::SYSTEM, "ActivityManager",
                    &format!("{reason} defers provider installation: {}/{}",
                        fact.package_name, fact.class_name));
                continue;
            }
            // Only the actual admitted row obtains Storage/LoadedApk inputs. The
            // Package declaration remains unchanged; AMS retains this issued tail
            // with its launch record and compares it exactly on publication.
            if !take_system_package_batch && fact.package_name != process.package_name {
                info.loaded_package = Some(self.inner.loaded_packages
                    .loaded_package_for_bind(&process, &fact).map_err(ContentError::Operation)?);
            }
            selected_facts.push((fact, singleton, info.clone()));
            selected_infos.push(info);
        }
        let generation = ProcessGeneration::from(&process);
        let process_record = self.inner.processes.provider_record_reference(&process)
            .ok_or_else(|| ContentError::Operation(
                "generateApplicationProviders lost its selected ProcessRecord allocation".to_owned()))?;
        let authority = self.clone();
        let inner = &self.inner;
        let commit = (|| {
            let shared = inner.processes.shared_state();
            let _owner = shared.lock_owner();
            let live = inner
                .effects
                .process_generation(&generation.key, generation.pid, generation.start_seq)
                .filter(|process| process.attached || process.pending_finish_attach)
                .map(|process| ProcessGeneration::from(&process));
            if live.as_ref() != Some(&generation) {
                return Err(ContentError::PermissionDenied(
                    "bind ProcessRecord generation died before provider launch commit".to_owned(),
                ));
            }
            let mut retired_records = Vec::new();
            let mut state = lock_unpoisoned(&inner.state);
            let mut timeouts = Vec::with_capacity(selected_facts.len());
            for (fact, singleton, publication_info) in selected_facts {
                let provider_package = fact.package_name.clone();
                let provider_version = fact.process_start.long_version_code;
                let track_package = !fact.multiprocess || fact.package_name != "android";
                let id = authority.ensure_record_locked(&mut state, fact, singleton, &mut retired_records)?;
                let launch_generation =
                    Self::next_id(&inner.next_launch_generation, "provider launch")?;
                let retired_member = {
                    let record = state.records.get(&id).expect("bind provider record disappeared");
                    process_record.install_published_provider(&record.component.class_name,
                        &record.oom, process_record.resident_binding())
                };
                if let Some(retired) = retired_member {
                    if let Some(record) = retire_ppr_member_locked(&mut state, &retired) {
                        retired_records.push(ProviderPostAction::ReleaseProviderRecord(record));
                    }
                }
                let record = state.records.get_mut(&id).expect("bind provider record disappeared");
                // launchingApp is the SAME mutable app across PID publication and a cleanup
                // restart. Validate that retained object's current identity, not its old
                // transport snapshot; the inbound ApplicationThread/startSeq was checked above.
                let same_launching_record = record.launching_record.as_ref()
                    .map_or(false, |launching| launching.same_record(&process_record)
                        && launching.matches_provider_identity(&process));
                if record.system_provider_detach_pending.is_some()
                    || record.endpoint.is_some()
                    || (record.launching.is_some() && !same_launching_record)
                {
                    return Err(ContentError::PermissionDenied(
                        "bind batch would replace a live provider generation".to_owned(),
                    ));
                }
                record.launching = Some(generation.clone());
                record.launching_record = Some(process_record.clone());
                record.publication_info = Some(publication_info);
                record.launch_generation = launch_generation;
                // CPH.generateApplicationProvidersLocked does not put a system-thread
                // provider in mLaunchingProviders or schedule the attach-process timeout.
                // Its allocation-bound publication metadata above is retained, not a
                // synthetic process launch or independent watchdog.
                if !take_system_package_batch {
                    let token = ObjectToken::new();
                    record.publish_timeout_token = Some(token);
                    state.launching.insert(id);
                    timeouts.push(PublishTimeout {
                        provider_id: id,
                        launch_generation,
                        _token: token,
                    });
                }
                drop(state);
                run_provider_post_actions(inner, std::mem::take(&mut retired_records))
                    .map_err(ContentError::Original)?;
                if track_package {
                    let version = provider_version.ok_or_else(|| ContentError::Operation(
                        "Package ProviderInfo has no original longVersionCode".to_owned()))?;
                    inner.effects.add_provider_package(&process_record.report_reference(),
                        &provider_package, version).map_err(ContentError::Original)?;
                }
                inner.packages.notify_provider_package_use(&provider_package)
                    .map_err(ContentError::Operation)?;
                state = lock_unpoisoned(&inner.state);
            }
            Ok::<_, ContentError>(timeouts)
        })();
        let timeouts = commit?;
        for timeout in timeouts {
            let token = timeout._token;
            lock_unpoisoned(&self.inner.timeout_handler)
                .as_ref()
                .ok_or_else(|| {
                    ContentError::Operation("AMS main Handler is unavailable".to_owned())
                })?
                .send_delayed(
                    ProviderTimeout::Publish(timeout),
                    CONTENT_PROVIDER_PUBLISH_TIMEOUT_MILLIS,
                    MessageOptions {
                        object_token: Some(token),
                        ..MessageOptions::default()
                    },
                )
                .map_err(|error| {
                    ContentError::Operation(format!(
                        "AMS main Handler rejected provider publish timeout: {error}"
                    ))
                })?;
        }
        Ok(ContentProviderBindBatch {
            process_generation: process.start_seq,
            package_generation,
            providers: selected_infos,
        })
    }

    fn ensure_system_provider_batch_current(
        &self,
        process: &ProcessSnapshot,
        package_generation: u64,
    ) -> Result<(), ContentError> {
        if package_generation == 0
            || package_generation != process.launch_package_generation
            || !self
                .inner
                .packages
                .system_provider_batch_is_current(process, package_generation)
                .map_err(ContentError::Operation)?
        {
            return Err(ContentError::PermissionDenied(
                "system-provider Package batch is no longer current".to_owned(),
            ));
        }
        Ok(())
    }

    fn validate_system_provider_publication_infos(
        &self,
        process: &ProcessSnapshot,
        package_generation: u64,
        providers: &[ContentProviderPublicationInfo],
    ) -> Result<(), ContentError> {
        self.ensure_system_provider_batch_current(process, package_generation)?;
        let generation = ProcessGeneration::from(process);
        let state = lock_unpoisoned(&self.inner.state);
        let mut components = BTreeSet::new();
        for info in providers {
            let component = ComponentKey {
                package: info.package_name.clone(),
                class_name: info.class_name.clone(),
                user_id: info.user_id,
            };
            if !components.insert(component.clone()) {
                return Err(ContentError::PermissionDenied(
                    "system-provider publication batch repeats a component".to_owned(),
                ));
            }
            let id = state.by_component.get(&component).copied().ok_or_else(|| {
                ContentError::PermissionDenied(
                    "system-provider publication has no AMS launch record".to_owned(),
                )
            })?;
            let record = state.records.get(&id).ok_or_else(|| {
                ContentError::Operation("system-provider launch record is dangling".to_owned())
            })?;
            if record.launching.as_ref() != Some(&generation)
                || record.launch_generation == 0
                || record.system_provider_detach_pending.is_some()
                || record.facts.package_generation != package_generation
                || !provider_fact_matches_publication_info(&record.facts, info)
                || record.publication_info.as_ref() != Some(info)
            {
                return Err(ContentError::PermissionDenied(
                    "system-provider publication is late or belongs to another launch generation"
                        .to_owned(),
                ));
            }
        }
        let launch_count = state
            .records
            .values()
            .filter(|record| record.launching.as_ref() == Some(&generation))
            .count();
        if launch_count != providers.len() {
            return Err(ContentError::PermissionDenied(
                "system-provider publication batch omits an AMS launch record".to_owned(),
            ));
        }
        Ok(())
    }

    fn system_provider_live_batch_for_publish(
        &self,
        process: &ProcessSnapshot,
        providers: &[PublishedContentProvider],
    ) -> Result<Vec<(ContentProviderPackageFacts, ContentProviderPublicationInfo)>, ContentError>
    {
        let package_generation = process.launch_package_generation;
        self.ensure_system_provider_batch_current(process, package_generation)?;
        let generation = ProcessGeneration::from(process);
        let state = lock_unpoisoned(&self.inner.state);
        let mut components = BTreeSet::new();
        let mut live_batch = Vec::with_capacity(providers.len());
        for published in providers {
            let component = ComponentKey {
                package: published.spec.component_package.clone(),
                class_name: published.spec.component_class.clone(),
                user_id: published.spec.user_id,
            };
            if !components.insert(component.clone()) {
                return Err(ContentError::Operation(
                    "duplicate system-provider publication component".to_owned(),
                ));
            }
            let id = state.by_component.get(&component).copied().ok_or_else(|| {
                ContentError::PermissionDenied(
                    "system process published an undeclared provider".to_owned(),
                )
            })?;
            let record = state.records.get(&id).ok_or_else(|| {
                ContentError::Operation("system-provider launch record is dangling".to_owned())
            })?;
            let info = record.publication_info.as_ref().ok_or_else(|| {
                ContentError::PermissionDenied(
                    "system-provider launch record has no Package publication info".to_owned(),
                )
            })?;
            if record.launching.as_ref() != Some(&generation)
                || record.launch_generation == 0
                || record.system_provider_detach_pending.is_some()
                || record.facts.package_generation != package_generation
                || !provider_fact_matches_publication_info(&record.facts, info)
                || info.package_name != published.spec.component_package
                || info.class_name != published.spec.component_class
                || info.registered_authority_segments != published.spec.authorities
                || info.user_id != published.spec.user_id
                || info.process_name != published.spec.process_name
            {
                return Err(ContentError::PermissionDenied(
                    "system-provider Binder publication differs from its AMS launch record"
                        .to_owned(),
                ));
            }
            live_batch.push((record.facts.clone(), info.clone()));
        }
        let launch_count = state
            .records
            .values()
            .filter(|record| record.launching.as_ref() == Some(&generation))
            .count();
        if launch_count != providers.len() {
            return Err(ContentError::PermissionDenied(
                "system-provider Binder publication omits an AMS launch record".to_owned(),
            ));
        }
        Ok(live_batch)
    }

    /// Registers the exact attached ApplicationThread generation accepted by ProcessList. The
    /// concrete D05 guard is transferred into that ProcessRecord; a Binder facade must never keep
    /// a parallel PID/startSeq map.
    pub fn register_publication_process(
        &self,
        application_thread: &SpIBinder,
        process_token: Arc<dyn ContentProviderProcessToken>,
        process_generation: u64,
        pid: i32,
        uid: u32,
    ) -> Result<(), ContentError> {
        let process = self
            .inner
            .effects
            .process_for_token(&process_token)
            .map_err(ContentError::PermissionDenied)?
            .ok_or_else(|| {
                ContentError::PermissionDenied("unknown publication ProcessRecord token".to_owned())
            })?;
        if process.pid != pid
            || process.key.uid != uid
            || process.start_seq != process_generation
            || (!process.attached && !process.pending_finish_attach)
            || process.application_thread.as_ref() != Some(application_thread)
        {
            return Err(ContentError::PermissionDenied(
                "publication registration does not match the attached ProcessRecord generation"
                    .to_owned(),
            ));
        }
        let registration = self.inner.publication_processes.register(
            application_thread,
            Arc::clone(&process_token),
            process_generation,
            pid,
            uid,
        )?;
        self.inner
            .processes
            .install_content_provider_publication_registration(
                pid,
                uid,
                process_generation,
                application_thread,
                Box::new(ProcessProviderPublicationRegistration {
                    _token: process_token,
                    _registration: registration,
                }),
            )
            .map_err(ContentError::Operation)
    }

    /// Shared registry consumed by D05's future embedded INativeActivityManager dispatch bridge.
    /// Returning its clone shares the same registry; it does not create another authority map.
    pub fn publication_process_registry(&self) -> ContentProviderPublicationProcessRegistry {
        self.inner.publication_processes.clone()
    }

    /// Transfers ActivityThread's one-shot release receipts after its matching system-provider
    /// `publishContentProviders` transaction has succeeded.
    ///
    /// The caller must invoke this once for the complete receipt batch returned by
    /// `installSystemProviders`. If a later Integration publication/handoff failure occurs after
    /// that batch exists, it must still transfer the batch here; an `installSystemProviders`
    /// error produces no batch because ActivityThread releases its local endpoints itself. AMS
    /// accepts a receipt only when its nonzero endpoint names one live, already-published API-34
    /// system-provider record. The record's current launch generation and system ProcessRecord
    /// host are captured under the ProviderMap lock with the receipt. A malformed, duplicate,
    /// stale, or failed-handoff batch first marks any matching system records as detaching under
    /// that lock, consumes every supplied receipt outside it, and only then rechecks the exact
    /// tuple before removing the record. An older receipt therefore cannot be replayed against
    /// or delete a later record generation.
    pub fn attach_published_system_provider_detach_receipts(
        &self,
        receipts: Vec<Box<dyn SystemProviderDetachReceipt>>,
    ) -> Result<(), ContentError> {
        // Capture the scalar endpoint identities before the AMS mutation. Receipt detachment is
        // the only owner callback allowed after the lock release; the receipt object itself is
        // retained in this temporary slot if the MainHandler rejects the mutation.
        let endpoint_ids = receipts
            .iter()
            .map(|receipt| receipt.endpoint_id())
            .collect::<Vec<_>>();
        let handoff = Arc::new(Mutex::new(Some((receipts, endpoint_ids))));
        let handoff_on_main = handoff.clone();
        let outcome = self.mutate_on_main(move |inner| {
            let (receipts, endpoint_ids) = lock_unpoisoned(&handoff_on_main)
                .take()
                .expect("system-provider receipt handoff executed more than once");
            let supplied_endpoint_ids = endpoint_ids.iter().copied().collect::<BTreeSet<_>>();
            let mut state = lock_unpoisoned(&inner.state);
            let mut seen = BTreeSet::new();
            let rejection = if state.system_provider_receipt_batch_attached {
                Some("system-provider detach receipt batch was already attached".to_owned())
            } else {
                endpoint_ids.iter().find_map(|endpoint_id| {
                    if *endpoint_id == 0 {
                        return Some("system-provider detach receipt has endpoint identity zero".to_owned());
                    }
                    if !seen.insert(*endpoint_id) {
                        return Some(format!(
                            "system-provider detach receipt batch repeats endpoint identity {endpoint_id}"
                        ));
                    }
                    let matching_records = state
                        .records
                        .values()
                        .filter(|record| {
                            is_system_provider_record(record)
                                && record.endpoint_id == Some(*endpoint_id)
                        })
                        .collect::<Vec<_>>();
                    if matching_records.len() != 1 {
                        return Some(format!(
                            "system-provider receipt endpoint {endpoint_id} does not name exactly one published AMS record"
                        ));
                    }
                    let record = matching_records[0];
                    if record.launching.is_some()
                        || record.launch_generation == 0
                        || record.system_provider_detach.is_some()
                        || record.system_provider_detach_pending.is_some()
                        || record.endpoint.as_ref().map_or(true, |endpoint| !endpoint.is_alive())
                    {
                        return Some(format!(
                            "system-provider receipt endpoint {endpoint_id} is not attached to a live current AMS record"
                        ));
                    }
                    None
                })
            };
            if let Some(message) = rejection {
                // A receipt can arrive after a failed publication handoff, before AMS has stored
                // it beside the matching record. Move the first such receipt into that record
                // now, so its callback runs before the record's eventual removal. Duplicates or
                // records already detaching remain standalone actions, but still run before the
                // pending record transitions below are finalized.
                let mut unattached = Vec::new();
                let mut receipt_bound_records = BTreeSet::new();
                for (receipt, endpoint_id) in receipts.into_iter().zip(endpoint_ids) {
                    let provider_id = state.records.iter().find_map(|(provider_id, record)| {
                        (is_system_provider_record(record)
                            && record.endpoint_id == Some(endpoint_id)
                            && record.system_provider_detach.is_none()
                            && record.system_provider_detach_pending.is_none()
                            && receipt_bound_records.insert(*provider_id))
                        .then_some(*provider_id)
                    });
                    if let Some(provider_id) = provider_id {
                        let record = state
                            .records
                            .get_mut(&provider_id)
                            .expect("validated system-provider record disappeared before failed-handoff detach");
                        record.system_provider_detach = Some(SystemProviderDetachBinding {
                            launch_generation: record.launch_generation,
                            endpoint_id,
                            host: record
                                .host
                                .clone()
                                .expect("validated system-provider record lost its host"),
                            receipt,
                        });
                    } else {
                        unattached.push(unattached_system_provider_detach_action(endpoint_id, receipt));
                    }
                }
                let provider_ids = state
                    .records
                    .values()
                    .filter(|record| {
                        is_system_provider_record(record)
                            && record.endpoint_id.map_or(false, |endpoint_id| {
                                supplied_endpoint_ids.contains(&endpoint_id)
                            })
                    })
                    .map(|record| record.id)
                    .collect::<Vec<_>>();
                let mut removal = ProviderRemoval::default();
                for provider_id in provider_ids {
                    let removed = match begin_dying_provider_removal_locked(inner, &mut state, provider_id, true) {
                        Ok(removal) => removal,
                        Err(failure) => {
                            removal.system_provider_detaches.extend(unattached);
                            state.system_provider_receipt_batch_attached = true;
                            inner.changed.notify_all();
                            return SystemProviderReceiptAttachOutcome::Rejected {
                                error: ContentError::Original(failure), removal,
                            };
                        }
                    };
                    removal.post_actions.extend(removed.post_actions);
                    removal
                        .system_provider_detaches
                        .extend(removed.system_provider_detaches);
                    removal
                        .system_provider_detach_transitions
                        .extend(removed.system_provider_detach_transitions);
                }
                removal.system_provider_detaches.extend(unattached);
                // The moved receipt batch is consumed on every outcome. Do not permit a second
                // Integration attempt to attach another batch after this fail-closed handoff.
                state.system_provider_receipt_batch_attached = true;
                inner.changed.notify_all();
                return SystemProviderReceiptAttachOutcome::Rejected {
                    error: ContentError::Operation(message),
                    removal,
                };
            }

            for (receipt, endpoint_id) in receipts.into_iter().zip(endpoint_ids) {
                let provider_id = state
                    .records
                    .iter()
                    .find_map(|(provider_id, record)| {
                        (is_system_provider_record(record)
                            && record.endpoint_id == Some(endpoint_id))
                        .then_some(*provider_id)
                    })
                    .expect("validated system-provider record disappeared before receipt attach");
                let record = state
                    .records
                    .get_mut(&provider_id)
                    .expect("validated system-provider record disappeared before receipt commit");
                record.system_provider_detach = Some(SystemProviderDetachBinding {
                    launch_generation: record.launch_generation,
                    endpoint_id,
                    host: record
                        .host
                        .clone()
                        .expect("validated system-provider record lost its host"),
                    receipt,
                });
            }
            state.system_provider_receipt_batch_attached = true;
            SystemProviderReceiptAttachOutcome::Attached
        });

        match outcome {
            Ok(SystemProviderReceiptAttachOutcome::Attached) => Ok(()),
            Ok(SystemProviderReceiptAttachOutcome::Rejected { error, removal }) => {
                let detach = run_system_provider_detach_actions(removal.system_provider_detaches);
                let completion = self.complete_system_provider_detach_transitions(
                    removal.system_provider_detach_transitions,
                ).map_err(ContentError::Original)?;
                let mut post_actions = removal.post_actions;
                post_actions.extend(completion.post_actions);
                self.run_post_actions(post_actions).map_err(ContentError::Original)?;
                match detach {
                    Ok(()) => Err(error),
                    Err(detach) => Err(ContentError::Operation(format!(
                        "{error}; system-provider receipt detach also failed: {detach}"
                    ))),
                }
            }
            Err(error) => {
                let (receipts, endpoint_ids) = lock_unpoisoned(&handoff)
                    .take()
                    .unwrap_or_else(|| (Vec::new(), Vec::new()));
                let detachments = receipts
                    .into_iter()
                    .zip(endpoint_ids)
                    .map(|(receipt, endpoint_id)| {
                        unattached_system_provider_detach_action(endpoint_id, receipt)
                    })
                    .collect();
                match run_system_provider_detach_actions(detachments) {
                    Ok(()) => Err(error),
                    Err(detach) => Err(ContentError::Operation(format!(
                        "{error}; system-provider receipt detach after MainHandler failure also failed: {detach}"
                    ))),
                }
            }
        }
    }

    fn ensure_record_locked(
        &self,
        state: &mut ProviderState,
        facts: ContentProviderPackageFacts,
        singleton: bool,
        retired: &mut Vec<ProviderPostAction>,
    ) -> Result<u64, ContentError> {
        let component = ComponentKey::from_facts(&facts, singleton);
        if let Some(id) = state.by_component.get(&component).copied() {
            let record = state.records.get(&id).expect("ProviderMap class dangling");
            if record.facts.package_generation == facts.package_generation {
                return Ok(id);
            }
            if record.endpoint.is_some()
                || record.launching.is_some()
                || record.oom.connection_count() != 0
                || record.oom.has_external_process_handles()
            {
                return Err(ContentError::Operation(
                    "ProviderInfo changed while its process or clients are live".to_owned(),
                ));
            }
            if record.system_provider_detach.is_some()
                || record.system_provider_detach_pending.is_some()
            {
                return Err(ContentError::Operation(
                    "ProviderInfo replacement reached a system-provider detach boundary".to_owned(),
                ));
            }
            if !remove_provider_maps_locked(state, id, retired) {
                return Err(ContentError::Operation(
                    "ProviderInfo replacement lost its stale ProviderMap record".to_owned(),
                ));
            }
        }
        self.create_provider_record_locked(state, facts, singleton, None, true)
    }

    // Original new CPR is only a local until startProcessLocked returns. The
    // existing record storage supplies that allocation to the launch owner;
    // ProviderMap routing and client counts are published at their later point.
    fn select_provider_for_acquire_locked(&self, state: &mut ProviderState,
        facts: ContentProviderPackageFacts, singleton: bool, authority: &str,
        dying_process: Option<&ProcessServiceReference>) -> Result<(u64, bool, bool), ContentError> {
        let user = if singleton { USER_SYSTEM } else { facts.user_id };
        // Only the original by-name live-proc branch is providerRunning. After
        // failed OOM/lastRef, resume its cold branch even if a callback replaced
        // routing; a by-class CPR is not another hot acquisition.
        if dying_process.is_none() {
            if let Some(id) = state.by_authority.get(authority, user).copied() {
                let record = state.records.get(&id).expect("ProviderMap name dangling");
                if lock_unpoisoned(&record.host_record).as_ref()
                    .map_or(false, |process| !process.is_killed_for_provider()) {
                    return Ok((id, false, true));
                }
            }
        }
        let component = ComponentKey::from_facts(&facts, singleton);
        if let Some(id) = state.by_component.get(&component).copied() {
            let record = state.records.get(&id).expect("ProviderMap class dangling");
            let same_dying_process = dying_process.map_or(false, |dying|
                lock_unpoisoned(&record.host_record).as_ref()
                    .map_or(false, |process| process.same_record(dying)));
            if !same_dying_process { return Ok((id, false, false)); }
        }
        self.create_provider_record_locked(state, facts, singleton, Some(authority), false)
            .map(|id| (id, true, false))
    }

    fn publish_provider_acquire_routes(&self, provider_id: u64, first_class: bool,
        authority: &str) -> Result<(), ContentError> {
        let mut state = lock_unpoisoned(&self.inner.state);
        let record = state.records.get(&provider_id).ok_or(ContentError::ProviderDead)?;
        let component = record.component.clone();
        let user = if record.singleton { USER_SYSTEM } else { record.facts.user_id };
        if first_class { state.by_component.insert(component, provider_id); }
        state.by_authority.insert(authority, user, provider_id);
        Ok(())
    }

    fn discard_unpublished_provider_acquire(&self, provider_id: u64, first_class: bool,
        installed_app: Option<&ProcessServiceReference>) {
        if !first_class { return; }
        let removed = {
            let mut state = lock_unpoisoned(&self.inner.state);
            let routed = state.by_component.values().chain(state.by_authority.values())
                .any(|id| *id == provider_id);
            let retained = state.launching.contains(&provider_id) || state.records.get(&provider_id)
                .map_or(false, |record| record.launching.is_some() || record.endpoint.is_some()
                    || installed_app.and_then(|app| app.published_provider_for_class(&record.component.class_name))
                        .map_or(false, |provider| Arc::ptr_eq(&provider, &record.oom)));
            if routed || retained { None } else { state.records.remove(&provider_id) }
        };
        drop(removed);
    }

    fn create_provider_record_locked(&self, state: &mut ProviderState,
        facts: ContentProviderPackageFacts, singleton: bool, replacement_authority: Option<&str>,
        publish_routes: bool)
        -> Result<u64, ContentError> {
        let component = ComponentKey::from_facts(&facts, singleton);
        let id = Self::next_id(&self.inner.next_provider_id, "provider")?;
        let publication_info = facts.publication_info.clone();
        let record = ProviderRecord {
            id,
            component: component.clone(),
            no_release_needed: (facts.uid == AID_ROOT || facts.uid == AID_SYSTEM)
                && facts.package_name != "com.android.settings",
            facts,
            publication_info: Some(publication_info),
            singleton,
            endpoint: None,
            endpoint_id: None,
            endpoint_death: None,
            system_provider_detach: None,
            system_provider_detach_pending: None,
            host: None,
            host_record: Arc::new(Mutex::new(None)),
            launching: None,
            launching_record: None,
            launch_generation: 0,
            publish_timeout_token: None,
            ready_timeout_tokens: Vec::new(),
            restart_count: 0,
            oom: Arc::new(ProviderOomReference {
                component: component.flattened(), ppr_owner: Mutex::new(None),
                connections: Mutex::new(Vec::new()),
                external_handles: Mutex::new(BTreeSet::new()),
            }),
        };
        if publish_routes {
            let user = if record.singleton { USER_SYSTEM } else { record.facts.user_id };
            if replacement_authority.is_none() && record.facts.authorities.iter()
                .any(|authority| state.by_authority.get(authority, user).is_some())
            {
                return Err(ContentError::Operation(
                    "Package published duplicate provider authority".to_owned(),
                ));
            }
            state.by_component.insert(component, id);
            match replacement_authority {
                Some(authority) => state.by_authority.insert(authority, user, id),
                None => {
                    for authority in &record.facts.authorities {
                        state.by_authority.insert(authority, user, id);
                    }
                }
            }
        }
        state.records.insert(id, Box::new(record));
        Ok(id)
    }

    fn connection_locked(
        &self,
        state: &mut ProviderState,
        provider_id: u64,
        client: &ProcessSnapshot,
        calling_package: &str,
        expected_user_id: i32,
        reference: ProviderReference,
    ) -> Result<PreparedProviderConnection, ContentError> {
        let generation = ProcessGeneration::from(client);
        if let Some(id) = state
            .connection_by_client_provider
            .get(&(generation.clone(), provider_id))
            .copied()
        {
            let connection = state
                .connections
                .get_mut(&id)
                .expect("client provider connection dangling");
            increment_count(connection, reference)?;
            return Ok(PreparedProviderConnection::Existing { id,
                identity: Arc::clone(&connection.identity) });
        }
        let id = Self::next_id(&self.inner.next_connection_id, "provider connection")?;
        let client_record = self.inner.processes.provider_record_reference(client)
            .ok_or_else(|| ContentError::Operation(
                "provider connection lost its selected ProcessRecord allocation".to_owned()))?;
        let provider = state.records.get(&provider_id).expect("connection provider disappeared");
        let identity = Arc::new(ProviderConnectionReference {
            id, client: client_record, provider: Arc::clone(&provider.host_record),
            component: provider.component.flattened(),
            provider_package: provider.component.package.clone(),
            provider_class: provider.component.class_name.clone(),
            client_package: calling_package.to_owned(),
            association: Mutex::new(None),
            counts: Mutex::new(ProviderConnectionCounts::default()),
        });
        Ok(PreparedProviderConnection::New(ConnectionRecord {
                id,
                provider_id,
                identity: Arc::clone(&identity),
                client: generation,
                client_snapshot: client.clone(),
                client_package: calling_package.to_owned(),
                _expected_user_id: expected_user_id,
                waiting: false,
                dead: false,
                association_started: false,
                association_provider: None,
            }))
    }

    fn start_provider_if_needed(
        &self,
        provider_id: u64,
        facts: &ContentProviderPackageFacts,
        calling_package: Option<&str>,
    ) -> Result<bool, ContentError> {
        self.start_provider_if_needed_on_thread(provider_id, facts, calling_package, false, None)
    }

    // Death cleanup already owns AMS on the Binder caller. Reuse the same launch operation
    // without posting back to MainHandler, whose queued work can itself be waiting for AMS.
    fn start_provider_if_needed_on_thread(
        &self,
        provider_id: u64,
        facts: &ContentProviderPackageFacts,
        calling_package: Option<&str>,
        on_death_caller: bool,
        installed_ppr_root: Option<Arc<Mutex<Option<ProcessServiceReference>>>>,
    ) -> Result<bool, ContentError> {
        let hosting = HostingRecord::new(
            HostingType::ContentProvider,
            Some(format!("{}/{}", facts.package_name, facts.class_name)),
        );
        let start = facts.process_start.clone();
        let launch_facts = facts.clone();
        let calling_package = calling_package.map(str::to_owned);
        let launch = move |inner: &ProviderInner| {
            // ContentProviderHelper's launch try/finally retains the exact Binder token.
            // In particular, the report is not inside the following setter-only catch.
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            inner
                .access
                .report_provider_component_used(&launch_facts, calling_package.as_deref())
                .map_err(ContentError::Original)?;
            if let Err(failure) = inner.access
                .ensure_provider_launch_allowed(&launch_facts, calling_package.as_deref())
            {
                if !native_framework::native_throwable_sdk::has_catch_membership(
                    &failure, native_throwable_text_abi::CatchMembership::IllegalArgument)
                {
                    return Err(ContentError::Original(failure));
                }
                let suffix = native_framework::native_throwable_sdk::callback_failure_to_string(
                    &failure).map_err(ContentError::Original)?;
                let mut message = format!("Failed trying to unstop package {}: ",
                    launch_facts.package_name).to_utf16_vec();
                message.extend(suffix);
                native_framework::native_log_println::println_buffer(
                    native_framework::native_log_output::SYSTEM, 5,
                    &"ActivityManager".to_utf16_vec(), &message);
            }
            let disposition = inner
                .processes
                .request_start(start.clone(), launch_facts.package_generation, hosting)
                .map_err(|error| ContentError::Original(error.into_callback_failure()))?;
            let mut process = match disposition {
                ProcessStartDisposition::StartFailed => return Ok(None),
                ProcessStartDisposition::AlreadyRunning { pid } => {
                    inner.processes.snapshot_for_pid(pid)
                }
                ProcessStartDisposition::AlreadyPending { .. }
                | ProcessStartDisposition::Held
                | ProcessStartDisposition::Enqueued { .. } => inner.processes.snapshot(&start.key),
            }
            .ok_or_else(|| {
                ContentError::Operation("provider ProcessRecord disappeared".to_owned())
            })?;
            let process_record = inner.processes.provider_record_reference(&process)
                .ok_or_else(|| ContentError::Operation(
                    "provider launch lost its selected ProcessRecord allocation".to_owned()))?;
            let thread = process_record.application_thread_for_service();
            let warm = thread.is_some() && !process_record.is_killed_for_provider();
            process.application_thread = thread;
            // The already-running shared process also needs the selected foreign
            // LoadedApk, not just the cold bind batch. Join outside ProviderState's
            // storage loan; no foreign Application is requested by this receipt.
            let loaded_package = if warm && launch_facts.package_name != process.package_name {
                Some(inner.loaded_packages.loaded_package_for_bind(&process, &launch_facts)
                    .map_err(ContentError::Operation)?)
            } else { None };
            let (mut provider_info, provider) = {
                let state = lock_unpoisoned(&inner.state);
                let record = state.records.get(&provider_id).ok_or_else(||
                    ContentError::Operation("provider record disappeared during process start".to_owned()))?;
                if record.system_provider_detach_pending.is_some() {
                    return Err(ContentError::ProviderDead);
                }
                (record.publication_info.clone().ok_or_else(|| ContentError::Operation(
                    "provider launch record has no generation-bound ProviderInfo".to_owned()))?,
                    Arc::clone(&record.oom))
            };
            provider_info.loaded_package = loaded_package;
            if warm && process_record.published_provider_for_class(&launch_facts.class_name).is_none() {
                // Original PPR.hasProvider/installProvider precedes the oneway call.
                // A stale live-thread actor can already own this class while its
                // death is pending; do not replace that original PPR member.
                let retired = process_record.install_published_provider(
                    &launch_facts.class_name, &provider, process_record.resident_binding());
                if let Some(root) = installed_ppr_root.as_ref() {
                    *lock_unpoisoned(root) = Some(process_record.clone());
                }
                if let Some(retired) = retired {
                    let retired_record = retire_ppr_member_locked(
                        &mut lock_unpoisoned(&inner.state), &retired);
                    drop(retired_record);
                    drop(retired);
                }
                inner.effects.schedule_install_provider(&process, &provider_info)
                    .map_err(ContentError::Original)?;
            }
            let mut state = lock_unpoisoned(&inner.state);
            let record = state.records.get_mut(&provider_id).ok_or_else(||
                ContentError::Operation("provider record disappeared during process start".to_owned()))?;
            record.launching = Some(ProcessGeneration::from(&process));
            record.launching_record = Some(process_record);
            record.launch_generation = ActivityManagerContentProviderAuthority::next_id(
                &inner.next_launch_generation, "provider launch")?;
            // Original warm install has no CONTENT_PROVIDER_PUBLISH_TIMEOUT_MSG.
            // Cold attach's existing generateApplicationProviders installs that
            // message when it actually supplies providers to bindApplication.
            record.publish_timeout_token = None;
            record.publication_info = Some(provider_info);
            state.launching.insert(provider_id);
            Ok::<_, ContentError>(Some(()))
        };
        let launched = if on_death_caller {
            launch(&self.inner)?
        } else {
            self.mutate_on_main(launch)??
        };
        Ok(launched.is_some())
    }

    pub fn app_not_responding_via_provider(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
    ) -> Result<(), ContentError> {
        let caller = self
            .inner
            .identity
            .calling_identity()
            .map_err(ContentError::PermissionDenied)?;
        self.inner
            .access
            .enforce_provider_anr_access(caller.pid, caller.uid)
            .map_err(ContentError::PermissionDenied)?;
        let caller_generation = self.live_caller_generation(&caller)?;
        let state = lock_unpoisoned(&self.inner.state);
        let conn = state
            .connections
            .get(&connection.binder_identity())
            .ok_or_else(|| ContentError::Operation("unknown provider connection".to_owned()))?;
        require_connection_owner(conn, &caller_generation)?;
        let record = state
            .records
            .get(&conn.provider_id)
            .expect("connection provider dangling");
        if record.system_provider_detach_pending.is_some() {
            return Err(ContentError::ProviderDead);
        }
        let host_record = lock_unpoisoned(&record.host_record).clone().ok_or(ContentError::ProviderDead)?;
        let process_root = super::process::ProcessAnrReference::from_service(&host_record);
        drop(state);
        // Original ContentProviderHelper invokes AnrHelper on this Binder caller;
        // only AnrHelper's consumer performs the slow work. Do not synchronously
        // wait on MAIN or add the provider component to the original fixed reason.
        let timeout = native_framework::native_timeout_record::TimeoutRecord::for_content_provider(
            "ContentProvider not responding".to_owned());
        self.inner.effects.app_not_responding_via_provider(process_root, timeout)
            .map_err(ContentError::Original)
    }

    /// ProcessList lifecycle hook target. Integration invokes this while handling the exact dead
    /// ProcessRecord generation; Binder death and explicit process cleanup therefore converge.
    pub fn process_died(&self, _process: &ProcessSnapshot,
        process_record: &ProcessServiceReference, allow_restart: bool)
        -> Result<bool, CallbackFailure> {
        // ProcessProviderRecord.onCleanupApplicationRecordLocked runs on the caller under
        // AMS, not the main Looper. Release each provider data borrow before external calls.
        let shared = self.inner.processes.shared_state();
        let _owner = shared.lock_owner();
        let mut restart = false;
        let count = process_record.published_provider_count_for_oom();
        for index in (0..count).rev() {
            // Captured size, live valueAt: the same PPR allocation remains the
            // local app through the callbacks and its following setProcess(null).
            let provider = process_record.published_provider_for_oom_at(index)?;
            let id = {
                let state = lock_unpoisoned(&self.inner.state);
                state.records.values().find(|record|
                    Arc::ptr_eq(&record.oom, &provider)
                        && lock_unpoisoned(&record.host_record).as_ref()
                            .map_or(false, |host| host.same_record(process_record)))
                    .map(|record| record.id)
            };
            let Some(id) = id else { continue; };
            let always_remove = process_record.is_bad_for_provider() || !allow_restart;
            let in_launching = self.cleanup_dead_provider(id, always_remove)?;
            if !always_remove && in_launching
                && (provider.connection_count() != 0 || provider.has_external_process_handles()) {
                restart = true;
            }
        }
        let retired_members = process_record.clear_published_providers();
        let mut retired_records = Vec::new();
        {
            let mut state = lock_unpoisoned(&self.inner.state);
            for (_, provider) in &retired_members {
                if let Some(record) = retire_ppr_member_locked(&mut state, provider) {
                    retired_records.push(record);
                }
            }
        }
        drop(retired_records);
        drop(retired_members);
        // cleanupAppInLaunchingProviders runs after mPubProviders.clear(), not in
        // a combined precomputed list before the published-provider callbacks.
        let launching_restart = self.cleanup_launching_providers(process_record, false)?;
        if launching_restart {
            self.inner.processes.note_provider_cleanup_process_died(process_record)?;
            restart = true;
        }
        // PPR's actual local app exists even when it has no published/launching
        // provider. Never recover this list by searching somebody else's CPR.proc.
        let count = process_record.provider_connection_count();
        for index in (0..count).rev() {
            let connection = process_record.provider_connection_at(index)?;
            let actions = remove_connection_locked(&mut lock_unpoisoned(&self.inner.state),
                connection.id);
            run_provider_post_actions(&self.inner, actions)?;
        }
        // PPR returns the original restart decision. AMS relaunches the retained app only
        // after all component cleanup, ATMS and noteProcessDied; this is not a new acquisition.
        Ok(restart)
    }

    /// Original cleanupAppInLaunchingProvidersLocked(app, alwaysBad). The
    /// target is the retained app even after ProcessNames removal/replacement.
    pub(crate) fn cleanup_launching_providers(&self, process_record: &ProcessServiceReference,
        mut always_bad: bool) -> Result<bool, CallbackFailure> {
        let shared = self.inner.processes.shared_state();
        let _owner = shared.lock_owner();
        let launching = {
            let state = lock_unpoisoned(&self.inner.state);
            // cleanupAppInLaunchingProvidersLocked compares launchingApp with the same app,
            // including a failed start whose PID changed after its launch receipt was issued.
            state.records.values().filter(|record|
                record.launching.is_some() && record.launching_record.as_ref()
                    .map_or(false, |launching| launching.same_record(process_record)))
                .map(|record| record.id).collect::<Vec<_>>()
        };
        let mut launching_restart = false;
        for id in launching.into_iter().rev() {
            let needs_restart = {
                let mut state = lock_unpoisoned(&self.inner.state);
                let Some(record) = state.records.get_mut(&id) else { continue; };
                // The second original loop is cleanupAppInLaunchingProviders(app,
                // false), not another use of the earlier PPR allowRestart argument.
                record.restart_count += 1;
                if record.restart_count > MAX_PROVIDER_RESTARTS { always_bad = true; }
                !always_bad && !process_record.is_bad_for_provider()
                    && (record.oom.connection_count() != 0
                        || record.oom.has_external_process_handles())
            };
            if needs_restart { launching_restart = true; }
            else { self.cleanup_dead_provider(id, true)?; }
        }
        Ok(launching_restart)
    }

    /// AMS's removeMessages(CONTENT_PROVIDER_PUBLISH_TIMEOUT_MSG, sameApp), after all
    /// component cleanup/noteProcessDied and before re-adding and starting that same app.
    pub(crate) fn cancel_publish_timeouts_for_restart(&self, process: &ProcessServiceReference)
        -> Result<(), CallbackFailure> {
        let timeouts = {
            let state = lock_unpoisoned(&self.inner.state);
            state.records.values().filter(|record| record.launching_record.as_ref()
                .map_or(false, |launching| launching.same_record(process)))
                .filter_map(|record| record.publish_timeout_token.map(|token| (record.id, token)))
                .collect::<Vec<_>>()
        };
        if timeouts.is_empty() { return Ok(()); }
        let handler = lock_unpoisoned(&self.inner.timeout_handler).clone().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "AMS main Handler is unavailable while cancelling provider publish timeout")))?;
        for (id, token) in timeouts {
            handler.handler().remove_callbacks_and_messages(Some(token))
                .map_err(CallbackFailure::new)?;
            if let Some(record) = lock_unpoisoned(&self.inner.state).records.get_mut(&id) {
                if record.publish_timeout_token == Some(token) { record.publish_timeout_token = None; }
            }
        }
        Ok(())
    }

    /// One synchronous CPR cleanup completes before the caller observes its next
    /// PPR/launching-list entry. The ProviderMap borrow never spans a client call.
    fn cleanup_dead_provider(&self, id: u64, always_remove: bool)
        -> Result<bool, CallbackFailure> {
        let (in_launching, removal) = {
            let mut state = lock_unpoisoned(&self.inner.state);
            let in_launching = !always_remove && state.launching.contains(&id)
                && state.records.get(&id).map_or(false, |record|
                    record.system_provider_detach_pending.is_none()
                        && record.restart_count < MAX_PROVIDER_RESTARTS);
            let removal = begin_dying_provider_removal_locked(
                &self.inner, &mut state, id, always_remove)?;
            (in_launching, removal)
        };
        run_system_provider_detach_actions(removal.system_provider_detaches)
            .map_err(|error| CallbackFailure::new(ContentError::Operation(error)))?;
        let completion = self.inner.complete_system_provider_detach_transitions(
            removal.system_provider_detach_transitions,
        )?;
        let mut post_actions = removal.post_actions;
        post_actions.extend(completion.post_actions);
        run_provider_post_actions(&self.inner, post_actions)?;
        // Preserve the original local through reentrant callbacks; later changes
        // to mLaunchingProviders do not recompute this operation's return value.
        Ok(in_launching)
    }

    fn complete_delayed_removal(&self, identity: &Arc<ProviderConnectionReference>,
        provider: &Arc<ProviderOomReference>, stable: bool, update_oom_adj: bool)
        -> Result<(), CallbackFailure> {
        // Original handleProviderRemoval acquires the same AMS monitor before
        // touching the client's PPR list, just like its synchronous removal path.
        let shared = self.inner.processes.shared_state();
        let _owner = shared.lock_owner();
        if identity.decrement_count(stable) != 0 { return Ok(()); }
        identity.stop_association()?;
        provider.remove_connection(identity.id);
        if let Some(server) = identity.server() {
            if !process_has_provider_connection(&server)? { server.set_provider_hosting(false); }
        }
        identity.client.remove_provider_connection(identity);
        if identity.client.broadcast_set_proc_state() < super::process::PROCESS_STATE_LAST_ACTIVITY {
            if let Some(server) = identity.server() {
                server.set_last_provider_time(native_framework::native_handler_runtime::uptime_millis());
            }
        }
        // The original member removals above use the retained object even if its
        // transport row has already been retired. Only the transport bookkeeping
        // still needs an ID; it is not the source of conn or either process.
        let actions = remove_connection_locked(&mut lock_unpoisoned(&self.inner.state), identity.id);
        run_provider_post_actions(&self.inner, actions)?;
        if update_oom_adj {
            let server = identity.server();
            let report = server.as_ref().map(ProcessServiceReference::report_reference);
            self.inner.effects.update_removed_provider_oom(report.as_ref())?;
        }
        Ok(())
    }

    fn endpoint_died(&self, provider_id: u64, launch_generation: u64, endpoint_id: u64)
        -> Result<(), CallbackFailure> {
        // Binder death cleanup is synchronous on its original caller under AMS's lock.
        let shared = self.inner.processes.shared_state();
        let _owner = shared.lock_owner();
        let removal = {
                let inner = &self.inner;
                let mut state = lock_unpoisoned(&inner.state);
                let valid = state.records.get(&provider_id).map_or(false, |record| {
                    record.launch_generation == launch_generation
                        && record.endpoint_id == Some(endpoint_id)
                        && record.system_provider_detach_pending.is_none()
                });
                if !valid {
                    return Ok(());
                }
                let removal = begin_dying_provider_removal_locked(inner, &mut state, provider_id, false)?;
                inner.changed.notify_all();
                removal
            };
        if let Err(error) = run_system_provider_detach_actions(removal.system_provider_detaches) {
            log::error!(
                "system-provider detach after endpoint death provider id={} generation={} endpoint={} failed: {error}",
                provider_id,
                launch_generation,
                endpoint_id,
            );
        }
        let completion = self.complete_system_provider_detach_transitions(
            removal.system_provider_detach_transitions,
        )?;
        let mut post_actions = removal.post_actions;
        post_actions.extend(completion.post_actions);
        self.run_post_actions(post_actions)?;
        Ok(())
    }
}

#[derive(Clone)]
struct ActivityManagerProviderConnection {
    id: u64,
}

impl ContentProviderConnection for ActivityManagerProviderConnection {
    fn binder_identity(&self) -> u64 {
        self.id
    }
}

impl ActivityManagerContentProviderAuthority {
    fn connect_provider_for_acquire(&self, provider_id: u64, client: &ProcessSnapshot,
        calling_package: &str, user_id: i32, reference: ProviderReference)
        -> Result<(Option<u64>, Arc<ProviderConnectionReference>, Arc<ProviderOomReference>), ContentError> {
        let inner = &self.inner;
        let mut state = lock_unpoisoned(&inner.state);
        // incProviderCountLocked still creates the client connection for no-release
        // providers. Only the holder/reference-release projection omits that lease.
        let prepared_connection = self.connection_locked(
                &mut state,
                provider_id,
                client,
                calling_package,
                user_id,
                reference,
            )?;
        // The original stats call precedes initializeCount and both canonical
        // connection lists. Keep AMS held, but no ProviderState data borrow across it.
        drop(state);
        let (connection_id, connection_identity) = match prepared_connection {
            PreparedProviderConnection::Existing { id, identity } => (id, identity),
            PreparedProviderConnection::New(connection) => {
                connection.identity.start_association_if_needed(&*inner.effects)
                    .map_err(ContentError::Original)?;
                connection.identity.initialize_count(reference);
                let id = connection.id;
                let identity = Arc::clone(&connection.identity);
                state = lock_unpoisoned(&inner.state);
                state.connection_by_client_provider.insert(
                    (connection.client.clone(), provider_id), id);
                state.connections.insert(id, connection);
                state.records[&provider_id].oom.add_connection(&identity);
                if let Some(server) = identity.server() { server.set_provider_hosting(true); }
                identity.client.add_provider_connection(&identity);
                drop(state);
                (id, identity)
            }
        };
        state = lock_unpoisoned(&inner.state);
        let connection_id = Some(connection_id);
        if let Some(id) = connection_id {
            let waiting = state.records[&provider_id].endpoint.is_none();
            state
                .connections
                .get_mut(&id)
                .expect("connection disappeared")
                .waiting = waiting;
        }
        Ok((connection_id, connection_identity, Arc::clone(&state.records[&provider_id].oom)))
    }

}

impl ContentProviderAcquireAuthority for ActivityManagerContentProviderAuthority {
    fn acquire_provider(&self, calling_package: &str, authority: &str, user_id: i32,
        reference: ProviderReference, ready_timeout_millis: u64)
        -> Result<ContentProviderAcquireResult, ContentError> {
        self.acquire_remote_holder(calling_package, authority, user_id, reference,
            ready_timeout_millis, false)
    }
}

impl ActivityManagerContentProviderAuthority {
    fn local_holder(&self, client: &ProcessSnapshot, facts: ContentProviderPackageFacts)
        -> Result<ContentProviderAcquireResult, ContentError> {
        let cross_package = facts.package_name != client.package_name;
        let loaded_package = if cross_package {
            if !facts.loaded_package.shared_uid
                || client.isolated
                || client.sdk_sandbox
            {
                return Err(ContentError::Operation(
                    "cross-package local provider is not an ordinary shared-UID process member"
                        .to_owned(),
                ));
            }
            Some(if facts.process_name == client.key.process_name {
                self.inner.loaded_packages.loaded_package_for_bind(client, &facts)
            } else {
                self.inner.loaded_packages.loaded_package_for_process(client, &facts)
            }.map_err(ContentError::Operation)?)
        } else {
            None
        };
        let mut publication_info = facts.publication_info;
        publication_info.loaded_package = loaded_package;
        Ok(ContentProviderAcquireResult::Local(
            LocalContentProviderAcquireResult {
                process_generation: client.start_seq,
                package_generation: facts.package_generation,
                info: publication_info,
            },
        ))
    }

    fn acquire_remote_holder(
        &self,
        calling_package: &str,
        authority: &str,
        user_id: i32,
        reference: ProviderReference,
        ready_timeout_millis: u64,
        wait_in_server: bool,
    ) -> Result<ContentProviderAcquireResult, ContentError> {
        let shared = self.inner.processes.shared_state();
        let mut owner = Some(shared.lock_owner());
        if authority.is_empty() || ready_timeout_millis == 0 {
            return Err(ContentError::Operation(
                "invalid provider acquisition".to_owned(),
            ));
        }
        let (caller, client) = self.caller(calling_package)?;
        let client_record = self.inner.processes.provider_record_reference(&client)
            .ok_or_else(|| ContentError::Original(
                native_framework::native_throwable_sdk::null_pointer_failure()))?;
        let mut dying_provider: Option<(u64, ProcessServiceReference)> = None;
        'resolve_provider: loop {
        let Some((facts, singleton, resolved_user)) =
            self.resolve_and_authorize(&caller, &client, calling_package, authority, user_id)?
        else { return Ok(ContentProviderAcquireResult::NotFound); };
        let lookup_user = if singleton { USER_SYSTEM } else { resolved_user };
        if dying_provider.is_none() {
            let killed_by_am = {
                let state = lock_unpoisoned(&self.inner.state);
                state.by_authority.get(authority, lookup_user)
                    .and_then(|id| state.records.get(id)).and_then(|record| {
                        let host = lock_unpoisoned(&record.host_record).clone()?;
                        (host.is_killed_for_provider() && host.report_reference().is_killed_by_am())
                            .then(|| (record.id, Arc::clone(&record.host_record), host))
                    })
            };
            if let Some((id, proc_field, host)) = killed_by_am {
                native_framework::native_log_wtf::wtf_message(
                    native_framework::native_log_wtf::SYSTEM, "ActivityManager",
                    &format!("{} was killed by AM but isn't really dead", host.original_description()))
                    .map_err(|error| ContentError::Original(error.into_callback_failure()))?;
                dying_provider = lock_unpoisoned(&proc_field).clone().map(|host| (id, host));
            }
        }
        if self.gate_permission_review_for_launch(
            &caller, Some(&client_record), &facts, singleton, resolved_user,
            dying_provider.as_ref().map(|(_, process)| process),
        )? {
            return Ok(ContentProviderAcquireResult::NotFound);
        }
        // The SDK acquisition entry consumes local holder metadata. The existing
        // server-wait projection is explicitly a final remote-provider contract.
        if !wait_in_server
            && (facts.multiprocess || facts.process_name == client.key.process_name)
            && facts.uid == client.key.uid
        {
            return self.local_holder(&client, facts);
        }
        let facts_for_record = facts.clone();
        let authority_for_record = authority.to_owned();
        let authority_owner = self.clone();
        let commit = (|| {
            let inner = &self.inner;
            let live_facts = inner
                .packages
                .resolve_provider(&authority_for_record, lookup_user)
                .map_err(ContentError::Operation)?;
            if live_facts.as_ref() != Some(&facts_for_record) {
                return Err(ContentError::Operation(
                    "Package generation changed before provider acquire commit".to_owned(),
                ));
            }
            let mut state = lock_unpoisoned(&inner.state);
            let (provider_id, first_class, provider_running) = authority_owner.select_provider_for_acquire_locked(
                &mut state, facts_for_record, singleton, authority,
                dying_provider.as_ref().map(|(_, process)| process))?;
            if state.records[&provider_id]
                .system_provider_detach_pending
                .is_some()
            {
                return Err(ContentError::ProviderDead);
            }
            let must_start = !provider_running && !state.launching.contains(&provider_id);
            Ok::<_, ContentError>((provider_id, first_class, must_start, provider_running))
        })();
        let (provider_id, first_class, must_start, provider_running) = commit?;
        // Hot acquisition increments before OOM. Cold acquisition starts first,
        // then publishes ProviderMap routes and creates the connection.
        let mut connected = if provider_running {
            Some(self.connect_provider_for_acquire(provider_id, &client, calling_package,
                user_id, reference)?)
        } else { None };
        if must_start {
            // The original warm PPR.installProvider can precede an unchecked
            // scheduling error. Preserve that actual root when retiring a new
            // unpublished CPR; this local is not another owner/registry.
            let installed_ppr_root = Arc::new(Mutex::new(None));
            let started = self.start_provider_if_needed_on_thread(provider_id, &facts,
                Some(calling_package), true, Some(Arc::clone(&installed_ppr_root)));
            if !matches!(started, Ok(true)) {
                if matches!(started, Ok(false)) {
                    native_framework::native_log_output::warning(
                        native_framework::native_log_output::SYSTEM, "ActivityManager",
                        &format!("Unable to launch app {}/{} for provider {}: process is bad",
                            facts.package_name, facts.uid, authority));
                }
                {
                    let inner = &self.inner;
                    let mut state = lock_unpoisoned(&inner.state);
                    if state
                        .records
                        .get(&provider_id)
                        .map_or(false, |record| record.launching.is_none())
                    {
                        state.launching.remove(&provider_id);
                    }
                    inner.changed.notify_all();
                }
                let installed_app = lock_unpoisoned(&installed_ppr_root).clone();
                self.discard_unpublished_provider_acquire(provider_id, first_class, installed_app.as_ref());
                return started.map(|_| ContentProviderAcquireResult::NotFound);
            }
        }
        if !provider_running {
            self.publish_provider_acquire_routes(provider_id, first_class, authority)?;
            connected = Some(self.connect_provider_for_acquire(provider_id, &client,
                calling_package, user_id, reference)?);
        }
        let (connection_id, connection_identity, provider_oom) = connected
            .expect("selected provider acquisition has its original client connection");
        // Cold path has finished the original launch/count prefix. Hot acquisition grants
        // only after successful OOM adjustment; an Err or failed lastRef never reaches it.
        let mut implicit_access_granted = false;
        if !provider_running {
            grant_provider_implicit_access(lookup_user, caller.uid, facts.uid)
                .map_err(ContentError::Original)?;
            implicit_access_granted = true;
        }
        let deadline = Instant::now() + Duration::from_millis(ready_timeout_millis);
        let mut state = lock_unpoisoned(&self.inner.state);
        loop {
            let Some(record) = state.records.get(&provider_id) else {
                return Err(ContentError::ProviderNotReady {
                    authority: authority.to_owned(),
                    user_id,
                });
            };
            let published = record.endpoint.clone().map(|endpoint| {
                (
                    endpoint,
                    record.facts.authorities.clone(),
                    record.no_release_needed,
                    record.host.clone(),
                    Arc::clone(&record.host_record),
                    record.facts.package_name.clone(),
                    record.component.clone(),
                    record.facts.uid,
                )
            });
            if let Some((endpoint, authorities, no_release_needed, host, proc_field,
                provider_package, provider_component, provider_uid)) = published {
                let provider_process = host.as_ref().and_then(|host_generation| {
                    self.inner
                        .processes
                        .snapshot(&host_generation.key)
                        .filter(|process| ProcessGeneration::from(process) == *host_generation)
                });
                let association_client_package =
                    if let (Some(id), Some(_)) = (connection_id, provider_process.as_ref()) {
                        let association_provider = provider_process.clone();
                        drop(state);
                        (|| {
                            let inner = &self.inner;
                            if let Some(connection) =
                                lock_unpoisoned(&inner.state).connections.get_mut(&id)
                            {
                                connection.waiting = false;
                                if !connection.association_started {
                                    connection.association_started = true;
                                    connection.association_provider = association_provider;
                                    return Some(connection.client_package.clone());
                                }
                            }
                            None
                        })()
                    } else {
                        drop(state);
                        None
                    };
                if let (Some(id), None) = (connection_id, provider_process.as_ref()) {
                    let actions = self.rollback_acquire(id, reference);
                    self.run_post_actions(actions).map_err(ContentError::Original)?;
                    return Err(ContentError::ProviderDead);
                }
                if let (true, Some(_), Some(provider_process)) =
                    (provider_running, connection_id, provider_process) {
                    let client_for_effect = client.clone();
                    let oom_succeeded = {
                        let inner = &self.inner;
                        if let Some(client_package) = association_client_package {
                            inner.effects.connection_started(
                                &client_for_effect,
                                &provider_process,
                                &client_package,
                            );
                        }
                        update_provider_and_check_alive(inner, &proc_field, Some(&client_record),
                            &provider_package, authority).map_err(ContentError::Original)?
                    };
                    if !oom_succeeded {
                        native_framework::native_log_wtf::wtf_message(
                            native_framework::native_log_wtf::SYSTEM, "ActivityManager",
                            &format!("Existing provider {} is crashing; detaching {}",
                                provider_component.flattened_short(), client_record.original_description()))
                            .map_err(|error| ContentError::Original(error.into_callback_failure()))?;
                        if !self.detach_failed_provider_acquire(&connection_identity, &provider_oom, reference)
                            .map_err(ContentError::Original)? {
                            return Ok(ContentProviderAcquireResult::NotFound);
                        }
                        // Only the last reference proceeds. Re-resolve current Package facts,
                        // then create a distinct CPR if this same original dying proc still owns it.
                        dying_provider = lock_unpoisoned(&proc_field).clone()
                            .map(|host| (provider_id, host));
                        continue 'resolve_provider;
                    }
                }
                if !implicit_access_granted {
                    grant_provider_implicit_access(lookup_user, caller.uid, provider_uid)
                        .map_err(ContentError::Original)?;
                }
                return Ok(ContentProviderAcquireResult::Remote(RemoteContentProviderAcquireResult {
                    reference: (!no_release_needed).then_some(reference),
                    connection_generation: connection_id.filter(|_| !no_release_needed),
                    acquired: AcquiredProvider {
                    endpoint,
                    authorities,
                    connection: connection_id.filter(|_| !no_release_needed).map(|id| {
                        Arc::new(ActivityManagerProviderConnection { id })
                            as Arc<dyn ContentProviderConnection>
                    }),
                    no_release_needed,
                    },
                }));
            }
            if !wait_in_server {
                if record.launching.is_none() { return Ok(ContentProviderAcquireResult::NotFound); }
                let pending = PendingContentProviderAcquireResult {
                    authorities: record.facts.authorities.clone(),
                    no_release_needed: record.no_release_needed,
                    connection: connection_id.filter(|_| !record.no_release_needed).map(|id| Arc::new(ActivityManagerProviderConnection { id })
                        as Arc<dyn ContentProviderConnection>),
                    reference: (!record.no_release_needed).then_some(reference),
                    connection_generation: connection_id.filter(|_| !record.no_release_needed),
                };
                self.schedule_ready_timeout_locked(&mut state, provider_id, ready_timeout_millis)?;
                return Ok(ContentProviderAcquireResult::Pending(pending));
            }
            // Only the original caller-without-ApplicationThread path waits in AMS.
            // Do not retain the global AMS owner monitor while sleeping on the record.
            drop(owner.take());
            let now = Instant::now();
            if now >= deadline {
                if let Some(id) = connection_id {
                    drop(state);
                    let actions = self.rollback_acquire(id, reference);
                    self.run_post_actions(actions).map_err(ContentError::Original)?;
                }
                return Err(ContentError::ProviderNotReady {
                    authority: authority.to_owned(),
                    user_id,
                });
            }
            let (next, _) = self
                .inner
                .changed
                .wait_timeout(state, deadline.saturating_duration_since(now))
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            drop(next);
            owner = Some(shared.lock_owner());
            state = lock_unpoisoned(&self.inner.state);
        }
        }
    }
}

impl ContentProviderLifecycleAuthority for ActivityManagerContentProviderAuthority {
    fn acquire(&self, calling_package: &str, authority: &str, user_id: i32,
        reference: ProviderReference, ready_timeout_millis: u64)
        -> Result<Option<AcquiredProvider>, ContentError> {
        match self.acquire_remote_holder(calling_package, authority, user_id, reference,
            ready_timeout_millis, true)? {
            ContentProviderAcquireResult::NotFound => Ok(None),
            ContentProviderAcquireResult::Remote(remote) => Ok(Some(remote.acquired)),
            ContentProviderAcquireResult::Local(_) | ContentProviderAcquireResult::Pending(_) =>
                unreachable!("server-wait remote acquisition returns only a final holder"),
        }
    }

    fn adjust_refs(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
        stable_delta: i32,
        unstable_delta: i32,
    ) -> Result<bool, ContentError> {
        let caller = self
            .inner
            .identity
            .calling_identity()
            .map_err(ContentError::PermissionDenied)?;
        let caller_generation = self.live_caller_generation(&caller)?;
        let connection_id = connection.binder_identity();
        let shared = self.inner.processes.shared_state();
        let _owner = shared.lock_owner();
        (|| {
            let inner = &self.inner;
            let mut state = lock_unpoisoned(&inner.state);
            let record = state
                .connections
                .get_mut(&connection_id)
                .ok_or_else(|| ContentError::Operation("unknown provider connection".to_owned()))?;
            require_connection_owner(record, &caller_generation)?;
            record.identity.adjust_counts(stable_delta, unstable_delta)
                .map_err(ContentError::Original)?;
            Ok(!record.dead)
        })()
    }

    fn remove(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
        stable: bool,
    ) -> Result<(), ContentError> {
        let caller = self
            .inner
            .identity
            .calling_identity()
            .map_err(ContentError::PermissionDenied)?;
        let caller_generation = self.live_caller_generation(&caller)?;
        let id = connection.binder_identity();
        let shared = self.inner.processes.shared_state();
        let _owner = shared.lock_owner();
        let retained = (|| {
            let inner = &self.inner;
            let mut state = lock_unpoisoned(&inner.state);
            let record = state
                .connections
                .get_mut(&id)
                .ok_or_else(|| ContentError::Operation("unknown provider connection".to_owned()))?;
            require_connection_owner(record, &caller_generation)?;
            if record.identity.total_ref_count() > 1 {
                record.identity.decrement_count(stable);
                return Ok(None);
            }
            let identity = Arc::clone(&record.identity);
            let provider_id = record.provider_id;
            let provider = state.records.get(&provider_id)
                .ok_or_else(|| ContentError::Operation(
                    "provider connection lost its original CPR root".to_owned()))?;
            Ok(Some((identity, Arc::clone(&provider.oom))))
        })()?;
        let Some((identity, provider)) = retained else {
            return Ok(());
        };
        let authority = self.clone();
        // BackgroundThread.postDelayed's boolean is ignored by the original.
        // A queue rejection must not move this work to AMS H or synthesize a call.
        let _accepted = self.inner.removal_scheduler.schedule(
            CONTENT_PROVIDER_REMOVE_DELAY_MILLIS,
            Box::new(move || authority.complete_delayed_removal(&identity, &provider, stable, true)),
        ).map_err(ContentError::Original)?;
        Ok(())
    }

    fn unstable_provider_died(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
    ) -> Result<(), ContentError> {
        let caller = self
            .inner
            .identity
            .calling_identity()
            .map_err(ContentError::PermissionDenied)?;
        let caller_generation = self.live_caller_generation(&caller)?;
        let id = connection.binder_identity();
        let shared = self.inner.processes.shared_state();
        let _owner = shared.lock_owner();
        let removal = (|| {
            let inner = &self.inner;
            let mut state = lock_unpoisoned(&inner.state);
            let conn = state
                .connections
                .get(&id)
                .ok_or_else(|| ContentError::Operation("unknown provider connection".to_owned()))?;
            require_connection_owner(conn, &caller_generation)?;
            let provider_id = conn.provider_id;
            let endpoint_dead = state.records.get(&provider_id).map_or(true, |record| {
                record
                    .endpoint
                    .as_ref()
                    .map_or(true, |endpoint| !endpoint.is_alive())
            });
            if !endpoint_dead {
                return Err(ContentError::Operation(
                    "unstableProviderDied reported for live Binder".to_owned(),
                ));
            }
            let removal = begin_dying_provider_removal_locked(inner, &mut state, provider_id, false)
                .map_err(ContentError::Original)?;
            inner.changed.notify_all();
            Ok::<_, ContentError>(removal)
        })()?;
        if let Err(error) = run_system_provider_detach_actions(removal.system_provider_detaches) {
            log::error!("system-provider detach after unstable provider death failed: {error}");
        }
        let completion = self.complete_system_provider_detach_transitions(
            removal.system_provider_detach_transitions,
        ).map_err(ContentError::Original)?;
        let mut post_actions = removal.post_actions;
        post_actions.extend(completion.post_actions);
        self.run_post_actions(post_actions).map_err(ContentError::Original)?;
        Ok(())
    }

    fn acquire_external(
        &self,
        authority: &str,
        user_id: i32,
        calling_tag: &str,
        token: &Arc<dyn ExternalProviderToken>,
        ready_timeout_millis: u64,
    ) -> Result<Option<AcquiredExternalProvider>, ContentError> {
        let caller = self.inner.identity.calling_identity().map_err(ContentError::PermissionDenied)?;
        self.acquire_external_for(authority, user_id, calling_tag, token, ready_timeout_millis,
            caller, ExternalProviderAccess::Caller)
    }

    fn remove_external(
        &self,
        token: &Arc<dyn ExternalProviderToken>,
        authority: &str,
        user_id: i32,
        generation: u64,
    ) -> Result<bool, ContentError> {
        let caller = self.inner.identity.calling_identity().map_err(ContentError::PermissionDenied)?;
        self.inner.access.enforce_external_provider_access(caller.pid, caller.uid)
            .map_err(ContentError::PermissionDenied)?;
        self.remove_external_for(token, authority, user_id, generation, caller)
    }

    fn app_not_responding_via_provider(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
    ) -> Result<(), ContentError> {
        ActivityManagerContentProviderAuthority::app_not_responding_via_provider(self, connection)
    }
}

impl ActivityManagerContentProviderAuthority {
    #[allow(clippy::too_many_arguments)]
    fn acquire_external_for(
        &self,
        authority: &str,
        user_id: i32,
        calling_tag: &str,
        token: &Arc<dyn ExternalProviderToken>,
        ready_timeout_millis: u64,
        caller: ProviderCallingIdentity,
        access: ExternalProviderAccess,
    ) -> Result<Option<AcquiredExternalProvider>, ContentError> {
        if authority.is_empty()
            || calling_tag.as_bytes().contains(&0)
            || ready_timeout_millis == 0
            || token.binder_identity() == 0
            || !token.is_alive()
        {
            return Err(ContentError::Operation(
                "invalid external provider acquisition".to_owned(),
            ));
        }
        let (facts, singleton, resolved_user) =
            self.resolve_external_and_authorize(&caller, authority, user_id, access)?;
        let lookup_user = if singleton { USER_SYSTEM } else { resolved_user };
        let killed_by_am = {
            let state = lock_unpoisoned(&self.inner.state);
            state.by_authority.get(authority, lookup_user)
                .and_then(|id| state.records.get(id)).and_then(|record| {
                    let host = lock_unpoisoned(&record.host_record).clone()?;
                    (host.is_killed_for_provider() && host.report_reference().is_killed_by_am())
                        .then(|| (Arc::clone(&record.host_record), host))
                })
        };
        let dying_provider = if let Some((field, host)) = killed_by_am {
            native_framework::native_log_wtf::wtf_message(
                native_framework::native_log_wtf::SYSTEM, "ActivityManager",
                &format!("{} was killed by AM but isn't really dead", host.original_description()))
                .map_err(|error| ContentError::Original(error.into_callback_failure()))?;
            let proc_field = lock_unpoisoned(&field);
            proc_field.clone()
        } else { None };
        if self.gate_permission_review_for_launch(
            &caller, None, &facts, singleton, resolved_user, dying_provider.as_ref(),
        )? {
            return Ok(None);
        }
        let token_id = token.binder_identity();
        let generation = Self::next_id(
            &self.inner.next_external_generation,
            "external provider handle",
        )?;
        let authority_owner = self.clone();
        let facts_for_record = facts.clone();
        let token_for_record = Arc::clone(token);
        let owner_for_record = caller.clone();
        let requested_authority = authority.to_owned();
        let requested_tag = calling_tag.to_owned();
        let commit = self.mutate_on_main(move |inner| {
            let live_facts = inner
                .packages
                .resolve_provider(&requested_authority, lookup_user)
                .map_err(ContentError::Operation)?;
            if live_facts.as_ref() != Some(&facts_for_record) {
                return Err(ContentError::Operation(
                    "Package generation changed before external acquire commit".to_owned(),
                ));
            }
            let mut state = lock_unpoisoned(&inner.state);
            if let Some(existing) = state.external_token_identity.get(&token_id) {
                let issued = existing.upgrade().ok_or(ContentError::ProviderDead)?;
                if !same_external_token_allocation(&issued, &token_for_record) {
                    return Err(ContentError::Operation(
                        "external provider token identity was reused".to_owned(),
                    ));
                }
            }
            let (provider_id, first_class, provider_running) = authority_owner.select_provider_for_acquire_locked(
                &mut state, facts_for_record, singleton, &requested_authority, dying_provider.as_ref())?;
            if !provider_running {
                let record = state.records.get(&provider_id).expect("selected external CPR disappeared");
                let component = record.component.clone();
                let user = if record.singleton { USER_SYSTEM } else { record.facts.user_id };
                if first_class { state.by_component.insert(component, provider_id); }
                state.by_authority.insert(&requested_authority, user, provider_id);
            }
            if state.records[&provider_id]
                .system_provider_detach_pending
                .is_some()
            {
                return Err(ContentError::ProviderDead);
            }
            state.external_token_identity.entry(token_id)
                .or_insert_with(|| Arc::downgrade(&token_for_record));
            let key = (token_id, generation);
            state.external_handles.insert(
                key,
                ExternalHandleRecord {
                    provider_id,
                    token_id,
                    token: Arc::downgrade(&token_for_record),
                    owner: owner_for_record,
                    authority: requested_authority,
                    user_id,
                    calling_tag: requested_tag,
                    generation,
                    association_owner: None,
                    association_provider: None,
                },
            );
            state
                .records
                .get_mut(&provider_id)
                .expect("external provider record disappeared")
                .oom.external_handles.lock().unwrap_or_else(|error| error.into_inner())
                .insert(key);
            let must_start = state.records[&provider_id].endpoint.is_none()
                && !state.launching.contains(&provider_id);
            if must_start {
                state.launching.insert(provider_id);
            }
            Ok::<_, ContentError>((provider_id, must_start, provider_running))
        });
        let (provider_id, must_start, provider_running) = match commit {
            Err(error) => return Err(error),
            Ok(Err(error)) => return Err(error),
            Ok(Ok(result)) => result,
        };
        if must_start {
            let started = self.start_provider_if_needed(provider_id, &facts, None);
            if !matches!(started, Ok(true)) {
                if matches!(started, Ok(false)) {
                    native_framework::native_log_output::warning(
                        native_framework::native_log_output::SYSTEM, "ActivityManager",
                        &format!("Unable to launch app {}/{} for provider {}: process is bad",
                            facts.package_name, facts.uid, authority));
                }
                let _ = self.mutate_on_main(move |inner| {
                    let mut state = lock_unpoisoned(&inner.state);
                    let removal = remove_external_handle_locked(&mut state, token_id, generation);
                    if state
                        .records
                        .get(&provider_id)
                        .map_or(false, |record| record.launching.is_none())
                    {
                        state.launching.remove(&provider_id);
                    }
                    inner.changed.notify_all();
                    drop(state);
                    drop(removal);
                });
                return started.map(|_| None);
            }
        }
        if !provider_running {
            let caller_uid = caller.uid;
            let provider_uid = facts.uid;
            self.mutate_on_main(move |inner| {
                let shared = inner.processes.shared_state();
                let _owner = shared.lock_owner();
                grant_provider_implicit_access(lookup_user, caller_uid, provider_uid)
            })?.map_err(ContentError::Original)?;
        }
        let deadline = Instant::now() + Duration::from_millis(ready_timeout_millis);
        let mut state = lock_unpoisoned(&self.inner.state);
        loop {
            let Some(record) = state.records.get(&provider_id) else {
                return Ok(None);
            };
            if let Some(endpoint) = record.endpoint.clone() {
                let authorities = record.facts.authorities.clone();
                let host = record.host.clone();
                let proc_field = Arc::clone(&record.host_record);
                let provider_package = record.facts.package_name.clone();
                let provider_uid = record.facts.uid;
                drop(state);
                let Some(host) = host else {
                    let _ = self.mutate_on_main(move |inner| {
                        remove_external_handle_locked(
                            &mut lock_unpoisoned(&inner.state),
                            token_id,
                            generation,
                        )
                    });
                    return Err(ContentError::ProviderDead);
                };
                let Some(provider_process) = self
                    .inner
                    .effects
                    .process_generation(&host.key, host.pid, host.start_seq)
                else {
                    let _ = self.mutate_on_main(move |inner| {
                        remove_external_handle_locked(
                            &mut lock_unpoisoned(&inner.state),
                            token_id,
                            generation,
                        )
                    });
                    return Err(ContentError::ProviderDead);
                };
                let association_host = host;
                let association_provider = provider_process;
                let association_result = self.mutate_on_main(move |inner| {
                    let mut state = lock_unpoisoned(&inner.state);
                    let key = (token_id, generation);
                    let Some(handle) = state.external_handles.get(&key) else {
                        return Err(ContentError::ProviderDead);
                    };
                    if handle.provider_id != provider_id
                        || state
                            .records
                            .get(&provider_id)
                            .and_then(|record| record.host.as_ref())
                            != Some(&association_host)
                    {
                        return Err(ContentError::ProviderDead);
                    }
                    let already_started = state.external_handles.values().any(|candidate| {
                        candidate.provider_id == provider_id
                            && candidate.token_id == token_id
                            && candidate.association_owner.is_some()
                    });
                    if already_started {
                        return Ok(None);
                    }
                    let association_key = state
                        .external_handles
                        .iter()
                        .find_map(|(candidate_key, candidate)| {
                            (candidate.provider_id == provider_id && candidate.token_id == token_id)
                                .then_some(*candidate_key)
                        })
                        .ok_or(ContentError::ProviderDead)?;
                    let handle = state
                        .external_handles
                        .get_mut(&association_key)
                        .expect("selected external provider handle disappeared");
                    let association_owner = (handle.owner.uid, handle.calling_tag.clone());
                    handle.association_owner = Some(association_owner.clone());
                    handle.association_provider = Some(association_provider.clone());
                    Ok::<_, ContentError>(Some(ProviderPostAction::ExternalConnectionStarted {
                        owner_uid: association_owner.0,
                        owner_process_name: association_owner.1,
                        provider: association_provider,
                    }))
                });
                let association_action = match association_result {
                    Ok(Ok(action)) => action,
                    Ok(Err(error)) | Err(error) => {
                        if let Ok(Some(removal)) = self.mutate_on_main(move |inner| {
                            remove_external_handle_locked(
                                &mut lock_unpoisoned(&inner.state),
                                token_id,
                                generation,
                            )
                        }) {
                            self.run_post_actions(removal.post_actions).map_err(ContentError::Original)?;
                        }
                        return Err(error);
                    }
                };
                if let Some(action) = association_action {
                    self.run_post_actions(vec![action]).map_err(ContentError::Original)?;
                }
                if provider_running {
                let requested_authority = authority.to_owned();
                let caller_uid = caller.uid;
                let oom_succeeded = self.mutate_on_main(move |inner| {
                    let shared = inner.processes.shared_state();
                    let _owner = shared.lock_owner();
                    let success = update_provider_and_check_alive(inner, &proc_field, None,
                        &provider_package, &requested_authority)?;
                    if success {
                        grant_provider_implicit_access(lookup_user, caller_uid, provider_uid)?;
                    }
                    Ok::<_, CallbackFailure>(success)
                })?.map_err(ContentError::Original)?;
                if !oom_succeeded {
                    if let Ok(Some(removal)) = self.mutate_on_main(move |inner| {
                        remove_external_handle_locked(
                            &mut lock_unpoisoned(&inner.state),
                            token_id,
                            generation,
                        )
                    }) {
                        self.run_post_actions(removal.post_actions).map_err(ContentError::Original)?;
                    }
                    return Ok(None);
                }
                }
                return Ok(Some(AcquiredExternalProvider {
                    endpoint,
                    authorities,
                    token: Arc::clone(token),
                    requested_authority: authority.to_owned(),
                    user_id,
                    calling_tag: calling_tag.to_owned(),
                    owner_pid: caller.pid,
                    owner_uid: caller.uid,
                    generation,
                }));
            }
            let now = Instant::now();
            if now >= deadline || !token.is_alive() {
                drop(state);
                let _ = self.mutate_on_main(move |inner| {
                    remove_external_handle_locked(
                        &mut lock_unpoisoned(&inner.state),
                        token_id,
                        generation,
                    )
                });
                return if token.is_alive() {
                    Err(ContentError::ProviderNotReady {
                        authority: authority.to_owned(),
                        user_id,
                    })
                } else {
                    Err(ContentError::ProviderDead)
                };
            }
            let (next, _) = self
                .inner
                .changed
                .wait_timeout(state, deadline.saturating_duration_since(now))
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state = next;
        }
    }

    fn remove_external_for(
        &self,
        token: &Arc<dyn ExternalProviderToken>,
        authority: &str,
        user_id: i32,
        generation: u64,
        caller: ProviderCallingIdentity,
    ) -> Result<bool, ContentError> {
        let token_id = token.binder_identity();
        let token_for_remove = Arc::clone(token);
        let requested_authority = authority.to_owned();
        let (removed, host_record, post_actions) = self.mutate_on_main(move |inner| {
            let mut state = lock_unpoisoned(&inner.state);
            let key = (token_id, generation);
            let Some(handle) = state.external_handles.get(&key) else {
                return Ok((false, None, Vec::new()));
            };
            let issued = handle.token.upgrade();
            if handle.token_id != token_id
                || issued.as_ref().map_or(true, |issued| {
                    !same_external_token_allocation(issued, &token_for_remove)
                })
                || handle.owner != caller
                || handle.authority != requested_authority
                || handle.user_id != user_id
                || handle.generation != generation
            {
                return Ok((false, None, Vec::new()));
            }
            let provider_id = handle.provider_id;
            let removal = remove_external_handle_locked(&mut state, token_id, generation)
                .expect("validated external provider handle disappeared before removal");
            Ok::<_, ContentError>((
                true,
                state
                    .records
                    .get(&provider_id)
                    .and_then(|record| lock_unpoisoned(&record.host_record).clone()),
                removal.post_actions,
            ))
        })??;
        if !removed {
            return Ok(false);
        }
        self.run_post_actions(post_actions).map_err(ContentError::Original)?;
        // Original removal has already committed. A null CPR.proc selects the full
        // reason-8 update; an OOM error propagates without restoring the removed handle.
        self.mutate_on_main(move |inner| {
            let report = host_record.as_ref().map(ProcessServiceReference::report_reference);
            inner.effects.update_removed_provider_oom(report.as_ref())
        })?.map_err(ContentError::Original)?;
        Ok(true)
    }

}

impl ContentProviderPublicationFactsAuthority for ActivityManagerContentProviderAuthority {
    fn validate_batch_for_publication(
        &self,
        process_token: &Arc<dyn ContentProviderProcessToken>,
        process_generation: u64,
        package_generation: u64,
        providers: &[ContentProviderPublicationInfo],
    ) -> Result<(), ContentError> {
        let process = self
            .inner
            .effects
            .process_for_token(process_token)
            .map_err(ContentError::PermissionDenied)?
            .ok_or_else(|| {
                ContentError::PermissionDenied("unknown publication process token".to_owned())
            })?;
        let caller = self
            .inner
            .identity
            .calling_identity()
            .map_err(ContentError::PermissionDenied)?;
        if process_generation != process.start_seq
            || process.pid != caller.pid
            || process.key.uid != caller.uid
            || !process.attached
            || process.isolated
            || process.sdk_sandbox
        {
            return Err(ContentError::PermissionDenied(
                "publication does not match the live ProcessRecord generation".to_owned(),
            ));
        }
        if is_installed_system_provider_process(&process) {
            return self.validate_system_provider_publication_infos(
                &process,
                package_generation,
                providers,
            );
        }
        // Normal publication does not reconstruct Package/User/GIDs facts. Its
        // src.info.name is resolved against this same ProcessRecord's mPubProviders
        // below, under the original AMS owner, using the stored ProviderRecord.
        Ok(())
    }
}

impl ContentProviderPublicationAuthority for ActivityManagerContentProviderAuthority {
    fn providers_for_process_attach(
        &self,
        process_token: &Arc<dyn ContentProviderProcessToken>,
    ) -> Result<Vec<ContentProviderLaunchSpec>, ContentError> {
        Ok(self
            .providers_for_process_bind(process_token)?
            .providers
            .into_iter()
            .map(|provider| ContentProviderLaunchSpec {
                component_package: provider.package_name,
                component_class: provider.class_name,
                authorities: provider.registered_authority_segments,
                user_id: provider.user_id,
                process_name: provider.process_name,
            })
            .collect())
    }

    fn publish_from_process(
        &self,
        process_token: &Arc<dyn ContentProviderProcessToken>,
        providers: Vec<PublishedContentProvider>,
    ) -> Result<(), ContentError> {
        let shared = self.inner.processes.shared_state();
        #[cfg(target_os = "android")]
        if native_framework::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            let _ = native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
                "NativeProviderDiag", &format!("publication.authority.owner_wait count={}", providers.len()));
        }
        let _owner = shared.lock_owner();
        #[cfg(target_os = "android")]
        if native_framework::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            let _ = native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
                "NativeProviderDiag", &format!("publication.authority.owner_acquired count={}", providers.len()));
        }
        let process = self
            .inner
            .effects
            .process_for_token(process_token)
            .map_err(ContentError::PermissionDenied)?
            .ok_or_else(|| {
                ContentError::PermissionDenied("unknown application process token".to_owned())
            })?;
        let caller = self
            .inner
            .identity
            .calling_identity()
            .map_err(ContentError::PermissionDenied)?;
        if process.pid != caller.pid
            || process.key.uid != caller.uid
            || !process.attached
            || process.isolated
            || process.sdk_sandbox
        {
            return Err(ContentError::PermissionDenied(
                "publish caller does not own process token".to_owned(),
            ));
        }
        let generation = ProcessGeneration::from(&process);
        #[cfg(target_os = "android")]
        if native_framework::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            let _ = native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
                "NativeProviderDiag", &format!("publication.authority.validated caller_pid={} caller_uid={} process_gen={}",
                    caller.pid, caller.uid, process.start_seq));
        }
        // Original publishContentProviders clears only after validating the same app.
        // Its restore is the normal tail, not a finally around partial publication.
        let original_identity = native_framework::native_binder_process::clear_calling_identity();
        // ContentProviderHelper.publishContentProviders asks the publishing ProcessRecord's
        // mProviders for each component and simply continues when no record was installed.
        // Unlock-time scheduleInstallProvider intentionally does not create one. Never turn
        // that original no-record branch into a publication permission failure or a new
        // ProviderMap record.
        let system_publication = is_installed_system_provider_process(&process);
        let normal_usage = (!system_publication).then(|| providers.iter().map(|published|
            (published.source_usage_package.clone(), published.source_usage_authority.clone()))
            .collect::<Vec<_>>());
        let mut stored_batch = Vec::new();
        let providers: Vec<_> = if system_publication {
            let state = lock_unpoisoned(&self.inner.state);
            providers.into_iter().filter(|published| {
                let component = ComponentKey {
                    package: published.spec.component_package.clone(),
                    class_name: published.spec.component_class.clone(),
                    user_id: published.spec.user_id,
                };
                state.by_component.get(&component).and_then(|id| state.records.get(id))
                    .map_or(false, |record| record.launching.as_ref() == Some(&generation))
            }).collect()
        } else {
            let caller_record = self.inner.processes.provider_record_reference(&process)
                .ok_or_else(|| ContentError::Operation(
                    "provider publication lost its selected ProcessRecord allocation".to_owned()))?;
            let mut selected = Vec::with_capacity(providers.len());
            for mut published in providers {
                let Some(member) = caller_record.published_provider_for_class(
                    &published.spec.component_class) else { continue; };
                let (fact, info) = {
                    let state = lock_unpoisoned(&self.inner.state);
                    let record = state.records.values().find(|record|
                        Arc::ptr_eq(&record.oom, &member)).ok_or_else(|| ContentError::Operation(
                            "ProcessRecord provider member has no ContentProviderRecord".to_owned()))?;
                    if record.launching.as_ref() != Some(&generation) { continue; }
                    if record.launch_generation == 0
                        || record.system_provider_detach_pending.is_some()
                        || !record.launching_record.as_ref().map_or(false,
                            |launching| launching.same_record(&caller_record))
                    {
                        return Err(ContentError::PermissionDenied(
                            "provider publication does not own its launch record".to_owned()));
                    }
                    let info = record.publication_info.as_ref().ok_or_else(||
                        ContentError::Operation("provider launch record has no issued ProviderInfo".to_owned()))?;
                    if !provider_fact_matches_publication_info(&record.facts, info) {
                        return Err(ContentError::Operation(
                            "provider launch facts differ from their issued ProviderInfo".to_owned()));
                    }
                    (record.facts.clone(), info.clone())
                };
                // Only src.info.name selected the member. The actual dst.info owns
                // package, authorities, process, user and all other routing facts.
                published.spec = ContentProviderLaunchSpec {
                    component_package: info.package_name.clone(),
                    component_class: info.class_name.clone(),
                    authorities: info.registered_authority_segments.clone(),
                    user_id: info.user_id,
                    process_name: info.process_name.clone(),
                };
                stored_batch.push((fact, info));
                selected.push(published);
            }
            selected
        };
        #[cfg(target_os = "android")]
        if native_framework::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            let _ = native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
                "NativeProviderDiag", &format!("publication.authority.launch_records_ready caller_pid={} caller_uid={} process_gen={} count={}",
                    caller.pid, caller.uid, process.start_seq, providers.len()));
        }
        if providers.is_empty() {
            native_framework::native_binder_process::restore_calling_identity(original_identity);
            return Ok(());
        }
        let (live_package_generation, live_batch) =
            if is_installed_system_provider_process(&process) {
                // The boot-time Package batch is move-only. Revalidate its generation and the
                // exact ProviderMap launch records rather than issue another provider query or
                // recreate its ProviderInfo rows.
                let package_generation = process.launch_package_generation;
                let live_batch =
                    self.system_provider_live_batch_for_publish(&process, &providers)?;
                (package_generation, live_batch)
            } else {
                // Package generations here identify the original bind/record receipts,
                // not a newly queried global PMS snapshot at publication time.
                (process.launch_package_generation, stored_batch)
            };
        let mut seen = BTreeSet::new();
        let mut prepared = Vec::with_capacity(providers.len());
        let mut published_usage = normal_usage
            .unwrap_or_else(|| Vec::with_capacity(providers.len()));
        for published in providers {
            let (live_fact, live_info) = live_batch.iter()
                .find(|(_, info)| {
                    published.spec.component_package == info.package_name
                        && published.spec.component_class == info.class_name
                        && published.spec.authorities == info.registered_authority_segments
                        && published.spec.user_id == info.user_id
                        && published.spec.process_name == info.process_name
                })
                .cloned()
                .ok_or_else(|| ContentError::PermissionDenied(
                    "published Binder has no matching ProviderInfo in the live Package generation"
                        .to_owned()))?;
            if !seen.insert((
                published.spec.component_package.clone(),
                published.spec.component_class.clone(),
                published.spec.user_id,
            )) || !published.endpoint.is_alive()
            {
                return Err(ContentError::Operation(
                    "duplicate or dead published provider".to_owned(),
                ));
            }
            let component = ComponentKey {
                package: published.spec.component_package.clone(),
                class_name: published.spec.component_class.clone(),
                user_id: published.spec.user_id,
            };
            let (provider_id, launch_generation) = {
                let state = lock_unpoisoned(&self.inner.state);
                let id = state.by_component.get(&component).copied().ok_or_else(|| {
                    ContentError::PermissionDenied(
                        "process published undeclared provider".to_owned(),
                    )
                })?;
                let record = &state.records[&id];
                if record.launching.as_ref() != Some(&generation)
                    || record.facts.authorities != published.spec.authorities
                    || record.facts.process_name != published.spec.process_name
                    || (system_publication && record.facts.package_generation != live_package_generation)
                    || record.facts != live_fact
                    || record.publication_info.as_ref().map_or(true, |issued|
                        !provider_fact_matches_publication_info(&live_fact, issued))
                {
                    return Err(ContentError::PermissionDenied(
                        "published provider does not match launch record".to_owned(),
                    ));
                }
                (id, record.launch_generation)
            };
            let endpoint_id = published.endpoint.endpoint_id();
            if endpoint_id == 0 {
                return Err(ContentError::Operation(
                    "provider Binder identity is zero".to_owned(),
                ));
            }
            if system_publication {
                published_usage.push((live_info.package_name.clone(),
                    live_info.declared_raw_authority.clone()));
            }
            let weak = Arc::downgrade(&self.inner);
            let death = self
                .inner
                .endpoint_death
                .link_death(
                    published.endpoint.clone(),
                    Arc::new(move || {
                        if let Some(inner) = weak.upgrade() {
                            ActivityManagerContentProviderAuthority { inner }.endpoint_died(
                                provider_id,
                                launch_generation,
                                endpoint_id,
                            )?;
                        }
                        Ok(())
                    }),
                )
                ?;
            prepared.push((
                provider_id,
                launch_generation,
                endpoint_id,
                published.endpoint,
                death,
            ));
        }
        #[cfg(target_os = "android")]
        if native_framework::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            let _ = native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
                "NativeProviderDiag", &format!("publication.authority.prepared caller_pid={} caller_uid={} process_gen={} package_gen={} count={}",
                    caller.pid, caller.uid, process.start_seq, live_package_generation, prepared.len()));
        }
        let inner = &self.inner;
        let host_record = (|| {
            let live = inner
                .effects
                .process_generation(&generation.key, generation.pid, generation.start_seq)
                .filter(|process| process.attached);
            if live.as_ref().map(ProcessGeneration::from).as_ref() != Some(&generation) {
                return Err(ContentError::PermissionDenied(
                    "publication ProcessRecord generation died before provider commit".to_owned(),
                ));
            }
            let host_record = inner.processes.provider_record_reference(
                live.as_ref().expect("validated provider publication process"))
                .ok_or_else(|| ContentError::Operation(
                    "provider publication lost its selected ProcessRecord allocation".to_owned()))?;
            // Returns release the data guard before a replaced WPC/AMS root's last Drop.
            let mut retired_hosts = Vec::new();
            let mut state = lock_unpoisoned(&inner.state);
            for (provider_id, launch_generation, endpoint_id, endpoint, _) in &prepared {
                let record = state.records.get(provider_id).ok_or_else(|| {
                    ContentError::Operation("provider disappeared while publishing".to_owned())
                })?;
                if record.launch_generation != *launch_generation
                    || record.launching.as_ref() != Some(&generation)
                    || !endpoint.is_alive()
                    || record.endpoint.is_some()
                    || record.system_provider_detach.is_some()
                    || record.system_provider_detach_pending.is_some()
                    || record.endpoint_id == Some(*endpoint_id)
                {
                    return Err(ContentError::PermissionDenied(
                        "provider publication became stale before commit".to_owned(),
                    ));
                }
            }
            for (provider_id, _, endpoint_id, endpoint, death) in prepared {
                let (publish_token, package, version, provider) = {
                    let record = state.records.get_mut(&provider_id).ok_or_else(|| {
                        ContentError::Operation("provider disappeared while publishing".to_owned())
                    })?;
                    (record.publish_timeout_token.take(), record.facts.package_name.clone(),
                        record.facts.process_start.long_version_code, Arc::clone(&record.oom))
                };
                state.launching.remove(&provider_id);
                drop(state);
                let handler = lock_unpoisoned(&inner.timeout_handler).clone();
                if let (Some(handler), Some(token)) = (handler, publish_token) {
                    handler.handler().remove_callbacks_and_messages(Some(token))
                        .map_err(|error| ContentError::Original(handler_failure(error)))?;
                }
                // Original r.addPackage precedes dst.provider/setProcess, even if
                // generateApplicationProviders already inserted this exact holder.
                inner.effects.add_provider_package(&host_record.report_reference(), &package,
                    version.ok_or_else(|| ContentError::Operation(
                        "published ProviderInfo has no original longVersionCode".to_owned()))?)
                    .map_err(ContentError::Original)?;
                state = lock_unpoisoned(&inner.state);
                {
                    let record = state.records.get_mut(&provider_id).ok_or_else(|| {
                        ContentError::Operation("provider disappeared while publishing".to_owned())
                    })?;
                    record.endpoint = Some(endpoint);
                    record.endpoint_id = Some(endpoint_id);
                    record.endpoint_death = death;
                    record.host = Some(generation.clone());
                    if let Some(previous) = lock_unpoisoned(&record.host_record)
                        .replace(host_record.clone()) {
                        retired_hosts.push(previous);
                    }
                    record.launching = None;
                    record.launching_record = None;
                }
                drop(state);
                // ContentProviderRecord.setProcess: reverse live same-list traversal,
                // keeping its newly assigned proc and no ProviderState borrow across Stats.
                let count = provider.connection_count();
                for index in (0..count).rev() {
                    provider.connection_at(index).map_err(ContentError::Original)?
                        .start_association_if_needed(&*inner.effects).map_err(ContentError::Original)?;
                }
                state = lock_unpoisoned(&inner.state);
                inner.changed.notify_all();
                inner.notify_publish_status_locked(&mut state, provider_id, true)
                    .map_err(ContentError::Original)?;
                state.records.get_mut(&provider_id).expect("published provider disappeared")
                    .restart_count = 0;
                if process_has_provider_connection(&host_record).map_err(ContentError::Original)? {
                    host_record.set_provider_hosting(true);
                }
            }
            inner.changed.notify_all();
            Ok::<_, ContentError>(host_record)
        })()?;
        #[cfg(target_os = "android")]
        if native_framework::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            let _ = native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
                "NativeProviderDiag", &format!("publication.authority.commit_return caller_pid={} caller_uid={} process_gen={} package_gen={}",
                    caller.pid, caller.uid, process.start_seq, live_package_generation));
        }
        // Same ProcessRecord, original target/full gate and OOM_ADJ_REASON_GET_PROVIDER.
        // A failure preserves all already-published rows and is not converted into success.
        self.inner.effects.update_published_provider_oom(&host_record)
            .map_err(ContentError::Original)?;
        #[cfg(target_os = "android")]
        if native_framework::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            let _ = native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
                "NativeProviderDiag", &format!("publication.authority.oom_return caller_pid={} caller_uid={} process_gen={} package_gen={}",
                    caller.pid, caller.uid, process.start_seq, live_package_generation));
        }
        for (package, authority) in &published_usage {
            // Read mState at each original helper call, after OOM, rather than the earlier
            // immutable ProcessSnapshot or a provider-side cached proc state.
            if host_record.oom_current_process_state() <= 6 /* IMPORTANT_FOREGROUND */ {
                self.inner.effects.report_published_provider_usage(process.user_id,
                    package, authority)
                    .map_err(ContentError::Original)?;
            }
        }
        native_framework::native_binder_process::restore_calling_identity(original_identity);
        #[cfg(target_os = "android")]
        if native_framework::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            let _ = native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
                "NativeProviderDiag", &format!("publication.authority.return caller_pid={} caller_uid={} process_gen={} package_gen={}",
                    caller.pid, caller.uid, process.start_seq, live_package_generation));
        }
        Ok(())
    }

    fn publication_timed_out(
        &self,
        process_token: &Arc<dyn ContentProviderProcessToken>,
    ) -> Result<(), ContentError> {
        let process = self
            .inner
            .effects
            .process_for_token(process_token)
            .map_err(ContentError::PermissionDenied)?
            .ok_or_else(|| {
                ContentError::PermissionDenied("unknown application process token".to_owned())
            })?;
        let caller = self
            .inner
            .identity
            .calling_identity()
            .map_err(ContentError::PermissionDenied)?;
        if process.pid != caller.pid || process.key.uid != caller.uid {
            return Err(ContentError::PermissionDenied(
                "timeout caller does not own process token".to_owned(),
            ));
        }
        let generation = ProcessGeneration::from(&process);
        let ids: Vec<(u64, u64)> = {
            let state = lock_unpoisoned(&self.inner.state);
            state
                .records
                .values()
                .filter(|record| {
                    record.launching.as_ref() == Some(&generation) && record.endpoint.is_none()
                })
                .map(|record| (record.id, record.launch_generation))
                .collect()
        };
        for (provider_id, launch_generation) in ids {
            self.mutate_on_main(move |inner| {
                inner.handle_publish_timeout(PublishTimeout {
                    provider_id,
                    launch_generation,
                    _token: ObjectToken::new(),
                })
            })?.map_err(ContentError::Original)?;
        }
        Ok(())
    }
}

fn require_connection_owner(
    connection: &ConnectionRecord,
    caller: &ProcessGeneration,
) -> Result<(), ContentError> {
    if caller == &connection.client {
        Ok(())
    } else {
        Err(ContentError::PermissionDenied(
            "provider connection belongs to another process".to_owned(),
        ))
    }
}

fn increment_count(
    connection: &mut ConnectionRecord,
    reference: ProviderReference,
) -> Result<(), ContentError> {
    connection.identity.increment_count(reference);
    Ok(())
}

fn rollback_acquire_locked(
    state: &mut ProviderState,
    connection_id: u64,
    reference: ProviderReference,
) -> Vec<ProviderPostAction> {
    let remove = if let Some(connection) = state.connections.get_mut(&connection_id) {
        let mut counts = lock_unpoisoned(&connection.identity.counts);
        let count = match reference {
            ProviderReference::Stable => &mut counts.stable,
            ProviderReference::Unstable => &mut counts.unstable,
        };
        if *count > 0 {
            *count = count.wrapping_sub(1);
        }
        counts.stable.wrapping_add(counts.unstable) == 0
    } else {
        false
    };
    if remove {
        remove_connection_locked(state, connection_id)
    } else {
        Vec::new()
    }
}

fn remove_connection_locked(
    state: &mut ProviderState,
    connection_id: u64,
) -> Vec<ProviderPostAction> {
    let Some(connection) = state.connections.remove(&connection_id) else {
        return Vec::new();
    };
    state
        .connection_by_client_provider
        .remove(&(connection.client.clone(), connection.provider_id));
    if let Some(provider) = state.records.get_mut(&connection.provider_id) {
        provider.oom.remove_connection(connection_id);
    }
    connection.identity.client.remove_provider_connection(&connection.identity);
    let mut actions = if connection.association_started {
        if let Some(provider) = connection.association_provider {
            vec![ProviderPostAction::ConnectionStopped {
                client: connection.client_snapshot, provider: Box::new(provider),
                connection: connection.identity,
            }]
        } else { vec![ProviderPostAction::ReleaseConnectionReference(connection.identity)] }
    } else { vec![ProviderPostAction::ReleaseConnectionReference(connection.identity)] };
    if let Some(record) = take_unrouted_provider_record_locked(state, connection.provider_id) {
        actions.push(ProviderPostAction::ReleaseProviderRecord(record));
    }
    actions
}

// ContentProviderHelper.hasProviderConnectionLocked reads each live CPR list in reverse.
// AMS.grantImplicitAccess's existing null-Intent PMI call at the common holder-return prefix.
fn grant_provider_implicit_access(user_id: i32, caller_uid: u32, provider_uid: u32)
    -> Result<(), CallbackFailure> {
    native_framework::native_package_manager_internal_client::PackageManagerInternal::get()
        .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
        .grant_implicit_access_null_intent(user_id, (provider_uid % 100_000) as i32,
            caller_uid as i32, true, false)
}

fn update_provider_and_check_alive(inner: &ProviderInner,
    proc_field: &Arc<Mutex<Option<ProcessServiceReference>>>,
    client: Option<&ProcessServiceReference>, provider_package: &str, authority: &str)
    -> Result<bool, CallbackFailure> {
    let shared = inner.processes.shared_state();
    let _owner = shared.lock_owner();
    let read_proc = || lock_unpoisoned(proc_field).clone()
        .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure);
    let verified_adj = read_proc()?.oom_verified_adjustment();
    let mut success = inner.effects.update_provider_oom(&read_proc()?, 7)?;
    // These are live CPR.proc field reads after the potentially reentrant OOM call,
    // not re-use of an earlier snapshot or a later ProcessMap/PID selection.
    if success && verified_adj != read_proc()?.oom_state().set_adj
        && !is_provider_process_alive(&read_proc()?)? {
        success = false;
    }
    if let Some(client) = client {
        if client.oom_current_process_state() <= 6 /* IMPORTANT_FOREGROUND */ {
            inner.effects.report_published_provider_usage(
                client.user_id_for_oom() as u32, provider_package, authority)?;
        }
    }
    if success {
        let process = read_proc()?;
        let applied = read_proc()?.oom_state().set_adj;
        process.set_oom_verified_adjustment(applied);
    }
    Ok(success)
}

fn is_provider_process_alive(provider: &ProcessServiceReference) -> Result<bool, CallbackFailure> {
    let pid = provider.pid();
    if pid <= 0 { return Ok(false); }
    let format = [b' ' as i32, b' ' as i32 | 0x200 /* PARENS */,
        b' ' as i32 | 0x800 /* CHAR */ | 0x2000 /* OUT_LONG */];
    let mut process_state = [0i64];
    let stat = format!("/proc/{pid}/stat").to_utf16_vec();
    if !native_framework::native_process_name::read_proc_file_longs(
        Some(&stat), Some(&format), Some(&mut process_state))? { return Ok(false); }
    if matches!(process_state[0], 90 | 88 | 120 | 75 /* Z X x K */) { return Ok(false); }
    // Original Process.getUidForPid uses readProcLines(Uid:), not a directory UID snapshot.
    let status = format!("/proc/{pid}/status").to_utf16_vec();
    let uid_label = [b'U' as u16, b'i' as u16, b'd' as u16, b':' as u16];
    let mut uid = [-1i64];
    native_framework::native_process_name::read_proc_lines(Some(&status),
        Some(&[Some(&uid_label)]), Some(&mut uid))?;
    Ok(uid[0] as i32 == provider.key().uid as i32)
}

fn process_has_provider_connection(process: &ProcessServiceReference)
    -> Result<bool, CallbackFailure> {
    let count = process.published_provider_count_for_oom();
    for index in (0..count).rev() {
        if process.published_provider_for_oom_at(index)?.connection_count() != 0 { return Ok(true); }
    }
    Ok(false)
}

fn remove_external_handle_locked(
    state: &mut ProviderState,
    token_id: u64,
    generation: u64,
) -> Option<ExternalHandleRemoval> {
    let handle = state.external_handles.remove(&(token_id, generation))?;
    let post_action = if let Some((owner_uid, owner_process_name)) = handle.association_owner {
        if let Some(successor) = state.external_handles.values_mut().find(|candidate| {
            candidate.provider_id == handle.provider_id
                && candidate.token_id == handle.token_id
                && candidate.association_owner.is_none()
        }) {
            successor.association_owner = Some((owner_uid, owner_process_name));
            successor.association_provider = handle.association_provider;
            None
        } else {
            handle.association_provider.map(|provider| {
                ProviderPostAction::ExternalConnectionStopped {
                    owner_uid,
                    owner_process_name,
                    provider,
                }
            })
        }
    } else {
        None
    };
    if let Some(provider) = state.records.get_mut(&handle.provider_id) {
        lock_unpoisoned(&provider.oom.external_handles).remove(&(token_id, generation));
    }
    if !state
        .external_handles
        .keys()
        .any(|(candidate, _)| *candidate == token_id)
    {
        state.external_token_identity.remove(&token_id);
    }
    let mut post_actions = post_action.into_iter().collect::<Vec<_>>();
    if let Some(record) = take_unrouted_provider_record_locked(state, handle.provider_id) {
        post_actions.push(ProviderPostAction::ReleaseProviderRecord(record));
    }
    Some(ExternalHandleRemoval { post_actions })
}

fn retire_ppr_member_locked(state: &mut ProviderState, provider: &Arc<ProviderOomReference>)
    -> Option<Box<ProviderRecord>> {
    let id = state.records.values().find(|record| Arc::ptr_eq(&record.oom, provider))
        .map(|record| record.id)?;
    take_unrouted_provider_record_locked(state, id)
}

fn take_unrouted_provider_record_locked(state: &mut ProviderState, provider_id: u64)
    -> Option<Box<ProviderRecord>> {
    if state.by_component.values().chain(state.by_authority.values()).any(|id| *id == provider_id)
        || state.launching.contains(&provider_id)
        || state.connections.values().any(|connection| connection.provider_id == provider_id)
        || state.external_handles.values().any(|handle| handle.provider_id == provider_id) {
        return None;
    }
    let record = state.records.get(&provider_id)?;
    // CPR.proc and launchingApp are outgoing references, not extra roots.
    if record.oom.has_ppr_owner()
        || record.system_provider_detach.is_some() || record.system_provider_detach_pending.is_some() {
        return None;
    }
    state.records.remove(&provider_id)
}

fn remove_provider_maps_locked(state: &mut ProviderState, provider_id: u64,
    retired: &mut Vec<ProviderPostAction>) -> bool {
    let Some(record) = state.records.get(&provider_id) else { return false; };
    if record.system_provider_detach.is_some() || record.system_provider_detach_pending.is_some() {
        log::error!("refusing to delete system-provider record id={} before its detach receipt is consumed",
            provider_id);
        return false;
    }
    let component = record.component.clone();
    if state.by_component.get(&component) == Some(&provider_id) {
        state.by_component.remove(&component);
    }
    state.by_authority.remove_provider(provider_id);
    state.launching.remove(&provider_id);
    // removeDyingProvider unlinks ProviderMap; surviving stable connections and
    // external tokens still reference THIS CPR until their original release.
    if let Some(record) = take_unrouted_provider_record_locked(state, provider_id) {
        retired.push(ProviderPostAction::ReleaseProviderRecord(record));
    }
    true
}

/// Starts a provider removal without ever invoking an owner callback under the ProviderMap lock.
///
/// A record holding a system ActivityThread receipt remains intact but marked pending until the
/// caller has consumed that receipt outside the lock. Other record generations are removed by
/// the ordinary path immediately.
fn begin_dying_provider_removal_locked(
    inner: &ProviderInner,
    state: &mut ProviderState,
    provider_id: u64,
    mut always_remove: bool,
) -> Result<ProviderRemoval, CallbackFailure> {
    let Some(record) = state.records.get(&provider_id) else {
        return Ok(ProviderRemoval::default());
    };
    if record.system_provider_detach_pending.is_some() {
        return Ok(ProviderRemoval::default());
    }
    if state.launching.contains(&provider_id) && !always_remove {
        let record = state.records.get_mut(&provider_id).expect("launching provider disappeared");
        record.restart_count += 1;
        if record.restart_count > MAX_PROVIDER_RESTARTS { always_remove = true; }
    }
    let record = state.records.get(&provider_id).expect("dying provider disappeared");
    if record.system_provider_detach.is_some() {
        let (detach, pending) = take_system_provider_detach_locked(
            state
                .records
                .get_mut(&provider_id)
                .expect("ProviderMap record vanished before system-provider detach"),
        )
        .expect("system-provider receipt disappeared before detach marker");
        return Ok(ProviderRemoval {
            post_actions: Vec::new(),
            system_provider_detaches: vec![detach],
            system_provider_detach_transitions: vec![SystemProviderDetachTransition {
                provider_id,
                pending,
                always_remove,
            }],
        });
    }
    remove_dying_provider_after_detach_locked(inner, state, provider_id, always_remove)
}

/// Completes a removal only after a system-provider receipt has been consumed, if there was one.
fn remove_dying_provider_after_detach_locked(
    inner: &ProviderInner,
    state: &mut ProviderState,
    provider_id: u64,
    always_remove: bool,
) -> Result<ProviderRemoval, CallbackFailure> {
    let Some(record) = state.records.get(&provider_id) else {
        return Ok(ProviderRemoval::default());
    };
    let connection_ids = record.oom.connection_ids();
    let component = record.component.flattened();
    // Retain the exact endpoint allocation until every lock-external client callback has obtained
    // its original Binder from the shared adapter. Numeric endpoint IDs are AMS-internal only.
    let endpoint = record.endpoint.clone();
    let external_associations: Vec<(u64, u64, u32, String, ProcessSnapshot)> = record.oom
        .external_handle_keys()
        .iter()
        .filter_map(|key| {
            state.external_handles.get(key).and_then(|handle| {
                handle
                    .association_owner
                    .as_ref()
                    .and_then(|(owner_uid, owner_process_name)| {
                        handle.association_provider.clone().map(|provider| {
                            (
                                key.0,
                                key.1,
                                *owner_uid,
                                owner_process_name.clone(),
                                provider,
                            )
                        })
                    })
            })
        })
        .collect();
    let was_launching = state.launching.contains(&provider_id);
    if !was_launching || always_remove {
        state.records.get_mut(&provider_id).expect("dying provider disappeared").launching = None;
        inner.changed.notify_all();
        inner.notify_publish_status_locked(state, provider_id, false)?;
    }
    let mut removal = ProviderRemoval::default();
    if !was_launching || always_remove {
        if let Some(record) = state.records.get_mut(&provider_id) {
            if let Some(launching) = record.launching_record.take() {
                removal.post_actions.push(ProviderPostAction::ReleaseHostRecord(launching));
            }
        }
    }
    for (token_id, generation, owner_uid, owner_process_name, provider) in &external_associations {
        removal
            .post_actions
            .push(ProviderPostAction::ExternalConnectionStopped {
                owner_uid: *owner_uid,
                owner_process_name: owner_process_name.clone(),
                provider: provider.clone(),
            });
        if let Some(handle) = state.external_handles.get_mut(&(*token_id, *generation)) {
            handle.association_owner = None;
            handle.association_provider = None;
        }
    }
    if let Some(record) = state.records.get_mut(&provider_id) {
        debug_assert!(record.system_provider_detach.is_none());
        debug_assert!(record.system_provider_detach_pending.is_none());
        record.endpoint = None;
        record.endpoint_id = None;
        record.endpoint_death = None;
        record.host = None;
        if !was_launching || always_remove { record.launching = None; }
    }
    for id in connection_ids.into_iter().rev() {
        let Some(connection) = state.connections.get(&id) else {
            continue;
        };
        let waiting = connection.waiting;
        let stable = connection.identity.stable_count();
        let client = connection.client_snapshot.clone();
        let client_thread = connection.identity.client.application_thread_for_service();
        let client_persistent = connection.identity.client.is_persistent();
        if waiting && was_launching && !always_remove {
            continue;
        }
        if let Some(connection) = state.connections.get_mut(&id) {
            connection.dead = true;
        }
        if stable > 0 {
            if !client_persistent && client_thread.is_some() && client.pid != 0
                && u32::try_from(client.pid).ok() != Some(std::process::id()) {
                removal.post_actions.push(ProviderPostAction::KillStableClient {
                    client: client.clone(),
                    component: component.clone(),
                });
            }
            // Stable connections remain in the client's original PPR until that
            // client's death cleanup. Killing it is not removal of its connections.
            continue;
        } else if let (Some(_), Some(endpoint)) = (client_thread, endpoint.clone()) {
            removal.post_actions.push(ProviderPostAction::NotifyUnstableClient {
                    client: client.clone(),
                    endpoint,
                });
            removal.post_actions.extend(remove_connection_locked(state, id));
        }
    }
    if let Some(record) = state.records.get(&provider_id) {
        // Retain the one proc field even if ProviderMap removes its row below.
        // Its clear must follow the original callbacks, not precede them merely
        // because Native bookkeeping batches those callbacks outside its Mutex.
        removal.post_actions.push(ProviderPostAction::ClearHostRecord {
            provider_id,
            field: Arc::clone(&record.host_record), provider: Arc::clone(&record.oom),
        });
    }
    if (always_remove || !was_launching) && !remove_provider_maps_locked(state, provider_id, &mut removal.post_actions) {
        log::error!(
            "ProviderMap record id={} remained after a completed provider removal",
            provider_id,
        );
    }
    Ok(removal)
}

enum SystemUiBindProfile {
    Normal,
    WallpaperRecovery,
    BasicUiValidation,
}

impl SystemUiBindProfile {
    fn deferral_reason(&self, fact: &ContentProviderPackageFacts) -> Option<&'static str> {
        if fact.package_name != "com.android.systemui" {
            return None;
        }
        let deferred_provider = matches!(fact.class_name.as_str(),
            "com.android.systemui.keyguard.CustomizationProvider"
                | "com.android.systemui.keyguard.KeyguardSliceProvider"
                | "com.android.systemui.people.PeopleProvider");
        match self {
            Self::WallpaperRecovery if deferred_provider => Some("core wallpaper diagnosis"),
            Self::BasicUiValidation if deferred_provider => Some("SystemUI basic UI validation"),
            _ => None,
        }
    }
}

fn system_ui_bind_profile(process: &ProcessSnapshot) -> Result<SystemUiBindProfile, ContentError> {
    if process.key.process_name != "com.android.systemui" {
        return Ok(SystemUiBindProfile::Normal);
    }
    let read = |name| native_framework::native_system_properties::get_boolean(name, false)
        .map_err(|error| ContentError::Original(CallbackFailure::new(error)));
    let ams_ready = read("ro.boot.native_core_diagnostic_ams_ready")?;
    if ams_ready && read("ro.boot.native_systemui_validation")? {
        return Ok(SystemUiBindProfile::BasicUiValidation);
    }
    if ams_ready || read("ro.boot.native_core_diagnostic")? {
        return Ok(SystemUiBindProfile::WallpaperRecovery);
    }
    Ok(SystemUiBindProfile::Normal)
}

fn validate_bind_batch(
    process: &ProcessSnapshot,
    package_generation: u64,
    facts: &[ContentProviderPackageFacts],
    infos: &[ContentProviderPublicationInfo],
) -> Result<(), ContentError> {
    if package_generation == 0 || facts.len() != infos.len() {
        return Err(ContentError::Operation(
            "Package returned an inconsistent provider bind batch".to_owned(),
        ));
    }
    let mut previous_init_order = None;
    let mut components = BTreeSet::new();
    for (fact, info) in facts.iter().zip(infos) {
        if fact.package_generation != package_generation
            || info.package_generation != package_generation
        {
            return Err(ContentError::Operation(
                "provider bind batch spans Package generations".to_owned(),
            ));
        }
        fact.validate_for_bind(fact.user_id)
            .map_err(ContentError::Operation)?;
        // CPH.generateApplicationProvidersLocked selects by processName and UID,
        // not by the previous pkgList. A shared-UID/provider package is added to
        // that same ProcessRecord only after pr.installProvider below. Requiring
        // prior membership rejects SettingsProvider in the initial android/system
        // record, and must not be replaced by an eager addPackage here.
        if !provider_fact_matches_publication_info(fact, info)
            || info.process.process_name != process.key.process_name
            || info.process.uid != process.package_uid
            || info.process.user_id != process.user_id
            || !components.insert((
                info.package_name.clone(),
                info.class_name.clone(),
                info.user_id,
            ))
            || previous_init_order.map_or(false, |previous| previous < info.init_order)
        {
            return Err(ContentError::Operation(
                "provider bind batch does not match ProcessRecord or stable initOrder".to_owned(),
            ));
        }
        previous_init_order = Some(info.init_order);
    }
    Ok(())
}

fn provider_fact_matches_publication_info(
    fact: &ContentProviderPackageFacts,
    info: &ContentProviderPublicationInfo,
) -> bool {
    // Package owns the declaration. The optional per-process LoadedApk/Storage
    // suffix is issued by AMS, not a changed ProviderInfo declaration. Publication
    // additionally checks record.publication_info in full, including that suffix.
    let mut declaration = info.clone();
    declaration.loaded_package = fact.publication_info.loaded_package.clone();
    fact.publication_info == declaration
        && fact.package_generation == info.package_generation
        && fact.package_name == info.package_name
        && fact.class_name == info.class_name
        && fact.process_name == info.process_name
        && fact.authorities == info.registered_authority_segments
        && fact.user_id == info.user_id
        && fact.uid == info.uid
        && fact.exported == info.exported
        && fact.installed == info.installed
        && fact.hidden == info.hidden
        && fact.suspended == info.suspended
        && fact.component_enabled == info.component_effective_enabled
        && fact.application_enabled == info.application_effective_enabled
        && fact.direct_boot_aware == info.direct_boot_aware
        && fact.visible_to_instant_apps == info.visible_to_instant_apps
        && fact.read_permission == info.read_permission
        && fact.write_permission == info.write_permission
        && fact.path_permissions.len() == info.path_permissions.len()
        && fact
            .path_permissions
            .iter()
            .zip(&info.path_permissions)
            .all(|(fact_permission, info_permission)| {
                fact_permission.pattern == info_permission.pattern
                    && fact_permission.kind == info_permission.kind
                    && fact_permission.read_permission == info_permission.read_permission
                    && fact_permission.write_permission == info_permission.write_permission
            })
        && fact.multiprocess == info.multiprocess
        && fact.init_order == info.init_order
        && fact.system_app == info.system_app
        && fact.singleton_candidate == info.single_user
        && fact.process_start.key.process_name == info.process.process_name
        && fact.process_start.package_name == info.process.package_name
        && fact.process_start.package_uid == info.process.uid
        && fact.process_start.user_id == info.process.user_id
        && fact.process_start.target_sdk_version == info.process.target_sdk_version
        && fact.process_start.runtime_path == info.process.runtime_path
        && fact.process_start.persistent == info.process.persistent
        && fact.process_start.debuggable == info.process.debuggable
        && fact.process_start.profileable_from_shell == info.process.profileable_from_shell
        && fact.process_start.system_app == info.process.system_app
        && fact.process_start.gwp_asan_mode == info.process.gwp_asan_mode
        && fact.process_start.memtag_mode == info.process.memtag_mode
        && fact.process_start.native_heap_zero_initialized
            == info.process.native_heap_zero_initialized
        && fact.process_start.denied_permissions == info.process.denied_permissions
        && fact.process_start.se_info == info.process.se_info
}

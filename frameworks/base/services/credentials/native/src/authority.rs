// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#[cfg(native_services_image)]
use native_framework::native_binder_process;

use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialDescription::NativeCredentialDescription;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialCallingAppInfo::NativeCredentialCallingAppInfo;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialEntry::NativeCredentialEntry;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialFinalResponse::NativeCredentialFinalResponse;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialOption::NativeCredentialOption;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialProviderInfo::NativeCredentialProviderInfo;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialProviderRequest::NativeCredentialProviderRequest;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialProviderResponse::NativeCredentialProviderResponse;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialRequest::NativeCredentialRequest;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialUiRequest::NativeCredentialUiRequest;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativeCredentialUiResult::NativeCredentialUiResult;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::NativePrepareGetResponse::NativePrepareGetResponse;
use native_binder_process::BinderCallingIdentity;
use native_handler_runtime::elapsed_realtime_millis;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub const OPERATION_GET: i32 = 1;
pub const OPERATION_PREPARE_GET: i32 = 2;
pub const OPERATION_CREATE: i32 = 3;
pub const OPERATION_CLEAR: i32 = 4;

pub const FILTER_ALL: i32 = 0;
pub const FILTER_SYSTEM: i32 = 1;
pub const FILTER_USER: i32 = 2;

pub const USER_PROVIDER_SERVICE_ACTION: &str =
    "android.service.credentials.CredentialProviderService";
pub const SYSTEM_PROVIDER_SERVICE_ACTION: &str =
    "android.service.credentials.system.CredentialProviderService";
pub const PROVIDER_META_DATA: &str = "android.credentials.provider";
pub const TEST_SYSTEM_PROVIDER_META_DATA: &str = "android.credentials.testsystemprovider";
pub const ENABLED_PROVIDERS_SETTING: &str = "credential_service";
pub const PRIMARY_PROVIDERS_SETTING: &str = "credential_service_primary";
pub const CREDENTIAL_DEVICE_CONFIG_NAMESPACE: &str = "credential";
pub const CREDENTIAL_DEVICE_CONFIG_ENABLED_KEY: &str = "enable_credential_manager";

pub const PERMISSION_SET_ALLOWED_PROVIDERS: &str =
    "android.permission.CREDENTIAL_MANAGER_SET_ALLOWED_PROVIDERS";
pub const PERMISSION_SET_ORIGIN: &str = "android.permission.CREDENTIAL_MANAGER_SET_ORIGIN";
pub const PERMISSION_QUERY_CANDIDATES: &str =
    "android.permission.CREDENTIAL_MANAGER_QUERY_CANDIDATE_CREDENTIALS";
pub const PERMISSION_LIST_PROVIDERS: &str = "android.permission.LIST_ENABLED_CREDENTIAL_PROVIDERS";
pub const PERMISSION_QUERY_ALL_PACKAGES: &str = "android.permission.QUERY_ALL_PACKAGES";
pub const PERMISSION_WRITE_SECURE_SETTINGS: &str = "android.permission.WRITE_SECURE_SETTINGS";
pub const PERMISSION_BIND_PROVIDER: &str = "android.permission.BIND_CREDENTIAL_PROVIDER_SERVICE";
pub const PERMISSION_DEFAULT_PROVIDER: &str =
    "android.permission.PROVIDE_DEFAULT_ENABLED_CREDENTIAL_SERVICE";
pub const PERMISSION_REMOTE_CREDENTIALS: &str = "android.permission.PROVIDE_REMOTE_CREDENTIALS";

pub const ERROR_NO_CREDENTIAL: &str =
    "android.credentials.GetCredentialException.TYPE_NO_CREDENTIAL";
pub const ERROR_GET_UNKNOWN: &str = "android.credentials.GetCredentialException.TYPE_UNKNOWN";
pub const ERROR_GET_USER_CANCELED: &str =
    "android.credentials.GetCredentialException.TYPE_USER_CANCELED";
pub const ERROR_GET_INTERRUPTED: &str =
    "android.credentials.GetCredentialException.TYPE_INTERRUPTED";
pub const ERROR_NO_CREATE_OPTIONS: &str =
    "android.credentials.CreateCredentialException.TYPE_NO_CREATE_OPTIONS";
pub const ERROR_CREATE_UNKNOWN: &str = "android.credentials.CreateCredentialException.TYPE_UNKNOWN";
pub const ERROR_CREATE_USER_CANCELED: &str =
    "android.credentials.CreateCredentialException.TYPE_USER_CANCELED";
pub const ERROR_CREATE_INTERRUPTED: &str =
    "android.credentials.CreateCredentialException.TYPE_INTERRUPTED";
pub const ERROR_CLEAR_UNKNOWN: &str =
    "android.credentials.ClearCredentialStateException.TYPE_UNKNOWN";

const MAX_ALLOWED_CREDENTIAL_DESCRIPTIONS: usize = 128;
const MAX_ALLOWED_DESCRIPTIONS_PER_PROVIDER: usize = 16;
const MAX_ALLOWED_ENTRIES_PER_DESCRIPTION: usize = 16;

const ENTRY_TYPE_CREDENTIAL: &str = "credential_key";
const ENTRY_TYPE_SAVE: &str = "save_entry_key";
const ENTRY_TYPE_ACTION: &str = "action_key";
const ENTRY_TYPE_AUTHENTICATION: &str = "authentication_action_key";
const ENTRY_TYPE_REMOTE: &str = "remote_entry_key";

// These are owner-local projections of AuthenticationEntry's UI states. The selector owns how
// they are rendered; Credential only retains enough state to preserve the next selector result.
const AUTHENTICATION_STATUS_LOCKED: i32 = 0;
const AUTHENTICATION_STATUS_EMPTY_MOST_RECENT: i32 = 1;
const AUTHENTICATION_STATUS_EMPTY_LESS_RECENT: i32 = 2;

const ACTIVITY_RESULT_OK: i32 = -1;
const ACTIVITY_RESULT_CANCELED: i32 = 0;

#[derive(Clone, Debug)]
pub struct DiscoveredProvider {
    pub info: NativeCredentialProviderInfo,
    pub requires_bind_credential_provider_permission: bool,
    /// Package's `MATCH_SYSTEM_ONLY` result. API-34's system-provider discovery first requires
    /// this, then `CredentialProviderInfoFactory` requires
    /// `PROVIDE_DEFAULT_ENABLED_CREDENTIAL_SERVICE`. It is also required when accepting a remote
    /// entry from the configured hybrid provider.
    pub is_system_application: bool,
    pub has_default_enabled_provider_permission: bool,
    /// Package-parsed boolean value of CredentialProviderService's
    /// `android.credentials.testsystemprovider` metadata. API-34 consults it only on the explicit
    /// testing listing surface, where a test provider need not be installed as a system app.
    pub has_test_system_provider_metadata: bool,
    pub has_remote_credentials_permission: bool,
}

/// Narrow injected facts owned by Package, Permission, User, DevicePolicy, Settings, and
/// DeviceConfig. Credential never owns or persists copies of those authorities.
/// API-34 CredentialManagerService performs no AppOps note/start/finish operation; the Native
/// owner deliberately adds no synthetic AppOps gate or attribution record.
pub trait CredentialEnvironment: Send + Sync {
    fn package_uid(&self, package_name: &str, user_id: i32) -> Result<i32, String>;
    /// Package owns signer parsing and lineage. Credential retains this only for the lifetime of
    /// the request, matching `CallingAppInfo`; no package identity is persisted or re-derived. If
    /// the package disappears after the ownership check, API-34 returns a CallingAppInfo with
    /// unavailable SigningInfo rather than inventing certificates or retaining a stale snapshot.
    fn calling_app_info(
        &self,
        package_name: &str,
        user_id: i32,
        origin: Option<&str>,
    ) -> Result<NativeCredentialCallingAppInfo, String>;
    fn has_permission(&self, uid: i32, pid: i32, permission: &str) -> Result<bool, String>;
    fn resolve_incoming_user(
        &self,
        calling_pid: i32,
        calling_uid: i32,
        requested_user_id: i32,
        operation: &str,
    ) -> Result<i32, String>;
    fn discover_providers(
        &self,
        user_id: i32,
        include_test_providers: bool,
    ) -> Result<Vec<DiscoveredProvider>, String>;
    fn is_provider_allowed_by_policy(
        &self,
        user_id: i32,
        package_name: &str,
        system_provider: bool,
    ) -> Result<bool, String>;
    /// Live raw `Settings.Secure.CREDENTIAL_SERVICE` string for the requested user. `None` is a
    /// null setting. This is intentionally not a parsed component vector: the Credential owner
    /// implements `SecureSettingsServiceNameResolver`'s colon parsing, de-duplication, temporary
    /// override, default-disable, and direct Package validation itself.
    fn read_enabled_providers_setting(&self, user_id: i32) -> Result<Option<String>, String>;
    /// Live raw `Settings.Secure.CREDENTIAL_SERVICE_PRIMARY` string. Credential parses this in
    /// owner code exactly as the short-lived API-34 `SecureSettingsServiceNameResolver` does for
    /// `getPrimaryProvidersForUserId()`; it has no temporary/default resolver substitution.
    fn read_primary_providers_setting(&self, user_id: i32) -> Result<Option<String>, String>;
    /// Package's direct `IPackageManager.getServiceInfo()` fact used by the owner-local
    /// `SecureSettingsServiceNameResolver` equivalent. It must test exactly
    /// `MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE` for `component_name` and must not
    /// use an intent query, apply Credential permission/metadata policy, or retain a host-side
    /// component cache.
    fn credential_provider_service_exists(
        &self,
        user_id: i32,
        component_name: &str,
    ) -> Result<bool, String>;
    fn write_enabled_providers(&self, user_id: i32, flattened: &str) -> Result<bool, String>;
    /// Mirrors SecureSettingsServiceNameResolver.setServiceNameList(empty, user), which clears
    /// Settings.Secure.CREDENTIAL_SERVICE with a null value rather than an empty string.
    fn clear_enabled_providers(&self, user_id: i32) -> Result<bool, String>;
    fn write_primary_providers(&self, user_id: i32, flattened: &str) -> Result<bool, String>;
    fn credential_service_enabled(&self) -> Result<bool, String>;
    fn hybrid_service_component(&self) -> Result<Option<String>, String>;
}

#[derive(Clone, Debug)]
pub struct ProviderCall {
    pub component_name: String,
    pub provider_uid: i32,
    pub user_id: i32,
    pub request: NativeCredentialProviderRequest,
}

#[derive(Clone, Debug)]
pub enum SessionAction {
    None,
    Ui(NativeCredentialUiRequest),
    Prepare {
        response: NativePrepareGetResponse,
        ui_request: Option<NativeCredentialUiRequest>,
    },
    Response(NativeCredentialFinalResponse),
    Success,
    Error {
        error_type: String,
        message: String,
    },
}

impl SessionAction {
    pub fn is_terminal(&self) -> bool {
        match self {
            Self::Response(_) | Self::Success | Self::Error { .. } => true,
            Self::Prepare { ui_request, .. } => ui_request.is_none(),
            Self::None | Self::Ui(_) => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ProviderStatus {
    Pending,
    EntriesReceived,
    Empty,
    Complete,
    Canceled,
    ServiceDead,
}

#[derive(Clone, Debug)]
struct ProviderSession {
    status: ProviderStatus,
    entries: Vec<NativeCredentialEntry>,
    responded_successfully: bool,
    remote_entries_allowed: bool,
    is_registry: bool,
    query_options: BTreeMap<String, NativeCredentialOption>,
}

#[derive(Clone, Debug)]
struct RequestSession {
    id: u64,
    operation: i32,
    user_id: i32,
    calling_package: String,
    calling_app_info: NativeCredentialCallingAppInfo,
    request: NativeCredentialRequest,
    enabled_providers: BTreeSet<String>,
    disabled_providers: BTreeSet<String>,
    primary_providers: BTreeSet<String>,
    caller_can_set_allowed_providers: bool,
    caller_can_query_candidates: bool,
    providers: BTreeMap<String, ProviderSession>,
    ui_active: bool,
}

#[derive(Default)]
struct UserRegistry {
    by_package: BTreeMap<String, BTreeMap<CredentialDescriptionKey, NativeCredentialDescription>>,
    total_count: usize,
}

/// The in-owner state of API-34's `ServiceNameBaseResolver` for the multiple Credential service
/// setting. Secure Settings itself remains Settings-owned and is read live; only the resolver's
/// temporary/default controls and its single main-Looper timeout are Credential state.
#[derive(Default)]
struct CredentialServiceNameResolverState {
    temporary_service_names: BTreeMap<i32, Vec<String>>,
    default_services_disabled: BTreeSet<i32>,
    /// `ServiceNameBaseResolver` creates one async `mTemporaryHandler` on first use. The runnable
    /// captures that first user and later `setTemporaryServices()` calls deliberately reuse it,
    /// even when they change a different user's temporary map entry.
    temporary_handler_user: Option<i32>,
    /// The one queued `MSG_RESET_TEMPORARY_SERVICE` equivalent on the existing process-main
    /// Looper. Replacing a temporary service cancels this one message, not a per-user timer.
    temporary_message_token: Option<u64>,
    /// API-34 has one `mTemporaryServiceExpiration`, used for resolver diagnostics/dump. It is
    /// global to the one handler rather than per-user.
    temporary_service_expiration: Option<u64>,
    temporary_generation: u64,
}

#[derive(Clone)]
enum CredentialResolverSelection {
    Temporary(Vec<String>),
    DefaultDisabled,
    SecureSetting,
}

/// CredentialDescription.equals() in API 34 deliberately excludes the UI entries. A provider
/// cannot replace a registered description by re-registering the same type/key-set with different
/// entries; this key keeps the Native registry faithful to that observable behavior.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct CredentialDescriptionKey {
    credential_type: String,
    supported_element_keys: BTreeSet<String>,
}

#[derive(Default)]
struct AuthorityState {
    // This is only a readiness fence over User/Package/Settings-owned state. Credential does not
    // cache their persistent values here.
    ready_users: BTreeSet<i32>,
    /// API-34 `AbstractMasterSystemService.mServicesCacheList`: the actual configured-user
    /// `CredentialManagerServiceImpl` projection, in resolver order. It is constructed at the
    /// real unlocking edge and refreshed only by this owner's live Settings/temporary or inherited
    /// PackageMonitor cache transitions; system_server never supplies or precomputes it.
    user_provider_services: BTreeMap<i32, Vec<DiscoveredProvider>>,
    /// API-34 `CredentialManagerService.mSystemServicesCacheList`. The cache keeps the provider
    /// facts captured during construction across `onUserStopped`; package removal operates on
    /// the configured-user list, just as `handlePackageRemovedMultiModeLocked()` does.
    system_provider_services: BTreeMap<i32, Vec<DiscoveredProvider>>,
    /// `AbstractMasterSystemService.mUpdatingPackageNames`. Credential passes only
    /// `PACKAGE_UPDATE_POLICY_REFRESH_EAGER`, while the superclass supplies its default lazy
    /// restart policy; retain the per-changing-user marker instead of moving it to the host.
    updating_package_names: BTreeMap<i32, String>,
    resolver: CredentialServiceNameResolverState,
    sessions: BTreeMap<u64, RequestSession>,
    registries: BTreeMap<i32, UserRegistry>,
}

pub struct BeginSessionResult {
    pub session_id: u64,
    pub provider_calls: Vec<ProviderCall>,
    pub action: SessionAction,
}

#[derive(Clone)]
pub struct CanceledSession {
    pub user_id: i32,
    pub calling_package: String,
    pub ui_active: bool,
}

pub struct CredentialAuthority {
    environment: Arc<dyn CredentialEnvironment>,
    scheduler: Arc<dyn crate::CredentialScheduler>,
    state: Mutex<AuthorityState>,
    next_session_id: AtomicU64,
    next_entry_id: AtomicU64,
}

impl CredentialAuthority {
    pub(crate) fn new(
        environment: Arc<dyn CredentialEnvironment>,
        scheduler: Arc<dyn crate::CredentialScheduler>,
    ) -> Self {
        Self {
            environment,
            scheduler,
            state: Mutex::new(AuthorityState::default()),
            next_session_id: AtomicU64::new(1),
            next_entry_id: AtomicU64::new(1),
        }
    }

    fn state(&self) -> MutexGuard<'_, AuthorityState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn environment(&self) -> &Arc<dyn CredentialEnvironment> {
        &self.environment
    }

    /// Completes API-34 `AbstractMasterSystemService.onUserUnlocking`'s per-user cache
    /// construction before that user's Credential requests may run. Credential has no durable
    /// owner state to recover at `CredentialManagerService.onStart`: secure settings and Package
    /// records stay with their owners, while this owner retains the same per-user service objects
    /// that Java's `mServicesCacheList` and `mSystemServicesCacheList` retain.
    ///
    /// This must only be entered from the User/AMS unlocking edge (or its ordered late-attach
    /// replay), after CE storage is available. It must not be substituted with a user-started
    /// signal or an incoming Binder request.
    pub(crate) fn on_user_unlocking(&self, user_id: i32) -> Result<(), String> {
        if user_id < 0 {
            return Err(format!("invalid Credential unlocking user {user_id}"));
        }
        let mut state = self.state();
        // Keep the same owner lock across the live Settings/Package reads as
        // AbstractMasterSystemService.mLock. User stop and the android.bg Settings observer wait
        // behind this cache construction rather than observing an intermediate cache.
        state.ready_users.remove(&user_id);
        state.user_provider_services.remove(&user_id);
        let construct_system_cache = state
            .system_provider_services
            .get(&user_id)
            .map(|services| services.is_empty())
            .unwrap_or(true);
        let restored =
            self.construct_provider_caches(&state.resolver, user_id, construct_system_cache);
        match restored {
            Ok((user_services, system_services)) => {
                state.user_provider_services.insert(user_id, user_services);
                if let Some(system_services) = system_services {
                    state
                        .system_provider_services
                        .insert(user_id, system_services);
                }
                state.ready_users.insert(user_id);
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    /// API-34 `ServiceNameBaseResolver.getServiceNameList()` state selection. Temporary names
    /// deliberately bypass Secure Settings and Package validation; default-disabled resolves to
    /// no configured-user names. Only the normal default path reads the live secure setting.
    fn resolver_selection_locked(
        resolver: &CredentialServiceNameResolverState,
        user_id: i32,
    ) -> CredentialResolverSelection {
        if let Some(names) = resolver.temporary_service_names.get(&user_id) {
            CredentialResolverSelection::Temporary(names.clone())
        } else if resolver.default_services_disabled.contains(&user_id) {
            CredentialResolverSelection::DefaultDisabled
        } else {
            CredentialResolverSelection::SecureSetting
        }
    }

    /// Owner-local parsing for both Secure Settings provider lists. This is
    /// `SecureSettingsServiceNameResolver.parseColonDelimitedServiceNames()`: discard empty
    /// values, de-duplicate in first-seen order, and preserve no host-side component cache.
    fn read_enabled_provider_components(&self, user_id: i32) -> Result<Vec<String>, String> {
        Ok(parse_colon_delimited_service_names(
            self.environment.read_enabled_providers_setting(user_id)?,
        ))
    }

    fn read_primary_provider_components(&self, user_id: i32) -> Result<Vec<String>, String> {
        Ok(parse_colon_delimited_service_names(
            self.environment.read_primary_providers_setting(user_id)?,
        ))
    }

    /// API-34 `SecureSettingsServiceNameResolver.getDefaultServiceNameList()` projection. This
    /// owner retains resolver state, parses the live secure setting, and validates every normal
    /// configured component through Package's direct `getServiceInfo` fact with both direct-boot
    /// flags. No system_server component vector is accepted.
    fn configured_user_service_names_with_resolver(
        &self,
        resolver: &CredentialServiceNameResolverState,
        user_id: i32,
    ) -> Result<Vec<String>, String> {
        match Self::resolver_selection_locked(resolver, user_id) {
            CredentialResolverSelection::Temporary(names) => Ok(names),
            CredentialResolverSelection::DefaultDisabled => Ok(Vec::new()),
            CredentialResolverSelection::SecureSetting => {
                let mut names = Vec::new();
                for component in self.read_enabled_provider_components(user_id)? {
                    if !is_valid_component(&component) {
                        continue;
                    }
                    match self
                        .environment
                        .credential_provider_service_exists(user_id, &component)
                    {
                        Ok(true) => names.push(component),
                        Ok(false) => {}
                        // ServiceNameBaseResolver catches one Package lookup exception around
                        // this loop and returns entries already validated before it. Preserve
                        // that partial-list behavior instead of turning a transient Package IPC
                        // failure into a synthetic user-readiness gate.
                        Err(_) => break,
                    }
                }
                Ok(names)
            }
        }
    }

    /// Builds Java's configured-user cache in resolver order and, when needed, its independent
    /// system-provider cache. This is entered only by the real User unlocking edge, the live
    /// Settings observer, or the superclass's eager Package-update cache refresh; it deliberately
    /// does not read primary providers, DevicePolicy, the hybrid resource, or DeviceConfig as a
    /// readiness condition.
    fn construct_provider_caches(
        &self,
        resolver: &CredentialServiceNameResolverState,
        user_id: i32,
        construct_system_cache: bool,
    ) -> Result<(Vec<DiscoveredProvider>, Option<Vec<DiscoveredProvider>>), String> {
        let configured_names =
            self.configured_user_service_names_with_resolver(resolver, user_id)?;
        let discovered = self.valid_providers(user_id, false, false)?;
        let by_component: BTreeMap<_, _> = discovered
            .iter()
            .map(|provider| (provider.info.componentName.clone(), provider.clone()))
            .collect();
        // `newServiceListLocked()` iterates the resolver list, not Package discovery order.
        // Repeating a temporary name is intentionally preserved because the base resolver does
        // not de-duplicate its temporary array.
        let user_services = configured_names
            .into_iter()
            .filter_map(|component| by_component.get(&component).cloned())
            .collect();
        let system_services = construct_system_cache.then(|| {
            discovered
                .into_iter()
                .filter(|provider| provider.info.systemProvider)
                .collect()
        });
        Ok((user_services, system_services))
    }

    /// `updateCachedServiceListMultiModeLocked()` under the already-held Credential master lock.
    /// It replaces only the configured-user list. The independent system list is constructed only
    /// when absent/empty, matching CredentialManagerService's `getOrConstructSystemServiceList`.
    fn refresh_configured_user_cache_locked(
        &self,
        state: &mut AuthorityState,
        user_id: i32,
    ) -> Result<(), String> {
        let construct_system_cache = state
            .system_provider_services
            .get(&user_id)
            .map(|services| services.is_empty())
            .unwrap_or(true);
        let (user_services, system_services) =
            self.construct_provider_caches(&state.resolver, user_id, construct_system_cache)?;
        state.user_provider_services.insert(user_id, user_services);
        if let Some(system_services) = system_services {
            let cached = state.system_provider_services.entry(user_id).or_default();
            if cached.is_empty() {
                *cached = system_services;
            }
        }
        Ok(())
    }

    /// The `AbstractMasterSystemService.onServiceNameChanged()` callback while the resolver's
    /// state transition is still protected by its lock.  Native uses the same owner lock for the
    /// resolver and the cached-service projection, so do not route this through the asynchronous
    /// Settings-observer entry point: `setTemporaryServices()` and
    /// `resetTemporaryService()` synchronously invoke their callback before releasing the
    /// resolver lock.
    ///
    /// Credential only has a cache after User's actual unlocking restoration.  A temporary
    /// management callback for a stopped/not-yet-restored user therefore records its resolver
    /// state but does not manufacture a service cache; the later unlocking edge reads that live
    /// resolver state.
    fn on_service_name_changed_locked(
        &self,
        state: &mut AuthorityState,
        user_id: i32,
    ) -> Result<(), String> {
        if !state.ready_users.contains(&user_id) {
            return Ok(());
        }
        self.refresh_configured_user_cache_locked(state, user_id)
    }

    fn active_configured_package_locked(state: &AuthorityState, user_id: i32) -> Option<String> {
        state
            .user_provider_services
            .get(&user_id)
            .and_then(|services| services.first())
            .and_then(|service| component_package(&service.info.componentName))
            .map(str::to_owned)
    }

    /// `AbstractMasterSystemService.handlePackageUpdateLocked()`. Its visitor walks the master
    /// configured-user cache for every cached user, not a host-supplied component list and not
    /// CredentialManagerService's separate system-provider cache. A failed Package reload leaves
    /// the existing cached provider info intact, like CredentialManagerServiceImpl's caught
    /// `NameNotFoundException`.
    fn refresh_cached_provider_infos_for_package_locked(
        &self,
        state: &mut AuthorityState,
        package_name: &str,
    ) {
        let user_ids: Vec<_> = state.user_provider_services.keys().copied().collect();
        for user_id in user_ids {
            let Ok(discovered) = self.valid_providers(user_id, false, false) else {
                continue;
            };
            let by_component: BTreeMap<_, _> = discovered
                .into_iter()
                .map(|provider| (provider.info.componentName.clone(), provider))
                .collect();
            let Some(services) = state.user_provider_services.get_mut(&user_id) else {
                continue;
            };
            for service in services {
                if component_package(&service.info.componentName) == Some(package_name) {
                    if let Some(reloaded) = by_component.get(&service.info.componentName) {
                        *service = reloaded.clone();
                    }
                }
            }
        }
    }

    /// `SettingsObserver.onChange()` for `CREDENTIAL_SERVICE` and `USER_SETUP_COMPLETE`. It is
    /// a cache refresh, not a user restore: absent/stopped users remain absent. The complete
    /// refresh, including its live Settings/Package reads, runs under the Credential owner lock.
    pub(crate) fn on_credential_settings_changed(&self, user_id: i32) -> Result<(), String> {
        if user_id < 0 {
            return Ok(());
        }
        let mut state = self.state();
        self.on_service_name_changed_locked(&mut state, user_id)
    }

    /// API-34 `ServiceNameBaseResolver.setTemporaryServices()` state transition. Credential's
    /// Java `AbstractMasterSystemService` management hooks are not overridden, so no API-34
    /// Credential Binder or shell path calls this directly; retaining the exact resolver state
    /// here prevents a host-side precomputed replacement should that inherited control path be
    /// composed later. Its caller must already have passed the original SystemService management
    /// permission/maximum-duration checks.
    #[allow(dead_code)]
    pub(crate) fn set_temporary_provider_components(
        self: &Arc<Self>,
        user_id: i32,
        component_names: &[String],
        duration_millis: i64,
    ) -> Result<(), String> {
        if user_id < 0 {
            return Err(format!(
                "invalid Credential temporary-service user {user_id}"
            ));
        }
        // Handler.sendEmptyMessageDelayed() treats a negative delay as immediately due; retain
        // that behavior without introducing a separate timer implementation.
        let delay_millis = duration_millis.max(0) as u64;
        let expiration = elapsed_realtime_millis().saturating_add(delay_millis);
        // Keep the resolver mutation, message replacement, and per-component callback under
        // one Credential owner lock, matching ServiceNameBaseResolver's synchronized block.
        let mut state = self.state();
        let (old_token, handler_user, generation) = {
            let resolver = &mut state.resolver;
            resolver
                .temporary_service_names
                .insert(user_id, component_names.to_vec());
            let handler_user = match resolver.temporary_handler_user {
                Some(first_user) => first_user,
                None => {
                    // This intentionally captures the first user forever until reset. Do not
                    // make it per-user: API-34's one Handler closure has this observable shape.
                    resolver.temporary_handler_user = Some(user_id);
                    user_id
                }
            };
            let old_token = resolver.temporary_message_token.take();
            resolver.temporary_generation = resolver.temporary_generation.wrapping_add(1);
            resolver.temporary_service_expiration = Some(expiration);
            (old_token, handler_user, resolver.temporary_generation)
        };
        // `ServiceNameBaseResolver` removes and posts the one Handler message while holding its
        // resolver lock.  The injected queue is the existing asynchronous process-main Handler
        // and is required never to run a post inline, so the owner lock remains held here without
        // creating a secondary synchronization point.
        if let Some(token) = old_token {
            self.scheduler.cancel(token);
        }
        let weak: Weak<CredentialAuthority> = Arc::downgrade(self);
        let token = match self.scheduler.schedule(
            delay_millis,
            Box::new(move || {
                if let Some(authority) = weak.upgrade() {
                    authority.on_temporary_provider_timeout(handler_user, generation);
                }
            }),
        ) {
            Ok(token) => token,
            Err(error) => {
                if state.resolver.temporary_generation == generation
                    && state.resolver.temporary_handler_user == Some(handler_user)
                {
                    // Android's Handler cannot fail to enqueue. If the injected real Looper
                    // rejects a message, fail closed rather than leave a temporary override with
                    // no expiry or manufacture a private fallback timer.
                    state.resolver.temporary_service_names.remove(&user_id);
                    state.resolver.temporary_handler_user = None;
                    state.resolver.temporary_message_token = None;
                    state.resolver.temporary_service_expiration = None;
                    state.resolver.temporary_generation =
                        state.resolver.temporary_generation.wrapping_add(1);
                }
                return Err(format!(
                    "Credential temporary-service Handler enqueue failed: {error}"
                ));
            }
        };
        if state.resolver.temporary_generation != generation
            || state.resolver.temporary_handler_user != Some(handler_user)
        {
            self.scheduler.cancel(token);
            return Ok(());
        }
        state.resolver.temporary_message_token = Some(token);
        // ServiceNameBaseResolver invokes the callback once per array element. The default
        // AbstractMasterSystemService callback is invoked under the resolver lock once for each
        // element; notably, an empty temporary array performs no cache refresh.
        for _ in component_names {
            self.on_service_name_changed_locked(&mut state, user_id)?;
        }
        Ok(())
    }

    /// One shared async-main-Looper `MSG_RESET_TEMPORARY_SERVICE` callback. Its user is the user
    /// captured when the Handler was first created, rather than the user from the most recent
    /// `setTemporaryServices()` call.
    fn on_temporary_provider_timeout(&self, handler_user: i32, generation: u64) {
        let mut state = self.state();
        if state.resolver.temporary_generation != generation
            || state.resolver.temporary_handler_user != Some(handler_user)
            || state.resolver.temporary_service_expiration.is_none()
        {
            return;
        }
        // This is `resetTemporaryService(handler_user)` from the Handler's captured first-user
        // closure.  It intentionally does not reset a later user's temporary map entry.
        state.resolver.temporary_service_names.remove(&handler_user);
        state.resolver.temporary_message_token = None;
        state.resolver.temporary_handler_user = None;
        state.resolver.temporary_service_expiration = None;
        state.resolver.temporary_generation = state.resolver.temporary_generation.wrapping_add(1);
        // Handler callbacks have no synchronous caller to receive an I/O error.  Preserve the
        // resolver transition and leave a failed live refresh to the next lifecycle/settings edge.
        let _ = self.on_service_name_changed_locked(&mut state, handler_user);
    }

    /// API-34 `ServiceNameBaseResolver.resetTemporaryService()`. Reset always removes the one
    /// shared message/Handler and refreshes the requested user's cache, even when another user's
    /// temporary map entry remains due to the original single-handler topology.
    #[allow(dead_code)]
    pub(crate) fn reset_temporary_provider_components(&self, user_id: i32) -> Result<(), String> {
        let mut state = self.state();
        state.resolver.temporary_service_names.remove(&user_id);
        let token = state.resolver.temporary_message_token.take();
        state.resolver.temporary_handler_user = None;
        state.resolver.temporary_service_expiration = None;
        state.resolver.temporary_generation = state.resolver.temporary_generation.wrapping_add(1);
        if let Some(token) = token {
            self.scheduler.cancel(token);
        }
        // `resetTemporaryService()` sends exactly one `(null, false)` resolver callback under
        // the resolver lock, even if the requested user had no temporary entry.
        self.on_service_name_changed_locked(&mut state, user_id)
    }

    /// API-34 `ServiceNameBaseResolver.setDefaultServiceEnabled()` state transition. As with the
    /// temporary controls, CredentialManagerService does not expose this inherited management
    /// hook in API 34; it remains owner-local rather than becoming a host policy/cache input.
    #[allow(dead_code)]
    pub(crate) fn set_default_provider_service_enabled(
        &self,
        user_id: i32,
        enabled: bool,
    ) -> Result<bool, String> {
        let changed = {
            let mut state = self.state();
            let currently_enabled = !state.resolver.default_services_disabled.contains(&user_id);
            if currently_enabled == enabled {
                false
            } else {
                if enabled {
                    state.resolver.default_services_disabled.remove(&user_id);
                } else {
                    state.resolver.default_services_disabled.insert(user_id);
                }
                true
            }
        };
        // Unlike temporary-name changes, ServiceNameBaseResolver does not invoke its callback
        // from setDefaultServiceEnabled().  Do not synthesize a cache refresh here.
        Ok(changed)
    }

    #[allow(dead_code)]
    pub(crate) fn is_default_provider_service_enabled(&self, user_id: i32) -> bool {
        !self
            .state()
            .resolver
            .default_services_disabled
            .contains(&user_id)
    }

    fn ensure_user_ready(&self, user_id: i32) -> Result<(), String> {
        if self.state().ready_users.contains(&user_id) {
            Ok(())
        } else {
            Err(format!(
                "Credential state for user {user_id} is not restored; refusing request"
            ))
        }
    }

    /// Commits a request only while its User-owned state remains restored. The first readiness
    /// check at Binder entry is intentionally not sufficient: Package/User stop can run while
    /// provider discovery is in progress. Keeping this check and insertion under the same owner
    /// lock prevents a stopped user from gaining a session that its lifecycle callback never
    /// observes and therefore cannot release.
    fn commit_session(&self, session: RequestSession) -> Result<(), String> {
        let user_id = session.user_id;
        let mut state = self.state();
        if !state.ready_users.contains(&user_id) {
            return Err(format!(
                "Credential state for user {user_id} was stopped before request startup"
            ));
        }
        state.sessions.insert(session.id, session);
        Ok(())
    }

    /// The Binder transport uses this immediately after registering the client death recipient.
    /// A user stop can remove a just-created request between authority construction and transport
    /// installation; in that case no client or provider resource may be retained.
    pub(crate) fn has_session(&self, session_id: u64) -> bool {
        self.state().sessions.contains_key(&session_id)
    }

    fn enforce_calling_package(
        &self,
        calling_uid: i32,
        user_id: i32,
        package_name: &str,
    ) -> Result<(), String> {
        let package_uid = self
            .environment
            .package_uid(package_name, user_id)
            .map_err(|error| {
                format!("calling package lookup failed for {package_name}: {error}")
            })?;
        if package_uid != calling_uid {
            return Err(format!(
                "{package_name} does not belong to uid {calling_uid}"
            ));
        }
        Ok(())
    }

    fn has_permission(&self, uid: i32, pid: i32, permission: &str) -> Result<bool, String> {
        self.environment.has_permission(uid, pid, permission)
    }

    fn resolve_incoming_user(
        &self,
        calling_pid: i32,
        calling_uid: i32,
        requested_user_id: i32,
        operation: &str,
    ) -> Result<i32, String> {
        self.environment
            .resolve_incoming_user(calling_pid, calling_uid, requested_user_id, operation)
            // `handleIncomingUser()` is an identity boundary, not a recoverable settings error.
            // Preserve that distinction through the folded Native transport so a denied cross-user
            // request cannot turn into an ordinary owner-state failure.
            .map_err(|error| format!("incoming user resolution failed for {operation}: {error}"))
    }

    fn validate_request(
        &self,
        request: &NativeCredentialRequest,
        calling_uid: i32,
        calling_pid: i32,
    ) -> Result<(bool, bool), String> {
        if !matches!(
            request.operation,
            OPERATION_GET | OPERATION_PREPARE_GET | OPERATION_CREATE | OPERATION_CLEAR
        ) {
            return Err("invalid Credential operation".to_owned());
        }
        if matches!(request.operation, OPERATION_GET | OPERATION_PREPARE_GET)
            && request.options.is_empty()
        {
            return Err("get request must contain at least one credential option".to_owned());
        }
        match request.operation {
            OPERATION_GET | OPERATION_PREPARE_GET => {
                for option in &request.options {
                    if !option.queryId.is_empty() {
                        return Err(
                            "invalid credential option: query id is owner-generated".to_owned()
                        );
                    }
                    if option.r#type.is_empty() {
                        return Err("invalid credential option: type must not be empty".to_owned());
                    }
                    if option
                        .allowedProviders
                        .iter()
                        .any(|component| !is_valid_component(component))
                    {
                        return Err("invalid credential option: invalid provider".to_owned());
                    }
                }
            }
            OPERATION_CREATE => {
                if request.r#type.is_empty() {
                    return Err("invalid create request: type must not be empty".to_owned());
                }
                if !request.options.is_empty() {
                    return Err("invalid create request: contains credential options".to_owned());
                }
            }
            OPERATION_CLEAR => {
                if request.origin.is_some() {
                    return Err("invalid clear request: contains an origin".to_owned());
                }
                if !request.options.is_empty() || !request.r#type.is_empty() {
                    return Err("invalid clear request: contains get/create fields".to_owned());
                }
            }
            _ => unreachable!(),
        }
        if request.origin.is_some()
            && !self.has_permission(calling_uid, calling_pid, PERMISSION_SET_ORIGIN)?
        {
            return Err(format!("missing permission {PERMISSION_SET_ORIGIN}"));
        }
        let has_allowed = matches!(request.operation, OPERATION_GET | OPERATION_PREPARE_GET)
            && request
                .options
                .iter()
                .any(|option| !option.allowedProviders.is_empty());
        let can_set_allowed =
            self.has_permission(calling_uid, calling_pid, PERMISSION_SET_ALLOWED_PROVIDERS)?;
        if has_allowed && !can_set_allowed {
            return Err(format!(
                "missing permission {PERMISSION_SET_ALLOWED_PROVIDERS}"
            ));
        }
        let can_query = if request.operation == OPERATION_PREPARE_GET {
            self.has_permission(calling_uid, calling_pid, PERMISSION_QUERY_CANDIDATES)?
        } else {
            false
        };
        Ok((can_set_allowed, can_query))
    }

    fn normalize_descriptions(
        descriptions: &[NativeCredentialDescription],
    ) -> Result<BTreeMap<CredentialDescriptionKey, NativeCredentialDescription>, String> {
        let mut normalized = BTreeMap::new();
        for description in descriptions {
            if description.r#type.is_empty() {
                return Err("credential description type must not be empty".to_owned());
            }
            // Public CredentialDescription construction enforces this before Java Binder. The
            // owner-specific Native parcelable must enforce the same boundary explicitly.
            if description.credentialEntries.len() > MAX_ALLOWED_ENTRIES_PER_DESCRIPTION {
                return Err("credential description contains more than 16 entries".to_owned());
            }
            if description
                .credentialEntries
                .iter()
                .any(|entry| entry.credentialType.as_deref() != Some(description.r#type.as_str()))
            {
                return Err(
                    "credential description entries must have the description credential type"
                        .to_owned(),
                );
            }
            let key = CredentialDescriptionKey {
                credential_type: description.r#type.clone(),
                supported_element_keys: description.supportedElementKeys.iter().cloned().collect(),
            };
            // RegisterCredentialDescriptionRequest exposes a Set, so duplicate type/key pairs
            // are collapsed before CredentialDescriptionRegistry sees them.
            let mut description = description.clone();
            for entry in &mut description.credentialEntries {
                entry.entryId.clear();
                entry.optionId = None;
                entry.completeOptions.clear();
            }
            normalized.entry(key).or_insert(description);
        }
        Ok(normalized)
    }

    pub fn begin_session(
        &self,
        request: &NativeCredentialRequest,
        calling_package: &str,
        calling_uid: i32,
        calling_pid: i32,
    ) -> Result<BeginSessionResult, String> {
        if !matches!(
            request.operation,
            OPERATION_GET | OPERATION_PREPARE_GET | OPERATION_CREATE | OPERATION_CLEAR
        ) {
            return Err("invalid Credential operation".to_owned());
        }
        let user_id = calling_uid.div_euclid(100_000);
        self.ensure_user_ready(user_id)?;
        // The Java Binder methods have intentionally different validation order. Prepare-get
        // and create enforce privileged request fields before package ownership; get and clear
        // first establish the calling package. Preserve that externally visible error ordering.
        let (can_set_allowed, can_query) =
            if matches!(request.operation, OPERATION_PREPARE_GET | OPERATION_CREATE) {
                let permissions = self.validate_request(request, calling_uid, calling_pid)?;
                self.enforce_calling_package(calling_uid, user_id, calling_package)?;
                permissions
            } else {
                self.enforce_calling_package(calling_uid, user_id, calling_package)?;
                self.validate_request(request, calling_uid, calling_pid)?
            };
        let calling_app_info = self.environment.calling_app_info(
            calling_package,
            user_id,
            request.origin.as_deref(),
        )?;
        let enabled: BTreeSet<_> = self
            .read_enabled_provider_components(user_id)?
            .into_iter()
            .filter(|component| is_valid_component(component))
            .collect();
        let primary: BTreeSet<_> = self
            .read_primary_provider_components(user_id)?
            .into_iter()
            .collect();
        // Execution follows CredentialManagerService's active configured-user plus system-service
        // lists, after `runForUser()` has cleared the incoming Binder identity. Selector
        // disabled-provider data is separately produced by CredentialProviderInfoFactory and
        // therefore applies DevicePolicy package filtering.
        let discovered = self.configured_execution_providers_as_system(user_id)?;
        let selector_discovered = self.valid_providers(user_id, false, true)?;
        let hybrid_service = self.environment.hybrid_service_component()?;
        let disabled: BTreeSet<_> = selector_discovered
            .iter()
            .filter(|provider| {
                !provider.info.systemProvider && !enabled.contains(&provider.info.componentName)
            })
            .map(|provider| provider.info.componentName.clone())
            .collect();
        let id = self.next_session_id.fetch_add(1, Ordering::Relaxed);
        if id == 0 || id > i64::MAX as u64 {
            return Err("Credential session id exhausted".to_owned());
        }

        let mut session = RequestSession {
            id,
            operation: request.operation,
            user_id,
            calling_package: calling_package.to_owned(),
            calling_app_info,
            request: request.clone(),
            enabled_providers: enabled,
            disabled_providers: disabled,
            primary_providers: primary,
            caller_can_set_allowed_providers: can_set_allowed,
            caller_can_query_candidates: can_query,
            providers: BTreeMap::new(),
            ui_active: false,
        };
        let mut calls = Vec::new();

        if matches!(request.operation, OPERATION_GET | OPERATION_PREPARE_GET) {
            self.add_registry_sessions(&mut session);
        }

        for provider in discovered {
            let (provider_request, query_options) =
                match build_provider_request(&self.next_entry_id, id, &session, &provider.info) {
                    Some(request) => request,
                    None => continue,
                };
            let component = provider.info.componentName.clone();
            let provider_uid = provider.info.uid;
            let remote_entries_allowed = provider.is_system_application
                && provider.has_remote_credentials_permission
                && hybrid_service.as_deref() == Some(component.as_str());
            session
                .providers
                .entry(component.clone())
                .or_insert(ProviderSession {
                    status: ProviderStatus::Pending,
                    entries: Vec::new(),
                    responded_successfully: false,
                    remote_entries_allowed,
                    is_registry: false,
                    query_options,
                });
            calls.push(ProviderCall {
                component_name: component,
                provider_uid,
                user_id,
                request: provider_request,
            });
        }

        let action = if session.providers.is_empty() {
            empty_action(request.operation, can_query)
        } else if session
            .providers
            .values()
            .all(|provider| provider.status != ProviderStatus::Pending)
        {
            self.evaluate_session(&mut session)
        } else {
            SessionAction::None
        };
        if action.is_terminal() {
            // A user-stop racing a no-provider fast path must fail closed rather than deliver a
            // callback from an authority whose User/Package state was already released.
            self.ensure_user_ready(user_id)?;
            return Ok(BeginSessionResult {
                session_id: id,
                provider_calls: calls,
                action,
            });
        }
        self.commit_session(session)?;
        Ok(BeginSessionResult {
            session_id: id,
            provider_calls: calls,
            action,
        })
    }

    fn add_registry_sessions(&self, session: &mut RequestSession) {
        let state = self.state();
        let Some(registry) = state.registries.get(&session.user_id) else { return };
        let mut registry_session_index = 0_u64;
        for option in &session.request.options {
            // A missing bundle key is a remote-provider option. An explicitly empty key set is
            // still a registry query and matches every registered description.
            if !option.hasSupportedElementKeys {
                continue;
            }
            let requested: BTreeSet<_> = option.supportedElementKeys.iter().cloned().collect();
            for (package, descriptions) in &registry.by_package {
                let mut matching_entries = Vec::new();
                let mut matching_description_count = 0_usize;
                for description in descriptions.values() {
                    let registered: BTreeSet<_> =
                        description.supportedElementKeys.iter().cloned().collect();
                    if registered.is_superset(&requested) {
                        matching_description_count = matching_description_count.saturating_add(1);
                        matching_entries.extend(description.credentialEntries.clone());
                    }
                }
                // CredentialManagerService first materializes one FilterResult per matching
                // description, then creates a ProviderRegistryGetSession per
                // (CredentialOption, FilterResult). Each such session queries the package again
                // and therefore contains every matching entry for that package. Preserve both
                // the separate sessions and that deliberately duplicated entry projection.
                for _ in 0..matching_description_count {
                    let mut entries = matching_entries.clone();
                    for entry in &mut entries {
                        entry.completeOptions = vec![option.clone()];
                    }
                    registry_session_index = registry_session_index.saturating_add(1);
                    let component = format!(
                        "{package}/.CredentialDescriptionRegistry-{}-{registry_session_index}",
                        session.id
                    );
                    normalize_entry_ids(&self.next_entry_id, &component, &mut entries);
                    session.providers.insert(
                        component.clone(),
                        ProviderSession {
                            status: ProviderStatus::EntriesReceived,
                            entries,
                            responded_successfully: true,
                            remote_entries_allowed: false,
                            is_registry: true,
                            query_options: BTreeMap::new(),
                        },
                    );
                }
            }
        }
    }

    /// Returns the same configured-user plus system-provider cache as
    /// `CredentialManagerService.getCredentialProviderServicesLocked()`. The configured-user
    /// list is this owner's restored `mServicesCacheList` projection, built from its resolver;
    /// it is not re-supplied by system_server or read from a raw Settings vector per request.
    fn configured_execution_providers(
        &self,
        user_id: i32,
    ) -> Result<Vec<DiscoveredProvider>, String> {
        let mut state = self.state();
        let user_services = state
            .user_provider_services
            .get(&user_id)
            .cloned()
            .ok_or_else(|| {
                format!("Credential configured service cache for user {user_id} is not restored")
            })?;
        // `getCredentialProviderServicesLocked()` calls
        // getOrConstructSystemServiceListLock() while holding the same master lock. Empty system
        // lists are retried on each access; non-empty lists remain cached across user stop and
        // Settings refreshes.
        let system_services = match state.system_provider_services.get(&user_id) {
            Some(services) if !services.is_empty() => services.clone(),
            _ => {
                let services: Vec<_> = self
                    .valid_providers(user_id, false, false)?
                    .into_iter()
                    .filter(|provider| provider.info.systemProvider)
                    .collect();
                if !state.ready_users.contains(&user_id) {
                    return Err(format!(
                        "Credential state for user {user_id} was stopped before system-cache construction"
                    ));
                }
                let cached = state.system_provider_services.entry(user_id).or_default();
                if cached.is_empty() {
                    *cached = services;
                }
                cached.clone()
            }
        };
        let mut services = user_services;
        services.extend(system_services);
        Ok(services)
    }

    /// `runForUser()` clears Binder identity around both resolver/cache construction and the
    /// subsequent provider iteration. Keep that boundary precise; direct listing, package
    /// lifecycle, and `isEnabledCredentialProviderService` call the non-clearing helper above.
    fn configured_execution_providers_as_system(
        &self,
        user_id: i32,
    ) -> Result<Vec<DiscoveredProvider>, String> {
        let _identity = BinderCallingIdentity::clear();
        self.configured_execution_providers(user_id)
    }

    fn valid_providers(
        &self,
        user_id: i32,
        include_test: bool,
        apply_device_policy: bool,
    ) -> Result<Vec<DiscoveredProvider>, String> {
        // The caller selects the explicit AOSP identity boundary. This helper is also used by
        // direct `getCredentialProviderServices` / selector paths, where API-34 does not wrap
        // Package or DevicePolicy discovery in `Binder.clearCallingIdentity()`.
        let mut by_component = BTreeMap::new();
        for provider in self.environment.discover_providers(user_id, include_test)? {
            if !is_valid_component(&provider.info.componentName)
                || provider.info.packageName.is_empty()
                || component_package(&provider.info.componentName)
                    != Some(provider.info.packageName.as_str())
                || !provider.requires_bind_credential_provider_permission
            {
                continue;
            }
            if provider.info.systemProvider {
                if include_test {
                    if !provider.has_test_system_provider_metadata {
                        continue;
                    }
                } else if !provider.is_system_application
                    || !provider.has_default_enabled_provider_permission
                {
                    continue;
                }
            }
            if apply_device_policy
                && !self.environment.is_provider_allowed_by_policy(
                    user_id,
                    &provider.info.packageName,
                    provider.info.systemProvider,
                )?
            {
                continue;
            }
            by_component.insert(provider.info.componentName.clone(), provider);
        }
        Ok(by_component.into_values().collect())
    }

    fn normalize_provider_entries(
        &self,
        component: &str,
        remote_entries_allowed: bool,
        operation: i32,
        query_options: &BTreeMap<String, NativeCredentialOption>,
        entries: &[NativeCredentialEntry],
    ) -> Vec<NativeCredentialEntry> {
        let mut normalized: Vec<_> = entries
            .iter()
            .filter(|entry| match operation {
                OPERATION_GET | OPERATION_PREPARE_GET => matches!(
                    entry.entryType.as_str(),
                    ENTRY_TYPE_CREDENTIAL
                        | ENTRY_TYPE_ACTION
                        | ENTRY_TYPE_AUTHENTICATION
                        | ENTRY_TYPE_REMOTE
                ),
                OPERATION_CREATE => {
                    matches!(
                        entry.entryType.as_str(),
                        ENTRY_TYPE_SAVE | ENTRY_TYPE_REMOTE
                    )
                }
                _ => false,
            })
            .filter(|entry| entry.entryType != ENTRY_TYPE_REMOTE || remote_entries_allowed)
            .filter(|entry| {
                operation == OPERATION_CREATE
                    || entry.entryType != ENTRY_TYPE_CREDENTIAL
                    || entry
                        .optionId
                        .as_ref()
                        .map(|id| query_options.contains_key(id))
                        .unwrap_or(false)
            })
            .cloned()
            .collect();
        for entry in &mut normalized {
            // Provider responses never author final request data. API-34 reconstructs it from
            // the server-side BeginGet option-id map when creating each fill-in Intent.
            entry.completeOptions = if matches!(operation, OPERATION_GET | OPERATION_PREPARE_GET) {
                if entry.entryType == ENTRY_TYPE_CREDENTIAL {
                    entry
                        .optionId
                        .as_ref()
                        .and_then(|id| query_options.get(id))
                        .cloned()
                        .into_iter()
                        .collect()
                } else {
                    query_options.values().cloned().collect()
                }
            } else {
                Vec::new()
            };
            if entry.entryType == ENTRY_TYPE_AUTHENTICATION {
                entry.authenticationStatus = AUTHENTICATION_STATUS_LOCKED;
            }
        }
        normalize_entry_ids(&self.next_entry_id, component, &mut normalized);
        normalized
    }

    pub fn provider_response(
        &self,
        session_id: u64,
        component: &str,
        response: &NativeCredentialProviderResponse,
    ) -> SessionAction {
        let mut state = self.state();
        let Some(session) = state.sessions.get_mut(&session_id) else { return SessionAction::None };
        let Some(provider) = session.providers.get_mut(component) else { return SessionAction::None };
        if provider.status != ProviderStatus::Pending {
            return SessionAction::None;
        }
        if let Some(error_type) = &response.errorType {
            provider.status = ProviderStatus::Canceled;
            provider.responded_successfully = false;
            if session.operation != OPERATION_CLEAR && !error_type.is_empty() {
                // Query-phase provider errors are aggregated; another provider can still win.
            }
        } else if session.operation == OPERATION_CLEAR {
            provider.status = ProviderStatus::Complete;
            provider.responded_successfully = true;
        } else if response.entries.is_empty() {
            provider.status = ProviderStatus::Empty;
            provider.responded_successfully = true;
        } else {
            provider.entries = self.normalize_provider_entries(
                component,
                provider.remote_entries_allowed,
                session.operation,
                &provider.query_options,
                &response.entries,
            );
            provider.status = if provider.entries.is_empty() {
                ProviderStatus::Empty
            } else {
                ProviderStatus::EntriesReceived
            };
            provider.responded_successfully = true;
        }
        if session
            .providers
            .values()
            .any(|provider| provider.status == ProviderStatus::Pending)
        {
            return SessionAction::None;
        }
        let action = self.evaluate_session(session);
        if action.is_terminal() {
            state.sessions.remove(&session_id);
        }
        action
    }

    pub fn provider_failed(
        &self,
        session_id: u64,
        component: &str,
        service_died: bool,
    ) -> SessionAction {
        let mut state = self.state();
        let Some(session) = state.sessions.get_mut(&session_id) else { return SessionAction::None };
        let Some(provider) = session.providers.get_mut(component) else { return SessionAction::None };
        if provider.status != ProviderStatus::Pending {
            return SessionAction::None;
        }
        provider.status = if service_died {
            ProviderStatus::ServiceDead
        } else {
            ProviderStatus::Canceled
        };
        if session
            .providers
            .values()
            .any(|provider| provider.status == ProviderStatus::Pending)
        {
            return SessionAction::None;
        }
        let action = self.evaluate_session(session);
        if action.is_terminal() {
            state.sessions.remove(&session_id);
        }
        action
    }

    fn evaluate_session(&self, session: &mut RequestSession) -> SessionAction {
        if session.operation == OPERATION_CLEAR {
            return if session
                .providers
                .values()
                .any(|provider| provider.responded_successfully)
            {
                SessionAction::Success
            } else {
                SessionAction::Error {
                    error_type: ERROR_CLEAR_UNKNOWN.to_owned(),
                    message: "All providers failed".to_owned(),
                }
            };
        }
        let entries = session_entries(session);
        // A registry match creates a ProviderRegistryGetSession even when its registered
        // description has no CredentialEntry values. That provider is still UI-invoking in
        // API 34, so retain the selector/prepare callback rather than collapsing it into the
        // no-credential fast path.
        let registry_ui_ready = session.providers.values().any(|provider| {
            provider.is_registry && provider.status == ProviderStatus::EntriesReceived
        });
        if session.operation == OPERATION_PREPARE_GET {
            let mut types = BTreeSet::new();
            let mut has_auth = false;
            let mut has_remote = false;
            for entry in &entries {
                if let Some(value) = &entry.credentialType {
                    types.insert(value.clone());
                }
                has_auth |= entry.entryType == ENTRY_TYPE_AUTHENTICATION;
                has_remote |= entry.entryType == ENTRY_TYPE_REMOTE;
            }
            let ui = if entries.is_empty() && !registry_ui_ready {
                None
            } else {
                Some(self.ui_request(session, entries))
            };
            return SessionAction::Prepare {
                response: NativePrepareGetResponse {
                    hasQueryCandidatePermission: session.caller_can_query_candidates,
                    credentialResultTypes: session
                        .caller_can_query_candidates
                        .then(|| types.into_iter().map(Some).collect()),
                    hasAuthenticationResults: session.caller_can_query_candidates && has_auth,
                    hasRemoteResults: session.caller_can_query_candidates && has_remote,
                    pendingIntent: None,
                },
                ui_request: ui,
            };
        }
        if entries.is_empty() && !registry_ui_ready {
            return SessionAction::Error {
                error_type: if session.operation == OPERATION_CREATE {
                    ERROR_NO_CREATE_OPTIONS.to_owned()
                } else {
                    ERROR_NO_CREDENTIAL.to_owned()
                },
                message: if session.operation == OPERATION_CREATE {
                    "No create options available.".to_owned()
                } else {
                    "No credentials available.".to_owned()
                },
            };
        }
        session.ui_active = true;
        SessionAction::Ui(self.ui_request(session, entries))
    }

    fn ui_request(
        &self,
        session: &RequestSession,
        entries: Vec<NativeCredentialEntry>,
    ) -> NativeCredentialUiRequest {
        NativeCredentialUiRequest {
            sessionId: session.id as i64,
            operation: session.operation,
            callingPackage: session.calling_package.clone(),
            request: session.request.clone(),
            entries,
            enabledProviders: session.enabled_providers.iter().cloned().collect(),
            disabledProviders: session.disabled_providers.iter().cloned().collect(),
            primaryProviders: session.primary_providers.iter().cloned().collect(),
            callerCanSetAllowedProviders: session.caller_can_set_allowed_providers,
        }
    }

    pub fn ui_selection(
        &self,
        session_id: u64,
        component: &str,
        entry_type: &str,
        entry_id: &str,
        result: &NativeCredentialUiResult,
    ) -> SessionAction {
        let mut state = self.state();
        let Some(session) = state.sessions.get_mut(&session_id) else {
            // The selector ResultReceiver can race cancellation, user stop, or a prior terminal
            // result. API-34 has already dropped the RequestSession in those cases, so the stale
            // capability must not manufacture a second client error callback.
            return SessionAction::None;
        };
        if !session.ui_active && session.operation != OPERATION_PREPARE_GET {
            return SessionAction::None;
        }
        let Some(provider) = session.providers.get(component) else {
            // RequestSession ignores a selector result for an unknown provider id. It does not
            // finish or signal the client because the selector may be returning a stale result.
            return SessionAction::None;
        };
        let is_registry = provider.is_registry;
        let valid = provider
            .entries
            .iter()
            .any(|entry| entry.entryType == entry_type && entry.entryId == entry_id);
        if !valid {
            if is_registry {
                // ProviderRegistryGetSession logs unsupported or unknown entry keys and leaves
                // the request alive; only remote ProviderGet/CreateSession turns them into a
                // client error.
                return SessionAction::None;
            }
            return invalid_selection(session.operation);
        }

        // PendingIntentResultHandler accepts only Activity.RESULT_OK. Any other result besides
        // RESULT_CANCELED is an invalid provider result, not a successful opaque response.
        if result.resultCode == ACTIVITY_RESULT_CANCELED {
            let action = user_canceled(session.operation);
            state.sessions.remove(&session_id);
            return action;
        }
        if result.resultCode != ACTIVITY_RESULT_OK {
            let action = invalid_pending_intent_result(session.operation);
            state.sessions.remove(&session_id);
            return action;
        }
        if let Some(error) = &result.errorType {
            let action = SessionAction::Error {
                error_type: error.clone(),
                message: result.errorMessage.clone().unwrap_or_default(),
            };
            state.sessions.remove(&session_id);
            return action;
        }

        if entry_type == ENTRY_TYPE_AUTHENTICATION {
            let (remote_entries_allowed, operation) = match session.providers.get(component) {
                Some(provider) => (provider.remote_entries_allowed, session.operation),
                None => return invalid_selection(session.operation),
            };
            if let Some(response) = &result.authenticationResponse {
                if let Some(error) = &response.errorType {
                    let action = SessionAction::Error {
                        error_type: error.clone(),
                        message: response.errorMessage.clone().unwrap_or_default(),
                    };
                    state.sessions.remove(&session_id);
                    return action;
                }
                let added = self.normalize_provider_entries(
                    component,
                    remote_entries_allowed,
                    operation,
                    &session
                        .providers
                        .get(component)
                        .map(|provider| provider.query_options.clone())
                        .unwrap_or_default(),
                    &response.entries,
                );
                if !added.is_empty() {
                    if let Some(provider) = session.providers.get_mut(component) {
                        provider.entries.retain(|entry| entry.entryId != entry_id);
                        provider.entries.extend(added);
                    }
                    return SessionAction::Ui(self.ui_request(session, session_entries(session)));
                }
            }

            // An authentication PendingIntent with no additional content does not terminate the
            // request. The selected entry becomes the most-recent empty entry, older empty auth
            // entries are demoted, and the selector is re-issued (or reports no credential if
            // only empty authentication entries remain).
            mark_authentication_entry_empty(session, component, entry_id);
            if only_empty_authentication_entries(session) {
                let action = no_credential_after_authentication(operation);
                state.sessions.remove(&session_id);
                return action;
            }
            return SessionAction::Ui(self.ui_request(session, session_entries(session)));
        }
        if let Some(response) = &result.finalResponse {
            // GetCredentialResponse contains a non-empty Credential type. A
            // CreateCredentialResponse only carries its opaque Bundle, so its folded type field
            // is intentionally empty.
            if session.operation != OPERATION_CREATE && response.r#type.is_empty() {
                let action = invalid_selection(session.operation);
                state.sessions.remove(&session_id);
                return action;
            }
            let action = SessionAction::Response(response.clone());
            state.sessions.remove(&session_id);
            return action;
        }
        if is_registry {
            // A registry credential entry with no final result is only logged by
            // ProviderRegistryGetSession. Keep the request alive for a subsequent selector
            // result, matching the Java implementation.
            return SessionAction::None;
        }
        let action = invalid_selection(session.operation);
        state.sessions.remove(&session_id);
        action
    }

    pub fn set_ui_active(&self, session_id: u64, active: bool) -> bool {
        let mut state = self.state();
        let Some(session) = state.sessions.get_mut(&session_id) else { return false };
        session.ui_active = active;
        true
    }

    pub fn ui_cancellation(&self, session_id: u64, user_cancellation: bool) -> SessionAction {
        let mut state = self.state();
        let Some(session) = state.sessions.remove(&session_id) else { return SessionAction::None };
        if user_cancellation {
            user_canceled(session.operation)
        } else {
            SessionAction::Error {
                error_type: if session.operation == OPERATION_CREATE {
                    ERROR_CREATE_INTERRUPTED.to_owned()
                } else {
                    ERROR_GET_INTERRUPTED.to_owned()
                },
                message: "The UI was interrupted - please try again.".to_owned(),
            }
        }
    }

    pub fn ui_invocation_failure(&self, session_id: u64) -> SessionAction {
        let mut state = self.state();
        let Some(session) = state.sessions.remove(&session_id) else {
            return SessionAction::None;
        };
        SessionAction::Error {
            error_type: if session.operation == OPERATION_CREATE {
                ERROR_NO_CREATE_OPTIONS.to_owned()
            } else {
                ERROR_NO_CREDENTIAL.to_owned()
            },
            message: if session.operation == OPERATION_CREATE {
                "No create options available.".to_owned()
            } else {
                "No credentials available.".to_owned()
            },
        }
    }

    pub fn cancel_session(&self, session_id: u64) -> Option<CanceledSession> {
        self.state()
            .sessions
            .remove(&session_id)
            .map(canceled_session)
    }

    pub fn on_user_stopped(&self, user_id: i32) -> Vec<(u64, CanceledSession)> {
        let mut state = self.state();
        state.ready_users.remove(&user_id);
        // `CredentialManagerService.onUserStopped()` delegates to AbstractMasterSystemService,
        // which removes only mServicesCacheList. Its independent mSystemServicesCacheList is
        // intentionally retained and will be reused (unless empty) on a later unlock.
        state.user_provider_services.remove(&user_id);
        state.updating_package_names.remove(&user_id);
        state.registries.remove(&user_id);
        let session_ids: Vec<_> = state
            .sessions
            .iter()
            .filter_map(|(id, session)| (session.user_id == user_id).then_some(*id))
            .collect();
        // Remove under the same state lock as readiness. A provider completion racing user-stop
        // must observe no request session and therefore cannot produce a client/UI callback after
        // User has released its state. ServiceInner receives the retained cleanup facts below and
        // releases callback, provider, and selector resources outside this lock.
        session_ids
            .into_iter()
            .filter_map(|session_id| {
                state
                    .sessions
                    .remove(&session_id)
                    .map(|session| (session_id, canceled_session(session)))
            })
            .collect()
    }

    /// `PackageMonitor.onPackageUpdateStarted()` for Credential's
    /// `PACKAGE_UPDATE_POLICY_REFRESH_EAGER`. Only the first configured service is the
    /// superclass's active package; when it is updating, remove and immediately reconstruct the
    /// configured-user cache under the existing Credential lock. The system-provider cache is
    /// intentionally not part of this superclass visitor path.
    pub(crate) fn on_package_update_started(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<(), String> {
        let mut state = self.state();
        if Self::active_configured_package_locked(&state, user_id).as_deref() != Some(package_name)
        {
            return Ok(());
        }
        state
            .updating_package_names
            .insert(user_id, package_name.to_owned());
        state.user_provider_services.remove(&user_id);
        // The Java superclass recreates eagerly even while the Package update is in progress.
        // Keep the resulting empty/partial configured cache if Package cannot currently resolve
        // it; `onPackageUpdateFinished()` does not recreate this active service again.
        self.refresh_configured_user_cache_locked(&mut state, user_id)
    }

    /// `PackageMonitor.onPackageUpdateFinished()`. An active package consumes its per-user
    /// update marker and invokes the default no-op `onServicePackageUpdatedLocked`; every other
    /// update runs CredentialManagerServiceImpl.handlePackageUpdateLocked across all cached users.
    pub(crate) fn on_package_update_finished(&self, user_id: i32, package_name: &str) {
        let mut state = self.state();
        if state
            .updating_package_names
            .get(&user_id)
            .map(String::as_str)
            == Some(package_name)
        {
            state.updating_package_names.remove(&user_id);
            return;
        }
        self.refresh_cached_provider_infos_for_package_locked(&mut state, package_name);
    }

    /// `PackageMonitor.onHandleForceStop()` for Credential's default
    /// `PACKAGE_RESTART_POLICY_REFRESH_LAZY`. The Package owner first asks with `doit=false`; a
    /// matching active configured service returns true without mutating cache. On the real pass,
    /// both package-restarted and ordinary force-stop remove that active user cache lazily; a
    /// non-active package is handled as a provider-info refresh across cached users.
    pub(crate) fn on_package_force_stopped(
        &self,
        user_id: i32,
        package_names: &[String],
        doit: bool,
    ) -> bool {
        let mut state = self.state();
        let active_package = Self::active_configured_package_locked(&state, user_id);
        let active_matches = match active_package.as_deref() {
            Some(active) => package_names.iter().any(|package| package == active),
            None => false,
        };
        if !doit {
            return active_matches;
        }
        for package_name in package_names {
            if active_package.as_deref() == Some(package_name.as_str()) {
                state.user_provider_services.remove(&user_id);
            } else {
                self.refresh_cached_provider_infos_for_package_locked(&mut state, package_name);
            }
        }
        false
    }

    pub fn on_package_removed(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<Vec<(u64, String)>, String> {
        let mut state = self.state();
        // API-34 `handlePackageRemovedMultiModeLocked` returns immediately when this user has no
        // cached configured-user list. A package removal for a stopped/non-restored user must
        // therefore not turn into a lifecycle failure or reopen that user's Settings state. The
        // list itself is Credential-owned; Package supplies only the removed package identity.
        if state
            .updating_package_names
            .get(&user_id)
            .map(String::as_str)
            == Some(package_name)
        {
            state.updating_package_names.remove(&user_id);
        }
        let Some(services) = state.user_provider_services.get(&user_id) else {
            return Ok(Vec::new());
        };
        let removed_components: Vec<_> = services
            .iter()
            .filter(|service| component_package(&service.info.componentName) == Some(package_name))
            .map(|service| service.info.componentName.clone())
            .collect();
        if removed_components.is_empty() {
            return Ok(Vec::new());
        }
        // AbstractMasterSystemService holds mLock while processing each cached service. Preserve
        // that per-service order: `removeServiceFromMultiModeSettings()` asks the *active*
        // resolver (including a temporary array), then writes its remainder to secure settings.
        // In particular, do not coalesce this into a raw-setting bulk rewrite.
        for removed_component in &removed_components {
            if let Some(services) = state.user_provider_services.get_mut(&user_id) {
                if let Some(index) = services
                    .iter()
                    .position(|service| service.info.componentName == *removed_component)
                {
                    services.remove(index);
                }
            }
            let configured =
                self.configured_user_service_names_with_resolver(&state.resolver, user_id)?;
            let retained: Vec<_> = configured
                .iter()
                .filter(|component| *component != removed_component)
                .cloned()
                .collect();
            if retained.len() != configured.len() {
                let stored = if retained.is_empty() {
                    self.environment.clear_enabled_providers(user_id)?
                } else {
                    self.environment
                        .write_enabled_providers(user_id, &retained.join(":"))?
                };
                if !stored {
                    return Err(
                        "Failed to remove credential provider from enabled settings".to_owned()
                    );
                }
            }
            if let Some(registry) = state.registries.get_mut(&user_id) {
                // API-34 does not decrement the aggregate counter on package eviction; it is
                // reset when the user session is stopped. Preserve that observable quota behavior.
                registry.by_package.remove(package_name);
            }
        }
        let mut affected = Vec::new();
        for (session_id, session) in &state.sessions {
            if session.user_id != user_id {
                continue;
            }
            for (component, provider) in &session.providers {
                if provider.status == ProviderStatus::Pending
                    && removed_components
                        .iter()
                        .any(|removed| removed == component)
                {
                    affected.push((*session_id, component.clone()));
                }
            }
        }
        Ok(affected)
    }

    pub fn register_descriptions(
        &self,
        user_id: i32,
        package_name: &str,
        descriptions: &[NativeCredentialDescription],
    ) -> Result<(), String> {
        // `CredentialDescriptionRegistry.forUser()` is independent of
        // AbstractMasterSystemService's provider-cache restoration. API-34 allows the registered
        // caller's live user to establish this in-memory registry before a provider cache exists;
        // the real `onUserStopped` edge still clears it.
        let descriptions = Self::normalize_descriptions(descriptions)?;
        let mut state = self.state();
        let registry = state.registries.entry(user_id).or_default();
        // API-34 checks the pre-add counts and then adds the complete request; preserve that
        // observable behavior, including its boundary semantics. The per-package map carries
        // CredentialDescription.equals() identity (type + supported keys), not UI-entry bytes.
        let mut added = 0_usize;
        {
            let current = registry
                .by_package
                .entry(package_name.to_owned())
                .or_default();
            if registry.total_count <= MAX_ALLOWED_CREDENTIAL_DESCRIPTIONS
                && current.len() <= MAX_ALLOWED_DESCRIPTIONS_PER_PROVIDER
            {
                for (key, description) in descriptions {
                    if current.insert(key.clone(), description.clone()).is_none() {
                        added = added.saturating_add(1);
                    }
                }
            }
        }
        registry.total_count = registry.total_count.saturating_add(added);
        Ok(())
    }

    pub fn unregister_descriptions(
        &self,
        user_id: i32,
        package_name: &str,
        descriptions: &[NativeCredentialDescription],
    ) -> Result<(), String> {
        // See `register_descriptions`: this is a registry mutation, not a request through the
        // per-user provider cache.
        let descriptions = Self::normalize_descriptions(descriptions)?;
        let mut state = self.state();
        let Some(registry) = state.registries.get_mut(&user_id) else { return Ok(()) };
        let Some(current) = registry.by_package.get_mut(package_name) else { return Ok(()) };
        let before = current.len();
        for key in descriptions.keys() {
            current.remove(key);
        }
        registry.total_count = registry.total_count.saturating_sub(before - current.len());
        Ok(())
    }

    pub fn set_enabled_providers(
        &self,
        calling_uid: i32,
        calling_pid: i32,
        requested_user_id: i32,
        primary: &[String],
        enabled: &[String],
    ) -> Result<(), String> {
        if !self.has_permission(calling_uid, calling_pid, PERMISSION_WRITE_SECURE_SETTINGS)? {
            return Err("Caller is missing WRITE_SECURE_SETTINGS permission".to_owned());
        }
        let user_id = self.resolve_incoming_user(
            calling_pid,
            calling_uid,
            requested_user_id,
            "setEnabledProviders",
        )?;
        // API-34 persists these Secure settings directly. It does not enter `runForUser()` or
        // require an already-restored Credential service cache, so configuration for a valid but
        // not-yet-unlocked user survives until that user's later unlocking restoration.
        let primary_set: BTreeSet<_> = primary.iter().cloned().collect();
        let mut enabled_set: BTreeSet<_> = enabled.iter().cloned().collect();
        enabled_set.extend(primary_set.iter().cloned());
        // API 34 de-duplicates the enabled union, but stores the primary list exactly as supplied
        // (including its order) in CREDENTIAL_SERVICE_PRIMARY.
        let primary_value = primary.join(":");
        let enabled_ok = self
            .environment
            .write_enabled_providers(user_id, &join_components(&enabled_set))?;
        let primary_ok = self
            .environment
            .write_primary_providers(user_id, &primary_value)?;
        if !enabled_ok || !primary_ok {
            return Err(
                "Failed to store setting containing enabled or primary providers".to_owned(),
            );
        }
        Ok(())
    }

    pub fn list_providers(
        &self,
        calling_uid: i32,
        calling_pid: i32,
        requested_user_id: i32,
        filter: i32,
        include_test: bool,
    ) -> Result<Vec<NativeCredentialProviderInfo>, String> {
        let can_query_all =
            self.has_permission(calling_uid, calling_pid, PERMISSION_QUERY_ALL_PACKAGES)?;
        let can_list = self.has_permission(calling_uid, calling_pid, PERMISSION_LIST_PROVIDERS)?;
        if !can_query_all && !can_list {
            return Err("Caller is missing permission: QUERY_ALL_PACKAGES or LIST_ENABLED_CREDENTIAL_PROVIDERS".to_owned());
        }
        if !matches!(filter, FILTER_ALL | FILTER_SYSTEM | FILTER_USER) {
            return Err("invalid provider filter".to_owned());
        }
        let user_id = self.resolve_incoming_user(
            calling_pid,
            calling_uid,
            requested_user_id,
            "getCredentialProviderServices",
        )?;
        // This public listing calls CredentialProviderInfoFactory directly in API-34; it is not
        // a request through AbstractMasterSystemService's per-user execution cache.
        let enabled: BTreeSet<_> = self
            .read_enabled_provider_components(user_id)?
            .into_iter()
            .collect();
        let primary: BTreeSet<_> = self
            .read_primary_provider_components(user_id)?
            .into_iter()
            .collect();
        Ok(self
            .valid_providers(user_id, include_test, true)?
            .into_iter()
            .filter_map(|provider| {
                if filter == FILTER_SYSTEM && !provider.info.systemProvider {
                    return None;
                }
                if filter == FILTER_USER && provider.info.systemProvider {
                    return None;
                }
                let mut info = provider.info;
                info.enabled = enabled.contains(&info.componentName);
                // API-34 only applies CREDENTIAL_SERVICE_PRIMARY while creating user-provider
                // info. `getAvailableSystemServices()` always builds system-provider info with
                // `isPrimary=false`, even if a stale Settings value names that component.
                info.primary = !info.systemProvider && primary.contains(&info.componentName);
                Some(info)
            })
            .collect())
    }

    pub fn is_enabled_provider(
        &self,
        calling_uid: i32,
        calling_package: &str,
        component: &str,
    ) -> Result<bool, String> {
        let user_id = calling_uid.div_euclid(100_000);
        self.enforce_calling_package(calling_uid, user_id, calling_package)?;
        self.ensure_user_ready(user_id)?;
        let Some((package, _)) = component.split_once('/') else { return Ok(false) };
        if package != calling_package {
            return Ok(false);
        }
        // Java calls `getServiceListForUserLocked()` here, so this check observes the configured
        // user-service cache rather than re-parsing Settings or letting system providers satisfy
        // a user provider's query.
        Ok(self
            .state()
            .user_provider_services
            .get(&user_id)
            .map(|services| {
                services.iter().any(|provider| {
                    !provider.info.systemProvider && provider.info.componentName == component
                })
            })
            .unwrap_or(false))
    }

    pub fn is_service_enabled(&self) -> Result<bool, String> {
        self.environment.credential_service_enabled()
    }
}

fn session_entries(session: &RequestSession) -> Vec<NativeCredentialEntry> {
    session
        .providers
        .values()
        .flat_map(|provider| provider.entries.iter().cloned())
        .collect()
}

fn canceled_session(session: RequestSession) -> CanceledSession {
    CanceledSession {
        user_id: session.user_id,
        calling_package: session.calling_package,
        ui_active: session.ui_active,
    }
}

fn mark_authentication_entry_empty(
    session: &mut RequestSession,
    selected_component: &str,
    selected_entry_id: &str,
) {
    for provider in session.providers.values_mut() {
        for entry in &mut provider.entries {
            if entry.entryType == ENTRY_TYPE_AUTHENTICATION
                && entry.authenticationStatus == AUTHENTICATION_STATUS_EMPTY_MOST_RECENT
            {
                entry.authenticationStatus = AUTHENTICATION_STATUS_EMPTY_LESS_RECENT;
            }
        }
    }
    if let Some(provider) = session.providers.get_mut(selected_component) {
        if let Some(entry) = provider.entries.iter_mut().find(|entry| {
            entry.entryType == ENTRY_TYPE_AUTHENTICATION && entry.entryId == selected_entry_id
        }) {
            entry.authenticationStatus = AUTHENTICATION_STATUS_EMPTY_MOST_RECENT;
        }
    }
}

fn only_empty_authentication_entries(session: &RequestSession) -> bool {
    let mut has_authentication_entry = false;
    for entry in session_entries(session) {
        match entry.entryType.as_str() {
            ENTRY_TYPE_AUTHENTICATION => {
                has_authentication_entry = true;
                if !matches!(
                    entry.authenticationStatus,
                    AUTHENTICATION_STATUS_EMPTY_MOST_RECENT
                        | AUTHENTICATION_STATUS_EMPTY_LESS_RECENT
                ) {
                    return false;
                }
            }
            // AOSP ignores action chips when deciding whether an authentication selection left
            // anything useful to show. They cannot independently satisfy a credential request.
            ENTRY_TYPE_ACTION => {}
            ENTRY_TYPE_CREDENTIAL | ENTRY_TYPE_REMOTE => return false,
            _ => return false,
        }
    }
    has_authentication_entry
}

fn no_credential_after_authentication(operation: i32) -> SessionAction {
    SessionAction::Error {
        error_type: if operation == OPERATION_CREATE {
            ERROR_NO_CREATE_OPTIONS.to_owned()
        } else {
            ERROR_NO_CREDENTIAL.to_owned()
        },
        message: "No credentials available".to_owned(),
    }
}

fn build_provider_request(
    id_counter: &AtomicU64,
    session_id: u64,
    session: &RequestSession,
    provider: &NativeCredentialProviderInfo,
) -> Option<(
    NativeCredentialProviderRequest,
    BTreeMap<String, NativeCredentialOption>,
)> {
    let mut options = Vec::new();
    let mut query_options = BTreeMap::new();
    if matches!(session.operation, OPERATION_GET | OPERATION_PREPARE_GET) {
        for option in &session.request.options {
            if option.hasSupportedElementKeys {
                continue;
            }
            if !provider
                .capabilities
                .iter()
                .any(|capability| capability == &option.r#type)
            {
                continue;
            }
            if option.systemProviderRequired && !provider.systemProvider {
                continue;
            }
            if !provider.systemProvider
                && !option.allowedProviders.is_empty()
                && !option
                    .allowedProviders
                    .iter()
                    .any(|allowed| allowed == &provider.componentName)
            {
                continue;
            }
            let mut query_option = option.clone();
            let query_id = format!(
                "{}/begin/{}",
                provider.componentName,
                id_counter.fetch_add(1, Ordering::Relaxed)
            );
            query_option.queryId = query_id.clone();
            query_option.credentialRetrievalData.clear();
            query_option.hasSupportedElementKeys = false;
            query_option.supportedElementKeys.clear();
            query_option.allowedProviders.clear();
            query_option.systemProviderRequired = false;
            options.push(query_option);
            let mut complete_option = option.clone();
            complete_option.queryId.clear();
            query_options.insert(query_id, complete_option);
        }
        if options.is_empty() {
            return None;
        }
    } else if session.operation == OPERATION_CREATE {
        if session.request.systemProviderRequired && !provider.systemProvider {
            return None;
        }
        if !provider
            .capabilities
            .iter()
            .any(|capability| capability == &session.request.r#type)
        {
            return None;
        }
    }
    let include_calling_app_info =
        session.operation == OPERATION_CLEAR || session.request.alwaysSendAppInfoToProvider;
    let data = match session.operation {
        OPERATION_CREATE => session.request.candidateQueryData.clone(),
        OPERATION_CLEAR => session.request.data.clone(),
        _ => Vec::new(),
    };
    Some((
        NativeCredentialProviderRequest {
            sessionId: session_id as i64,
            operation: session.operation,
            callingAppInfo: include_calling_app_info.then(|| session.calling_app_info.clone()),
            r#type: session.request.r#type.clone(),
            data,
            options,
            includeCallingAppInfo: include_calling_app_info,
        },
        query_options,
    ))
}

fn normalize_entry_ids(
    counter: &AtomicU64,
    component: &str,
    entries: &mut [NativeCredentialEntry],
) {
    for entry in entries {
        let id = counter.fetch_add(1, Ordering::Relaxed);
        entry.entryId = format!("{component}:{id}");
    }
}

fn empty_action(operation: i32, can_query: bool) -> SessionAction {
    match operation {
        OPERATION_PREPARE_GET => SessionAction::Prepare {
            response: NativePrepareGetResponse {
                hasQueryCandidatePermission: can_query,
                credentialResultTypes: None,
                hasAuthenticationResults: false,
                hasRemoteResults: false,
                pendingIntent: None,
            },
            ui_request: None,
        },
        OPERATION_CREATE => SessionAction::Error {
            error_type: ERROR_NO_CREATE_OPTIONS.to_owned(),
            message: "No create options available.".to_owned(),
        },
        OPERATION_CLEAR => SessionAction::Error {
            // The API-34 no-provider fast path predates the typed clear exception constant and
            // observably returns this literal. All-provider failure uses TYPE_UNKNOWN below.
            error_type: "UNKNOWN".to_owned(),
            message: "No credentials available on this device".to_owned(),
        },
        _ => SessionAction::Error {
            error_type: ERROR_NO_CREDENTIAL.to_owned(),
            message: "No credentials available on this device.".to_owned(),
        },
    }
}

fn invalid_selection(operation: i32) -> SessionAction {
    SessionAction::Error {
        error_type: if operation == OPERATION_CREATE {
            ERROR_CREATE_UNKNOWN.to_owned()
        } else {
            ERROR_NO_CREDENTIAL.to_owned()
        },
        message: "Invalid provider selection".to_owned(),
    }
}

fn invalid_pending_intent_result(operation: i32) -> SessionAction {
    SessionAction::Error {
        error_type: if operation == OPERATION_CREATE {
            ERROR_NO_CREATE_OPTIONS.to_owned()
        } else {
            ERROR_NO_CREDENTIAL.to_owned()
        },
        message: "Invalid provider selection".to_owned(),
    }
}

fn user_canceled(operation: i32) -> SessionAction {
    SessionAction::Error {
        error_type: if operation == OPERATION_CREATE {
            ERROR_CREATE_USER_CANCELED.to_owned()
        } else {
            ERROR_GET_USER_CANCELED.to_owned()
        },
        message: "User cancelled the selector".to_owned(),
    }
}

fn is_valid_component(component: &str) -> bool {
    let Some((package, class)) = component.split_once('/') else { return false };
    !package.is_empty() && !class.is_empty() && !class.contains('/')
}

fn component_package(component: &str) -> Option<&str> {
    let (package, class) = component.split_once('/')?;
    (!package.is_empty() && !class.is_empty() && !class.contains('/')).then_some(package)
}

/// `SecureSettingsServiceNameResolver.parseColonDelimitedServiceNames()`. The Settings adapter
/// returns only the raw string; resolver parsing belongs to the Credential owner so both its
/// normal Settings path and public enabled/primary snapshots share the API-34 delimiter behavior.
fn parse_colon_delimited_service_names(raw_setting: Option<String>) -> Vec<String> {
    let mut names = Vec::new();
    let mut seen = BTreeSet::new();
    for name in raw_setting.unwrap_or_default().split(':') {
        if name.is_empty() || !seen.insert(name.to_owned()) {
            continue;
        }
        names.push(name.to_owned());
    }
    names
}

fn join_components(components: &BTreeSet<String>) -> String {
    components.iter().cloned().collect::<Vec<_>>().join(":")
}

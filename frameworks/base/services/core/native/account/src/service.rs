// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 AccountManagerService authority, per-user state and session lifecycle.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
use crate::native_account_state::authenticator::{
    AccountAuthenticator, AccountAuthenticatorCallback, AccountAuthenticatorServiceSource,
    AuthenticatorBinding, AuthenticatorCache, AuthenticatorConnectionCallback,
    AuthenticatorConnector, AuthenticatorServiceInfo,
};
use crate::native_account_state::backup::{
    combined_signature_digest, individual_signature_digests, parse_restore, sha256_hex,
    write_backup, BackupGrant, PendingAppPermission, PENDING_RESTORE_TIMEOUT_MILLIS,
};
use crate::native_account_state::crypto::CryptoHelper;
use crate::native_account_state::database::{
    AccountsDb, AccountsPaths, DEBUG_ACTION_ACCOUNT_ADD, DEBUG_ACTION_ACCOUNT_REMOVE,
    DEBUG_ACTION_ACCOUNT_REMOVE_DE, DEBUG_ACTION_ACCOUNT_RENAME, DEBUG_ACTION_AUTHENTICATOR_REMOVE,
    DEBUG_ACTION_CALLED_ACCOUNT_ADD, DEBUG_ACTION_CALLED_ACCOUNT_REMOVE,
    DEBUG_ACTION_CALLED_ACCOUNT_SESSION_FINISH, DEBUG_ACTION_CALLED_START_ACCOUNT_ADD,
    DEBUG_ACTION_SYNC_DE_CE_ACCOUNTS,
};
use crate::native_account_state::model::{
    account_key, is_system_caller, validate_account_for_insert, is_special_package_key, is_visible, Account, AccountAccessRequestCallback,
    AccountAttachmentError, AccountBroadcastEffect, AccountBundle, AccountCaller, AccountError,
    AccountKey, AccountNotificationEffect, AccountPackage, AccountPackageSignatures, AccountQuery, AccountQueryKind,
    AccountRecord, AccountSessionDebug, AccountUiEffect, AccountValue, AppPermissionChangeListener,
    AuthenticatorServiceDescription, AuthenticatorIntent, AuthenticatorOperation, AuthenticatorRequest,
    AuthenticatorResult, ResolvedAuthenticatorActivity, SignatureCheck, ACCOUNT_ACCESS_TOKEN_TYPE,
    ERROR_CODE_BAD_ARGUMENTS, ERROR_CODE_CANCELED, ERROR_CODE_INVALID_RESPONSE,
    ERROR_CODE_MANAGEMENT_DISABLED_FOR_ACCOUNT_TYPE, ERROR_CODE_REMOTE_EXCEPTION,
    ERROR_CODE_USER_RESTRICTED, MAX_ACCOUNTS_PER_USER, PACKAGE_NAME_KEY_LEGACY_NOT_VISIBLE,
    PACKAGE_NAME_KEY_LEGACY_VISIBLE, PER_USER_RANGE, SYSTEM_UID, VISIBILITY_NOT_VISIBLE,
    VISIBILITY_USER_MANAGED_NOT_VISIBLE, VISIBILITY_USER_MANAGED_VISIBLE, VISIBILITY_VISIBLE,
};
use crate::native_account_state::runtime::{AccountHandlerHandle, AccountHandlerQueue, AccountHandlerSink};
use crate::native_account_state::token_cache::TokenCache;
use openssl::sha::Sha256;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use uuid::Uuid;
use native_core_oj::native_integer_hash_map::{HashMap as JavaMap, Key, LinkedStringMap};

pub const GET_ACCOUNTS: &str = "android.permission.GET_ACCOUNTS";
pub const GET_ACCOUNTS_PRIVILEGED: &str = "android.permission.GET_ACCOUNTS_PRIVILEGED";
pub const GET_PASSWORD: &str = "android.permission.GET_PASSWORD";
pub const READ_CONTACTS: &str = "android.permission.READ_CONTACTS";
pub const WRITE_CONTACTS: &str = "android.permission.WRITE_CONTACTS";
pub const INTERACT_ACROSS_USERS_FULL: &str = "android.permission.INTERACT_ACROSS_USERS_FULL";
pub const MANAGE_USERS: &str = "android.permission.MANAGE_USERS";
pub const CREATE_USERS: &str = "android.permission.CREATE_USERS";
pub const DUMP: &str = "android.permission.DUMP";
pub const DISALLOW_MODIFY_ACCOUNTS: &str = "no_modify_accounts";

const KEY_BOOLEAN_RESULT: &str = "booleanResult";
const KEY_ACCOUNT_NAME: &str = "authAccount";
const KEY_ACCOUNT_TYPE: &str = "accountType";
const KEY_AUTHTOKEN: &str = "authtoken";
const KEY_AUTH_TOKEN_LABEL: &str = "authTokenLabelKey";
const KEY_CUSTOM_TOKEN_EXPIRY: &str = "android.accounts.expiry";
const KEY_AUTH_FAILED_MESSAGE: &str = "authFailedMessage";
const KEY_PASSWORD: &str = "password";
const KEY_RETRY: &str = "retry";
const KEY_ERROR_CODE: &str = "errorCode";
const KEY_ERROR_MESSAGE: &str = "errorMessage";
const KEY_LAST_AUTHENTICATED_TIME: &str = "lastAuthenticatedTime";
const PROHIBITED_INTENT_GRANT_FLAGS: u32 = 1 | 2 | 64 | 128;

/// Narrow read/effect contract supplied by the real Package/User/Permission/AppOps/D03 owners.
///
/// Each query is a live authority read for the stated operation, not a local mirror or a
/// best-effort fallback. An unavailable owner returns `Err`; callers propagate that error rather
/// than interpreting it as an absent user, package, permission, AppOp, or policy. The final
/// system_server composition may attach concrete owner adapters here, but may not replace any
/// fact with a default, cache, or synthetic success. These are in-process owner projections, not
/// Binder clients: several API-34 call sites intentionally query Package/Permission while holding
/// `UserAccounts.dbLock -> cacheLock`, so an implementation must not perform IPC or re-enter
/// Account from any method in this contract.
pub trait AccountEnvironment: Send + Sync {
    fn now_epoch_millis(&self) -> i64;
    fn elapsed_realtime_millis(&self) -> u64;
    fn debug_timestamp(&self) -> String;

    fn user_exists(&self, user_id: u32) -> Result<bool, AccountError>;
    /// `UserManager.getUsers()`: includes non-running users so parent account additions leave a
    /// durable shared-account row for a restricted profile that will unlock later.
    fn all_user_ids(&self) -> Result<Vec<u32>, AccountError>;
    fn alive_user_ids(&self) -> Result<Vec<u32>, AccountError>;
    /// ActivityManager.getRunningUserIds used by AccountManagerService's system-only
    /// getRunningAccountsForSystem projection. This must not substitute alive users.
    fn running_user_ids(&self) -> Result<Vec<u32>, AccountError> {
        Err(AccountError::NotReady(
            "ActivityManager running-user source is not attached".to_owned()))
    }
    fn user_can_have_profile(&self, user_id: u32) -> Result<bool, AccountError>;
    fn has_permission(&self, caller: AccountCaller, permission: &str) -> Result<bool, AccountError>;
    fn check_package(&self, uid: u32, package_name: &str) -> Result<(), AccountError>;
    fn can_access_package(
        &self,
        target_package: &str,
        calling_uid: u32,
        user_id: u32,
    ) -> Result<bool, AccountError>;
    fn package(&self, user_id: u32, package_name: &str) -> Result<Option<AccountPackage>, AccountError>;
    /// Original Context PackageManager.getApplicationInfo(name, 0), not the UID query above.
    /// None is the original not-found/null result, never an unknown target SDK.
    fn package_target_sdk(&self, _package_name: &str) -> Result<Option<i32>, AccountError> {
        Err(AccountError::NotReady("Account Context ApplicationInfo source is not attached".to_owned()))
    }
    /// Original Context PackageManager.getPackageInfo(name, 0).applicationInfo.FLAG_SYSTEM.
    fn package_is_system(&self, _package_name: &str) -> Result<bool, AccountError> {
        Err(AccountError::NotReady("Account Context system-package source is not attached".to_owned()))
    }
    /// Original nullable DevicePolicyManagerInternal, queried only after visibility bypasses.
    fn is_profile_owner(&self, _uid: u32) -> Result<bool, AccountError> {
        Err(AccountError::NotReady("Account DevicePolicy LocalService lookup is not attached".to_owned()))
    }
    /// Outer None is actual NameNotFoundException; Some(None) is a package with no declaration.
    /// The query uses the original Context user/flags0, not an Account-user projection.
    fn restricted_account_type(&self, _package_name: &str) -> Result<Option<Option<String>>, AccountError> {
        Err(AccountError::NotReady("Account restrictedAccountType source is not attached".to_owned()))
    }
    fn package_signatures(&self, _user_id: u32, _package_name: &str)
        -> Result<Option<AccountPackageSignatures>, AccountError> {
        Err(AccountError::NotReady("Account GET_SIGNATURES source is not attached".to_owned()))
    }
    fn packages_for_uid(&self, uid: u32) -> Result<Vec<String>, AccountError>;
    fn uid_is_privileged(&self, uid: u32) -> Result<bool, AccountError>;
    /// Original getPackagesForUid(uid) != null, including a nonnull empty array.
    fn packages_exist_for_uid(&self, uid: u32) -> Result<bool, AccountError>;
    /// Original one getInstalledPackagesAsUser(MATCH_UNINSTALLED_PACKAGES)
    /// snapshot, evaluated lazily once during validateAccounts.
    fn installed_or_updating_uids(&self, user_id: u32) -> Result<Vec<u32>, AccountError>;
    fn has_auth_signature_capability(
        &self,
        source_uid: u32,
        target_uid: u32,
    ) -> Result<bool, AccountError>;
    fn package_has_permission_and_appop(
        &self,
        user_id: u32,
        package_name: &str,
        permission: &str,
    ) -> Result<bool, AccountError>;
    /// Raw PackageManager permission state, without an AppOps decision. This is distinct from
    /// `package_has_permission_and_appop` because AccountManagerService's permission-change
    /// listener is triggered by `PackageManager.checkPermission` before its access check.
    fn package_has_permission(
        &self,
        user_id: u32,
        package_name: &str,
        permission: &str,
    ) -> Result<bool, AccountError>;
    fn note_caller_permission_and_appop(
        &self,
        caller: AccountCaller,
        op_package_name: &str,
        permissions: &[&str],
    ) -> Result<bool, AccountError>;

    fn has_user_restriction(&self, user_id: u32, restriction: &str) -> Result<bool, AccountError>;
    fn account_type_disabled(&self, user_id: u32, account_type: &str) -> Result<bool, AccountError>;
    fn is_restricted_user(&self, user_id: u32) -> Result<bool, AccountError>;
    /// UserInfo.restrictedProfileParentId, not UserManager.getProfileParent's group algorithm.
    fn profile_parent_id(&self, user_id: u32) -> Result<Option<u32>, AccountError>;
    fn shared_account_package_allowlisted(&self, package_name: &str) -> Result<bool, AccountError>;

    fn account_removed_receivers(
        &self,
        user_id: u32,
        account: &Account,
    ) -> Result<Vec<String>, AccountError>;
    fn resolve_authenticator_activity(
        &self,
        user_id: u32,
        intent: &AuthenticatorIntent,
    ) -> Result<Option<ResolvedAuthenticatorActivity>, AccountError>;
}

/// Environment path facts consumed by Account's API-34 `Injector` path.
///
/// Account owns the SQLite schemas, migration and DE/CE transaction ordering. It does not own
/// whether the corresponding user storage has been prepared. The production source uses the
/// real Environment root, not an arbitrary string or a mounted-volume readiness receipt.
/// User existence and CE attachment are checked at the original Account operation boundaries.
pub trait AccountStorageAuthority: Send + Sync {
    /// Validates the retained path source, not StorageManager or user-data readiness.
    fn attachment_gate(&self) -> Result<(), AccountAttachmentError>;
    /// Returns one typed DE/CE/pre-N tuple from the retained Environment facts. This call can
    /// occur while Account holds its per-process users lock and therefore must not perform Binder
    /// IPC or call back into Account.
    fn accounts_paths(&self, user_id: u32) -> Result<AccountsPaths, String>;
}

/// D03 AMS broadcast attachment for AccountManagerService's ordered post-commit broadcasts.
pub trait AccountBroadcastAuthority: Send + Sync {
    /// Succeeds only after the real AMS broadcast route is retained. Implementations dispatch
    /// at each original call site, preserving its caller and original identity scope,
    /// in the call order received here; do not add a uniform identity clear.
    /// validateAccounts intentionally retains its original db/cache monitors.
    fn attachment_gate(&self) -> Result<(), AccountAttachmentError>;
    fn emit(&self, effect: AccountBroadcastEffect) -> Result<(), AccountError>;
}

/// Notification owner attachment for Account access and sign-in notification effects.
pub trait AccountNotificationAuthority: Send + Sync {
    /// Succeeds only after the real NotificationManager route is retained; a logging/no-op sink
    /// is not an attachment.
    fn attachment_gate(&self) -> Result<(), AccountAttachmentError>;
    fn emit(&self, effect: AccountNotificationEffect) -> Result<(), AccountError>;
}

/// D04/DevicePolicy UI attachment for policy-support intent resolution and activity launch.
pub trait AccountUiAuthority: Send + Sync {
    /// Succeeds only after DevicePolicy support-intent resolution and the D04 activity route are
    /// both retained. A locally fabricated `CantAddAccountActivity` result is not readiness.
    fn attachment_gate(&self) -> Result<(), AccountAttachmentError>;
    fn cant_add_account_intent(
        &self,
        user_id: u32,
        error_code: i32,
    ) -> Result<AuthenticatorIntent, String>;
    fn emit(&self, effect: AccountUiEffect) -> Result<(), String>;
}

pub trait AccountResponse: Send + Sync {
    fn on_session_started(&self, _session_id: u64) {}
    fn on_result(&self, result: AuthenticatorResult) -> Result<(), String>;
    fn on_error(&self, error_code: i32, error_message: &str) -> Result<(), String>;
}


#[derive(Default)]
struct UserCache {
    accounts_by_type: LinkedStringMap<Vec<AccountRecord>>,
    user_data: BTreeMap<AccountKey, BTreeMap<String, Option<String>>>,
    auth_tokens: BTreeMap<AccountKey, BTreeMap<String, Option<String>>>,
    visibility: BTreeMap<AccountKey, BTreeMap<String, i32>>,
    previous_names: BTreeMap<AccountKey, Option<String>>,
    custom_tokens: TokenCache,
}

struct UserAccounts {
    user_id: u32,
    // Original monitor identities. Mutexes below are short Rust data loans only.
    // Every existing db/cache access uses these same monitors in its old scope.
    db_monitor: native_monitor_client::Monitor,
    cache_monitor: native_monitor_client::Monitor,
    db: Mutex<AccountsDb>,
    cache: Mutex<UserCache>,
    receivers_monitor: native_monitor_client::Monitor,
    receivers: JavaMap<AccountTypeKey, JavaMap<String, i32>>,
}

// A loan of this owner's actual fields, not another lock or scheduling mechanism.
// Data releases before the original recursive monitor acquisition.
struct UserFieldsLoan<'a, T> {
    fields: MutexGuard<'a, T>,
    _monitor: native_monitor_client::Guard<'a>,
}
impl<T> std::ops::Deref for UserFieldsLoan<'_, T> {
    type Target = T;
    fn deref(&self) -> &T { &self.fields }
}
impl<T> std::ops::DerefMut for UserFieldsLoan<'_, T> {
    fn deref_mut(&mut self) -> &mut T { &mut self.fields }
}

#[derive(Clone, Eq, PartialEq)]
struct AccountTypeKey(Option<String>);
impl Key for AccountTypeKey {
    fn class_hash(&self) -> i32 { self.0.as_deref().map_or(0, Key::class_hash) }
    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        match (&self.0, &other.0) {
            (Some(first), Some(second)) => Key::compare(first, second),
            _ => self.0.is_some().cmp(&other.0.is_some()),
        }
    }
    fn comparable_order(&self,other:&Self)->Option<std::cmp::Ordering>{if self.0.is_some()&&other.0.is_some(){Some(self.compare(other))}else{None}}
}

impl UserAccounts {
    fn db(&self) -> UserFieldsLoan<'_, AccountsDb> {
        let monitor = self.db_monitor.enter();
        UserFieldsLoan { fields: lock(&self.db), _monitor: monitor }
    }
    fn cache(&self) -> UserFieldsLoan<'_, UserCache> {
        let monitor = self.cache_monitor.enter();
        UserFieldsLoan { fields: lock(&self.cache), _monitor: monitor }
    }
    fn new(user_id: u32, db: AccountsDb) -> Self {
        // Original constructor creates the DB, not accountCache. The created-user
        // caller validates after CE reconciliation and publishes incrementally.
        Self {
            user_id,
            db_monitor: native_monitor_client::Monitor::new(),
            cache_monitor: native_monitor_client::Monitor::new(),
            db: Mutex::new(db),
            cache: Mutex::new(UserCache::default()),
            receivers_monitor: native_monitor_client::Monitor::new(),
            // V is a nested map handle: Clone retains only its same fields Arc.
            receivers: unsafe { JavaMap::new() },
        }
    }
}

struct SessionRecord {
    id: u64,
    request: AuthenticatorRequest,
    authenticator_uid: u32,
    creation_elapsed_millis: u64,
    response: Option<Arc<dyn AccountResponse>>,
    binding: Option<Box<dyn AuthenticatorBinding>>,
    authenticator: Option<Arc<dyn AccountAuthenticator>>,
    result_count: u32,
    continued_count: u32,
    error_count: u32,
    feature_query: Option<FeatureQuery>,
    get_auth_token: Option<GetAuthTokenState>,
}

#[derive(Clone)]
struct GetAuthTokenState {
    account: Account,
    token_type: String,
    package_name: String,
    signature_digest: Vec<u8>,
    requesting_uid: u32,
    custom_tokens: bool,
    permission_granted: bool,
}

struct FeatureQuery {
    candidates: Vec<Account>,
    matching: Vec<Account>,
    current: usize,
}

#[derive(Default)]
struct BackupState {
    pending: Vec<PendingAppPermission>,
    generation: u64,
}

struct PendingAccessRequest {
    account: Account,
    uid: u32,
    user_id: u32,
    callback: Arc<dyn AccountAccessRequestCallback>,
}

/// Result of trying one AccountManagerBackupHelper pending grant. `Pending` deliberately
/// includes all lookup/verification failures: Android retains those entries until the package
/// monitor retries them or the one-hour restore window expires.
enum PendingPermissionApply {
    Pending,
    AlreadyGranted,
    Granted {
        account: Account,
        uid: u32,
        user_id: u32,
    },
}

pub struct AccountAuthority {
    environment: Arc<dyn AccountEnvironment>,
    storage: Arc<dyn AccountStorageAuthority>,
    broadcasts: Option<Arc<dyn AccountBroadcastAuthority>>,
    notifications: Option<Arc<dyn AccountNotificationAuthority>>,
    ui: Option<Arc<dyn AccountUiAuthority>>,
    connector: Option<Arc<dyn AuthenticatorConnector>>,
    authenticator_services: Arc<dyn AccountAuthenticatorServiceSource>,
    authenticators: Arc<AuthenticatorCache>,
    crypto: CryptoHelper,
    users: Mutex<BTreeMap<u32, Arc<UserAccounts>>>,
    users_monitor: native_monitor_client::Monitor,
    unlocked_users: Mutex<BTreeSet<u32>>,
    sessions: Mutex<BTreeMap<u64, Arc<Mutex<SessionRecord>>>>,
    pending_access_requests: Mutex<BTreeMap<u64, PendingAccessRequest>>,
    app_permission_listeners: Mutex<Vec<Arc<dyn AppPermissionChangeListener>>>,
    next_session_id: AtomicU64,
    handler: Mutex<Option<AccountHandlerHandle>>,
    backup_operation_lock: Mutex<()>,
    backup: Mutex<BackupState>,
}

/// Owns AccountManagerService's one dedicated thread together with its authority.
pub struct AccountManagerOwner {
    authority: Arc<AccountAuthority>,
    handler_queue: AccountHandlerQueue,
}

/// Original owner handles retained by one AccountManagerService instance.
///
/// Keeping these as one construction value mirrors the Injector-owned dependency set and avoids
/// turning the number of independent AOSP owners into a procedural constructor API.
pub struct AccountManagerOwnerDependencies {
    pub environment: Arc<dyn AccountEnvironment>,
    pub storage: Arc<dyn AccountStorageAuthority>,
    pub broadcasts: Option<Arc<dyn AccountBroadcastAuthority>>,
    pub notifications: Option<Arc<dyn AccountNotificationAuthority>>,
    pub ui: Option<Arc<dyn AccountUiAuthority>>,
    pub connector: Option<Arc<dyn AuthenticatorConnector>>,
    pub authenticators: Arc<AuthenticatorCache>,
    pub authenticator_services: Arc<dyn AccountAuthenticatorServiceSource>,
}

impl AccountManagerOwner {
    pub fn start(dependencies: AccountManagerOwnerDependencies) -> Result<Self, AccountError> {
        // API-34 does not resolve Storage, NotificationManager or an Activity route while
        // constructing AccountManagerService.  Keep the real owner handles here and let each
        // operation validate the attachment it actually reaches; constructor-wide gates would
        // make unrelated D04/D06 owners prerequisites of DE recovery and account queries.
        let authority = Arc::new(AccountAuthority {
            environment: dependencies.environment,
            storage: dependencies.storage,
            broadcasts: dependencies.broadcasts,
            notifications: dependencies.notifications,
            ui: dependencies.ui,
            connector: dependencies.connector,
            authenticator_services: dependencies.authenticator_services,
            authenticators: dependencies.authenticators,
            crypto: CryptoHelper::new()?,
            users: Mutex::new(BTreeMap::new()),
            users_monitor: native_monitor_client::Monitor::new(),
            unlocked_users: Mutex::new(BTreeSet::new()),
            sessions: Mutex::new(BTreeMap::new()),
            pending_access_requests: Mutex::new(BTreeMap::new()),
            app_permission_listeners: Mutex::new(Vec::new()),
            next_session_id: AtomicU64::new(1),
            handler: Mutex::new(None),
            backup_operation_lock: Mutex::new(()),
            backup: Mutex::new(BackupState::default()),
        });
        let sink: Arc<dyn AccountHandlerSink> = authority.clone();
        let handler_queue = AccountHandlerQueue::start(sink)?;
        *lock(&authority.handler) = Some(handler_queue.handle());
        authority.authenticators.set_listener(Arc::new(AccountAuthenticatorListener(Arc::downgrade(&authority))),
            handler_queue.handler());
        Ok(Self {
            authority,
            handler_queue,
        })
    }

    pub fn authority(&self) -> Arc<AccountAuthority> {
        self.authority.clone()
    }

    pub fn thread_id(&self) -> i32 {
        self.handler_queue.thread_id()
    }

    /// Exact Handler used by AccountManagerService's PackageMonitor registration.
    pub fn callback_handler(&self) -> native_framework::native_handler_runtime::Handler {
        self.handler_queue.handler()
    }
}

struct AccountAuthenticatorListener(Weak<AccountAuthority>);
impl crate::native_account_state::authenticator::RegisteredServicesListener for AccountAuthenticatorListener {
    fn on_service_changed(&self, _key: crate::native_account_state::authenticator::RegisteredServiceKey, user: i32,
        _removed: bool, _info: Option<crate::native_account_state::authenticator::RegisteredServiceInfo>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let Some(authority) = self.0.upgrade() else { return Ok(()); };
        let user = u32::try_from(user).map_err(|_| AccountError::InvalidArgument(
            "Account cache notified a negative Android user".to_owned()).into_callback_failure())?;
        if !authority.environment.user_exists(user).map_err(AccountError::into_callback_failure)? {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "AccountManagerService", &format!("onServiceChanged: ignore removed user {user}"));
            return Ok(());
        }
        let accounts = authority.user_accounts(user).map_err(AccountError::into_callback_failure)?;
        authority.validate_accounts(&accounts).map_err(AccountError::into_callback_failure)
    }
}

impl Drop for AccountManagerOwner {
    fn drop(&mut self) {
        // A retained production Binder is dropped before this owner. Clear the dispatch handle
        // first so no new Account-owned asynchronous work can be accepted during teardown, then
        // explicitly unbind every live authenticator session before joining the one owner thread.
        *lock(&self.authority.handler) = None;
        let session_ids = lock(&self.authority.sessions)
            .keys()
            .copied()
            .collect::<Vec<_>>();
        for session_id in session_ids {
            self.authority.close_session(session_id);
        }
        self.handler_queue.shutdown();
    }
}

impl AccountAuthority {
    pub fn authenticator_cache(&self) -> Arc<AuthenticatorCache> {
        self.authenticators.clone()
    }

    /// Owner-side endpoint for AccountManagerService's shell command. The system_server host
    /// resolves `--user current`; Account retains RegisteredServicesCache's per-user policy.
    pub fn set_bind_instant_service_allowed(&self, user_id: u32, allowed: bool) -> Result<(), AccountError> {
        self.authenticators
            .set_bind_instant_service_allowed(user_id, allowed)
    }

    pub fn bind_instant_service_allowed(&self, user_id: u32) -> Result<bool, AccountError> {
        self.authenticators.bind_instant_service_allowed(user_id)
    }

    pub fn on_user_unlocked(&self, user_id: u32) -> Result<(), AccountError> {
        {
            let _users_monitor = self.users_monitor.enter();
            lock(&self.unlocked_users).insert(user_id);
        }
        if user_id == 0 {
            return Ok(());
        }
        // SystemServiceManager delivers lifecycle on its own thread. API-34 only records the
        // unlocked bit there and posts `syncSharedAccounts` to AccountManagerService's foreground,
        // I/O-capable Handler; CE open/recovery therefore also happens on that owner thread.
        let posted = match lock(&self.handler).clone() {
            Some(handler) => handler.post_sync_shared_accounts(user_id),
            None => Err(AccountError::NotReady(
                "Account handler unavailable".to_owned(),
            )),
        };
        // mLocalUnlockedUsers is not rolled back when Handler.post returns false or fails.
        posted
    }

    pub fn on_user_stopped(&self, user_id: u32) {
        // User stop normally tears the authenticator services down before Lifecycle reaches
        // AccountManagerService, which delivers `onServiceDisconnected` for each Session. Do
        // not trust that cross-owner delivery as the sole cleanup path: if a stop races a
        // connector death callback, fail every remaining session closed here before releasing
        // the per-user state. A Session already closed by the real disconnect is absent and is
        // therefore not reported twice.
        let session_ids = lock(&self.sessions)
            .iter()
            .filter_map(|(session_id, session)| {
                (lock(session).request.user_id == user_id).then_some(*session_id)
            })
            .collect::<Vec<_>>();
        for session_id in session_ids {
            self.session_disconnected(session_id);
        }
        {
            let _users_monitor = self.users_monitor.enter();
            lock(&self.unlocked_users).remove(&user_id);
            lock(&self.users).remove(&user_id);
        }
        // Original account-listener receiver counts live inside UserAccounts and
        // retire with that user's cache/DB, not a separate callback/death registry.
        lock(&self.pending_access_requests).retain(|_, request| request.user_id != user_id);
        // API-34 purgeUserData itself does not synthesize a client cancellation. The explicit
        // close above only covers a lost/racing connector death edge and otherwise observes the
        // same ERROR_CODE_REMOTE_EXCEPTION path as Session.onServiceDisconnected.
    }

    pub fn on_user_removed(&self, user_id: u32) {
        self.on_user_stopped(user_id);
        self.authenticators.remove_user(user_id);
        let mut backup = lock(&self.backup);
        backup.pending.retain(|pending| pending.user_id != user_id);
    }

    pub fn refresh_authenticators(
        &self,
        user_id: u32,
        services: impl IntoIterator<Item = AuthenticatorServiceInfo>,
    ) -> Result<(), AccountError> {
        let _changed = self.authenticators.refresh_user(user_id, services)?;
        if let Some(accounts) = lock(&self.users).get(&user_id).cloned() {
            self.validate_accounts(&accounts)?;
        }
        Ok(())
    }

    fn ensure_authenticator_services_resolved(&self, user_id: u32) -> Result<(), AccountError> {
        let _monitor = self.authenticators.base().monitor().enter();
        if self.authenticators.services_resolved(user_id) {
            return Ok(());
        }
        // RegisteredServicesCache performs its first PackageManager query lazily from
        // getAllServices/getServiceInfo. Do the same on the calling Binder/owner thread; Account
        // construction must not scan every Android user or turn unrelated Package state into a
        // publication prerequisite.
        let services = self
            .authenticator_services
            .resolved_authenticator_services(
                user_id,
                self.authenticators.bind_instant_service_allowed(user_id)?,
            )?;
        let _changed = self.authenticators.refresh_user(user_id, services)?;
        Ok(())
    }

    /// RegisteredServicesCache's package/external-app receiver path on shared `android.bg`.
    pub fn refresh_authenticator_services_from_receiver(
        &self,
        user_id: u32,
        changed_uids: Option<&[i32]>,
    ) -> Result<(), AccountError> {
        let services = self
            .authenticator_services
            .resolved_authenticator_services(
                user_id,
                self.authenticators.bind_instant_service_allowed(user_id)?,
            )?;
        // The shared base captured each original type/ServiceInfo and posts its listener on
        // Account's Handler. Do not collapse notifications or post a second validation here.
        let _changed = self.authenticators.refresh_user_changed(user_id, services, changed_uids)?;
        Ok(())
    }

    pub fn on_package_removed(&self, package_name: &str, uid: u32) -> Result<(), AccountError> {
        let user_id = uid / PER_USER_RANGE;
        let Some(handler) = lock(&self.handler).clone() else {
            return Err(AccountError::NotReady(
                "AccountManagerService handler is unavailable".to_owned(),
            ));
        };
        handler.post_purge_package(user_id, package_name, uid)
    }

    pub fn on_package_added(&self, package_name: &str, uid: u32) -> Result<(), AccountError> {
        let user_id = uid / PER_USER_RANGE;
        // RestorePackageMonitor is registered on AccountManagerService's ServiceThread. Keep
        // the same owner-thread handoff when Package emits this lifecycle callback elsewhere.
        lock(&self.handler)
            .clone()
            .ok_or_else(|| AccountError::NotReady("Account handler unavailable".to_owned()))?
            .post_package_added(user_id, package_name, uid)
    }

    pub fn on_package_updated(&self, package_name: &str, uid: u32) -> Result<(), AccountError> {
        // AccountManagerBackupHelper's PackageMonitor handles both package-added and completed
        // package-update callbacks through the same access-notification cancellation path.
        self.on_package_added(package_name, uid)
    }

    /// Account's PackageMonitor is already dispatched on `mHandler`; do not add a second hop.
    pub fn on_package_added_from_owner_handler(
        &self,
        package_name: &str,
        uid: u32,
    ) -> Result<(), AccountError> {
        let handler = lock(&self.handler)
            .clone()
            .ok_or_else(|| AccountError::NotReady("Account handler unavailable".to_owned()))?;
        if !handler.handler().is_current_thread() {
            return Err(AccountError::Queue(
                "Account PackageMonitor callback was not dispatched on mHandler".to_owned(),
            ));
        }
        self.package_added_on_handler(package_name, uid)
    }

    fn package_added_on_handler(&self, package_name: &str, uid: u32) -> Result<(), AccountError> {
        // AccountManagerService's permanent PackageMonitor performs this for both package-added
        // and package-update-finished. A newly granted GET_ACCOUNTS/AppOp/visibility state must
        // dismiss a stale access request even when it was not a backup restore.
        self.cancel_access_request_notifications_for_uid(uid)?;

        // RestorePackageMonitor intentionally retries only system-user package additions.
        if uid / PER_USER_RANGE != 0 {
            return Ok(());
        }
        let mut newly_granted = Vec::new();
        {
            let mut backup = lock(&self.backup);
            let mut retained = Vec::new();
            for pending in std::mem::take(&mut backup.pending) {
                if pending.package_name != package_name {
                    retained.push(pending);
                    continue;
                }
                match self.apply_pending_permission(&pending) {
                    PendingPermissionApply::Pending => retained.push(pending),
                    PendingPermissionApply::AlreadyGranted => {}
                    PendingPermissionApply::Granted {
                        account,
                        uid,
                        user_id,
                    } => {
                        newly_granted.push((account, uid, user_id));
                    }
                }
            }
            backup.pending = retained;
            if backup.pending.is_empty() {
                if let Some(handler) = lock(&self.handler).clone() {
                    handler.cancel_restore_timeout(backup.generation);
                }
            }
        }
        // AccountManagerBackupHelper calls grantAppPermission rather than inserting the row
        // directly. Preserve its observable notification cancellation after persistence, while
        // keeping external owner callbacks outside the backup-state lock.
        for (account, uid, user_id) in newly_granted {
self.emit_notification(AccountNotificationEffect::CancelAccessRequest {
                user_id,
                account,
                uid,
            })?;
        }
        Ok(())
    }

    /// Mirrors PackageManager's `OnPermissionsChangedListener` path. It deliberately executes
    /// on the callback's actual thread, like the Java authority, rather than being rerouted to
    /// the AccountManagerService Handler.
    pub fn on_app_permissions_changed(&self, uid: u32) -> Result<(), AccountError> {
        let user_id = uid / PER_USER_RANGE;
        let packages = self
            .environment
            .packages_for_uid(uid)?;
        let mut account_list = None;
        for package_name in packages {
            if !self
                .environment
                .package_has_permission(user_id, &package_name, GET_ACCOUNTS)?
            {
                continue;
            }
            if account_list.is_none() {
                account_list = Some(self.accounts_for_sync_user(user_id, "android")?);
                if account_list.as_ref().expect("accounts assigned").is_empty() { return Ok(()); }
            }
            for account in account_list.as_ref().expect("accounts assigned") {
                self.cancel_access_request_notification_for_package_if_needed(
                    account,
                    uid,
                    &package_name,
                    user_id,
                )?;
            }
        }
        Ok(())
    }

    /// Mirrors the AccountManagerService OP_GET_ACCOUNTS watcher after AppOps has already
    /// established MODE_ALLOWED for this package. Package/AppOps owns the current-user lookup
    /// and supplies the matching UID.
    pub fn on_get_accounts_appop_allowed(
        &self,
        package_name: &str,
        uid: u32,
    ) -> Result<(), AccountError> {
        let user_id = uid / PER_USER_RANGE;
        if self
            .environment
            .package(user_id, package_name)?
            .map_or(true, |package| package.uid != uid)
        {
            return Ok(());
        }
        let accounts = self.user_accounts(user_id)?;
        let account_list = accounts.cache()
            .accounts_by_type
            .values()
            .flatten()
            .map(|record| record.account.clone())
            .collect::<Vec<_>>();
        for account in &account_list {
            self.cancel_access_request_notification_for_package_if_needed(
                account,
                uid,
                package_name,
                user_id,
            )?;
        }
        Ok(())
    }

    fn user_accounts(&self, user_id: u32) -> Result<Arc<UserAccounts>, AccountError> {
        let _users_monitor = self.users_monitor.enter();
        self.ensure_authenticator_services_resolved(user_id)?;
        // API-34 keeps mUsers held through first open, old-grant purge, optional CE attach/sync,
        // and authenticator validation. Do not publish a partially recovered UserAccounts to a
        // second Binder thread: it could otherwise exercise stale grants or an account whose
        // authenticator has already disappeared.
        let existing = lock(&self.users).get(&user_id).cloned();
        let (accounts, created) = if let Some(accounts) = existing {
            (accounts, false)
        } else {
            if !self
                .environment
                .user_exists(user_id)?
            {
                return Err(AccountError::InvalidArgument(format!(
                    "Android user {user_id} does not exist"
                )));
            }
            let legacy_authenticator_uids = self
                .authenticators
                .services(user_id)
                .into_iter()
                .map(|service| (service.description.account_type, service.description.uid))
                .collect();
            let paths = self.storage.accounts_paths(user_id).map_err(|error| {
                AccountError::NotReady(format!(
                    "Account Storage attachment cannot resolve user {user_id}: {error}"
                ))
            })?;
            if paths.user_id != user_id {
                return Err(AccountError::NotReady(format!(
                    "Account Storage attachment returned user {} paths for user {user_id}",
                    paths.user_id
                )));
            }
            let db = AccountsDb::open(paths, &legacy_authenticator_uids)?;
            let accounts = Arc::new(UserAccounts::new(user_id, db));
            lock(&self.users).insert(user_id, accounts.clone());
            (accounts, true)
        };
        let recovery: Result<(), AccountError> = (|| {
            if created {
                self.purge_old_grants(&accounts)?;
            }
            // getUserAccountsNotChecked attaches and reconciles CE before first validation. This
            // makes authenticator removal delete DE and CE in the same transaction when unlocked,
            // instead of exposing removal effects before CE secrets have been purged.
            self.attach_ce_if_needed(&accounts)?;
            if created {
                self.validate_accounts(&accounts)?;
            }
            Ok(())
        })();
        // Original mUsers.append precedes recovery and an uncaught failure does not roll
        // that publication back. Propagate it to the real lifecycle/Handler failure route.
        recovery?;
        Ok(accounts)
    }

    fn attach_ce_if_needed(&self, accounts: &Arc<UserAccounts>) -> Result<(), AccountError> {
        if !lock(&self.unlocked_users).contains(&accounts.user_id) {
            return Ok(());
        }
        let stale_ce_accounts = {
            let mut db = accounts.db();
            let _cache = accounts.cache();
            db.attach_ce()?
        };
        if !stale_ce_accounts.is_empty() {
            if let Some(handler) = lock(&self.handler).clone() {
                handler.post_debug_record(
                    accounts.user_id,
                    -1,
                    DEBUG_ACTION_SYNC_DE_CE_ACCOUNTS,
                    "accounts",
                    SYSTEM_UID,
                )?;
            }
            for account in stale_ce_accounts {
                // Original syncDeCeAccountsLocked calls the real removeAccountInternal, not a
                // CE-only shortcut. The outer reentrant mUsers monitor remains held.
                self.remove_account_internal_from_accounts(accounts, &account, SYSTEM_UID, false)?;
            }
        }
        Ok(())
    }

    fn validate_accounts(&self, accounts: &Arc<UserAccounts>) -> Result<(), AccountError> {
        let mut known = LinkedStringMap::<u32>::new();
        for service in self.authenticators.services(accounts.user_id) {
            known.insert(service.description.account_type, service.description.uid);
        }
        let user_unlocked = {
            let _users_monitor = self.users_monitor.enter();
            lock(&self.unlocked_users).contains(&accounts.user_id)
        };
        let _db_monitor = accounts.db_monitor.enter();
        let _cache_monitor = accounts.cache_monitor.enter();
        let stored = accounts.db().authenticator_uids();
        let stored = stored.map_err(crate::native_account_state::database::AuthenticatorUidError::into_account_error)?;
        let mut obsolete = BTreeSet::new(); // membership only; no observable iteration
        let mut known_uids: Option<BTreeSet<u32>> = None;
        for (account_type, uid) in &stored {
            if known.get(account_type) == Some(uid) {
                known.remove(account_type);
            } else {
                if known_uids.is_none() {
                    known_uids = Some(self.environment.installed_or_updating_uids(accounts.user_id)?
                        .into_iter().collect());
                }
                if !known_uids.as_ref().expect("one original lazy UID snapshot").contains(uid) {
                    obsolete.insert(account_type.clone());
                    accounts.db().delete_authenticator_uid(account_type, *uid)?;
                }
            }
        }
        for (account_type, uid) in &known {
            accounts.db().set_authenticator_uid(account_type, *uid)?;
        }
        // findAllDeAccounts is outside the original try/finally and preserves
        // LinkedHashMap ID order returned by the existing DB query.
        let records = accounts.db().all_de_accounts()?;
        let mut account_deleted = false;
        let result = (|| {
            accounts.cache().accounts_by_type.clear();
            let mut groups = LinkedStringMap::<Vec<AccountRecord>>::new();
            for record in records {
                let account = &record.account;
                if obsolete.contains(&account.account_type) {
                    native_framework::native_log_output::warning_record(
                        native_framework::native_log_output::SYSTEM, "AccountManagerService",
                        &format!("deleting account {} because type {}'s registered authenticator no longer exist.",
                            account.to_safe_string(), account.account_type));
                    // All Package/visibility callbacks happen with the original
                    // monitors held, but no db/cache/receiver storage loan alive.
                    let packages = self.requesting_packages_live(account, accounts)?;
                    let receivers = self.visible_account_removed_receivers_live(account, accounts)?;
                    accounts.db().delete_account_for_authenticator_removal(record.id, user_unlocked)?;
                    account_deleted = true;
                    native_framework::native_log_output::info_record(
                        native_framework::native_log_output::MAIN, "AccountManagerService",
                        &format!("validateAccountsInternal#Deleted UserId={}, AccountId={}",
                            accounts.user_id, record.id));
                    self.post_debug(accounts.user_id, record.id, DEBUG_ACTION_AUTHENTICATOR_REMOVE,
                        "accounts", SYSTEM_UID)?;
                    {
                        let mut cache = accounts.cache();
                        let key = account_key(account);
                        cache.user_data.remove(&key);
                        cache.auth_tokens.remove(&key);
                        cache.custom_tokens.remove_account(account);
                        cache.visibility.remove(&key);
                    }
                    for (package_name, visibility) in packages {
                        if is_visible(visibility) {
                            self.emit_broadcast(AccountBroadcastEffect::VisibleAccountsChanged {
                                user_id: accounts.user_id, package_name,
                                account_type: account.account_type.clone(),
                            })?;
                        }
                    }
                    self.emit_broadcast(AccountBroadcastEffect::AccountRemoved {
                        user_id: accounts.user_id, account: record.account,
                        packages: receivers, use_case: "validateAccounts",
                    })?;
                } else {
                    groups.get_or_insert_default(account.account_type.clone()).push(record);
                }
            }
            // Original accountCache publication is after all per-record effects.
            // Each final Account is fresh; replacing an existing key does not
            // move its insertion position (accessOrder=false).
            for (account_type, records) in &groups {
                let mut records = records.clone();
                for record in &mut records {
                    record.account.access_id = Some(Uuid::new_v4().to_string());
                }
                accounts.cache().accounts_by_type.insert(account_type.clone(), records);
            }
            let visibility = accounts.db().all_visibility()?;
            accounts.cache().visibility.extend(visibility);
            invalidate_accounts_data_cache()?;
            Ok(())
        })();
        // The same dbLock -> cacheLock monitors remain held through finally,
        // including a post-commit error or an overriding broadcast failure.
        if account_deleted {
            self.emit_broadcast(AccountBroadcastEffect::AccountsChanged {
                user_id: accounts.user_id, account_type: "ambiguous".to_owned(),
                packages: Vec::new(), use_case: "validateAccounts",
            })?;
        }
        result
    }

    fn purge_old_grants(&self, accounts: &Arc<UserAccounts>) -> Result<(), AccountError> {
        let _db_monitor = accounts.db_monitor.enter();
        let _cache_monitor = accounts.cache_monitor.enter();
        let uids = accounts.db().all_grant_uids()?;
        for uid in uids {
            if !self.environment.packages_exist_for_uid(uid)? {
                accounts.db().delete_grants_by_uid(uid)?;
            }
        }
        Ok(())
    }
}

impl AccountAuthority {
    /// AccountManagerService.validateAccounts(userId), reached before SyncManager
    /// invalidates its adapter cache on USER_UNLOCKED. The first user open retains
    /// its own validation; the explicit call refreshes authenticator selection again.
    pub fn validate_accounts_for_sync(&self, user_id: u32) -> Result<(), AccountError> {
        let accounts = self.user_accounts(user_id)?;
        self.authenticators.invalidate_user_services(user_id)?;
        self.ensure_authenticator_services_resolved(user_id)?;
        self.validate_accounts(&accounts)
    }

    /// Internal getAccountsForSystem: no app visibility filtering, but every user
    /// still goes through the canonical UserAccounts open/validation path.
    fn accounts_for_system_users(&self, users: &[u32])
        -> Result<Vec<(Account, u32)>, AccountError> {
        let mut result = Vec::new();
        for &user_id in users {
            let accounts = self.user_accounts(user_id)?;
            let cache = accounts.cache();
            for records in cache.accounts_by_type.values() {
                result.extend(records.iter().map(|record| (record.account.clone(), user_id)));
            }
        }
        Ok(result)
    }

    pub fn running_accounts_for_sync(&self) -> Result<Vec<(Account, u32)>, AccountError> {
        let users = self.environment.running_user_ids()?;
        self.accounts_for_system_users(&users)
    }

    pub fn all_accounts_for_sync(&self) -> Result<Vec<(Account, u32)>, AccountError> {
        let users = self.environment.alive_user_ids()?;
        self.accounts_for_system_users(&users)
    }

    pub fn alive_users_for_sync(&self) -> Result<Vec<u32>, AccountError> {
        self.environment.alive_user_ids()
    }

    pub fn accounts_for_sync_user(&self, user_id: u32, op_package: &str)
        -> Result<Vec<Account>, AccountError> {
        self.query_accounts(AccountCaller { uid: SYSTEM_UID,
            pid: std::process::id() as i32 }, &AccountQuery {
            kind: AccountQueryKind::Visible, user_id, account_type: None,
            package_name: None, op_package_name: Some(op_package.to_owned()),
            package_uid: None, features: Vec::new(),
            include_user_managed_not_visible: false,
        })
    }

    pub fn query_accounts(
        &self,
        caller: AccountCaller,
        query: &AccountQuery,
    ) -> Result<Vec<Account>, AccountError> {
        if query.kind == AccountQueryKind::Visible {
            if let Some(name) = &query.op_package_name { self.enforce_package(caller.uid, name)?; }
        }
        self.enforce_cross_user(caller, query.user_id)?;
        if query.kind != AccountQueryKind::Visible {
            if let Some(name) = &query.op_package_name { self.enforce_package(caller.uid, name)?; }
        }
        if query.kind == AccountQueryKind::ForPackage && query.op_package_name.is_none() {
            return Err(AccountError::InvalidArgument(
                "package account query has no op package".to_owned(),
            ));
        }
        if matches!(
            query.kind,
            AccountQueryKind::Visible | AccountQueryKind::ManagedByCaller
        ) {
            if query.package_uid.map_or(false, |uid| uid != caller.uid) {
                return Err(AccountError::Security(format!(
                    "UID {} cannot query accounts as UID {:?}",
                    caller.uid, query.package_uid
                )));
            }
            if let Some(package_name) = &query.package_name {
                self.enforce_package(caller.uid, package_name)?;
            }
        }
        if !query.features.is_empty() {
            return Err(AccountError::InvalidArgument(
                "feature queries use the asynchronous authenticator session path".to_owned(),
            ));
        }
        // Preserve other native query entries until their own source paths are compared.
        let early_accounts = if query.kind == AccountQueryKind::Visible { None }
            else { Some(self.user_accounts(query.user_id)?) };
        let account_types = match query.kind {
            AccountQueryKind::Visible => self.types_for_caller(caller.uid, query.user_id, true)?,
            AccountQueryKind::ManagedByCaller => {
                self.types_for_caller(caller.uid, query.user_id, false)?
            }
            AccountQueryKind::ForPackage => {
                if query.package_name.is_none() {
                    return Err(AccountError::InvalidArgument(
                        "package query has no package".to_owned(),
                    ));
                }
                // `getAccountsByTypeForPackage` returns an empty result, rather than a
                // permission exception, when a non-system caller asks for a type it does not
                // manage. A type-less query is retained for the account-choice flow and is
                // filtered using the original caller UID below.
                if !is_system_caller(caller)
                    && query.account_type.is_some()
                    && !self.is_account_managed_by_caller(
                        query.account_type.as_deref().unwrap_or_default(),
                        caller.uid,
                        caller.user_id(),
                    )?
                {
                    return Ok(Vec::new());
                }
                self.types_for_caller(caller.uid, query.user_id, true)?
            }
            AccountQueryKind::Shared => {
                self.enforce_manage_users(caller)?;
                let accounts = early_accounts.as_ref().expect("Shared query opened its user");
                return accounts.db().shared_accounts();
            }
        };
        // getAccountsAsUserForPackage returns before getUserAccounts/clearCallingIdentity
        // when no account type is visible. Do not open DE/CE just to produce an empty array.
        if query.kind == AccountQueryKind::Visible && account_types.is_empty() { return Ok(Vec::new()); }
        if let Some(account_type) = &query.account_type {
            if !account_types.contains(account_type) {
                return Ok(Vec::new());
            }
        }

        let (calling_uid, calling_package) = if query.kind == AccountQueryKind::ForPackage {
            let package_name = query.package_name.as_deref().ok_or_else(|| {
                AccountError::InvalidArgument("package query has no package".to_owned())
            })?;
            // getAccountsByTypeForPackage resolves the target through PackageManager under the
            // original Binder caller. A package hidden by package-visibility rules is therefore
            // indistinguishable from an absent target and returns an empty account array.
            if !self
                .environment
                .can_access_package(package_name, caller.uid, query.user_id)?
            {
                return Ok(Vec::new());
            }
            let Some(package) = self
                .environment
                .package(query.user_id, package_name)?
            else {
                // PackageManager's `getAccountsByTypeForPackage` returns EMPTY_ACCOUNT_ARRAY
                // when the target package is absent for this user.
                return Ok(Vec::new());
            };
            if query
                .package_uid
                .map_or(false, |package_uid| package_uid != package.uid)
            {
                return Err(AccountError::Security(format!(
                    "package {package_name} has UID {}, not requested UID {:?}",
                    package.uid, query.package_uid
                )));
            }
            let managed_requested_type = query
                .account_type
                .as_deref()
                .map(|account_type| {
                    self.is_account_managed_by_caller(account_type, caller.uid, caller.user_id())
                })
                .transpose()?
                .unwrap_or(false);
            // This is the exact projection point in getAccountsAsUserForPackage: system callers
            // and authenticators of a named type filter as the target package; a type-less
            // non-system request retains its Binder identity for restricted-profile filtering.
            let substitute_target_package =
                is_system_caller(caller) || (query.account_type.is_some() && managed_requested_type);
            let effective_uid = if substitute_target_package {
                package.uid
            } else {
                caller.uid
            };
            // In the type-less non-system branch AOSP intentionally keeps both the original
            // Binder UID and its op package. `packageName` only supplied a package UID lookup
            // for the account-choice flow; substituting it here leaks a different visibility
            // projection (and changes restricted-profile filtering).
            let effective_package = if substitute_target_package {
                Some(package_name.to_owned())
            } else {
                query
                    .op_package_name
                    .as_deref()
                    .or(query.package_name.as_deref())
                    .map(str::to_owned)
            };
            (effective_uid, effective_package)
        } else {
            let calling_package = query
                .package_name
                .as_deref()
                .or(query.op_package_name.as_deref())
                .map(str::to_owned)
                .or_else(|| {
                    self.oldest_target_package_for_uid(caller.uid)
                        .ok()
                        .flatten()
                });
            (caller.uid, calling_package)
        };
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let accounts = match early_accounts { Some(accounts) => accounts,
            None => self.user_accounts(query.user_id)? };
        let cache = accounts.cache();
        let mut candidates = Vec::new();
        for (account_type, records) in &cache.accounts_by_type {
            if !account_types.contains(account_type)
                || query
                    .account_type
                    .as_ref()
                    .map_or(false, |requested| requested != account_type)
            {
                continue;
            }
            candidates.extend(records.iter().map(|record| record.account.clone()));
        }
        let Some(package_name) = calling_package.as_deref() else {
            return Ok(Vec::new());
        };
        let mut visible = Vec::new();
        for account in candidates {
            let visibility =
                self.resolve_visibility_with_cache(&account, package_name, query.user_id, &cache)?;
            if is_visible(visibility)
                || (query.include_user_managed_not_visible
                    && visibility == VISIBILITY_USER_MANAGED_NOT_VISIBLE)
            {
                visible.push(account);
            }
        }
        drop(cache);
        self.filter_shared_accounts(&accounts, visible, calling_uid, calling_package.as_deref())
    }

    pub fn authenticator_types(
        &self,
        caller: AccountCaller,
        user_id: u32,
    ) -> Result<Vec<AuthenticatorServiceDescription>, AccountError> {
        self.enforce_cross_user(caller, user_id)?;
        self.ensure_authenticator_services_resolved(user_id)?;
        let mut descriptions = Vec::new();
        for service in self.authenticators.services(user_id) {
            if self
                .environment
                .can_access_package(&service.description.package_name, caller.uid, user_id)?
            {
                descriptions.push(service.description);
            }
        }
        Ok(descriptions)
    }

    pub fn add_account_explicit(
        &self,
        caller: AccountCaller,
        mut account: Account,
        password: Option<&str>,
        extras: BTreeMap<String, Option<String>>,
        visibility: BTreeMap<String, i32>,
        _op_package_name: Option<&str>,
    ) -> Result<Option<Account>, AccountError> {
        validate_account_for_insert(&account)?;
        if !self.is_account_managed_by_caller(
            &account.account_type,
            caller.uid,
            caller.user_id(),
        )? {
            return Err(AccountError::Security(format!(
                "UID {} cannot explicitly add accounts of type {}",
                caller.uid, account.account_type
            )));
        }
        let user_id = caller.user_id();
        let accounts = self.user_accounts(user_id)?;
        if !lock(&self.unlocked_users).contains(&user_id) {
            return Ok(None);
        }
        let mut db = accounts.db();
        let mut cache = accounts.cache();
        if db.account_count()? > MAX_ACCOUNTS_PER_USER {
            return Ok(None);
        }
        // addAccountInternal ignores a false return from its per-entry visibility update: an
        // inaccessible package simply receives no row, while the account insert still commits.
        // Do not turn one filtered package into a Native-only failure of the whole account add.
        let mut accepted_visibility = BTreeMap::new();
        for (package_name, value) in visibility {
            if is_special_package_key(&package_name)
                || self
                    .environment
                    .can_access_package(&package_name, caller.uid, user_id)?
            {
                accepted_visibility.insert(package_name, value);
            }
        }
        let Some(account_id) = db.add_account(
            &account,
            password,
            &extras,
            &accepted_visibility,
            self.environment.now_epoch_millis(),
        )?
        else {
            return Ok(None);
        };
        account.access_id = Some(Uuid::new_v4().to_string());
        cache
            .accounts_by_type
            .get_or_insert_default(account.account_type.clone())
            .push(AccountRecord {
                id: account_id,
                account: account.clone(),
                previous_name: None,
                last_password_entry_time_millis: self.environment.now_epoch_millis(),
            });
        cache.user_data.insert(account_key(&account), extras);
        cache.visibility.insert(account_key(&account), accepted_visibility);
        drop(cache);
        drop(db);
        // AccountManagerService mirrors a parent account into its linked restricted profiles.
        // A failed child-side operation must not report the already-committed parent insert as a
        // failed add; the child will retry from its DE shared-account row on unlock.
        let _ = self.add_account_to_linked_restricted_users(&account, user_id, caller.uid);
        self.post_debug(
            user_id,
            account_id,
            DEBUG_ACTION_ACCOUNT_ADD,
            "accounts",
            caller.uid,
        )?;
        self.notify_account_changed(&accounts, &account, "addAccount")?;
        Ok(Some(account))
    }

    pub fn remove_account_explicit(
        &self,
        caller: AccountCaller,
        account: &Account,
    ) -> Result<bool, AccountError> {
        account.validate()?;
        let user_id = caller.user_id();
        if !self.is_account_managed_by_caller(&account.account_type, caller.uid, user_id)? {
            return Err(AccountError::Security(format!(
                "UID {} cannot remove accounts of type {}",
                caller.uid, account.account_type
            )));
        }
        let accounts = self.user_accounts(user_id)?;
        let account_id = accounts.db()
            .find_de_account_id(account)?
            .unwrap_or(-1);
        // AccountManagerService records the API invocation before the DE/CE transaction. The
        // later internal removal record denotes the actual state change and is intentionally
        // separate from this explicit-call audit entry.
        self.post_debug(
            user_id,
            account_id,
            DEBUG_ACTION_CALLED_ACCOUNT_REMOVE,
            "accounts",
            caller.uid,
        )?;
        self.remove_account_internal(user_id, account, caller.uid, false)
    }

    pub fn rename_account(
        &self,
        caller: AccountCaller,
        account: &Account,
        new_name: &str,
    ) -> Result<Option<Account>, AccountError> {
        account.validate()?;
        if new_name.is_empty() || new_name.encode_utf16().count() > crate::native_account_state::model::MAX_ACCOUNT_LENGTH
        {
            return Err(AccountError::InvalidArgument(
                "new account name is empty or too long".to_owned(),
            ));
        }
        let user_id = caller.user_id();
        if !self.is_account_managed_by_caller(&account.account_type, caller.uid, user_id)? {
            return Err(AccountError::Security(format!(
                "UID {} cannot rename accounts of type {}",
                caller.uid, account.account_type
            )));
        }
        if !lock(&self.unlocked_users).contains(&user_id) {
            return Ok(None);
        }
        self.rename_account_internal(user_id, account, new_name, caller.uid)
    }

    fn rename_account_internal(
        &self,
        user_id: u32,
        account: &Account,
        new_name: &str,
        calling_uid: u32,
    ) -> Result<Option<Account>, AccountError> {
        if !lock(&self.unlocked_users).contains(&user_id) {
            return Ok(None);
        }
        let accounts = self.user_accounts(user_id)?;
        let mut db = accounts.db();
        let mut cache = accounts.cache();
        let removed_receivers = self.visible_account_removed_receivers(user_id, account, &cache)?;
        let Some(mut renamed) = db.rename_account(account, new_name)? else {
            return Ok(None);
        };
        let account_id = replace_cached_account(&mut cache, account, &mut renamed)?;
        drop(cache);
        drop(db);
        let _ =
            self.rename_account_in_linked_restricted_users(account, new_name, user_id, calling_uid);
        self.post_debug(
            user_id,
            account_id,
            DEBUG_ACTION_ACCOUNT_RENAME,
            "accounts",
            calling_uid,
        )?;
        // AOSP treats a rename as removal of the old account for applications that registered
        // ACTION_ACCOUNT_REMOVED, in addition to the accounts-changed notification for the new
        // identity.
self.emit_notification(AccountNotificationEffect::CancelSignin {
            user_id,
            account: account.clone(),
        })?;
        self.notify_account_changed(&accounts, &renamed, "renameAccount")?;
self.emit_broadcast(AccountBroadcastEffect::AccountRemoved {
            user_id,
            account: account.clone(),
            packages: removed_receivers,
            use_case: "renameAccount",
        })?;
        Ok(Some(renamed))
    }

    pub fn password(
        &self,
        caller: AccountCaller,
        account: &Account,
    ) -> Result<Option<String>, AccountError> {
        self.enforce_managed_account(caller, account)?;
        if !lock(&self.unlocked_users).contains(&caller.user_id()) {
            return Ok(None);
        }
        lock(&self.user_accounts(caller.user_id())?.db).password(account)
    }

    pub fn previous_name(
        &self,
        caller: AccountCaller,
        account: &Account,
    ) -> Result<Option<String>, AccountError> {
        account.validate()?;
        lock(&self.user_accounts(caller.user_id())?.db).previous_name(account)
    }

    pub fn account_authenticated(
        &self,
        caller: AccountCaller,
        account: &Account,
    ) -> Result<bool, AccountError> {
        self.enforce_managed_account(caller, account)?;
        let user_id = caller.user_id();
        if !self.can_user_modify_accounts(user_id, caller.uid)?
            || !self.can_user_modify_accounts_for_type(
                user_id,
                &account.account_type,
                caller.uid,
            )?
        {
            return Ok(false);
        }
        let accounts = self.user_accounts(user_id)?;
        let updated = accounts.db()
            .update_last_authenticated_time(account, self.environment.now_epoch_millis())?;
        Ok(updated)
    }

    pub fn set_password(
        &self,
        caller: AccountCaller,
        account: &Account,
        password: Option<&str>,
    ) -> Result<bool, AccountError> {
        self.enforce_managed_account(caller, account)?;
        if !lock(&self.unlocked_users).contains(&caller.user_id()) {
            return Ok(false);
        }
        let accounts = self.user_accounts(caller.user_id())?;
        let mut db = accounts.db();
        let mut cache = accounts.cache();
        if !db.set_password(account, password)? {
            return Ok(false);
        }
        cache.auth_tokens.remove(&account_key(account));
        cache.custom_tokens.remove_account(account);
        drop(cache);
        drop(db);
        self.post_debug(
            caller.user_id(),
            -1,
            if matches!(password, Some(password) if !password.is_empty()) {
                crate::native_account_state::database::DEBUG_ACTION_SET_PASSWORD
            } else {
                crate::native_account_state::database::DEBUG_ACTION_CLEAR_PASSWORD
            },
            "accounts",
            caller.uid,
        )?;
        self.notify_account_changed(&accounts, account, "setPassword")?;
        Ok(true)
    }

    pub fn user_data(
        &self,
        caller: AccountCaller,
        account: &Account,
        key: &str,
    ) -> Result<Option<String>, AccountError> {
        self.enforce_managed_account(caller, account)?;
        if !lock(&self.unlocked_users).contains(&caller.user_id()) {
            return Ok(None);
        }
        let accounts = self.user_accounts(caller.user_id())?;
        let db = accounts.db();
        let mut cache = accounts.cache();
        if let Some(values) = cache.user_data.get(&account_key(account)) {
            if let Some(value) = values.get(key) {
                return Ok(value.clone());
            }
        }
        let value = db.user_data(account, key)?;
        cache
            .user_data
            .entry(account_key(account))
            .or_default()
            .insert(key.to_owned(), value.clone());
        Ok(value)
    }

    pub fn set_user_data(
        &self,
        caller: AccountCaller,
        account: &Account,
        key: &str,
        value: Option<&str>,
    ) -> Result<bool, AccountError> {
        self.enforce_managed_account(caller, account)?;
        if !lock(&self.unlocked_users).contains(&caller.user_id()) {
            return Ok(false);
        }
        let accounts = self.user_accounts(caller.user_id())?;
        let mut db = accounts.db();
        let mut cache = accounts.cache();
        if !db.set_user_data(account, key, value)? {
            return Ok(false);
        }
        cache
            .user_data
            .entry(account_key(account))
            .or_default()
            .insert(key.to_owned(), value.map(str::to_owned));
        Ok(true)
    }

    pub fn peek_auth_token(
        &self,
        caller: AccountCaller,
        account: &Account,
        token_type: &str,
    ) -> Result<Option<String>, AccountError> {
        self.enforce_managed_account(caller, account)?;
        self.read_auth_token_internal(caller.user_id(), account, token_type)
    }

    fn read_auth_token_internal(
        &self,
        user_id: u32,
        account: &Account,
        token_type: &str,
    ) -> Result<Option<String>, AccountError> {
        if !lock(&self.unlocked_users).contains(&user_id) {
            return Ok(None);
        }
        let accounts = self.user_accounts(user_id)?;
        let db = accounts.db();
        let mut cache = accounts.cache();
        if let Some(tokens) = cache.auth_tokens.get(&account_key(account)) {
            if let Some(token) = tokens.get(token_type) {
                return Ok(token.clone());
            }
        }
        let token = db.auth_token(account, token_type)?;
        cache
            .auth_tokens
            .entry(account_key(account))
            .or_default()
            .insert(token_type.to_owned(), token.clone());
        Ok(token)
    }

    pub fn set_auth_token(
        &self,
        caller: AccountCaller,
        account: &Account,
        token_type: &str,
        auth_token: Option<&str>,
    ) -> Result<bool, AccountError> {
        self.enforce_managed_account(caller, account)?;
        self.save_auth_token_internal(caller.user_id(), account, token_type, auth_token)
    }

    fn save_auth_token_internal(
        &self,
        user_id: u32,
        account: &Account,
        token_type: &str,
        auth_token: Option<&str>,
    ) -> Result<bool, AccountError> {
        if !lock(&self.unlocked_users).contains(&user_id) {
            return Ok(false);
        }
        let accounts = self.user_accounts(user_id)?;
        let mut db = accounts.db();
        let mut cache = accounts.cache();
        if !db.set_auth_token(account, token_type, auth_token)? {
            return Ok(false);
        }
        cache
            .auth_tokens
            .entry(account_key(account))
            .or_default()
            .insert(token_type.to_owned(), auth_token.map(str::to_owned));
        Ok(true)
    }

    pub fn invalidate_auth_token(
        &self,
        caller: AccountCaller,
        account_type: &str,
        auth_token: &str,
    ) -> Result<(), AccountError> {
        // API-34 AccountManagerService.invalidateAuthToken deliberately has no
        // `isAccountManagedByCaller` gate.  It takes the Binder caller's user, clears
        // identity, and invalidates matching bearer tokens from that user's database/cache.
        // Keeping the managed-authenticator check here made a valid client-side invalidation
        // spuriously fail with SECURITY instead of preserving the platform operation.
        let user_unlocked = lock(&self.unlocked_users).contains(&caller.user_id());
        let accounts = self.user_accounts(caller.user_id())?;
        let mut db = accounts.db();
        let mut cache = accounts.cache();
        if user_unlocked {
            for (account, token_type) in db.invalidate_auth_token(account_type, auth_token)? {
                if let Some(tokens) = cache.auth_tokens.get_mut(&account) {
                    tokens.remove(&token_type);
                }
            }
        }
        cache.custom_tokens.remove_token(account_type, auth_token);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn cache_custom_auth_token(
        &self,
        user_id: u32,
        account: &Account,
        token: Option<&str>,
        token_type: &str,
        package_name: &str,
        signature_digest: &[u8],
        expiry_epoch_millis: i64,
    ) -> Result<(), AccountError> {
        let accounts = self.user_accounts(user_id)?;
        accounts.cache().custom_tokens.put(
            account,
            token,
            token_type,
            package_name,
            signature_digest,
            expiry_epoch_millis,
            self.environment.now_epoch_millis(),
        );
        Ok(())
    }

    pub fn custom_auth_token(
        &self,
        user_id: u32,
        account: &Account,
        token_type: &str,
        package_name: &str,
        signature_digest: &[u8],
    ) -> Result<Option<crate::native_account_state::token_cache::CachedToken>, AccountError> {
        let accounts = self.user_accounts(user_id)?;
        let result = accounts.cache().custom_tokens.get(
            account,
            token_type,
            package_name,
            signature_digest,
            self.environment.now_epoch_millis(),
        );
        Ok(result)
    }
}

impl AccountAuthority {
    pub fn account_visibility(
        &self,
        caller: AccountCaller,
        account: &Account,
        package_name: &str,
        user_id: u32,
    ) -> Result<i32, AccountError> {
        self.enforce_cross_user(caller, user_id)?;
        if !self.calling_uid_has_system_package(caller.uid, user_id)?
            && !self.is_account_managed_by_caller(&account.account_type, caller.uid, user_id)?
        {
            return Err(AccountError::Security(format!(
                "UID {} cannot inspect visibility for type {}",
                caller.uid, account.account_type
            )));
        }
        let accounts = self.user_accounts(user_id)?;
        let cache = accounts.cache();
        if package_name == PACKAGE_NAME_KEY_LEGACY_VISIBLE {
            return Ok(stored_visibility(&cache, account, package_name)
                .unwrap_or(VISIBILITY_USER_MANAGED_VISIBLE));
        }
        if package_name == PACKAGE_NAME_KEY_LEGACY_NOT_VISIBLE {
            return Ok(stored_visibility(&cache, account, package_name)
                .unwrap_or(VISIBILITY_USER_MANAGED_NOT_VISIBLE));
        }
        if !self
            .environment
            .can_access_package(package_name, caller.uid, user_id)?
        {
            return Ok(VISIBILITY_NOT_VISIBLE);
        }
        self.resolve_visibility_with_cache(account, package_name, user_id, &cache)
    }

    pub fn packages_and_visibility_for_account(
        &self,
        caller: AccountCaller,
        account: &Account,
        user_id: u32,
    ) -> Result<BTreeMap<String, i32>, AccountError> {
        self.enforce_cross_user(caller, user_id)?;
        if !self.calling_uid_has_system_package(caller.uid, user_id)?
            && !self.is_account_managed_by_caller(&account.account_type, caller.uid, user_id)?
        {
            return Err(AccountError::Security(format!(
                "UID {} cannot inspect account visibility",
                caller.uid
            )));
        }
        Ok(lock(&self.user_accounts(user_id)?.cache)
            .visibility
            .get(&account_key(account))
            .cloned()
            .unwrap_or_default())
    }

    pub fn accounts_and_visibility_for_package(
        &self,
        caller: AccountCaller,
        package_name: &str,
        account_type: Option<&str>,
        user_id: u32,
    ) -> Result<Vec<(Account, i32)>, AccountError> {
        self.enforce_cross_user(caller, user_id)?;
        let managed_types = self.types_for_caller(caller.uid, user_id, false)?;
        if account_type.map_or(false, |account_type| {
            !managed_types.iter().any(|item| item == account_type)
        }) || (account_type.is_none() && !is_system_caller(caller))
        {
            return Err(AccountError::Security(format!(
                "UID {} cannot inspect package account visibility",
                caller.uid
            )));
        }
        if !self
            .environment
            .can_access_package(package_name, caller.uid, user_id)?
        {
            return Ok(Vec::new());
        }
        let accounts = self.user_accounts(user_id)?;
        let cache = accounts.cache();
        let types = account_type
            .map(|account_type| vec![account_type.to_owned()])
            .unwrap_or(managed_types);
        let mut result = Vec::new();
        for account_type in types {
            if let Some(records) = cache.accounts_by_type.get(&account_type) {
                for record in records {
                    result.push((
                        record.account.clone(),
                        self.resolve_visibility_with_cache(
                            &record.account,
                            package_name,
                            user_id,
                            &cache,
                        )?,
                    ));
                }
            }
        }
        drop(cache);
        let visible_accounts = self.filter_shared_accounts(
            &accounts,
            result.iter().map(|(account, _)| account.clone()).collect(),
            caller.uid,
            Some(package_name),
        )?;
        let allowed = visible_accounts
            .into_iter()
            .map(|account| account_key(&account))
            .collect::<BTreeSet<_>>();
        result.retain(|(account, _)| allowed.contains(&account_key(account)));
        Ok(result)
    }

    pub fn set_account_visibility(
        &self,
        caller: AccountCaller,
        account: &Account,
        package_name: &str,
        new_visibility: i32,
        user_id: u32,
    ) -> Result<bool, AccountError> {
        self.enforce_cross_user(caller, user_id)?;
        if !self.calling_uid_has_system_package(caller.uid, user_id)?
            && !self.is_account_managed_by_caller(&account.account_type, caller.uid, user_id)?
        {
            return Err(AccountError::Security(format!(
                "UID {} cannot change account visibility",
                caller.uid
            )));
        }
        let accounts = self.user_accounts(user_id)?;
        let mut db = accounts.db();
        let mut cache = accounts.cache();
        let special_package_key = is_special_package_key(package_name);
        if !special_package_key
            && !self
                .environment
                .can_access_package(package_name, caller.uid, user_id)?
        {
            return Ok(false);
        }
        // AccountManagerService snapshots every subscribed package for a legacy visibility key,
        // but only the named package for a normal key. The snapshot is evaluated as
        // system_server, not as the mutating authenticator, because it drives broadcasts to
        // third-party receivers.
        let old_visibilities = if special_package_key {
            self.requesting_packages(account, &accounts, &cache)?
        } else {
            vec![(
                package_name.to_owned(),
                self.resolve_visibility_with_cache(account, package_name, user_id, &cache)?,
            )]
        };
        let account_removed_receivers = if special_package_key {
            self.visible_account_removed_receivers(user_id, account, &cache)?
        } else {
            self.visible_account_removed_receivers(user_id, account, &cache)?
                .into_iter()
                .filter(|receiver| receiver == package_name)
                .collect::<Vec<_>>()
        };
        if !db.set_visibility(account, package_name, new_visibility)? {
            return Ok(false);
        }
        cache
            .visibility
            .entry(account_key(account))
            .or_default()
            .insert(package_name.to_owned(), new_visibility);
        let mut visibility_changed_packages = Vec::new();
        for (target_package, old_visibility) in old_visibilities {
            // Keep the platform's argument identity here. In the legacy-key branch Android
            // resolves `packageName` (the key being updated), then notifies each subscribed
            // package whose saved projection differs; it does not resolve each map key.
            let current_visibility =
                self.resolve_visibility_with_cache(account, package_name, user_id, &cache)?;
            if is_visible(old_visibility) != is_visible(current_visibility) {
                visibility_changed_packages.push(target_package);
            }
        }
        drop(cache);
        drop(db);
        for package_name in visibility_changed_packages {
self.emit_broadcast(AccountBroadcastEffect::VisibleAccountsChanged {
                user_id,
                package_name,
                account_type: account.account_type.clone(),
            })?;
        }
        if !account_removed_receivers.is_empty() {
self.emit_broadcast(AccountBroadcastEffect::AccountRemoved {
                user_id,
                account: account.clone(),
                packages: account_removed_receivers,
                use_case: "setAccountVisibility",
            })?;
        }
        self.emit_broadcast(AccountBroadcastEffect::AccountsChanged {
            user_id, account_type: account.account_type.clone(),
            packages: Vec::new(), use_case: "setAccountVisibility",
        })?;
        Ok(true)
    }

    pub fn has_account_access(
        &self,
        account: &Account,
        package_name: Option<&str>,
        uid: u32,
        user_id: u32,
    ) -> Result<bool, AccountError> {
        account.validate()?;
        if uid / PER_USER_RANGE != user_id {
            return Ok(false);
        }
        let package_name = match package_name {
            Some(package_name) => {
                if self
                    .environment
                    .package(user_id, package_name)?
                    .map_or(true, |package| package.uid != uid)
                {
                    return Ok(false);
                }
                package_name.to_owned()
            }
            None => match self.oldest_target_package_for_uid(uid)? {
                Some(package_name) => package_name,
                None => return Ok(false),
            },
        };
        if self.permission_is_granted(account, None, uid, user_id)? {
            return Ok(true);
        }
        let accounts = self.user_accounts(user_id)?;
        let cache = accounts.cache();
        Ok(is_visible(self.resolve_visibility_with_cache(
            account,
            &package_name,
            user_id,
            &cache,
        )?))
    }

    pub fn create_request_account_access_intent(
        &self,
        caller: AccountCaller,
        account: &Account,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<AuthenticatorIntent>, AccountError> {
        self.enforce_system(caller)?;
        account.validate()?;
        self.user_accounts(user_id)?;
        let Some(package) = self
            .environment
            .package(user_id, package_name)?
        else {
            return Ok(None);
        };
        Ok(Some(credentials_permission_intent(
            account,
            ACCOUNT_ACCESS_TOKEN_TYPE,
            package.uid,
            Some(package_name),
            None,
            false,
        )))
    }

    /// Native `AccountManagerInternal.requestAccountAccess` handoff used by SyncManager and other
    /// in-process system_server consumers. The D06 notification/D09 permission UI is emitted as a
    /// real owner effect; no probe or synthetic approval path is used.
    pub fn request_account_access(
        &self,
        account: &Account,
        package_name: &str,
        user_id: i32,
        callback: Arc<dyn AccountAccessRequestCallback>,
    ) -> Result<(), AccountError> {
        if user_id < 0 {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "AccountManagerService", "user id must be concrete");
            return Ok(());
        }
        let user_id = user_id as u32;
        account.validate()?;
        let accounts = self.user_accounts(user_id)?;
        let visibility = {
            let cache = accounts.cache();
            self.resolve_visibility_with_cache(account, package_name, user_id, &cache)?
        };
        if visibility == VISIBILITY_NOT_VISIBLE {
            // API-34 deliberately neither invokes the callback nor posts a notification.
            return Ok(());
        }
        let Some(package) = self
            .environment
            .package(user_id, package_name)?
        else {
            return Ok(());
        };
        if self.has_account_access(account, Some(package_name), package.uid, user_id)? {
            return callback.on_account_access_result(true);
        }

        // No grant/UI/notification is synthesized while that original Activity is outside
        // the admitted runtime window. In particular do not retain a callback as if the
        // notification had been successfully delivered when no real consumer can complete it.
        if self.ui.is_none() || self.notifications.is_none() {
            return Err(AccountError::NotReady(
                "Account access request requires the unadmitted GrantCredentialsPermissionActivity/notification path".to_owned()));
        }

        let request_id = self.next_session_id.fetch_add(1, Ordering::Relaxed);
        let request = PendingAccessRequest {
            account: account.clone(),
            uid: package.uid,
            user_id,
            callback,
        };
        if lock(&self.pending_access_requests)
            .insert(request_id, request)
            .is_some()
        {
            return Err(AccountError::NotReady(
                "Account access-request identity wrapped while active".to_owned(),
            ));
        }
        let intent = credentials_permission_intent(
            account,
            ACCOUNT_ACCESS_TOKEN_TYPE,
            package.uid,
            Some(package_name),
            Some(request_id),
            false,
        );
self.emit_notification(AccountNotificationEffect::AccountAccessRequest {
            user_id,
            account: account.clone(),
            package_name: package_name.to_owned(),
            uid: package.uid,
            intent,
        })?;
        Ok(())
    }

    pub fn update_account_permission(
        &self,
        caller: AccountCaller,
        account: &Account,
        token_type: &str,
        uid: u32,
        value: bool,
        user_id: u32,
    ) -> Result<(), AccountError> {
        self.enforce_system(caller)?;
        account.validate()?;
        if uid / PER_USER_RANGE != user_id {
            return Err(AccountError::InvalidArgument(format!(
                "UID {uid} does not belong to user {user_id}"
            )));
        }
        let accounts = self.user_accounts(user_id)?;
        let mut db = accounts.db();
        let _cache = accounts.cache();
        db.set_grant(account, token_type, uid, value)?;
        drop(_cache);
        drop(db);
self.emit_notification(AccountNotificationEffect::CancelAccessRequest {
            user_id,
            account: account.clone(),
            uid,
        })?;
        self.notify_app_permission_changed(account, uid);
        Ok(())
    }

    pub fn on_account_accessed(
        &self,
        caller: AccountCaller,
        access_id: &str,
    ) -> Result<(), AccountError> {
        if is_system_caller(caller) {
            return Ok(());
        }
        let user_id = caller.user_id();
        let accounts = self.user_accounts(user_id)?;
        let account = accounts.cache()
            .accounts_by_type
            .values()
            .flatten()
            .find(|record| record.account.access_id.as_deref() == Some(access_id))
            .map(|record| record.account.clone());
        let Some(account) = account else {
            return Ok(());
        };
        if !self.has_account_access(&account, None, caller.uid, user_id)? {
            accounts.db().set_grant(&account, ACCOUNT_ACCESS_TOKEN_TYPE, caller.uid, true)?;
self.emit_notification(AccountNotificationEffect::CancelAccessRequest {
                user_id,
                account: account.clone(),
                uid: caller.uid,
            })?;
            self.notify_app_permission_changed(&account, caller.uid);
        }
        Ok(())
    }

    pub fn add_app_permission_change_listener(
        &self,
        listener: Arc<dyn AppPermissionChangeListener>,
    ) {
        lock(&self.app_permission_listeners).push(listener);
    }

    pub fn add_shared_account(
        &self,
        caller: AccountCaller,
        account: &Account,
        user_id: u32,
    ) -> Result<bool, AccountError> {
        self.enforce_manage_users(caller)?;
        self.enforce_cross_user(caller, user_id)?;
        self.add_shared_account_internal(account, user_id, caller.uid)
    }

    pub fn add_shared_accounts_from_parent_user(
        &self,
        caller: AccountCaller,
        parent_user_id: u32,
        user_id: u32,
        op_package_name: &str,
    ) -> Result<(), AccountError> {
        self.enforce_manage_users(caller)?;
        self.enforce_cross_user(caller, parent_user_id)?;
        self.enforce_cross_user(caller, user_id)?;
        self.enforce_package(caller.uid, op_package_name)?;
        let query = AccountQuery {
            kind: AccountQueryKind::Visible,
            user_id: parent_user_id,
            account_type: None,
            package_name: Some(op_package_name.to_owned()),
            op_package_name: Some(op_package_name.to_owned()),
            package_uid: Some(caller.uid),
            features: Vec::new(),
            include_user_managed_not_visible: false,
        };
        for account in self.query_accounts(caller, &query)? {
            self.add_shared_account(caller, &account, user_id)?;
        }
        Ok(())
    }

    pub fn remove_shared_account(
        &self,
        caller: AccountCaller,
        account: &Account,
        user_id: u32,
    ) -> Result<bool, AccountError> {
        self.enforce_manage_users(caller)?;
        self.enforce_cross_user(caller, user_id)?;
        self.remove_shared_account_internal(account, user_id, caller.uid)
    }

    pub fn rename_shared_account(
        &self,
        caller: AccountCaller,
        account: &Account,
        new_name: &str,
        user_id: u32,
    ) -> Result<bool, AccountError> {
        account.validate()?;
        if new_name.is_empty() || new_name.encode_utf16().count() > crate::native_account_state::model::MAX_ACCOUNT_LENGTH
        {
            return Err(AccountError::InvalidArgument(
                "new account name is empty or too long".to_owned(),
            ));
        }
        self.enforce_manage_users(caller)?;
        self.enforce_cross_user(caller, user_id)?;
        self.rename_shared_account_internal(account, new_name, user_id, caller.uid)
    }

    fn add_shared_account_internal(
        &self,
        account: &Account,
        user_id: u32,
        calling_uid: u32,
    ) -> Result<bool, AccountError> {
        account.validate()?;
        let accounts = self.user_accounts(user_id)?;
        let mut db = accounts.db();
        // `addSharedAccountAsUser` deliberately replaces a pre-existing shared row before it
        // inserts. This keeps the row lifecycle and retry behavior of AccountsDb intact.
        db.remove_shared_account(account)?;
        let Some(account_id) = db.add_shared_account(account)? else {
            return Ok(false);
        };
        drop(db);
        self.post_debug(
            user_id,
            account_id,
            DEBUG_ACTION_ACCOUNT_ADD,
            "shared_accounts",
            calling_uid,
        )?;
        Ok(true)
    }

    fn remove_shared_account_internal(
        &self,
        account: &Account,
        user_id: u32,
        calling_uid: u32,
    ) -> Result<bool, AccountError> {
        account.validate()?;
        let accounts = self.user_accounts(user_id)?;
        let mut db = accounts.db();
        let account_id = db.find_shared_account_id(account)?;
        let removed = db.remove_shared_account(account)?;
        drop(db);
        if removed {
            self.post_debug(
                user_id,
                account_id.unwrap_or(-1),
                DEBUG_ACTION_ACCOUNT_REMOVE,
                "shared_accounts",
                calling_uid,
            )?;
            self.remove_account_internal(user_id, account, calling_uid, false)?;
        }
        Ok(removed)
    }

    fn rename_shared_account_internal(
        &self,
        account: &Account,
        new_name: &str,
        user_id: u32,
        calling_uid: u32,
    ) -> Result<bool, AccountError> {
        account.validate()?;
        let accounts = self.user_accounts(user_id)?;
        let mut db = accounts.db();
        let account_id = db.find_shared_account_id(account)?;
        let renamed = db.rename_shared_account(account, new_name)?;
        drop(db);
        if renamed {
            self.post_debug(
                user_id,
                account_id.unwrap_or(-1),
                DEBUG_ACTION_ACCOUNT_RENAME,
                "shared_accounts",
                calling_uid,
            )?;
            let _ = self.rename_account_internal(user_id, account, new_name, calling_uid)?;
        }
        Ok(renamed)
    }

    fn linked_restricted_user_ids(
        &self,
        parent_user_id: u32,
        alive_only: bool,
    ) -> Result<Vec<u32>, AccountError> {
        if !self
            .environment
            .user_can_have_profile(parent_user_id)?
        {
            return Ok(Vec::new());
        }
        let mut users = Vec::new();
        let user_ids = if alive_only {
            self.environment.alive_user_ids()?
        } else {
            self.environment.all_user_ids()?
        };
        for user_id in user_ids {
            if user_id == parent_user_id
                || !self
                    .environment
                    .is_restricted_user(user_id)?
            {
                continue;
            }
            if self
                .environment
                .profile_parent_id(user_id)?
                == Some(parent_user_id)
            {
                users.push(user_id);
            }
        }
        Ok(users)
    }

    fn add_account_to_linked_restricted_users(
        &self,
        account: &Account,
        parent_user_id: u32,
        calling_uid: u32,
    ) -> Result<(), AccountError> {
        // AOSP uses UserManager.getUsers() at add time, rather than getAliveUsers(), so a
        // stopped restricted profile still receives durable shared-account state before unlock.
        for user_id in self.linked_restricted_user_ids(parent_user_id, false)? {
            let _ = self.add_shared_account_internal(account, user_id, calling_uid)?;
            if lock(&self.unlocked_users).contains(&user_id) {
                lock(&self.handler)
                    .clone()
                    .ok_or_else(|| {
                        AccountError::NotReady("Account handler unavailable".to_owned())
                    })?
                    .post_copy_shared_account(account.clone(), parent_user_id, user_id)?;
            }
        }
        Ok(())
    }

    fn rename_account_in_linked_restricted_users(
        &self,
        account: &Account,
        new_name: &str,
        parent_user_id: u32,
        calling_uid: u32,
    ) -> Result<(), AccountError> {
        for user_id in self.linked_restricted_user_ids(parent_user_id, true)? {
            let _ = self.rename_shared_account_internal(account, new_name, user_id, calling_uid)?;
        }
        Ok(())
    }

    fn remove_account_from_linked_restricted_users(
        &self,
        account: &Account,
        parent_user_id: u32,
        calling_uid: u32,
    ) -> Result<(), AccountError> {
        for user_id in self.linked_restricted_user_ids(parent_user_id, true)? {
            let _ = self.remove_shared_account_internal(account, user_id, calling_uid)?;
        }
        Ok(())
    }

    pub fn shared_accounts(
        &self,
        caller: AccountCaller,
        user_id: u32,
    ) -> Result<Vec<Account>, AccountError> {
        self.enforce_manage_users(caller)?;
        self.enforce_cross_user(caller, user_id)?;
        let accounts = self.user_accounts(user_id)?;
        let db = accounts.db();
        db.shared_accounts()
    }

    pub fn some_user_has_account(
        &self,
        caller: AccountCaller,
        account: &Account,
    ) -> Result<bool, AccountError> {
        self.enforce_system(caller)?;
        account.validate()?;
        for user_id in self
            .environment
            .alive_user_ids()?
        {
            let accounts = self.user_accounts(user_id)?;
            if accounts.cache()
                .accounts_by_type
                .get(&account.account_type)
                .map_or(false, |records| {
                    records.iter().any(|record| record.account == *account)
                })
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Original registerAccountListener: checkPackage under the caller identity,
    /// then clear identity and increment each original type/package receiver count.
    /// Null types means a single null type; a nonnull empty array registers no type.
    pub fn register_listener(&self, caller: AccountCaller,
        account_types: Option<&[Option<String>]>, op_package_name: &str)
        -> Result<(), AccountError> {
        self.enforce_package(caller.uid, op_package_name)?;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let accounts = self.user_accounts(caller.user_id())?;
        let all_types = [None];
        let types = account_types.unwrap_or(&all_types);
        let _monitor = accounts.receivers_monitor.enter();
        for account_type in types {
            let key = AccountTypeKey(account_type.clone());
            let receivers=&accounts.receivers;
            // The nested map's V is a primitive reference count.
            if receivers.get_key(&key).is_none(){receivers.put(key.clone(),unsafe { JavaMap::new() }).map_err(AccountError::from_callback_failure)?;}
            let packages=receivers.get_key(&key).expect("original receiver type");
            let count=packages.get_key(op_package_name).unwrap_or(0);
            packages.put(op_package_name.to_owned(),count.wrapping_add(1)).map_err(AccountError::from_callback_failure)?;
        }
        Ok(())
    }

    /// Original unregisterAccountListener. A later bad type throws after retaining
    /// any earlier decrements; no registration ID, callback Binder, retry or death hook exists.
    pub fn unregister_listener(&self, caller: AccountCaller,
        account_types: Option<&[Option<String>]>, op_package_name: &str)
        -> Result<(), AccountError> {
        self.enforce_package(caller.uid, op_package_name)?;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let accounts = self.user_accounts(caller.user_id())?;
        let all_types = [None];
        let types = account_types.unwrap_or(&all_types);
        let _monitor = accounts.receivers_monitor.enter();
        for account_type in types {
            let packages=accounts.receivers.get_key(&AccountTypeKey(account_type.clone()));
            let Some(packages)=packages.filter(|packages|packages.get_key(op_package_name).is_some())else{
                return Err(AccountError::InvalidArgument("attempt to unregister wrong receiver".to_owned()));
            };
            let count=packages.get_key(op_package_name).expect("original second receiver lookup");
            if count==1{packages.remove_key(op_package_name).map_err(AccountError::from_callback_failure)?;}
            else{packages.put(op_package_name.to_owned(),count.wrapping_sub(1)).map_err(AccountError::from_callback_failure)?;}
        }
        Ok(())
    }

    pub fn backup_account_access_grants(
        &self,
        caller: AccountCaller,
        user_id: u32,
    ) -> Result<Option<Vec<u8>>, AccountError> {
        self.enforce_system(caller)?;
        let _backup_guard = lock(&self.backup_operation_lock);
        let accounts = self.user_accounts(user_id)?;
        let grants = accounts.db().all_account_grants()?;
        let mut output = Vec::new();
        for (account_name, uid) in grants {
            for package_name in self
                .environment
                .packages_for_uid(uid)?
            {
                let Some(package) = self
                    .environment
                    .package_signatures(user_id, &package_name)?
                else {
                    continue;
                };
                if let Some(cert_digest) = combined_signature_digest(&package.signing_certificates)
                {
                    output.push(BackupGrant {
                        account_name: account_name.clone(),
                        package_name,
                        cert_digest,
                    });
                }
            }
        }
        write_backup(&output)
    }

    pub fn restore_account_access_grants(
        &self,
        caller: AccountCaller,
        payload: &[u8],
        user_id: u32,
    ) -> Result<(), AccountError> {
        self.enforce_system(caller)?;
        let _backup_guard = lock(&self.backup_operation_lock);
        // AccountManagerBackupHelper catches malformed XML and returns without surfacing a
        // failure through AccountManagerInternal.
        let parsed = match parse_restore(payload, user_id) {
            Ok(parsed) => parsed,
            Err(_) => return Ok(()),
        };
        let mut pending = Vec::new();
        let mut newly_granted = Vec::new();
        for permission in parsed {
            match self.apply_pending_permission(&permission) {
                PendingPermissionApply::Pending => pending.push(permission),
                PendingPermissionApply::AlreadyGranted => {}
                PendingPermissionApply::Granted {
                    account,
                    uid,
                    user_id,
                } => newly_granted.push((account, uid, user_id)),
            }
        }
        let generation = {
            let mut backup = lock(&self.backup);
            backup.pending.extend(pending);
            backup.generation = backup.generation.wrapping_add(1);
            backup.generation
        };
        for (account, uid, applied_user_id) in newly_granted {
self.emit_notification(AccountNotificationEffect::CancelAccessRequest {
                user_id: applied_user_id,
                account,
                uid,
            })?;
        }
        if let Some(handler) = lock(&self.handler).clone() {
            handler.schedule_restore_timeout(
                user_id,
                generation,
                PENDING_RESTORE_TIMEOUT_MILLIS,
            )?;
        }
        Ok(())
    }
}

impl AccountAuthority {
    pub fn copy_account_to_user(
        self: &Arc<Self>,
        caller: AccountCaller,
        account: Account,
        source_user_id: u32,
        target_user_id: u32,
        response: Option<Arc<dyn AccountResponse>>,
    ) -> Result<Option<u64>, AccountError> {
        // AccountManagerService calls isCrossUser(callingUid, USER_ALL), not a pair of
        // source/target comparisons. This requires INTERACT_ACROSS_USERS_FULL even for a
        // same-user copy request and is intentionally not limited to SYSTEM_UID.
        self.enforce_cross_user_all(caller)?;
        self.user_accounts(source_user_id)?;
        self.user_accounts(target_user_id)?;
        let source_response: Arc<dyn AccountResponse> = Arc::new(CloneSourceResponse {
            authority: Arc::downgrade(self),
            account: account.clone(),
            source_user_id,
            target_user_id,
            final_response: response,
        });
        self.begin_authenticator_session(
            caller,
            clone_request(
                AuthenticatorOperation::GetAccountCredentialsForCloning,
                source_user_id,
                account,
                AccountBundle::new(),
                caller,
            ),
            source_response,
        )
    }

    fn continue_copy_account_to_user(
        self: &Arc<Self>,
        caller: AccountCaller,
        account: Account,
        source_user_id: u32,
        target_user_id: u32,
        credentials: AccountBundle,
        response: Option<Arc<dyn AccountResponse>>,
    ) {
        let source_exists = self
            .user_accounts(source_user_id)
            .map(|accounts| {
                accounts.cache()
                    .accounts_by_type
                    .get(&account.account_type)
                    .map_or(false, |records| {
                        records.iter().any(|record| record.account == account)
                    })
            })
            .unwrap_or(false);
        if !source_exists {
            return;
        }
        let target_response: Arc<dyn AccountResponse> = Arc::new(CloneTargetResponse {
            final_response: response,
        });
        let _ = self.begin_authenticator_session(
            caller,
            clone_request(
                AuthenticatorOperation::AddAccountFromCredentials,
                target_user_id,
                account,
                credentials,
                caller,
            ),
            target_response,
        );
    }

    pub fn begin_authenticator_session(
        self: &Arc<Self>,
        caller: AccountCaller,
        request: AuthenticatorRequest,
        response: Arc<dyn AccountResponse>,
    ) -> Result<Option<u64>, AccountError> {
        self.start_authenticator_session(caller, request, response, false)
    }

    fn start_authenticator_session(
        self: &Arc<Self>,
        caller: AccountCaller,
        mut request: AuthenticatorRequest,
        response: Arc<dyn AccountResponse>,
        decrypted_finish: bool,
    ) -> Result<Option<u64>, AccountError> {
        request.caller = caller;
        self.enforce_cross_user(caller, request.user_id)?;
        if request.account_type.is_empty() {
            return Err(AccountError::InvalidArgument(
                "authenticator account type is empty".to_owned(),
            ));
        }
        if let Some(account) = &request.account {
            account.validate()?;
            if account.account_type != request.account_type {
                return Err(AccountError::InvalidArgument(
                    "request account type does not match account".to_owned(),
                ));
            }
        }
        if let Some(package_name) = &request.package_name {
            self.enforce_package(caller.uid, package_name)?;
        }
        if request.operation == AuthenticatorOperation::FinishSession && !decrypted_finish {
            return Err(AccountError::Security(
                "finishSession requires an owner-decrypted session bundle".to_owned(),
            ));
        }
        if matches!(
            request.operation,
            AuthenticatorOperation::GetAuthToken
                | AuthenticatorOperation::UpdateCredentials
                | AuthenticatorOperation::EditProperties
                | AuthenticatorOperation::StartAddAccountSession
                | AuthenticatorOperation::StartUpdateCredentialsSession
                | AuthenticatorOperation::IsCredentialsUpdateSuggested
                | AuthenticatorOperation::GetAuthTokenLabel
        ) && request.user_id != caller.user_id()
        {
            return Err(AccountError::Security(format!(
                "operation {:?} is restricted to calling user {}",
                request.operation,
                caller.user_id()
            )));
        }
        if matches!(
            request.operation,
            AuthenticatorOperation::ConfirmCredentials
                | AuthenticatorOperation::GetAuthToken
                | AuthenticatorOperation::UpdateCredentials
                | AuthenticatorOperation::GetAccountRemovalAllowed
                | AuthenticatorOperation::GetAccountCredentialsForCloning
                | AuthenticatorOperation::AddAccountFromCredentials
                | AuthenticatorOperation::StartUpdateCredentialsSession
                | AuthenticatorOperation::IsCredentialsUpdateSuggested
        ) && request.account.is_none()
        {
            return Err(AccountError::InvalidArgument(format!(
                "operation {:?} requires an account",
                request.operation
            )));
        }
        if matches!(
            request.operation,
            AuthenticatorOperation::GetAuthToken | AuthenticatorOperation::GetAuthTokenLabel
        ) && request
            .auth_token_type
            .as_deref()
            .map_or(true, str::is_empty)
        {
            return Err(AccountError::InvalidArgument(
                "auth token type is empty".to_owned(),
            ));
        }
        if matches!(
            request.operation,
            AuthenticatorOperation::GetAuthToken | AuthenticatorOperation::HasFeatures
        ) && request.package_name.is_none()
        {
            return Err(AccountError::InvalidArgument(
                "calling package is required".to_owned(),
            ));
        }
        if request.operation == AuthenticatorOperation::GetAuthTokenLabel {
            self.enforce_system(caller)?;
        }

        request.strip_auth_token_from_result = matches!(
            request.operation,
            AuthenticatorOperation::AddAccount
                | AuthenticatorOperation::ConfirmCredentials
                | AuthenticatorOperation::UpdateCredentials
                | AuthenticatorOperation::EditProperties
                | AuthenticatorOperation::HasFeatures
                | AuthenticatorOperation::GetAccountRemovalAllowed
                | AuthenticatorOperation::StartAddAccountSession
                | AuthenticatorOperation::StartUpdateCredentialsSession
                | AuthenticatorOperation::FinishSession
        );
        request.auth_details_required =
            request.operation == AuthenticatorOperation::ConfirmCredentials;
        request.update_last_authenticated_time = matches!(
            request.operation,
            AuthenticatorOperation::AddAccount
                | AuthenticatorOperation::ConfirmCredentials
                | AuthenticatorOperation::UpdateCredentials
                | AuthenticatorOperation::StartAddAccountSession
                | AuthenticatorOperation::StartUpdateCredentialsSession
                | AuthenticatorOperation::FinishSession
        );
        if matches!(
            request.operation,
            AuthenticatorOperation::AddAccount
                | AuthenticatorOperation::StartAddAccountSession
                | AuthenticatorOperation::FinishSession
        ) {
            if !self.can_user_modify_accounts(request.user_id, caller.uid)? {
                let _ = response.on_error(
                    ERROR_CODE_USER_RESTRICTED,
                    "User is not allowed to add an account!",
                );
                self.show_cant_add_account(ERROR_CODE_USER_RESTRICTED, request.user_id);
                return Ok(None);
            }
            if !self.can_user_modify_accounts_for_type(
                request.user_id,
                &request.account_type,
                caller.uid,
            )? {
                let _ = response.on_error(
                    ERROR_CODE_MANAGEMENT_DISABLED_FOR_ACCOUNT_TYPE,
                    "User cannot modify accounts of this type (policy).",
                );
                self.show_cant_add_account(
                    ERROR_CODE_MANAGEMENT_DISABLED_FOR_ACCOUNT_TYPE,
                    request.user_id,
                );
                return Ok(None);
            }
        }
        if matches!(request.operation, AuthenticatorOperation::EditProperties)
            && !self.is_account_managed_by_caller(
                &request.account_type,
                caller.uid,
                request.user_id,
            )?
            && !self.calling_uid_has_system_package(caller.uid, request.user_id)?
        {
            return Err(AccountError::Security(format!(
                "UID {} cannot edit authenticator properties for {}",
                caller.uid, request.account_type
            )));
        }
        if request.operation == AuthenticatorOperation::GetAccountRemovalAllowed {
            let account = request.account.as_ref().ok_or_else(|| {
                AccountError::InvalidArgument("remove-account request has no account".to_owned())
            })?;
            if !self.calling_uid_has_system_package(caller.uid, request.user_id)?
                && !self.is_account_managed_by_caller(
                    &account.account_type,
                    caller.uid,
                    request.user_id,
                )?
                && !self.calling_uid_has_profile_owner_package(caller.uid, request.user_id)?
            {
                return Err(AccountError::Security(format!(
                    "UID {} cannot remove accounts of type {}",
                    caller.uid, account.account_type
                )));
            }
            if !self.can_user_modify_accounts(request.user_id, caller.uid)? {
                let _ =
                    response.on_error(ERROR_CODE_USER_RESTRICTED, "User cannot modify accounts");
                return Ok(None);
            }
            if !self.can_user_modify_accounts_for_type(
                request.user_id,
                &account.account_type,
                caller.uid,
            )? {
                let _ = response.on_error(
                    ERROR_CODE_MANAGEMENT_DISABLED_FOR_ACCOUNT_TYPE,
                    "User cannot modify accounts of this type (policy).",
                );
                return Ok(None);
            }
        }
        if matches!(
            request.operation,
            AuthenticatorOperation::GetAccountCredentialsForCloning
                | AuthenticatorOperation::AddAccountFromCredentials
        ) {
            // These authenticator calls are only reachable from copyAccountToUser, whose AOSP
            // gate is INTERACT_ACROSS_USERS_FULL / USER_ALL. Do not substitute a stronger
            // SYSTEM_UID-only policy, and do not allow a direct owner-specific session caller to
            // bypass the original cross-user authority.
            self.enforce_cross_user_all(caller)?;
        }
        request.options.insert(
            "callerUid".to_owned(),
            AccountValue::I64(i64::from(caller.uid)),
        );
        request.options.insert(
            "callerPid".to_owned(),
            AccountValue::I64(i64::from(caller.pid)),
        );
        if request.notify_on_auth_failure {
            request
                .options
                .insert("notifyOnAuthFailure".to_owned(), AccountValue::Bool(true));
        }

        let get_auth_token = if request.operation == AuthenticatorOperation::GetAuthToken {
            let account = request.account.as_ref().cloned().ok_or_else(|| {
                AccountError::InvalidArgument("getAuthToken request has no account".to_owned())
            })?;
            let token_type = request.auth_token_type.as_ref().cloned().ok_or_else(|| {
                AccountError::InvalidArgument("getAuthToken has no token type".to_owned())
            })?;
            let package_name = request.package_name.as_ref().cloned().ok_or_else(|| {
                AccountError::InvalidArgument("getAuthToken has no calling package".to_owned())
            })?;
            let package = self
                .environment
                .package_signatures(request.user_id, &package_name)?
                .ok_or_else(|| {
                    AccountError::Security(format!("calling package {package_name} is missing"))
                })?;
            if package.uid != caller.uid {
                return Err(AccountError::Security(format!(
                    "package {package_name} has UID {}, not calling UID {}",
                    package.uid, caller.uid
                )));
            }
            let signature_digest = package_signature_digest(&package.signing_certificates);
            let custom_tokens = self
                .authenticators
                .service_info(request.user_id, &request.account_type)
                .map_or(false, |service| service.description.custom_tokens);
            let permission_granted = custom_tokens
                || self.permission_is_granted(
                    &account,
                    Some(&token_type),
                    caller.uid,
                    request.user_id,
                )?;

            if !custom_tokens && permission_granted {
                if let Some(token) =
                    self.read_auth_token_internal(request.user_id, &account, &token_type)?
                {
                    let _ = response.on_result(auth_token_result(&account, token, None));
                    return Ok(None);
                }
            }
            if custom_tokens {
                if let Some(token) = self.custom_auth_token(
                    request.user_id,
                    &account,
                    &token_type,
                    &package_name,
                    &signature_digest,
                )? {
                    let _ = response.on_result(auth_token_result(
                        &account,
                        token.token,
                        Some(token.expiry_epoch_millis),
                    ));
                    return Ok(None);
                }
            }
            Some(GetAuthTokenState {
                account,
                token_type,
                package_name,
                signature_digest,
                requesting_uid: caller.uid,
                custom_tokens,
                permission_granted,
            })
        } else {
            None
        };
        if matches!(
            request.operation,
            AuthenticatorOperation::StartAddAccountSession
                | AuthenticatorOperation::StartUpdateCredentialsSession
        ) {
            request.password_forwarding_allowed = request
                .package_name
                .as_deref()
                .map(|package_name| {
                    self.environment.note_caller_permission_and_appop(
                        caller,
                        package_name,
                        &[GET_PASSWORD],
                    )
                })
                .transpose()?
                .unwrap_or(false);
        }

        let accounts = self.user_accounts(request.user_id)?;
        // Keep the AOSP AccountsDb audit trail at the call boundary. Account creation itself
        // records DEBUG_ACTION_ACCOUNT_ADD when the authenticator later performs the explicit
        // insert; these records identify the initiating asynchronous API call.
        let debug_action = match request.operation {
            AuthenticatorOperation::AddAccount => Some(DEBUG_ACTION_CALLED_ACCOUNT_ADD),
            AuthenticatorOperation::StartAddAccountSession => {
                Some(DEBUG_ACTION_CALLED_START_ACCOUNT_ADD)
            }
            AuthenticatorOperation::FinishSession => {
                Some(DEBUG_ACTION_CALLED_ACCOUNT_SESSION_FINISH)
            }
            AuthenticatorOperation::GetAccountRemovalAllowed => {
                Some(DEBUG_ACTION_CALLED_ACCOUNT_REMOVE)
            }
            _ => None,
        };
        if let Some(debug_action) = debug_action {
            let account_id =
                if request.operation == AuthenticatorOperation::GetAccountRemovalAllowed {
                    let account = request.account.as_ref().ok_or_else(|| {
                        AccountError::InvalidArgument(
                            "remove-account request has no account".to_owned(),
                        )
                    })?;
                    accounts.db()
                        .find_de_account_id(account)?
                        .unwrap_or(-1)
                } else {
                    -1
                };
            self.post_debug(
                request.user_id,
                account_id,
                debug_action,
                "accounts",
                caller.uid,
            )?;
        }
        let feature_query = if request.operation == AuthenticatorOperation::HasFeatures
            && request.account.is_none()
        {
            let query = AccountQuery {
                kind: AccountQueryKind::Visible,
                user_id: request.user_id,
                account_type: Some(request.account_type.clone()),
                package_name: request.package_name.clone(),
                op_package_name: request.package_name.clone(),
                package_uid: Some(caller.uid),
                features: Vec::new(),
                include_user_managed_not_visible: false,
            };
            let candidates = self.query_accounts(caller, &query)?;
            if request.required_features.is_empty() {
                let mut bundle = AccountBundle::new();
                bundle.insert("accounts".to_owned(), AccountValue::Accounts(candidates));
                let _ = response.on_result(AuthenticatorResult {
                    payload: native_framework::native_account_wire_types::AuthenticatorResult {
                        bundle,
                        intent: None,
                        session_bundle: None,
                        encrypted_session: Vec::new(),
                    },
                    responder_uid: None,
                });
                return Ok(None);
            }
            Some(FeatureQuery {
                candidates,
                matching: Vec::new(),
                current: 0,
            })
        } else {
            None
        };

        let service = self
            .authenticators
            .service_info(request.user_id, &request.account_type)
            .ok_or_else(|| {
                AccountError::Authenticator(format!(
                    "no authenticator for type {}",
                    request.account_type
                ))
            })?;
        if !lock(&self.unlocked_users).contains(&request.user_id) && !service.direct_boot_aware {
            let _ = response.on_error(ERROR_CODE_REMOTE_EXCEPTION, "bind failure");
            return Ok(None);
        }

        let session_id = self.next_session_id.fetch_add(1, Ordering::Relaxed);
        let response_for_start = response.clone();
        let session = Arc::new(Mutex::new(SessionRecord {
            id: session_id,
            request: request.clone(),
            authenticator_uid: service.description.uid,
            creation_elapsed_millis: self.environment.elapsed_realtime_millis(),
            response: Some(response),
            binding: None,
            authenticator: None,
            result_count: 0,
            continued_count: 0,
            error_count: 0,
            feature_query,
            get_auth_token,
        }));
        if lock(&self.sessions)
            .insert(session_id, session.clone())
            .is_some()
        {
            return Err(AccountError::NotReady(
                "Account session identity wrapped while active".to_owned(),
            ));
        }
        response_for_start.on_session_started(session_id);
        let callback: Arc<dyn AuthenticatorConnectionCallback> = Arc::new(SessionConnection {
            authority: Arc::downgrade(self),
            session_id,
        });
        let Some(connector) = self.connector.as_ref() else {
            self.session_error(session_id, ERROR_CODE_REMOTE_EXCEPTION, "bind failure");
            return Ok(Some(session_id));
        };
        let binding = connector.bind(
            request.user_id,
            &service,
            self.authenticators
                .bind_instant_service_allowed(request.user_id)?,
            callback,
        );
        match binding {
            Ok(mut binding) => {
                if lock(&self.sessions).contains_key(&session_id) {
                    lock(&session).binding = Some(binding);
                } else {
                    binding.unbind();
                }
            }
            Err(_) => {
                self.session_error(session_id, ERROR_CODE_REMOTE_EXCEPTION, "bind failure");
            }
        }
        Ok(Some(session_id))
    }

    pub fn finish_authenticator_session(
        self: &Arc<Self>,
        caller: AccountCaller,
        mut request: AuthenticatorRequest,
        response: Arc<dyn AccountResponse>,
    ) -> Result<Option<u64>, AccountError> {
        self.enforce_cross_user(caller, request.user_id)?;
        if request.encrypted_session.is_empty() {
            return Err(AccountError::InvalidArgument(
                "session bundle is empty".to_owned(),
            ));
        }
        if !self.can_user_modify_accounts(request.user_id, caller.uid)? {
            let _ = response.on_error(
                ERROR_CODE_USER_RESTRICTED,
                "User is not allowed to add an account!",
            );
            self.show_cant_add_account(ERROR_CODE_USER_RESTRICTED, request.user_id);
            return Ok(None);
        }
        let mut decrypted = match self.crypto.decrypt_bundle(&request.encrypted_session) {
            Ok(Some(bundle)) => bundle,
            // CryptoHelper's Java path turns all malformed/undecryptable session payloads into
            // an AccountManager BAD_REQUEST callback. They are caller data, not a service
            // failure that may escape through the Binder transaction.
            Ok(None) | Err(_) => {
                let _ =
                    response.on_error(ERROR_CODE_BAD_ARGUMENTS, "failed to decrypt session bundle");
                return Ok(None);
            }
        };
        let Some(AccountValue::String(account_type)) = decrypted.get(KEY_ACCOUNT_TYPE).cloned()
        else {
            let _ = response.on_error(ERROR_CODE_BAD_ARGUMENTS, "accountType is empty");
            return Ok(None);
        };
        if account_type.is_empty() {
            let _ = response.on_error(ERROR_CODE_BAD_ARGUMENTS, "accountType is empty");
            return Ok(None);
        }
        if !self.can_user_modify_accounts_for_type(request.user_id, &account_type, caller.uid)? {
            let _ = response.on_error(
                ERROR_CODE_MANAGEMENT_DISABLED_FOR_ACCOUNT_TYPE,
                "User cannot modify accounts of this type (policy).",
            );
            self.show_cant_add_account(
                ERROR_CODE_MANAGEMENT_DISABLED_FOR_ACCOUNT_TYPE,
                request.user_id,
            );
            return Ok(None);
        }
        for (key, value) in std::mem::take(&mut request.options) {
            decrypted.insert(key, value);
        }
        decrypted.insert(
            "callerUid".to_owned(),
            AccountValue::I64(i64::from(caller.uid)),
        );
        decrypted.insert(
            "callerPid".to_owned(),
            AccountValue::I64(i64::from(caller.pid)),
        );
        request.operation = AuthenticatorOperation::FinishSession;
        request.account_type = account_type;
        request.options = decrypted;
        request.caller = caller;
        request.strip_auth_token_from_result = true;
        request.update_last_authenticated_time = true;
        self.start_authenticator_session(caller, request, response, true)
    }

    pub fn complete_credentials_permission_request(
        &self,
        caller: AccountCaller,
        session_id: u64,
        granted: bool,
    ) -> Result<(), AccountError> {
        self.enforce_system(caller)?;
        if let Some(request) = lock(&self.pending_access_requests).remove(&session_id) {
            let persist_result = (|| {
                let accounts = self.user_accounts(request.user_id)?;
                let mut db = accounts.db();
                let _cache = accounts.cache();
                db.set_grant(
                    &request.account,
                    ACCOUNT_ACCESS_TOKEN_TYPE,
                    request.uid,
                    granted,
                )
                .map(|_| ())
            })();
            if let Err(error) = persist_result {
                // The Java path keeps the PendingIntent/callback usable when the underlying
                // mutation fails by throwing before completion. Restore Native's owner record so
                // a retried UI result cannot be turned into an unknown-session error.
                lock(&self.pending_access_requests).insert(session_id, request);
                return Err(error);
            }
self.emit_notification(AccountNotificationEffect::CancelAccessRequest {
                user_id: request.user_id,
                account: request.account.clone(),
                uid: request.uid,
            })?;
            self.notify_app_permission_changed(&request.account, request.uid);
            return request.callback.on_account_access_result(granted);
        }
        let session = lock(&self.sessions)
            .get(&session_id)
            .cloned()
            .ok_or_else(|| {
                AccountError::InvalidArgument(format!(
                    "credential permission session {session_id} is not active"
                ))
            })?;
        let (user_id, state) = {
            let session = lock(&session);
            let state = session.get_auth_token.as_ref().cloned().ok_or_else(|| {
                AccountError::InvalidArgument(format!(
                    "session {session_id} is not a getAuthToken permission request"
                ))
            })?;
            if state.permission_granted {
                return Err(AccountError::InvalidArgument(format!(
                    "session {session_id} did not request credential permission"
                )));
            }
            (session.request.user_id, state)
        };
        let accounts = self.user_accounts(user_id)?;
        {
            let mut db = accounts.db();
            let _cache = accounts.cache();
            db.set_grant(
                &state.account,
                &state.token_type,
                state.requesting_uid,
                granted,
            )?;
        }
self.emit_notification(AccountNotificationEffect::CancelAccessRequest {
            user_id,
            account: state.account.clone(),
            uid: state.requesting_uid,
        })?;
        self.notify_app_permission_changed(&state.account, state.requesting_uid);
        let response = self.take_response_and_close(session_id);
        if let Some(response) = response {
            if granted {
                let mut bundle = AccountBundle::new();
                bundle.insert(KEY_RETRY.to_owned(), AccountValue::Bool(true));
                let _ = response.on_result(AuthenticatorResult {
                    payload: native_framework::native_account_wire_types::AuthenticatorResult {
                        bundle,
                        intent: None,
                        session_bundle: None,
                        encrypted_session: Vec::new(),
                    },
                    responder_uid: None,
                });
            } else {
                let _ = response.on_error(ERROR_CODE_CANCELED, "canceled");
            }
        }
        Ok(())
    }

    pub fn response_died(&self, session_id: u64) {
        if let Some(session) = lock(&self.sessions).get(&session_id).cloned() {
            lock(&session).response = None;
        }
        self.close_session(session_id);
    }

    pub fn time_out_session(&self, session_id: u64) {
        let response = self.take_response_and_close(session_id);
        if let Some(response) = response {
            let _ = response.on_error(ERROR_CODE_REMOTE_EXCEPTION, "timeout");
        }
    }

    pub fn close_session(&self, session_id: u64) {
        let Some(session) = lock(&self.sessions).remove(&session_id) else {
            return;
        };
        if let Some(handler) = lock(&self.handler).clone() {
            handler.cancel_session_timeout(session_id);
        }
        let mut session = lock(&session);
        session.response = None;
        session.authenticator = None;
        if let Some(mut binding) = session.binding.take() {
            binding.unbind();
        }
    }

    pub fn active_session_count(&self) -> usize {
        lock(&self.sessions).len()
    }

    pub fn active_session_debug(&self) -> Vec<AccountSessionDebug> {
        lock(&self.sessions)
            .values()
            .map(|session| {
                let session = lock(session);
                AccountSessionDebug {
                    id: session.id,
                    operation: session.request.operation,
                    account_type: session.request.account_type.clone(),
                    creation_elapsed_millis: session.creation_elapsed_millis,
                    result_count: session.result_count,
                    continued_count: session.continued_count,
                    error_count: session.error_count,
                    connected: session.authenticator.is_some(),
                }
            })
            .collect()
    }

    fn session_connected(
        self: &Arc<Self>,
        session_id: u64,
        authenticator: Arc<dyn AccountAuthenticator>,
    ) {
        let Some(session) = lock(&self.sessions).get(&session_id).cloned() else {
            return;
        };
        lock(&session).authenticator = Some(authenticator);
        self.execute_session(session_id);
    }

    fn execute_session(self: &Arc<Self>, session_id: u64) {
        let Some(session) = lock(&self.sessions).get(&session_id).cloned() else {
            return;
        };
        let (authenticator, request, finished_empty_query) = {
            let session = lock(&session);
            let Some(authenticator) = session.authenticator.clone() else {
                return;
            };
            let mut request = session.request.clone();
            if session
                .get_auth_token
                .as_ref()
                .map_or(false, |state| !state.permission_granted)
            {
                request.operation = AuthenticatorOperation::GetAuthTokenLabel;
                request.account = None;
            }
            let finished = if let Some(query) = &session.feature_query {
                if let Some(account) = query.candidates.get(query.current) {
                    request.account = Some(account.clone());
                    false
                } else {
                    true
                }
            } else {
                false
            };
            (authenticator, request, finished)
        };
        if finished_empty_query {
            self.finish_feature_query(session_id);
            return;
        }
        let callback: Arc<dyn AccountAuthenticatorCallback> = Arc::new(SessionCallback {
            authority: Arc::downgrade(self),
            session_id,
        });
        if authenticator.execute(request, callback).is_err() {
            self.session_error(session_id, ERROR_CODE_REMOTE_EXCEPTION, "remote exception");
        }
    }

    fn session_disconnected(&self, session_id: u64) {
        let response = self.take_response_and_close(session_id);
        if let Some(response) = response {
            let _ = response.on_error(ERROR_CODE_REMOTE_EXCEPTION, "disconnected");
        }
    }

    fn session_result(self: &Arc<Self>, session_id: u64, mut result: AuthenticatorResult) {
        let Some(session) = lock(&self.sessions).get(&session_id).cloned() else {
            return;
        };
        {
            let mut record = lock(&session);
            record.result_count = record.result_count.saturating_add(1);
            if let Some(query) = record.feature_query.as_mut() {
                if bundle_bool(&result.payload.bundle, KEY_BOOLEAN_RESULT).unwrap_or(false) {
                    if let Some(account) = query.candidates.get(query.current).cloned() {
                        query.matching.push(account);
                    }
                }
                query.current = query.current.saturating_add(1);
                drop(record);
                self.execute_session(session_id);
                return;
            }
        }
        let (request, authenticator_uid, get_auth_token) = {
            let record = lock(&session);
            (
                record.request.clone(),
                record.authenticator_uid,
                record.get_auth_token.clone(),
            )
        };
        if request.operation == AuthenticatorOperation::GetAccountRemovalAllowed
            && result.payload.intent.is_none()
            && result.payload.bundle.contains_key(KEY_BOOLEAN_RESULT)
        {
            if bundle_bool(&result.payload.bundle, KEY_BOOLEAN_RESULT).unwrap_or(false) {
                if let Some(account) = request.account.as_ref() {
                    let _ = self.remove_account_internal(
                        request.user_id,
                        account,
                        request.caller.uid,
                        false,
                    );
                }
            }
            let response = self.take_response_and_close(session_id);
            if let Some(response) = response {
                let _ = response.on_result(result);
            }
            return;
        }
        if let Some(token_state) = &get_auth_token {
            if !token_state.permission_granted && result.payload.bundle.contains_key(KEY_AUTH_TOKEN_LABEL) {
                result = credentials_permission_result(session_id, token_state);
            }
        }
        match request.operation {
            AuthenticatorOperation::HasFeatures if request.account.is_some() => {
                let mut bundle = AccountBundle::new();
                bundle.insert(
                    KEY_BOOLEAN_RESULT.to_owned(),
                    AccountValue::Bool(
                        bundle_bool(&result.payload.bundle, KEY_BOOLEAN_RESULT).unwrap_or(false),
                    ),
                );
                result.payload.bundle = bundle;
                result.payload.intent = None;
            }
            AuthenticatorOperation::IsCredentialsUpdateSuggested
                if bundle_i64(&result.payload.bundle, KEY_ERROR_CODE).map_or(true, |code| code <= 0) =>
            {
                let Some(suggested) = bundle_bool(&result.payload.bundle, KEY_BOOLEAN_RESULT) else {
                    self.session_error(
                        session_id,
                        ERROR_CODE_INVALID_RESPONSE,
                        "no result in response",
                    );
                    return;
                };
                let mut bundle = AccountBundle::new();
                bundle.insert(KEY_BOOLEAN_RESULT.to_owned(), AccountValue::Bool(suggested));
                result.payload.bundle = bundle;
                result.payload.intent = None;
            }
            AuthenticatorOperation::GetAuthTokenLabel => {
                let mut bundle = AccountBundle::new();
                bundle.insert(
                    KEY_AUTH_TOKEN_LABEL.to_owned(),
                    bundle_string(&result.payload.bundle, KEY_AUTH_TOKEN_LABEL)
                        .map_or(AccountValue::Null, AccountValue::String),
                );
                result.payload.bundle = bundle;
                result.payload.intent = None;
            }
            _ => {}
        }
        if let Some(intent) = &result.payload.intent {
            let callback_uid = result.responder_uid.unwrap_or(authenticator_uid);
            match self.validate_authenticator_intent(request.user_id, callback_uid, intent) {
                Ok(true) => {}
                _ => {
                    self.session_error(
                        session_id,
                        ERROR_CODE_INVALID_RESPONSE,
                        "invalid intent in bundle returned",
                    );
                    return;
                }
            }
        }

        if let Some(token_state) = &get_auth_token {
            if token_state.permission_granted {
                if let Some(auth_token) = bundle_string(&result.payload.bundle, KEY_AUTHTOKEN) {
                    let Some(account_name) = bundle_string(&result.payload.bundle, KEY_ACCOUNT_NAME) else {
                        self.session_error(
                            session_id,
                            ERROR_CODE_INVALID_RESPONSE,
                            "the type and name should not be empty",
                        );
                        return;
                    };
                    let Some(account_type) = bundle_string(&result.payload.bundle, KEY_ACCOUNT_TYPE) else {
                        self.session_error(
                            session_id,
                            ERROR_CODE_INVALID_RESPONSE,
                            "the type and name should not be empty",
                        );
                        return;
                    };
                    if account_name.is_empty() || account_type.is_empty() {
                        self.session_error(
                            session_id,
                            ERROR_CODE_INVALID_RESPONSE,
                            "the type and name should not be empty",
                        );
                        return;
                    }
                    if token_state.custom_tokens {
                        if let Some(expiry_epoch_millis) =
                            bundle_i64(&result.payload.bundle, KEY_CUSTOM_TOKEN_EXPIRY)
                        {
                            if expiry_epoch_millis > self.environment.now_epoch_millis() {
                                let _ = self.cache_custom_auth_token(
                                    request.user_id,
                                    &token_state.account,
                                    Some(&auth_token),
                                    &token_state.token_type,
                                    &token_state.package_name,
                                    &token_state.signature_digest,
                                    expiry_epoch_millis,
                                );
                            }
                        }
                    } else {
                        let result_account = Account {
                            name: account_name,
                            account_type,
                            access_id: None,
                        };
                        let _ = self.save_auth_token_internal(
                            request.user_id,
                            &result_account,
                            &token_state.token_type,
                            Some(&auth_token),
                        );
                    }
                }
            }
            if request.notify_on_auth_failure && !token_state.custom_tokens {
                if let Some(intent) = result.payload.intent.clone() {
let _ = self.emit_notification(AccountNotificationEffect::SigninRequired {
                        user_id: request.user_id,
                        account: token_state.account.clone(),
                        package_name: "android".to_owned(),
                        message: bundle_string(&result.payload.bundle, KEY_AUTH_FAILED_MESSAGE),
                        intent,
                    });
                }
            }
        }

        if request.update_last_authenticated_time {
            let successful_confirm =
                bundle_bool(&result.payload.bundle, KEY_BOOLEAN_RESULT).unwrap_or(false);
            let successful_account = bundle_string(&result.payload.bundle, KEY_ACCOUNT_NAME).is_some()
                && bundle_string(&result.payload.bundle, KEY_ACCOUNT_TYPE).is_some();
            if successful_confirm || successful_account {
                if let Some(account) = request.account.as_ref() {
                    if let Ok(accounts) = self.user_accounts(request.user_id) {
                        let _ = accounts.db().update_last_authenticated_time(
                            account,
                            self.environment.now_epoch_millis(),
                        );
                    }
                }
            }
        }
        if request.auth_details_required {
            let last_time = request
                .account
                .as_ref()
                .and_then(|account| {
                    self.user_accounts(request.user_id)
                        .ok()
                        .and_then(|accounts| {
                            accounts.db().last_authenticated_time(account).ok()
                        })
                        .flatten()
                })
                .unwrap_or(-1);
            result.payload.bundle.insert(
                KEY_LAST_AUTHENTICATED_TIME.to_owned(),
                AccountValue::I64(last_time),
            );
        }
        if bundle_string(&result.payload.bundle, KEY_AUTHTOKEN).is_some() {
            if let (Some(account_name), Some(account_type)) = (
                bundle_string(&result.payload.bundle, KEY_ACCOUNT_NAME),
                bundle_string(&result.payload.bundle, KEY_ACCOUNT_TYPE),
            ) {
                if let Ok(account) = Account::new(account_name, account_type) {
let _ = self.emit_notification(AccountNotificationEffect::CancelSignin {
                        user_id: request.user_id,
                        account,
                    });
                }
            }
        }

        if matches!(
            request.operation,
            AuthenticatorOperation::StartAddAccountSession
                | AuthenticatorOperation::StartUpdateCredentialsSession
        ) {
            if !request.password_forwarding_allowed {
                result.payload.bundle.remove(KEY_PASSWORD);
            }
            result.payload.bundle.remove(KEY_AUTHTOKEN);
            if let Some(mut session_bundle) = result.payload.session_bundle.take() {
                session_bundle.insert(
                    KEY_ACCOUNT_TYPE.to_owned(),
                    AccountValue::String(request.account_type.clone()),
                );
                match self.crypto.encrypt_bundle(&session_bundle) {
                    Ok(encrypted) => result.payload.encrypted_session = encrypted,
                    Err(_) => {
                        self.session_error(
                            session_id,
                            ERROR_CODE_INVALID_RESPONSE,
                            "failed to encrypt session bundle",
                        );
                        return;
                    }
                }
            }
        }
        if request.strip_auth_token_from_result {
            result.payload.bundle.remove(KEY_AUTHTOKEN);
        }
        if let Some(error_code) = bundle_i64(&result.payload.bundle, KEY_ERROR_CODE) {
            if error_code > 0 && result.payload.intent.is_none() {
                let error_message = bundle_string(&result.payload.bundle, KEY_ERROR_MESSAGE)
                    .unwrap_or_else(|| "authenticator error".to_owned());
                self.session_error(session_id, error_code as i32, &error_message);
                return;
            }
        }

        let keep_open = request.expect_activity_launch && result.payload.intent.is_some();
        let response = if keep_open {
            lock(&session).response.clone()
        } else {
            self.take_response_and_close(session_id)
        };
        if let Some(response) = response {
            let _ = response.on_result(result);
        }
    }

    fn session_request_continued(&self, session_id: u64) {
        if let Some(session) = lock(&self.sessions).get(&session_id).cloned() {
            let mut session = lock(&session);
            session.continued_count = session.continued_count.saturating_add(1);
        }
    }

    fn session_error(&self, session_id: u64, error_code: i32, error_message: &str) {
        if let Some(session) = lock(&self.sessions).get(&session_id).cloned() {
            let mut session = lock(&session);
            session.error_count = session.error_count.saturating_add(1);
        }
        let response = self.take_response_and_close(session_id);
        if let Some(response) = response {
            let _ = response.on_error(error_code, error_message);
        }
    }

    fn finish_feature_query(&self, session_id: u64) {
        let matching = lock(&self.sessions)
            .get(&session_id)
            .and_then(|session| {
                lock(session)
                    .feature_query
                    .as_ref()
                    .map(|query| query.matching.clone())
            })
            .unwrap_or_default();
        let response = self.take_response_and_close(session_id);
        if let Some(response) = response {
            let mut bundle = AccountBundle::new();
            bundle.insert("accounts".to_owned(), AccountValue::Accounts(matching));
            let _ = response.on_result(AuthenticatorResult {
                payload: native_framework::native_account_wire_types::AuthenticatorResult {
                    bundle,
                    intent: None,
                    session_bundle: None,
                    encrypted_session: Vec::new(),
                },
                responder_uid: None,
            });
        }
    }

    fn take_response_and_close(&self, session_id: u64) -> Option<Arc<dyn AccountResponse>> {
        let session = lock(&self.sessions).get(&session_id).cloned()?;
        let response = lock(&session).response.take();
        self.close_session(session_id);
        response
    }

    fn validate_authenticator_intent(
        &self,
        user_id: u32,
        authenticator_uid: u32,
        intent: &AuthenticatorIntent,
    ) -> Result<bool, AccountError> {
        // Typed Native marshalling fixes the concrete class and filter round trip. A selector
        // cannot retain reference identity across Parcel, so API-34 rejects every selector.
        if intent.has_selector || intent.flags & PROHIBITED_INTENT_GRANT_FLAGS != 0 {
            return Ok(false);
        }
        let Some(activity) = self
            .environment
            .resolve_authenticator_activity(user_id, intent)?
        else {
            return Ok(false);
        };
        let exported_system_activity = activity.package_name == "android"
            && matches!(
                activity.class_name.as_str(),
                "android.accounts.GrantCredentialsPermissionActivity"
                    | "android.accounts.CantAddAccountActivity"
            );
        if exported_system_activity {
            return Ok(true);
        }
        self.environment
            .has_auth_signature_capability(activity.uid, authenticator_uid)
    }
}

struct SessionConnection {
    authority: Weak<AccountAuthority>,
    session_id: u64,
}

impl AuthenticatorConnectionCallback for SessionConnection {
    fn on_connected(&self, authenticator: Arc<dyn AccountAuthenticator>) {
        if let Some(authority) = self.authority.upgrade() {
            authority.session_connected(self.session_id, authenticator);
        }
    }

    fn on_disconnected(&self) {
        if let Some(authority) = self.authority.upgrade() {
            authority.session_disconnected(self.session_id);
        }
    }
}

struct SessionCallback {
    authority: Weak<AccountAuthority>,
    session_id: u64,
}

impl AccountAuthenticatorCallback for SessionCallback {
    fn on_result(&self, result: AuthenticatorResult) {
        if let Some(authority) = self.authority.upgrade() {
            authority.session_result(self.session_id, result);
        }
    }

    fn on_request_continued(&self) {
        if let Some(authority) = self.authority.upgrade() {
            authority.session_request_continued(self.session_id);
        }
    }

    fn on_error(&self, error_code: i32, error_message: String) {
        if let Some(authority) = self.authority.upgrade() {
            authority.session_error(self.session_id, error_code, &error_message);
        }
    }
}

struct CloneSourceResponse {
    authority: Weak<AccountAuthority>,
    account: Account,
    source_user_id: u32,
    target_user_id: u32,
    final_response: Option<Arc<dyn AccountResponse>>,
}

impl AccountResponse for CloneSourceResponse {
    fn on_session_started(&self, session_id: u64) {
        if let Some(response) = &self.final_response {
            response.on_session_started(session_id);
        }
    }

    fn on_result(&self, result: AuthenticatorResult) -> Result<(), String> {
        if bundle_bool(&result.payload.bundle, KEY_BOOLEAN_RESULT).unwrap_or(false) {
            if let Some(authority) = self.authority.upgrade() {
                authority.continue_copy_account_to_user(
                    AccountCaller {
                        uid: SYSTEM_UID,
                        pid: 0,
                    },
                    self.account.clone(),
                    self.source_user_id,
                    self.target_user_id,
                    result.payload.bundle,
                    self.final_response.clone(),
                );
            }
            Ok(())
        } else if let Some(response) = &self.final_response {
            response.on_result(result)
        } else {
            Ok(())
        }
    }

    fn on_error(&self, error_code: i32, error_message: &str) -> Result<(), String> {
        self.final_response.as_ref().map_or(Ok(()), |response| {
            response.on_error(error_code, error_message)
        })
    }
}

struct CloneTargetResponse {
    final_response: Option<Arc<dyn AccountResponse>>,
}

impl AccountResponse for CloneTargetResponse {
    fn on_session_started(&self, session_id: u64) {
        if let Some(response) = &self.final_response {
            response.on_session_started(session_id);
        }
    }

    fn on_result(&self, result: AuthenticatorResult) -> Result<(), String> {
        self.final_response
            .as_ref()
            .map_or(Ok(()), |response| response.on_result(result))
    }

    fn on_error(&self, error_code: i32, error_message: &str) -> Result<(), String> {
        self.final_response.as_ref().map_or(Ok(()), |response| {
            response.on_error(error_code, error_message)
        })
    }
}

fn clone_request(
    operation: AuthenticatorOperation,
    user_id: u32,
    account: Account,
    options: AccountBundle,
    caller: AccountCaller,
) -> AuthenticatorRequest {
    AuthenticatorRequest {
        operation,
        user_id,
        account_type: account.account_type.clone(),
        account: Some(account),
        auth_token_type: None,
        required_features: Vec::new(),
        package_name: None,
        caller,
        expect_activity_launch: false,
        notify_on_auth_failure: false,
        strip_auth_token_from_result: false,
        password_forwarding_allowed: false,
        auth_details_required: false,
        update_last_authenticated_time: false,
        options,
        encrypted_session: Vec::new(),
    }
}

impl AccountAuthority {
    fn enforce_system(&self, caller: AccountCaller) -> Result<(), AccountError> {
        if is_system_caller(caller) {
            Ok(())
        } else {
            Err(AccountError::Security(format!(
                "operation is restricted to system UID, caller={}",
                caller.uid
            )))
        }
    }

    fn enforce_manage_users(&self, caller: AccountCaller) -> Result<(), AccountError> {
        if is_system_caller(caller)
            || self
                .environment
                .has_permission(caller, MANAGE_USERS)?
            || self
                .environment
                .has_permission(caller, CREATE_USERS)?
        {
            Ok(())
        } else {
            Err(AccountError::Security(format!(
                "UID {} lacks MANAGE_USERS or CREATE_USERS",
                caller.uid
            )))
        }
    }

    fn enforce_cross_user(&self, caller: AccountCaller, user_id: u32) -> Result<(), AccountError> {
        if caller.user_id() == user_id
            // AccountManagerService's cross-user gates compare the full UID to
            // Process.SYSTEM_UID, unlike its same-app system checks elsewhere.
            || caller.uid == SYSTEM_UID
            || self
                .environment
                .has_permission(caller, INTERACT_ACROSS_USERS_FULL)?
        {
            Ok(())
        } else {
            Err(AccountError::Security(format!(
                "User {} is accessing accounts for user {user_id}",
                caller.user_id()
            )))
        }
    }

    fn enforce_cross_user_all(&self, caller: AccountCaller) -> Result<(), AccountError> {
        // `copyAccountToUser` calls isCrossUser(callingUid, USER_ALL), which grants the
        // built-in bypass only to the full system-server UID, not a hypothetical same-app UID
        // in another user range.
        if caller.uid == SYSTEM_UID
            || self
                .environment
                .has_permission(caller, INTERACT_ACROSS_USERS_FULL)?
        {
            Ok(())
        } else {
            Err(AccountError::Security(format!(
                "UID {} lacks INTERACT_ACROSS_USERS_FULL for all-user account access",
                caller.uid
            )))
        }
    }

    fn enforce_package(&self, uid: u32, package_name: &str) -> Result<(), AccountError> {
        self.environment.check_package(uid, package_name)
    }

    fn enforce_managed_account(
        &self,
        caller: AccountCaller,
        account: &Account,
    ) -> Result<(), AccountError> {
        account.validate()?;
        if self.is_account_managed_by_caller(&account.account_type, caller.uid, caller.user_id())? {
            Ok(())
        } else {
            Err(AccountError::Security(format!(
                "UID {} cannot read secrets for account type {}",
                caller.uid, account.account_type
            )))
        }
    }

    fn is_account_managed_by_caller(
        &self,
        account_type: &str,
        calling_uid: u32,
        user_id: u32,
    ) -> Result<bool, AccountError> {
        self.ensure_authenticator_services_resolved(user_id)?;
        for service in self.authenticators.services(user_id) {
            if service.description.account_type == account_type
                && self
                    .environment
                    .has_auth_signature_capability(service.description.uid, calling_uid)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn types_for_caller(
        &self,
        calling_uid: u32,
        user_id: u32,
        otherwise_permitted: bool,
    ) -> Result<Vec<String>, AccountError> {
        // getTypesForCaller clears identity only around the authenticator-cache lookup.
        // Signature capability decisions below retain the original captured caller.
        let services = {
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            self.ensure_authenticator_services_resolved(user_id)?;
            self.authenticators.services(user_id)
        };
        let mut types = Vec::new();
        for service in services {
            if otherwise_permitted
                || self
                    .environment
                    .has_auth_signature_capability(service.description.uid, calling_uid)?
            {
                types.push(service.description.account_type);
            }
        }
        Ok(types)
    }

    fn signature_check(
        &self,
        account_type: &str,
        calling_uid: u32,
        user_id: u32,
    ) -> Result<SignatureCheck, AccountError> {
        self.ensure_authenticator_services_resolved(user_id)?;
        for service in self.authenticators.services(user_id) {
            if service.description.account_type != account_type {
                continue;
            }
            if service.description.uid == calling_uid {
                return Ok(SignatureCheck::UidMatch);
            }
            if self
                .environment
                .has_auth_signature_capability(service.description.uid, calling_uid)?
            {
                return Ok(SignatureCheck::SignatureMatch);
            }
        }
        Ok(SignatureCheck::Mismatch)
    }

    fn resolve_visibility_with_cache(
        &self,
        account: &Account,
        package_name: &str,
        user_id: u32,
        cache: &UserCache,
    ) -> Result<i32, AccountError> {
        self.resolve_visibility_with(account, package_name, user_id,
            |name| stored_visibility(cache, account, name))
    }

    fn resolve_visibility_live(&self, account: &Account, package_name: &str,
        accounts: &UserAccounts) -> Result<i32, AccountError> {
        self.resolve_visibility_with(account, package_name, accounts.user_id,
            |name| stored_visibility(&accounts.cache(), account, name))
    }

    fn resolve_visibility_with(&self, account: &Account, package_name: &str,
        user_id: u32, stored: impl Fn(&str) -> Option<i32>) -> Result<i32, AccountError> {
        // `resolveAccountVisibility` performs a system-server PackageManager lookup. Caller
        // package-visibility checks belong to the specific public entry point (for example
        // getAccountVisibility and setAccountVisibility), not to this shared resolver.
        let package = {
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            self.environment.package(user_id, package_name)?
        };
        let Some(package) = package
        else {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
                "AccountManagerService", &format!("resolveAccountVisibility#Package not found {package_name}"));
            return Ok(VISIBILITY_NOT_VISIBLE);
        };
        if package.uid % PER_USER_RANGE == SYSTEM_UID {
            return Ok(VISIBILITY_VISIBLE);
        }
        let signature_check = self.signature_check(&account.account_type, package.uid, user_id)?;
        if signature_check == SignatureCheck::UidMatch {
            return Ok(VISIBILITY_VISIBLE);
        }
        if let Some(visibility) = stored(package_name) {
            return Ok(visibility);
        }
        let privileged =
            self.package_has_permission(user_id, package_name, GET_ACCOUNTS_PRIVILEGED)?;
        if self.environment.is_profile_owner(package.uid)? { return Ok(VISIBILITY_VISIBLE); }
        let pre_o = {
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            match self.environment.package_target_sdk(package_name)? {
                Some(target_sdk) => target_sdk < 26,
                None => {
                    native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
                        "AccountManagerService", &format!("isPreOApplication#Package not found {package_name}"));
                    true
                }
            }
        };
        // checkGetAccountsPermission performs its own fresh GET_ACCOUNTS then
        // GET_ACCOUNTS_PRIVILEGED queries; it does not reuse the earlier result.
        if signature_check != SignatureCheck::Mismatch
            || (pre_o && (self.package_has_permission(user_id, package_name, GET_ACCOUNTS)?
                || self.package_has_permission(user_id, package_name, GET_ACCOUNTS_PRIVILEGED)?))
            || (self.package_has_permission(user_id, package_name, READ_CONTACTS)?
                && self.account_type_manages_contacts(&account.account_type, user_id)?)
            || privileged
        {
            Ok(
                stored(PACKAGE_NAME_KEY_LEGACY_VISIBLE)
                    .unwrap_or(VISIBILITY_USER_MANAGED_VISIBLE),
            )
        } else {
            Ok(
                stored(PACKAGE_NAME_KEY_LEGACY_NOT_VISIBLE)
                    .unwrap_or(VISIBILITY_USER_MANAGED_NOT_VISIBLE),
            )
        }
    }

    fn package_has_permission(
        &self,
        user_id: u32,
        package_name: &str,
        permission: &str,
    ) -> Result<bool, AccountError> {
        self.environment
            .package_has_permission_and_appop(user_id, package_name, permission)
    }

    fn account_type_manages_contacts(
        &self,
        account_type: &str,
        user_id: u32,
    ) -> Result<bool, AccountError> {
        self.ensure_authenticator_services_resolved(user_id)?;
        for service in self.authenticators.services(user_id) {
            if service.description.account_type == account_type {
                return self.package_has_permission(
                    user_id,
                    &service.description.package_name,
                    WRITE_CONTACTS,
                );
            }
        }
        Ok(false)
    }

    fn filter_shared_accounts(
        &self,
        accounts: &Arc<UserAccounts>,
        unfiltered: Vec<Account>,
        calling_uid: u32,
        calling_package: Option<&str>,
    ) -> Result<Vec<Account>, AccountError> {
        if accounts.user_id == u32::MAX
            || calling_uid == SYSTEM_UID
            || !self
                .environment
                .is_restricted_user(accounts.user_id)?
        {
            return Ok(unfiltered);
        }
        let packages = self
            .environment
            .packages_for_uid(calling_uid)?;
        for package_name in &packages {
            if self
                .environment
                .shared_account_package_allowlisted(package_name)?
            {
                return Ok(unfiltered);
            }
        }
        let shared = accounts.db()
            .shared_accounts()?
            .into_iter()
            .map(|account| account_key(&account))
            .collect::<BTreeSet<_>>();
        if shared.is_empty() {
            return Ok(unfiltered);
        }
        let explicit = calling_package.map(str::to_owned);
        let packages_to_check: &[String] = match &explicit { Some(package) => std::slice::from_ref(package), None => &packages };
        let mut required_account_type = String::new();
        for package_name in packages_to_check {
            match self.environment.restricted_account_type(package_name)? {
                Some(Some(account_type)) => { required_account_type = account_type; break; }
                Some(None) => {},
                None => {
                    native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
                        "AccountManagerService", &format!("filterSharedAccounts#Package not found {package_name}"));
                    break; // Original NameNotFoundException exits the entire try/loop.
                }
            }
        }
        Ok(unfiltered
            .into_iter()
            .filter(|account| {
                account.account_type == required_account_type || !shared.contains(&account_key(account))
            })
            .collect())
    }

    fn permission_is_granted(
        &self,
        account: &Account,
        token_type: Option<&str>,
        caller_uid: u32,
        user_id: u32,
    ) -> Result<bool, AccountError> {
        if caller_uid % PER_USER_RANGE == SYSTEM_UID
            || self
                .environment
                .uid_is_privileged(caller_uid)?
            || self.is_account_managed_by_caller(&account.account_type, caller_uid, user_id)?
        {
            return Ok(true);
        }
        let accounts = self.user_accounts(user_id)?;
        let db = accounts.db();
        db.has_grant(account, token_type, caller_uid)
    }

    fn oldest_target_package_for_uid(&self, uid: u32) -> Result<Option<String>, AccountError> {
        let packages = self
            .environment
            .packages_for_uid(uid)?;
        let Some(first) = packages.first().cloned() else { return Ok(None); };
        if packages.len() == 1 { return Ok(Some(first)); }
        let mut selected = first;
        let mut oldest = i32::MAX;
        for package_name in packages {
            if let Some(target_sdk) = self.environment.package_target_sdk(&package_name)? {
                if target_sdk < oldest { oldest = target_sdk; selected = package_name; }
            }
        }
        Ok(Some(selected))
    }

    fn can_user_modify_accounts(
        &self,
        user_id: u32,
        calling_uid: u32,
    ) -> Result<bool, AccountError> {
        if !self
            .environment
            .has_user_restriction(user_id, DISALLOW_MODIFY_ACCOUNTS)?
        {
            return Ok(true);
        }
        self.calling_uid_has_profile_owner_package(calling_uid, user_id)
    }

    fn can_user_modify_accounts_for_type(
        &self,
        user_id: u32,
        account_type: &str,
        calling_uid: u32,
    ) -> Result<bool, AccountError> {
        if !self
            .environment
            .account_type_disabled(user_id, account_type)?
        {
            return Ok(true);
        }
        self.calling_uid_has_profile_owner_package(calling_uid, user_id)
    }

    fn calling_uid_has_profile_owner_package(
        &self,
        uid: u32,
        _user_id: u32,
    ) -> Result<bool, AccountError> {
        self.environment.is_profile_owner(uid)
    }

    fn calling_uid_has_system_package(&self, uid: u32, _user_id: u32) -> Result<bool, AccountError> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        for package_name in self
            .environment
            .packages_for_uid(uid)?
        {
            if self
                .environment
                .package_is_system(&package_name)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn remove_account_internal(
        &self,
        user_id: u32,
        account: &Account,
        calling_uid: u32,
        authenticator_removed: bool,
    ) -> Result<bool, AccountError> {
        let accounts = self.user_accounts(user_id)?;
        self.remove_account_internal_from_accounts(&accounts, account, calling_uid, authenticator_removed)
    }

    fn remove_account_internal_from_accounts(&self, accounts: &Arc<UserAccounts>, account: &Account,
        calling_uid: u32, authenticator_removed: bool) -> Result<bool, AccountError> {
        let user_id = accounts.user_id;
        let user_unlocked = lock(&self.unlocked_users).contains(&user_id);
        let (account_id, requesting_packages, removed_receivers) = {
            let mut db = accounts.db();
            let mut cache = accounts.cache();
            let requesting_packages = self.requesting_packages(account, accounts, &cache)?;
            let removed_receivers =
                self.visible_account_removed_receivers(user_id, account, &cache)?;
            let Some(account_id) = db.delete_account(account)? else {
                drop(cache);
                drop(db);
                // A CE orphan still passes the original restricted-profile cleanup even when
                // there is no DE account and no Account-changed broadcast.
                if !authenticator_removed {
                    let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
                    self.remove_account_from_linked_restricted_users(account, user_id, calling_uid)?;
                }
                return Ok(false);
            };
            remove_cached_account(&mut cache, account);
            (account_id, requesting_packages, removed_receivers)
        };
        if !authenticator_removed {
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            self.remove_account_from_linked_restricted_users(account, user_id, calling_uid)?;
        }
        for (package_name, visibility) in requesting_packages {
            if is_visible(visibility) {
self.emit_broadcast(AccountBroadcastEffect::VisibleAccountsChanged {
                    user_id,
                    package_name,
                    account_type: account.account_type.clone(),
                })?;
            }
        }
        self.emit_broadcast(AccountBroadcastEffect::AccountsChanged {
            user_id, account_type: account.account_type.clone(),
            packages: Vec::new(), use_case: "removeAccount",
        })?;
self.emit_broadcast(AccountBroadcastEffect::AccountRemoved {
            user_id,
            account: account.clone(),
            packages: removed_receivers,
            use_case: "removeAccount",
        })?;
        self.post_debug(
            user_id,
            account_id,
            if authenticator_removed {
                DEBUG_ACTION_AUTHENTICATOR_REMOVE
            } else if user_unlocked {
                DEBUG_ACTION_ACCOUNT_REMOVE
            } else {
                DEBUG_ACTION_ACCOUNT_REMOVE_DE
            },
            "accounts",
            calling_uid,
        )?;
        Ok(true)
    }

    fn requesting_package_names(&self, account: &Account, accounts: &UserAccounts)
        -> Result<JavaMap<String, ()>, AccountError> {
        let packages=unsafe { JavaMap::new() }; // original backing map, V is unit
        let _monitor=accounts.receivers_monitor.enter();
        for account_type in [Some(account.account_type.clone()),None]{
            if let Some(items)=accounts.receivers.get_key(&AccountTypeKey(account_type)){
                for entry in items.iter_entries(){let(name,_)=entry.map_err(AccountError::from_callback_failure)?;
                    packages.put(name,()).map_err(AccountError::from_callback_failure)?;
                }
            }
        }
        Ok(packages)
    }

    fn requesting_packages_with(&self, account: &Account, accounts: &UserAccounts,
        mut visibility: impl FnMut(&str) -> Result<i32, AccountError>)
        -> Result<Vec<(String, i32)>, AccountError> {
        let packages = self.requesting_package_names(account, accounts)?;
        let result=unsafe { JavaMap::new() }; // V is primitive visibility
        for entry in packages.iter_entries(){let(name,())=entry.map_err(AccountError::from_callback_failure)?;
            let value=visibility(&name)?;
            result.put(name,value).map_err(AccountError::from_callback_failure)?;
        }
        result.iter_entries().map(|entry|entry.map_err(AccountError::from_callback_failure)).collect()
    }

    fn requesting_packages(&self, account: &Account, accounts: &UserAccounts, cache: &UserCache)
        -> Result<Vec<(String, i32)>, AccountError> {
        self.requesting_packages_with(account, accounts, |name|
            self.resolve_visibility_with_cache(account, name, accounts.user_id, cache))
    }

    fn requesting_packages_live(&self, account: &Account, accounts: &UserAccounts)
        -> Result<Vec<(String, i32)>, AccountError> {
        self.requesting_packages_with(account, accounts, |name|
            self.resolve_visibility_live(account, name, accounts))
    }

    fn visible_account_removed_receivers_live(&self, account: &Account, accounts: &UserAccounts)
        -> Result<Vec<String>, AccountError> {
        let receivers = self.environment.account_removed_receivers(accounts.user_id, account)?;
        let mut visible = Vec::new();
        for name in receivers {
            if is_visible(self.resolve_visibility_live(account, &name, accounts)?) { visible.push(name); }
        }
        Ok(visible)
    }

    /// Returns the real manifest receivers that can see an account, using system_server's package
    /// visibility rather than the UID that happened to initiate the mutation. This is the same
    /// authority context used by AccountManagerService when it queries ACTION_ACCOUNT_REMOVED
    /// receivers before a delete or rename.
    fn visible_account_removed_receivers(
        &self,
        user_id: u32,
        account: &Account,
        cache: &UserCache,
    ) -> Result<Vec<String>, AccountError> {
        let receivers = self
            .environment
            .account_removed_receivers(user_id, account)?;
        let mut visible = Vec::new();
        for package_name in receivers {
            if is_visible(self.resolve_visibility_with_cache(
                account,
                &package_name,
                user_id,
                cache,
            )?) {
                visible.push(package_name);
            }
        }
        Ok(visible)
    }

    fn notify_account_changed(
        &self,
        accounts: &Arc<UserAccounts>,
        account: &Account,
        use_case: &'static str,
    ) -> Result<(), AccountError> {
        let requesting = {
            let cache = accounts.cache();
            self.requesting_packages(account, accounts, &cache)?
        };
        let packages = requesting
            .into_iter()
            .filter(|(_, visibility)| is_visible(*visibility))
            .map(|(package, _)| package)
            .collect::<Vec<_>>();
self.emit_broadcast(AccountBroadcastEffect::AccountsChanged {
                user_id: accounts.user_id,
                account_type: account.account_type.clone(),
                packages,
                use_case,
            })?;
        Ok(())
    }

    fn post_debug(
        &self,
        user_id: u32,
        account_id: i64,
        action: &str,
        table_name: &str,
        caller_uid: u32,
    ) -> Result<(), AccountError> {
        let handler = lock(&self.handler).clone();
        handler
            .ok_or_else(|| AccountError::NotReady("Account handler unavailable".to_owned()))?
            .post_debug_record(user_id, account_id, action, table_name, caller_uid)
    }

    /// Mirrors `cancelAccountAccessRequestNotificationIfNeeded(Account, uid, true)`: Account
    /// access is package-specific, so a shared UID is considered accessible if any of its live
    /// packages is allowed to see the account. The notification identity itself is per account
    /// and UID, therefore one cancellation is sufficient.
    fn cancel_access_request_notification_if_needed(
        &self,
        account: &Account,
        uid: u32,
        user_id: u32,
    ) -> Result<(), AccountError> {
        let packages = self.environment.packages_for_uid(uid)?;
        for package_name in packages {
            self.cancel_access_request_notification_for_package_if_needed(
                account,
                uid,
                &package_name,
                user_id,
            )?;
        }
        Ok(())
    }

    fn cancel_access_request_notification_for_package_if_needed(
        &self,
        account: &Account,
        uid: u32,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, AccountError> {
        if !self
            .has_account_access(account, Some(package_name), uid, user_id)
            ?
        {
            return Ok(false);
        }
self.emit_notification(AccountNotificationEffect::CancelAccessRequest {
            user_id,
            account: account.clone(),
            uid,
        })?;
        Ok(true)
    }

    fn cancel_access_request_notifications_for_uid(&self, uid: u32) -> Result<(), AccountError> {
        let user_id = uid / PER_USER_RANGE;
        let account_list = self.accounts_for_sync_user(user_id, "android")?;
        for account in account_list {
            self.cancel_access_request_notification_if_needed(&account, uid, user_id)?;
        }
        Ok(())
    }

    fn emit_broadcast(&self, effect: AccountBroadcastEffect) -> Result<(), AccountError> {
        // These are post-commit effects in API-34. A delivery failure must not roll persistent
        // Account state back. The staged host may omit this owner only while the matched runtime
        // path cannot reach an Account mutation; an unexpected reach is reported explicitly.
        self.broadcasts.as_ref().ok_or_else(|| AccountError::NotReady(
            "Account post-commit AMS broadcast path is not attached; database/cache remain committed".to_owned()))?
            .emit(effect)
    }

    fn emit_notification(&self, effect: AccountNotificationEffect) -> Result<(), AccountError> {
        let notifications = self.notifications.as_ref().ok_or_else(|| AccountError::NotReady(
            "Account original NotificationManager path is not attached".to_owned()))?;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        match notifications.emit(effect) {
            Err(error) if error.is_remote_exception() => Ok(()), // original local-call catch
            other => other,
        }
    }

    fn show_cant_add_account(&self, error_code: i32, user_id: u32) {
        // API-34 always has an activity to launch: DevicePolicyManagerInternal's support intent,
        // or framework CantAddAccountActivity when policy has no owner-specific support UI.
        let Some(ui) = self.ui.as_ref() else {
            log::error!("Account reached a policy UI effect outside the attached runtime path");
            return;
        };
        let Ok(intent) = ui.cant_add_account_intent(user_id, error_code) else {
            return;
        };
        let _ = ui.emit(AccountUiEffect::StartActivity { user_id, intent });
    }

    fn notify_app_permission_changed(&self, account: &Account, uid: u32) {
        let listeners = lock(&self.app_permission_listeners).clone();
        let Some(handler) = lock(&self.handler).clone() else {
            return;
        };
        // API-34 posts one Runnable per CopyOnWriteArrayList listener to the Account handler.
        for listener in listeners {
            let _ = handler.post_app_permission_changed(listener, account.clone(), uid);
        }
    }

    fn apply_pending_permission(&self, pending: &PendingAppPermission) -> PendingPermissionApply {
        let Ok(accounts) = self.user_accounts(pending.user_id) else {
            return PendingPermissionApply::Pending;
        };
        let account = accounts.cache()
            .accounts_by_type
            .values()
            .flatten()
            .find(|record| sha256_hex(record.account.name.as_bytes()) == pending.account_digest)
            .map(|record| record.account.clone());
        let Some(account) = account else {
            return PendingPermissionApply::Pending;
        };
        let Ok(Some(package)) = self
            .environment
            .package_signatures(pending.user_id, &pending.package_name)
        else {
            return PendingPermissionApply::Pending;
        };
        let modern = combined_signature_digest(&package.signing_certificates);
        let individual = individual_signature_digests(&package.signing_certificates);
        if modern.as_deref() != Some(&pending.cert_digest)
            && (individual.len() <= 1
                || individual.first().map(String::as_str) != Some(&pending.cert_digest))
        {
            return PendingPermissionApply::Pending;
        }
        if self
            .has_account_access(
                &account,
                Some(&pending.package_name),
                package.uid,
                pending.user_id,
            )
            .unwrap_or(false)
        {
            return PendingPermissionApply::AlreadyGranted;
        }
        let grant =
            accounts.db().set_grant(&account, ACCOUNT_ACCESS_TOKEN_TYPE, package.uid, true);
        match grant {
            Ok(true) => {
                self.notify_app_permission_changed(&account, package.uid);
                PendingPermissionApply::Granted {
                    account,
                    uid: package.uid,
                    user_id: pending.user_id,
                }
            }
            Ok(false) | Err(_) => PendingPermissionApply::Pending,
        }
    }
}

impl AccountHandlerSink for AccountAuthority {
    fn session_timed_out(&self, session_id: u64) {
        self.time_out_session(session_id);
    }

    fn copy_shared_account(self: Arc<Self>, account: Account, parent_user_id: u32, user_id: u32) {
        let _ = self.copy_account_to_user(
            AccountCaller {
                uid: SYSTEM_UID,
                pid: 0,
            },
            account,
            parent_user_id,
            user_id,
            None,
        );
    }

    fn write_debug_record(
        &self,
        user_id: u32,
        account_id: i64,
        action: String,
        table_name: String,
        caller_uid: u32,
    ) {
        if let Some(accounts) = lock(&self.users).get(&user_id).cloned() {
            let _ = accounts.db().record_debug(
                account_id,
                &action,
                &self.environment.debug_timestamp(),
                caller_uid,
                &table_name,
            );
        }
    }

    fn purge_package(&self, _user_id: u32, package_name: String, _uid: u32) {
        // ACTION_PACKAGE_REMOVED is delivered per user, but AOSP purges stale grants from every
        // already-open UserAccounts and only removes a visibility row where the package is gone.
        // Do not create an account database merely because a package lifecycle broadcast arrived.
        let accounts = lock(&self.users).values().cloned().collect::<Vec<_>>();
        for accounts in accounts {
            let _ = self.purge_old_grants(&accounts);
            let package_missing = self
                .environment
                .package(accounts.user_id, &package_name)
                .map(|package| package.is_none())
                .unwrap_or(false);
            if package_missing && !is_special_package_key(&package_name) {
                // AOSP updates the visibility projection under dbLock -> cacheLock after its
                // persistent removal.  Native has one database connection behind this mutex
                // pair, so keep the delete in that same ordered window: releasing db before
                // changing the cache lets a concurrent visibility query observe a deleted
                // persistent row through a stale cache entry after a real package removal.
                let mut db = accounts.db();
                let mut cache = accounts.cache();
                let _ = db.delete_visibility_for_package(&package_name);
                cache.visibility.values_mut().for_each(|visibility| {
                    visibility.remove(&package_name);
                });
            }
        }
    }

    fn package_added(&self, _user_id: u32, package_name: String, uid: u32) -> Result<(), AccountError> {
        self.package_added_on_handler(&package_name, uid)
    }

    fn restore_timed_out(&self, _user_id: u32, generation: u64) {
        let mut backup = lock(&self.backup);
        // API-34 posts a distinct CancelRestoreCommand for every restore. An older command is
        // not canceled when a later restore replaces mRestoreCancelCommand, so the earliest live
        // timeout clears the shared pending list. Keep generation only as the Handler cancellation
        // token used when package installation drains the list.
        let _ = generation;
        backup.pending.clear();
    }

    fn sync_shared_accounts(self: Arc<Self>, user_id: u32) -> Result<(), AccountError> {
        let accounts = self.user_accounts(user_id)?;
        let shared = accounts.db().shared_accounts()?;
        if shared.is_empty() { return Ok(()); }
        let existing = self.accounts_for_sync_user(user_id, "android")?.iter()
            .map(account_key).collect::<BTreeSet<_>>();
        for account in shared {
            if existing.contains(&account_key(&account)) {
                continue;
            }
            let _ = self.copy_account_to_user(
                AccountCaller {
                    uid: SYSTEM_UID,
                    pid: 0,
                },
                account,
                0,
                user_id,
                None,
            )?;
        }
        Ok(())
    }

}

fn invalidate_accounts_data_cache() -> Result<(), AccountError> {
    let property = std::ffi::CStr::from_bytes_with_nul(b"cache_key.system_server.accounts_data\0")
        .expect("original AccountManager property constant");
    native_framework::native_property_invalidated_cache::invalidate(property)
        .map_err(|error| AccountError::from_callback_failure(error.into_failure()))
}

fn replace_cached_account(
    cache: &mut UserCache,
    old: &Account,
    replacement: &mut Account,
) -> Result<i64, AccountError> {
    let records = cache
        .accounts_by_type
        .get_mut(&old.account_type)
        .ok_or_else(|| AccountError::NotFound(format!("account type {}", old.account_type)))?;
    let record = records
        .iter_mut()
        .find(|record| record.account == *old)
        .ok_or_else(|| {
            AccountError::NotFound(format!("account {}/{}", old.name, old.account_type))
        })?;
    replacement.access_id = Some(Uuid::new_v4().to_string());
    let account_id = record.id;
    record.account = replacement.clone();
    record.previous_name = Some(old.name.clone());
    let old_key = account_key(old);
    let new_key = account_key(replacement);
    if let Some(data) = cache.user_data.remove(&old_key) {
        cache.user_data.insert(new_key.clone(), data);
    }
    if let Some(tokens) = cache.auth_tokens.remove(&old_key) {
        cache.auth_tokens.insert(new_key.clone(), tokens);
    }
    if let Some(visibility) = cache.visibility.remove(&old_key) {
        cache.visibility.insert(new_key.clone(), visibility);
    }
    cache.previous_names.remove(&old_key);
    cache.previous_names.insert(new_key, Some(old.name.clone()));
    cache.custom_tokens.remove_account(old);
    Ok(account_id)
}

fn remove_cached_account(cache: &mut UserCache, account: &Account) {
    if let Some(records) = cache.accounts_by_type.get_mut(&account.account_type) {
        records.retain(|record| record.account != *account);
        if records.is_empty() {
            cache.accounts_by_type.remove(&account.account_type);
        }
    }
    let key = account_key(account);
    cache.user_data.remove(&key);
    cache.auth_tokens.remove(&key);
    cache.visibility.remove(&key);
    cache.previous_names.remove(&key);
    cache.custom_tokens.remove_account(account);
}

fn stored_visibility(cache: &UserCache, account: &Account, package_name: &str) -> Option<i32> {
    cache
        .visibility
        .get(&account_key(account))
        .and_then(|packages| packages.get(package_name))
        .copied()
        .filter(|value| *value != 0) // Original VISIBILITY_UNDEFINED falls through.
}

fn bundle_string(bundle: &AccountBundle, key: &str) -> Option<String> {
    match bundle.get(key) {
        Some(AccountValue::String(value)) => Some(value.clone()),
        _ => None,
    }
}

fn bundle_bool(bundle: &AccountBundle, key: &str) -> Option<bool> {
    match bundle.get(key) {
        Some(AccountValue::Bool(value)) => Some(*value),
        _ => None,
    }
}

fn bundle_i64(bundle: &AccountBundle, key: &str) -> Option<i64> {
    match bundle.get(key) {
        Some(AccountValue::I64(value)) => Some(*value),
        _ => None,
    }
}

fn package_signature_digest(certificates: &[Vec<u8>]) -> Vec<u8> {
    let mut digest = Sha256::new();
    for certificate in certificates {
        digest.update(certificate);
    }
    digest.finish().to_vec()
}

fn auth_token_result(
    account: &Account,
    token: String,
    expiry_epoch_millis: Option<i64>,
) -> AuthenticatorResult {
    let mut bundle = AccountBundle::new();
    bundle.insert(KEY_AUTHTOKEN.to_owned(), AccountValue::String(token));
    bundle.insert(
        KEY_ACCOUNT_NAME.to_owned(),
        AccountValue::String(account.name.clone()),
    );
    bundle.insert(
        KEY_ACCOUNT_TYPE.to_owned(),
        AccountValue::String(account.account_type.clone()),
    );
    if let Some(expiry_epoch_millis) = expiry_epoch_millis {
        bundle.insert(
            KEY_CUSTOM_TOKEN_EXPIRY.to_owned(),
            AccountValue::I64(expiry_epoch_millis),
        );
    }
    AuthenticatorResult {
        payload: native_framework::native_account_wire_types::AuthenticatorResult {
            bundle,
            intent: None,
            session_bundle: None,
            encrypted_session: Vec::new(),
        },
        responder_uid: None,
    }
}

fn credentials_permission_result(
    session_id: u64,
    state: &GetAuthTokenState,
) -> AuthenticatorResult {
    let intent = credentials_permission_intent(
        &state.account,
        &state.token_type,
        state.requesting_uid,
        None,
        Some(session_id),
        true,
    );
    AuthenticatorResult {
        payload: native_framework::native_account_wire_types::AuthenticatorResult {
            bundle: AccountBundle::new(),
            intent: Some(intent),
            session_bundle: None,
            encrypted_session: Vec::new(),
        },
        responder_uid: None,
    }
}

fn credentials_permission_intent(
    account: &Account,
    token_type: &str,
    requesting_uid: u32,
    package_name: Option<&str>,
    session_id: Option<u64>,
    start_in_new_task: bool,
) -> AuthenticatorIntent {
    let mut extras = AccountBundle::new();
    extras.insert("account".to_owned(), AccountValue::Account(account.clone()));
    extras.insert(
        "authTokenType".to_owned(),
        AccountValue::String(token_type.to_owned()),
    );
    extras.insert(
        "uid".to_owned(),
        AccountValue::I64(i64::from(requesting_uid)),
    );
    if let Some(session_id) = session_id {
        extras.insert(
            "nativeAccountSessionId".to_owned(),
            AccountValue::String(session_id.to_string()),
        );
    }
    let category = format!(
        "AccountManagerService:38:{}:{}:{}{}",
        java_account_hash(account),
        java_string_hash(token_type),
        requesting_uid,
        package_name.unwrap_or_default()
    );
    AuthenticatorIntent {
        action: None,
        package_name: Some("android".to_owned()),
        class_name: Some("android.accounts.GrantCredentialsPermissionActivity".to_owned()),
        data_uri: None,
        mime_type: None,
        categories: vec![category],
        flags: if start_in_new_task { 0x1000_0000 } else { 0 },
        has_selector: false,
        extras,
    }
}

fn java_string_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

fn java_account_hash(account: &Account) -> i32 {
    17_i32
        .wrapping_mul(31)
        .wrapping_add(java_string_hash(&account.name))
        .wrapping_mul(31)
        .wrapping_add(java_string_hash(&account.account_type))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder transport for the Android 14 Account authority.

#![allow(missing_docs)]
mod parcel_access_abi {
    use std::ffi::c_void;
    pub(crate) use native_framework::native_context_abi::StatusRef;
    pub(crate) const DESCRIPTOR: &str = "com.android.server.accounts.nativeaccount.INativeAccount";
    pub(crate) type Complete = unsafe extern "C" fn(*mut c_void, StatusRef);
    #[repr(C)]
    pub(crate) struct AccessTable {
        pub on_access: unsafe extern "C" fn(*mut c_void, *const u8, usize, Complete, *mut c_void),
    }
}

mod binder_callbacks;
mod binder_mutation;
#[allow(dead_code)]
mod wire;

pub use crate::native_account_state::{AccountAuthenticatorServiceSource, AccountLifecycleRegistration};

use binder::{ExceptionCode, Interface, Status, Strong};
use native_framework::native_account_client::native_account_service_aidl;
use binder_callbacks::BinderAccountResponse;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::INativeAccount::{
    INativeAccount,
};
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::INativeAccountResponse::INativeAccountResponse;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAccount::NativeAccount as AidlAccount;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAccountMutation::NativeAccountMutation;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAccountMutationResult::NativeAccountMutationResult;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAccountQuery::NativeAccountQuery;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAccountVisibility::NativeAccountVisibility;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAuthenticatorDescription::NativeAuthenticatorDescription;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAuthenticatorIntent::NativeAuthenticatorIntent;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAuthenticatorRequest::NativeAuthenticatorRequest;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativePackageVisibility::NativePackageVisibility;
use crate::native_account_state::{
    is_system_caller, Account, AccountAccessRequestCallback, AccountAuthority, AccountBroadcastAuthority,
    AccountCaller, AccountEnvironment, AccountError, AccountManagerOwner,
    AccountManagerOwnerDependencies,
    AccountNotificationAuthority, AccountResponse, AccountStorageAuthority, AccountUiAuthority,
    AppPermissionChangeListener, AuthenticatorCache, AuthenticatorConnector, PER_USER_RANGE,
    SYSTEM_UID,
};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use std::sync::{Arc, Mutex, MutexGuard};

pub const ACCOUNT_SERVICE_NAME: &str = "account";

/// Account's consumer endpoint for PackageManager's permission-change listener.
pub trait AccountPermissionChangeObserver: Send + Sync {
    fn permissions_changed(&self, uid: u32) -> Result<(), AccountError>;
}

/// Permission/Package-owned source for the API-34 `OnPermissionsChangedListener` edge.
///
/// It reports the real affected UID only after the permission mutation and Package's own cache
/// invalidation have committed. Account callback failure is a maintenance failure, never grounds
/// to roll back the permission change. The source must not invoke Account under Permission or
/// Package locks, must retain no observer on registration failure, and must synchronize drop with
/// any in-flight callback.
pub trait AccountPermissionChangeSource: Send + Sync {
    fn register_account_observer(
        &self,
        observer: Arc<dyn AccountPermissionChangeObserver>,
    ) -> Result<Box<dyn AccountLifecycleRegistration>, String>;
}

/// Account's consumer endpoint for a real allowed `OP_GET_ACCOUNTS` edge.
pub trait AccountAppOpsLifecycleObserver: Send + Sync {
    fn get_accounts_mode_allowed(&self, package_name: &str, uid: u32) -> Result<(), AccountError>;
}

/// AppOps-owned source for AccountManagerService's `OnOpChangedInternalListener` filter.
///
/// The adapter owns the API-34 current-user lookup, Package UID resolution and final
/// `checkOpNoThrow(OP_GET_ACCOUNTS)` check. It invokes Account only for the matching current-user
/// package when the committed mode is `MODE_ALLOWED`; missing packages are ignored at the source
/// rather than supplied as a default UID. Account callback failure cannot roll back the AppOps
/// mutation. Registration must be fully live before returning, must not run under an AppOps lock,
/// and dropping the token synchronizes unregistration with callbacks in flight.
pub trait AccountAppOpsLifecycleSource: Send + Sync {
    fn register_get_accounts_observer(
        &self,
        observer: Arc<dyn AccountAppOpsLifecycleObserver>,
    ) -> Result<Box<dyn AccountLifecycleRegistration>, String>;
}

/// Recovered owner dependencies required to construct the API-34 Account service. Each adapter
/// names its original owner. Construction itself only retains these handles, matching AOSP;
/// operation-specific availability is checked when that path is reached, so an unrelated D04 UI
/// or D06 notification route cannot become a prerequisite of database recovery.
pub struct NativeAccountSystemServerDependencies {
    pub environment: Arc<dyn AccountEnvironment>,
    pub authenticator_cache: Arc<AuthenticatorCache>,
    pub storage: Arc<dyn AccountStorageAuthority>,
    pub broadcasts: Option<Arc<dyn AccountBroadcastAuthority>>,
    pub notifications: Option<Arc<dyn AccountNotificationAuthority>>,
    pub ui: Option<Arc<dyn AccountUiAuthority>>,
    pub authenticator_connector: Option<Arc<dyn AuthenticatorConnector>>,
    pub authenticator_services: Arc<dyn AccountAuthenticatorServiceSource>,
    pub permission_changes: Arc<dyn AccountPermissionChangeSource>,
    pub appops_lifecycle: Arc<dyn AccountAppOpsLifecycleSource>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AccountPublicationState {
    Constructed,
    BinderReleased,
    Published,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AccountConstructorReceiverState {
    Unreleased,
    Released,
    Attached,
}

/// The single production AccountManagerService composition retained by system_server.
///
/// Construction starts the original `AccountManagerService` foreground ServiceThread and creates
/// the complete Binder endpoint, but never registers it. The retained [`AccountManagerOwner`]
/// keeps that exact Handler/Looper alive for the entire Binder lifetime.
#[must_use = "the host must publish the Account Binder and complete its publication phase"]
pub struct NativeAccountSystemServerComposition {
    binder: Strong<dyn INativeAccount>,
    _service: NativeAccountService,
    local_service: NativeAccountLocalService,
    user_lifecycle: NativeAccountUserLifecycleProjection,
    constructor_receivers: Mutex<AccountConstructorReceiverState>,
    _appops_registration: Box<dyn AccountLifecycleRegistration>,
    _permission_registration: Box<dyn AccountLifecycleRegistration>,
    publication: Mutex<AccountPublicationState>,
    // Declared last so Rust drops the Binder/service handles before stopping the owner Handler.
    owner: AccountManagerOwner,
}

impl NativeAccountSystemServerComposition {
    pub fn compose_for_system_server(
        dependencies: NativeAccountSystemServerDependencies,
    ) -> Result<Self, AccountError> {
        let owner = AccountManagerOwner::start(AccountManagerOwnerDependencies {
            environment: dependencies.environment,
            storage: dependencies.storage,
            broadcasts: dependencies.broadcasts,
            notifications: dependencies.notifications,
            ui: dependencies.ui,
            connector: dependencies.authenticator_connector,
            authenticators: dependencies.authenticator_cache,
            authenticator_services: dependencies.authenticator_services.clone(),
        })?;
        let service = NativeAccountService::new(owner.authority());
        let local_service = NativeAccountLocalService::new(owner.authority());
        let binder = service.clone().into_binder();
        let callbacks = Arc::new(ProductionLifecycleCallbacks {
            service: service.clone(),
        });
        let appops_registration = dependencies
            .appops_lifecycle
            .register_get_accounts_observer(callbacks.clone())
            .map_err(AccountError::Package)?;
        let permission_registration = dependencies
            .permission_changes
            .register_account_observer(callbacks)
            .map_err(AccountError::Package)?;

        let user_lifecycle = NativeAccountUserLifecycleProjection::new(service.clone());
        Ok(Self {
            binder,
            _service: service,
            local_service,
            user_lifecycle,
            _appops_registration: appops_registration,
            _permission_registration: permission_registration,
            constructor_receivers: Mutex::new(AccountConstructorReceiverState::Unreleased),
            publication: Mutex::new(AccountPublicationState::Constructed),
            owner,
        })
    }

    /// Returns the exact `SystemService.Lifecycle` callbacks registered beside `onStart` in
    /// SystemServiceManager. No observer registry or replay layer exists in API 34.
    pub fn system_service_lifecycle(&self) -> NativeAccountUserLifecycleProjection {
        self.user_lifecycle.clone()
    }

    /// Returns Account-owned callbacks for the constructor-time D03 receiver registrations.
    /// Integration must register these exact endpoints on system main, Account's Handler, and
    /// shared android.bg as prescribed by API 34, then acknowledge the completed topology.
    pub fn constructor_receivers(&self) -> Result<NativeAccountConstructorReceivers, AccountError> {
        let mut state = self.constructor_receiver_state()?;
        if *state != AccountConstructorReceiverState::Unreleased {
            return Err(AccountError::NotReady(
                "Account constructor receivers were already released".to_owned(),
            ));
        }
        *state = AccountConstructorReceiverState::Released;
        drop(state);
        Ok(NativeAccountConstructorReceivers {
            package_removed: NativeAccountPackageRemovedReceiver {
                service: self._service.clone(),
            },
            user_removed: NativeAccountUserRemovedReceiver {
                service: self._service.clone(),
            },
            package_monitor: NativeAccountPackageMonitorReceiver {
                service: self._service.clone(),
            },
            authenticator_cache: NativeAccountAuthenticatorCacheReceiver {
                service: self._service.clone(),
            },
        })
    }

    pub fn constructor_receivers_complete(&self) -> Result<(), AccountError> {
        let mut state = self.constructor_receiver_state()?;
        if *state != AccountConstructorReceiverState::Released {
            return Err(AccountError::NotReady(
                "Account constructor receiver attachment completed outside its release phase"
                    .to_owned(),
            ));
        }
        *state = AccountConstructorReceiverState::Attached;
        Ok(())
    }

    /// Releases the only host-registration clone for [`ACCOUNT_SERVICE_NAME`].
    pub fn unpublished_binder(&self) -> Result<Strong<dyn INativeAccount>, AccountError> {
        if *self.constructor_receiver_state()? != AccountConstructorReceiverState::Attached {
            return Err(AccountError::NotReady(
                "Account Binder publication requires its API-34 constructor receivers".to_owned(),
            ));
        }
        let mut state = self.publication_state()?;
        match *state {
            AccountPublicationState::Constructed => {
                *state = AccountPublicationState::BinderReleased;
                Ok(self.binder.clone())
            }
            AccountPublicationState::BinderReleased | AccountPublicationState::Published => {
                Err(AccountError::NotReady(
                    "Account Binder has already been released for publication".to_owned(),
                ))
            }
        }
    }

    /// Acknowledges successful ServiceManager registration. It cannot manufacture readiness if
    /// the host did not first obtain and publish the unique Binder.
    pub fn publication_complete(&self) -> Result<(), AccountError> {
        let mut state = self.publication_state()?;
        match *state {
            AccountPublicationState::BinderReleased => {
                *state = AccountPublicationState::Published;
                Ok(())
            }
            AccountPublicationState::Constructed => Err(AccountError::NotReady(
                "Account publication completed before its Binder was released".to_owned(),
            )),
            AccountPublicationState::Published => Err(AccountError::NotReady(
                "Account publication was completed more than once".to_owned(),
            )),
        }
    }

    pub fn handler_thread_id(&self) -> i32 {
        self.owner.thread_id()
    }

    /// Returns AccountManagerService's retained foreground Handler for its constructor-time
    /// PackageMonitor receiver. Integration may register that receiver on D03 but cannot quit the
    /// owner thread through this clone.
    pub fn owner_handler(&self) -> native_framework::native_handler_runtime::Handler {
        self.owner.callback_handler()
    }

    /// Owner-specific replacement for API-34 `AccountManagerInternal`. The host hands this exact
    /// clone to in-process consumers; it is not published through ServiceManager.
    pub fn local_service(&self) -> Result<NativeAccountLocalService, AccountError> {
        // AccountManagerService adds AccountManagerInternal in its constructor, before
        // Lifecycle.onStart publishes the Binder.  Returning the owner-local capability here
        // preserves that ordering; operations still consult the live User/Package/Permission
        // adapters and therefore fail closed until those facts are available.
        Ok(self.local_service.clone())
    }

    fn publication_state(&self) -> Result<MutexGuard<'_, AccountPublicationState>, AccountError> {
        self.publication.lock().map_err(|_| {
            AccountError::NotReady("Account publication-state lock poisoned".to_owned())
        })
    }

    fn constructor_receiver_state(
        &self,
    ) -> Result<MutexGuard<'_, AccountConstructorReceiverState>, AccountError> {
        self.constructor_receivers.lock().map_err(|_| {
            AccountError::NotReady("Account constructor-receiver lock poisoned".to_owned())
        })
    }
}

#[derive(Clone)]
pub struct NativeAccountLocalService {
    authority: Arc<AccountAuthority>,
}

impl NativeAccountLocalService {
    fn new(authority: Arc<AccountAuthority>) -> Self {
        Self { authority }
    }

    /// SyncManager's original direct AccountManagerService singleton calls.
    /// These remain on the same Account authority, not a Binder visibility query.
    pub fn validate_accounts_for_sync(&self, user_id: u32) -> Result<(), AccountError> {
        self.authority.validate_accounts_for_sync(user_id)
    }

    pub fn running_accounts_for_sync(&self) -> Result<Vec<(Account, u32)>, AccountError> {
        self.authority.running_accounts_for_sync()
    }

    pub fn all_accounts_for_sync(&self) -> Result<Vec<(Account, u32)>, AccountError> {
        self.authority.all_accounts_for_sync()
    }

    pub fn alive_users_for_sync(&self) -> Result<Vec<u32>, AccountError> {
        self.authority.alive_users_for_sync()
    }

    pub fn accounts_for_sync_user(&self, user_id: u32, op_package: &str)
        -> Result<Vec<Account>, AccountError> {
        self.authority.accounts_for_sync_user(user_id, op_package)
    }

    pub fn request_account_access(
        &self,
        account: &Account,
        package_name: &str,
        user_id: i32,
        callback: Arc<dyn AccountAccessRequestCallback>,
    ) -> Result<(), AccountError> {
        self.authority
            .request_account_access(account, package_name, user_id, callback)
    }

    pub fn has_account_access(&self, account: &Account, uid: u32) -> Result<bool, AccountError> {
        self.authority
            .has_account_access(account, None, uid, uid / PER_USER_RANGE)
    }

    pub fn add_app_permission_change_listener(
        &self,
        listener: Arc<dyn AppPermissionChangeListener>,
    ) {
        self.authority.add_app_permission_change_listener(listener);
    }

    /// Used only by the account Binder's shell-command adapter. The host owns parsing
    /// `--user`/`current`; the policy itself remains in Account's authenticator cache.
    pub fn set_bind_instant_service_allowed(&self, user_id: u32, allowed: bool) -> Result<(), AccountError> {
        self.authority
            .set_bind_instant_service_allowed(user_id, allowed)
    }

    pub fn bind_instant_service_allowed(&self, user_id: u32) -> Result<bool, AccountError> {
        self.authority.bind_instant_service_allowed(user_id)
    }


    pub fn backup_account_access_permissions(
        &self,
        user_id: u32,
    ) -> Result<Option<Vec<u8>>, AccountError> {
        self.authority.backup_account_access_grants(
            AccountCaller {
                uid: SYSTEM_UID,
                pid: 0,
            },
            user_id,
        )
    }

    pub fn restore_account_access_permissions(
        &self,
        payload: &[u8],
        user_id: u32,
    ) -> Result<(), AccountError> {
        self.authority.restore_account_access_grants(
            AccountCaller {
                uid: SYSTEM_UID,
                pid: 0,
            },
            payload,
            user_id,
        )
    }
}

/// AccountManagerService's four constructor receiver identities. PackageMonitor reuses its one
/// identity across three filters; RegisteredServicesCache uses three clones of its endpoint as
/// three distinct receiver identities in Integration.
pub struct NativeAccountConstructorReceivers {
    pub package_removed: NativeAccountPackageRemovedReceiver,
    pub user_removed: NativeAccountUserRemovedReceiver,
    pub package_monitor: NativeAccountPackageMonitorReceiver,
    pub authenticator_cache: NativeAccountAuthenticatorCacheReceiver,
}

#[derive(Clone)]
pub struct NativeAccountPackageRemovedReceiver {
    service: NativeAccountService,
}

impl NativeAccountPackageRemovedReceiver {
    pub fn package_removed(
        &self,
        package_name: &str,
        uid: u32,
        replacing: bool,
    ) -> Result<(), String> {
        if replacing {
            return Ok(());
        }
        self.service
            .on_package_removed(package_name, uid)
            .map_err(|error| error.to_string())
    }
}

#[derive(Clone)]
pub struct NativeAccountUserRemovedReceiver {
    service: NativeAccountService,
}

impl NativeAccountUserRemovedReceiver {
    pub fn user_removed(&self, user_id: u32) {
        if user_id > 0 {
            self.service.on_user_removed(user_id);
        }
    }
}

#[derive(Clone)]
pub struct NativeAccountPackageMonitorReceiver {
    service: NativeAccountService,
}

impl NativeAccountPackageMonitorReceiver {
    /// Handles PackageMonitor's ACTION_PACKAGE_ADDED branch. `replacing=true` is
    /// onPackageUpdateFinished; otherwise it is onPackageAdded. Both execute inline on the
    /// registered Account Handler in API 34.
    pub fn package_added(
        &self,
        package_name: &str,
        uid: u32,
        _replacing: bool,
    ) -> Result<(), String> {
        self.service
            .authority
            .on_package_added_from_owner_handler(package_name, uid)
            .map_err(|error| error.to_string())
    }
}

#[derive(Clone)]
pub struct NativeAccountAuthenticatorCacheReceiver {
    service: NativeAccountService,
}

impl NativeAccountAuthenticatorCacheReceiver {
    /// Rescans the exact user selected by RegisteredServicesCache's package receiver.
    pub fn package_changed(&self, user_id: u32, replacing_removal: bool,
        changed_uids: Option<&[i32]>) -> Result<(), AccountError> {
        if replacing_removal {
            return Ok(());
        }
        self.service
            .authority
            .refresh_authenticator_services_from_receiver(user_id, changed_uids)
    }

    /// External applications cannot coexist with multi-user in this API-34 path, so the cache
    /// always regenerates system user 0.
    pub fn external_applications_changed(&self, replacing_unavailable: bool,
        changed_uids: Option<&[i32]>) -> Result<(), AccountError> {
        self.package_changed(0, replacing_unavailable, changed_uids)
    }

    pub fn user_removed(&self, user_id: u32) {
        self.service
            .authority
            .authenticator_cache()
            .remove_user(user_id);
    }
}

/// Account-owned implementation of the two lifecycle callbacks that the final User/AMS host
/// must route at their AOSP edges.  It intentionally contains no User or AMS state.
#[derive(Clone)]
pub struct NativeAccountUserLifecycleProjection {
    service: NativeAccountService,
}

impl NativeAccountUserLifecycleProjection {
    fn new(service: NativeAccountService) -> Self {
        Self { service }
    }

    pub fn on_user_unlocking(&self, user_id: u32) -> Result<(), AccountError> {
        // API-34 Lifecycle.onUserUnlocking only records the local unlocked state and posts
        // syncSharedAccounts to AccountManagerService's Handler.  Authenticator-cache changes
        // retain their independent Package/RegisteredServicesCache callback ordering.
        self.service.on_user_unlocked(user_id)
    }

    pub fn on_user_stopped(&self, user_id: u32) {
        self.service.on_user_stopped(user_id);
    }
}

struct ProductionLifecycleCallbacks {
    service: NativeAccountService,
}

impl AccountPermissionChangeObserver for ProductionLifecycleCallbacks {
    fn permissions_changed(&self, uid: u32) -> Result<(), AccountError> {
        // AccountManagerService's PackageManager.OnPermissionsChangedListener clears the Binder
        // caller before it re-enters Package and Account visibility/grant checks.
        let _identity = BinderCallingIdentity::clear();
        self.service
            .authority
            .on_app_permissions_changed(uid)
    }
}

impl AccountAppOpsLifecycleObserver for ProductionLifecycleCallbacks {
    fn get_accounts_mode_allowed(&self, package_name: &str, uid: u32) -> Result<(), AccountError> {
        // AccountManagerService's OnOpChangedInternalListener clears identity around this exact
        // cancellation path after AppOps established MODE_ALLOWED for the current-user package.
        let _identity = BinderCallingIdentity::clear();
        self.service
            .authority
            .on_get_accounts_appop_allowed(package_name, uid)
    }
}

#[derive(Clone)]
struct NativeAccountService {
    authority: Arc<AccountAuthority>,
}

impl NativeAccountService {
    fn new(authority: Arc<AccountAuthority>) -> Self {
        Self {
            authority,
        }
    }

    fn into_binder(self) -> Strong<dyn INativeAccount> {
        use parcel_access_abi::{AccessTable, Complete, StatusRef, DESCRIPTOR};
        use std::ffi::c_void;
        unsafe extern "C" fn accessed(context: *mut c_void, access: *const u8, length: usize,
            complete: Complete, output: *mut c_void) {
            let owner = &*context.cast::<Arc<AccountAuthority>>();
            let access = std::str::from_utf8_unchecked(std::slice::from_raw_parts(access, length));
            match NativeAccountService::note_access(owner, access) {
                Ok(()) => complete(output, StatusRef::OK),
                Err(error) => complete(output, StatusRef::borrow(&error)),
            }
        }
        unsafe extern "C" fn release(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<Arc<AccountAuthority>>()));
        }
        static TABLE: AccessTable = AccessTable { on_access: accessed };
        let authority = self.authority.clone();
        let binder = native_framework::native_account_client::create_service_binder(Arc::new(self));
        assert!(unsafe { native_framework::native_framework_binder_client::attach_interface(&binder.as_binder(),
            DESCRIPTOR, Box::into_raw(Box::new(authority)).cast(),
            (&TABLE as *const AccessTable).cast(), release) });
        binder
    }

    fn note_access(authority: &AccountAuthority, access_id: &str) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let _identity = BinderCallingIdentity::clear();
        authority.on_account_accessed(caller, access_id).map_err(account_status)
    }

    pub fn on_user_unlocked(&self, user_id: u32) -> Result<(), AccountError> {
        self.authority.on_user_unlocked(user_id)
    }

    pub fn on_user_stopped(&self, user_id: u32) {
        self.authority.on_user_stopped(user_id);
    }

    pub fn on_user_removed(&self, user_id: u32) {
        self.authority.on_user_removed(user_id);
    }

    pub fn on_package_removed(&self, package_name: &str, uid: u32) -> Result<(), AccountError> {
        self.authority.on_package_removed(package_name, uid)
    }

    fn caller(transaction: &BinderTransactionContext) -> AccountCaller {
        AccountCaller {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid(),
        }
    }

    fn start_session(
        &self,
        request: &NativeAuthenticatorRequest,
        response: &Strong<dyn INativeAccountResponse>,
        finish: bool,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let request =
            wire::authenticator_request_from_aidl(request, caller).map_err(illegal_argument)?;
        let response = BinderAccountResponse::new_linked(&self.authority, response.clone());
        let response_trait: Arc<dyn AccountResponse> = response;
        let _identity = BinderCallingIdentity::clear();
        let _session_id = if finish {
            self.authority
                .finish_authenticator_session(caller, request, response_trait)
        } else {
            self.authority
                .begin_authenticator_session(caller, request, response_trait)
        }
        .map_err(account_status)?;
        Ok(())
    }
}

impl Interface for NativeAccountService {}

impl INativeAccount for NativeAccountService {
    fn r#queryAccounts(&self, query: &NativeAccountQuery) -> binder::Result<Vec<AidlAccount>> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let query = wire::query_from_aidl(query).map_err(illegal_argument)?;
        // Visible is getAccountsAsUser: AppOps/cross-user/type checks precede the original
        // clearCallingIdentity in AccountAuthority. Other admitted query entries keep theirs.
        let _identity = (query.kind != crate::native_account_state::AccountQueryKind::Visible)
            .then(BinderCallingIdentity::clear);
        self.authority
            .query_accounts(caller, &query)
            .map(|accounts| accounts.iter().map(wire::account_to_aidl).collect())
            .map_err(account_status)
    }

    fn r#getAuthenticatorTypes(
        &self,
        user_id: i32,
    ) -> binder::Result<Vec<NativeAuthenticatorDescription>> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .authenticator_types(caller, user_id)
            .map_err(account_status)?
            .iter()
            .map(wire::description_to_aidl)
            .collect::<Result<Vec<_>, _>>()
            .map_err(illegal_state)
    }

    fn r#mutateAccount(
        &self,
        mutation: &NativeAccountMutation,
    ) -> binder::Result<NativeAccountMutationResult> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let _identity = BinderCallingIdentity::clear();
        binder_mutation::execute(&self.authority, caller, mutation)
    }

    fn r#getAccountVisibility(
        &self,
        account: &AidlAccount,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<i32> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let account = wire::account_from_aidl(account).map_err(illegal_argument)?;
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .account_visibility(caller, &account, package_name, user_id)
            .map_err(account_status)
    }

    fn r#getPackagesAndVisibilityForAccount(
        &self,
        account: &AidlAccount,
        user_id: i32,
    ) -> binder::Result<Vec<NativePackageVisibility>> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let account = wire::account_from_aidl(account).map_err(illegal_argument)?;
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .packages_and_visibility_for_account(caller, &account, user_id)
            .map(|items| {
                items
                    .into_iter()
                    .map(|(package_name, visibility)| NativePackageVisibility {
                        r#packageName: package_name,
                        visibility,
                    })
                    .collect()
            })
            .map_err(account_status)
    }

    fn r#getAccountsAndVisibilityForPackage(
        &self,
        package_name: &str,
        account_type: Option<&str>,
        user_id: i32,
    ) -> binder::Result<Vec<NativeAccountVisibility>> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .accounts_and_visibility_for_package(caller, package_name, account_type, user_id)
            .map(|items| {
                items
                    .into_iter()
                    .map(|(account, visibility)| NativeAccountVisibility {
                        r#account: wire::account_to_aidl(&account),
                        visibility,
                    })
                    .collect()
            })
            .map_err(account_status)
    }

    fn r#beginAuthenticatorSession(
        &self,
        request: &NativeAuthenticatorRequest,
        response: &Strong<dyn INativeAccountResponse>,
    ) -> binder::Result<()> {
        self.start_session(request, response, false)
    }

    fn r#finishAuthenticatorSession(
        &self,
        request: &NativeAuthenticatorRequest,
        response: &Strong<dyn INativeAccountResponse>,
    ) -> binder::Result<()> {
        self.start_session(request, response, true)
    }

    fn r#copyAccountToUser(
        &self,
        account: &AidlAccount,
        source_user_id: i32,
        target_user_id: i32,
        response: &Strong<dyn INativeAccountResponse>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let account = wire::account_from_aidl(account).map_err(illegal_argument)?;
        let source_user_id =
            wire::unsigned(source_user_id, "sourceUserId").map_err(illegal_argument)?;
        let target_user_id =
            wire::unsigned(target_user_id, "targetUserId").map_err(illegal_argument)?;
        let response = BinderAccountResponse::new_linked(&self.authority, response.clone());
        let response: Arc<dyn AccountResponse> = response;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .copy_account_to_user(
                caller,
                account,
                source_user_id,
                target_user_id,
                Some(response),
            )
            .map(|_| ())
            .map_err(account_status)
    }

    fn r#completeCredentialsPermissionRequest(
        &self,
        session_id: i64,
        granted: bool,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let session_id = u64::try_from(session_id)
            .map_err(|_| illegal_argument("sessionId must not be negative"))?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .complete_credentials_permission_request(caller, session_id, granted)
            .map_err(account_status)
    }

    fn r#addSharedAccountsFromParentUser(
        &self,
        parent_user_id: i32,
        user_id: i32,
        op_package_name: &str,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let parent_user_id =
            wire::unsigned(parent_user_id, "parentUserId").map_err(illegal_argument)?;
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .add_shared_accounts_from_parent_user(caller, parent_user_id, user_id, op_package_name)
            .map_err(account_status)
    }

    fn r#someUserHasAccount(&self, account: &AidlAccount) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let account = wire::account_from_aidl(account).map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .some_user_has_account(caller, &account)
            .map_err(account_status)
    }

    fn r#hasAccountAccess(
        &self,
        account: &AidlAccount,
        package_name: Option<&str>,
        uid: i32,
        user_id: i32,
    ) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        if !is_system_caller(caller) {
            return Err(security(
                "hasAccountAccess can be called only by system UID",
            ));
        }
        let package_name =
            package_name.ok_or_else(|| illegal_argument("packageName must be present"))?;
        let account = wire::account_from_aidl(account).map_err(illegal_argument)?;
        let uid = wire::unsigned(uid, "uid").map_err(illegal_argument)?;
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .has_account_access(&account, Some(package_name), uid, user_id)
            .map_err(account_status)
    }

    fn r#createRequestAccountAccessIntent(
        &self,
        account: &AidlAccount,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<Option<NativeAuthenticatorIntent>> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let account = wire::account_from_aidl(account).map_err(illegal_argument)?;
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .create_request_account_access_intent(caller, &account, package_name, user_id)
            .map(|intent| intent.as_ref().map(wire::intent_to_aidl))
            .map_err(account_status)
    }

    fn r#updateAccountPermission(
        &self,
        account: &AidlAccount,
        token_type: &str,
        uid: i32,
        value: bool,
        user_id: i32,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let account = wire::account_from_aidl(account).map_err(illegal_argument)?;
        let uid = wire::unsigned(uid, "uid").map_err(illegal_argument)?;
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .update_account_permission(caller, &account, token_type, uid, value, user_id)
            .map_err(account_status)
    }

    fn r#onAccountAccessed(&self, access_id: &str) -> binder::Result<()> {
        Self::note_access(&self.authority, access_id)
    }

    fn r#registerAccountListener(&self, account_types: Option<&[Option<String>]>,
        op_package_name: &str) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.authority.register_listener(Self::caller(&transaction), account_types,
            op_package_name).map_err(account_status)
    }

    fn r#unregisterAccountListener(&self, account_types: Option<&[Option<String>]>,
        op_package_name: &str) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.authority.unregister_listener(Self::caller(&transaction), account_types,
            op_package_name).map_err(account_status)
    }

    fn r#backupAccountAccessGrants(&self, user_id: i32) -> binder::Result<Vec<u8>> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .backup_account_access_grants(caller, user_id)
            .map(|payload| payload.unwrap_or_default())
            .map_err(account_status)
    }

    fn r#restoreAccountAccessGrants(&self, payload: &[u8], user_id: i32) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .restore_account_access_grants(caller, payload, user_id)
            .map_err(account_status)
    }
}

fn account_status(error: AccountError) -> Status {
    if matches!(&error, AccountError::Original(_)) {
        return native_binder_failure_sdk::callback_failure_to_status(error.into_callback_failure());
    }
    // Forward the original Framework status before any Account Display decoration. Arc clones
    // preserve exception fields; the common owned path moves the original NDK object directly.
    if let AccountError::Framework(status) = error {
        return Arc::try_unwrap(status).unwrap_or_else(|status| unsafe {
            let copy = native_framework::native_context_abi::StatusRef::borrow(&status).copy_result()
                .expect_err("Framework error cannot contain an OK status");
            match status.local_exception() {
                Some(thrown) => copy.with_local_exception(thrown.clone()),
                None => copy,
            }
        });
    }
    let message = error.to_string();
    match error {
        AccountError::InvalidArgument(_) | AccountError::NotFound(_) => illegal_argument(message),
        AccountError::Security(_) => security(message),
        _ => illegal_state(message),
    }
}

fn security(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::SECURITY, Some(message.into()))
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Framework and authenticator clients for the Account owner.

#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;
#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(native_framework_libcore)]
use crate::{native_property_invalidated_cache as property_cache, native_user_handle};
#[cfg(not(native_framework_libcore))]
use native_property_invalidated_cache_client as property_cache;
#[cfg(not(native_framework_libcore))]
extern crate self as native_account_client;
#[cfg(not(native_framework_libcore))]
extern crate native_account_framework_values;
#[cfg(not(native_framework_libcore))]
extern crate native_account_wire_types;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_property_invalidated_cache;

mod parcel_access_abi;
mod parcel_client;
mod listeners;
mod canonical;
pub use canonical::create_service_binder;
/// The sole Framework-issued AIDL crate, shared with the original service implementation.
pub use native_account_service_aidl;
pub use listeners::{AccountsUpdateListener, AccountListenerContext, AccountsChangedReceiver};
pub use parcel_client::read_account_parcel;

use crate::native_account_wire_types::wire;

use binder::{
    BinderFeatures, DeathRecipient, ExceptionCode, IBinder, Interface, Status, StatusCode, Strong,
};
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::INativeAccount::INativeAccount;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::INativeAccountAuthenticator::{
    BnNativeAccountAuthenticator, INativeAccountAuthenticator,
};
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::INativeAccountAuthenticatorResponse::INativeAccountAuthenticatorResponse;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::INativeAccountResponse::{
    BnNativeAccountResponse, INativeAccountResponse,
};
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAccountMutation::NativeAccountMutation;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAccountMutationResult::NativeAccountMutationResult;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAuthenticatorRequest::NativeAuthenticatorRequest;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAuthenticatorResult::NativeAuthenticatorResult;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeBundle::NativeBundle;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativePackageVisibility::NativePackageVisibility;
use crate::native_account_framework_values::{Account, AuthenticatorDescription, ERROR_CODE_INVALID_RESPONSE};
use crate::native_account_wire_types::{
    AccountAuthenticator, AccountAuthenticatorCallback, AccountBundle, AccountCaller,
    AccountQuery, AccountResponse, AccountValue,
    AuthenticatorIntent, AuthenticatorRequest, AuthenticatorResult,
};
use native_binder_process::BinderTransactionContext;
use native_handler_runtime::HandlerExecutor;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub const ACCOUNT_SERVICE_NAME: &str = "account";
pub use crate::native_account_framework_values::{Account as AccountValueRecord, AccountObject};

struct AccountArray {
    wire: Vec<Account>,
    objects: Arc<Vec<Arc<crate::native_account_framework_values::AccountObject>>>,
}

/// AccountManager's per-Context cache and final Binder; no death-triggered relookup/retry.
pub struct AccountManager {
    service: Strong<dyn INativeAccount>,
    accounts: property_cache::PropertyInvalidatedCache,
    listener_context: Arc<dyn AccountListenerContext>,
    main_handler: native_handler_runtime::Handler,
    listeners: listeners::Listeners,
    receiver: Mutex<Option<Arc<dyn AccountsChangedReceiver>>>,
}
impl AccountManager {
    pub fn new(service: Strong<dyn INativeAccount>,
        listener_context: Arc<dyn AccountListenerContext>, main_handler: native_handler_runtime::Handler) -> Self {
        const KEY: &str = "cache_key.system_server.accounts_data";
        Self { service, listener_context, main_handler,
            listeners: listeners::Listeners::new(), receiver: Mutex::new(None),
            accounts: property_cache::PropertyInvalidatedCache::new(
            KEY, KEY, 4).expect("constant cache name") }
    }
    /// Current Contexts have nonnegative users. UserPackage is the equality key; encoding is
    /// private cache storage, not an Android wire protocol. Errors never become cached empties.
    pub fn get_accounts(&self, user: u32, op_package: &str) -> binder::Result<Vec<Account>> {
        self.account_array(user, op_package).map(|accounts| accounts.wire.clone())
    }
    fn account_array(&self, user: u32, op_package: &str) -> binder::Result<Arc<AccountArray>> {
        let mut key = user.to_le_bytes().to_vec();
        key.extend_from_slice(op_package.as_bytes());
        // This is the existing same-Framework generic cache operation. The one
        // original Account[] remains an object value, not JSON decoded on every hit.
        let recompute = || {
            let query = AccountQuery { kind: crate::native_account_wire_types::AccountQueryKind::Visible,
                user_id: user, account_type: None, package_name: None,
                op_package_name: Some(op_package.to_owned()), package_uid: None,
                features: Vec::new(), include_user_managed_not_visible: false };
            let query = wire::query_to_aidl(&query).map_err(illegal_argument)?;
            let result = self.service.r#queryAccounts(&query).map_err(rethrow_account_remote_failure)?;
            let values = result.iter().map(wire::account_from_aidl)
                .collect::<Result<Vec<_>, _>>().map_err(illegal_state)?;
            if !canonical::is_direct_service(&self.service) {
                // A genuine proxy decoded Account values. Finish their original
                // Parcel-creator access tail, under the SAME Account static set.
                for value in &values { value.finish_parcel_access(parcel_client::note_access_status)?; }
            }
            let objects = Arc::new(values.iter()
                .map(crate::native_account_framework_values::AccountObject::from_wire).collect());
            Ok(Some(Arc::new(AccountArray { wire: values, objects })))
        };
        #[cfg(native_framework_libcore)]
        let accounts = self.accounts.query_object(&key, false, recompute);
        #[cfg(not(native_framework_libcore))]
        let accounts = unsafe { crate::native_property_invalidated_cache::query_object_from_handle(
            self.accounts.borrowed_handle(), &key, false, recompute) };
        accounts.map(|value| value.expect("AccountManager never computes null accounts"))
    }

    /// Original Framework client call, not a remote callback registration.
    pub fn register_account_listener(&self, account_types: Option<&[Option<String>]>,
        op_package: &str) -> binder::Result<()> {
        self.service.r#registerAccountListener(account_types, op_package)
            .map_err(rethrow_account_remote_failure)
    }

    /// Original matching service count decrement; errors preserve their original identity.
    pub fn unregister_account_listener(&self, account_types: Option<&[Option<String>]>,
        op_package: &str) -> binder::Result<()> {
        self.service.r#unregisterAccountListener(account_types, op_package)
            .map_err(rethrow_account_remote_failure)
    }

    /// AccountManager.getAccountsByTypeAsUser calls the retained Binder directly; it does
    /// not use getAccounts' PropertyInvalidatedCache or clear the caller's Binder identity.
    pub fn get_accounts_by_type_as_user(&self, kind: Option<&str>, user: u32,
        op_package: &str) -> binder::Result<Vec<Account>> {
        let query = AccountQuery { kind: crate::native_account_wire_types::AccountQueryKind::Visible,
            user_id: user, account_type: kind.map(str::to_owned), package_name: None,
            op_package_name: Some(op_package.to_owned()), package_uid: None,
            features: Vec::new(), include_user_managed_not_visible: false };
        let query = wire::query_to_aidl(&query).map_err(illegal_argument)?;
        self.service.r#queryAccounts(&query).map_err(rethrow_account_remote_failure)?
            .iter().map(wire::account_from_aidl).collect::<Result<Vec<_>, _>>()
            .map_err(illegal_state)
    }

    /// AccountManager.hasAccountAccess calls its retained service without changing identity.
    /// The original client adds no null/argument checks; package null and signed wire values
    /// reach the authority, and only RemoteException is rethrown from system_server.
    pub fn has_account_access(&self, account: &Account, package_name: Option<&str>,
        uid: u32, user: u32) -> binder::Result<bool> {
        self.service.r#hasAccountAccess(&wire::account_to_aidl(account), package_name,
            uid as i32, user as i32).map_err(rethrow_account_remote_failure)
    }

    /// The original API derives the account's user in AccountManagerService from the target
    /// UID. The owner-specific Native transaction carries that same derived value explicitly.
    pub fn update_app_permission(&self, account: &Account, token_type: &str, uid: u32,
        value: bool) -> binder::Result<()> {
        let user = native_user_handle::get_user_id(uid as i32);
        self.service.r#updateAccountPermission(&wire::account_to_aidl(account), token_type,
            uid as i32, value, user).map_err(rethrow_account_remote_failure)
    }
}

fn rethrow_account_remote_failure(error: Status) -> Status {
    if native_binder_death::is_remote_aidl_exception_status(&error) {
        native_binder_death::remote_exception::rethrow_from_system_server(error)
    } else { error }
}

struct ClientConnection {
    id: u64,
    service: Strong<dyn INativeAccount>,
    death_recipient: Option<DeathRecipient>,
    died: Arc<AtomicBool>,
}

impl Drop for ClientConnection {
    fn drop(&mut self) {
        let Some(mut recipient) = self.death_recipient.take() else {
            return;
        };
        if self.died.load(Ordering::Acquire) {
            return;
        }
        let mut binder = self.service.as_binder();
        let _ = binder.unlink_to_death(&mut recipient);
    }
}

struct ClientInner {
    service_name: Option<&'static str>,
    connection: Mutex<Option<ClientConnection>>,
    next_connection_id: AtomicU64,
}

#[derive(Clone)]
pub struct NativeAccountClient {
    inner: Arc<ClientInner>,
}

impl NativeAccountClient {
    pub fn new(service: Strong<dyn INativeAccount>) -> Self {
        Self {
            inner: Arc::new(ClientInner {
                service_name: None,
                connection: Mutex::new(Some(ClientConnection {
                    id: 0,
                    service,
                    death_recipient: None,
                    died: Arc::new(AtomicBool::new(false)),
                })),
                next_connection_id: AtomicU64::new(1),
            }),
        }
    }

    pub fn connect() -> Self {
        Self {
            inner: Arc::new(ClientInner {
                service_name: Some(ACCOUNT_SERVICE_NAME),
                connection: Mutex::new(None),
                next_connection_id: AtomicU64::new(1),
            }),
        }
    }

    pub fn query_accounts(&self, query: &AccountQuery) -> binder::Result<Vec<Account>> {
        let query = wire::query_to_aidl(query).map_err(illegal_argument)?;
        self.call(|service| service.r#queryAccounts(&query))?
            .iter()
            .map(wire::account_from_aidl)
            .collect::<Result<Vec<_>, _>>()
            .map_err(illegal_state)
    }

    pub fn authenticator_types(
        &self,
        user_id: u32,
    ) -> binder::Result<Vec<AuthenticatorDescription>> {
        let user_id = wire::signed(user_id, "userId").map_err(illegal_argument)?;
        self.call(|service| service.r#getAuthenticatorTypes(user_id))?
            .iter()
            .map(wire::description_from_aidl)
            .collect::<Result<Vec<_>, _>>()
            .map_err(illegal_state)
    }

    pub fn add_account_explicit(
        &self,
        user_id: u32,
        account: &Account,
        password: Option<&str>,
        extras: BTreeMap<String, Option<String>>,
        visibility: BTreeMap<String, i32>,
        op_package_name: Option<&str>,
    ) -> binder::Result<Option<Account>> {
        let mut mutation = mutation(wire::MUTATION_ADD_EXPLICIT, user_id, Some(account))?;
        mutation.r#password = password.map(str::to_owned);
        mutation.r#packageName = op_package_name.map(str::to_owned);
        let values = extras
            .into_iter()
            .map(|(key, value)| (key, value.map_or(AccountValue::Null, AccountValue::String)))
            .collect::<AccountBundle>();
        mutation.r#extras = wire::bundle_to_aidl(&values);
        mutation.r#accountVisibility = visibility
            .into_iter()
            .map(|(package_name, visibility)| NativePackageVisibility {
                r#packageName: package_name,
                visibility,
            })
            .collect();
        account_result(self.mutate(&mutation)?)
    }

    pub fn remove_account_explicit(&self, user_id: u32, account: &Account) -> binder::Result<bool> {
        Ok(self
            .mutate(&mutation(
                wire::MUTATION_REMOVE_EXPLICIT,
                user_id,
                Some(account),
            )?)?
            .r#changed)
    }

    pub fn rename_account(
        &self,
        user_id: u32,
        account: &Account,
        new_name: &str,
    ) -> binder::Result<Option<Account>> {
        let mut mutation = mutation(wire::MUTATION_RENAME, user_id, Some(account))?;
        mutation.r#newName = Some(new_name.to_owned());
        account_result(self.mutate(&mutation)?)
    }

    pub fn password(&self, user_id: u32, account: &Account) -> binder::Result<Option<String>> {
        Ok(self
            .mutate(&mutation(
                wire::MUTATION_GET_PASSWORD,
                user_id,
                Some(account),
            )?)?
            .r#stringValue)
    }

    pub fn previous_name(&self, user_id: u32, account: &Account) -> binder::Result<Option<String>> {
        Ok(self
            .mutate(&mutation(
                wire::MUTATION_GET_PREVIOUS_NAME,
                user_id,
                Some(account),
            )?)?
            .r#stringValue)
    }

    pub fn account_authenticated(&self, user_id: u32, account: &Account) -> binder::Result<bool> {
        Ok(self
            .mutate(&mutation(
                wire::MUTATION_ACCOUNT_AUTHENTICATED,
                user_id,
                Some(account),
            )?)?
            .r#changed)
    }

    pub fn set_password(
        &self,
        user_id: u32,
        account: &Account,
        password: Option<&str>,
    ) -> binder::Result<bool> {
        let mut mutation = mutation(wire::MUTATION_SET_PASSWORD, user_id, Some(account))?;
        mutation.r#password = password.map(str::to_owned);
        Ok(self.mutate(&mutation)?.r#changed)
    }

    pub fn user_data(
        &self,
        user_id: u32,
        account: &Account,
        key: &str,
    ) -> binder::Result<Option<String>> {
        let mut mutation = mutation(wire::MUTATION_GET_USER_DATA, user_id, Some(account))?;
        mutation.r#key = Some(key.to_owned());
        Ok(self.mutate(&mutation)?.r#stringValue)
    }

    pub fn set_user_data(
        &self,
        user_id: u32,
        account: &Account,
        key: &str,
        value: Option<&str>,
    ) -> binder::Result<bool> {
        let mut mutation = mutation(wire::MUTATION_SET_USER_DATA, user_id, Some(account))?;
        mutation.r#key = Some(key.to_owned());
        mutation.r#value = value.map(str::to_owned);
        Ok(self.mutate(&mutation)?.r#changed)
    }

    pub fn peek_auth_token(
        &self,
        user_id: u32,
        account: &Account,
        token_type: &str,
    ) -> binder::Result<Option<String>> {
        let mut mutation = mutation(wire::MUTATION_PEEK_AUTH_TOKEN, user_id, Some(account))?;
        mutation.r#tokenType = Some(token_type.to_owned());
        Ok(self.mutate(&mutation)?.r#stringValue)
    }

    pub fn set_auth_token(
        &self,
        user_id: u32,
        account: &Account,
        token_type: &str,
        auth_token: Option<&str>,
    ) -> binder::Result<bool> {
        let mut mutation = mutation(wire::MUTATION_SET_AUTH_TOKEN, user_id, Some(account))?;
        mutation.r#tokenType = Some(token_type.to_owned());
        mutation.r#authToken = auth_token.map(str::to_owned);
        Ok(self.mutate(&mutation)?.r#changed)
    }

    pub fn invalidate_auth_token(
        &self,
        user_id: u32,
        account_type: &str,
        auth_token: &str,
    ) -> binder::Result<()> {
        let mut mutation = mutation(wire::MUTATION_INVALIDATE_AUTH_TOKEN, user_id, None)?;
        mutation.r#accountType = Some(account_type.to_owned());
        mutation.r#authToken = Some(auth_token.to_owned());
        self.mutate(&mutation).map(|_| ())
    }

    pub fn set_account_visibility(
        &self,
        user_id: u32,
        account: &Account,
        package_name: &str,
        visibility: i32,
    ) -> binder::Result<bool> {
        let mut mutation = mutation(wire::MUTATION_SET_VISIBILITY, user_id, Some(account))?;
        mutation.r#packageName = Some(package_name.to_owned());
        mutation.r#visibility = visibility;
        Ok(self.mutate(&mutation)?.r#changed)
    }

    pub fn account_visibility(
        &self,
        user_id: u32,
        account: &Account,
        package_name: &str,
    ) -> binder::Result<i32> {
        let account = wire::account_to_aidl(account);
        let user_id = wire::signed(user_id, "userId").map_err(illegal_argument)?;
        self.call(|service| service.r#getAccountVisibility(&account, package_name, user_id))
    }

    pub fn packages_and_visibility_for_account(
        &self,
        user_id: u32,
        account: &Account,
    ) -> binder::Result<BTreeMap<String, i32>> {
        let account = wire::account_to_aidl(account);
        let user_id = wire::signed(user_id, "userId").map_err(illegal_argument)?;
        self.call(|service| service.r#getPackagesAndVisibilityForAccount(&account, user_id))
            .map(|values| {
                values
                    .into_iter()
                    .map(|value| (value.r#packageName, value.visibility))
                    .collect()
            })
    }

    pub fn accounts_and_visibility_for_package(
        &self,
        user_id: u32,
        package_name: &str,
        account_type: Option<&str>,
    ) -> binder::Result<Vec<(Account, i32)>> {
        let user_id = wire::signed(user_id, "userId").map_err(illegal_argument)?;
        self.call(|service| {
            service.r#getAccountsAndVisibilityForPackage(package_name, account_type, user_id)
        })?
        .into_iter()
        .map(|value| {
            wire::account_from_aidl(&value.r#account)
                .map(|account| (account, value.visibility))
                .map_err(illegal_state)
        })
        .collect()
    }

    pub fn add_shared_account(&self, user_id: u32, account: &Account) -> binder::Result<bool> {
        Ok(self
            .mutate(&mutation(
                wire::MUTATION_ADD_SHARED,
                user_id,
                Some(account),
            )?)?
            .r#changed)
    }

    pub fn remove_shared_account(&self, user_id: u32, account: &Account) -> binder::Result<bool> {
        Ok(self
            .mutate(&mutation(
                wire::MUTATION_REMOVE_SHARED,
                user_id,
                Some(account),
            )?)?
            .r#changed)
    }

    pub fn rename_shared_account(
        &self,
        user_id: u32,
        account: &Account,
        new_name: &str,
    ) -> binder::Result<bool> {
        let mut mutation = mutation(wire::MUTATION_RENAME_SHARED, user_id, Some(account))?;
        mutation.r#newName = Some(new_name.to_owned());
        Ok(self.mutate(&mutation)?.r#changed)
    }

    pub fn begin_authenticator_session(
        &self,
        request: &AuthenticatorRequest,
        executor: Arc<HandlerExecutor>,
        response: Arc<dyn AccountResponse>,
    ) -> binder::Result<()> {
        self.authenticator_session(request, executor, response, false)
    }

    pub fn finish_authenticator_session(
        &self,
        request: &AuthenticatorRequest,
        executor: Arc<HandlerExecutor>,
        response: Arc<dyn AccountResponse>,
    ) -> binder::Result<()> {
        self.authenticator_session(request, executor, response, true)
    }

    pub fn copy_account_to_user(
        &self,
        account: &Account,
        source_user_id: u32,
        target_user_id: u32,
        executor: Arc<HandlerExecutor>,
        response: Arc<dyn AccountResponse>,
    ) -> binder::Result<()> {
        let account = wire::account_to_aidl(account);
        let source_user_id =
            wire::signed(source_user_id, "sourceUserId").map_err(illegal_argument)?;
        let target_user_id =
            wire::signed(target_user_id, "targetUserId").map_err(illegal_argument)?;
        let callback = BnNativeAccountResponse::new_binder(
            ExecutorAccountResponse { executor, response },
            BinderFeatures::default(),
        );
        self.call(|service| {
            service.r#copyAccountToUser(&account, source_user_id, target_user_id, &callback)
        })
    }

    pub fn complete_credentials_permission_request(
        &self,
        session_id: u64,
        granted: bool,
    ) -> binder::Result<()> {
        let session_id = i64::try_from(session_id)
            .map_err(|_| illegal_argument("sessionId exceeds Android signed range"))?;
        self.call(|service| service.r#completeCredentialsPermissionRequest(session_id, granted))
    }

    pub fn add_shared_accounts_from_parent_user(
        &self,
        parent_user_id: u32,
        user_id: u32,
        op_package_name: &str,
    ) -> binder::Result<()> {
        let parent_user_id =
            wire::signed(parent_user_id, "parentUserId").map_err(illegal_argument)?;
        let user_id = wire::signed(user_id, "userId").map_err(illegal_argument)?;
        self.call(|service| {
            service.r#addSharedAccountsFromParentUser(parent_user_id, user_id, op_package_name)
        })
    }

    pub fn some_user_has_account(&self, account: &Account) -> binder::Result<bool> {
        let account = wire::account_to_aidl(account);
        self.call(|service| service.r#someUserHasAccount(&account))
    }

    pub fn has_account_access(
        &self,
        user_id: u32,
        account: &Account,
        package_name: &str,
        uid: u32,
    ) -> binder::Result<bool> {
        let account = wire::account_to_aidl(account);
        let uid = wire::signed(uid, "uid").map_err(illegal_argument)?;
        let user_id = wire::signed(user_id, "userId").map_err(illegal_argument)?;
        self.call(|service| service.r#hasAccountAccess(&account, Some(package_name), uid, user_id))
    }

    pub fn create_request_account_access_intent(
        &self,
        user_id: u32,
        account: &Account,
        package_name: &str,
    ) -> binder::Result<Option<AuthenticatorIntent>> {
        let account = wire::account_to_aidl(account);
        let user_id = wire::signed(user_id, "userId").map_err(illegal_argument)?;
        self.call(|service| {
            service.r#createRequestAccountAccessIntent(&account, package_name, user_id)
        })?
        .as_ref()
        .map(wire::intent_from_aidl)
        .transpose()
        .map_err(illegal_state)
    }

    pub fn update_account_permission(
        &self,
        user_id: u32,
        account: &Account,
        token_type: &str,
        uid: u32,
        value: bool,
    ) -> binder::Result<()> {
        let account = wire::account_to_aidl(account);
        let uid = wire::signed(uid, "uid").map_err(illegal_argument)?;
        let user_id = wire::signed(user_id, "userId").map_err(illegal_argument)?;
        self.call(|service| {
            service.r#updateAccountPermission(&account, token_type, uid, value, user_id)
        })
    }

    pub fn on_account_accessed(&self, access_id: &str) -> binder::Result<()> {
        self.call(|service| service.r#onAccountAccessed(access_id))
    }

    pub fn backup_account_access_grants(&self, user_id: u32) -> binder::Result<Vec<u8>> {
        let user_id = wire::signed(user_id, "userId").map_err(illegal_argument)?;
        self.call(|service| service.r#backupAccountAccessGrants(user_id))
    }

    pub fn restore_account_access_grants(
        &self,
        user_id: u32,
        payload: &[u8],
    ) -> binder::Result<()> {
        let user_id = wire::signed(user_id, "userId").map_err(illegal_argument)?;
        self.call(|service| service.r#restoreAccountAccessGrants(payload, user_id))
    }

    fn authenticator_session(
        &self,
        request: &AuthenticatorRequest,
        executor: Arc<HandlerExecutor>,
        response: Arc<dyn AccountResponse>,
        finish: bool,
    ) -> binder::Result<()> {
        let request = wire::authenticator_request_to_aidl(request).map_err(illegal_argument)?;
        let callback = BnNativeAccountResponse::new_binder(
            ExecutorAccountResponse { executor, response },
            BinderFeatures::default(),
        );
        self.call(|service| {
            if finish {
                service.r#finishAuthenticatorSession(&request, &callback)
            } else {
                service.r#beginAuthenticatorSession(&request, &callback)
            }
        })
    }

    fn mutate(
        &self,
        mutation: &NativeAccountMutation,
    ) -> binder::Result<NativeAccountMutationResult> {
        self.call(|service| service.r#mutateAccount(mutation))
    }

    fn service(&self) -> binder::Result<Strong<dyn INativeAccount>> {
        if let Some(connection) = lock(&self.inner.connection).as_ref() {
            return Ok(connection.service.clone());
        }
        let Some(service_name) = self.inner.service_name else {
            return Err(StatusCode::DEAD_OBJECT.into());
        };
        let service = binder::get_interface::<dyn INativeAccount>(service_name)?;
        self.install_connection(service)
    }

    fn install_connection(
        &self,
        service: Strong<dyn INativeAccount>,
    ) -> binder::Result<Strong<dyn INativeAccount>> {
        let id = self
            .inner
            .next_connection_id
            .fetch_add(1, Ordering::Relaxed);
        let mut binder = service.as_binder();
        let died = Arc::new(AtomicBool::new(false));
        let mut death_recipient = if binder.is_remote() {
            let weak = Arc::downgrade(&self.inner);
            let died_for_callback = died.clone();
            let mut recipient = DeathRecipient::new(move || {
                died_for_callback.store(true, Ordering::Release);
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                let mut connection = lock(&inner.connection);
                if connection.as_ref().map(|connection| connection.id) == Some(id) {
                    connection.take();
                }
            });
            binder.link_to_death(&mut recipient)?;
            Some(recipient)
        } else {
            None
        };
        let mut connection = lock(&self.inner.connection);
        if let Some(existing) = connection.as_ref() {
            let existing = existing.service.clone();
            drop(connection);
            if !died.load(Ordering::Acquire) {
                if let Some(mut recipient) = death_recipient.take() {
                    let _ = binder.unlink_to_death(&mut recipient);
                }
            }
            return Ok(existing);
        }
        if died.load(Ordering::Acquire) {
            return Err(StatusCode::DEAD_OBJECT.into());
        }
        *connection = Some(ClientConnection {
            id,
            service: service.clone(),
            death_recipient,
            died,
        });
        Ok(service)
    }

    fn call<T>(
        &self,
        operation: impl FnOnce(&Strong<dyn INativeAccount>) -> binder::Result<T>,
    ) -> binder::Result<T> {
        let service = self.service()?;
        let result = operation(&service);
        if result.as_ref().err().map_or(false, |status| {
            status.transaction_error() == StatusCode::DEAD_OBJECT
        }) {
            let stale = {
                let mut connection = lock(&self.inner.connection);
                if connection
                    .as_ref()
                    .map_or(false, |connection| connection.service == service)
                {
                    connection.take()
                } else {
                    None
                }
            };
            drop(stale);
        }
        result
    }
}

struct ExecutorAccountResponse {
    // AccountManager's client APIs dispatch callback results through the caller's Handler. A
    // HandlerExecutor is the shared Runtime form of that exact placement; arbitrary worker
    // executors would alter callback ordering, Looper identity and thread topology.
    executor: Arc<HandlerExecutor>,
    response: Arc<dyn AccountResponse>,
}

impl Interface for ExecutorAccountResponse {}

impl INativeAccountResponse for ExecutorAccountResponse {
    fn r#onResult(&self, result: &NativeAuthenticatorResult) -> binder::Result<()> {
        let response = self.response.clone();
        let task: Box<dyn FnOnce() + Send> = match wire::authenticator_result_from_aidl(result) {
            Ok(result) => Box::new(move || {
                let _ = response.on_result(result);
            }),
            Err(error) => Box::new(move || {
                let _ = response.on_error(ERROR_CODE_INVALID_RESPONSE, &error);
            }),
        };
        self.executor
            .execute(task)
            .map_err(|error| illegal_state(error.to_string()))
    }

    fn r#onError(&self, error_code: i32, error_message: &str) -> binder::Result<()> {
        let response = self.response.clone();
        let error_message = error_message.to_owned();
        self.executor
            .execute(Box::new(move || {
                let _ = response.on_error(error_code, &error_message);
            }))
            .map_err(|error| illegal_state(error.to_string()))
    }
}

pub const ACCOUNT_MANAGER_PERMISSION: &str = "android.permission.ACCOUNT_MANAGER";

/// App-process permission boundary corresponding to the generated
/// `IAccountAuthenticator.Stub.*_enforcePermission` calls in API 34.
pub trait AccountAuthenticatorPermissionChecker: Send + Sync {
    fn has_permission(&self, caller: AccountCaller, permission: &str) -> Result<bool, String>;
}

/// Native system-APP implementation of the authenticator transport.
pub struct NativeAccountAuthenticatorService {
    authenticator: Arc<dyn AccountAuthenticator>,
    permission_checker: Arc<dyn AccountAuthenticatorPermissionChecker>,
}

impl NativeAccountAuthenticatorService {
    pub fn new(
        authenticator: Arc<dyn AccountAuthenticator>,
        permission_checker: Arc<dyn AccountAuthenticatorPermissionChecker>,
    ) -> Self {
        Self {
            authenticator,
            permission_checker,
        }
    }

    pub fn into_binder(self) -> Strong<dyn INativeAccountAuthenticator> {
        BnNativeAccountAuthenticator::new_binder(self, BinderFeatures::default())
    }
}

impl Interface for NativeAccountAuthenticatorService {}

impl INativeAccountAuthenticator for NativeAccountAuthenticatorService {
    fn r#execute(
        &self,
        request: &NativeAuthenticatorRequest,
        response: &Strong<dyn INativeAccountAuthenticatorResponse>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = AccountCaller {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid(),
        };
        if !self
            .permission_checker
            .has_permission(caller, ACCOUNT_MANAGER_PERMISSION)
            .map_err(illegal_state)?
        {
            return Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some(format!(
                    "UID {} lacks {ACCOUNT_MANAGER_PERMISSION}",
                    caller.uid
                )),
            ));
        }
        let request =
            wire::authenticator_request_from_aidl_trusted(request).map_err(illegal_argument)?;
        let response: Arc<dyn AccountAuthenticatorCallback> =
            Arc::new(RemoteAuthenticatorResponse {
                response: response.clone(),
            });
        self.authenticator
            .execute(request, response)
            .map_err(illegal_state)
    }
}

struct RemoteAuthenticatorResponse {
    response: Strong<dyn INativeAccountAuthenticatorResponse>,
}

impl AccountAuthenticatorCallback for RemoteAuthenticatorResponse {
    fn on_result(&self, result: AuthenticatorResult) {
        let _ = self
            .response
            .r#onResult(&wire::authenticator_result_to_aidl(&result));
    }

    fn on_request_continued(&self) {
        let _ = self.response.r#onRequestContinued();
    }

    fn on_error(&self, error_code: i32, error_message: String) {
        let _ = self.response.r#onError(error_code, &error_message);
    }
}

fn mutation(
    kind: i32,
    user_id: u32,
    account: Option<&Account>,
) -> binder::Result<NativeAccountMutation> {
    Ok(NativeAccountMutation {
        kind,
        r#userId: wire::signed(user_id, "userId").map_err(illegal_argument)?,
        r#account: account.map(wire::account_to_aidl),
        r#accountType: None,
        r#newName: None,
        r#password: None,
        r#tokenType: None,
        r#authToken: None,
        r#key: None,
        r#value: None,
        r#packageName: None,
        r#uid: -1,
        r#visibility: 0,
        r#enabled: false,
        r#extras: NativeBundle {
            r#values: Vec::new(),
        },
        r#accountVisibility: Vec::new(),
    })
}

fn account_result(result: NativeAccountMutationResult) -> binder::Result<Option<Account>> {
    result
        .r#account
        .as_ref()
        .map(wire::account_from_aidl)
        .transpose()
        .map_err(illegal_state)
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

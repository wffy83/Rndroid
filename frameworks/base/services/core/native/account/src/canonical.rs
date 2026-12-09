// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Framework's canonical IAccountManager Stub allocator. Business state remains
//! in the original com.android.server.accounts.AccountManagerService implementation.
use binder::{BinderFeatures, Interface, Strong};
use std::sync::Arc;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::INativeAccount::{BnNativeAccount, INativeAccount};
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

/// Allocates Bn and its class in this same Framework owner as FromIBinder. The
/// non-generic entry prevents an SS monomorphization from issuing a second class.
pub fn create_service_binder(service: Arc<dyn INativeAccount>) -> Strong<dyn INativeAccount> {
    BnNativeAccount::new_binder(AccountStub(service), BinderFeatures::default())
}
/// The exact same class test used by this Framework FromIBinder, not is_remote().
/// A host-local Binder with only a matching descriptor is still a proxy.
pub(super) fn is_direct_service(service: &Strong<dyn INativeAccount>) -> bool {
    binder::binder_impl::Binder::<BnNativeAccount>::try_from(service.as_binder()).is_ok()
}
struct AccountStub(Arc<dyn INativeAccount>);
impl Interface for AccountStub {}
impl INativeAccount for AccountStub {
    fn r#queryAccounts(&self, query: &NativeAccountQuery) -> binder::Result<Vec<AidlAccount>> {
        self.0.r#queryAccounts(query)
    }
    fn r#getAuthenticatorTypes(
        &self,
        user_id: i32,
    ) -> binder::Result<Vec<NativeAuthenticatorDescription>> {
        self.0.r#getAuthenticatorTypes(user_id)
    }
    fn r#mutateAccount(
        &self,
        mutation: &NativeAccountMutation,
    ) -> binder::Result<NativeAccountMutationResult> {
        self.0.r#mutateAccount(mutation)
    }
    fn r#getAccountVisibility(
        &self,
        account: &AidlAccount,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<i32> {
        self.0
            .r#getAccountVisibility(account, package_name, user_id)
    }
    fn r#getPackagesAndVisibilityForAccount(
        &self,
        account: &AidlAccount,
        user_id: i32,
    ) -> binder::Result<Vec<NativePackageVisibility>> {
        self.0
            .r#getPackagesAndVisibilityForAccount(account, user_id)
    }
    fn r#getAccountsAndVisibilityForPackage(
        &self,
        package_name: &str,
        account_type: Option<&str>,
        user_id: i32,
    ) -> binder::Result<Vec<NativeAccountVisibility>> {
        self.0
            .r#getAccountsAndVisibilityForPackage(package_name, account_type, user_id)
    }
    fn r#beginAuthenticatorSession(
        &self,
        request: &NativeAuthenticatorRequest,
        response: &Strong<dyn INativeAccountResponse>,
    ) -> binder::Result<()> {
        self.0.r#beginAuthenticatorSession(request, response)
    }
    fn r#finishAuthenticatorSession(
        &self,
        request: &NativeAuthenticatorRequest,
        response: &Strong<dyn INativeAccountResponse>,
    ) -> binder::Result<()> {
        self.0.r#finishAuthenticatorSession(request, response)
    }
    fn r#copyAccountToUser(
        &self,
        account: &AidlAccount,
        source_user_id: i32,
        target_user_id: i32,
        response: &Strong<dyn INativeAccountResponse>,
    ) -> binder::Result<()> {
        self.0
            .r#copyAccountToUser(account, source_user_id, target_user_id, response)
    }
    fn r#completeCredentialsPermissionRequest(
        &self,
        session_id: i64,
        granted: bool,
    ) -> binder::Result<()> {
        self.0
            .r#completeCredentialsPermissionRequest(session_id, granted)
    }
    fn r#addSharedAccountsFromParentUser(
        &self,
        parent_user_id: i32,
        user_id: i32,
        op_package_name: &str,
    ) -> binder::Result<()> {
        self.0
            .r#addSharedAccountsFromParentUser(parent_user_id, user_id, op_package_name)
    }
    fn r#someUserHasAccount(&self, account: &AidlAccount) -> binder::Result<bool> {
        self.0.r#someUserHasAccount(account)
    }
    fn r#hasAccountAccess(
        &self,
        account: &AidlAccount,
        package_name: Option<&str>,
        uid: i32,
        user_id: i32,
    ) -> binder::Result<bool> {
        self.0
            .r#hasAccountAccess(account, package_name, uid, user_id)
    }
    fn r#createRequestAccountAccessIntent(
        &self,
        account: &AidlAccount,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<Option<NativeAuthenticatorIntent>> {
        self.0
            .r#createRequestAccountAccessIntent(account, package_name, user_id)
    }
    fn r#updateAccountPermission(
        &self,
        account: &AidlAccount,
        token_type: &str,
        uid: i32,
        value: bool,
        user_id: i32,
    ) -> binder::Result<()> {
        self.0
            .r#updateAccountPermission(account, token_type, uid, value, user_id)
    }
    fn r#onAccountAccessed(&self, access_id: &str) -> binder::Result<()> {
        self.0.r#onAccountAccessed(access_id)
    }
    fn r#registerAccountListener(
        &self,
        account_types: Option<&[Option<String>]>,
        op_package_name: &str,
    ) -> binder::Result<()> {
        self.0
            .r#registerAccountListener(account_types, op_package_name)
    }
    fn r#unregisterAccountListener(
        &self,
        account_types: Option<&[Option<String>]>,
        op_package_name: &str,
    ) -> binder::Result<()> {
        self.0
            .r#unregisterAccountListener(account_types, op_package_name)
    }
    fn r#backupAccountAccessGrants(&self, user_id: i32) -> binder::Result<Vec<u8>> {
        self.0.r#backupAccountAccessGrants(user_id)
    }
    fn r#restoreAccountAccessGrants(&self, payload: &[u8], user_id: i32) -> binder::Result<()> {
        self.0.r#restoreAccountAccessGrants(payload, user_id)
    }
}

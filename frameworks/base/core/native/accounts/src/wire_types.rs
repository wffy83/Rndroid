// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Existing Account typed-AIDL projections and Framework Binder callbacks.
//! AccountBundle is only the existing wire projection; android.os.Bundle remains native_bundle.

#[cfg(not(native_framework_libcore))]
extern crate self as native_account_wire_types;
#[cfg(not(native_framework_libcore))]
extern crate native_account_framework_values;

use crate::native_account_framework_values::Account;
use std::collections::BTreeMap;

/// Bundle value kinds retained by the Native Account public/client boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AccountValue {
    /// Original typed-AIDL variant.
    Null,
    /// Original typed-AIDL variant.
    String(String),
    /// Original typed-AIDL variant.
    I64(i64),
    /// Original typed-AIDL variant.
    Bool(bool),
    /// Original typed-AIDL variant.
    Bytes(Vec<u8>),
    /// Original typed-AIDL variant.
    StringArray(Vec<String>),
    /// Original typed-AIDL variant.
    Account(Account),
    /// Original typed-AIDL variant.
    Accounts(Vec<Account>),
}

/// Original Account boundary AccountBundle.
pub type AccountBundle = BTreeMap<String, AccountValue>;

/// Original Account boundary AccountCaller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccountCaller {
    /// Original Account boundary uid.
    pub uid: u32,
    /// Original Account boundary pid.
    pub pid: i32,
}

impl AccountCaller {
    /// Original Account boundary user_id.
    pub fn user_id(self) -> u32 {
        self.uid / 100_000
    }

    /// Original Account boundary app_id.
    pub fn app_id(self) -> u32 {
        self.uid % 100_000
    }
}

/// Original Account boundary AccountQueryKind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccountQueryKind {
    /// Original typed-AIDL variant.
    Visible,
    /// Original typed-AIDL variant.
    ManagedByCaller,
    /// Original typed-AIDL variant.
    ForPackage,
    /// Original typed-AIDL variant.
    Shared,
}

/// Original Account boundary AccountQuery.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountQuery {
    /// Original Account boundary kind.
    pub kind: AccountQueryKind,
    /// Original Account boundary user_id.
    pub user_id: u32,
    /// Original Account boundary account_type.
    pub account_type: Option<String>,
    /// Original Account boundary package_name.
    pub package_name: Option<String>,
    /// Original Account boundary op_package_name.
    pub op_package_name: Option<String>,
    /// Original Account boundary package_uid.
    pub package_uid: Option<u32>,
    /// Original Account boundary features.
    pub features: Vec<String>,
    /// Original Account boundary include_user_managed_not_visible.
    pub include_user_managed_not_visible: bool,
}

/// Original Account boundary AuthenticatorOperation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthenticatorOperation {
    /// Original typed-AIDL variant.
    AddAccount,
    /// Original typed-AIDL variant.
    ConfirmCredentials,
    /// Original typed-AIDL variant.
    GetAuthToken,
    /// Original typed-AIDL variant.
    UpdateCredentials,
    /// Original typed-AIDL variant.
    EditProperties,
    /// Original typed-AIDL variant.
    HasFeatures,
    /// Original typed-AIDL variant.
    GetAccountRemovalAllowed,
    /// Original typed-AIDL variant.
    GetAccountCredentialsForCloning,
    /// Original typed-AIDL variant.
    AddAccountFromCredentials,
    /// Original typed-AIDL variant.
    StartAddAccountSession,
    /// Original typed-AIDL variant.
    StartUpdateCredentialsSession,
    /// Original typed-AIDL variant.
    FinishSession,
    /// Original typed-AIDL variant.
    IsCredentialsUpdateSuggested,
    /// Internal/system-only leg used by getAuthToken when the caller lacks a grant.
    GetAuthTokenLabel,
}

/// Original Account boundary AuthenticatorRequest.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthenticatorRequest {
    /// Original Account boundary operation.
    pub operation: AuthenticatorOperation,
    /// Original Account boundary user_id.
    pub user_id: u32,
    /// Original Account boundary account_type.
    pub account_type: String,
    /// Original Account boundary account.
    pub account: Option<Account>,
    /// Original Account boundary auth_token_type.
    pub auth_token_type: Option<String>,
    /// Original Account boundary required_features.
    pub required_features: Vec<String>,
    /// Original Account boundary package_name.
    pub package_name: Option<String>,
    /// Original Account boundary caller.
    pub caller: AccountCaller,
    /// Original Account boundary expect_activity_launch.
    pub expect_activity_launch: bool,
    /// Original Account boundary notify_on_auth_failure.
    pub notify_on_auth_failure: bool,
    /// Original Account boundary strip_auth_token_from_result.
    pub strip_auth_token_from_result: bool,
    /// Original Account boundary password_forwarding_allowed.
    pub password_forwarding_allowed: bool,
    /// Original Account boundary auth_details_required.
    pub auth_details_required: bool,
    /// Original Account boundary update_last_authenticated_time.
    pub update_last_authenticated_time: bool,
    /// Original Account boundary options.
    pub options: AccountBundle,
    /// Original Account boundary encrypted_session.
    pub encrypted_session: Vec<u8>,
}

/// Original Account boundary AuthenticatorResult.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthenticatorResult {
    /// Original Account boundary bundle.
    pub bundle: AccountBundle,
    /// Original Account boundary intent.
    pub intent: Option<AuthenticatorIntent>,
    /// Original Account boundary session_bundle.
    pub session_bundle: Option<AccountBundle>,
    /// Original Account boundary encrypted_session.
    pub encrypted_session: Vec<u8>,
}

/// Original Account boundary AuthenticatorIntent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthenticatorIntent {
    /// Original Account boundary action.
    pub action: Option<String>,
    /// Original Account boundary package_name.
    pub package_name: Option<String>,
    /// Original Account boundary class_name.
    pub class_name: Option<String>,
    /// Original Account boundary data_uri.
    pub data_uri: Option<String>,
    /// Original Account boundary mime_type.
    pub mime_type: Option<String>,
    /// Original Account boundary categories.
    pub categories: Vec<String>,
    /// Original Account boundary flags.
    pub flags: u32,
    /// Original Account boundary has_selector.
    pub has_selector: bool,
    /// Original Account boundary extras.
    pub extras: AccountBundle,
}

/// Framework IAccountManagerResponse callback, not the service Session wrapper.
pub trait AccountResponse: Send + Sync {
    /// Deliver the original successful payload.
    fn on_result(&self, result: AuthenticatorResult) -> Result<(), String>;
    /// Deliver the original error code and message.
    fn on_error(&self, error_code: i32, error_message: &str) -> Result<(), String>;
}
/// Framework IAccountAuthenticatorResponse callback.
pub trait AccountAuthenticatorCallback: Send + Sync {
    /// Deliver the original successful payload.
    fn on_result(&self, result: AuthenticatorResult);
    /// Retain the original request-continuation notification.
    fn on_request_continued(&self);
    /// Deliver the original error code and message.
    fn on_error(&self, error_code: i32, error_message: String);
}
/// Original Framework AbstractAccountAuthenticator Binder endpoint.
pub trait AccountAuthenticator: Send + Sync {
    /// Execute the original request with its retained response.
    fn execute(
        &self,
        request: AuthenticatorRequest,
        response: std::sync::Arc<dyn AccountAuthenticatorCallback>,
    ) -> Result<(), String>;
}
/// Existing stateless Account Binder parcel conversions.
pub mod wire {
    use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAccount::NativeAccount as AidlAccount;
    use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAccountQuery::NativeAccountQuery as AidlAccountQuery;
    use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAuthenticatorDescription::NativeAuthenticatorDescription as AidlAuthenticatorDescription;
    use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAuthenticatorIntent::NativeAuthenticatorIntent as AidlAuthenticatorIntent;
    use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAuthenticatorRequest::NativeAuthenticatorRequest as AidlAuthenticatorRequest;
    use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAuthenticatorResult::NativeAuthenticatorResult as AidlAuthenticatorResult;
    use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeBundle::NativeBundle as AidlBundle;
    use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeValue::NativeValue as AidlValue;
    use crate::native_account_framework_values::{Account, AuthenticatorDescription};
    use super::{AccountBundle, AccountCaller, AccountQuery, AccountQueryKind, AccountValue,
        AuthenticatorIntent, AuthenticatorOperation, AuthenticatorRequest, AuthenticatorResult};
    use std::collections::BTreeMap;

    const VALUE_STRING: i32 = 0;
    const VALUE_LONG: i32 = 1;
    const VALUE_BOOLEAN: i32 = 2;
    const VALUE_BYTES: i32 = 3;
    const VALUE_STRING_ARRAY: i32 = 4;
    const VALUE_ACCOUNT: i32 = 5;
    const VALUE_ACCOUNTS: i32 = 6;
    const VALUE_NULL: i32 = 7;

    /// Original Account boundary MUTATION_ADD_EXPLICIT.
    pub const MUTATION_ADD_EXPLICIT: i32 = 0;
    /// Original Account boundary MUTATION_REMOVE_EXPLICIT.
    pub const MUTATION_REMOVE_EXPLICIT: i32 = 1;
    /// Original Account boundary MUTATION_RENAME.
    pub const MUTATION_RENAME: i32 = 2;
    /// Original Account boundary MUTATION_GET_PASSWORD.
    pub const MUTATION_GET_PASSWORD: i32 = 3;
    /// Original Account boundary MUTATION_SET_PASSWORD.
    pub const MUTATION_SET_PASSWORD: i32 = 4;
    /// Original Account boundary MUTATION_GET_USER_DATA.
    pub const MUTATION_GET_USER_DATA: i32 = 5;
    /// Original Account boundary MUTATION_SET_USER_DATA.
    pub const MUTATION_SET_USER_DATA: i32 = 6;
    /// Original Account boundary MUTATION_PEEK_AUTH_TOKEN.
    pub const MUTATION_PEEK_AUTH_TOKEN: i32 = 7;
    /// Original Account boundary MUTATION_SET_AUTH_TOKEN.
    pub const MUTATION_SET_AUTH_TOKEN: i32 = 8;
    /// Original Account boundary MUTATION_INVALIDATE_AUTH_TOKEN.
    pub const MUTATION_INVALIDATE_AUTH_TOKEN: i32 = 9;
    /// Original Account boundary MUTATION_SET_VISIBILITY.
    pub const MUTATION_SET_VISIBILITY: i32 = 10;
    /// Original Account boundary MUTATION_ADD_SHARED.
    pub const MUTATION_ADD_SHARED: i32 = 11;
    /// Original Account boundary MUTATION_REMOVE_SHARED.
    pub const MUTATION_REMOVE_SHARED: i32 = 12;
    /// Original Account boundary MUTATION_RENAME_SHARED.
    pub const MUTATION_RENAME_SHARED: i32 = 13;
    /// Original Account boundary MUTATION_GET_PREVIOUS_NAME.
    pub const MUTATION_GET_PREVIOUS_NAME: i32 = 14;
    /// Original Account boundary MUTATION_ACCOUNT_AUTHENTICATED.
    pub const MUTATION_ACCOUNT_AUTHENTICATED: i32 = 15;

    /// Original Account boundary account_from_aidl.
    pub fn account_from_aidl(value: &AidlAccount) -> Result<Account, String> {
        let account = Account {
            name: value.r#name.clone(),
            account_type: value.r#type.clone(),
            access_id: value.r#accessId.clone(),
        };
        account.validate().map_err(|error| error.to_string())?;
        Ok(account)
    }

    /// Original Account boundary account_to_aidl.
    pub fn account_to_aidl(value: &Account) -> AidlAccount {
        AidlAccount {
            r#name: value.name.clone(),
            r#type: value.account_type.clone(),
            r#accessId: value.access_id.clone(),
        }
    }

    /// Original Account boundary query_from_aidl.
    pub fn query_from_aidl(value: &AidlAccountQuery) -> Result<AccountQuery, String> {
        Ok(AccountQuery {
            kind: match value.r#kind {
                0 => AccountQueryKind::Visible,
                1 => AccountQueryKind::ManagedByCaller,
                2 => AccountQueryKind::ForPackage,
                3 => AccountQueryKind::Shared,
                unknown => return Err(format!("unknown Account query kind {unknown}")),
            },
            user_id: unsigned(value.r#userId, "userId")?,
            account_type: value.r#accountType.clone(),
            package_name: value.r#packageName.clone(),
            op_package_name: value.r#opPackageName.clone(),
            package_uid: optional_unsigned(value.r#packageUid, "packageUid")?,
            features: value.r#features.clone(),
            include_user_managed_not_visible: value.r#includeUserManagedNotVisible,
        })
    }

    /// Original Account boundary query_to_aidl.
    pub fn query_to_aidl(value: &AccountQuery) -> Result<AidlAccountQuery, String> {
        Ok(AidlAccountQuery {
            r#kind: match value.kind {
                AccountQueryKind::Visible => 0,
                AccountQueryKind::ManagedByCaller => 1,
                AccountQueryKind::ForPackage => 2,
                AccountQueryKind::Shared => 3,
            },
            r#userId: signed(value.user_id, "userId")?,
            r#accountType: value.account_type.clone(),
            r#packageName: value.package_name.clone(),
            r#opPackageName: value.op_package_name.clone(),
            r#packageUid: value
                .package_uid
                .map(|uid| signed(uid, "packageUid"))
                .transpose()?
                .unwrap_or(-1),
            r#features: value.features.clone(),
            r#includeUserManagedNotVisible: value.include_user_managed_not_visible,
        })
    }

    /// Original Account boundary bundle_from_aidl.
    pub fn bundle_from_aidl(value: &AidlBundle) -> Result<AccountBundle, String> {
        let mut result = BTreeMap::new();
        for item in &value.r#values {
            let converted = match item.r#kind {
                VALUE_STRING => AccountValue::String(required_string(
                    item.r#stringValue.as_deref(),
                    "stringValue",
                )?),
                VALUE_LONG => AccountValue::I64(item.r#longValue),
                VALUE_BOOLEAN => AccountValue::Bool(item.r#booleanValue),
                VALUE_BYTES => AccountValue::Bytes(item.r#bytesValue.clone()),
                VALUE_STRING_ARRAY => AccountValue::StringArray(item.r#stringArrayValue.clone()),
                VALUE_ACCOUNT => AccountValue::Account(account_from_aidl(
                    item.r#accountValue
                        .as_ref()
                        .ok_or_else(|| "Account value is absent".to_owned())?,
                )?),
                VALUE_ACCOUNTS => AccountValue::Accounts(
                    item.r#accountsValue
                        .iter()
                        .map(account_from_aidl)
                        .collect::<Result<Vec<_>, _>>()?,
                ),
                VALUE_NULL => AccountValue::Null,
                unknown => return Err(format!("unknown Account bundle value kind {unknown}")),
            };
            // Bundle keys are ordinary non-null Strings; an empty key is valid. A Bundle is a map,
            // so a hand-crafted typed parcel with a duplicate key has the same last-value-wins
            // projection rather than acquiring a Native-only validation failure.
            result.insert(item.r#key.clone(), converted);
        }
        Ok(result)
    }

    /// Original Account boundary bundle_to_aidl.
    pub fn bundle_to_aidl(value: &AccountBundle) -> AidlBundle {
        AidlBundle {
            r#values: value
                .iter()
                .map(|(key, value)| {
                    let mut item = AidlValue {
                        r#key: key.clone(),
                        r#kind: VALUE_STRING,
                        r#stringValue: None,
                        r#longValue: 0,
                        r#booleanValue: false,
                        r#bytesValue: Vec::new(),
                        r#stringArrayValue: Vec::new(),
                        r#accountValue: None,
                        r#accountsValue: Vec::new(),
                    };
                    match value {
                        AccountValue::Null => item.r#kind = VALUE_NULL,
                        AccountValue::String(value) => item.r#stringValue = Some(value.clone()),
                        AccountValue::I64(value) => {
                            item.r#kind = VALUE_LONG;
                            item.r#longValue = *value;
                        }
                        AccountValue::Bool(value) => {
                            item.r#kind = VALUE_BOOLEAN;
                            item.r#booleanValue = *value;
                        }
                        AccountValue::Bytes(value) => {
                            item.r#kind = VALUE_BYTES;
                            item.r#bytesValue = value.clone();
                        }
                        AccountValue::StringArray(value) => {
                            item.r#kind = VALUE_STRING_ARRAY;
                            item.r#stringArrayValue = value.clone();
                        }
                        AccountValue::Account(value) => {
                            item.r#kind = VALUE_ACCOUNT;
                            item.r#accountValue = Some(account_to_aidl(value));
                        }
                        AccountValue::Accounts(value) => {
                            item.r#kind = VALUE_ACCOUNTS;
                            item.r#accountsValue = value.iter().map(account_to_aidl).collect();
                        }
                    }
                    item
                })
                .collect(),
        }
    }

    /// Original Account boundary description_to_aidl.
    pub fn description_to_aidl(
        value: &AuthenticatorDescription,
        class_name: &str,
        uid: u32,
    ) -> Result<AidlAuthenticatorDescription, String> {
        Ok(AidlAuthenticatorDescription {
            r#type: value.account_type.clone(),
            r#packageName: value.package_name.clone(),
            r#className: class_name.to_owned(),
            r#uid: signed(uid, "authenticator uid")?,
            r#labelId: value.label_id,
            r#iconId: value.icon_id,
            r#smallIconId: value.small_icon_id,
            r#accountPreferencesId: value.account_preferences_id,
            r#customTokens: value.custom_tokens,
        })
    }

    /// Original Account boundary description_from_aidl.
    pub fn description_from_aidl(
        value: &AidlAuthenticatorDescription,
    ) -> Result<AuthenticatorDescription, String> {
        unsigned(value.r#uid, "authenticator uid")?;
        let description = AuthenticatorDescription {
            account_type: value.r#type.clone(),
            package_name: value.r#packageName.clone(),
            label_id: value.r#labelId,
            icon_id: value.r#iconId,
            small_icon_id: value.r#smallIconId,
            account_preferences_id: value.r#accountPreferencesId,
            custom_tokens: value.r#customTokens,
        };
        if description.account_type.is_empty() {
            return Err(
                "invalid account argument: authenticator account type must not be empty".to_owned(),
            );
        }
        if description.package_name.is_empty() || value.r#className.is_empty() {
            return Err(
                "invalid account argument: authenticator component must be explicit".to_owned(),
            );
        }
        Ok(description)
    }

    /// Original Account boundary authenticator_request_from_aidl.
    pub fn authenticator_request_from_aidl(
        value: &AidlAuthenticatorRequest,
        caller: AccountCaller,
    ) -> Result<AuthenticatorRequest, String> {
        Ok(AuthenticatorRequest {
            operation: operation_from_i32(value.r#kind)?,
            user_id: unsigned(value.r#userId, "userId")?,
            account_type: value.r#accountType.clone(),
            account: value
                .r#account
                .as_ref()
                .map(account_from_aidl)
                .transpose()?,
            auth_token_type: value.r#authTokenType.clone(),
            required_features: value.r#features.clone(),
            package_name: value.r#packageName.clone(),
            caller,
            expect_activity_launch: value.r#expectActivityLaunch,
            notify_on_auth_failure: value.r#notifyOnAuthFailure,
            strip_auth_token_from_result: value.r#stripAuthTokenFromResult,
            password_forwarding_allowed: value.r#passwordForwardingAllowed,
            auth_details_required: value.r#authDetailsRequired,
            update_last_authenticated_time: value.r#updateLastAuthenticatedTime,
            options: bundle_from_aidl(&value.r#options)?,
            encrypted_session: value.r#encryptedSession.clone(),
        })
    }

    /// Original Account boundary authenticator_request_from_aidl_trusted.
    pub fn authenticator_request_from_aidl_trusted(
        value: &AidlAuthenticatorRequest,
    ) -> Result<AuthenticatorRequest, String> {
        authenticator_request_from_aidl(
            value,
            AccountCaller {
                uid: unsigned(value.r#callerUid, "callerUid")?,
                pid: value.r#callerPid,
            },
        )
    }

    /// Original Account boundary authenticator_request_to_aidl.
    pub fn authenticator_request_to_aidl(
        value: &AuthenticatorRequest,
    ) -> Result<AidlAuthenticatorRequest, String> {
        Ok(AidlAuthenticatorRequest {
            r#kind: operation_to_i32(value.operation),
            r#userId: signed(value.user_id, "userId")?,
            r#accountType: value.account_type.clone(),
            r#account: value.account.as_ref().map(account_to_aidl),
            r#authTokenType: value.auth_token_type.clone(),
            r#features: value.required_features.clone(),
            r#packageName: value.package_name.clone(),
            r#callerUid: signed(value.caller.uid, "callerUid")?,
            r#callerPid: value.caller.pid,
            r#expectActivityLaunch: value.expect_activity_launch,
            r#notifyOnAuthFailure: value.notify_on_auth_failure,
            r#stripAuthTokenFromResult: value.strip_auth_token_from_result,
            r#passwordForwardingAllowed: value.password_forwarding_allowed,
            r#authDetailsRequired: value.auth_details_required,
            r#updateLastAuthenticatedTime: value.update_last_authenticated_time,
            r#options: bundle_to_aidl(&value.options),
            r#encryptedSession: value.encrypted_session.clone(),
        })
    }

    /// Original Account boundary authenticator_result_from_aidl.
    pub fn authenticator_result_from_aidl(
        value: &AidlAuthenticatorResult,
    ) -> Result<AuthenticatorResult, String> {
        Ok(AuthenticatorResult {
            bundle: bundle_from_aidl(&value.r#result)?,
            intent: value.r#intent.as_ref().map(intent_from_aidl).transpose()?,
            session_bundle: value
                .r#hasSessionBundle
                .then(|| bundle_from_aidl(&value.r#sessionBundle))
                .transpose()?,
            encrypted_session: value.r#encryptedSession.clone(),
        })
    }

    /// Original Account boundary authenticator_result_to_aidl.
    pub fn authenticator_result_to_aidl(value: &AuthenticatorResult) -> AidlAuthenticatorResult {
        AidlAuthenticatorResult {
            r#result: bundle_to_aidl(&value.bundle),
            r#intent: value.intent.as_ref().map(intent_to_aidl),
            r#hasSessionBundle: value.session_bundle.is_some(),
            r#sessionBundle: value
                .session_bundle
                .as_ref()
                .map(bundle_to_aidl)
                .unwrap_or_else(|| bundle_to_aidl(&AccountBundle::new())),
            r#encryptedSession: value.encrypted_session.clone(),
        }
    }

    /// Original Account boundary intent_from_aidl.
    pub fn intent_from_aidl(
        value: &AidlAuthenticatorIntent,
    ) -> Result<AuthenticatorIntent, String> {
        Ok(AuthenticatorIntent {
            action: value.r#action.clone(),
            package_name: value.r#packageName.clone(),
            class_name: value.r#className.clone(),
            data_uri: value.r#dataUri.clone(),
            mime_type: value.r#mimeType.clone(),
            categories: value.r#categories.clone(),
            flags: value.r#flags as u32,
            has_selector: value.r#hasSelector,
            extras: bundle_from_aidl(&value.r#extras)?,
        })
    }

    /// Original Account boundary intent_to_aidl.
    pub fn intent_to_aidl(value: &AuthenticatorIntent) -> AidlAuthenticatorIntent {
        AidlAuthenticatorIntent {
            r#action: value.action.clone(),
            r#packageName: value.package_name.clone(),
            r#className: value.class_name.clone(),
            r#dataUri: value.data_uri.clone(),
            r#mimeType: value.mime_type.clone(),
            r#categories: value.categories.clone(),
            r#flags: value.flags as i32,
            r#hasSelector: value.has_selector,
            r#extras: bundle_to_aidl(&value.extras),
        }
    }

    fn operation_from_i32(value: i32) -> Result<AuthenticatorOperation, String> {
        match value {
            0 => Ok(AuthenticatorOperation::AddAccount),
            1 => Ok(AuthenticatorOperation::ConfirmCredentials),
            2 => Ok(AuthenticatorOperation::GetAuthToken),
            3 => Ok(AuthenticatorOperation::UpdateCredentials),
            4 => Ok(AuthenticatorOperation::EditProperties),
            5 => Ok(AuthenticatorOperation::HasFeatures),
            6 => Ok(AuthenticatorOperation::GetAccountRemovalAllowed),
            7 => Ok(AuthenticatorOperation::GetAccountCredentialsForCloning),
            8 => Ok(AuthenticatorOperation::AddAccountFromCredentials),
            9 => Ok(AuthenticatorOperation::StartAddAccountSession),
            10 => Ok(AuthenticatorOperation::StartUpdateCredentialsSession),
            11 => Ok(AuthenticatorOperation::FinishSession),
            12 => Ok(AuthenticatorOperation::IsCredentialsUpdateSuggested),
            13 => Ok(AuthenticatorOperation::GetAuthTokenLabel),
            unknown => Err(format!("unknown authenticator operation {unknown}")),
        }
    }

    fn operation_to_i32(value: AuthenticatorOperation) -> i32 {
        match value {
            AuthenticatorOperation::AddAccount => 0,
            AuthenticatorOperation::ConfirmCredentials => 1,
            AuthenticatorOperation::GetAuthToken => 2,
            AuthenticatorOperation::UpdateCredentials => 3,
            AuthenticatorOperation::EditProperties => 4,
            AuthenticatorOperation::HasFeatures => 5,
            AuthenticatorOperation::GetAccountRemovalAllowed => 6,
            AuthenticatorOperation::GetAccountCredentialsForCloning => 7,
            AuthenticatorOperation::AddAccountFromCredentials => 8,
            AuthenticatorOperation::StartAddAccountSession => 9,
            AuthenticatorOperation::StartUpdateCredentialsSession => 10,
            AuthenticatorOperation::FinishSession => 11,
            AuthenticatorOperation::IsCredentialsUpdateSuggested => 12,
            AuthenticatorOperation::GetAuthTokenLabel => 13,
        }
    }

    /// Original Account boundary unsigned.
    pub fn unsigned(value: i32, name: &str) -> Result<u32, String> {
        u32::try_from(value).map_err(|_| format!("{name} must not be negative: {value}"))
    }

    /// Original Account boundary optional_unsigned.
    pub fn optional_unsigned(value: i32, name: &str) -> Result<Option<u32>, String> {
        if value == -1 {
            Ok(None)
        } else {
            unsigned(value, name).map(Some)
        }
    }

    /// Original Account boundary signed.
    pub fn signed(value: u32, name: &str) -> Result<i32, String> {
        i32::try_from(value).map_err(|_| format!("{name} exceeds Android signed range: {value}"))
    }

    /// Original Account boundary required_string.
    pub fn required_string(value: Option<&str>, name: &str) -> Result<String, String> {
        value
            .map(str::to_owned)
            .ok_or_else(|| format!("{name} must be present"))
    }
}

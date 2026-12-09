// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Account-owner values shared by persistence, policy, authenticator sessions and Binder glue.

use std::error::Error;
use std::fmt;
pub use native_framework::native_account_framework_values::{
    AccountParcelError,
    VISIBILITY_VISIBLE,
    VISIBILITY_USER_MANAGED_VISIBLE,
    VISIBILITY_NOT_VISIBLE,
    VISIBILITY_USER_MANAGED_NOT_VISIBLE,
    PACKAGE_NAME_KEY_LEGACY_VISIBLE,
    PACKAGE_NAME_KEY_LEGACY_NOT_VISIBLE,
    ACCOUNT_ACCESS_TOKEN_TYPE,
    ERROR_CODE_REMOTE_EXCEPTION,
    ERROR_CODE_CANCELED,
    ERROR_CODE_INVALID_RESPONSE,
    ERROR_CODE_BAD_ARGUMENTS,
    ERROR_CODE_USER_RESTRICTED,
    ERROR_CODE_MANAGEMENT_DISABLED_FOR_ACCOUNT_TYPE,
    AccountValueError,
    Account,
};
#[cfg(not(native_services_image))]
pub use native_framework::native_account_framework_values::{
    VISIBILITY_UNDEFINED,
    ERROR_CODE_NETWORK_ERROR,
    ERROR_CODE_UNSUPPORTED_OPERATION,
    AuthenticatorDescription,
};
pub use native_framework::native_account_wire_types::{
    AccountBundle, AccountValue, AccountCaller, AccountQuery, AccountQueryKind,
    AuthenticatorOperation, AuthenticatorRequest, AuthenticatorIntent,
};
/// Service Session response paired with the actual captured Binder identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthenticatorResult {
    /// Original Framework success payload.
    pub payload: native_framework::native_account_wire_types::AuthenticatorResult,
    /// Actual Binder sender captured by the system_server authenticator-response endpoint.
    ///
    /// This is deliberately owner-internal and is not serialized back to Framework clients.
    /// API-34 `Session.onResult` validates `KEY_INTENT` against `Binder.getCallingUid()`, not the
    /// UID cached when the authenticator component was resolved. Non-Binder owner-local endpoints
    /// leave it unset and retain the resolved authenticator UID behavior.
    pub responder_uid: Option<u32>,
}
impl From<AccountValueError> for AccountError {
    fn from(error: AccountValueError) -> Self {
        match error {
            AccountValueError::InvalidArgument(message) => Self::InvalidArgument(message),
        }
    }
}
/// Original service database/cache key, not part of Account's Framework class.
pub fn account_key(account: &Account) -> AccountKey {
    AccountKey { name: account.name.clone(), account_type: account.account_type.clone() }
}
/// Original service insert-length policy.
pub fn validate_account_for_insert(account: &Account) -> Result<(), AccountError> {
    account.validate()?;
    if account.name.encode_utf16().count() > MAX_ACCOUNT_LENGTH {
        return Err(AccountError::InvalidArgument(format!(
            "account name exceeds {MAX_ACCOUNT_LENGTH} characters"
        )));
    }
    if account.account_type.encode_utf16().count() > MAX_ACCOUNT_LENGTH {
        return Err(AccountError::InvalidArgument(format!(
            "account type exceeds {MAX_ACCOUNT_LENGTH} characters"
        )));
    }
    Ok(())
}
/// Original service trusted-system policy evaluated against the captured caller.
pub fn is_system_caller(caller: AccountCaller) -> bool {
    caller.app_id() == SYSTEM_UID
}
pub const PER_USER_RANGE: u32 = 100_000;
pub const SYSTEM_UID: u32 = 1_000;
pub const MAX_ACCOUNT_LENGTH: usize = 200;
pub const MAX_ACCOUNTS_PER_USER: usize = 100;

/// Stable database/cache identity for an account.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct AccountKey {
    pub name: String,
    pub account_type: String,
}

impl AccountKey {
    pub fn to_account(&self) -> Account {
        Account {
            name: self.name.clone(),
            account_type: self.account_type.clone(),
            access_id: None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountRecord {
    pub id: i64,
    pub account: Account,
    pub previous_name: Option<String>,
    pub last_password_entry_time_millis: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthenticatorServiceDescription {
    pub account_type: String,
    pub package_name: String,
    pub class_name: String,
    pub uid: u32,
    pub label_id: i32,
    pub icon_id: i32,
    pub small_icon_id: i32,
    pub account_preferences_id: i32,
    pub custom_tokens: bool,
}

impl AuthenticatorServiceDescription {
    pub fn validate(&self) -> Result<(), AccountError> {
        if self.account_type.is_empty() {
            Err(AccountError::InvalidArgument(
                "authenticator account type must not be empty".to_owned(),
            ))
        } else if self.package_name.is_empty() || self.class_name.is_empty() {
            Err(AccountError::InvalidArgument(
                "authenticator component must be explicit".to_owned(),
            ))
        } else {
            Ok(())
        }
    }
}

/// Native form of `AccountManagerInternal.OnAppPermissionChangeListener`.
pub trait AppPermissionChangeListener: Send + Sync {
    fn on_app_permission_changed(&self, account: &Account, uid: u32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

/// Result callback retained by `AccountManagerInternal.requestAccountAccess` until the system
/// permission UI accepts or rejects the request.
pub trait AccountAccessRequestCallback: Send + Sync {
    fn on_account_access_result(&self, granted: bool) -> Result<(), AccountError>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountSessionDebug {
    pub id: u64,
    pub operation: AuthenticatorOperation,
    pub account_type: String,
    pub creation_elapsed_millis: u64,
    pub result_count: u32,
    pub continued_count: u32,
    pub error_count: u32,
    pub connected: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedAuthenticatorActivity {
    pub package_name: String,
    pub class_name: String,
    pub uid: u32,
    pub exported: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignatureCheck {
    UidMatch,
    SignatureMatch,
    Mismatch,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountPackage {
    pub package_name: String,
    pub uid: u32,
}

/// Only the original GET_SIGNATURES PackageInfo lookup, at its actual consumer point.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountPackageSignatures {
    pub uid: u32,
    pub signing_certificates: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AccountBroadcastEffect {
    AccountsChanged {
        user_id: u32,
        account_type: String,
        packages: Vec<String>,
        use_case: &'static str,
    },
    AccountRemoved {
        user_id: u32,
        account: Account,
        packages: Vec<String>,
        use_case: &'static str,
    },
    VisibleAccountsChanged {
        user_id: u32,
        package_name: String,
        account_type: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AccountNotificationEffect {
    CancelAccessRequest {
        user_id: u32,
        account: Account,
        uid: u32,
    },
    CancelSignin {
        user_id: u32,
        account: Account,
    },
    SigninRequired {
        user_id: u32,
        account: Account,
        package_name: String,
        message: Option<String>,
        intent: AuthenticatorIntent,
    },
    AccountAccessRequest {
        user_id: u32,
        account: Account,
        package_name: String,
        uid: u32,
        intent: AuthenticatorIntent,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AccountUiEffect {
    StartActivity {
        user_id: u32,
        intent: AuthenticatorIntent,
    },
}

/// Typed failure returned by a cross-owner Account production attachment gate.
///
/// Callers must not collapse these states into an empty projection or a successful no-op route.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AccountAttachmentError {
    NotAttached,
    Stale(String),
    OwnerRejected(String),
}

impl fmt::Display for AccountAttachmentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAttached => formatter.write_str("real owner is not attached"),
            Self::Stale(message) => write!(formatter, "owner projection is stale: {message}"),
            Self::OwnerRejected(message) => {
                write!(formatter, "owner rejected attachment: {message}")
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AccountError {
    /// Original Framework-produced Binder exception, not an Account diagnostic string.
    Framework(std::sync::Arc<binder::Status>),
    /// Actual resource/local-owner failure retained through the Sync LocalService route.
    Original(AccountOriginalFailure),
    InvalidArgument(String),
    Security(String),
    UserLocked(u32),
    UserRestricted(String),
    ManagementDisabled(String),
    NotFound(String),
    AlreadyExists(AccountKey),
    Database(String),
    Package(String),
    Authenticator(String),
    InvalidResponse(String),
    Callback(String),
    Queue(String),
    Crypto(String),
    NotReady(String),
}

#[derive(Clone, Debug)]
pub struct AccountOriginalFailure(std::sync::Arc<native_framework::native_handler_runtime::CallbackFailure>);
impl PartialEq for AccountOriginalFailure {
    fn eq(&self, other: &Self) -> bool { std::sync::Arc::ptr_eq(&self.0, &other.0) }
}
impl Eq for AccountOriginalFailure {}

impl AccountError {
    pub fn from_callback_failure(failure: native_framework::native_handler_runtime::CallbackFailure) -> Self {
        Self::Original(AccountOriginalFailure(std::sync::Arc::new(failure)))
    }
    pub fn is_caught_get_xml(&self) -> bool {
        fn caught(context: *const std::ffi::c_void,
            operations: &native_throwable_print_abi::LocalExceptionReadout) -> bool {
            operations.runtime_exception || (!context.is_null() && operations.leaf_view.map_or(false, |view|
                unsafe { view(context).description.as_ref().and_then(|text| text.class_name())
                    == Some("android.content.pm.PackageManager$NameNotFoundException") }))
        }
        match self {
            Self::Framework(status) => status.local_exception().map_or(false, |original|
                !original.readout().is_null() && unsafe { caught(original.object(),
                    &*original.readout().cast::<native_throwable_print_abi::LocalExceptionReadout>()) }),
            Self::Original(failure) => failure.0.uncaught().map_or(false, |lease| {
                let result = caught(lease.readout.context, &lease.readout.operations);
                unsafe { lease.error.destroy.expect("Account resource exception lease")(lease.error.payload); }
                result
            }),
            _ => false,
        }
    }

    /// Original checked RemoteException membership, read from the retained producer only.
    pub fn is_remote_exception(&self) -> bool {
        match self {
            Self::Framework(status) => native_framework::native_binder_death::is_remote_aidl_exception_status(status),
            Self::Original(failure) => {
                let status = native_binder_failure_sdk::callback_failure_to_status((*failure.0).clone());
                native_framework::native_binder_death::is_remote_aidl_exception_status(&status)
            }
            _ => false,
        }
    }

    /// Transfers the same failure to Sync's Handler, without Account Display decoration.
    pub fn into_callback_failure(self) -> native_framework::native_handler_runtime::CallbackFailure {
        match self {
            Self::Original(failure) => std::sync::Arc::try_unwrap(failure.0)
                .unwrap_or_else(|failure| (*failure).clone()),
            Self::Framework(status) => {
                let status = std::sync::Arc::try_unwrap(status).unwrap_or_else(|status| unsafe {
                    let copy = native_framework::native_context_abi::StatusRef::borrow(&status)
                        .copy_result().expect_err("Framework account failure is not OK");
                    match status.local_exception() {
                        Some(thrown) => copy.with_local_exception(thrown.clone()),
                        None => copy,
                    }
                });
                native_binder_failure_sdk::status_to_callback_failure(status)
            }
            diagnostic => native_framework::native_handler_runtime::CallbackFailure::new(diagnostic),
        }
    }
}

impl fmt::Display for AccountError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Framework(status) => formatter.write_str(&status.exception_message()),
            Self::Original(failure) => fmt::Display::fmt(&*failure.0, formatter),
            Self::InvalidArgument(message) => {
                write!(formatter, "invalid account argument: {message}")
            }
            Self::Security(message) => write!(formatter, "account security denial: {message}"),
            Self::UserLocked(user_id) => {
                write!(formatter, "credential storage for user {user_id} is locked")
            }
            Self::UserRestricted(message) => {
                write!(formatter, "account operation is restricted: {message}")
            }
            Self::ManagementDisabled(account_type) => {
                write!(
                    formatter,
                    "management disabled for account type {account_type}"
                )
            }
            Self::NotFound(message) => write!(formatter, "account object not found: {message}"),
            Self::AlreadyExists(key) => write!(
                formatter,
                "account {}/{} already exists",
                key.name, key.account_type
            ),
            Self::Database(message) => write!(formatter, "account database failure: {message}"),
            Self::Package(message) => write!(formatter, "account package lookup failed: {message}"),
            Self::Authenticator(message) => {
                write!(formatter, "account authenticator failure: {message}")
            }
            Self::InvalidResponse(message) => {
                write!(formatter, "invalid authenticator response: {message}")
            }
            Self::Callback(message) => write!(formatter, "account callback failed: {message}"),
            Self::Queue(message) => write!(formatter, "account handler failure: {message}"),
            Self::Crypto(message) => write!(formatter, "account session crypto failure: {message}"),
            Self::NotReady(message) => write!(formatter, "account owner is not ready: {message}"),
        }
    }
}

impl Error for AccountError {}

impl Error for AccountAttachmentError {}

impl From<rusqlite::Error> for AccountError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error.to_string())
    }
}

impl From<std::io::Error> for AccountError {
    fn from(error: std::io::Error) -> Self {
        Self::Database(error.to_string())
    }
}

pub fn is_visible(visibility: i32) -> bool {
    matches!(
        visibility,
        VISIBILITY_VISIBLE | VISIBILITY_USER_MANAGED_VISIBLE
    )
}

pub fn is_special_package_key(package_name: &str) -> bool {
    matches!(
        package_name,
        PACKAGE_NAME_KEY_LEGACY_VISIBLE | PACKAGE_NAME_KEY_LEGACY_NOT_VISIBLE
    )
}

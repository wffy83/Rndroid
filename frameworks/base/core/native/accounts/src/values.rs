// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Framework Account and AuthenticatorDescription values.#[allow(unused_imports)] // Some consumers are feature/test gated.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_account_framework_values;

use native_utf16::EncodeUtf16 as _;


/// Original Account API allocations; service wire DTOs remain in this owner.
pub mod account_object;
pub use account_object::AccountObject;

use binder::{binder_impl::BorrowedParcel, StatusCode};
use std::fmt;
extern "C" {
    fn native_account_parcel_access(
        name: *const u8,
        name_len: usize,
        kind: *const u8,
        kind_len: usize,
        context: *mut std::ffi::c_void,
        callback: unsafe extern "C" fn(*mut std::ffi::c_void),
    );
}

/// Original Account(Parcel) body failure, distinct from a Bundle envelope failure.
#[derive(Debug)]
pub enum AccountParcelError {
    /// Parcel transport failure.
    Parcel(StatusCode),
    /// Original empty-name parcel failure.
    EmptyName(Option<String>, native_handler_runtime::CallbackFailure),
    /// Original empty-type parcel failure.
    EmptyType(Option<String>, native_handler_runtime::CallbackFailure),
}
impl std::fmt::Display for AccountParcelError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parcel(status) => write!(out, "Parcel read/write failure: {status:?}"),
            Self::EmptyName(name, _) => write!(
                out,
                "BadParcelableException: the name must not be empty: {}",
                name.as_deref().unwrap_or("null")
            ),
            Self::EmptyType(kind, _) => write!(
                out,
                "BadParcelableException: the type must not be empty: {}",
                kind.as_deref().unwrap_or("null")
            ),
        }
    }
}
impl std::error::Error for AccountParcelError {}

/// Original Account boundary VISIBILITY_UNDEFINED.
pub const VISIBILITY_UNDEFINED: i32 = 0;
/// Original Account boundary VISIBILITY_VISIBLE.
pub const VISIBILITY_VISIBLE: i32 = 1;
/// Original Account boundary VISIBILITY_USER_MANAGED_VISIBLE.
pub const VISIBILITY_USER_MANAGED_VISIBLE: i32 = 2;
/// Original Account boundary VISIBILITY_NOT_VISIBLE.
pub const VISIBILITY_NOT_VISIBLE: i32 = 3;
/// Original Account boundary VISIBILITY_USER_MANAGED_NOT_VISIBLE.
pub const VISIBILITY_USER_MANAGED_NOT_VISIBLE: i32 = 4;

/// Original Account boundary PACKAGE_NAME_KEY_LEGACY_VISIBLE.
pub const PACKAGE_NAME_KEY_LEGACY_VISIBLE: &str = "android:accounts:key_legacy_visible";
/// Original Account boundary PACKAGE_NAME_KEY_LEGACY_NOT_VISIBLE.
pub const PACKAGE_NAME_KEY_LEGACY_NOT_VISIBLE: &str = "android:accounts:key_legacy_not_visible";
/// Original Account boundary ACCOUNT_ACCESS_TOKEN_TYPE.
pub const ACCOUNT_ACCESS_TOKEN_TYPE: &str = "com.android.AccountManager.ACCOUNT_ACCESS_TOKEN_TYPE";

/// Original Account boundary ERROR_CODE_REMOTE_EXCEPTION.
pub const ERROR_CODE_REMOTE_EXCEPTION: i32 = 1;
/// Original Account boundary ERROR_CODE_NETWORK_ERROR.
pub const ERROR_CODE_NETWORK_ERROR: i32 = 3;
/// Original Account boundary ERROR_CODE_CANCELED.
pub const ERROR_CODE_CANCELED: i32 = 4;
/// Original Account boundary ERROR_CODE_INVALID_RESPONSE.
pub const ERROR_CODE_INVALID_RESPONSE: i32 = 5;
/// Original Account boundary ERROR_CODE_UNSUPPORTED_OPERATION.
pub const ERROR_CODE_UNSUPPORTED_OPERATION: i32 = 6;
/// Original Account boundary ERROR_CODE_BAD_ARGUMENTS.
pub const ERROR_CODE_BAD_ARGUMENTS: i32 = 7;
/// Original Account boundary ERROR_CODE_USER_RESTRICTED.
pub const ERROR_CODE_USER_RESTRICTED: i32 = 100;
/// Original Account boundary ERROR_CODE_MANAGEMENT_DISABLED_FOR_ACCOUNT_TYPE.
pub const ERROR_CODE_MANAGEMENT_DISABLED_FOR_ACCOUNT_TYPE: i32 = 101;

/// Original Account argument failure without service database or authority errors.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AccountValueError {
    /// Invalid original Account name or type.
    InvalidArgument(String),
}
impl fmt::Display for AccountValueError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArgument(message) => write!(out, "invalid account argument: {message}"),
        }
    }
}
impl std::error::Error for AccountValueError {}

/// Rust value form of `android.accounts.Account`; accessId is intentionally not identity.
#[derive(Clone, Debug)]
pub struct Account {
    /// Original Account boundary name.
    pub name: String,
    /// Original Account boundary account_type.
    pub account_type: String,
    /// Original Account boundary access_id.
    pub access_id: Option<String>,
}

impl Account {
    /// Original Account.toSafeString selected by authenticator-removal logging.
    /// Character classification is on UTF-16 char units, not Unicode scalars.
    pub fn to_safe_string(&self) -> String {
        let name = self.name.encode_utf16().map(|unit| {
            if native_core_oj::native_character::is_letter_or_digit(i32::from(unit)) {
                u16::from(b'x')
            } else { unit }
        }).collect::<Vec<_>>();
        format!("Account {{name={}, type={}}}", String::from_utf16_lossy(&name), self.account_type)
    }

    /// Account.CREATOR body. The paired Account client performs the first-access effect
    /// while the process-shared Account monitor is still held. Attempts survive failure.
    pub fn read_parcel_body<E>(
        parcel: &BorrowedParcel<'_>,
        on_access: impl FnOnce(&str) -> Result<(), E>,
    ) -> Result<Result<Self, E>, AccountParcelError> {
        let name: Option<String> = parcel.read().map_err(AccountParcelError::Parcel)?;
        let kind: Option<String> = parcel.read().map_err(AccountParcelError::Parcel)?;
        if name.as_deref().map_or(true, str::is_empty) {
            let message = format!("the name must not be empty: {}", name.as_deref().unwrap_or("null"));
            let failure = native_framework_exception_sdk::bad_parcelable_message(Some(
                &message.to_utf16_vec()));
            return Err(AccountParcelError::EmptyName(name, failure));
        }
        if kind.as_deref().map_or(true, str::is_empty) {
            let message = format!("the type must not be empty: {}", kind.as_deref().unwrap_or("null"));
            let failure = native_framework_exception_sdk::bad_parcelable_message(Some(
                &message.to_utf16_vec()));
            return Err(AccountParcelError::EmptyType(kind, failure));
        }
        let access_id: Option<String> = parcel.read().map_err(AccountParcelError::Parcel)?;
        let account = Self {
            name: name.unwrap(),
            account_type: kind.unwrap(),
            access_id,
        };
        match account.finish_parcel_access(on_access) {
            Ok(()) => Ok(Ok(account)),
            Err(original) => Ok(Err(original)),
        }
    }

    /// Same Account(Parcel) tail for an Account just decoded by the retained
    /// Framework AIDL proxy. A true local direct return must not call this tail.
    /// The process-shared accessed set commits before the original callback.
    pub fn finish_parcel_access<E>(&self, on_access: impl FnOnce(&str) -> Result<(), E>)
        -> Result<(), E> {
        if let Some(access) = self.access_id.as_deref() {
            struct Call<F, E> {
                invoke: Option<F>,
                result: Result<(), E>,
            }
            unsafe extern "C" fn invoke<F: FnOnce() -> Result<(), E>, E>(
                context: *mut std::ffi::c_void,
            ) {
                let call = &mut *context.cast::<Call<F, E>>();
                call.result = call.invoke.take().expect("one first-access callback")();
            }
            fn run_access<F: FnOnce() -> Result<(), E>, E>(
                account: &Account,
                callback: F,
            ) -> Result<(), E> {
                let mut call = Call {
                    invoke: Some(callback),
                    result: Ok(()),
                };
                unsafe {
                    native_account_parcel_access(
                        account.name.as_ptr(),
                        account.name.len(),
                        account.account_type.as_ptr(),
                        account.account_type.len(),
                        (&mut call as *mut Call<F, E>).cast(),
                        invoke::<F, E>,
                    );
                }
                call.result
            }
            run_access(self, || on_access(access))?;
        }
        Ok(())
    }

    /// Account.writeToParcel body; Bundle owns its class name and length envelope.
    pub fn write_parcel_body(
        &self,
        parcel: &mut BorrowedParcel<'_>,
    ) -> Result<(), AccountParcelError> {
        Self::write_parcel_fields(parcel, Some(&self.name), Some(&self.account_type),
            self.access_id.as_deref()).map_err(AccountParcelError::Parcel)
    }
    /// The same stateless Account.writeToParcel fields for an unmaterialized Bundle value.
    /// This does not invoke CREATOR, validate fields or perform Account's first-access effect.
    pub fn write_parcel_fields(parcel: &mut BorrowedParcel<'_>, name: Option<&str>,
        kind: Option<&str>, access_id: Option<&str>) -> Result<(), StatusCode> {
        parcel.write(&name)?;
        parcel.write(&kind)?;
        parcel.write(&access_id)
    }
    /// Original Account boundary new.
    pub fn new(
        name: impl Into<String>,
        account_type: impl Into<String>,
    ) -> Result<Self, AccountValueError> {
        let account = Self {
            name: name.into(),
            account_type: account_type.into(),
            access_id: None,
        };
        account.validate()?;
        Ok(account)
    }

    /// Original Account boundary validate.
    pub fn validate(&self) -> Result<(), AccountValueError> {
        if self.name.is_empty() {
            return Err(AccountValueError::InvalidArgument(
                "the account name must not be empty".to_owned(),
            ));
        }
        if self.account_type.is_empty() {
            return Err(AccountValueError::InvalidArgument(
                "the account type must not be empty".to_owned(),
            ));
        }
        Ok(())
    }
}

impl PartialEq for Account {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.account_type == other.account_type
    }
}

impl Eq for Account {}

/// Original Account boundary AuthenticatorDescription.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthenticatorDescription {
    /// Original Account boundary account_type.
    pub account_type: String,
    /// Original Account boundary package_name.
    pub package_name: String,
    /// Original Account boundary label_id.
    pub label_id: i32,
    /// Original Account boundary icon_id.
    pub icon_id: i32,
    /// Original Account boundary small_icon_id.
    pub small_icon_id: i32,
    /// Original Account boundary account_preferences_id.
    pub account_preferences_id: i32,
    /// Original Account boundary custom_tokens.
    pub custom_tokens: bool,
}

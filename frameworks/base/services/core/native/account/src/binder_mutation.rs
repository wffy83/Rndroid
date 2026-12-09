// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Coarse Account mutation dispatch kept inside the Account owner.

use crate::native_account_service::wire;
use native_framework::native_account_client::native_account_service_aidl;
use binder::{ExceptionCode, Status};
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAccountMutation::NativeAccountMutation;
use native_account_service_aidl::aidl::com::android::server::accounts::nativeaccount::NativeAccountMutationResult::NativeAccountMutationResult;
use crate::native_account_state::{
    Account, AccountAuthority, AccountBundle, AccountCaller, AccountError, AccountValue,
};
use std::collections::BTreeMap;

pub fn execute(
    authority: &AccountAuthority,
    caller: AccountCaller,
    mutation: &NativeAccountMutation,
) -> binder::Result<NativeAccountMutationResult> {
    execute_inner(authority, caller, mutation).map_err(|error| error.0)
}

fn execute_inner(
    authority: &AccountAuthority,
    caller: AccountCaller,
    mutation: &NativeAccountMutation,
) -> Result<NativeAccountMutationResult, MutationError> {
    let account = mutation
        .r#account
        .as_ref()
        .map(wire::account_from_aidl)
        .transpose()
        .map_err(illegal_argument)?;
    let user_id = wire::unsigned(mutation.r#userId, "userId").map_err(illegal_argument)?;
    let extras = wire::bundle_from_aidl(&mutation.r#extras).map_err(illegal_argument)?;
    let mut result = empty_result();
    match mutation.r#kind {
        wire::MUTATION_ADD_EXPLICIT => {
            enforce_caller_user(caller, user_id)?;
            let account = required_account(account.as_ref())?;
            let visibility = mutation
                .r#accountVisibility
                .iter()
                .map(|item| (item.r#packageName.clone(), item.r#visibility))
                .collect::<BTreeMap<_, _>>();
            let added = authority.add_account_explicit(
                caller,
                account.clone(),
                mutation.r#password.as_deref(),
                string_extras(extras)?,
                visibility,
                mutation.r#packageName.as_deref(),
            )?;
            result.r#changed = added.is_some();
            result.r#account = added.as_ref().map(wire::account_to_aidl);
        }
        wire::MUTATION_REMOVE_EXPLICIT => {
            enforce_caller_user(caller, user_id)?;
            result.r#changed =
                authority.remove_account_explicit(caller, required_account(account.as_ref())?)?;
        }
        wire::MUTATION_RENAME => {
            enforce_caller_user(caller, user_id)?;
            let renamed = authority.rename_account(
                caller,
                required_account(account.as_ref())?,
                required(mutation.r#newName.as_deref(), "newName")?,
            )?;
            result.r#changed = renamed.is_some();
            result.r#account = renamed.as_ref().map(wire::account_to_aidl);
        }
        wire::MUTATION_GET_PASSWORD => {
            enforce_caller_user(caller, user_id)?;
            result.r#stringValue =
                authority.password(caller, required_account(account.as_ref())?)?;
        }
        wire::MUTATION_GET_PREVIOUS_NAME => {
            enforce_caller_user(caller, user_id)?;
            result.r#stringValue =
                authority.previous_name(caller, required_account(account.as_ref())?)?;
        }
        wire::MUTATION_ACCOUNT_AUTHENTICATED => {
            enforce_caller_user(caller, user_id)?;
            result.r#changed =
                authority.account_authenticated(caller, required_account(account.as_ref())?)?;
        }
        wire::MUTATION_SET_PASSWORD => {
            enforce_caller_user(caller, user_id)?;
            result.r#changed = authority.set_password(
                caller,
                required_account(account.as_ref())?,
                mutation.r#password.as_deref(),
            )?;
        }
        wire::MUTATION_GET_USER_DATA => {
            enforce_caller_user(caller, user_id)?;
            result.r#stringValue = authority.user_data(
                caller,
                required_account(account.as_ref())?,
                required(mutation.r#key.as_deref(), "key")?,
            )?;
        }
        wire::MUTATION_SET_USER_DATA => {
            enforce_caller_user(caller, user_id)?;
            result.r#changed = authority.set_user_data(
                caller,
                required_account(account.as_ref())?,
                required(mutation.r#key.as_deref(), "key")?,
                mutation.r#value.as_deref(),
            )?;
        }
        wire::MUTATION_PEEK_AUTH_TOKEN => {
            enforce_caller_user(caller, user_id)?;
            result.r#stringValue = authority.peek_auth_token(
                caller,
                required_account(account.as_ref())?,
                required(mutation.r#tokenType.as_deref(), "tokenType")?,
            )?;
        }
        wire::MUTATION_SET_AUTH_TOKEN => {
            enforce_caller_user(caller, user_id)?;
            result.r#changed = authority.set_auth_token(
                caller,
                required_account(account.as_ref())?,
                required(mutation.r#tokenType.as_deref(), "tokenType")?,
                mutation.r#authToken.as_deref(),
            )?;
        }
        wire::MUTATION_INVALIDATE_AUTH_TOKEN => {
            enforce_caller_user(caller, user_id)?;
            authority.invalidate_auth_token(
                caller,
                required(mutation.r#accountType.as_deref(), "accountType")?,
                required(mutation.r#authToken.as_deref(), "authToken")?,
            )?;
            result.r#changed = true;
        }
        wire::MUTATION_SET_VISIBILITY => {
            enforce_caller_user(caller, user_id)?;
            result.r#changed = authority.set_account_visibility(
                caller,
                required_account(account.as_ref())?,
                required(mutation.r#packageName.as_deref(), "packageName")?,
                mutation.r#visibility,
                user_id,
            )?;
        }
        wire::MUTATION_ADD_SHARED => {
            result.r#changed = authority.add_shared_account(
                caller,
                required_account(account.as_ref())?,
                user_id,
            )?;
        }
        wire::MUTATION_REMOVE_SHARED => {
            result.r#changed = authority.remove_shared_account(
                caller,
                required_account(account.as_ref())?,
                user_id,
            )?;
        }
        wire::MUTATION_RENAME_SHARED => {
            result.r#changed = authority.rename_shared_account(
                caller,
                required_account(account.as_ref())?,
                required(mutation.r#newName.as_deref(), "newName")?,
                user_id,
            )?;
        }
        unknown => {
            return Err(illegal_argument(format!(
                "unknown Account mutation kind {unknown}"
            )))
        }
    }
    Ok(result)
}

fn empty_result() -> NativeAccountMutationResult {
    NativeAccountMutationResult {
        r#changed: false,
        r#account: None,
        r#stringValue: None,
        r#intValue: 0,
        r#result: wire::bundle_to_aidl(&AccountBundle::new()),
    }
}

fn string_extras(values: AccountBundle) -> Result<BTreeMap<String, Option<String>>, MutationError> {
    values
        .into_iter()
        .map(|(key, value)| match value {
            AccountValue::Null => Ok((key, None)),
            AccountValue::String(value) => Ok((key, Some(value))),
            _ => Err(illegal_argument(format!(
                "explicit-account extra {key:?} is not a string"
            ))),
        })
        .collect()
}

fn enforce_caller_user(caller: AccountCaller, user_id: u32) -> Result<(), MutationError> {
    if caller.user_id() == user_id {
        Ok(())
    } else {
        Err(MutationError(Status::new_exception_str(
            ExceptionCode::SECURITY,
            Some(format!(
                "Account operation for user {user_id} does not match calling user {}",
                caller.user_id()
            )),
        )))
    }
}

fn required_account(account: Option<&Account>) -> Result<&Account, MutationError> {
    account.ok_or_else(|| illegal_argument("account must be present"))
}

fn required<'a>(value: Option<&'a str>, name: &str) -> Result<&'a str, MutationError> {
    value.ok_or_else(|| illegal_argument(format!("{name} must be present")))
}

fn illegal_argument(message: impl Into<String>) -> MutationError {
    MutationError(Status::new_exception_str(
        ExceptionCode::ILLEGAL_ARGUMENT,
        Some(message.into()),
    ))
}

struct MutationError(Status);

impl From<AccountError> for MutationError {
    fn from(error: AccountError) -> Self {
        let message = error.to_string();
        Self(match error {
            AccountError::Security(_) => {
                Status::new_exception_str(ExceptionCode::SECURITY, Some(message))
            }
            AccountError::InvalidArgument(_) | AccountError::NotFound(_) => {
                Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message))
            }
            _ => Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message)),
        })
    }
}

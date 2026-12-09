// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original AccountSyncSettingsBackupHelper.accountAdded and its finite stash restore path.
//! Backup transport and the Account/Content authorities remain in their original owners.
#[cfg(native_framework_libcore)]
use crate::native_environment_root;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_account_framework_values::{Account, AccountValueError};
use crate::native_context_impl::{NativeApplicationContext, NativeContextAccountManager};
use native_file_path_client::{FilePath, Failure as FileFailure, PathError, QueryError};
use crate::native_core_oj::native_file_input_stream as file_stream;
use crate::native_core_oj::native_file_output_stream as output_stream;
use native_handler_runtime::CallbackFailure;
use crate::native_json_sdk::{Array, Object, Value};
use crate::{DataInputStream, DataOutputStream};
use std::collections::HashSet;

struct Failure { original: CallbackFailure, io: bool, json: bool }
type Result<T> = std::result::Result<T, Failure>;
impl From<CallbackFailure> for Failure {
    fn from(original: CallbackFailure) -> Self { Self { original, io: false, json: false } }
}
impl From<crate::native_json_sdk::Error> for Failure {
    fn from(error: crate::native_json_sdk::Error) -> Self { Self { original: error.original, io: false, json: error.is_json } }
}
fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
fn diagnostic(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
fn file_failure(error: FileFailure) -> Failure {
    let io = error.is_io();
    let original = match error.into_policy_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        // Preserve a genuinely unavailable original producer, never invent an IOException.
        Err(original) => CallbackFailure::new(original),
    };
    Failure { original, io, json: false }
}
fn path_failure(error: PathError) -> Failure {
    match error { PathError::Null(error) | PathError::Allocation(error) | PathError::Initialization(error) => file_failure(error) }
}
fn query_failure(error: QueryError) -> Failure {
    match error { QueryError::FileSystem(error) | QueryError::Allocation(error) => file_failure(error) }
}
fn stash_file(user: i32) -> Result<FilePath> {
    let data = native_environment_root::data_path().map_err(|error| Failure::from(CallbackFailure::new(error)))?;
    let mut base = FilePath::new(Some(data)).map_err(path_failure)?;
    if user != 0 {
        base = base.child(Some(&units("system_ce"))).map_err(path_failure)?;
        base = base.child(Some(&units(&user.to_string()))).map_err(path_failure)?;
    }
    // Original File(File,String) resolution, not PathBuf::join with an absolute child.
    base.child(Some(&units("/backup/unadded_account_syncsettings.json"))).map_err(path_failure)
}
fn finally<T>(body: Result<T>, close: std::result::Result<(), FileFailure>) -> Result<T> {
    match (body, close) {
        (Ok(value), Ok(())) => Ok(value), (Err(primary), Ok(())) => Err(primary),
        (Ok(_), Err(close)) => Err(file_failure(close)),
        (Err(primary), Err(close)) => {
            let close = file_failure(close);
            let Some(readout) = native_throwable_sdk::borrowed_readout(&primary.original) else {
                return Err(Failure::from(diagnostic("stash TWR original primary readout unavailable")));
            };
            let Some(cause) = native_throwable_sdk::retained_cause(&close.original) else {
                return Err(Failure::from(diagnostic("stash TWR original close readout unavailable")));
            };
            unsafe { native_throwable_sdk::add_suppressed(readout, cause)?; }
            Err(primary)
        }
    }
}
fn read_stash(user: i32) -> Result<Vec<u16>> {
    let stream = file_stream::FileInputStream::open_file(&stash_file(user)?).map_err(file_failure)?;
    let mut stream_failure = None;
    let parsed = DataInputStream::new().and_then(|mut input| input.read_utf(|bytes| match stream.read(bytes) {
        Ok(count) => count,
        Err(error) => {
            stream_failure = Some(file_failure(file_stream::file_failure(error)));
            -2
        }
    }));
    let body = parsed.map_err(|error| match error.into_owner_failure() {
        None => stream_failure.expect("same upstream read failure"),
        Some((kind, original)) => Failure { original, io: matches!(kind, 1 | 9), json: false },
    });
    // DataInput's wrapper drops before closing the same original FileInputStream.
    finally(body, stream.close().map_err(file_stream::file_failure))
}
fn write_stash(array: &Array, user: i32) -> Result<()> {
    // Original FileOutputStream open/truncation precedes toString, wrapper and writeUTF.
    let stream = output_stream::FileOutputStream::open_file(&stash_file(user)?).map_err(file_failure)?;
    let body = (|| {
        let text = array.to_string_utf16()?;
        let mut output = DataOutputStream::default();
        let text = text.ok_or_else(|| Failure::from(native_throwable_sdk::null_pointer_failure()))?;
        let mut stream_failure = None;
        output.write_utf(&text, |bytes| match stream.write(bytes) {
            Ok(()) => true,
            Err(error) => {
                stream_failure = Some(file_failure(output_stream::api_failure(error)));
                false
            }
        }).map_err(|error| match error.into_owner_failure() {
            None => stream_failure.expect("same upstream write failure"),
            Some((kind, original)) => Failure { original, io: kind == 9, json: false },
        })
    })();
    finally(body, stream.close().map_err(output_stream::api_failure))
}
fn log_error(message: &str, original: &CallbackFailure) -> std::result::Result<(), CallbackFailure> {
    let Some(readout) = native_throwable_sdk::borrowed_readout(original) else {
        return Err(diagnostic("stash Log.e original Throwable readout unavailable"));
    };
    unsafe {
        crate::native_log_output::printlns(0, 6, Some(&units("AccountSyncSettingsBackupHelper")),
            Some(&units(message)), (!readout.context.is_null()).then_some(readout))
    }
    .map(|_| ())
    .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
}
fn object(value: &Value) -> Result<Object> {
    value.as_object().ok_or_else(|| {
        // Original explicit (JSONObject) cast, after successful untyped JSONArray.get.
        let message = units(&format!("{} cannot be cast to org.json.JSONObject", value.class_name()));
        native_throwable_sdk::class_cast_message(Some(&message)).into()
    })
}
fn field(object: &Object, name: &str) -> Result<Vec<u16>> {
    object.get_string(Some(&units(name))).map_err(Into::into)
}
enum AccountConstruction { Invalid(CallbackFailure), Carrier(CallbackFailure) }
fn new_account(name: &[u16], kind: &[u16]) -> std::result::Result<Account, AccountConstruction> {
    // Account's current carrier cannot represent isolated surrogates. This is a declared P1,
    // not an IAE skip, a made-up JSONException or an assumption of an unmatched account.
    let name = String::from_utf16(name).map_err(|_| AccountConstruction::Carrier(
        diagnostic("Account(String,String) isolated-surrogate name carrier remains unimplemented")))?;
    let kind = String::from_utf16(kind).map_err(|_| AccountConstruction::Carrier(
        diagnostic("Account(String,String) isolated-surrogate type carrier remains unimplemented")))?;
    Account::new(name, kind).map_err(|error| match error {
        AccountValueError::InvalidArgument(message) => AccountConstruction::Invalid(
            native_throwable_sdk::illegal_argument_message(Some(&units(&message)))),
    })
}
fn construction_failure(error: AccountConstruction) -> Failure {
    match error { AccountConstruction::Invalid(original) | AccountConstruction::Carrier(original) => original.into() }
}
fn restore_existing(object_json: &Object, user: i32) -> Result<()> {
    let authorities = object_json.get_array(Some(&units("authorities")))?;
    let name = field(object_json, "name")?;
    let kind = field(object_json, "type")?;
    let account = new_account(&name, &kind).map_err(construction_failure)?;
    let mut index = 0;
    while index < authorities.length() {
        let value = authorities.get(index)?;
        let authority = object(&value)?;
        let name = field(&authority, "name")?;
        let enabled = authority.get_boolean(Some(&units("syncEnabled")))?;
        let syncable = authority.get_int(Some(&units("syncState")))?;
        let name = String::from_utf16(&name).map_err(|_| Failure::from(
            diagnostic("ContentResolver authority isolated-surrogate carrier remains unimplemented")))?;
        crate::native_content_runtime::sync_adapter::set_sync_automatically_as_user(
            Some(&account), Some(&name), enabled, user)?;
        if !enabled {
            crate::native_content_runtime::sync_adapter::set_is_syncable_as_user(
                Some(&account), Some(&name), if syncable == 0 { 0 } else { 2 }, user)?;
        }
        index += 1;
    }
    Ok(())
}
fn restore(array: &Array, manager: Option<&NativeContextAccountManager>, user: i32) -> Result<()> {
    // Same Context-cached manager captured in the helper constructor, queried only here.
    let accounts = manager.ok_or_else(|| Failure::from(native_throwable_sdk::null_pointer_failure()))?
        .get_accounts_as_user(user as u32)
        .map_err(|status| Failure::from(native_binder_failure_sdk::status_to_callback_failure(status)))?;
    // Account equality ignores accessId; this set is used for membership, never traversal.
    let accounts: HashSet<(String, String)> = accounts.into_iter()
        .map(|account| (account.name, account.account_type)).collect();
    let unmatched = Array::new()?;
    let mut index = 0;
    while index < array.length() {
        let value = array.get(index)?;
        let account_json = object(&value)?;
        let name = field(&account_json, "name")?;
        let kind = field(&account_json, "type")?;
        let account = match new_account(&name, &kind) {
            Ok(account) => account,
            Err(AccountConstruction::Invalid(_original)) => { index += 1; continue; }
            Err(AccountConstruction::Carrier(original)) => return Err(original.into()),
        };
        if accounts.contains(&(account.name, account.account_type)) { restore_existing(&account_json, user)?; }
        else { unmatched.put(&value)?; }
        index += 1;
    }
    if unmatched.length() > 0 {
        match write_stash(&unmatched, user) {
            Ok(()) => {},
            Err(error) if error.io => log_error("unable to write the sync settings to the stash file", &error.original)?,
            Err(error) => return Err(error),
        }
    } else {
        let stash = stash_file(user)?;
        if stash.exists().map_err(query_failure)? { let _ = stash.delete().map_err(query_failure)?; }
    }
    Ok(())
}
/// Restores the original stashed settings for an account-added event on this same Context.
/// No backup transport, new account authority, fake account or direct Storage access is used.
/// UTF-16 Account/authority carriers beyond the existing Native values remain explicit P1.
pub fn account_added(context: &NativeApplicationContext, user: i32) -> std::result::Result<(), CallbackFailure> {
    // Original helper constructor: AccountManager.get(mContext), then accountAddedInternal.
    let manager = context.account_manager().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    let text = match read_stash(user) {
        Ok(text) => text,
        // DEBUG is false in the original; no new unconditional read/not-found log.
        Err(error) if error.io => return Ok(()),
        Err(error) => return Err(error.original),
    };
    let body: Result<()> = (|| { let array = Array::from_text(Some(&text))?; restore(&array, manager.as_ref(), user) })();
    match body {
        Ok(()) => Ok(()),
        Err(error) if error.json => log_error("there was an error with the stashed sync settings", &error.original),
        Err(error) => Err(error.original),
    }
}

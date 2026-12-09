// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SyncStorageEngine's actual Context Account/Package validator and shared scalar/Bundle edges.
#[cfg(target_os = "android")]
use native_framework::native_account_client;

use crate::sync_storage::accounts::{AccountAuthoritySources, AccountRestoreSources, RestoreError};
use crate::native_account_state::{Account, AccountParcelError};
use native_framework::native_activity_thread_runtime::{NativeApplicationContext, NativeContextAccountManager, NativeContextPackageManager};
use native_framework::native_bundle::{Bundle, BundleWriteValue, SyncReadError, SyncValue};

/// Concrete restore inputs, with no cached account list or provider query results beyond the
/// per-read validator already owned by SyncStorageEngine.
pub struct ContextAccountRestoreSources {
    context: NativeApplicationContext,
}
impl ContextAccountRestoreSources {
    /// Capture the original Context only. Manager lookups occur at Validator construction;
    /// no account/service query occurs while assembling SyncManager constructor inputs.
    pub fn new(context: NativeApplicationContext) -> Self {
        Self { context }
    }
}
fn owner(error: impl std::error::Error + Send + Sync + 'static) -> RestoreError {
    RestoreError::Owner(Box::new(error))
}
fn null(field: &str) -> RestoreError {
    owner(binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, Some(field)))
}
fn binder_error(error: binder::Status) -> RestoreError {
    owner(crate::sync_storage::manager::binder_failure(error))
}
struct ContextValidator {
    accounts: Option<NativeContextAccountManager>,
    packages: Option<NativeContextPackageManager>,
}
impl AccountAuthoritySources for ContextValidator {
    fn accounts_as_user(&self, user_id: i32) -> Result<Vec<Account>, RestoreError> {
        self.accounts.as_ref().ok_or_else(|| null("AccountAuthorityValidator.mAccountManager"))?
            .get_accounts_as_user(user_id as u32).map_err(binder_error)
    }
    fn authority_exists(&self, authority: &str, user_id: i32) -> Result<bool, RestoreError> {
        self.packages.as_ref().ok_or_else(|| null("AccountAuthorityValidator.mPackageManager"))?
            .resolve_content_provider_as_user(Some(authority), 0x000c_0000, user_id)
            .map(|provider| provider.is_some()).map_err(binder_error)
    }
}
impl AccountRestoreSources for ContextAccountRestoreSources {
    fn validator(&self) -> Result<Box<dyn AccountAuthoritySources>, RestoreError> {
        let accounts = self.context.account_manager().map_err(binder_error)?;
        let packages = self.context.package_manager().map_err(binder_error)?;
        Ok(Box::new(ContextValidator { accounts, packages }))
    }
    fn random_offset(&self) -> Result<i32, RestoreError> {
        native_framework::JavaRandom::new(native_framework::current_time_millis())
            .next_int(86400).map_err(owner)
    }
    fn security_event(&self, issue: &str, detail: &str) -> Result<(), RestoreError> {
        // EventLog.writeEvent's integer result is deliberately ignored by the AOSP call site.
        let _ = native_framework::native_log_output::security_event(issue, -1, detail);
        Ok(())
    }
    fn put_bundle_extra(&self, bundle: &mut Bundle, name: Option<String>, value: SyncValue<Account>)
        -> Result<(), RestoreError> {
        let mut entries = bundle.sync_entries_typed(|parcel| {
            native_account_client::read_account_parcel(parcel).map_err(RestoreError::Owner)
        }).map_err(|error| match error {
            SyncReadError::Parcel(error) => owner(error),
            SyncReadError::Account(error) => error,
        })?;
        if let Some(existing) = entries.iter_mut().find(|entry| entry.0 == name) {
            existing.1 = value;
        } else { entries.push((name, value)); }
        type AccountWriter<'a> = Box<dyn Fn(&mut binder::binder_impl::BorrowedParcel<'_>)
            -> Result<(), binder::StatusCode> + 'a>;
        let writers: Vec<Option<AccountWriter<'_>>> = entries.iter().map(|(_, value)| {
            if let SyncValue::Account(account) = value {
                Some(Box::new(move |parcel: &mut binder::binder_impl::BorrowedParcel<'_>| {
                    account.write_parcel_body(parcel).map_err(|error| match error {
                        AccountParcelError::Parcel(status) => status,
                        // write_parcel_body only performs writes; validation belongs to the
                        // original constructor/read body, never this serialization operation.
                        _ => unreachable!("Account write body returned a read-only validation failure"),
                    })
                }) as AccountWriter<'_>)
            } else { None }
        }).collect();
        let values: Vec<_> = entries.iter().zip(&writers).map(|((_, value), writer)| match value {
            SyncValue::Null => BundleWriteValue::String(None),
            SyncValue::String(value) => BundleWriteValue::String(Some(value)),
            SyncValue::Integer(value) => BundleWriteValue::Integer(*value),
            SyncValue::Long(value) => BundleWriteValue::Long(*value),
            SyncValue::Float(value) => BundleWriteValue::Float(*value),
            SyncValue::Double(value) => BundleWriteValue::Double(*value),
            SyncValue::Boolean(value) => BundleWriteValue::Boolean(*value),
            SyncValue::Account(_) => BundleWriteValue::Parcelable {
                class_name: "android.accounts.Account", write: writer.as_deref().unwrap(),
            },
        }).collect();
        let values: Vec<_> = entries.iter().zip(&values).map(|((name, _), value)| (name.as_deref(), value)).collect();
        *bundle = Bundle::from_nullable_typed_entries(&values).map_err(owner)?;
        Ok(())
    }
}

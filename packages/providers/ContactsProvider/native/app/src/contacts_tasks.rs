// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContactsProvider2's actual shared worker callback and original task ordering.
//! No task here is used as an additional attachInfo/publish readiness gate.
use super::contacts_provider::{lock, required, ContactsProvider2};
use native_application_abi::{Reference, SharedReference};
use native_context_sdk::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, ReceiverCallbackError,
};
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::DatabaseError;
use std::sync::{Arc, Weak};

pub(crate) fn perform(
    provider: Arc<ContactsProvider2>,
    task: i32,
    argument: Option<SharedReference>,
) -> Result<(), CallbackFailure> {
    provider.switch_to_contacts()?;
    match task {
        0 => {
            provider.helper()?.update_migration_pending()?;
            super::contacts_initialization::initialize(&provider)?;
            // No finally: a failed initialization keeps the original latch
            // closed, and does not manufacture readiness or skip the task.
            let access = lock(&provider.fields).read_access.clone();
            required(access)?.count_down();
            let old = lock(&provider.fields).read_access.take();
            drop(old);
        }
        1 => {
            if lock(&provider.fields).ok_to_open_access {
                let access = lock(&provider.fields).write_access.clone();
                required(access)?.count_down();
                let old = lock(&provider.fields).write_access.take();
                drop(old);
            }
        }
        3 => super::contacts_accounts::update(&provider)?,
        14 => match argument {
            None => {
                if provider.helper()?.migration().is_pending()? {
                    provider.helper()?.migrate_icc_to_sub_id()?;
                }
            }
            Some(_actual_handle) => {
                return Err(unpaired(
                    "Contacts non-startup PhoneAccount migration callback is not paired",
                ))
            }
        },
        12 => super::contacts_directories::scan(&provider, true)?,
        4 => super::contacts_locale::update(&provider)?,
        9 => super::contacts_locale::change(&provider)?,
        5 => {
            if super::contacts_aggregation::upgrade_needed(&provider)? {
                super::contacts_aggregation::upgrade(&provider)?;
                let cache = lock(&provider.fields).fast_cache.clone();
                required(cache)?.invalidate()?;
            }
        }
        6 => super::contacts_search::update(&provider, false)?,
        7 => super::contacts_status::update(&provider)?,
        10 => {
            let now = native_system_time_client::current_time_millis();
            let previous = lock(&provider.fields).last_photo_cleanup;
            if now.wrapping_sub(previous) > 86_400_000 {
                // The rate-limit timestamp commits BEFORE either cleanup, even
                // if it throws. Profile failure does not add a mode-reset finally.
                lock(&provider.fields).last_photo_cleanup = now;
                provider.switch_to_contacts()?;
                super::contacts_photo_cleanup::cleanup(&provider)?;
                provider.switch_to_profile()?;
                super::contacts_photo_cleanup::cleanup(&provider)?;
                provider.switch_to_contacts()?;
            }
        }
        11 => {
            let database = provider
                .current_helper()?
                .writable()
                .map_err(DatabaseError::into_callback_failure)?;
            super::maintenance::delete_old_logs(&database)
                .map_err(DatabaseError::into_callback_failure)?;
        }
        13 => {
            let now = native_system_time_client::current_time_millis();
            let previous = lock(&provider.fields).last_dangling_cleanup;
            if now.wrapping_sub(previous) > 86_400_000 {
                lock(&provider.fields).last_dangling_cleanup = now;
                let database = provider
                    .current_helper()?
                    .writable()
                    .map_err(DatabaseError::into_callback_failure)?;
                super::maintenance::cleanup_dangling_contacts(&database)?;
            }
        }
        _ => {}
    }
    Ok(())
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}

pub(crate) struct PhoneAccountReceiver(pub(crate) Weak<ContactsProvider2>);
impl NativeBroadcastReceiver for PhoneAccountReceiver {
    fn outward_reference(&self) -> Result<Option<Reference>, CallbackFailure> {
        Ok(Some(required(self.0.upgrade())?.reference()))
    }
    fn on_receive(
        &self,
        _receiver: &NativeBroadcastReceiverObject,
        delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult,
        _outer: &Reference,
    ) -> Result<(), ReceiverCallbackError> {
        if delivery.intent.action.as_deref()
            != Some("android.telecom.action.PHONE_ACCOUNT_REGISTERED")
        {
            return Ok(());
        }
        Err(ReceiverCallbackError::Original(unpaired(
            "Contacts PhoneAccount registration callback is not paired",
        )))
    }
}

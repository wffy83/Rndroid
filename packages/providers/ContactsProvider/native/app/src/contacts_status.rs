// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Provider status notification and CP2's original main-Handler rate limiter.
//! Delayed work roots the same whole Provider and its independent loaded-code
//! lease before queue acceptance; cancellation does not create a second owner.
use super::contacts_provider::{lock, ContactsProvider2};
use native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, Looper, MessageOptions, TypedEventDispatcher,
    TypedHandler,
};
use native_sqlite_runtime_client::DatabaseError;
use native_uri_client::Uri;
use std::sync::Arc;

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
struct Notify;
impl TypedEventDispatcher<Arc<ContactsProvider2>> for Notify {
    fn dispatch(&self, provider: Arc<ContactsProvider2>) {
        self.try_dispatch(provider)
            .expect("Contacts change notifier failed");
    }
    fn try_dispatch(&self, provider: Arc<ContactsProvider2>) -> Result<(), CallbackFailure> {
        native_log_output::verbose_nullable(
            native_log_output::MAIN,
            Some(&units("ContactsProvider")),
            Some(&units("Scheduled notifyChange started.")),
        )?;
        lock(&provider.fields).last_notify_change =
            native_system_time_client::current_time_millis();
        notify(&provider, "content://com.android.contacts", false)
    }
}
pub(crate) fn new_handler() -> Result<TypedHandler<Arc<ContactsProvider2>>, CallbackFailure> {
    let queue = Looper::main_queue();
    Ok(Handler::new_on_queue(queue.as_ref())?.typed(Arc::new(Notify)))
}
fn notify(provider: &ContactsProvider2, uri: &str, sync: bool) -> Result<(), CallbackFailure> {
    let resolver = provider
        .context()?
        .content_resolver()
        .map_err(native_context_sdk::Error::into_callback_failure)?;
    resolver
        .resolver_client()
        .notify_change(&Uri::parse(Some(&units(uri)))?, sync)
}
pub(crate) fn set(provider: &Arc<ContactsProvider2>, status: i32) -> Result<(), CallbackFailure> {
    if lock(&provider.fields).provider_status != status {
        lock(&provider.fields).provider_status = status;
        notify(
            provider,
            "content://com.android.contacts/provider_status",
            false,
        )?;
    }
    Ok(())
}
pub(crate) fn update(provider: &Arc<ContactsProvider2>) -> Result<(), CallbackFailure> {
    let status = lock(&provider.fields).provider_status;
    if status != 0 && status != 3 {
        return Ok(());
    }
    if lock(&provider.fields).contacts_account_count == 0 {
        let empty = provider
            .helper()?
            .readable()
            .map_err(DatabaseError::into_callback_failure)?
            .long_for_query(&units("select exists(select 1 from contacts)"), &[])
            .map_err(DatabaseError::into_callback_failure)?
            == 0;
        // Original executes Profile's query even when Contacts is not empty.
        let profiles = provider
            .profile_helper()?
            .readable()
            .map_err(DatabaseError::into_callback_failure)?
            .long_for_query(&units("select count(*) from contacts"), &[])
            .map_err(DatabaseError::into_callback_failure)?;
        set(provider, if empty && profiles <= 1 { 3 } else { 0 })
    } else {
        set(provider, 0)
    }
}
pub(crate) fn notify_contacts(
    provider: &Arc<ContactsProvider2>,
    sync: bool,
) -> Result<(), CallbackFailure> {
    if sync {
        return notify(provider, "content://com.android.contacts", true);
    }
    let now = native_system_time_client::current_time_millis();
    provider
        .notify_handler
        .handler()
        .remove_callbacks(provider.change_notifier, None);
    if now
        > lock(&provider.fields)
            .last_notify_change
            .wrapping_add(5_000)
    {
        lock(&provider.fields).last_notify_change = now;
        return notify(provider, "content://com.android.contacts", false);
    }
    match provider.notify_handler.send_delayed_with_source(
        provider.clone(),
        10_000,
        MessageOptions {
            callback_token: Some(provider.change_notifier),
            ..Default::default()
        },
        &provider.source()?,
    ) {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(HandlerError::CallbackFailed(original)) => Err(original),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

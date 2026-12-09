// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual preference/DB/ICU comparisons for CP2's locale startup task. The
//! recovered matching values are inputs, never hard-coded readiness predicates.
use super::contacts_database::ContactsDatabaseHelper;
use super::contacts_provider::{lock, required, ContactsProvider2};
use super::locale_set::LocaleSet;
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::DatabaseError;
use std::sync::Arc;

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn needs_locale(
    helper: &ContactsDatabaseHelper,
    locales: &LocaleSet,
) -> Result<bool, CallbackFailure> {
    let database_locale = helper.property(Some(&units("locale")), Some(&[]))?;
    if required(database_locale)? != locales.to_string_utf16()? {
        return Ok(true);
    }
    let current = native_alphabetic_index_client::icu_version_string()?;
    let database_icu = helper.property(Some(&units("icu_version")), Some(&units("(unknown)")))?;
    if Some(current.as_slice()) != database_icu.as_deref() {
        let mut message = units("ICU version has changed. Current version is ");
        message.extend(current);
        message.extend(units("; DB was built with "));
        message.extend(database_icu.unwrap_or_else(|| units("null")));
        native_log_output::info_nullable(
            native_log_output::MAIN,
            Some(&units("ContactsDatabaseHelper")),
            Some(&message),
        )?;
        return Ok(true);
    }
    Ok(false)
}
pub(crate) fn update(provider: &Arc<ContactsProvider2>) -> Result<(), CallbackFailure> {
    if lock(&provider.fields).provider_status == 2 {
        return Ok(());
    }
    let locales = required(lock(&provider.fields).locales.clone())?;
    let preferences = provider
        .context()?
        .default_shared_preferences()
        .map_err(native_context_sdk::Error::into_callback_failure)?;
    let previous = preferences.get_string_optional("locale")?;
    let current = locales.to_string_utf16()?;
    let changed = if previous.as_ref().map(|value| units(value)) != Some(current) {
        let mut message = units("Locale has changed from ");
        message.extend(previous.map_or_else(|| units("null"), |value| units(&value)));
        message.extend(units(" to "));
        message.extend(locales.to_string_utf16()?);
        native_log_output::info_nullable(
            native_log_output::MAIN,
            Some(&units("ContactsProvider")),
            Some(&message),
        )?;
        true
    } else {
        needs_locale(provider.helper()?.as_ref(), &locales)?
            || needs_locale(provider.profile_helper()?.as_ref(), &locales)?
    };
    if !changed {
        return Ok(());
    }
    Err(CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Other,
        "Contacts locale-data rebuild selected an unpaired recovered-data branch",
    )))
}
pub(crate) fn change(provider: &Arc<ContactsProvider2>) -> Result<(), CallbackFailure> {
    let database = provider
        .helper()?
        .writable()
        .map_err(DatabaseError::into_callback_failure)?;
    let profile = provider
        .profile_helper()?
        .writable()
        .map_err(DatabaseError::into_callback_failure)?;
    database
        .begin_transaction()
        .map_err(DatabaseError::into_callback_failure)?;
    profile
        .begin_transaction()
        .map_err(DatabaseError::into_callback_failure)?;
    let result = (|| {
        super::contacts_initialization::initialize(provider)?;
        database
            .set_transaction_successful()
            .map_err(DatabaseError::into_callback_failure)?;
        profile
            .set_transaction_successful()
            .map_err(DatabaseError::into_callback_failure)
    })();
    database
        .end_transaction()
        .map_err(DatabaseError::into_callback_failure)?;
    profile
        .end_transaction()
        .map_err(DatabaseError::into_callback_failure)?;
    result?;
    update(provider)
}

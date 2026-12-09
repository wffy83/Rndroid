// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original aggregation-version predicate; no restored-data version is supplied
//! by the APP in place of this real helper property query.
use super::contacts_provider::{lock, required, ContactsProvider2};
use native_handler_runtime::CallbackFailure;
use std::sync::{atomic::Ordering, Arc};

pub(crate) fn upgrade_needed(provider: &Arc<ContactsProvider2>) -> Result<bool, CallbackFailure> {
    let aggregator = required(lock(&provider.fields).contacts_aggregator.clone())?;
    if !aggregator.enabled.load(Ordering::SeqCst) {
        return Ok(false);
    }
    let value = provider.helper()?.property(
        Some(&"aggregation_v2".encode_utf16().collect::<Vec<_>>()),
        Some(&[49]),
    )?;
    let version = native_integer_client::parse_int(value.as_deref())?;
    Ok(version < super::contacts_initialization::AGGREGATION_VERSION.load(Ordering::SeqCst))
}
pub(crate) fn upgrade(_provider: &Arc<ContactsProvider2>) -> Result<(), CallbackFailure> {
    Err(CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Other,
        "Contacts aggregation upgrade selected an unpaired recovered-data branch",
    )))
}

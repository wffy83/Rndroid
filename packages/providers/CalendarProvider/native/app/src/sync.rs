// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CalendarDatabaseHelper first-create sync endpoint.
use native_account_sdk::Account;
use native_bundle_object_client::Bundle;
use native_handler_runtime::CallbackFailure;

pub(crate) fn schedule_sync(account: Option<&Account>, upload_only: bool,
    url: Option<&str>) -> Result<(), CallbackFailure> {
    let extras = Bundle::new();
    if upload_only {
        extras.put_boolean(Some("upload"), true)?;
    }
    if let Some(url) = url {
        let text: Vec<u16> = url.encode_utf16().collect();
        extras.put_string(Some("feed"), Some(&text))?;
    }
    native_content_resolver_sdk::request_sync(account, Some("com.android.calendar"), Some(&extras))
}

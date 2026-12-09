// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CalendarProvider APP image. All shared Framework/Core owners are reached
//! through their public SDK capabilities, never statically copied into this APP.
mod account_cleanup;
mod calendar_cache;
mod confidence;
mod error;
mod image;
mod instance_range;
mod instances;
mod metadata;
mod projections;
mod provider;
mod provider_query;
mod provider_timezone;
mod receiver_image;
mod sync;
mod upgrade_receiver;
/// Original APP's CalendarDatabaseHelper and selected same-version lifecycle.
pub mod database;
/// Original APP schema/view constants owned by CalendarDatabaseHelper.
pub mod schema;

// Dynamically opt-in, process-local observations only. Formatting/identity projection
// happens only with the tag enabled; no Android API call, Throwable conversion or
// fallible Result is added to the original provider/SQLite/close control flow.
pub(crate) fn diagnostic(message: impl FnOnce() -> String) {
    const TAG: &str = "NativeCalendarDiag";
    if native_log_output::is_loggable(TAG, 3) {
        let _ = native_log_output::debug_record(native_log_output::MAIN, TAG, &message());
    }
}

use native_application_abi::image::Component;

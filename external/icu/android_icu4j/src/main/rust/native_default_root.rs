// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected original core-icu4j artifact; no state or dispatch lives in this thin root.

/// The canonical lifetime type, already linked here through the ICU owners.
pub use native_application_abi::{Reference, SharedReference};
/// The canonical failure handle, with its owner still in Framework.
pub use native_handler_failure_client::CallbackFailure;
/// Exception projections for the original Framework Throwable owner.
pub use native_throwable_sdk::{illegal_argument_message, illegal_state_message};

/// The stateless completion representation shared by ICU's Handler and StatsManager.
pub mod future_completion {
    pub use native_future_task_abi::{Completion, Failure, UncaughtFailure, Value};
}

/// Original ICU4J Collator adapter; java.text consumes this shared owner's type.
pub extern crate native_icu_collator;

/// Original ICU4J UScript Locale/name selection over the same ICU4C data.
pub extern crate native_icu_uscript;

/// Original ICU CaseMap/Edits over the same shared ICU4C engine and data.
pub extern crate native_icu_case_map;
/// Same CharsetDecoderICU converter owner, called directly by platform Rust consumers.
pub extern crate native_icu_charset_decoder_owner;

/// Original ICU TimeZone monitor and default cache, shared once in this product.
pub extern crate native_icu_time_zone_default_owner;
/// Original libcore-to-I18n default-clear bridge.
pub extern crate native_extended_time_zone;
/// Original I18n ZoneInfoDb DATA and immutable record cache, shared once on device.
pub extern crate native_zone_info_db;
/// Original stateless Grego arithmetic, folded once for the existing TimeZone consumer.
#[cfg(native_icu_date_core)]
pub extern crate native_icu_grego_owner;
/// Selected original ULocale lookup and leases, folded once into this product's Rust archive.
#[cfg(native_icu_date_core)]
pub extern crate native_icu_ulocale_owner;
/// Original record-free AlphabeticIndex and VersionInfo, sharing the same ICU4C owner/data.
pub extern crate native_icu_alphabetic_index_owner;
/// Original LocaleDisplayNames cache and ICU4C engine, resident only in I18n.
pub extern crate native_icu_locale_display_names_owner;
/// Original ICU TimeZone factory, reusing the default-owner crate above rather than its state.
#[cfg(native_icu_date_core)]
pub extern crate native_icu_time_zone_owner;
/// Original DateFormatSymbols data and leases, folded once into the original I18n product.
#[cfg(native_icu_date_core)]
pub extern crate native_icu_date_format_symbols_owner;
/// Original ICU Calendar week-data implementation, folded once into the original I18n product.
#[cfg(native_icu_date_core)]
pub extern crate native_icu_calendar_owner;
/// Original NumberingSystem cache and ICU4C data, folded once into the original I18n product.
#[cfg(native_icu_date_core)]
pub extern crate native_icu_numbering_system_owner;
/// Original DecimalFormatSymbols cache and existing engine, folded once into the original I18n product.
#[cfg(native_icu_date_core)]
pub extern crate native_icu_decimal_format_symbols_owner;
/// Original NumberFormat cache and existing engine, folded once into the original I18n product.
#[cfg(native_icu_date_core)]
pub extern crate native_icu_number_format_owner;
/// Original best-pattern owner, compiled once into this Native I18n product.
#[cfg(native_icu_date_core)]
pub extern crate native_icu_date_pattern_owner;
/// Original android.icu SimpleDateFormat for the reached Eulogizer constructor.
#[cfg(native_icu_date_core)]
pub extern crate native_icu_simple_date_format_owner;

/// Original ICU4J BreakIterator with the existing shared ICU4C peer/data.
pub extern crate native_icu_break_iterator;

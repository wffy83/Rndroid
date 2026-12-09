// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ICU Calendar owner, including the selected getInstance(Locale) factory.
#![allow(missing_docs)]
mod week_data;

#[cfg(native_icu_date_core)]
pub use week_data::{get_instance_for_locale, gregorian_for_locale, Calendar, CalendarError};

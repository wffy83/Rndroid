// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! java.text.DateFormat's nullable hour preference and SimpleDateFormat()'s
//! original SHORT/SHORT constructor. No default state migrates to ICU4C.

#[cfg(native_core_oj_image)]
use crate::native_core_oj::native_core_libart;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_core_oj::native_core_libart;
use super::long::{self, ConstructorError, Parts};
use native_core_icu4j::native_icu_simple_date_format_owner::JavaTextDateFormat;
use native_core_icu4j::native_icu_ulocale_owner::date_locale_name;
use native_core_libart::native_simple_date_format_data::Data;
use native_locale_client::{Category, LocaleValue};
use std::sync::atomic::{AtomicI8, Ordering};

// Original DateFormat.is24Hour, shared once in CoreOj rather than per Data/APP.
static IS_24_HOUR: AtomicI8 = AtomicI8::new(-1);

/// Original nullable class field; None selects the locale's stored time pattern.
pub fn date_format_hour_preference() -> Option<bool> {
    match IS_24_HOUR.load(Ordering::Relaxed) { -1 => None, 0 => Some(false), _ => Some(true) }
}

/// Original DateFormat.set24HourTimePref, without changing an ICU default.
/// ActivityThread's not-yet-issued write callers remain outside this consumer.
pub fn set_date_format_hour_preference(value: Option<bool>) {
    IS_24_HOUR.store(value.map_or(-1, i8::from), Ordering::Relaxed);
}

// Preserve the actual failed constructor phase without boxing/recapturing it.
#[allow(clippy::result_large_err)]
fn joined_pattern(date: Option<Vec<u16>>, time: Option<Vec<u16>>)
    -> Result<Vec<u16>, ConstructorError> {
    let date = date.as_deref().unwrap_or(&[110, 117, 108, 108]);
    let time = time.as_deref().unwrap_or(&[110, 117, 108, 108]);
    let mut pattern = Vec::new();
    pattern.try_reserve(date.len().saturating_add(1).saturating_add(time.len()))
        .map_err(|_| long::allocation())?;
    // MessageFormat.format("{0} {1}", date, time) inserts the two String
    // arguments literally, including apostrophes. It is not ICU's date/time glue.
    pattern.extend_from_slice(date); pattern.push(32); pattern.extend_from_slice(time);
    Ok(pattern)
}

/// Default Java-text formatter for the real current-date critical-log consumer.
/// Parsing, mutable-symbol and custom-calendar APIs are not issued here.
pub struct DefaultDateFormat {
    engine: JavaTextDateFormat,
    parts: Parts,
}
impl DefaultDateFormat {
    /// FORMAT default -> all style data -> SHORT date -> live SHORT time ->
    /// Calendar -> symbols -> compile -> integer clone -> default-century clock.
    // Same by-value owned error as the original LONG constructor path.
    #[allow(clippy::result_large_err)]
    pub fn new() -> Result<Self, ConstructorError> {
        let locale = LocaleValue::default_category(Category::Format)
            .map_err(ConstructorError::locale)?;
        Self::for_locale(locale)
    }
    // Same original SHORT/SHORT style constructor after DateFormat's caller has
    // selected FORMAT; the factory's catch must not include that argument read.
    #[allow(clippy::result_large_err)]
    pub(super) fn for_locale(locale: LocaleValue) -> Result<Self, ConstructorError> {
        let data = Data::get_instance(&locale).map_err(ConstructorError::data)?;
        let date = data.short_date_pattern().map_err(ConstructorError::data)?;
        let time = data.short_time_pattern(date_format_hour_preference)
            .map_err(ConstructorError::data)?;
        let pattern = joined_pattern(date, time)?;
        let parts = long::construct_pattern(Some(pattern), &locale)?;
        let name = date_locale_name(&locale).map_err(ConstructorError::engine)?;
        let zone_id = parts.calendar.time_zone_id();
        let mut zone = Vec::new();
        zone.try_reserve(zone_id.len()).map_err(|_| long::allocation())?;
        zone.extend(zone_id.encode_utf16());
        let engine = JavaTextDateFormat::from_java_inputs(&name, &zone,
            parts.calendar.week_count_data(), &parts.pattern, parts.symbols.fields(),
            &parts.integer).map_err(ConstructorError::engine)?;
        Ok(Self { engine, parts })
    }
    // The original no-arg DateFormat factory selects MEDIUM/MEDIUM. Retain the
    // same constructor phases and shared engine as SHORT, without replacing it.
    #[allow(clippy::result_large_err)]
    pub(super) fn medium_for_locale(locale: LocaleValue) -> Result<Self, ConstructorError> {
        let data = Data::get_instance(&locale).map_err(ConstructorError::data)?;
        let date = data.medium_date_pattern().map_err(ConstructorError::data)?;
        let time = data.medium_time_pattern(date_format_hour_preference)
            .map_err(ConstructorError::data)?;
        let pattern = joined_pattern(date, time)?;
        let parts = long::construct_pattern(Some(pattern), &locale)?;
        let name = date_locale_name(&locale).map_err(ConstructorError::engine)?;
        let zone_id = parts.calendar.time_zone_id();
        let mut zone = Vec::new();
        zone.try_reserve(zone_id.len()).map_err(|_| long::allocation())?;
        zone.extend(zone_id.encode_utf16());
        let engine = JavaTextDateFormat::from_java_inputs(&name, &zone,
            parts.calendar.week_count_data(), &parts.pattern, parts.symbols.fields(),
            &parts.integer).map_err(ConstructorError::engine)?;
        Ok(Self { engine, parts })
    }
    // Move these SAME constructor outputs into the existing API-owned instance.
    // No Calendar/formatter clone, default lookup or second Android object.
    pub(super) fn into_pattern_parts(self) -> (JavaTextDateFormat, Parts) {
        (self.engine,self.parts)
    }

    /// Format the actual Date with this constructor's captured inputs. The
    /// Package caller samples System.currentTimeMillis only after new() returns.
    // A failure retains its original shared-owner construction phase by value.
    #[allow(clippy::result_large_err)]
    pub fn format_one(&mut self, millis: i64) -> Result<Vec<u16>, ConstructorError> {
        self.parts.calendar.set_time_in_millis(millis);
        self.engine.format(millis).map_err(ConstructorError::engine)
    }
}

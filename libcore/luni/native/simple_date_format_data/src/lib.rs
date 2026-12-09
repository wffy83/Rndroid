// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected SimpleDateFormatData.getInstance: one original CoreLibart pattern cache.
//! Android 14's eight ordered Gregorian getters and Java-text pattern adaptations are kept.

#[cfg(not(native_core_libart_image))]
extern crate self as native_simple_date_format_data;

use native_core_icu4j::{native_icu_calendar_owner as calendar,
    native_icu_ulocale_owner::DateLocaleError};
use native_locale_client::LocaleValue;
use native_block_guard_abi::Failure;
use native_throwable_print_abi::BorrowedException;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::{collections::HashMap, sync::Arc};

/// Original construction failure, keeping its actual producer and owned phase.
#[derive(Debug)]
pub enum Error {
    /// The original language-tag producer has no typed exception projection here.
    LocaleTag(String),
    /// ExtendedCalendar's original construction failure.
    Calendar(calendar::CalendarError),
    /// An original Calendar pattern getter failed.
    Pattern(DateLocaleError),
}
impl Error {
    /// Borrows the same original Throwable while this error owns its phase lease.
    pub fn exception_readout(&self) -> Option<BorrowedException> {
        match self {
            Self::Calendar(error) => error.exception_readout(),
            Self::Pattern(error) => error.exception_readout(),
            Self::LocaleTag(_) => None,
        }
    }
    /// Moves a real producer-issued failure once, without class/status reconstruction.
    pub fn take_original_failure(&mut self) -> Option<Failure> {
        match self {
            Self::Calendar(error) => error.take_original_failure(),
            Self::Pattern(error) => error.take_original_failure(),
            Self::LocaleTag(_) => None,
        }
    }
}

/// The original immutable eight patterns, published only after all getters succeeded.
pub struct Data {
    patterns: [Option<Vec<u16>>; 8],
    locale: LocaleValue,
    uses_ascii_space: bool,
}
static CACHE: Lazy<Mutex<HashMap<String, Arc<Data>>>> = Lazy::new(|| Mutex::new(HashMap::new()));
fn allocation() -> Error { Error::Pattern(DateLocaleError::icu(7, &[])) }

fn transform(mut pattern: Vec<u16>, ascii_space: bool) -> Vec<u16> {
    let day_period = pattern.iter().any(|unit| matches!(*unit, 66 | 98));
    if day_period && pattern.contains(&72) {
        // ICU.removeBFromDateTimePattern's intentionally unquoted, ASCII-only heuristic.
        let mut at = 0; let mut previous = 32;
        for index in 0..pattern.len() {
            let unit = pattern[index];
            if !(matches!(unit, 66 | 98) || unit == 32 && index != 0 && matches!(previous, 66 | 98)) {
                pattern[at] = unit; at += 1;
            }
            previous = unit;
        }
        pattern.truncate(at);
        if pattern.last() == Some(&32) { pattern.pop(); }
    } else if day_period && pattern.contains(&104) {
        for unit in &mut pattern { if matches!(*unit, 66 | 98) { *unit = 97; } }
    }
    if ascii_space { for unit in &mut pattern { if *unit == 0x202f { *unit = 32; } } }
    pattern
}
impl Data {
    /// Original compatibility map, tag-key cache lookup, complete constructor, putIfAbsent.
    // Keep the owned phase/guard by value; boxing would add another fallible allocation.
    #[allow(clippy::result_large_err)]
    pub fn get_instance(locale: &LocaleValue) -> Result<Arc<Self>, Error> {
        let locale = crate::native_locale_data_client::compatible_locale(Some(locale))
            .expect("nonnull compatible Locale");
        let key = locale.language_tag().map_err(Error::LocaleTag)?;
        if let Some(data) = CACHE.lock().get(&key).cloned() { return Ok(data); }
        let fields = locale.fields().map_err(|error| match error {
            native_locale_client::FieldsError::Allocation => allocation(),
            native_locale_client::FieldsError::OwnerProtocol => Error::Pattern(DateLocaleError::icu(-1, &[])),
        })?;
        let ascii_space = fields.language == [101,110]
            && (fields.country.is_empty() || fields.country == [85,83]);
        let calendar = calendar::gregorian_for_locale(&locale).map_err(Error::Calendar)?;
        let mut patterns = std::array::from_fn(|_| None);
        for (index, output) in patterns.iter_mut().enumerate() {
            *output = calendar.date_time_pattern(index).map_err(Error::Pattern)?
                .map(|pattern| transform(pattern, ascii_space));
            if index == 0 { if let Some(pattern) = output {
                for unit in pattern { if *unit == 118 { *unit = 122; } }
            } }
        }
        let data = Arc::new(Self { patterns, locale, uses_ascii_space: ascii_space });
        let mut cache = CACHE.lock();
        if let Some(winner) = cache.get(&key) { return Ok(winner.clone()); }
        cache.try_reserve(1).map_err(|_| allocation())?;
        cache.insert(key, data.clone()); Ok(data)
    }

    /// The selected LONG time style; null remains null until SimpleDateFormat's original check.
    // Keep the owned phase/guard by value; boxing would add another fallible allocation.
    #[allow(clippy::result_large_err)]
    pub fn long_time_pattern(&self) -> Result<Option<Vec<u16>>, Error> {
        let Some(pattern) = &self.patterns[1] else { return Ok(None); };
        let mut value = Vec::new(); value.try_reserve(pattern.len()).map_err(|_| allocation())?;
        value.extend_from_slice(pattern); Ok(Some(value))
    }

    /// Original SHORT date getter. Null is retained for MessageFormat's "null" argument.
    // Keep the same owned phase/guard by value as the existing LONG getter.
    #[allow(clippy::result_large_err)]
    pub fn short_date_pattern(&self) -> Result<Option<Vec<u16>>, Error> {
        self.copy_pattern(7)
    }

    /// Original SHORT time getter, with DateFormat's call-time nullable hour preference.
    /// The DateFormat class owns that field; this Libart data cache never copies it.
    // Keep the actual failed original phase, not another fallible Box.
    #[allow(clippy::result_large_err)]
    pub fn short_time_pattern(&self, hour_preference: impl Fn() -> Option<bool>)
        -> Result<Option<Vec<u16>>, Error> {
        if hour_preference().is_none() { return self.copy_pattern(3); }
        // The original field is read again for Boolean unboxing at this point.
        let hour_preference = hour_preference().ok_or_else(|| Error::Pattern(
            DateLocaleError::from_original(native_throwable_reference_sdk::null_pointer()
                .map_or_else(|e| e.into_original(), |e| e.into_original()))))?;
        let skeleton: &[u16] = if hour_preference { &[72, 109] } else { &[104, 109] };
        let pattern = native_core_icu4j::native_icu_date_pattern_owner::best_pattern(
            &self.locale, skeleton, None).map_err(Error::Pattern)?;
        // ICU.getTimePattern returns getBestDateTimePattern directly. Only this
        // SimpleDateFormatData postProcessPattern applies the en/US space workaround.
        let mut pattern = pattern;
        if self.uses_ascii_space { for unit in &mut pattern {
            if *unit == 0x202f { *unit = 32; }
        } }
        Ok(Some(pattern))
    }

    /// Original MEDIUM date getter from the same immutable eight-pattern data.
    #[allow(clippy::result_large_err)]
    pub fn medium_date_pattern(&self) -> Result<Option<Vec<u16>>, Error> {
        self.copy_pattern(6)
    }

    /// Original MEDIUM time getter; the live preference selects a seconds skeleton.
    /// The two field reads and en/US space adjustment match the SHORT getter above.
    #[allow(clippy::result_large_err)]
    pub fn medium_time_pattern(&self, hour_preference: impl Fn() -> Option<bool>)
        -> Result<Option<Vec<u16>>, Error> {
        if hour_preference().is_none() { return self.copy_pattern(2); }
        let hour_preference = hour_preference().ok_or_else(|| Error::Pattern(
            DateLocaleError::from_original(native_throwable_reference_sdk::null_pointer()
                .map_or_else(|e| e.into_original(), |e| e.into_original()))))?;
        let skeleton: &[u16] = if hour_preference { &[72, 109, 115] } else { &[104, 109, 115] };
        let pattern = native_core_icu4j::native_icu_date_pattern_owner::best_pattern(
            &self.locale, skeleton, None).map_err(Error::Pattern)?;
        let mut pattern = pattern;
        if self.uses_ascii_space { for unit in &mut pattern {
            if *unit == 0x202f { *unit = 32; }
        } }
        Ok(Some(pattern))
    }

    // Keep the same by-value error as the public style getters.
    #[allow(clippy::result_large_err)]
    fn copy_pattern(&self, index: usize) -> Result<Option<Vec<u16>>, Error> {
        let Some(pattern) = &self.patterns[index] else { return Ok(None); };
        let mut value = Vec::new();
        value.try_reserve(pattern.len()).map_err(|_| allocation())?;
        value.extend_from_slice(pattern);
        Ok(Some(value))
    }
}

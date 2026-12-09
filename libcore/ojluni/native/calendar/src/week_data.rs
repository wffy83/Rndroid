// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Calendar.cachedLocaleData and setWeekCountData. This one CoreOj compilation
//! unit is shared by the original Calendar and GregorianCalendar constructors;
//! no locale/default authority or calendar algorithm is moved here.
//! cache / original static member / immutable Locale and two week values / CoreOj image lifetime.

#[cfg(native_core_oj_image)]
use crate::native_core_oj as core_oj_root;
#[cfg(not(native_core_oj_image))]
use crate as core_oj_root;
#[cfg(native_core_oj_image)]
use core_oj_root::native_core_libart;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_core_oj::native_core_libart;
use native_core_libart::native_locale_data;
use native_locale_client::LocaleValue;
static CACHED_LOCALE_DATA: parking_lot::Mutex<Vec<(LocaleValue, [i32; 2])>> =
    parking_lot::Mutex::new(Vec::new());

/// Original Calendar.cachedLocaleData/setWeekCountData, separate from LocaleData's tag cache.
/// Construction and other owner callbacks stay outside this short cache lock.
// Keep the owned phase/guard by value; boxing would add another fallible allocation.
#[allow(clippy::result_large_err)]
pub fn constructor_week_count(
    locale: &LocaleValue,
) -> Result<[i32; 2], native_locale_data::CalendarDataError> {
    let desired = crate::native_locale_data_client::compatible_locale(Some(locale))
        .expect("nonnull compatible Locale");
    if let Some((_, data)) = CACHED_LOCALE_DATA
        .lock()
        .iter()
        .find(|(key, _)| *key == desired)
    {
        return Ok(*data);
    }
    let data = native_locale_data::calendar_week_data(&desired)?;
    let mut cache = CACHED_LOCALE_DATA.lock();
    // Calendar.setWeekCountData ignores putIfAbsent's returned winner: this
    // constructor continues with the data it obtained before publication.
    if cache.iter().any(|(key, _)| *key == desired) {
        return Ok(data);
    }
    if cache.try_reserve(1).is_err() {
        drop(cache);
        let error = native_throwable_reference_sdk::out_of_memory()
            .map_or_else(|e| e.into_original(), |e| e.into_original());
        return Err(native_locale_data::CalendarDataError::from_original_failure(error));
    }
    cache.push((desired, data));
    Ok(data)
}

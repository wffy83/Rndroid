// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java.text.DateFormatSymbols.getInstanceRef/getCachedInstance and the fourteen
//! immutable LocaleData field projections used by SimpleDateFormat. Public
//! cloning, mutable getters/setters, zone strings and serialization remain outside
//! this facet; this is not the whole DateFormatSymbols class.

#[cfg(native_core_oj_image)]
use crate::native_core_oj as core_oj_root;
#[cfg(not(native_core_oj_image))]
use crate as core_oj_root;
#[cfg(native_core_oj_image)]
use core_oj_root::native_core_libart;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_core_oj::native_core_libart;
use native_core_libart::native_locale_data::CalendarDataError;
use native_locale_client::LocaleValue;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::{collections::HashMap, hash::{Hash, Hasher}, sync::{Arc, Weak}};

/// Original immutable reference used by SimpleDateFormat's constructor.
/// - fields / owning immutable LocaleData loan / original fourteen arrays /
///   last Symbols or LocaleData field loan; no mutable public array is exposed.
pub struct Symbols { fields: Arc<Vec<Vec<Vec<u16>>>> }
#[derive(PartialEq, Eq)]
struct Key(LocaleValue);
impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) { self.0.hash_code().hash(state); }
}
// Original cachedInstances keeps its compatible Locale keys for process life.
// SoftReference values become Weak: a wrapper can retire after the last real
// SimpleDateFormat loan, rather than waiting for Java memory pressure. Its
// immutable arrays still belong to the original LocaleData cache. This local
// lifetime difference does not expose a public DateFormatSymbols instance.
static CACHE: Lazy<Mutex<HashMap<Key, Weak<Symbols>>>> = Lazy::new(|| Mutex::new(HashMap::new()));
fn retained(key: &Key) -> Option<Arc<Symbols>> {
    CACHE.lock().get(key).and_then(Weak::upgrade)
}
impl Symbols {
    /// Compatible-key lookup, original LocaleData initialization, then successful publication.
    /// Construction remains outside the cache lock; a live concurrent winner is retained.
    // Keep the original phase and Throwable by value; boxing adds a fallible allocation.
    #[allow(clippy::result_large_err)]
    pub fn get_instance_ref(locale: &LocaleValue) -> Result<Arc<Self>, CalendarDataError> {
        let key = Key(crate::native_locale_data_client::compatible_locale(Some(locale))
            .expect("nonnull compatible Locale"));
        if let Some(value) = retained(&key) { return Ok(value); }
        // The original constructor's initializeData repeats the compatible-key
        // lookup before LocaleData initialization. No cache guard crosses it.
        let initialize_key = Key(crate::native_locale_data_client::compatible_locale(Some(locale))
            .expect("nonnull compatible Locale"));
        let fields = if let Some(value) = retained(&initialize_key) { value.fields.clone() }
        else {
            let mapped = crate::native_locale_data_client::map_invalid_and_null(Some(locale))
                .expect("nonnull mapping does not read the default Locale");
            CalendarDataError::date_symbols(&mapped)?
        };
        let candidate = Arc::new(Self { fields });
        let mut cache = CACHE.lock();
        if let Some(slot) = cache.get_mut(&key) {
            if let Some(value) = slot.upgrade() { return Ok(value); }
            let retired = std::mem::replace(slot, Arc::downgrade(&candidate));
            drop(cache);
            drop(retired); // Retire the empty original reference outside the lock.
            return Ok(candidate);
        }
        if cache.try_reserve(1).is_err() {
            drop(cache);
            return Err(CalendarDataError::from_original_failure(native_throwable_reference_sdk::out_of_memory()
                .map_or_else(|error| error.into_original(), |value| value.into_original())));
        }
        cache.insert(key, Arc::downgrade(&candidate)); Ok(candidate)
    }

    /// Borrows the original fourteen arrays for this same immutable reference.
    pub fn fields(&self) -> &[Vec<Vec<u16>>] { &self.fields }
}

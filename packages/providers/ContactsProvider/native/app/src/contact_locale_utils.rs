// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContactLocaleUtils' original synchronized, per-APP locale/index singleton.
//! The mutable and immutable indexes are the shared ICU owner's real objects.
use super::contacts_provider::{lock, required};
use super::locale_set::LocaleSet;
use native_alphabetic_index_client::{AlphabeticIndex, ImmutableIndex};
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex};

static CLASS_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);
static INSTANCE: Mutex<Option<Arc<ContactLocaleUtils>>> = Mutex::new(None);

struct ContactLocaleUtils {
    locales: LocaleSet,
    index: ImmutableIndex,
    bucket_count: i32,
    number_bucket: i32,
    japanese_misc_bucket: Option<i32>,
    _prefer_pinyin: bool,
}

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}

impl ContactLocaleUtils {
    fn new(locales: LocaleSet) -> Result<Arc<Self>, CallbackFailure> {
        // Preserve subclass selection before the superclass constructor reads
        // its independent simplified-Chinese preference.
        let japanese = locales.prefer_japanese()?;
        if !japanese {
            locales.prefer_simplified_chinese()?;
        }
        let prefer_pinyin = locales.prefer_simplified_chinese()?;
        let list = required(locales.all_locales())?;
        let mut candidates = Vec::new();
        for index in 0..list.len() {
            candidates.push(required(list.get(index as i32))?);
        }
        // Original sDefaultLabelLocales order, including complementary Cyrillic
        // supersets. These are Locale(language) values, not default overrides.
        for language in ["en", "ja", "ko", "th", "ar", "he", "el", "uk", "sr"] {
            candidates.push(LocaleValue::from_parts(&units(language), &[], &[]));
        }
        let mut labels = Vec::<LocaleValue>::new();
        let mut allow_chinese = true;
        for locale in candidates {
            if labels.contains(&locale) {
                continue;
            }
            if locale
                .language()
                .map_err(super::locale_values::fields_failure)?
                == units("zh")
            {
                if !allow_chinese {
                    continue;
                }
                allow_chinese = false;
            }
            if locale
                .language()
                .map_err(super::locale_values::fields_failure)?
                == units("ja")
            {
                allow_chinese = false;
            }
            labels.push(locale);
        }
        let index = AlphabeticIndex::new(
            labels
                .first()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?,
        )?;
        index.set_max_label_count(300)?;
        for locale in labels.iter().skip(1) {
            index.add_labels(locale)?;
        }
        let index = index.build_immutable_index()?;
        let bucket_count = index.bucket_count();
        let number_bucket = bucket_count.wrapping_sub(1);
        let japanese_misc_bucket = if japanese {
            if prefer_pinyin {
                // The original exceptional mixed-locale constructor needs
                // HanziToPinyin before this lookup. It is not the recovered
                // en_US startup; do not silently replace its transliteration.
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "ContactLocaleUtils Japanese/Pinyin constructor is not paired",
                )));
            }
            let bucket = index.bucket_index(&[0x65e5])?;
            Some(if bucket >= number_bucket {
                bucket.wrapping_add(1)
            } else {
                bucket
            })
        } else {
            None
        };
        let created = Arc::new(Self {
            locales,
            index,
            bucket_count,
            number_bucket,
            japanese_misc_bucket,
            _prefer_pinyin: prefer_pinyin,
        });
        let mut message = units("AddressBook Labels [");
        message.extend(created.locales.to_string_utf16()?);
        message.extend(units("]: ["));
        for bucket in 0..created.count() {
            if bucket != 0 {
                message.extend(units(", "));
            }
            message.extend(created.label(bucket)?);
        }
        message.push(u16::from(b']'));
        native_log_output::info_nullable(
            native_log_output::MAIN,
            Some(&units("ContactLocale")),
            Some(&message),
        )?;
        Ok(created)
    }

    fn count(&self) -> i32 {
        self.bucket_count
            .wrapping_add(1)
            .wrapping_add(i32::from(self.japanese_misc_bucket.is_some()))
    }
    fn label(&self, mut bucket: i32) -> Result<Vec<u16>, CallbackFailure> {
        if let Some(misc) = self.japanese_misc_bucket {
            if bucket == misc {
                return Ok(vec![0x4ed6]);
            }
            if bucket > misc {
                bucket = bucket.wrapping_sub(1);
            }
        }
        if bucket < 0 || bucket >= self.bucket_count.wrapping_add(1) {
            return Ok(Vec::new());
        }
        if bucket == self.number_bucket {
            return Ok(units("#"));
        }
        if bucket > self.number_bucket {
            bucket = bucket.wrapping_sub(1);
        }
        required(self.index.bucket_label(bucket)?)
    }
}

pub(crate) fn set_locales(locales: LocaleSet) -> Result<(), CallbackFailure> {
    let _monitor = CLASS_MONITOR.enter();
    let current = lock(&INSTANCE).clone();
    if current
        .as_ref()
        .map_or(false, |current| current.locales == locales)
    {
        return Ok(());
    }
    // Constructor and its log complete before singleton publication; no Rust
    // state loan spans shared ICU, Locale or logging callbacks.
    let created = ContactLocaleUtils::new(locales)?;
    let old = lock(&INSTANCE).replace(created);
    drop(old);
    Ok(())
}

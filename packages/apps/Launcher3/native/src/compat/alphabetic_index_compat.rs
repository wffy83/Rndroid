// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Launcher AlphabeticIndexCompat. ICU index/collators remain shared;
//! Utilities' regex, LocaleList and Character classification stay in their owners.
use native_alphabetic_index_client::{AlphabeticIndex, ImmutableIndex};
use native_handler_runtime::CallbackFailure;
use native_locale_client::{FieldsError, LocaleValue};
use native_locale_list_client::LocaleList;

pub struct AlphabeticIndexCompat { miscellaneous_label: Vec<u16>, index: ImmutableIndex }
impl AlphabeticIndexCompat {
    pub fn new(locales: &LocaleList) -> Result<Self, CallbackFailure> {
        let count = locales.len();
        // This is the original Locale.ENGLISH value, not a process-default
        // substitution or an independent locale/ICU default cache.
        let english = LocaleValue::for_language_tag(&[101, 110]);
        let primary = if count == 0 { english.clone() }
            else { locales.get(0).ok_or_else(native_throwable_sdk::null_pointer_failure)? };
        let builder = AlphabeticIndex::new(&primary)?;
        for index in 1..count {
            let locale = locales.get(index as i32).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            builder.add_labels(&locale)?;
        }
        builder.add_labels(&english)?;
        let index = builder.build_immutable_index()?;
        let language = primary.language().map_err(|error| match error {
            FieldsError::Allocation => native_throwable_sdk::out_of_memory_failure(),
            other => CallbackFailure::new(other),
        })?;
        let miscellaneous_label = if language == [106, 97] { vec![0x4ed6] } else { vec![0x2219] };
        Ok(Self { miscellaneous_label, index })
    }
    pub fn compute_section_name(&self, input: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
        let text = crate::utilities::Utilities::trim(Some(input))?;
        let bucket = self.index.bucket_index(&text)?;
        let section = self.index.bucket_label(bucket)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if crate::utilities::Utilities::trim(Some(&section))?.is_empty() && !text.is_empty() {
            // String.codePointAt(0) combines only a valid UTF-16 surrogate pair;
            // an unpaired surrogate is passed unchanged to Character's int API.
            let first = i32::from(text[0]);
            let point = if (0xd800..=0xdbff).contains(&text[0])
                && text.get(1).map_or(false, |second| (0xdc00..=0xdfff).contains(second)) {
                0x10000 + ((first - 0xd800) << 10) + i32::from(text[1]) - 0xdc00
            } else { first };
            if native_character_sdk::is_digit(point) { return Ok(vec![35]); }
            if native_character_sdk::is_letter(point) { return Ok(self.miscellaneous_label.clone()); }
            return Ok(vec![0x2219]);
        }
        Ok(section)
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SpacingAndPunctuations constructor, retaining every resource read.
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{Resources, ResourceReadError};
use super::resource_ids as r;
use std::sync::{Arc};
use once_cell::sync::OnceCell;

#[allow(dead_code)] // Keep every original resource-derived field; typing readers remain unpaired.
pub(crate) struct SpacingAndPunctuations {
    pub(crate) symbols_preceded_by_space: Vec<i32>,
    pub(crate) symbols_followed_by_space: Vec<i32>,
    pub(crate) symbols_clustering_together: Vec<i32>,
    pub(crate) word_connectors: Vec<i32>,
    pub(crate) word_separators: Vec<i32>,
    pub(crate) sentence_terminators: Vec<i32>,
    pub(crate) sentence_separator: i32,
    pub(crate) abbreviation_marker: i32,
    pub(crate) sentence_separator_and_space: Vec<u16>,
    pub(crate) current_language_has_spaces: bool,
    pub(crate) uses_american_typography: bool,
    pub(crate) uses_german_rules: bool,
    pub(crate) punctuation_suggestions: Arc<PunctuationSuggestions>,
}
/// Original PunctuationSuggestions subclass fields. It contains the actual
/// hardcoded word records, not a dictionary engine or generated suggestions.
#[allow(dead_code)] // Original suggestion state is constructed even before candidate-view consumers.
pub(crate) struct PunctuationSuggestions {
    pub(crate) words: Vec<HardcodedWord>,
    pub(crate) raw_suggestions: Option<Vec<HardcodedWord>>,
    pub(crate) typed_word: Option<HardcodedWord>,
    pub(crate) typed_word_valid: bool,
    pub(crate) will_auto_correct: bool,
    pub(crate) obsolete: bool,
    pub(crate) input_style: i32,
    pub(crate) sequence_number: i32,
}
#[allow(dead_code)] // Original completion/dictionary roots and hardcoded word metadata are retained.
pub(crate) struct HardcodedWord {
    pub(crate) word: Vec<u16>,
    pub(crate) previous_words_context: Vec<u16>,
    pub(crate) score: i32,
    pub(crate) kind_and_flags: i32,
    pub(crate) code_point_count: i32,
    pub(crate) touch_point_second_word_index: i32,
    pub(crate) auto_commit_confidence: i32,
    pub(crate) application_completion_info: Option<native_application_abi::SharedReference>,
    pub(crate) source_dictionary: Arc<PhonyDictionary>,
    pub(crate) debug_string: Vec<u16>,
}
#[allow(dead_code)] // Original hardcoded dictionary identity/locale stays in its static instance.
pub(crate) struct PhonyDictionary {
    pub(crate) dictionary_type: &'static str,
    pub(crate) locale: Option<native_locale_client::LocaleValue>,
}
fn hardcoded_dictionary() -> Arc<PhonyDictionary> {
    static HARDCODED: OnceCell<Arc<PhonyDictionary>> = OnceCell::new();
    HARDCODED.get_or_init(|| Arc::new(PhonyDictionary {
        dictionary_type: "hardcoded", locale: None,
    })).clone()
}
impl SpacingAndPunctuations {
    pub(crate) fn new(resources: &Resources) -> Result<Self, CallbackFailure> {
        let preceding = sorted(resources, r::SYMBOLS_PRECEDED_BY_SPACE)?;
        let following = sorted(resources, r::SYMBOLS_FOLLOWED_BY_SPACE)?;
        let clustering = sorted(resources, r::SYMBOLS_CLUSTERING_TOGETHER)?;
        let connectors = sorted(resources, r::SYMBOLS_WORD_CONNECTORS)?;
        let separators = sorted(resources, r::SYMBOLS_WORD_SEPARATORS)?;
        let terminators = sorted(resources, r::SYMBOLS_SENTENCE_TERMINATORS)?;
        let sentence_separator = resources.integer(r::SENTENCE_SEPARATOR)
            .map_err(ResourceReadError::into_callback_failure)?;
        let abbreviation_marker = resources.integer(r::ABBREVIATION_MARKER)
            .map_err(ResourceReadError::into_callback_failure)?;
        // String(int[], 0, 2) validates before the next Resources read.
        let mut sentence_separator_and_space = Vec::new();
        if !(0..=0x10ffff).contains(&sentence_separator) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &sentence_separator.to_string().encode_utf16().collect::<Vec<_>>())));
        }
        push_code_point(sentence_separator, &mut sentence_separator_and_space);
        sentence_separator_and_space.push(0x20);
        let current_language_has_spaces = resources.boolean(r::CURRENT_LANGUAGE_HAS_SPACES)
            .map_err(ResourceReadError::into_callback_failure)?;
        let locale = resources.configuration()?.locale()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let language = locale.fields().map_err(CallbackFailure::new)?.language;
        let uses_american_typography = language == ['e' as u16, 'n' as u16];
        let uses_german_rules = language == ['d' as u16, 'e' as u16];
        let spec = resources.string(r::SUGGESTED_PUNCTUATIONS)
            .map_err(ResourceReadError::into_callback_failure)?;
        let words = split_key_specs(&spec.encode_utf16().collect::<Vec<_>>()).into_iter()
            .map(|word| HardcodedWord {
                code_point_count: code_points(&word).len() as i32, word,
                previous_words_context: Vec::new(), score: i32::MAX, kind_and_flags: 5,
                touch_point_second_word_index: -1, auto_commit_confidence: -1,
                application_completion_info: None, source_dictionary: hardcoded_dictionary(),
                debug_string: Vec::new(),
            }).collect();
        Ok(Self {
            symbols_preceded_by_space: preceding, symbols_followed_by_space: following,
            symbols_clustering_together: clustering, word_connectors: connectors,
            word_separators: separators, sentence_terminators: terminators,
            sentence_separator, abbreviation_marker, sentence_separator_and_space,
            current_language_has_spaces, uses_american_typography, uses_german_rules,
            punctuation_suggestions: Arc::new(PunctuationSuggestions { words,
                raw_suggestions: None, typed_word: None, typed_word_valid: false,
                will_auto_correct: false, obsolete: false, input_style: 0, sequence_number: -1 }),
        })
    }
}
fn sorted(resources: &Resources, id: u32) -> Result<Vec<i32>, CallbackFailure> {
    let text = resources.string(id).map_err(ResourceReadError::into_callback_failure)?;
    let mut points = code_points(&text.encode_utf16().collect::<Vec<_>>());
    points.sort_unstable(); Ok(points)
}
fn code_points(text: &[u16]) -> Vec<i32> {
    let mut result = Vec::new();
    let mut index = 0;
    while index < text.len() {
        let high = text[index]; index += 1;
        if (0xd800..=0xdbff).contains(&high) && index < text.len()
            && (0xdc00..=0xdfff).contains(&text[index]) {
            let low = text[index]; index += 1;
            result.push(0x10000 + ((i32::from(high) - 0xd800) << 10) + i32::from(low) - 0xdc00);
        } else { result.push(i32::from(high)); }
    }
    result
}
fn push_code_point(code: i32, output: &mut Vec<u16>) {
    if code < 0x10000 { output.push(code as u16); }
    else {
        let code = code - 0x10000;
        output.push((0xd800 + (code >> 10)) as u16);
        output.push((0xdc00 + (code & 0x3ff)) as u16);
    }
}
fn split_key_specs(text: &[u16]) -> Vec<Vec<u16>> {
    let mut result = Vec::new();
    let mut start = 0;
    let mut position = 0;
    while position < text.len() {
        if text[position] == ',' as u16 {
            if position > start { result.push(text[start..position].to_vec()); }
            start = position + 1;
        } else if text[position] == '\\' as u16 { position += 1; }
        position += 1;
    }
    if start < text.len() { result.push(text[start..].to_vec()); }
    result
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Launcher label comparator. Locale/collation and Unicode category
//! state remain in Core/ICU; this APP adds only the original leading-symbol rule.
use native_handler_runtime::CallbackFailure;

pub struct LabelComparator { collator: native_collator_sdk::Collator }
impl LabelComparator {
    pub fn new() -> Result<Self, CallbackFailure> {
        Ok(Self { collator: native_collator_sdk::Collator::get_instance()? })
    }
    pub fn compare(&self, left: &[u16], right: &[u16]) -> Result<i32, CallbackFailure> {
        let left_letter = starts_with_letter_or_digit(left);
        let right_letter = starts_with_letter_or_digit(right);
        if left_letter && !right_letter { return Ok(-1); }
        if !left_letter && right_letter { return Ok(1); }
        self.collator.compare(Some(left), Some(right))
    }
}
fn starts_with_letter_or_digit(text: &[u16]) -> bool {
    !text.is_empty() && native_character_sdk::is_letter_or_digit(
        crate::search::string_matcher_utility::code_point_at(text, 0))
}

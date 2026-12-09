// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! KernelCpuThreadReaderSettingsObserver.java: only its complete UidPredicate nested
//! value, needed by KernelCpuThreadReaderTest. Context, registration and settings updates
//! stay unported with their original L2 owner; this facet does not mark that unit complete.
#![allow(missing_docs)]
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use crate::native_kernel_cpu_readers::thread::{push, units};
use native_handler_runtime::CallbackFailure;

/// accepted_uid_ranges / member / original inclusive ordered Range pairs / predicate drop.
pub struct UidPredicate { accepted_uid_ranges: Vec<(i32, i32)> }
impl UidPredicate {
    pub fn from_string(input: &[u16]) -> Result<Self, CallbackFailure> {
        let mut accepted_uid_ranges = Vec::new();
        // String.split(";") drops trailing empty strings, except the unsplit empty input.
        let mut specifiers: Vec<&[u16]> = input.split(|unit| *unit == 59).collect();
        if !input.is_empty() { while specifiers.last().is_some_and(|part| part.is_empty()) { specifiers.pop(); } }
        for specifier in specifiers {
            let dash = specifier.iter().position(|unit| *unit == 45);
            let valid = dash.is_some_and(|dash| dash > 0 && dash + 1 < specifier.len()
                && specifier[..dash].iter().chain(&specifier[dash + 1..]).all(|unit| (48..=57).contains(unit)));
            if !valid {
                let mut message = units("Failed to recognize as number range: "); message.extend_from_slice(specifier);
                return Err(native_throwable_sdk::number_format_message(Some(&message)));
            }
            let dash = dash.expect("validated range");
            let lower = native_core_oj::native_integer_sdk_owner::parse_int(Some(&specifier[..dash]))?;
            let upper = native_core_oj::native_integer_sdk_owner::parse_int(Some(&specifier[dash + 1..]))?;
            if lower > upper { return Err(native_throwable_sdk::illegal_argument_message(Some(&units("lower must be less than or equal to upper")))); }
            push(&mut accepted_uid_ranges, (lower, upper))?;
        }
        Ok(Self { accepted_uid_ranges })
    }
    pub fn test(&self, uid: i32) -> bool {
        self.accepted_uid_ranges.iter().any(|(lower, upper)| *lower <= uid && uid <= *upper)
    }
}

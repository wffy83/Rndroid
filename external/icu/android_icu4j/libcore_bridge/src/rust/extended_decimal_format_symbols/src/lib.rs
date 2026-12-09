// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ExtendedDecimalFormatSymbols' reached immutable bridge to the original Symbols owner.
use std::ffi::c_void;
/// Returns the original owned Symbols data outcome, whose symbols[13] is the localized list.
/// The original caller chooses a numeric decimal NumberingSystem or LATIN before this call.
pub fn localized_pattern_data(locale: &[u16], numbers: &[u16]) -> *mut c_void {
    unsafe { native_icu_decimal_format_symbols_abi::native_icu_decimal_symbols_data_for_numbering(
        locale.as_ptr(), locale.len(), numbers.as_ptr(), numbers.len()) }
}

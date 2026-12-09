// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CaseMapper.toLowerCase. Locale-specific hard cases stay in the
//! mature ICU peer; the Android UTF-16 fast path and immediate Sigma neighbors
//! remain here, including the original omission of case-ignorable skipping.
use crate::native_character_client::{is_lower, is_title, is_upper, lower_char};
use native_locale_client::LocaleValue;
use std::{cell::RefCell, ffi::{c_char, c_void}};

/// Internal result of the original shared owner, not an APP parser/error guess.
#[derive(Debug)]
pub enum LowerError {
    /// Allocation of the new char[] / String or the mature ICU result failed.
    Allocation,
    /// The existing Locale transport failed before ICU, with its Native cause.
    LocaleTag(String),
    /// An actual ICU locale or transliterator construction failure.
    Icu(i32),
    /// Native input cannot be represented by the original Java String's int length.
    Length,
}
impl std::fmt::Display for LowerError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Allocation => output.write_str("CaseMapper allocation failed"),
            Self::LocaleTag(message) => output.write_str(message),
            Self::Icu(code) => write!(output, "CaseMapper ICU failure {code}"),
            Self::Length => output.write_str("CaseMapper input exceeds the original String length"),
        }
    }
}
impl std::error::Error for LowerError {}

extern "C" {
    fn native_case_mapper_lower(input: *const u16, length: i32,
        language_tag: *const c_char, tag_length: i32) -> super::NativeMapped;
    fn native_case_mapper_upper_locale(input: *const u16, length: i32,
        language_tag: *const c_char, tag_length: i32) -> super::NativeMapped;
    fn native_case_mapper_greek_create(error: *mut i32) -> *mut c_void;
    fn native_case_mapper_greek_upper(owner: *mut c_void, input: *const u16,
        length: i32) -> super::NativeMapped;
    fn native_case_mapper_greek_destroy(owner: *mut c_void);
}
/// Original EL_UPPER ThreadLocal value.
/// - 0 / owned ICU transliterator / this thread's el-Upper instance / thread exit.
struct GreekUpper(*mut c_void);
impl Drop for GreekUpper {
    fn drop(&mut self) { unsafe { native_case_mapper_greek_destroy(self.0); } }
}
thread_local! {
    static EL_UPPER: RefCell<Option<GreekUpper>> = const { RefCell::new(None) };
}
/// Same original per-thread Transliterator.getInstance("el-Upper"). Its String
/// overload builds a ReplaceableString and returns its resulting new String,
/// even when the characters are unchanged; this is not the ICU native fast path.
pub(in super) fn greek_upper(input: &[u16]) -> Result<Option<Vec<u16>>, LowerError> {
    let length = i32::try_from(input.len()).map_err(|_| LowerError::Length)?;
    EL_UPPER.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            let mut error = 0;
            let value = unsafe { native_case_mapper_greek_create(&mut error) };
            if error == 7 { return Err(LowerError::Allocation); }
            if error != 0 { return Err(LowerError::Icu(error)); }
            *slot = Some(GreekUpper(value));
        }
        // Only the mature ICU algorithm runs under this original per-thread
        // value loan. There is no Rust/user callback or shared data lock.
        let result = unsafe { native_case_mapper_greek_upper(
            slot.as_ref().expect("initialized EL_UPPER").0, input.as_ptr(), length) };
        copy_result(result)
    })
}
/// - 0 / owned temporary ICU result / copied UTF-16 / return on success or error.
struct IcuValue(*mut c_void);
impl Drop for IcuValue {
    fn drop(&mut self) {
        if !self.0.is_null() { unsafe { super::native_case_mapper_destroy(self.0) }; }
    }
}
fn copy(input: &[u16]) -> Result<Vec<u16>, LowerError> {
    let mut output = Vec::new();
    output.try_reserve_exact(input.len()).map_err(|_| LowerError::Allocation)?;
    output.extend_from_slice(input);
    Ok(output)
}
pub(in super) fn fallback_case(input: &[u16], locale: &LocaleValue, upper: bool)
    -> Result<Option<Vec<u16>>, LowerError> {
    let tag = locale.language_tag().map_err(LowerError::LocaleTag)?;
    let length = i32::try_from(input.len()).map_err(|_| LowerError::Length)?;
    let tag_length = i32::try_from(tag.len()).map_err(|_| LowerError::Length)?;
    // SAFETY: Strings are live for this synchronous call; the ICU value is
    // uniquely owned and released after copying, including the allocation error.
    let call = if upper { native_case_mapper_upper_locale } else { native_case_mapper_lower };
    let result = unsafe { call(input.as_ptr(), length, tag.as_ptr().cast(), tag_length) };
    copy_result(result)
}
fn copy_result(result: super::NativeMapped) -> Result<Option<Vec<u16>>, LowerError> {
    let _owned = IcuValue(result.value);
    if result.error == 7 { return Err(LowerError::Allocation); } // U_MEMORY_ALLOCATION_ERROR
    if result.error != 0 { return Err(LowerError::Icu(result.error)); }
    if result.same != 0 { return Ok(None); }
    let value = if result.length == 0 { &[][..] } else {
        unsafe { std::slice::from_raw_parts(result.units, result.length as usize) }
    };
    copy(value).map(Some)
}
fn cased(ch: u16) -> bool {
    is_lower(i32::from(ch)) || is_upper(i32::from(ch)) || is_title(i32::from(ch))
}
fn is_final_sigma(input: &[u16], index: usize) -> bool {
    if index == 0 || !cased(input[index - 1]) { return false; }
    index + 1 >= input.len() || !cased(input[index + 1])
}
/// None returns the original String identity; Some is its newly allocated value.
pub fn to_lower_case(input: &[u16], locale: &LocaleValue)
    -> Result<Option<Vec<u16>>, LowerError> {
    let language = locale.language().map_err(|error| match error {
        native_locale_client::FieldsError::Allocation => LowerError::Allocation,
        native_locale_client::FieldsError::OwnerProtocol =>
            LowerError::LocaleTag("Locale.getLanguage owner protocol failed".to_owned()),
    })?;
    if language == [b't' as u16, b'r' as u16]
        || language == [b'a' as u16, b'z' as u16]
        || language == [b'l' as u16, b't' as u16] {
        return fallback_case(input, locale, false);
    }
    let mut value: Option<Vec<u16>> = None;
    for (index, &ch) in input.iter().enumerate() {
        let new_ch = if ch == 0x0130 || (0xd800..=0xdbff).contains(&ch) {
            return fallback_case(input, locale, false);
        } else if ch == 0x03a3 && is_final_sigma(input, index) { 0x03c2 }
        else { lower_char(ch) };
        if ch != new_ch {
            if value.is_none() { value = Some(copy(input)?); }
            value.as_mut().expect("first changed character copied the original")[index] = new_ch;
        }
    }
    // Java returns new String(char[]) after the complete scan, not the mutable
    // temporary array. Preserve that second allocation and its failure order.
    value.as_deref().map(copy).transpose()
}

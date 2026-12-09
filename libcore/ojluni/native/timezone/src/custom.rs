// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NoImagePreloadHolder pattern, using the existing native ICU regex engine.
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::{ffi::c_void, ptr::NonNull};
use once_cell::sync::Lazy;
use crate::native_core_oj::native_time_zone::{Error, simple_time_zone::SimpleTimeZone};

extern "C" {
    fn native_icu_pattern_compile(text: *const u16, length: i32, flags: u32,
        code: *mut i32, offset: *mut i32) -> *mut c_void;
    fn native_icu_pattern_release(pattern: *mut c_void);
    fn native_icu_pattern_match(pattern: *const c_void, text: *const u16, length: i32,
        offsets: *mut i32, capacity: i32, code: *mut i32) -> i32;
}
struct Pattern(NonNull<c_void>);
// ICU RegexPattern is immutable; each match creates its own RegexMatcher and borrowed UText.
unsafe impl Send for Pattern {}
unsafe impl Sync for Pattern {}
impl Drop for Pattern {
    fn drop(&mut self) { unsafe { native_icu_pattern_release(self.0.as_ptr()); } }
}
static PATTERN: Lazy<Result<Pattern, Error>> = Lazy::new(|| {
    let text: Vec<u16> = r"^GMT[-+](\d{1,2})(:?(\d\d))?$".to_utf16_vec();
    let (mut code, mut offset) = (0, -1);
    let handle = unsafe { native_icu_pattern_compile(text.as_ptr(), text.len() as i32, 0,
        &mut code, &mut offset) };
    NonNull::new(handle).map(Pattern).ok_or_else(|| Error { initialization: None, code: -6,
        message: format!("TimeZone custom pattern: ICU error {code} at {offset}") })
});

pub(super) fn parse(id: &[u16]) -> Result<Option<SimpleTimeZone>, Error> {
    let pattern = PATTERN.as_ref().map_err(Clone::clone)?;
    let length = i32::try_from(id.len()).map_err(|_| Error { initialization: None, code: -5,
        message: "timezone ID exceeds Android string length".to_owned() })?;
    let mut groups = [-1_i32; 8];
    let mut code = 0;
    let result = unsafe { native_icu_pattern_match(pattern.0.as_ptr(), id.as_ptr(), length,
        groups.as_mut_ptr(), groups.len() as i32, &mut code) };
    if result == 0 { return Ok(None); }
    if result < 0 { return Err(Error { initialization: None, code: -6,
        message: format!("TimeZone custom matcher: ICU error {code}") }); }
    let number = |group: usize| -> Result<i32, Error> {
        let text = &id[groups[2 * group] as usize..groups[2 * group + 1] as usize];
        // ICU \d includes supplementary digits; original Integer.parseInt consumes UTF-16
        // chars, so such a matched group throws AssertionError, not GMT fallback.
        native_decimal_parse::i32_from_utf16(text).ok_or_else(|| Error { initialization: None, code: -7,
            message: format!("For input string: \"{}\"", String::from_utf16_lossy(text)) })
    };
    let hour = number(1)?;
    let minute = if groups[6] >= 0 { number(3)? } else { 0 };
    if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) { return Ok(None); }
    let sign = char::from_u32(u32::from(id[3])).expect("pattern sign");
    let raw = hour * 3_600_000 + minute * 60_000;
    Ok(Some(SimpleTimeZone::new(format!("GMT{sign}{hour:02}:{minute:02}"),
        if sign == '-' { -raw } else { raw })))
}

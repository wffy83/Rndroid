// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ULocale language-tag parsing, optional canonicalization and output.
//! ICU4C supplies parsing/alias data; Java's prefix-accepting entry is preserved.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::ffi::{c_char, c_void, CString};
extern "C" {
    fn native_icu_ulocale_language_tag_bridge(tag: *const c_char, canonical: bool,
        context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const c_char, usize)) -> i32;
}

pub(super) fn convert(tag: &[u16], canonical: bool) -> Result<Vec<u16>, i32> {
    // NUL is an invalid language-tag character, not a C-string terminator.
    // Replacing it with another invalid character preserves subtag rejection.
    let text = String::from_utf16_lossy(tag).replace('\0', "!");
    let text = CString::new(text).expect("language-tag NUL replaced before C boundary");
    // ABI-INTEROP: uloc_toLanguageTag
    unsafe extern "C" fn receive(context: *mut c_void, bytes: *const c_char, length: usize) {
        let bytes = if length == 0 { &[][..] } else { std::slice::from_raw_parts(bytes.cast::<u8>(), length) };
        let result = (|| {
            if !bytes.is_ascii() { return Err(5); }
            let mut value = Vec::new(); value.try_reserve_exact(length).map_err(|_| 7)?;
            value.extend(bytes.iter().map(|&c| u16::from(c)));
            Ok(value)
        })();
        *context.cast::<Option<Result<Vec<u16>, i32>>>() = Some(result);
    }
    let mut output = None;
    let status = unsafe { native_icu_ulocale_language_tag_bridge(text.as_ptr(), canonical,
        (&mut output as *mut Option<Result<Vec<u16>, i32>>).cast(), receive) };
    if status > 0 { return Err(status); }
    output.expect("successful ICU4C operation supplies one result")
}

#[cfg(test)]
mod tests {
    #[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use super::*;
    fn tag(input: &str, canonical: bool) -> String {
        String::from_utf16(&convert(&input.to_utf16_vec(), canonical).unwrap()).unwrap()
    }
    #[test]
    fn canonical_aliases_and_physical_keyboard_hints() {
        assert_eq!(tag("en-us", false), "en-US");
        assert_eq!(tag("sh", true), "sr-Latn");
        assert_eq!(tag("mo", true), "ro");
        assert_eq!(tag("iw-IL", true), "he-IL");
        assert_eq!(tag("en-US-u-ca-gregory", true), "en-US-u-ca-gregory");
    }
    #[test]
    fn original_prefix_parse_does_not_become_strict_cpp_parse() {
        assert_eq!(tag("en-US-!bad", false), "en-US");
        assert_eq!(tag("en!", false), "und");
        assert_eq!(tag("en\0-US", false), "und");
        assert_eq!(tag("en-US-\0", false), "en-US");
    }
}

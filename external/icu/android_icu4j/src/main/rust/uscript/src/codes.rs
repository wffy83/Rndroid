// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ICU4J UScript.getCodesFromLocale/findCodeFromLocale. Reuse ICU4C extraction,
//! aliases and likely-subtag data; adapt only the Locale overload's selection.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::ffi::{c_char, CString};

extern "C" {
    fn u_getPropertyValueEnum_72(property: i32, name: *const c_char) -> i32;
    fn uloc_getLanguage_72(locale: *const c_char, out: *mut c_char, capacity: i32, status: *mut i32) -> i32;
    fn uloc_getScript_72(locale: *const c_char, out: *mut c_char, capacity: i32, status: *mut i32) -> i32;
    fn uloc_addLikelySubtags_72(locale: *const c_char, out: *mut c_char, capacity: i32, status: *mut i32) -> i32;
}

fn ascii(value: &[u16]) -> Result<CString, i32> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(value.len() + 1).map_err(|_| 7)?;
    for &unit in value {
        if unit == 0 || unit > 127 { return Err(1); }
        bytes.push(unit as u8);
    }
    Ok(CString::new(bytes).expect("validated ICU invariant characters"))
}

pub(super) fn from_name(name: &[u16]) -> Result<i32, i32> {
    let name = match ascii(name) { Ok(name) => name, Err(1) => return Ok(-1), Err(error) => return Err(error) };
    Ok(unsafe { u_getPropertyValueEnum_72(0x100a, name.as_ptr()) })
}

fn array(codes: &[i32]) -> Result<Option<Vec<i32>>, i32> {
    let mut output = Vec::new();
    output.try_reserve_exact(codes.len()).map_err(|_| 7)?;
    output.extend_from_slice(codes);
    Ok(Some(output))
}

fn text(name: &CString, operation: unsafe extern "C" fn(*const c_char, *mut c_char, i32, *mut i32) -> i32)
    -> Result<CString, i32> {
    let mut output = Vec::new();
    output.try_reserve_exact(64).map_err(|_| 7)?;
    output.resize(64, 0u8);
    loop {
        let mut status = 0;
        let length = unsafe { operation(name.as_ptr(), output.as_mut_ptr().cast(), output.len() as i32, &mut status) };
        if status == 15 || status == -124 { // overflow or missing terminating NUL
            let capacity = usize::try_from(length).ok().and_then(|n| n.checked_add(1)).ok_or(7)?;
            output.try_reserve_exact(capacity.saturating_sub(output.len())).map_err(|_| 7)?;
            output.resize(capacity, 0);
            continue;
        }
        if status > 0 { return Err(status); }
        output.truncate(usize::try_from(length).map_err(|_| 5)?);
        return CString::new(output).map_err(|_| 1);
    }
}

fn selected(name: &CString) -> Result<Option<Vec<i32>>, i32> {
    let language = text(name, uloc_getLanguage_72)?;
    match language.as_bytes() {
        b"ja" => return array(&[22, 20, 17]), // Katakana, Hiragana, Han
        b"ko" => return array(&[18, 17]), // Hangul, Han
        _ => {},
    }
    let script = text(name, uloc_getScript_72)?;
    if language.as_bytes() == b"zh" && script.as_bytes() == b"Hant" {
        return array(&[17, 5]); // Han, Bopomofo
    }
    if !script.as_bytes().is_empty() {
        let code = unsafe { u_getPropertyValueEnum_72(0x100a, script.as_ptr()) };
        if code != -1 { return array(&[if code == 73 || code == 74 { 17 } else { code }]); }
    }
    Ok(None)
}

pub(super) fn from_locale(name: &[u16]) -> Result<Option<Vec<i32>>, i32> {
    let name = ascii(name)?;
    if let Some(codes) = selected(&name)? { return Ok(Some(codes)); }
    selected(&text(&name, uloc_addLikelySubtags_72)?)
}

#[cfg(test)]
mod tests {
    #[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use super::*;
    fn codes(locale: &str) -> Vec<i32> {
        from_locale(&locale.to_utf16_vec()).unwrap().unwrap_or_default()
    }
    #[test]
    fn original_multiscript_and_explicit_script_selection() {
        assert_eq!(codes("ja"), [22, 20, 17]);
        assert_eq!(codes("ko"), [18, 17]);
        assert_eq!(codes("zh_Hant"), [17, 5]);
        assert_eq!(codes("zh_Hans"), [17]);
        assert_eq!(codes("en_Hant"), [17]);
    }
    #[test]
    fn likely_subtags_use_the_same_locale_including_missing_language() {
        assert_eq!(codes("en"), [25]);
        assert_eq!(codes("sr"), [8]);
        assert_eq!(codes("zh_TW"), [17, 5]);
        assert_eq!(codes("_TW"), [17, 5]);
        assert_eq!(codes("sr_Latn"), [25]);
    }
    #[test]
    fn locale_language_is_not_a_script_alias() {
        assert_eq!(codes("yi"), [19]); // Yiddish is Hebrew, not the Yi script.
        assert_eq!(from_name(&"Yi".to_utf16_vec()), Ok(41));
        assert_eq!(from_name(&"not-a-script".to_utf16_vec()), Ok(-1));
        assert_eq!(from_name(&[b'L' as u16, 0]), Ok(-1));
    }
}

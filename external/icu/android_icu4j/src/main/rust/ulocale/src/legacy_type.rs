// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! Original ULocale.toLegacyType's stateless path. The shared ICU4C KeyTypeData owns
//! its initialization/data/table; this module owns only each returned string lease.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::{ffi::{CStr, CString}, ptr};

/// Same lookup for the selected Native path and the full Host/reference ULocale owner.
/// No default Locale, ULocale object, resource traversal or name cache is consulted here.
pub(super) unsafe fn lookup(key: *const u16, key_length: usize,
    value: *const u8, value_length: usize) -> Result<Option<Vec<u16>>, i32> {
    let value = std::str::from_utf8(std::slice::from_raw_parts(value, value_length))
        .expect("ULocale native UTF-8 input contract");
    extern "C" {
        fn native_icu_key_type_legacy_bridge(key: *const std::os::raw::c_char,
            value: *const std::os::raw::c_char, status: *mut i32) -> *const std::os::raw::c_char;
    }
    // KeyTypeData applies invariant ASCII lowercasing before lookup, including special types.
    let key = String::from_utf16_lossy(std::slice::from_raw_parts(key, key_length));
    let key = CString::new(key.to_ascii_lowercase());
    let input = CString::new(value.to_ascii_lowercase());
    let mut status = 0;
    let mapped = match (&key, &input) {
        (Ok(key), Ok(input)) =>
            native_icu_key_type_legacy_bridge(key.as_ptr(), input.as_ptr(), &mut status),
        _ => ptr::null(),
    };
    // A shared-table initialization/data error is not a lookup miss or lowercase fallback.
    if status > 0 { return Err(status); }
    if mapped.is_null() {
        return Ok(native_icu_locale_id::legacy_type_fallback(value));
    }
    // Special-type results can borrow `input`; copy while both CString arguments are live.
    Ok(Some(CStr::from_ptr(mapped).to_str().expect("ICU invariant mapping")
        .to_utf16_vec()))
}

#[cfg(native_icu_ulocale_legacy_only)]
pub(super) mod selected {
    use super::*;
    use native_icu_ulocale_abi::{Span, View};
    use std::ffi::c_void;

    struct Outcome {
        mapping: Option<Vec<u16>>,
        status: i32,
    }

    pub(crate) unsafe fn legacy_type(key: *const u16, key_length: usize,
        value: *const u8, value_length: usize) -> *mut c_void {
        let result = match lookup(key, key_length, value, value_length) {
            Ok(mapping) => Outcome { mapping, status: 0 },
            Err(status) => Outcome { mapping: None, status },
        };
        Box::into_raw(Box::new(result)).cast()
    }

    pub(crate) unsafe fn view(result: *const c_void, output: *mut View) {
        let result = &*result.cast::<Outcome>();
        let empty = Span { data: [].as_ptr(), length: 0 };
        *output = View {
            code: if result.status > 0 { 5 } else { 0 },
            detail: result.status,
            owner_code: 0,
            source: ptr::null(),
            name: if result.status > 0 { empty } else { result.mapping.as_ref().map_or(
                Span { data: ptr::null(), length: 0 },
                |value| Span { data: value.as_ptr(), length: value.len() }) },
            language: empty,
            script: empty,
            region: empty,
        };
    }

    pub(crate) unsafe fn release_result(result: *mut c_void) -> bool {
        // This path has no resource/cleaner chain. Its borrowed View must not be released
        // separately; consuming the sole Outcome drops the owned text exactly once.
        drop(Box::from_raw(result.cast::<Outcome>()));
        true
    }
}

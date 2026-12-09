// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! libcore.icu.ICU.convertToTzId. ULocale owns the lookup and its original failures.
use native_icu_ulocale_abi as ulocale;
use std::{ffi::c_void, mem::MaybeUninit};
/// Returns the original ULocale result; found excludes the lowercase-input fallback.
/// The caller drains/releases that result through ULocale, even when found is false.
/// # Safety
/// input is readable canonical ASCII from Locale.getUnicodeLocaleType; found is writable.
#[no_mangle]
#[cfg(not(native_framework_libcore))]
pub unsafe extern "C" fn native_libcore_icu_convert_to_tz_id(
    input: *const u8,
    length: usize,
    found: *mut bool,
) -> *mut c_void {
    let (result, matched) = convert_to_tz_id(std::slice::from_raw_parts(input, length));
    *found = matched;
    result
}

/// Returns the original ULocale lease, even on an unsuccessful lookup.
pub(crate) fn convert_to_tz_id(input: &[u8]) -> (*mut c_void, bool) {
    let key = [116u16, 122];
    let result = unsafe {
        ulocale::native_icu_ulocale_legacy_type(key.as_ptr(), key.len(), input.as_ptr(), input.len())
    };
    let mut view = MaybeUninit::uninit();
    let view = unsafe {
        ulocale::native_icu_ulocale_view(result, view.as_mut_ptr());
        view.assume_init()
    };
    let found = if view.code == 0 && !view.name.data.is_null() {
        // Both the original input and this result-backed span remain borrowed here. The
        // original lowercase comparison excludes a fallback without changing its lease.
        let name = unsafe { std::slice::from_raw_parts(view.name.data, view.name.length) };
        !name.iter().copied().eq(input.iter().map(|c| u16::from(c.to_ascii_lowercase())))
    } else {
        false
    };
    (result, found)
}

// Copyright (C) 2026 Unicode, Inc. and others.
// SPDX-License-Identifier: Unicode-DFS-2016
//! ICU4C algorithm-only reuse for java.text's default formatter. All defaults,
//! constructor/state decisions and shared caches remain in their Java owners.
use native_icu_number_format_owner::formatter::JavaIntegerFormat;
use native_icu_ulocale_owner::{date_resource_locale, DateLocaleError};
use std::{ffi::{c_char, c_void, CString}, ptr};

extern "C" {
    fn udat_open_72(time_style: i32, date_style: i32, locale: *const c_char,
        zone: *const u16, zone_len: i32, pattern: *const u16, pattern_len: i32,
        status: *mut i32) -> *mut c_void;
    fn udat_adoptNumberFormat_72(format: *mut c_void, number: *mut c_void);
    fn udat_setSymbols_72(format: *mut c_void, kind: i32, index: i32,
        text: *const u16, length: i32, status: *mut i32);
    fn udat_formatCalendarForFields_72(format: *const c_void, calendar: *mut c_void,
        output: *mut u16, capacity: i32, position: *mut c_void, status: *mut i32) -> i32;
    fn udat_close_72(format: *mut c_void);
    fn ucal_open_72(zone: *const u16, length: i32, locale: *const c_char,
        kind: i32, status: *mut i32) -> *mut c_void;
    fn ucal_setAttribute_72(calendar: *mut c_void, attribute: i32, value: i32);
    fn ucal_setMillis_72(calendar: *mut c_void, millis: f64, status: *mut i32);
    fn ucal_setTimeZone_72(calendar: *mut c_void, zone: *const u16, length: i32, status: *mut i32);
    fn ucal_close_72(calendar: *mut c_void);
    fn unum_clone_72(format: *const c_void, status: *mut i32) -> *mut c_void;
    fn unum_close_72(format: *mut c_void);
    fn uloc_setKeywordValue_72(key: *const c_char, value: *const c_char,
        locale: *mut c_char, capacity: i32, status: *mut i32) -> i32;
}
struct Engine(*mut c_void);
impl Drop for Engine {
    fn drop(&mut self) { if !self.0.is_null() { unsafe { udat_close_72(self.0); } } }
}
struct CalendarEngine(*mut c_void);
impl Drop for CalendarEngine {
    fn drop(&mut self) { if !self.0.is_null() { unsafe { ucal_close_72(self.0); } } }
}
struct NumberEngine(*mut c_void);
impl Drop for NumberEngine {
    fn drop(&mut self) { if !self.0.is_null() { unsafe { unum_close_72(self.0); } } }
}
fn length(value: usize) -> Result<i32, DateLocaleError> {
    i32::try_from(value).map_err(|_| DateLocaleError::icu(7, &[]))
}

/// An algorithm instance, not a default/cache authority or public ICU formatter SDK.
pub struct JavaTextDateFormat { engine: Engine, calendar: CalendarEngine }
impl JavaTextDateFormat {
    /// Update only this private algorithm instance after java.text's original Calendar
    /// receives setTimeZone. This is neither an Android default nor another zone cache.
    pub fn set_time_zone(&mut self, zone: &[u16]) -> Result<(), DateLocaleError> {
        let mut status = 0;
        unsafe { ucal_setTimeZone_72(self.calendar.0, zone.as_ptr(), length(zone.len())?, &mut status); }
        if status > 0 { Err(DateLocaleError::icu(status, &[])) } else { Ok(()) }
    }
    /// Borrows actual libcore constructor outputs. The extra algorithm number
    /// clone is checked before adoption; no borrowed owner pointer escapes.
    /// Explicit Gregorian/time-zone inputs avoid all ICU global defaults.
    pub fn from_java_inputs(name: &[u16], zone: &[u16], week: [i32; 2], pattern: &[u16],
        symbols: &[Vec<Vec<u16>>], integer: &JavaIntegerFormat) -> Result<Self, DateLocaleError> {
        let resource = date_resource_locale(name)?;
        let name8 = CString::new(String::from_utf16_lossy(&resource))
            .map_err(|_| DateLocaleError::icu(-1, name))?;
        // Java-text supports Gregorian only. Force that one algorithm choice
        // in the locale too, so format(Calendar, status) never clones/converts
        // a Buddhist/other private ICU Calendar behind an unchecked void API.
        let capacity = name8.as_bytes_with_nul().len().checked_add(32)
            .ok_or_else(|| DateLocaleError::icu(7, name))?;
        let mut locale = Vec::new();
        locale.try_reserve_exact(capacity).map_err(|_| DateLocaleError::icu(7, name))?;
        locale.extend_from_slice(name8.as_bytes_with_nul());
        locale.resize(capacity, 0);
        let mut status = 0;
        unsafe { uloc_setKeywordValue_72(b"calendar\0".as_ptr().cast(),
            b"gregorian\0".as_ptr().cast(), locale.as_mut_ptr().cast(),
            length(capacity)?, &mut status); }
        if status > 0 { return Err(DateLocaleError::icu(status, name)); }
        let calendar = CalendarEngine(unsafe { ucal_open_72(zone.as_ptr(), length(zone.len())?,
            locale.as_ptr().cast(), 1, &mut status) }); // UCAL_GREGORIAN
        if status > 0 || calendar.0.is_null() {
            return Err(DateLocaleError::icu(if status > 0 { status } else { -1 }, name));
        }
        unsafe {
            ucal_setAttribute_72(calendar.0, 1, week[0]);
            ucal_setAttribute_72(calendar.0, 2, week[1]);
        }
        let engine = Engine(unsafe { udat_open_72(-2, -2, locale.as_ptr().cast(), zone.as_ptr(),
            length(zone.len())?, pattern.as_ptr(), length(pattern.len())?, &mut status) });
        if status > 0 || engine.0.is_null() {
            return Err(DateLocaleError::icu(if status > 0 { status } else { -1 }, name));
        }
        let mut number = NumberEngine(integer.with_icu_format(|number| unsafe {
            unum_clone_72(number, &mut status)
        }));
        if status > 0 || number.0.is_null() {
            return Err(DateLocaleError::icu(if status > 0 { status } else { -1 }, name));
        }
        unsafe { udat_adoptNumberFormat_72(engine.0, number.0); }
        number.0 = ptr::null_mut();
        const SYMBOL_TYPES: [i32; 14] = [1, 2, 8, 3, 4, 9, 10, 11, 12, 13, 14, 15, 5, 0];
        for (strings, kind) in symbols.iter().zip(SYMBOL_TYPES) {
            for (index, text) in strings.iter().enumerate() {
                unsafe { udat_setSymbols_72(engine.0, kind, length(index)?,
                    text.as_ptr(), length(text.len())?, &mut status); }
                if status > 0 { return Err(DateLocaleError::icu(status, name)); }
            }
        }
        Ok(Self { engine, calendar })
    }

    /// Format using the supplied original Date millis and retained constructor inputs.
    pub fn format(&mut self, millis: i64) -> Result<Vec<u16>, DateLocaleError> {
        let mut status = 0;
        unsafe { ucal_setMillis_72(self.calendar.0, millis as f64, &mut status); }
        if status > 0 { return Err(DateLocaleError::icu(status, &[])); }
        // The status-preserving Calendar overload avoids DateFormat::format(UDate)'s
        // unchecked Calendar clone and hidden local UErrorCode in ICU's legacy API.
        let needed = unsafe { udat_formatCalendarForFields_72(self.engine.0, self.calendar.0, ptr::null_mut(),
            0, ptr::null_mut(), &mut status) };
        if status > 0 && status != 15 { return Err(DateLocaleError::icu(status, &[])); }
        let capacity = usize::try_from(needed).map_err(|_| DateLocaleError::icu(-1, &[]))?
            .checked_add(1).ok_or_else(|| DateLocaleError::icu(7, &[]))?;
        let mut output = Vec::new();
        output.try_reserve_exact(capacity).map_err(|_| DateLocaleError::icu(7, &[]))?;
        output.resize(capacity, 0);
        status = 0;
        let count = unsafe { udat_formatCalendarForFields_72(self.engine.0, self.calendar.0, output.as_mut_ptr(),
            length(capacity)?, ptr::null_mut(), &mut status) };
        if status > 0 { return Err(DateLocaleError::icu(status, &[])); }
        let count = usize::try_from(count).map_err(|_| DateLocaleError::icu(-1, &[]))?;
        if count > output.len() { return Err(DateLocaleError::icu(-1, &[])); }
        output.truncate(count);
        Ok(output)
    }
}

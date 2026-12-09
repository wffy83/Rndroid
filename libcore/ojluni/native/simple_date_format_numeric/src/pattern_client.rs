// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK for the original CoreOj SimpleDateFormat pattern instance.
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use native_time_zone_client::TimeZone;
use std::{ffi::c_void, ptr::NonNull};

extern "C" {
    fn native_simple_date_format_short_date_time_new(output: *mut *mut c_void) -> *mut c_void;
    fn native_simple_date_format_pattern_new(pattern: *const u16, length: usize, present: bool,
        default_locale: bool, locale: *const c_void, output: *mut *mut c_void) -> *mut c_void;
    fn native_simple_date_format_pattern_set_zone(object: *mut c_void, zone: *const c_void) -> *mut c_void;
    fn native_simple_date_format_pattern_format(object: *mut c_void, millis: i64,
        receiver: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
        context: *mut c_void) -> *mut c_void;
    fn native_simple_date_format_pattern_release(object: *mut c_void);
}
/// One original mutable formatter; exclusive SDK borrows prevent concurrent mutation.
pub struct SimpleDateFormat(NonNull<c_void>);
// SAFETY: these constructors transfer unique ownership of a CoreOj Box<PatternFormat>.
// It retains owned Calendar/symbol/number inputs and private ICU heap engines, not
// thread-affine APP/Looper data or borrowed constructor pointers. The owner supports
// serial use/final destruction on a later thread. All mutation requires &mut self,
// there is no Clone/raw escape, and Drop cannot overlap a borrow. Do NOT add Sync:
// FileLog's existing Mutex supplies the exclusive access when its static is shared.
unsafe impl Send for SimpleDateFormat {}
impl SimpleDateFormat {
    /// Original DateFormat.getDateTimeInstance(SHORT,SHORT), with FORMAT captured
    /// by the shared factory and its original MissingResourceException fallback.
    pub fn short_date_time() -> Result<Self, CallbackFailure> {
        let mut value=std::ptr::null_mut();
        let original=unsafe{native_simple_date_format_short_date_time_new(&mut value)};
        if !original.is_null(){return Err(unsafe{CallbackFailure::from_owned_handle(original)});}
        Ok(Self(NonNull::new(value).expect("original successful SimpleDateFormat")))
    }
    fn construct(pattern: Option<&[u16]>, locale: Option<&LocaleValue>) -> Result<Self, CallbackFailure> {
        let mut value = std::ptr::null_mut();
        let original = unsafe { native_simple_date_format_pattern_new(
            pattern.map_or(std::ptr::null(), |v| v.as_ptr()), pattern.map_or(0, |v| v.len()),
            pattern.is_some(), locale.is_none(), locale.map_or(std::ptr::null(), LocaleValue::as_raw), &mut value) };
        if !original.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(original) }); }
        Ok(Self(NonNull::new(value).expect("original successful SimpleDateFormat")))
    }
    /// Original String constructor with the shared FORMAT default selected at that point.
    pub fn new(pattern: Option<&[u16]>) -> Result<Self, CallbackFailure> { Self::construct(pattern, None) }
    /// Original explicit-locale constructor. The caller already evaluated this actual Locale.
    pub fn with_locale(pattern: Option<&[u16]>, locale: &LocaleValue) -> Result<Self, CallbackFailure> {
        Self::construct(pattern, Some(locale))
    }
    /// Original setTimeZone on the same formatter and same original TimeZone allocation.
    pub fn set_time_zone(&mut self, zone: &TimeZone) -> Result<(), CallbackFailure> {
        let original = unsafe { native_simple_date_format_pattern_set_zone(self.0.as_ptr(), zone.as_raw()) };
        if original.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
    }
    /// Original DateFormat.format(Date), with its actual millis and UTF-16 result.
    pub fn format(&mut self, millis: i64) -> Result<Vec<u16>, CallbackFailure> {
        // API: M:java.text.DateFormat#format(java.util.Date)
        unsafe extern "C" fn receive(context: *mut c_void, text: *const u16, length: usize) -> bool {
            let value = &mut *context.cast::<Vec<u16>>();
            if value.try_reserve(length).is_err() { return false; }
            if length != 0 { value.extend_from_slice(std::slice::from_raw_parts(text, length)); }
            true
        }
        let mut text = Vec::new();
        let original = unsafe { native_simple_date_format_pattern_format(self.0.as_ptr(), millis,
            receive, (&mut text as *mut Vec<u16>).cast()) };
        if original.is_null() { Ok(text) } else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
    }
}
impl Drop for SimpleDateFormat {
    fn drop(&mut self) { unsafe { native_simple_date_format_pattern_release(self.0.as_ptr()); } }
}

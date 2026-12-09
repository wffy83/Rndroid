// Copyright (C) 2026 Unicode, Inc. and others.
// SPDX-License-Identifier: Unicode-DFS-2016
//! android.icu formatting client on the shared I18n owner.
use native_handler_failure_client::CallbackFailure;
use native_icu_simple_date_format_abi::Outcome;
use native_locale_client::LocaleValue;
use std::{ffi::c_void, ptr::NonNull};
extern "C" {
    fn native_icu_simple_date_format_sdk_new(pattern: *const u16,
        pattern_len: usize, locale: *const c_void) -> Outcome;
    fn native_icu_simple_date_format_sdk_format(object: *const c_void,
        millis: i64, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool) -> i32;
    fn native_icu_date_format_sdk_from_skeleton(
        skeleton: *const u16, length: usize, locale: *const c_void,
    ) -> Outcome;
    fn native_icu_date_format_sdk_capitalize_sentence(object: *const c_void) -> i32;
}
/// The original constructor-issued I18n formatter.
pub struct SimpleDateFormat { object: NonNull<c_void>, release: unsafe extern "C" fn(*const c_void) }
// Formatting and context updates are serialized by the same owner.
unsafe impl Send for SimpleDateFormat {}
unsafe impl Sync for SimpleDateFormat {}
impl SimpleDateFormat {
    /// Original pattern/Locale constructor used by the real Eulogizer static field.
    pub fn new(pattern: &[u16], locale: &LocaleValue) -> Result<Self, CallbackFailure> {
        Self::adopt(unsafe { native_icu_simple_date_format_sdk_new(pattern.as_ptr(), pattern.len(), locale.as_raw()) })
    }

    /// The original skeleton query and resulting locale-selected formatter.
    pub fn for_skeleton(skeleton: &[u16], locale: &LocaleValue) -> Result<Self, CallbackFailure> {
        Self::adopt(unsafe {
            native_icu_date_format_sdk_from_skeleton(skeleton.as_ptr(), skeleton.len(), locale.as_raw())
        })
    }

    /// Selects the capitalization context used for the lock screen date.
    pub fn capitalize_sentence(&self) -> Result<(), CallbackFailure> {
        let status = unsafe { native_icu_date_format_sdk_capitalize_sentence(self.object.as_ptr()) };
        if status == 0 { Ok(()) } else {
            Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                format!("ICU setContext failed ({status})"))))
        }
    }

    fn adopt(outcome: Outcome) -> Result<Self, CallbackFailure> {
        if !outcome.failure.as_ptr().is_null() {
            let failure = outcome.failure;
            let code = outcome.code;
            if !outcome.readout.context.is_null() {
                let owner = Box::into_raw(Box::new(failure));
                return Err(unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                    error: native_thread_abi::Failure { payload: owner.cast(), destroy: Some(release_failure), describe: None },
                    thread_death: outcome.readout.operations.thread_death,
                    print_stack: outcome.readout.operations.print_stack, readout: outcome.readout }) });
            }
            return Err(CallbackFailure::new(NativeFailure { _owner: failure, code }));
        }
        let object = NonNull::new(outcome.object.cast_mut()).ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData, "ICU constructor returned no object/error")))?;
        Ok(Self { object, release: outcome.release })
    }

    /// Original DateFormat.format(Date) over this same formatter.
    pub fn format(&self, millis: i64) -> Result<Vec<u16>, CallbackFailure> {
        // API: M:android.icu.text.DateFormat#format(java.util.Date)
        unsafe extern "C" fn text(context: *mut c_void, value: *const u16, length: usize) -> bool {
            let output = &mut *context.cast::<Vec<u16>>();
            if output.try_reserve_exact(length).is_err() { return false; }
            output.extend_from_slice(std::slice::from_raw_parts(value, length));
            true
        }
        let mut value = Vec::new();
        let status = unsafe { native_icu_simple_date_format_sdk_format(self.object.as_ptr(), millis,
            (&mut value as *mut Vec<u16>).cast(), text) };
        if status == 0 { Ok(value) } else {
            Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                format!("ICU format failed ({status})"))))
        }
    }
}
// API: C:android.icu.text.SimpleDateFormat#<init>(String,java.util.Locale)
unsafe extern "C" fn release_failure(data: *mut c_void) {
    drop(Box::from_raw(data.cast::<native_application_abi::SharedReference>()));
}
struct NativeFailure { _owner: native_application_abi::SharedReference, code: i32 }
impl std::fmt::Debug for NativeFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Display::fmt(self, out) }
}
impl std::fmt::Display for NativeFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Native ICU SimpleDateFormat selected-constructor condition {} without Throwable readout", self.code)
    }
}
impl std::error::Error for NativeFailure {}
impl Drop for SimpleDateFormat {
    fn drop(&mut self) { unsafe { (self.release)(self.object.as_ptr()); } }
}

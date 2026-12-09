// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected ICU4J WORD iterator construction over Android's same ICU4C break
//! rules/data. No Rust word engine, copied ICU data or ICU global default.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_failure_client::CallbackFailure;
use std::{ffi::{c_char, c_void, CString}, ptr::NonNull};
extern "C" {
    fn ubrk_open_72(kind: i32, locale: *const c_char, text: *const u16, length: i32,
        status: *mut i32) -> *mut c_void;
    fn ubrk_close_72(peer: *mut c_void);
    fn ubrk_preceding_72(peer: *mut c_void, offset: i32) -> i32;
    fn ubrk_following_72(peer: *mut c_void, offset: i32) -> i32;
}
pub struct BreakIterator {
    peer: NonNull<c_void>,
    // ICU borrows the UTF-16 allocation until the peer is closed.
    _text: Vec<u16>,
}
unsafe impl Send for BreakIterator {}
impl Drop for BreakIterator { fn drop(&mut self) { unsafe { ubrk_close_72(self.peer.as_ptr()); } } }
#[derive(Debug)] struct Failure(i32);
impl std::fmt::Display for Failure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "shared ICU word iterator UErrorCode {}", self.0)
    }
}
impl std::error::Error for Failure {}
impl BreakIterator {
    pub fn word(locale: Option<&native_locale_client::LocaleValue>) -> Result<Self, CallbackFailure> {
        Self::word_with_text(locale, Vec::new())
    }

    /// Constructs a word iterator over the supplied original UTF-16 window.
    /// The owned text remains at a stable address for the lifetime of the ICU peer.
    pub fn word_with_text(locale: Option<&native_locale_client::LocaleValue>, text: Vec<u16>)
        -> Result<Self, CallbackFailure> {
        let locale = locale.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
            &"Specified locale is null".to_utf16_vec())))?;
        let name = native_icu_ulocale_owner::date_locale_name(locale).map_err(|mut error| {
            if let Some(readout) = error.exception_readout() { if let Some(original) = error.take_original_failure() {
                return unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                    error: native_thread_abi::Failure { payload: original.payload, destroy: original.destroy,
                        describe: original.describe }, thread_death: readout.operations.thread_death,
                    print_stack: readout.operations.print_stack, readout }) };
            } }
            CallbackFailure::new(Failure(error.code))
        })?;
        // ICU4J's WORD resource uses LOCALE_ROOT, with no lb/lw/ss keyword
        // selector. Supply the explicit same ULocale base, never nullptr/default.
        let name = native_icu_locale_id::base_name(&name);
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(name.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for unit in name {
            if unit == 0 || unit > 127 { return Err(CallbackFailure::new(Failure(1))); }
            bytes.push(unit as u8);
        }
        let name = CString::new(bytes).expect("validated original ULocale ASCII name");
        let mut status = 0;
        let length = i32::try_from(text.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let data = if text.is_empty() { std::ptr::null() } else { text.as_ptr() };
        let peer = NonNull::new(unsafe { ubrk_open_72(1, name.as_ptr(), data, length, &mut status) })
            .map(|peer| Self { peer, _text: text });
        if status > 0 {
            drop(peer);
            return Err(if status == 7 { native_throwable_sdk::out_of_memory_failure() }
                else { CallbackFailure::new(Failure(status)) });
        }
        peer.ok_or_else(native_throwable_sdk::out_of_memory_failure)
    }

    /// Original BreakIterator.preceding, returning -1 at DONE.
    pub fn preceding(&mut self, offset: i32) -> i32 {
        unsafe { ubrk_preceding_72(self.peer.as_ptr(), offset) }
    }

    /// Original BreakIterator.following, returning -1 at DONE.
    pub fn following(&mut self, offset: i32) -> i32 {
        unsafe { ubrk_following_72(self.peer.as_ptr(), offset) }
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Formatter(Locale)'s reached integer constructor/printing path. No default or data cache here.
use crate::native_decimal_format_data_abi as data;
use native_locale_client::{DefaultError, LocaleValue};
use std::{ffi::c_void, mem::MaybeUninit, ptr};

/// Original failure metadata, retained by the enclosing outcome rather than converted to text.
#[derive(Debug)]
pub enum LocaleIntegerError {
    /// LocaleData's original default/mapping failure boundary.
    Locale(DefaultError),
    /// Borrowed original DecimalFormatData result; valid while the outcome remains owned.
    Data {
        /// Original DecimalFormatData outcome category.
        code: i32,
        /// Original nested owner/status detail.
        detail: i32,
        /// Original borrowed error result, protected by this Formatter outcome.
        source: *const c_void,
    },
    /// Existing Formatter parse, argument or explicitly unimplemented conversion branch.
    Format(super::Error),
}

/// Owned operation with the original explicit ICU error/cleanup protocol. There is deliberately
/// no automatic fallible cleanup in Drop: a Cleaner failure must be handled before the next step.
/// Callers must drain errors/cleanup and call release, on success as well as failure.
#[must_use = "drain original ICU errors/cleanup and release the Formatter outcome"]
pub struct LocaleIntegerOutcome {
    result: Result<Vec<u16>, LocaleIntegerError>,
    data: *mut c_void,
}
impl LocaleIntegerOutcome {
    /// Formatted text or a borrowed failure; no output is exposed after construction failure.
    pub fn result(&self) -> Result<&[u16], &LocaleIntegerError> {
        self.result.as_deref()
    }
    /// Borrows the original producer's readout, while its constructor outcome is owned.
    pub fn exception_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        match &self.result {
            Err(LocaleIntegerError::Locale(error)) => error.exception_readout(),
            Err(LocaleIntegerError::Data { code: 100, .. }) if !self.data.is_null() => {
                let mut view = MaybeUninit::uninit();
                unsafe { data::native_decimal_format_data_view(self.data, view.as_mut_ptr()); }
                let view = unsafe { view.assume_init() };
                if view.code != 100 { return None; }
                unsafe { view.source.cast::<native_block_guard_abi::Failure>().as_ref()
                    .and_then(|original| original.readout
                        .cast::<native_throwable_print_abi::BorrowedException>().as_ref().copied()) }
            }
            _ => None,
        }
    }
    /// Moves the declared original guard once, before releasing its same data outcome.
    pub fn take_original_failure(&mut self) -> Option<native_block_guard_abi::Failure> {
        match &mut self.result {
            Err(LocaleIntegerError::Locale(error)) => error.take_original_failure(),
            Err(LocaleIntegerError::Data { code: 100, .. }) if !self.data.is_null() => unsafe {
                let original = data::native_decimal_format_data_take_error(self.data)
                    .cast::<native_block_guard_abi::Failure>();
                if original.is_null() { None } else { Some(ptr::read(original)) }
            },
            _ => None,
        }
    }
    /// Transfer the original ICUBinary error, if present, to its original error consumer.
    /// # Safety
    /// The caller must complete the ICUBinary error protocol on the transferred non-null result.
    pub unsafe fn take_data_error(&mut self) -> *mut c_void {
        if self.data.is_null() { ptr::null_mut() }
        else { data::native_decimal_format_data_take_error(self.data) }
    }
    /// Execute one original cleanup step. A true return may carry no failure; keep draining.
    /// # Safety
    /// Handle any returned original failure before requesting another step, without discarding it.
    pub unsafe fn cleanup_next(&mut self, failure: &mut data::Failure) -> bool {
        !self.data.is_null() && data::native_decimal_format_data_cleanup_next(self.data, failure)
    }
    /// Consume the outcome only if all original errors/cleanup are drained; otherwise return it.
    pub fn release(self) -> Result<(), Self> {
        if self.data.is_null() || unsafe { data::native_decimal_format_data_release(self.data) } {
            Ok(())
        } else { Err(self) }
    }
}

/// Original Formatter(locale) followed by format with that same locale, for Integer d/s/%/n.
/// Locale selection is the caller's original responsibility. Non-US grouped decimal printing
/// is outside this reached DateFormat path and remains an explicit diagnostic, never ASCII output.
pub fn format_locale_integers(locale: Option<&LocaleValue>, format: &[u16],
    arguments: &[Option<i32>]) -> LocaleIntegerOutcome {
    let mut outcome = LocaleIntegerOutcome { result: Ok(Vec::new()), data: ptr::null_mut() };
    outcome.result = (|| {
        let us = locale.map_or(true, |locale| *locale == LocaleValue::us());
        // Formatter's constructor reads zero before parse(), even for empty formats/null args.
        let zero = if us { 48 } else {
            let mapped = crate::native_locale_data_client::map_invalid_and_null(locale)
                .map_err(LocaleIntegerError::Locale)?;
            outcome.data = unsafe { data::native_decimal_format_data_get(mapped.as_raw()) };
            let mut view = MaybeUninit::uninit();
            unsafe { data::native_decimal_format_data_view(outcome.data, view.as_mut_ptr()); }
            let view = unsafe { view.assume_init() };
            if view.code != 0 {
                return Err(LocaleIntegerError::Data {
                    code: view.code, detail: view.detail, source: view.source });
            }
            view.characters[0]
        };
        let args: Vec<_> = arguments.iter().copied().map(super::Argument::Integer).collect();
        super::format_arguments(format, &args, zero, us).map_err(LocaleIntegerError::Format)
    })();
    outcome
}

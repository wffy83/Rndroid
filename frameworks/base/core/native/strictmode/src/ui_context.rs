// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! Original StrictMode.assertUiContext; Context callbacks never copy policy or own reporting.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_strictmode_vm_abi::UiContext;
use std::ffi::c_void;

unsafe extern "C" fn append(output: *mut c_void, units: *const u16, length: usize) {
    if length != 0 {
        (*output.cast::<Vec<u16>>()).extend_from_slice(std::slice::from_raw_parts(units, length));
    }
}

unsafe fn check(context: &UiContext, method: &str) -> Result<(), CallbackFailure> {
    if !super::NativeStrictMode::vm_incorrect_context_use_enabled()
        || (context.is_ui_context)(context.context) {
        return Ok(());
    }
    let mut error_message: Vec<u16> = format!(
        "Tried to access UI related API:{method} from a non-UI Context:")
        .to_utf16_vec();
    let failure = (context.describe)(context.context,
        (&mut error_message as *mut Vec<u16>).cast(), append);
    if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
    let message = format!("{method} should be accessed from Activity or other UI Contexts. \
        Use an Activity or a Context created with Context#createWindowContext(int, Bundle), \
        which are adjusted to the configuration and visual bounds of an area on screen.");
    report(error_message, message)
}

fn report(mut error_message: Vec<u16>, message: String) -> Result<(), CallbackFailure> {
    let (origin, cause) = super::exception::ui_context_cause(&error_message)
        .map_err(CallbackFailure::new)?;
    super::vm::report_incorrect_context_use(message.clone(), origin, cause.clone())
        .map_err(CallbackFailure::new)?;
    // Report first; fatal/failed reporting never reaches Log.e. The same IllegalAccessException
    // stays alive across original Log.printlns and its complete cause-printing operation.
    error_message.push(u16::from(b' '));
    error_message.extend(message.encode_utf16());
    // SAFETY: The same owned cause remains live through its borrowed printer callback.
    unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
        &"StrictMode".to_utf16_vec(), &error_message, cause.readout()) }
        .map_err(|failure| crate::native_log_wtf::LogPrintFailure::from(failure).into_callback_failure())?;
    Ok(())
}

impl super::NativeStrictMode {
    /// Original configuration-context assertion. Both actual Context reads are lazy: policy
    /// first, then isConfigurationContext; Object.toString is evaluated only on the bad branch.
    /// No UiContext ABI field is repurposed, and reporting precedes the original Log.e.
    pub fn assert_configuration_context(
        method: &str,
        is_configuration_context: impl FnOnce() -> Result<bool, CallbackFailure>,
        describe_context: impl FnOnce() -> Result<Vec<u16>, CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        if !Self::vm_incorrect_context_use_enabled() || is_configuration_context()? {
            return Ok(());
        }
        let mut error_message: Vec<u16> = format!(
            "Tried to access the API:{method} which needs to have proper configuration from a non-UI Context:")
            .to_utf16_vec();
        error_message.extend(describe_context()?);
        let message = format!("The API:{method} needs a proper configuration. \
            Use UI contexts such as an activity or a context created \
            via createWindowContext(Display, int, Bundle) or  \
            createConfigurationContext(Configuration) with a proper configuration.");
        report(error_message, message)
    }
}

pub(super) unsafe extern "C" fn assert_ui_context(context: *const UiContext,
    method: *const u8, length: usize) -> *mut c_void {
    // Only framework-owned method-name literals cross this private process-local ABI.
    let method = std::str::from_utf8_unchecked(std::slice::from_raw_parts(method, length));
    match check(&*context, method) {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}

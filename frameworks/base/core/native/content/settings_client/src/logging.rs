// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shared Settings logging path; retains the original provider Throwable printer.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_content_runtime::ContentError;

pub(crate) fn failed_operation(message: String, error: ContentError) -> Result<(), ContentError> {
    if matches!(error, ContentError::ProviderDead) {
        crate::native_log_output::warning(crate::native_log_output::MAIN, "Settings", &format!("{message}: {error}"));
        return Ok(());
    }
    let failure = error.into_callback_failure();
    let Some(original) = failure.uncaught() else { return Err(ContentError::Original(failure)); };
    let result = if original.readout.context.is_null() || original.print_stack.is_none() {
        Err(ContentError::Original(failure))
    } else {
        unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
            &"Settings".to_utf16_vec(),
            &message.to_utf16_vec(), original.readout) }
            .map(|_| ()).map_err(|error| ContentError::Original(
                native_handler_runtime::CallbackFailure::new(crate::native_log_wtf::LogPrintFailure::from(error))))
    };
    unsafe { original.error.destroy.expect("original provider failure release")(original.error.payload); }
    result
}

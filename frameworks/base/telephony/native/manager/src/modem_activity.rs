// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TelephonyManager.requestModemActivityInfo for the original Runnable::run consumer.
//! The unavailable-phone path is complete here; a present phone still requires the original
//! ResultReceiver/Bundle/ModemActivityInfo transaction and is never treated as unavailable.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;

/// Original nested ModemActivityInfoException's observable code and overridden toString.
/// This reached consumer logs toString and completes its future with null; it does not expose
/// a substitute Binder exception or manufacture successful ModemActivityInfo data.
#[derive(Debug)]
pub struct ModemActivityInfoException {
    code: i32,
}

impl ModemActivityInfoException {
    /// Original getErrorCode.
    pub fn error_code(&self) -> i32 {
        self.code
    }
}
impl std::fmt::Display for ModemActivityInfoException {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(match self.code {
            0 => "ERROR_UNKNOWN",
            1 => "ERROR_PHONE_NOT_AVAILABLE",
            2 => "ERROR_INVALID_INFO_RECEIVED",
            3 => "ERROR_MODEM_RESPONSE_ERROR",
            _ => "UNDEFINED",
        })
    }
}
impl std::error::Error for ModemActivityInfoException {}

/// Keep unfinished implementation separate from the original phone or callback exception.
#[derive(Debug)]
pub enum ModemActivityRequestError {
    /// A real failure during the shared phone lookup, not evidence that phone is absent.
    Phone(binder::Status),
    /// The original RemoteException catch could not finish its required Log.e(Throwable).
    Logging {
        /// Keep the exception alive through the failed logging operation.
        original: binder::Status,
        /// Original printing failure, including its owned primary/suppressed failures.
        failure: Box<CallbackFailure>,
    },
    /// Original direct executor / OutcomeReceiver failure.
    Callback(CallbackFailure),
    /// The actual phone service exists; its request/ResultReceiver path is not paired yet.
    RemoteReceiverUnimplemented,
}
impl std::fmt::Display for ModemActivityRequestError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Phone(error) => error.fmt(output),
            Self::Logging { original, failure } => write!(output, "{failure}; original: {original}"),
            Self::Callback(error) => error.fmt(output),
            Self::RemoteReceiverUnimplemented => output.write_str(
                "TelephonyManager.requestModemActivityInfo: present-phone ResultReceiver path is unimplemented"),
        }
    }
}
impl std::error::Error for ModemActivityRequestError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Phone(error) => Some(error),
            Self::Logging { failure, .. } => Some(failure.as_ref()),
            Self::Callback(error) => Some(error),
            Self::RemoteReceiverUnimplemented => None,
        }
    }
}

/// Reached BatteryExternalStatsWorker uses Runnable::run, so this null-service callback runs
/// synchronously on the calling worker with its existing identity. Unlike received results,
/// the original unavailable-phone tail does not call Binder.withCleanCallingIdentity.
pub fn request_modem_activity_info_direct(
    on_error: impl FnOnce(ModemActivityInfoException) -> Result<(), CallbackFailure>,
) -> Result<(), ModemActivityRequestError> {
    let service = match super::phone_service() {
        Ok(service) => service,
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
            // Original Log.e uses MAIN (not Rlog's RADIO) and completes before onError.
            // Missing producer readout remains an explicit error, never a successful fallback.
            let Some(original) = error.local_exception() else {
                return Err(ModemActivityRequestError::Phone(error));
            };
            let Some(operations) = (unsafe { original.readout()
                .cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref() }) else {
                return Err(ModemActivityRequestError::Phone(error));
            };
            let view = native_throwable_print_abi::BorrowedException {
                context: original.object(),
                operations: *operations,
            };
            unsafe {
                crate::native_log_output::write_exception_utf16(
                    crate::native_log_output::MAIN,
                    6,
                    &"TelephonyManager".to_utf16_vec(),
                    &"Error calling ITelephony#getModemActivityInfo"
                        .to_utf16_vec(),
                    view,
                )
            }
            .map_err(|failure| ModemActivityRequestError::Logging {
                original: error,
                failure: Box::new(crate::native_log_output::LogPrintFailure::into_callback_failure(failure)),
            })?;
            None
        }
        Err(error) => return Err(ModemActivityRequestError::Phone(error)),
    };
    if service.is_some() {
        return Err(ModemActivityRequestError::RemoteReceiverUnimplemented);
    }
    // The exception is constructed inside the direct executor's runnable, immediately before
    // onError. No new Handler, fake asynchronous completion or cached phone-null decision.
    on_error(ModemActivityInfoException { code: 1 }).map_err(ModemActivityRequestError::Callback)
}

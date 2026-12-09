// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless libcore Locale SDK error projection for these original APP callers.
//! Locale defaults and immutable values remain in their one shared libcore owner.
use native_handler_runtime::CallbackFailure;
use native_locale_client::{DefaultError, FieldsError, LocaleValue};

pub(crate) fn original_default_failure(mut error: DefaultError) -> CallbackFailure {
    if let Some(readout) = error.exception_readout() {
        if let Some(original) = error.take_original_failure() {
            // Transfer the original owner failure/readout together, exactly once.
            return unsafe {
                CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                    error: native_thread_abi::Failure {
                        payload: original.payload,
                        destroy: original.destroy,
                        describe: original.describe,
                    },
                    thread_death: readout.operations.thread_death,
                    print_stack: readout.operations.print_stack,
                    readout,
                })
            };
        }
    }
    CallbackFailure::new(error)
}

pub(crate) fn fields_failure(error: FieldsError) -> CallbackFailure {
    match error {
        FieldsError::Allocation => native_throwable_sdk::out_of_memory_failure(),
        FieldsError::OwnerProtocol => CallbackFailure::new(error),
    }
}

pub(crate) fn default_value() -> Result<LocaleValue, CallbackFailure> {
    LocaleValue::default_value().map_err(original_default_failure)
}

pub(crate) fn default_country() -> Result<Vec<u16>, CallbackFailure> {
    default_value()?.country().map_err(fields_failure)
}

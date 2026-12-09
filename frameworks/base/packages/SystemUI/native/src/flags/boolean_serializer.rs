// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original BooleanFlagSerializer, with JSON and Throwable state in their
//! original shared core-libart/core-oj owners.
use native_handler_runtime::CallbackFailure;
use native_json_sdk::{Error as JsonError, Object};

/// The same failure and the original producer's positive Exception fact.
/// In particular an unknown Native failure is not treated as Exception.
pub(super) struct ReadFailure {
    pub original: CallbackFailure,
    pub caught_exception: bool,
}
impl ReadFailure {
    pub fn original(original: CallbackFailure) -> Self {
        let caught_exception = is_exception(&original);
        Self { original, caught_exception }
    }
}

pub(super) fn read(data: Option<&[u16]>) -> Result<Option<bool>, ReadFailure> {
    let Some(data) = data.filter(|value| !value.is_empty()) else { return Ok(None); };
    let attempted = (|| {
        let json = Object::from_text(Some(data))?;
        let kind = json.get_string(Some(&units("type")))?;
        if kind != units("boolean") { return Ok(None); }
        json.get_boolean(Some(&units("value"))).map(Some)
    })();
    match attempted {
        Ok(value) => Ok(value),
        Err(error) if error.is_json => {
            log_json("read error", &error.original).map_err(ReadFailure::original)?;
            // This is the actual declared checked subclass, not a class name
            // guessed from a transport status or a newly captured JSON error.
            let invalid = native_throwable_sdk::exception_message(
                Some(&units("Data found but is invalid")),
                Some("com.android.systemui.flags.InvalidFlagStorageException"))
                .map_err(ReadFailure::original)?;
            Err(ReadFailure { original: invalid.into_callback_failure(), caught_exception: true })
        }
        Err(error) => Err(ReadFailure::original(error.original)),
    }
}

pub(super) fn write(value: bool) -> Result<Option<Vec<u16>>, CallbackFailure> {
    let attempted = (|| {
        let json = Object::new()?;
        json.put_string(Some(&units("type")), Some(&units("boolean")))?;
        json.put_boolean(Some(&units("value")), value)?;
        json.to_string_utf16()
    })();
    match attempted {
        Ok(value) => Ok(value),
        Err(error) if error.is_json => {
            log_json("write error", &error.original)?;
            Ok(None)
        }
        Err(JsonError { original, .. }) => Err(original),
    }
}

fn log_json(message: &str, original: &CallbackFailure) -> Result<(), CallbackFailure> {
    // The original failure stays live through Log.w, including all readout
    // callbacks and a possible failure of printing that supersedes the catch.
    let readout = native_throwable_sdk::failure_throwable(original)
        .ok_or_else(|| original.clone())?;
    native_log_output::write_failure_throwable(native_log_output::MAIN, 5, &units("FlagSerializer"), &units(message), &readout).map(|_| ())
}
fn is_exception(original: &CallbackFailure) -> bool {
    let Some(readout) = native_throwable_sdk::borrowed_readout(original) else { return false; };
    if readout.context.is_null() || readout.operations.java_error
        || readout.operations.thread_death { return false; }
    if readout.operations.runtime_exception || readout.operations.unknown_host
        || readout.operations.dead_system { return true; }
    use native_throwable_sdk::CatchMembership::*;
    matches!(native_throwable_sdk::catch_membership(original),
        Some(Security | IllegalArgument | MissingResource | NullPointer))
}
pub(super) fn units(value: &str) -> Vec<u16> { value.encode_utf16().collect() }

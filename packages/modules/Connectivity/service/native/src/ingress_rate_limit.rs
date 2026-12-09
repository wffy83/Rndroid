// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Constructor-time ConnectivitySettingsManager ingress rate read. The setting is a signed
//! 64-bit Global value; malformed or absent text uses the original -1 default.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_settings_int_sdk::NativeSettingsIntClient;
use native_context_sdk::{Context as NativeApplicationContext};
use native_handler_runtime::CallbackFailure;
use std::fmt;

const NAME: &str = "ingress_rate_limit_bytes_per_second";

/// Resolver and provider failures are not malformed setting values.
#[derive(Debug)]
pub enum IngressRateLimitError {
    /// Context.getContentResolver failed before the Settings.Global call.
    Resolver(native_context_sdk::Error),
    /// The shared Settings provider read failed.
    Settings(CallbackFailure),
}
impl fmt::Display for IngressRateLimitError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Resolver(error) => write!(output, "ingress rate ContentResolver: {error}"),
            Self::Settings(error) => write!(output, "ingress rate Settings.Global: {error}"),
        }
    }
}
impl std::error::Error for IngressRateLimitError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Resolver(error) => Some(error),
            Self::Settings(error) => Some(error),
        }
    }
}

/// `ConnectivitySettingsManager.getIngressRateLimitInBytesPerSecond(context)` at its original
/// constructor position, without clamping values on a read.
pub fn read(
    context: &NativeApplicationContext,
    settings: &NativeSettingsIntClient,
) -> Result<i64, IngressRateLimitError> {
    let _resolver = context
        .content_resolver()
        .map_err(IngressRateLimitError::Resolver)?;
    let value = settings
        .global_string(NAME)
        .map_err(IngressRateLimitError::Settings)?;
    Ok(value
        .as_deref()
        .and_then(|value| {
            native_decimal_parse::i64_from_utf16(&value.to_utf16_vec())
        })
        .unwrap_or(-1))
}

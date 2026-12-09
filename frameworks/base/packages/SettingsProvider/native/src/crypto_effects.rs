// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 SettingsProvider identifier-generation effects backed by platform BoringSSL.
//!
//! SettingsProvider owns when random bytes and HMAC-SHA256 are used. This module only replaces
//! Conscrypt's `OpenSSLRandom` and `OpenSSLMac.HmacSHA256` calls with their existing Native
//! BoringSSL authority; it retains no key, payload, random state, or Settings policy.

use openssl::error::ErrorStack;
use openssl::hmac::HmacCtx;
use openssl::md::Md;
use openssl::rand::rand_bytes;
use std::error::Error;
use std::fmt;

const SHA256_OUTPUT_BYTES: usize = 32;

/// Failure returned by one SettingsProvider BoringSSL raw effect.
#[derive(Debug)]
pub struct SettingsProviderCryptoError {
    operation: &'static str,
    detail: String,
}

impl SettingsProviderCryptoError {
    fn boring_ssl(operation: &'static str, error: ErrorStack) -> Self {
        Self {
            operation,
            detail: error.to_string(),
        }
    }

    fn unexpected_hmac_length(actual: usize) -> Self {
        Self {
            operation: "HMAC-SHA256 final",
            detail: format!("BoringSSL returned {actual} bytes instead of {SHA256_OUTPUT_BYTES}"),
        }
    }
}

impl fmt::Display for SettingsProviderCryptoError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "SettingsProvider {} failed: {}",
            self.operation, self.detail
        )
    }
}

impl Error for SettingsProviderCryptoError {}

/// Fills the complete destination through BoringSSL's process-global `RAND_bytes` authority.
///
/// Failure is returned without a weaker random source or retry loop. Callers must not consume the
/// destination when an error is returned.
pub fn fill_secure_random(destination: &mut [u8]) -> Result<(), SettingsProviderCryptoError> {
    rand_bytes(destination)
        .map_err(|error| SettingsProviderCryptoError::boring_ssl("RAND_bytes", error))
}

/// Computes the exact 32-byte HMAC-SHA256 used for API-34 package-scoped SSAID derivation.
///
/// The key and payload are consumed synchronously and are never retained by this adapter.
pub fn hmac_sha256(
    key: &[u8],
    payload: &[u8],
) -> Result<[u8; SHA256_OUTPUT_BYTES], SettingsProviderCryptoError> {
    let mut context = HmacCtx::new(key, Md::sha256())
        .map_err(|error| SettingsProviderCryptoError::boring_ssl("HMAC-SHA256 init", error))?;
    context
        .update(payload)
        .map_err(|error| SettingsProviderCryptoError::boring_ssl("HMAC-SHA256 update", error))?;
    let mut output = [0_u8; SHA256_OUTPUT_BYTES];
    let written = context
        .finalize(&mut output)
        .map_err(|error| SettingsProviderCryptoError::boring_ssl("HMAC-SHA256 final", error))?;
    if written != output.len() {
        return Err(SettingsProviderCryptoError::unexpected_hmac_length(written));
    }
    Ok(output)
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.security.KeyStoreException values made by KeyStore2's two original catch branches.
//! Stored in the shared Framework security owner, never reconstructed from an outer RKS message.
//! This is message/cause fidelity, not the unfinished Throwable stack/toString/public-API surface.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[derive(Debug)]
pub(super) struct KeyStoreException {
    pub code: i32,
    pub message: Option<Vec<u16>>,
    // Retain the original constructor's RKP value even though delete currently reads only code.
    pub _rkp_status: i32,
}
impl KeyStoreException {
    fn with_service_message(code: i32, message: &str, service: &str) -> Self {
        Self { code, message: Some(format!(
            "{message} (internal Keystore code: {code} message: {service})").to_utf16_vec()),
            _rkp_status: 0 }
    }
    pub fn from_service(code: i32, service: &str) -> Self {
        // OUT_OF_KEYS uses the (code, message, rkpStatus) overload, not the service-text overload.
        if code == 22 {
            return Self { code, message: Some(service.to_utf16_vec()), _rkp_status: 1 };
        }
        let message = match code {
            2 => "User authentication required",
            3 => "Keystore not initialized",
            4 => "System error",
            6 => "Permission denied",
            7 => "Key not found",
            8 => "Key blob corrupted",
            17 => "Key permanently invalidated",
            -16 => "Invalid user authentication validity duration",
            _ if code <= 0 => return Self::with_service_message(code,
                &keymaster_error_message(code), service),
            _ => return Self::with_service_message(code, &code.to_string(), service),
        };
        Self::with_service_message(code, message, service)
    }
    pub fn remote_retry_exhausted(service: &str) -> Self {
        // KeyStore2.java124 constructs message="", not getKeyStoreException(SYSTEM_ERROR).
        // Neither the RemoteException nor the caught ServiceSpecificException is its cause.
        Self::with_service_message(4, "", service)
    }
}

// Original KeymasterDefs.getErrorMessage default table (API 34). All lookup execution stays in
// this one shared Framework security image. No provider/Java class-initialization graph is needed.
// Mutable Java map exposure and full KeymasterDefs APIs are not exposed by this selected path.
fn keymaster_error_message(code: i32) -> String {
    let message = match code {
        0 => "OK",
        -2 => "Unsupported purpose",
        -3 => "Incompatible purpose",
        -4 => "Unsupported algorithm",
        -5 => "Incompatible algorithm",
        -6 => "Unsupported key size",
        -7 => "Unsupported block mode",
        -8 => "Incompatible block mode",
        -9 => "Unsupported MAC or authentication tag length",
        -10 => "Unsupported padding mode",
        -11 => "Incompatible padding mode",
        -12 => "Unsupported digest",
        -13 => "Incompatible digest",
        -14 => "Invalid expiration time",
        -15 => "Invalid user ID",
        -16 => "Invalid user authorization timeout",
        -17 => "Unsupported key format",
        -18 => "Incompatible key format",
        -21 => "Invalid input length",
        -24 => "Key not yet valid",
        -25 => "Key expired",
        -26 => "Key user not authenticated",
        -28 => "Invalid operation handle",
        -30 => "Signature/MAC verification failed",
        -31 => "Too many operations",
        -33 => "Invalid key blob",
        -38 => "Invalid argument",
        -39 => "Unsupported tag",
        -40 => "Invalid tag",
        -41 => "Memory allocation failed",
        -50 => "Unsupported EC field",
        -51 => "Required IV missing",
        -52 => "Invalid IV",
        -55 => "Caller-provided IV not permitted",
        -57 => "Invalid MAC or authentication tag length",
        -66 => "Unable to attest device ids",
        -68 => "Requested security level (likely Strongbox) is not available.",
        -72 => "Device locked",
        -100 => "Not implemented",
        -1000 => "Unknown error",
        _ => return code.to_string(),
    };
    message.to_owned()
}

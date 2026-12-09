// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected original Security provider lookup; default providers remain in preference order.
#[cfg(not(native_framework_libcore))]
use native_core_oj::native_throwable_text;
use native_handler_runtime::CallbackFailure;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;

pub(super) fn default_secure_random() -> native_conscrypt::OpenSslRandom {
    // SecureRandom.getPrngAlgorithm sees the first installed provider's sole
    // SecureRandom.SHA1PRNG service (OpenSSLProvider.java334-341). Its original
    // empty constructor cannot throw a native EVP error or seed the generator.
    native_conscrypt::OpenSslRandom::new()
}

pub(super) fn message_digest(algorithm: &[u16]) -> Result<native_conscrypt::Sha1, CallbackFailure> {
    // Android Security's packaged security.properties and initializeStatic put
    // Conscrypt first. Its original SHA-1 service/aliases win before later providers.
    // Provider mutation and other algorithm families have no admitted consumer here.
    if native_conscrypt::has_sha1_service(algorithm) {
        return match native_conscrypt::Sha1::new() {
            Ok(engine) => Ok(engine),
            Err(original) => {
                let original = super::provider_failure(original);
                // Provider.Service.newInstance catches InvocationTargetException and
                // constructs NoSuchAlgorithmException with the constructor's SAME cause.
                // Reflection disappears, but this failure/selection boundary does not.
                let Some(cause) = native_throwable_sdk::retained_cause(&original) else {
                    return Err(original);
                };
                let message: Vec<u16> = concat!("Error constructing implementation (algorithm: SHA-1, ",
                    "provider: AndroidOpenSSL, class: com.android.org.conscrypt.OpenSSLMessageDigestJDK$SHA1)")
                    .to_utf16_vec();
                let failure = unsafe {
                    native_throwable_sdk::constructor_failure(
                        crate::native_throwable_text::exception_message_cause(
                            Some(&message),
                            Some("java.security.NoSuchAlgorithmException"),
                            cause,
                        ),
                    )
                };
                // GetInstance skips this failed service and visits the remaining
                // installed providers. In Android 14, CertPathProvider and
                // JSSEProvider have no digest service; the platform BC SHA1.Mappings
                // explicitly removes MessageDigest.SHA-1 and its aliases. Thus
                // there is no second SHA-1 service and it throws this SAME failure.
                // BC's private provider is not in Security's installed list.
                Err(failure)
            }
        };
    }
    Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        "Security MessageDigest provider selection outside the admitted SHA-1 service is not implemented")))
}

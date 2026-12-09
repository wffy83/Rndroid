/*
 * Copyright (C) 2021 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
// Modified for the Native Android port.

//! Verifies APK/APEX signing with the JAR, v2, v3, and v3.1 schemes.

mod algorithms;
mod bytes_ext;
mod hashtree;
mod sigutil;
mod source_stamp;
#[allow(dead_code)]
pub mod testing;
mod v1;
mod v2;
mod v3;
mod v4;
mod ziputil;

pub use algorithms::{HashAlgorithm, SignatureAlgorithmID};
pub use source_stamp::{verify_source_stamp, SourceStampVerification};
pub use v3::{get_public_key_der, verify};
pub use v4::{
    fsverity_descriptor_digest, get_apk_digest, verify_v4_checksum_signature, V4Signature,
    VerifiedV4Checksum,
};

use crate::algorithms::ContentDigestAlgorithm;
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// API 34 protected-content checksum algorithms backed by APK Signature Scheme v2/v3.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ProtectedContentDigestAlgorithm {
    /// The 1 MiB chunked SHA-256 digest.
    Sha256,
    /// The 1 MiB chunked SHA-512 digest.
    Sha512,
}

/// APK signing scheme that produced a verified signing result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignatureScheme {
    /// JAR/APK Signature Scheme v1.
    V1,
    /// APK Signature Scheme v2.
    V2,
    /// APK Signature Scheme v3.
    V3,
}

/// One current APK signer and its encoded certificate chain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedSigner {
    certificate_chain_der: Vec<Box<[u8]>>,
    public_key_der: Box<[u8]>,
    proof_of_rotation: Option<Vec<VerifiedPastSigner>>,
}

impl VerifiedSigner {
    pub(crate) fn new(certificate_chain_der: Vec<Box<[u8]>>, public_key_der: Box<[u8]>) -> Self {
        Self { certificate_chain_der, public_key_der, proof_of_rotation: None }
    }

    pub(crate) fn with_proof_of_rotation(
        certificate_chain_der: Vec<Box<[u8]>>,
        public_key_der: Box<[u8]>,
        proof_of_rotation: Option<Vec<VerifiedPastSigner>>,
    ) -> Self {
        Self { certificate_chain_der, public_key_der, proof_of_rotation }
    }

    /// Signing certificate followed by any certificate-chain entries, all in verbatim DER.
    pub fn certificate_chain_der(&self) -> &[Box<[u8]>] {
        &self.certificate_chain_der
    }

    /// Current signing certificate in verbatim X.509 DER.
    pub fn signing_certificate_der(&self) -> &[u8] {
        self.certificate_chain_der.first().map(AsRef::as_ref).unwrap_or_default()
    }

    /// SubjectPublicKeyInfo DER from the verified signing block.
    pub fn public_key_der(&self) -> &[u8] {
        &self.public_key_der
    }

    /// Verified oldest-to-current signing lineage and capability flags, when present.
    pub fn proof_of_rotation(&self) -> Option<&[VerifiedPastSigner]> {
        self.proof_of_rotation.as_deref()
    }
}

/// One certificate and its capabilities in a verified v3 proof-of-rotation lineage.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedPastSigner {
    certificate_der: Box<[u8]>,
    flags: u32,
}

impl VerifiedPastSigner {
    pub(crate) fn new(certificate_der: Box<[u8]>, flags: u32) -> Self {
        Self { certificate_der, flags }
    }

    /// Verbatim X.509 certificate DER.
    pub fn certificate_der(&self) -> &[u8] {
        &self.certificate_der
    }

    /// Android `SigningDetails.CertCapabilities` granted to this lineage certificate.
    pub fn flags(&self) -> u32 {
        self.flags
    }
}

/// Verified current APK signers. Protected contents are verified only by the full entry point.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedSignatures {
    scheme: SignatureScheme,
    signers: Vec<VerifiedSigner>,
    protected_content_digests: BTreeMap<ProtectedContentDigestAlgorithm, Box<[u8]>>,
}

impl VerifiedSignatures {
    pub(crate) fn new(
        scheme: SignatureScheme,
        signers: Vec<VerifiedSigner>,
        content_digests: BTreeMap<ContentDigestAlgorithm, Vec<u8>>,
    ) -> Self {
        let protected_content_digests = content_digests
            .into_iter()
            .filter_map(|(algorithm, digest)| {
                let algorithm = match algorithm {
                    ContentDigestAlgorithm::ChunkedSha256 => {
                        ProtectedContentDigestAlgorithm::Sha256
                    }
                    ContentDigestAlgorithm::ChunkedSha512 => {
                        ProtectedContentDigestAlgorithm::Sha512
                    }
                    ContentDigestAlgorithm::VerityChunkedSha256 => return None,
                };
                Some((algorithm, digest.into_boxed_slice()))
            })
            .collect();
        Self { scheme, signers, protected_content_digests }
    }

    /// Strongest present signing scheme supported by the current verifier.
    pub fn scheme(&self) -> SignatureScheme {
        self.scheme
    }

    /// Current signers in signing-block order.
    pub fn signers(&self) -> &[VerifiedSigner] {
        &self.signers
    }

    /// v2/v3 signed 1 MiB protected-content digests whose APK contents were fully verified.
    pub fn protected_content_digests(
        &self,
    ) -> &BTreeMap<ProtectedContentDigestAlgorithm, Box<[u8]>> {
        &self.protected_content_digests
    }
}

/// Verifies the strongest applicable v3.1/v3 or v2 signature and protected APK contents.
/// Unlike [`verify_signatures`], this checksum-specific entry point never falls back to JAR/v1.
pub fn verify_v2_v3_for_checksums<P: AsRef<Path>>(
    apk_path: P,
    current_sdk: u32,
) -> Result<VerifiedSignatures> {
    match v3::verify_signatures(&apk_path, current_sdk) {
        Ok(result) => Ok(result),
        Err(error) if signature_block_missing(&error) => v2::verify_signatures(apk_path),
        Err(error) => Err(error),
    }
}

/// Computes requested API 34 1 MiB protected-content digests using the v3-preferred/v2-fallback
/// APK section boundaries. This does not treat the result as signed; use
/// [`verify_v2_v3_for_checksums`] for readily available platform-enforced digests.
pub fn compute_partial_content_digests<P: AsRef<Path>>(
    apk_path: P,
    requested: &[ProtectedContentDigestAlgorithm],
) -> Result<BTreeMap<ProtectedContentDigestAlgorithm, Box<[u8]>>> {
    if requested.is_empty() {
        return Ok(BTreeMap::new());
    }
    let apk = File::open(apk_path.as_ref())?;
    let mut sections = sigutil::ApkSections::new(apk)?;
    match sections.find_signature(v3::APK_SIGNATURE_SCHEME_V3_BLOCK_ID) {
        Ok(_) => {}
        Err(error) if signature_block_missing(&error) => {
            sections
                .find_signature(v2::APK_SIGNATURE_SCHEME_V2_BLOCK_ID)
                .context("No APK Signature Scheme v3 or v2 block for partial checksum")?;
        }
        Err(error) => return Err(error.context("Failed to locate APK Signature Scheme v3 block")),
    }

    let mut result = BTreeMap::new();
    for algorithm in requested {
        if result.contains_key(algorithm) {
            continue;
        }
        let content_algorithm = match algorithm {
            ProtectedContentDigestAlgorithm::Sha256 => ContentDigestAlgorithm::ChunkedSha256,
            ProtectedContentDigestAlgorithm::Sha512 => ContentDigestAlgorithm::ChunkedSha512,
        };
        let digest = sections.compute_content_digest(content_algorithm)?;
        result.insert(*algorithm, digest.into_boxed_slice());
    }
    Ok(result)
}

/// One checksum entry in Android's detached `.digests` signature input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChecksumSignatureInput<'a> {
    /// API 34 `Checksum` type value, serialized as a signed big-endian 32-bit integer.
    pub checksum_type: i32,
    /// Checksum bytes, preceded by their big-endian signed 32-bit length.
    pub value: &'a [u8],
}

/// Verifies a detached PKCS#7/CMS signature over Android's ordered checksum serialization.
/// The returned outer vector follows verified `SignerInfo` order; each inner vector is the
/// signer's leaf-first verbatim DER certificate chain.
pub fn verify_detached_checksum_signature(
    checksums: &[ChecksumSignatureInput<'_>],
    signature_der: &[u8],
) -> Result<Vec<Vec<Box<[u8]>>>> {
    let mut serialized = Vec::new();
    for checksum in checksums {
        let length = i32::try_from(checksum.value.len())
            .context("Checksum value is too large for Android checksum serialization")?;
        serialized.write_all(&checksum.checksum_type.to_be_bytes())?;
        serialized.write_all(&length.to_be_bytes())?;
        serialized.write_all(checksum.value)?;
    }
    v1::verify_detached_cms(signature_der, &serialized)
}

/// Verifies the strongest available v3.1, v3, v2, or JAR/v1 APK signature and protected APK
/// contents, returning verbatim X.509 signing certificates. A newer scheme is authoritative when
/// present; only a genuine missing-block result permits fallback to an older scheme.
pub fn verify_signatures<P: AsRef<Path>>(
    apk_path: P,
    current_sdk: u32,
) -> Result<VerifiedSignatures> {
    let mut apk = File::open(apk_path.as_ref())?;
    verify_signatures_from_reader(&mut apk, current_sdk)
}

/// Collects signers using Android's system-partition `skipVerify` behavior. The applicable
/// signing block, signatures, certificates, lineage, and scheme selection are verified, but APK
/// protected contents are not digested. For JAR/v1, AndroidManifest.xml is still verified.
/// `protected_content_digests` is empty because the APK contents were not fully verified.
pub fn verify_signatures_without_integrity<P: AsRef<Path>>(
    apk_path: P,
    current_sdk: u32,
) -> Result<VerifiedSignatures> {
    let mut apk = File::open(apk_path.as_ref())?;
    verify_signatures_from_reader_with_integrity(&mut apk, current_sdk, false)
}

/// Verifies an APK from a borrowed seekable stream using the same strongest-scheme selection as
/// [`verify_signatures`]. The stream is never closed or retained, and is rewound before each
/// v3.1/v3, v2, or JAR/v1 attempt so fallback observes the exact same bytes.
pub fn verify_signatures_from_reader<R: Read + Seek>(
    apk: &mut R,
    current_sdk: u32,
) -> Result<VerifiedSignatures> {
    verify_signatures_from_reader_with_integrity(apk, current_sdk, true)
}

fn verify_signatures_from_reader_with_integrity<R: Read + Seek>(
    apk: &mut R,
    current_sdk: u32,
    verify_integrity: bool,
) -> Result<VerifiedSignatures> {
    rewind_for_verification(apk, "v3.1/v3")?;
    match v3::verify_reader_with_integrity(&mut *apk, current_sdk, verify_integrity) {
        Ok(result) => Ok(result),
        Err(error) if signature_block_missing(&error) => {
            rewind_for_verification(apk, "v2")?;
            match v2::verify_reader_with_integrity(&mut *apk, verify_integrity) {
                Ok(result) => Ok(result),
                Err(error) if signature_block_missing(&error) => {
                    rewind_for_verification(apk, "JAR/v1")?;
                    v1::verify_reader_with_integrity(&mut *apk, verify_integrity)
                }
                Err(error) => Err(error),
            }
        }
        Err(error) => Err(error),
    }
}

fn rewind_for_verification<R: Seek>(apk: &mut R, scheme: &str) -> Result<()> {
    apk.seek(SeekFrom::Start(0))
        .with_context(|| format!("Failed to rewind APK before {scheme} verification"))?;
    Ok(())
}

fn signature_block_missing(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<io::Error>()
            .map(|error| error.kind() == io::ErrorKind::NotFound)
            .unwrap_or(false)
    })
}

#[cfg(test)]
mod signing_details_tests {
    use super::*;

    #[test]
    fn strongest_scheme_falls_back_to_v2_only_when_v3_is_absent() {
        let path = "tests/data/v2-only-two-signers.apk";
        let result = verify_signatures(path, 34).unwrap();
        assert_eq!(result.scheme(), SignatureScheme::V2);
        assert_eq!(result.signers().len(), 2);
        let certs_only = verify_signatures_without_integrity(path, 34).unwrap();
        assert_eq!(certs_only.signers(), result.signers());
        assert!(certs_only.protected_content_digests().is_empty());
    }

    #[test]
    fn v3_result_contains_verbatim_signing_certificate() {
        let result =
            verify_signatures("tests/data/v3-only-with-ecdsa-sha256-p256.apk", 34).unwrap();
        assert_eq!(result.scheme(), SignatureScheme::V3);
        assert_eq!(result.signers().len(), 1);
        assert!(
            openssl::x509::X509::from_der(result.signers()[0].signing_certificate_der()).is_ok()
        );
        let certs_only = verify_signatures_without_integrity(
            "tests/data/v3-only-with-rsa-pkcs1-sha512-8192-digest-mismatch.apk",
            34,
        )
        .unwrap();
        assert_eq!(certs_only.scheme(), SignatureScheme::V3);
        assert!(certs_only.protected_content_digests().is_empty());
        assert!(verify_signatures(
            "tests/data/v3-only-with-rsa-pkcs1-sha512-8192-digest-mismatch.apk",
            34,
        )
        .is_err());
        assert!(verify_signatures_without_integrity(
            "tests/data/v3-only-with-rsa-pkcs1-sha256-3072-sig-does-not-verify.apk",
            34,
        )
        .is_err());
    }

    #[test]
    fn v31_selects_rotated_signer_and_returns_verified_lineage() {
        let path = "tests/data/v31-rsa-2048_2-tgt-33-1-tgt-28.apk";
        let legacy = verify_signatures(path, 32).unwrap();
        let rotated = verify_signatures(path, 34).unwrap();
        let legacy_certificate = legacy.signers()[0].signing_certificate_der();
        let rotated_signer = &rotated.signers()[0];
        assert_ne!(legacy_certificate, rotated_signer.signing_certificate_der());
        let lineage = rotated_signer.proof_of_rotation().unwrap();
        assert_eq!(lineage.len(), 2);
        assert_eq!(lineage[0].certificate_der(), legacy_certificate);
        assert_eq!(
            lineage.last().unwrap().certificate_der(),
            rotated_signer.signing_certificate_der()
        );
    }
}

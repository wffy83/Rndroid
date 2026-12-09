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

//! Verifies APK Signature Scheme v3 and v3.1.
//!
//! [v3 verification]: https://source.android.com/security/apksigning/v3#verification

use anyhow::{ensure, Context, Error, Result};
use bytes::{Buf, Bytes};
use num_traits::FromPrimitive;
use openssl::pkey::{self, PKey};
use openssl::x509::X509;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek};
use std::ops::RangeInclusive;
use std::path::Path;

use crate::algorithms::{ContentDigestAlgorithm, SignatureAlgorithmID};
use crate::bytes_ext::{BytesExt, LengthPrefixed, ReadFromBytes};
use crate::sigutil::*;
use crate::{SignatureScheme, VerifiedPastSigner, VerifiedSignatures, VerifiedSigner};

pub const APK_SIGNATURE_SCHEME_V3_BLOCK_ID: u32 = 0xf05368c0;
const APK_SIGNATURE_SCHEME_V31_BLOCK_ID: u32 = 0x1b93ad61;

const PROOF_OF_ROTATION_ATTR_ID: u32 = 0x3ba06f8c;
const ROTATION_MIN_SDK_VERSION_ATTR_ID: u32 = 0x559f8b02;
const ROTATION_ON_DEV_RELEASE_ATTR_ID: u32 = 0xc2a6b3ba;

type RawSigners = LengthPrefixed<Vec<LengthPrefixed<Bytes>>>;

#[derive(Debug)]
pub(crate) struct Signer {
    signed_data: LengthPrefixed<Bytes>,
    min_sdk: u32,
    max_sdk: u32,
    signatures: LengthPrefixed<Vec<LengthPrefixed<Signature>>>,
    public_key: PKey<pkey::Public>,
}

impl Signer {
    fn sdk_range(&self) -> RangeInclusive<u32> {
        self.min_sdk..=self.max_sdk
    }
}

struct SignedData {
    digests: LengthPrefixed<Vec<LengthPrefixed<Digest>>>,
    certificates: LengthPrefixed<Vec<LengthPrefixed<X509Certificate>>>,
    min_sdk: u32,
    max_sdk: u32,
    additional_attributes: LengthPrefixed<Vec<LengthPrefixed<AdditionalAttributes>>>,
}

impl SignedData {
    fn sdk_range(&self) -> RangeInclusive<u32> {
        self.min_sdk..=self.max_sdk
    }

    fn find_digest_by_algorithm(&self, algorithm_id: SignatureAlgorithmID) -> Result<&Digest> {
        Ok(self
            .digests
            .iter()
            .find(|digest| digest.signature_algorithm_id == Some(algorithm_id))
            .with_context(|| format!("Digest not found for algorithm: {algorithm_id:?}"))?)
    }
}

#[derive(Debug)]
pub(crate) struct Signature {
    /// `None` permits parsing unknown algorithm IDs before the strongest supported choice is made.
    pub(crate) signature_algorithm_id: Option<SignatureAlgorithmID>,
    signature: LengthPrefixed<Bytes>,
}

struct Digest {
    signature_algorithm_id: Option<SignatureAlgorithmID>,
    digest: LengthPrefixed<Bytes>,
}

type X509Certificate = Bytes;
type AdditionalAttributes = Bytes;

#[derive(Clone, Copy, Eq, PartialEq)]
enum BlockKind {
    V3,
    V31,
}

impl BlockKind {
    fn id(self) -> u32 {
        match self {
            Self::V3 => APK_SIGNATURE_SCHEME_V3_BLOCK_ID,
            Self::V31 => APK_SIGNATURE_SCHEME_V31_BLOCK_ID,
        }
    }
}

struct VerificationContext {
    block: BlockKind,
    current_sdk: u32,
    expected_rotation_min_sdk: Option<u32>,
}

enum BlockVerification {
    Verified(VerifiedSigner, ContentDigestAlgorithm, Vec<u8>),
    PlatformUnsupported(Option<u32>),
}

enum SignerVerification {
    Verified(VerifiedSigner, ContentDigestAlgorithm, Vec<u8>),
    PlatformUnsupported,
}

enum AdditionalAttributesVerification {
    Verified(Option<Vec<VerifiedPastSigner>>),
    PlatformUnsupported,
}

/// Verifies the strongest applicable APK Signature Scheme v3/v3.1 signature and returns the
/// public key associated with the current signer in DER format.
pub fn verify<P: AsRef<Path>>(apk_path: P, current_sdk: u32) -> Result<Box<[u8]>> {
    let result = verify_signatures(apk_path, current_sdk)?;
    Ok(result.signers()[0].public_key_der().to_vec().into_boxed_slice())
}

pub(crate) fn verify_signatures<P: AsRef<Path>>(
    apk_path: P,
    current_sdk: u32,
) -> Result<VerifiedSignatures> {
    let apk = File::open(apk_path.as_ref())?;
    verify_reader(apk, current_sdk)
}

pub(crate) fn verify_reader<R: Read + Seek>(
    apk: R,
    current_sdk: u32,
) -> Result<VerifiedSignatures> {
    verify_reader_with_integrity(apk, current_sdk, true)
}

pub(crate) fn verify_reader_with_integrity<R: Read + Seek>(
    apk: R,
    current_sdk: u32,
    verify_integrity: bool,
) -> Result<VerifiedSignatures> {
    let mut sections = ApkSections::new(apk)?;
    let mut expected_rotation_min_sdk = None;

    match sections.find_signature(APK_SIGNATURE_SCHEME_V31_BLOCK_ID) {
        Ok(block) => match verify_block(
            &mut sections,
            block,
            BlockKind::V31,
            current_sdk,
            None,
            verify_integrity,
        )? {
            BlockVerification::Verified(signer, algorithm, digest) => {
                return Ok(VerifiedSignatures::new(
                    SignatureScheme::V3,
                    vec![signer],
                    if verify_integrity {
                        BTreeMap::from([(algorithm, digest)])
                    } else {
                        BTreeMap::new()
                    },
                ));
            }
            BlockVerification::PlatformUnsupported(min_sdk) => {
                expected_rotation_min_sdk = min_sdk;
            }
        },
        Err(error) if signature_block_missing(&error) => {}
        Err(error) => return Err(error.context("Failed to locate APK Signature Scheme v3.1 block")),
    }

    let block = sections
        .find_signature(APK_SIGNATURE_SCHEME_V3_BLOCK_ID)
        .context("No applicable APK Signature Scheme v3.1 signer; failed to find v3 block")?;
    match verify_block(
        &mut sections,
        block,
        BlockKind::V3,
        current_sdk,
        expected_rotation_min_sdk,
        verify_integrity,
    )? {
        BlockVerification::Verified(signer, algorithm, digest) => Ok(VerifiedSignatures::new(
            SignatureScheme::V3,
            vec![signer],
            if verify_integrity { BTreeMap::from([(algorithm, digest)]) } else { BTreeMap::new() },
        )),
        BlockVerification::PlatformUnsupported(_) => {
            unreachable!("v3.0 signers do not use dev-release selection")
        }
    }
}

/// Gets the verified current signing public key in DER format.
pub fn get_public_key_der<P: AsRef<Path>>(apk_path: P, current_sdk: u32) -> Result<Box<[u8]>> {
    verify(apk_path, current_sdk)
}

/// Extracts the applicable v3.0 signer and APK sections for v4 digest compatibility.
pub(crate) fn extract_signer_and_apk_sections<R: Read + Seek>(
    apk: R,
    current_sdk: u32,
) -> Result<(Signer, ApkSections<R>)> {
    let mut sections = ApkSections::new(apk)?;
    let block = sections.find_signature(APK_SIGNATURE_SCHEME_V3_BLOCK_ID)?;
    let raw_signers = parse_raw_signers(block)?;
    let mut supported = Vec::new();
    for (index, raw) in raw_signers.into_iter().enumerate() {
        let (min_sdk, max_sdk) = raw_signer_sdk_range(&raw)
            .with_context(|| format!("Failed to parse v3 signer #{} SDK range", index + 1))?;
        if (min_sdk..=max_sdk).contains(&current_sdk) {
            supported.push(
                parse_signer(raw)
                    .with_context(|| format!("Failed to parse v3 signer #{}", index + 1))?,
            );
        }
    }
    ensure!(
        supported.len() == 1,
        "APK Signature Scheme V3 only supports one signer: {} signers found.",
        supported.len()
    );
    Ok((supported.pop().unwrap(), sections))
}

fn verify_block<R: Read + Seek>(
    sections: &mut ApkSections<R>,
    block: Bytes,
    kind: BlockKind,
    current_sdk: u32,
    expected_rotation_min_sdk: Option<u32>,
    verify_integrity: bool,
) -> Result<BlockVerification> {
    let raw_signers = parse_raw_signers(block)?;
    let mut verified = Vec::new();
    let mut rotation_min_sdk = expected_rotation_min_sdk;
    for (index, raw) in raw_signers.into_iter().enumerate() {
        let (min_sdk, max_sdk) = raw_signer_sdk_range(&raw).with_context(|| {
            format!(
                "Failed to parse APK Signature Scheme {:?} signer #{} SDK range",
                kind.id(),
                index + 1
            )
        })?;
        if !(min_sdk..=max_sdk).contains(&current_sdk) {
            if kind == BlockKind::V31 {
                update_minimum(&mut rotation_min_sdk, min_sdk);
            }
            continue;
        }

        let signer = parse_signer(raw).with_context(|| {
            format!("Failed to parse APK Signature Scheme {:?} signer #{}", kind.id(), index + 1)
        })?;
        let context = VerificationContext {
            block: kind,
            current_sdk,
            expected_rotation_min_sdk: rotation_min_sdk,
        };
        match signer.verify(sections, &context, verify_integrity)? {
            SignerVerification::Verified(signer, algorithm, digest) => {
                verified.push((signer, algorithm, digest));
            }
            SignerVerification::PlatformUnsupported => {
                update_minimum(&mut rotation_min_sdk, min_sdk);
            }
        }
    }

    if verified.is_empty() && kind == BlockKind::V31 {
        return Ok(BlockVerification::PlatformUnsupported(rotation_min_sdk));
    }
    ensure!(
        verified.len() == 1,
        "APK Signature Scheme V3 only supports one signer: {} signers found.",
        verified.len()
    );
    let (signer, algorithm, digest) = verified.pop().unwrap();
    Ok(BlockVerification::Verified(signer, algorithm, digest))
}

fn update_minimum(current: &mut Option<u32>, candidate: u32) {
    if current.map(|value| candidate < value).unwrap_or(true) {
        *current = Some(candidate);
    }
}

fn parse_raw_signers(mut block: Bytes) -> Result<Vec<LengthPrefixed<Bytes>>> {
    Ok(block.read::<RawSigners>()?.into_inner())
}

fn raw_signer_sdk_range(raw: &LengthPrefixed<Bytes>) -> Result<(u32, u32)> {
    let mut bytes = raw.slice(..);
    let _: LengthPrefixed<Bytes> = bytes.read()?;
    let min_sdk = bytes.read()?;
    let max_sdk = bytes.read()?;
    Ok((min_sdk, max_sdk))
}

fn parse_signer(raw: LengthPrefixed<Bytes>) -> Result<Signer> {
    let mut bytes = raw.into_inner();
    bytes.read()
}

fn signature_block_missing(error: &Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<io::Error>()
            .map(|error| error.kind() == io::ErrorKind::NotFound)
            .unwrap_or(false)
    })
}

impl Signer {
    /// Selects the signature with Android's strongest content-digest rank. If that algorithm is
    /// known but unavailable in this native verifier, verification fails closed.
    pub(crate) fn strongest_signature(&self) -> Result<&Signature> {
        let strongest = self
            .signatures
            .iter()
            .filter(|signature| signature.signature_algorithm_id.is_some())
            .reduce(|best, candidate| {
                if candidate.signature_algorithm_id.unwrap().content_digest_algorithm()
                    > best.signature_algorithm_id.unwrap().content_digest_algorithm()
                {
                    candidate
                } else {
                    best
                }
            })
            .context("No recognized APK signatures found")?;
        ensure!(
            strongest.signature_algorithm_id.unwrap().is_supported(),
            "No supported APK signatures found: strongest algorithm {:?} is not supported",
            strongest.signature_algorithm_id.unwrap()
        );
        Ok(strongest)
    }

    pub(crate) fn find_digest_by_algorithm(
        &self,
        algorithm_id: SignatureAlgorithmID,
    ) -> Result<Box<[u8]>> {
        let signed_data: SignedData = self.signed_data.slice(..).read()?;
        let digest = signed_data.find_digest_by_algorithm(algorithm_id)?;
        Ok(digest.digest.as_ref().to_vec().into_boxed_slice())
    }

    fn verify_signature(&self, strongest: &Signature) -> Result<SignedData> {
        let algorithm = strongest.signature_algorithm_id.context("Unsupported algorithm")?;
        ensure!(
            algorithm.verify_signature(
                &self.public_key,
                &self.signed_data,
                &strongest.signature
            )?,
            "Signature is invalid."
        );
        self.signed_data.slice(..).read()
    }

    fn verify<R: Read + Seek>(
        &self,
        sections: &mut ApkSections<R>,
        context: &VerificationContext,
        verify_integrity: bool,
    ) -> Result<SignerVerification> {
        let strongest = self.strongest_signature()?;
        let verified_signed_data = self.verify_signature(strongest)?;
        ensure!(
            self.sdk_range() == verified_signed_data.sdk_range(),
            "SDK versions mismatch between signed and unsigned in v3 signer block."
        );
        ensure!(
            self.signatures.iter().map(|signature| signature.signature_algorithm_id).eq(
                verified_signed_data.digests.iter().map(|digest| digest.signature_algorithm_id)
            ),
            "Signature algorithms don't match between digests and signatures records"
        );

        let algorithm = strongest.signature_algorithm_id.context("Unsupported algorithm")?;
        let digest = verified_signed_data.find_digest_by_algorithm(algorithm)?;
        if verify_integrity {
            let computed = sections.compute_digest(algorithm)?;
            ensure!(
                computed == digest.digest.as_ref(),
                "Digest mismatch: computed={:?} vs expected={:?}",
                hex::encode(&computed),
                hex::encode(digest.digest.as_ref()),
            );
        } else if algorithm.content_digest_algorithm()
            == ContentDigestAlgorithm::VerityChunkedSha256
        {
            sections.verify_verity_source_length(digest.digest.as_ref())?;
        }

        let mut certificate_chain = Vec::new();
        for (index, certificate) in verified_signed_data.certificates.iter().enumerate() {
            X509::from_der(certificate.as_ref())
                .with_context(|| format!("Failed to decode v3 certificate #{}", index + 1))?;
            certificate_chain.push(certificate.as_ref().to_vec().into_boxed_slice());
        }
        let certificate = certificate_chain.first().context("No certificates listed")?;
        let parsed_certificate = X509::from_der(certificate)?;
        let certificate_public_key =
            crate::v1::public_key_from_certificate(&parsed_certificate, certificate)?;
        ensure!(
            certificate_public_key.public_eq(&self.public_key),
            "Public key mismatch between certificate and signature record"
        );

        let proof_of_rotation = match verify_additional_attributes(
            &verified_signed_data.additional_attributes,
            certificate,
            self.min_sdk,
            context,
        )? {
            AdditionalAttributesVerification::Verified(lineage) => lineage,
            AdditionalAttributesVerification::PlatformUnsupported => {
                return Ok(SignerVerification::PlatformUnsupported);
            }
        };
        Ok(SignerVerification::Verified(
            VerifiedSigner::with_proof_of_rotation(
                certificate_chain,
                self.public_key.public_key_to_der()?.into_boxed_slice(),
                proof_of_rotation,
            ),
            algorithm.content_digest_algorithm(),
            digest.digest.as_ref().to_vec(),
        ))
    }
}

fn verify_additional_attributes(
    attributes: &[LengthPrefixed<Bytes>],
    current_certificate: &[u8],
    signer_min_sdk: u32,
    context: &VerificationContext,
) -> Result<AdditionalAttributesVerification> {
    let mut proof_of_rotation = None;
    for attribute in attributes {
        let mut attribute = attribute.slice(..);
        ensure!(attribute.remaining() >= 4, "v3 additional attribute has no ID");
        let id = attribute.get_u32_le();
        match id {
            PROOF_OF_ROTATION_ATTR_ID => {
                ensure!(
                    proof_of_rotation.is_none(),
                    "Encountered multiple Proof-of-rotation records"
                );
                let lineage = verify_proof_of_rotation(attribute)?;
                if let Some(terminal) = lineage.last() {
                    ensure!(
                        terminal.certificate_der() == current_certificate,
                        "Terminal certificate in Proof-of-rotation record does not match APK signing certificate"
                    );
                }
                proof_of_rotation = Some(lineage);
            }
            ROTATION_MIN_SDK_VERSION_ATTR_ID => {
                ensure!(
                    attribute.remaining() >= 4,
                    "Rotation minSdkVersion attribute has no value"
                );
                let value = attribute.get_u32_le();
                let expected = context.expected_rotation_min_sdk.with_context(|| {
                    format!(
                        "Expected a v3.1 signing block targeting SDK version {value}, but a v3.1 block was not found"
                    )
                })?;
                ensure!(
                    expected == value,
                    "Expected a v3.1 signing block targeting SDK version {value}, but the v3.1 block was targeting {expected}"
                );
            }
            ROTATION_ON_DEV_RELEASE_ATTR_ID => {
                // This project targets the Android 14 REL platform. On a release build, a v3.1
                // signer whose minimum equals the platform SDK and carries this attribute is for
                // the following development release and must fall back to v3.0.
                if context.block == BlockKind::V31 && context.current_sdk == signer_min_sdk {
                    return Ok(AdditionalAttributesVerification::PlatformUnsupported);
                }
            }
            _ => {}
        }
    }
    Ok(AdditionalAttributesVerification::Verified(proof_of_rotation))
}

pub(crate) fn verify_proof_of_rotation(mut proof: Bytes) -> Result<Vec<VerifiedPastSigner>> {
    ensure!(proof.remaining() >= 4, "Proof-of-rotation record has no version");
    let _version = proof.get_u32_le();
    let mut last_public_key: Option<PKey<pkey::Public>> = None;
    let mut last_signature_algorithm = None;
    let mut certificate_bytes = Vec::<Vec<u8>>::new();
    let mut result = Vec::new();

    while proof.has_remaining() {
        let mut level = proof.read::<LengthPrefixed<Bytes>>()?.into_inner();
        let signed_data = level.read::<LengthPrefixed<Bytes>>()?;
        let flags: u32 = level.read()?;
        let signature_algorithm: u32 = level.read()?;
        let signature = level.read::<LengthPrefixed<Bytes>>()?;

        if let (Some(public_key), Some(previous_algorithm)) =
            (&last_public_key, last_signature_algorithm)
        {
            let algorithm =
                SignatureAlgorithmID::from_u32(previous_algorithm).with_context(|| {
                    format!(
                        "Unsupported Proof-of-rotation signature algorithm {previous_algorithm:#x}"
                    )
                })?;
            ensure!(
                algorithm.verify_signature(public_key, &signed_data, &signature)?,
                "Unable to verify certificate in Proof-of-rotation record"
            );
        }

        let mut signed_data = signed_data.into_inner();
        let encoded_certificate = signed_data.read::<LengthPrefixed<Bytes>>()?.into_inner();
        let signed_signature_algorithm: u32 = signed_data.read()?;
        if let Some(previous_algorithm) = last_signature_algorithm {
            ensure!(
                previous_algorithm == signed_signature_algorithm,
                "Signing algorithm ID mismatch in Proof-of-rotation record"
            );
        }
        let encoded_certificate = encoded_certificate.to_vec();
        ensure!(
            !certificate_bytes.contains(&encoded_certificate),
            "Encountered duplicate entries in Proof-of-rotation record"
        );
        let certificate = X509::from_der(&encoded_certificate)
            .context("Failed to decode certificate in Proof-of-rotation record")?;
        let public_key =
            crate::v1::public_key_from_certificate(&certificate, &encoded_certificate)?;
        certificate_bytes.push(encoded_certificate.clone());
        result.push(VerifiedPastSigner::new(encoded_certificate.into_boxed_slice(), flags));
        last_public_key = Some(public_key);
        last_signature_algorithm = Some(signature_algorithm);
    }
    Ok(result)
}

impl ReadFromBytes for Signer {
    fn read_from_bytes(buf: &mut Bytes) -> Result<Self> {
        Ok(Self {
            signed_data: buf.read()?,
            min_sdk: buf.read()?,
            max_sdk: buf.read()?,
            signatures: buf.read()?,
            public_key: buf.read()?,
        })
    }
}

impl ReadFromBytes for SignedData {
    fn read_from_bytes(buf: &mut Bytes) -> Result<Self> {
        Ok(Self {
            digests: buf.read()?,
            certificates: buf.read()?,
            min_sdk: buf.read()?,
            max_sdk: buf.read()?,
            additional_attributes: buf.read()?,
        })
    }
}

impl ReadFromBytes for Signature {
    fn read_from_bytes(buf: &mut Bytes) -> Result<Self> {
        Ok(Self { signature_algorithm_id: buf.read()?, signature: buf.read()? })
    }
}

impl ReadFromBytes for Digest {
    fn read_from_bytes(buf: &mut Bytes) -> Result<Self> {
        Ok(Self { signature_algorithm_id: buf.read()?, digest: buf.read()? })
    }
}

impl ReadFromBytes for PKey<pkey::Public> {
    fn read_from_bytes(buf: &mut Bytes) -> Result<Self> {
        let raw_public_key = buf.read::<LengthPrefixed<Bytes>>()?;
        Ok(PKey::public_key_from_der(raw_public_key.as_ref())?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::io::Cursor;

    const V3_RSA_VERITY_APK: &[u8] = include_bytes!(
        "../../../../../../cts/hostsidetests/appsecurity/res/pkgsigverify/v4-digest-v3-Sha256withRSA-Verity.apk"
    );

    #[test]
    fn truncated_proof_of_rotation_is_rejected() {
        assert!(verify_proof_of_rotation(Bytes::new()).is_err());
        assert!(verify_proof_of_rotation(Bytes::from_static(&[1, 0, 0, 0, 8, 0, 0])).is_err());
    }

    #[test]
    fn verifies_v3_rsa_apk_verity_digest() {
        let result = verify_reader(Cursor::new(V3_RSA_VERITY_APK), 34).unwrap();
        assert_eq!(result.scheme(), SignatureScheme::V3);
        assert_eq!(result.signers().len(), 1);
    }

    #[test]
    #[ignore]
    fn verifies_android_14_cts_v31_and_rotation_fixture_matrix() {
        let fixture_dir = env::var_os("APKVERIFY_CTS_FIXTURE_DIR")
            .map(std::path::PathBuf::from)
            .expect("APKVERIFY_CTS_FIXTURE_DIR must name the CTS pkgsigverify directory");

        for name in [
            "v31-ec-p256_2-tgt-100001.apk",
            "v31-ec-p256_2-tgt-28-ec-p256_3-tgt-100001.apk",
            "v31-ec-p256_2-tgt-31-dev-release.apk",
            "v31-ec-p256_2-tgt-33-ec-p256-tgt-1-27-and-100001.apk",
            "v31-ec-p256_2-tgt-33-ec-p256-tgt-1-27.apk",
            "v31-ec-p256_2-tgt-33-ec-p256-tgt-100001.apk",
            "v31-ec-p256_2-tgt-33.apk",
        ] {
            let result = crate::verify_signatures(fixture_dir.join(name), 34)
                .unwrap_or_else(|error| panic!("v3.1 {name}: {error:#}"));
            assert_eq!(result.scheme(), SignatureScheme::V3, "{name}");
        }
        for name in ["v31-block-stripped-v3-attr-value-33.apk", "v31-ec-p256_2-tgt-33-modified.apk"]
        {
            assert!(
                crate::verify_signatures(fixture_dir.join(name), 34).is_err(),
                "{name} unexpectedly verified"
            );
        }

        for name in [
            "v3-rsa-pkcs1-sha256-2048-1-permcli-companion.apk",
            "v3-rsa-pkcs1-sha256-2048-1-permdef.apk",
            "v3-rsa-pkcs1-sha256-2048-1-sharedUid.apk",
            "v3-rsa-pkcs1-sha256-2048-1.apk",
            "v3-rsa-pkcs1-sha256-2048-1_P_and_2_Qplus.apk",
            "v3-rsa-pkcs1-sha256-2048-2-permcli-companion.apk",
            "v3-rsa-pkcs1-sha256-2048-2-permdef.apk",
            "v3-rsa-pkcs1-sha256-2048-2-sharedUid.apk",
            "v3-rsa-pkcs1-sha256-2048-2-with-por_1_2-full-and-roll-caps.apk",
            "v3-rsa-pkcs1-sha256-2048-2-with-por_1_2-full-caps-permcli-companion.apk",
            "v3-rsa-pkcs1-sha256-2048-2-with-por_1_2-full-caps-permdef.apk",
            "v3-rsa-pkcs1-sha256-2048-2-with-por_1_2-full-caps-sharedUid-companion.apk",
            "v3-rsa-pkcs1-sha256-2048-2-with-por_1_2-full-caps.apk",
            "v3-rsa-pkcs1-sha256-2048-2-with-por_1_2-no-perm-cap-permcli-companion.apk",
            "v3-rsa-pkcs1-sha256-2048-2-with-por_1_2-no-perm-cap-permdef.apk",
            "v3-rsa-pkcs1-sha256-2048-2-with-por_1_2-no-shUid-cap-sharedUid-companion.apk",
            "v3-rsa-pkcs1-sha256-2048-2-with_por_1_2-no-perm-cap-permdef-companion.apk",
            "v3-rsa-pkcs1-sha256-2048-2-with_por_1_2-permdef-companion.apk",
            "v3-rsa-pkcs1-sha256-2048-3-with-por_1_2_3-full-caps.apk",
            "v3-rsa-pkcs1-sha256-2048-3-with-por_2_3-full-caps.apk",
        ] {
            let result = crate::verify_signatures(fixture_dir.join(name), 34)
                .unwrap_or_else(|error| panic!("v3 proof-of-rotation {name}: {error:#}"));
            assert_eq!(result.scheme(), SignatureScheme::V3, "{name}");
        }
        for name in [
            "v3-rsa-pkcs1-sha256-2048-1_and_2.apk",
            "v3-rsa-pkcs1-sha256-2048-2-with-por_1_2_2-full-caps.apk",
            "v3-rsa-pkcs1-sha256-2048-3-with-por_1_2-full-caps.apk",
        ] {
            assert!(
                crate::verify_signatures(fixture_dir.join(name), 34).is_err(),
                "{name} unexpectedly verified"
            );
        }
    }
}

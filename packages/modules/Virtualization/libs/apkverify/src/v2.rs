/*
 * Copyright (C) 2026 The Android Open Source Project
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

//! APK Signature Scheme v2 verification.

use crate::algorithms::{ContentDigestAlgorithm, SignatureAlgorithmID};
use crate::bytes_ext::{BytesExt, LengthPrefixed, ReadFromBytes};
use crate::sigutil::ApkSections;
use crate::{SignatureScheme, VerifiedSignatures, VerifiedSigner};
use anyhow::{ensure, Context, Result};
use bytes::{Buf, Bytes};
use openssl::pkey::{self, PKey};
use openssl::x509::X509;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;

pub(crate) const APK_SIGNATURE_SCHEME_V2_BLOCK_ID: u32 = 0x7109871a;
const MAX_V2_SIGNERS: usize = 10;
const STRIPPING_PROTECTION_ATTR_ID: u32 = 0xbeeff00d;
const APK_SIGNATURE_SCHEME_V3_ID: u32 = 3;

type Signers = LengthPrefixed<Vec<LengthPrefixed<Signer>>>;

struct Signer {
    signed_data: LengthPrefixed<Bytes>,
    signatures: LengthPrefixed<Vec<LengthPrefixed<Signature>>>,
    public_key: PKey<pkey::Public>,
}

struct SignedData {
    digests: LengthPrefixed<Vec<LengthPrefixed<Digest>>>,
    certificates: LengthPrefixed<Vec<LengthPrefixed<Bytes>>>,
    additional_attributes: LengthPrefixed<Vec<LengthPrefixed<Bytes>>>,
}

struct Signature {
    signature_algorithm_id: Option<SignatureAlgorithmID>,
    signature: LengthPrefixed<Bytes>,
}

struct Digest {
    signature_algorithm_id: Option<SignatureAlgorithmID>,
    digest: LengthPrefixed<Bytes>,
}

pub(crate) fn verify_signatures<P: AsRef<Path>>(apk_path: P) -> Result<VerifiedSignatures> {
    let apk = File::open(apk_path.as_ref())?;
    verify_reader(apk)
}

pub(crate) fn verify_reader<R: Read + Seek>(apk: R) -> Result<VerifiedSignatures> {
    verify_reader_with_integrity(apk, true)
}

pub(crate) fn verify_reader_with_integrity<R: Read + Seek>(
    apk: R,
    verify_integrity: bool,
) -> Result<VerifiedSignatures> {
    let mut sections = ApkSections::new(apk)?;
    let mut block = sections.find_signature(APK_SIGNATURE_SCHEME_V2_BLOCK_ID)?;
    let signers = block.read::<Signers>()?.into_inner();
    ensure!(!signers.is_empty(), "No signers found in APK Signature Scheme v2 block");
    ensure!(
        signers.len() <= MAX_V2_SIGNERS,
        "APK Signature Scheme v2 only supports a maximum of {} signers, found {}",
        MAX_V2_SIGNERS,
        signers.len()
    );

    let mut verified = Vec::with_capacity(signers.len());
    let mut content_digests = BTreeMap::<ContentDigestAlgorithm, Vec<u8>>::new();
    for (index, signer) in signers.into_iter().enumerate() {
        let (signer, algorithm, expected_digest) = signer
            .into_inner()
            .verify()
            .with_context(|| format!("Failed to parse/verify v2 signer #{}", index + 1))?;
        let digest_algorithm = algorithm.content_digest_algorithm();
        if let Some(previous) = content_digests.insert(digest_algorithm, expected_digest.clone()) {
            ensure!(
                previous == expected_digest,
                "APK content digest does not match digest from a preceding v2 signer"
            );
        }
        if verify_integrity {
            let computed = sections.compute_digest(algorithm)?;
            ensure!(
                computed == expected_digest,
                "Digest mismatch: computed={} vs expected={}",
                hex::encode(computed),
                hex::encode(expected_digest)
            );
        } else if digest_algorithm == ContentDigestAlgorithm::VerityChunkedSha256 {
            sections.verify_verity_source_length(&expected_digest)?;
        }
        verified.push(signer);
    }
    Ok(VerifiedSignatures::new(
        SignatureScheme::V2,
        verified,
        if verify_integrity { content_digests } else { BTreeMap::new() },
    ))
}

impl Signer {
    fn strongest_signature(&self) -> Result<&Signature> {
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
            "Strongest APK signature algorithm {:?} is not supported",
            strongest.signature_algorithm_id.unwrap()
        );
        Ok(strongest)
    }

    fn verify(self) -> Result<(VerifiedSigner, SignatureAlgorithmID, Vec<u8>)> {
        let strongest = self.strongest_signature()?;
        let algorithm = strongest.signature_algorithm_id.context("Unsupported algorithm")?;
        ensure!(
            algorithm.verify_signature(
                &self.public_key,
                &self.signed_data,
                &strongest.signature
            )?,
            "Signature is invalid"
        );

        let signed_data: SignedData = self.signed_data.slice(..).read()?;
        ensure!(
            self.signatures
                .iter()
                .map(|value| value.signature_algorithm_id)
                .eq(signed_data.digests.iter().map(|value| value.signature_algorithm_id)),
            "Signature algorithms don't match between digests and signatures records"
        );
        let expected_digest = signed_data
            .digests
            .iter()
            .find(|digest| digest.signature_algorithm_id == Some(algorithm))
            .context("Digest not found for strongest signature algorithm")?
            .digest
            .as_ref()
            .to_vec();

        let mut certificate_chain = Vec::new();
        for (index, certificate) in signed_data.certificates.iter().enumerate() {
            X509::from_der(certificate.as_ref())
                .with_context(|| format!("Failed to decode v2 certificate #{}", index + 1))?;
            certificate_chain.push(certificate.as_ref().to_vec().into_boxed_slice());
        }
        let first = certificate_chain.first().context("No certificates listed")?;
        let certificate = X509::from_der(first)?;
        let certificate_public_key = crate::v1::public_key_from_certificate(&certificate, first)?;
        ensure!(
            certificate_public_key.public_eq(&self.public_key),
            "Public key mismatch between certificate and signature record"
        );
        verify_additional_attributes(&signed_data.additional_attributes)?;
        let public_key_der = self.public_key.public_key_to_der()?.into_boxed_slice();
        Ok((VerifiedSigner::new(certificate_chain, public_key_der), algorithm, expected_digest))
    }
}

fn verify_additional_attributes(attributes: &[LengthPrefixed<Bytes>]) -> Result<()> {
    for attribute in attributes {
        let mut attribute = attribute.slice(..);
        ensure!(attribute.remaining() >= 4, "v2 additional attribute has no ID");
        let id = attribute.get_u32_le();
        if id == STRIPPING_PROTECTION_ATTR_ID {
            ensure!(
                attribute.remaining() >= 4,
                "V2 Signature Scheme stripping-protection value is too short"
            );
            let indicated_scheme = attribute.get_u32_le();
            ensure!(
                indicated_scheme != APK_SIGNATURE_SCHEME_V3_ID,
                "V2 signature indicates APK Signature Scheme v3, but no v3 block was found"
            );
        }
    }
    Ok(())
}

impl ReadFromBytes for Signer {
    fn read_from_bytes(buf: &mut Bytes) -> Result<Self> {
        let signed_data = buf.read()?;
        let signatures = buf.read()?;
        let public_key = buf.read::<LengthPrefixed<Bytes>>()?;
        Ok(Self {
            signed_data,
            signatures,
            public_key: PKey::public_key_from_der(public_key.as_ref())?,
        })
    }
}

impl ReadFromBytes for SignedData {
    fn read_from_bytes(buf: &mut Bytes) -> Result<Self> {
        Ok(Self {
            digests: buf.read()?,
            certificates: buf.read()?,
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const V2_EC_VERITY_APK: &[u8] = include_bytes!(
        "../../../../../../cts/hostsidetests/appsecurity/res/pkgsigverify/v4-digest-v2-Sha256withEC-Verity.apk"
    );
    const V2_DSA_VERITY_APK: &[u8] = include_bytes!(
        "../../../../../../cts/hostsidetests/appsecurity/res/pkgsigverify/v4-digest-v2-Sha256withDSA-Verity.apk"
    );

    #[test]
    fn verifies_v2_multiple_signers_and_returns_verbatim_certificates() {
        let result = verify_signatures("tests/data/v2-only-two-signers.apk").unwrap();
        assert_eq!(result.scheme(), SignatureScheme::V2);
        assert_eq!(result.signers().len(), 2);
        for signer in result.signers() {
            assert!(!signer.signing_certificate_der().is_empty());
            assert!(!signer.public_key_der().is_empty());
            assert!(X509::from_der(signer.signing_certificate_der()).is_ok());
        }
    }

    #[test]
    fn verifies_v2_ec_apk_verity_digest_and_rejects_tampering() {
        let result = verify_reader(Cursor::new(V2_EC_VERITY_APK)).unwrap();
        assert_eq!(result.scheme(), SignatureScheme::V2);
        assert_eq!(result.signers().len(), 1);

        let mut tampered = V2_EC_VERITY_APK.to_vec();
        tampered[100] ^= 1;
        let certs_only = verify_reader_with_integrity(Cursor::new(&tampered), false).unwrap();
        assert_eq!(certs_only.signers(), result.signers());
        assert!(certs_only.protected_content_digests().is_empty());
        let error = verify_reader(Cursor::new(tampered)).unwrap_err();
        assert!(error.to_string().contains("Digest mismatch"), "{error:#}");
    }

    #[test]
    fn verifies_v2_dsa_apk_verity_signature() {
        let result = verify_reader(Cursor::new(V2_DSA_VERITY_APK)).unwrap();
        assert_eq!(result.scheme(), SignatureScheme::V2);
        assert_eq!(result.signers().len(), 1);
    }
}

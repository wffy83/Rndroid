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

//! Android 14 `android.util.apk.SourceStampVerifier` mechanical Native implementation.

use crate::algorithms::{ContentDigestAlgorithm, SignatureAlgorithmID};
use crate::bytes_ext::{BytesExt, LengthPrefixed};
use crate::sigutil::ApkSections;
use crate::VerifiedPastSigner;
use anyhow::{ensure, Context, Result};
use bytes::{Buf, BufMut, Bytes, BytesMut};
use num_traits::FromPrimitive;
use openssl::memcmp;
use openssl::pkey::{PKey, Public};
use openssl::sha::sha256;
use openssl::x509::X509;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read as IoRead;
use std::path::Path;
use zip::ZipArchive;

const APK_SIGNATURE_SCHEME_V2_BLOCK_ID: u32 = 0x7109_871a;
const APK_SIGNATURE_SCHEME_V3_BLOCK_ID: u32 = 0xf053_68c0;
const SOURCE_STAMP_BLOCK_ID: u32 = 0x6dff_800d;
const PROOF_OF_ROTATION_ATTR_ID: u32 = 0x9d63_03f7;

const VERSION_JAR_SIGNATURE_SCHEME: u32 = 1;
const VERSION_APK_SIGNATURE_SCHEME_V2: u32 = 2;
const VERSION_APK_SIGNATURE_SCHEME_V3: u32 = 3;
const CONTENT_DIGEST_SHA256: u32 = 4;

const SOURCE_STAMP_CERTIFICATE_HASH_ZIP_ENTRY_NAME: &str = "stamp-cert-sha256";
const JAR_MANIFEST: &str = "META-INF/MANIFEST.MF";

/// Result categories exposed by API-34's source-stamp verifier.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SourceStampVerification {
    /// The first APK without the certificate-hash ZIP entry, including APK ZIP read failures.
    Absent,
    /// A stamp was declared but its block, signatures, certificate, or lineage did not verify.
    PresentButUnverified,
    /// Every base/split APK carries the same verified stamp certificate and lineage.
    Verified {
        /// Verbatim current X.509 certificate DER.
        certificate_der: Box<[u8]>,
        /// Verified oldest-to-current proof-of-rotation certificates and flags.
        certificate_lineage: Vec<VerifiedPastSigner>,
    },
}

/// Verifies the source stamp of a base/split APK set in supplied Package order.
pub fn verify_source_stamp<P: AsRef<Path>>(apk_paths: &[P]) -> SourceStampVerification {
    let mut common: Option<(Box<[u8]>, Vec<VerifiedPastSigner>)> = None;
    for path in apk_paths {
        let (certificate_digest, manifest) = match read_stamp_zip_entries(path.as_ref()) {
            Ok(Some(entries)) => entries,
            Ok(None) | Err(_) => return SourceStampVerification::Absent,
        };
        let verified = match verify_one(path.as_ref(), &certificate_digest, manifest.as_deref()) {
            Ok(verified) => verified,
            Err(_) => return SourceStampVerification::PresentButUnverified,
        };
        if let Some((certificate, lineage)) = common.as_ref() {
            if certificate.as_ref() != verified.0.as_ref() || lineage != &verified.1 {
                return SourceStampVerification::PresentButUnverified;
            }
        } else {
            common = Some(verified);
        }
    }
    match common {
        Some((certificate_der, certificate_lineage)) => {
            SourceStampVerification::Verified { certificate_der, certificate_lineage }
        }
        // Package never supplies an empty base/split set, but an empty utility request has no
        // observable stamp rather than a fabricated certificate.
        None => SourceStampVerification::Absent,
    }
}

fn read_stamp_zip_entries(path: &Path) -> Result<Option<(Vec<u8>, Option<Vec<u8>>)>> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file).context("Failed to open APK as ZIP")?;
    let certificate_digest = match archive.by_name(SOURCE_STAMP_CERTIFICATE_HASH_ZIP_ENTRY_NAME) {
        Ok(mut entry) => {
            let mut bytes = Vec::new();
            IoRead::read_to_end(&mut entry, &mut bytes)?;
            bytes
        }
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let manifest = match archive.by_name(JAR_MANIFEST) {
        Ok(mut entry) => {
            let mut bytes = Vec::new();
            IoRead::read_to_end(&mut entry, &mut bytes)?;
            Some(bytes)
        }
        Err(zip::result::ZipError::FileNotFound) => None,
        Err(error) => return Err(error.into()),
    };
    Ok(Some((certificate_digest, manifest)))
}

fn verify_one(
    path: &Path,
    certificate_digest: &[u8],
    jar_manifest: Option<&[u8]>,
) -> Result<(Box<[u8]>, Vec<VerifiedPastSigner>)> {
    let mut sections = ApkSections::new(File::open(path)?)?;
    let signature_scheme_digests = signature_scheme_digests(&mut sections, jar_manifest)?;
    let mut stamp_block = sections.find_signature(SOURCE_STAMP_BLOCK_ID)?;
    let mut stamp_data = stamp_block.read::<LengthPrefixed<Bytes>>()?.into_inner();

    let certificate_der = stamp_data.read::<LengthPrefixed<Bytes>>()?.into_inner();
    let certificate =
        X509::from_der(&certificate_der).context("Invalid source-stamp certificate")?;
    ensure!(
        memcmp::eq(certificate_digest, &sha256(&certificate_der)),
        "Source-stamp certificate digest mismatch"
    );
    let public_key = crate::v1::public_key_from_certificate(&certificate, &certificate_der)?;

    let mut signed_schemes = stamp_data.read::<LengthPrefixed<Bytes>>()?.into_inner();
    let mut signatures_by_scheme = BTreeMap::new();
    while signed_schemes.has_remaining() {
        let mut scheme = signed_schemes.read::<LengthPrefixed<Bytes>>()?.into_inner();
        let scheme_id: u32 = scheme.read()?;
        signatures_by_scheme.insert(scheme_id, scheme);
    }
    for (scheme_id, digest) in signature_scheme_digests {
        let signatures = signatures_by_scheme
            .get(&scheme_id)
            .with_context(|| format!("No source-stamp signatures for scheme {scheme_id}"))?;
        let mut signatures = signatures.slice(..);
        let signatures = signatures.read::<LengthPrefixed<Bytes>>()?.into_inner();
        verify_stamp_signature(&digest, &public_key, signatures)?;
    }

    let mut lineage = Vec::new();
    if stamp_data.has_remaining() {
        let attribute_data = stamp_data.read::<LengthPrefixed<Bytes>>()?.into_inner();
        let attribute_signatures = stamp_data.read::<LengthPrefixed<Bytes>>()?.into_inner();
        verify_stamp_signature(&attribute_data, &public_key, attribute_signatures)?;
        lineage = verify_attributes(attribute_data, &certificate_der)?;
    }
    Ok((certificate_der.to_vec().into_boxed_slice(), lineage))
}

fn signature_scheme_digests(
    sections: &mut ApkSections<File>,
    jar_manifest: Option<&[u8]>,
) -> Result<BTreeMap<u32, Vec<u8>>> {
    let mut schemes = BTreeMap::new();
    match sections.find_signature(APK_SIGNATURE_SCHEME_V3_BLOCK_ID) {
        Ok(block) => {
            schemes.insert(VERSION_APK_SIGNATURE_SCHEME_V3, apk_content_digests(block)?);
        }
        Err(error) if crate::signature_block_missing(&error) => {}
        Err(error) => return Err(error),
    }
    match sections.find_signature(APK_SIGNATURE_SCHEME_V2_BLOCK_ID) {
        Ok(block) => {
            schemes.insert(VERSION_APK_SIGNATURE_SCHEME_V2, apk_content_digests(block)?);
        }
        Err(error) if crate::signature_block_missing(&error) => {}
        Err(error) => return Err(error),
    }
    if let Some(manifest) = jar_manifest {
        schemes.insert(
            VERSION_JAR_SIGNATURE_SCHEME,
            BTreeMap::from([(CONTENT_DIGEST_SHA256, sha256(manifest).to_vec())]),
        );
    }
    schemes
        .into_iter()
        .map(|(scheme, digests)| Ok((scheme, encode_apk_content_digests(digests)?)))
        .collect()
}

fn apk_content_digests(mut signature_block: Bytes) -> Result<BTreeMap<u32, Vec<u8>>> {
    let mut signers = signature_block.read::<LengthPrefixed<Bytes>>()?.into_inner();
    let mut result = BTreeMap::new();
    while signers.has_remaining() {
        let mut signer = signers.read::<LengthPrefixed<Bytes>>()?.into_inner();
        let mut signed_data = signer.read::<LengthPrefixed<Bytes>>()?.into_inner();
        let mut digests = signed_data.read::<LengthPrefixed<Bytes>>()?.into_inner();
        while digests.has_remaining() {
            let mut digest = digests.read::<LengthPrefixed<Bytes>>()?.into_inner();
            let raw_algorithm: u32 = digest.read()?;
            let content = digest.read::<LengthPrefixed<Bytes>>()?.into_inner();
            let Some(algorithm) = SignatureAlgorithmID::from_u32(raw_algorithm) else {
                continue;
            };
            result
                .insert(content_digest_id(algorithm.content_digest_algorithm()), content.to_vec());
        }
    }
    Ok(result)
}

fn content_digest_id(algorithm: ContentDigestAlgorithm) -> u32 {
    match algorithm {
        ContentDigestAlgorithm::ChunkedSha256 => 1,
        ContentDigestAlgorithm::ChunkedSha512 => 2,
        ContentDigestAlgorithm::VerityChunkedSha256 => 3,
    }
}

fn encode_apk_content_digests(digests: BTreeMap<u32, Vec<u8>>) -> Result<Vec<u8>> {
    let mut encoded = BytesMut::new();
    for (algorithm, digest) in digests {
        let record_length = 8usize
            .checked_add(digest.len())
            .context("Source-stamp digest record length overflow")?;
        encoded.put_u32_le(u32::try_from(record_length)?);
        encoded.put_u32_le(algorithm);
        encoded.put_u32_le(u32::try_from(digest.len())?);
        encoded.put_slice(&digest);
    }
    Ok(encoded.to_vec())
}

fn verify_stamp_signature(
    data: &[u8],
    public_key: &PKey<Public>,
    mut signatures: Bytes,
) -> Result<()> {
    let mut count = 0usize;
    let mut best: Option<(SignatureAlgorithmID, Bytes)> = None;
    while signatures.has_remaining() {
        count += 1;
        let mut signature = signatures.read::<LengthPrefixed<Bytes>>()?.into_inner();
        ensure!(signature.remaining() >= 8, "Source-stamp signature record is too short");
        let raw_algorithm: u32 = signature.read()?;
        let encoded = signature.read::<LengthPrefixed<Bytes>>()?.into_inner();
        let Some(algorithm) = SignatureAlgorithmID::from_u32(raw_algorithm) else {
            continue;
        };
        if best.as_ref().map_or(true, |(current, _)| {
            algorithm.content_digest_algorithm() > current.content_digest_algorithm()
        }) {
            best = Some((algorithm, encoded));
        }
    }
    let (algorithm, signature) = best.with_context(|| {
        if count == 0 {
            "No source-stamp signatures found"
        } else {
            "No supported source-stamp signatures found"
        }
    })?;
    ensure!(
        algorithm.verify_signature(public_key, data, &signature)?,
        "Source-stamp signature did not verify"
    );
    Ok(())
}

fn verify_attributes(
    mut attribute_data: Bytes,
    current_certificate: &[u8],
) -> Result<Vec<VerifiedPastSigner>> {
    let mut attributes = attribute_data.read::<LengthPrefixed<Bytes>>()?.into_inner();
    let mut proof = None;
    while attributes.has_remaining() {
        let mut attribute = attributes.read::<LengthPrefixed<Bytes>>()?.into_inner();
        let id: u32 = attribute.read()?;
        if id == PROOF_OF_ROTATION_ATTR_ID {
            ensure!(proof.is_none(), "Multiple source-stamp proof-of-rotation records");
            let lineage = crate::v3::verify_proof_of_rotation(attribute)?;
            if let Some(terminal) = lineage.last() {
                ensure!(
                    terminal.certificate_der() == current_certificate,
                    "Source-stamp proof-of-rotation terminal certificate mismatch"
                );
            }
            proof = Some(lineage);
        }
    }
    Ok(proof.unwrap_or_default())
}

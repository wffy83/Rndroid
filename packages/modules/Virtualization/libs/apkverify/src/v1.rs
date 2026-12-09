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

//! JAR/APK Signature Scheme v1 verification.
//!
//! This is a mechanical native translation of Android 14's `StrictJarFile`,
//! `StrictJarManifestReader`, and `StrictJarVerifier` package-install path.

use anyhow::{bail, ensure, Context, Result};
use openssl::bn::BigNum;
use openssl::hash::{Hasher, MessageDigest};
use openssl::memcmp;
use openssl::pkey::{self, PKey};
use openssl::rsa::Rsa;
use openssl::sign::Verifier;
use openssl::x509::X509;
use std::collections::{BTreeMap, BTreeSet};
#[cfg(test)]
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
#[cfg(test)]
use std::path::Path;
use zip::ZipArchive;

use crate::{SignatureScheme, VerifiedSignatures, VerifiedSigner};

const ANDROID_MANIFEST: &str = "AndroidManifest.xml";
const JAR_MANIFEST: &str = "META-INF/MANIFEST.MF";
const MAX_JAR_SIGNERS: usize = 10;
const MAX_META_ENTRY_SIZE: u64 = 64 * 1024 * 1024;
const MAX_ASN1_DEPTH: usize = 32;
const MAX_CMS_CERTIFICATES: usize = 1024;
const MAX_CMS_SIGNER_INFOS: usize = 1024;

const OID_PKCS7_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x01];
const OID_PKCS7_SIGNED_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x02];
const OID_CONTENT_TYPE: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x03];
const OID_MESSAGE_DIGEST: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x04];
const OID_RSA_ENCRYPTION: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];

#[derive(Clone, Copy, Eq, PartialEq)]
enum DigestAlgorithm {
    Md5,
    Sha1,
    Sha224,
    Sha256,
    Sha384,
    Sha512,
}

impl DigestAlgorithm {
    fn message_digest(self) -> MessageDigest {
        match self {
            Self::Md5 => MessageDigest::md5(),
            Self::Sha1 => MessageDigest::sha1(),
            Self::Sha224 => MessageDigest::sha224(),
            Self::Sha256 => MessageDigest::sha256(),
            Self::Sha384 => MessageDigest::sha384(),
            Self::Sha512 => MessageDigest::sha512(),
        }
    }
}

const JAR_DIGEST_ALGORITHMS: [(&str, DigestAlgorithm); 4] = [
    ("sha-512", DigestAlgorithm::Sha512),
    ("sha-384", DigestAlgorithm::Sha384),
    ("sha-256", DigestAlgorithm::Sha256),
    ("sha1", DigestAlgorithm::Sha1),
];

#[derive(Clone, Copy, Eq, PartialEq)]
enum KeyKind {
    Rsa,
    Ec,
    Dsa,
}

impl KeyKind {
    fn matches(self, key: &PKey<pkey::Public>) -> bool {
        matches!(
            (self, key.id()),
            (Self::Rsa, pkey::Id::RSA) | (Self::Ec, pkey::Id::EC) | (Self::Dsa, pkey::Id::DSA)
        )
    }
}

struct ArchiveEntry {
    index: usize,
    name: String,
    is_directory: bool,
}

struct JarSigner {
    signed_entries: BTreeSet<String>,
    certificate_chain_der: Vec<Box<[u8]>>,
    public_key_der: Box<[u8]>,
}

/// Verifies all non-META-INF entries using Android's JAR signature rules.
#[cfg(test)]
fn verify_signatures<P: AsRef<Path>>(apk_path: P) -> Result<VerifiedSignatures> {
    let apk = File::open(apk_path.as_ref())?;
    verify_reader(apk)
}

#[cfg(test)]
pub(crate) fn verify_reader<R: Read + Seek>(mut apk: R) -> Result<VerifiedSignatures> {
    verify_reader_with_integrity(&mut apk, true)
}

pub(crate) fn verify_reader_with_integrity<R: Read + Seek>(
    mut apk: R,
    verify_integrity: bool,
) -> Result<VerifiedSignatures> {
    let mut local_file_header = [0u8; 4];
    apk.read_exact(&mut local_file_header).context("APK has no ZIP Local File Header")?;
    ensure!(
        local_file_header == [0x50, 0x4b, 0x03, 0x04],
        "APK does not start with a ZIP Local File Header"
    );
    apk.seek(SeekFrom::Start(0))?;
    let mut archive = ZipArchive::new(apk).context("Failed to open APK as ZIP")?;
    ensure!(
        archive.offset() == 0,
        "Invalid APK ZIP: archive starts at offset {}",
        archive.offset()
    );

    let mut entries = Vec::with_capacity(archive.len());
    let mut entry_names = BTreeSet::new();
    let mut meta_entries = BTreeMap::<String, Vec<u8>>::new();
    let mut signature_blocks = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let name = entry.name().to_owned();
        ensure!(entry_names.insert(name.clone()), "Duplicate ZIP entry: {name}");
        let is_directory = entry.is_dir();
        if !is_directory && name.starts_with("META-INF/") {
            ensure!(
                entry.size() <= MAX_META_ENTRY_SIZE,
                "JAR metadata entry {name} is too large: {}",
                entry.size()
            );
            let mut bytes = Vec::with_capacity(entry.size() as usize);
            entry.read_to_end(&mut bytes)?;
            ensure!(bytes.len() as u64 == entry.size(), "JAR metadata entry {name} size mismatch");
            if is_signature_block(&name) {
                signature_blocks.push(name.clone());
            }
            meta_entries.insert(name.clone(), bytes);
        }
        entries.push(ArchiveEntry { index, name, is_directory });
    }

    let manifest_bytes = meta_entries.get(JAR_MANIFEST).context("JAR manifest is missing")?;
    let manifest = JarManifest::parse(manifest_bytes, true)?;
    for name in manifest.entries.keys() {
        ensure!(entry_names.contains(name), "File {name} in manifest does not exist");
    }
    ensure!(
        signature_blocks.len() <= MAX_JAR_SIGNERS,
        "APK Signature Scheme v1 only supports a maximum of {} signers",
        MAX_JAR_SIGNERS
    );

    let mut signers = Vec::new();
    for block_name in signature_blocks {
        if let Some(signer) = verify_signature_block(
            &block_name,
            &meta_entries,
            manifest_bytes,
            &manifest,
            verify_integrity,
        )? {
            signers.push(signer);
        }
    }
    ensure!(!signers.is_empty(), "APK has no verified JAR signing certificates");

    let manifest_entry = entries
        .iter()
        .find(|entry| entry.name == ANDROID_MANIFEST)
        .context("Package has no AndroidManifest.xml")?;
    let manifest_signers = verify_archive_entry(&mut archive, manifest_entry, &manifest, &signers)?;
    ensure!(
        !manifest_signers.is_empty(),
        "Package has no certificates at entry AndroidManifest.xml"
    );
    let expected_certificates = current_certificates(&manifest_signers);

    if verify_integrity {
        for entry in &entries {
            if entry.is_directory
                || entry.name.starts_with("META-INF/")
                || entry.name == ANDROID_MANIFEST
            {
                continue;
            }
            let entry_signers = verify_archive_entry(&mut archive, entry, &manifest, &signers)?;
            ensure!(
                !entry_signers.is_empty(),
                "Package has no certificates at entry {}",
                entry.name
            );
            ensure!(
                current_certificates(&entry_signers) == expected_certificates,
                "Package has mismatched certificates at entry {}",
                entry.name
            );
        }
    }

    let verified = manifest_signers
        .into_iter()
        .map(|signer| {
            VerifiedSigner::new(signer.certificate_chain_der.clone(), signer.public_key_der.clone())
        })
        .collect();
    Ok(VerifiedSignatures::new(SignatureScheme::V1, verified, BTreeMap::new()))
}

fn is_signature_block(name: &str) -> bool {
    name.ends_with(".DSA") || name.ends_with(".RSA") || name.ends_with(".EC")
}

fn verify_signature_block(
    block_name: &str,
    meta_entries: &BTreeMap<String, Vec<u8>>,
    manifest_bytes: &[u8],
    manifest: &JarManifest,
    verify_integrity: bool,
) -> Result<Option<JarSigner>> {
    let stem_end = block_name.rfind('.').expect("signature block extension");
    let signature_file = format!("{}.SF", &block_name[..stem_end]);
    let signature_file_bytes = match meta_entries.get(&signature_file) {
        Some(bytes) => bytes,
        None => return Ok(None),
    };
    let block = meta_entries.get(block_name).expect("enumerated signature block");
    let (certificate_chain_der, public_key_der) = CmsSignedData::parse(block)?
        .verify_first(signature_file_bytes)
        .with_context(|| format!("Failed to verify {signature_file}"))?;

    // StrictJarVerifier keeps the certificate but ignores an unparseable .SF file. Its entries
    // therefore remain unsigned and the package fails when AndroidManifest.xml is read.
    let signature_manifest = match JarManifest::parse(signature_file_bytes, false) {
        Ok(manifest) => manifest,
        Err(_) => return Ok(None),
    };
    if verify_integrity {
        enforce_signature_scheme_rollback_protection(&signature_file, &signature_manifest.main)?;
    }
    if signature_manifest.main.get("signature-version").is_none() {
        return Ok(None);
    }

    let created_by_signtool = signature_manifest
        .main
        .get("created-by")
        .map(|value| value.contains("signtool"))
        .unwrap_or(false);
    if manifest.main_end > 0 && !created_by_signtool {
        ensure!(
            verify_manifest_digest(
                &signature_manifest.main,
                "-digest-manifest-main-attributes",
                &manifest_bytes[..manifest.main_end],
                false,
                true,
            )?,
            "JAR failed verification of {signature_file}"
        );
    }

    let whole_suffix = if created_by_signtool { "-digest" } else { "-digest-manifest" };
    if !verify_manifest_digest(
        &signature_manifest.main,
        whole_suffix,
        manifest_bytes,
        false,
        false,
    )? {
        for (name, attributes) in &signature_manifest.entries {
            let chunk = match manifest.entries.get(name) {
                Some(section) => section.chunk,
                None => return Ok(None),
            };
            let mut end = chunk.end;
            if created_by_signtool
                && end >= chunk.start + 2
                && manifest_bytes[end - 1] == b'\n'
                && manifest_bytes[end - 2] == b'\n'
            {
                end -= 1;
            }
            ensure!(
                verify_manifest_digest(
                    &attributes.attributes,
                    "-digest",
                    &manifest_bytes[chunk.start..end],
                    false,
                    false,
                )?,
                "{signature_file} has invalid digest for {name}"
            );
        }
    }

    Ok(Some(JarSigner {
        signed_entries: signature_manifest.entries.keys().cloned().collect(),
        certificate_chain_der,
        public_key_der,
    }))
}

fn enforce_signature_scheme_rollback_protection(
    signature_file: &str,
    attributes: &Attributes,
) -> Result<()> {
    let Some(value) = attributes.get("x-android-apk-signed") else {
        return Ok(());
    };
    for token in value.split(',') {
        let Ok(scheme) = token.trim().parse::<u32>() else {
            continue;
        };
        ensure!(
            scheme != 2 && scheme != 3,
            "{signature_file} indicates a newer APK Signature Scheme, but no such signature was found. Signature stripped?"
        );
    }
    Ok(())
}

fn verify_archive_entry<'a, R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    entry: &ArchiveEntry,
    manifest: &JarManifest,
    signers: &'a [JarSigner],
) -> Result<Vec<&'a JarSigner>> {
    let section = manifest
        .entries
        .get(&entry.name)
        .with_context(|| format!("Manifest has no attributes for {}", entry.name))?;
    let (algorithm, encoded_digest) = select_entry_digest(&section.attributes)
        .with_context(|| format!("Manifest has no supported digest for {}", entry.name))?;

    let mut file = archive.by_index(entry.index)?;
    let mut hasher = Hasher::new(algorithm.message_digest())?;
    let mut buffer = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read])?;
        total += read as u64;
    }
    ensure!(total == file.size(), "Size mismatch while reading {}", entry.name);
    let digest = hasher.finish()?;
    let expected = decode_base64(encoded_digest.as_bytes())
        .with_context(|| format!("Invalid Base64 digest for {}", entry.name))?;
    ensure!(
        memcmp::eq(digest.as_ref(), &expected),
        "META-INF/MANIFEST.MF has invalid digest for {}",
        entry.name
    );

    Ok(signers.iter().filter(|signer| signer.signed_entries.contains(&entry.name)).collect())
}

fn current_certificates(signers: &[&JarSigner]) -> Vec<Vec<u8>> {
    let mut certificates: Vec<Vec<u8>> = signers
        .iter()
        .filter_map(|signer| signer.certificate_chain_der.first())
        .map(|certificate| certificate.to_vec())
        .collect();
    certificates.sort();
    certificates
}

fn select_entry_digest(attributes: &Attributes) -> Option<(DigestAlgorithm, &str)> {
    for (name, algorithm) in JAR_DIGEST_ALGORITHMS {
        if let Some(value) = attributes.get(&format!("{name}-digest")) {
            return Some((algorithm, value));
        }
    }
    None
}

fn verify_manifest_digest(
    attributes: &Attributes,
    suffix: &str,
    data: &[u8],
    _ignore_second_endline: bool,
    ignorable: bool,
) -> Result<bool> {
    for (name, algorithm) in JAR_DIGEST_ALGORITHMS {
        let Some(encoded) = attributes.get(&format!("{name}{suffix}")) else {
            continue;
        };
        let mut hasher = Hasher::new(algorithm.message_digest())?;
        hasher.update(data)?;
        let expected = hasher.finish()?;
        let actual = match decode_base64(encoded.as_bytes()) {
            Ok(value) => value,
            Err(_) => return Ok(false),
        };
        return Ok(memcmp::eq(expected.as_ref(), &actual));
    }
    Ok(ignorable)
}

#[derive(Clone, Copy)]
struct Chunk {
    start: usize,
    end: usize,
}

struct ManifestSection {
    attributes: Attributes,
    chunk: Chunk,
}

#[derive(Default)]
struct Attributes(BTreeMap<String, String>);

impl Attributes {
    fn insert(&mut self, name: String, value: String) -> Result<()> {
        validate_attribute_name(&name)?;
        self.0.insert(name.to_ascii_lowercase(), value);
        Ok(())
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.0.get(&name.to_ascii_lowercase()).map(String::as_str)
    }
}

struct JarManifest {
    main: Attributes,
    entries: BTreeMap<String, ManifestSection>,
    main_end: usize,
}

impl JarManifest {
    fn parse(bytes: &[u8], reject_duplicate_entries: bool) -> Result<Self> {
        let mut reader = ManifestReader::new(bytes);
        let mut main = Attributes::default();
        while let Some((name, value)) = reader.read_header()? {
            main.insert(name, value)?;
        }
        let main_end = reader.position();
        let mut entries = BTreeMap::<String, ManifestSection>::new();
        let mut mark = reader.position();
        while let Some((name, entry_name)) = reader.read_header()? {
            ensure!(name.eq_ignore_ascii_case("Name"), "Entry is not named");
            let previous = entries.remove(&entry_name);
            if reject_duplicate_entries {
                ensure!(
                    previous.is_none(),
                    "A jar verifier does not support more than one entry with the same name"
                );
            }
            let mut attributes = previous.map(|section| section.attributes).unwrap_or_default();
            while let Some((name, value)) = reader.read_header()? {
                attributes.insert(name, value)?;
            }
            let end = reader.position();
            entries.insert(
                entry_name,
                ManifestSection { attributes, chunk: Chunk { start: mark, end } },
            );
            mark = end;
        }
        Ok(Self { main, entries, main_end })
    }
}

struct ManifestReader<'a> {
    bytes: &'a [u8],
    position: usize,
    consecutive_line_breaks: usize,
}

impl<'a> ManifestReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0, consecutive_line_breaks: 0 }
    }

    fn position(&self) -> usize {
        self.position
    }

    fn read_header(&mut self) -> Result<Option<(String, String)>> {
        if self.consecutive_line_breaks > 1 {
            self.consecutive_line_breaks = 0;
            return Ok(None);
        }
        if self.position >= self.bytes.len() {
            return Ok(None);
        }
        let Some(name) = self.read_name()? else {
            // The reference manifest reader silently ignores a final unterminated line which has
            // no name separator.
            return Ok(None);
        };
        self.consecutive_line_breaks = 0;
        let value = self.read_value()?;
        if self.consecutive_line_breaks == 0 {
            return Ok(None);
        }
        Ok(Some((name, value)))
    }

    fn read_name(&mut self) -> Result<Option<String>> {
        let start = self.position;
        while self.position < self.bytes.len() {
            if self.bytes[self.position] != b':' {
                self.position += 1;
                continue;
            }
            let end = self.position;
            self.position += 1;
            ensure!(
                self.position < self.bytes.len() && self.bytes[self.position] == b' ',
                "Invalid value for manifest attribute"
            );
            self.position += 1;
            return Ok(Some(String::from_utf8_lossy(&self.bytes[start..end]).into_owned()));
        }
        Ok(None)
    }

    fn read_value(&mut self) -> Result<String> {
        let mut last_cr = false;
        let mut mark = self.position;
        let mut last = self.position;
        let mut value = Vec::new();
        while self.position < self.bytes.len() {
            let next = self.bytes[self.position];
            self.position += 1;
            match next {
                0 => bail!("NUL character in a manifest"),
                b'\n' => {
                    if last_cr {
                        last_cr = false;
                    } else {
                        self.consecutive_line_breaks += 1;
                    }
                    continue;
                }
                b'\r' => {
                    last_cr = true;
                    self.consecutive_line_breaks += 1;
                    continue;
                }
                b' ' if self.consecutive_line_breaks == 1 => {
                    value.extend_from_slice(&self.bytes[mark..last]);
                    mark = self.position;
                    self.consecutive_line_breaks = 0;
                    continue;
                }
                _ => {}
            }
            if self.consecutive_line_breaks >= 1 {
                self.position -= 1;
                break;
            }
            last = self.position;
        }
        value.extend_from_slice(&self.bytes[mark..last]);
        Ok(String::from_utf8_lossy(&value).into_owned())
    }
}

fn validate_attribute_name(name: &str) -> Result<()> {
    ensure!(!name.is_empty() && name.len() <= 70, "Invalid manifest attribute name: {name}");
    ensure!(
        name.bytes().all(|value| value.is_ascii_alphanumeric() || value == b'_' || value == b'-'),
        "Invalid manifest attribute name: {name}"
    );
    Ok(())
}

struct CmsSignedData {
    certificates: Vec<ParsedCertificate>,
    signers: Vec<CmsSignerInfo>,
}

struct ParsedCertificate {
    encoded: Box<[u8]>,
    public_key: PKey<pkey::Public>,
    policy: CertificatePolicy,
    serial: Vec<u8>,
    issuer: CanonicalName,
    subject: CanonicalName,
}

#[derive(Default)]
struct CertificatePolicy {
    unsupported_critical_extension: bool,
    key_usage_allows_signing: Option<bool>,
}

type CanonicalName = Vec<Vec<(Vec<u8>, Vec<u8>)>>;

struct CmsSignerInfo {
    issuer: CanonicalName,
    serial: Vec<u8>,
    digest_algorithm: DigestAlgorithm,
    key_kind: KeyKind,
    authenticated_attributes: Option<AuthenticatedAttributes>,
    signature: Vec<u8>,
}

struct AuthenticatedAttributes {
    signed_encoding: Vec<u8>,
    message_digest: Vec<u8>,
}

impl CmsSignedData {
    fn parse(input: &[u8]) -> Result<Self> {
        let (outer, trailing) = parse_tlv(input)?;
        ensure!(trailing.is_empty(), "Trailing data after PKCS#7 ContentInfo");
        outer.expect_tag(0x30, "PKCS#7 ContentInfo")?;
        let mut content_info = outer.value;
        let content_type = take_tlv(&mut content_info)?;
        content_type.expect_tag(0x06, "PKCS#7 content type")?;
        ensure!(content_type.value == OID_PKCS7_SIGNED_DATA, "PKCS#7 content is not SignedData");
        let signed_data_wrapper = take_tlv(&mut content_info)?;
        signed_data_wrapper.expect_tag(0xa0, "PKCS#7 SignedData wrapper")?;
        ensure!(content_info.is_empty(), "Extra PKCS#7 ContentInfo fields");

        let mut wrapper = signed_data_wrapper.value;
        let signed_data = take_tlv(&mut wrapper)?;
        signed_data.expect_tag(0x30, "PKCS#7 SignedData")?;
        ensure!(wrapper.is_empty(), "Extra data in PKCS#7 SignedData wrapper");
        let mut fields = signed_data.value;
        take_tlv(&mut fields)?.expect_tag(0x02, "PKCS#7 SignedData version")?;
        take_tlv(&mut fields)?.expect_tag(0x31, "PKCS#7 digest algorithms")?;
        let encapsulated = take_tlv(&mut fields)?;
        encapsulated.expect_tag(0x30, "PKCS#7 encapsulated content")?;
        let mut encapsulated_fields = encapsulated.value;
        let encapsulated_type = take_tlv(&mut encapsulated_fields)?;
        encapsulated_type.expect_tag(0x06, "PKCS#7 encapsulated content type")?;
        ensure!(encapsulated_type.value == OID_PKCS7_DATA, "PKCS#7 signed content is not data");
        if !encapsulated_fields.is_empty() {
            // StrictJarVerifier always supplies the external .SF bytes to PKCS7.verify. The Java
            // parser nevertheless permits an embedded ContentInfo value, which is ignored here
            // in the same way after validating its wrapper.
            take_tlv(&mut encapsulated_fields)?
                .expect_tag(0xa0, "PKCS#7 encapsulated content wrapper")?;
        }
        ensure!(encapsulated_fields.is_empty(), "Extra PKCS#7 encapsulated content fields");

        let mut certificates = Vec::new();
        if fields.first() == Some(&0xa0) {
            let certificate_set = take_tlv(&mut fields)?;
            let mut encoded_certificates = certificate_set.value;
            while !encoded_certificates.is_empty() {
                ensure!(
                    certificates.len() < MAX_CMS_CERTIFICATES,
                    "Too many certificates in PKCS#7 block"
                );
                let certificate = take_tlv(&mut encoded_certificates)?;
                if certificate.tag != 0x30 {
                    continue;
                }
                let parsed = X509::from_der(certificate.encoded)
                    .context("Failed to decode PKCS#7 X.509 certificate")?;
                let public_key = public_key_from_certificate(&parsed, certificate.encoded)?;
                let serial = normalize_integer(&parsed.serial_number().to_bn()?.to_vec());
                let issuer = canonical_name(&parsed.issuer_name().to_der()?)?;
                let subject = canonical_name(&parsed.subject_name().to_der()?)?;
                let policy = certificate_policy(certificate.encoded)?;
                certificates.push(ParsedCertificate {
                    encoded: certificate.encoded.to_vec().into_boxed_slice(),
                    public_key,
                    policy,
                    serial,
                    issuer,
                    subject,
                });
            }
        }
        if fields.first() == Some(&0xa1) {
            take_tlv(&mut fields)?;
        }
        let signer_set = take_tlv(&mut fields)?;
        signer_set.expect_tag(0x31, "PKCS#7 signer infos")?;
        ensure!(fields.is_empty(), "Extra fields in PKCS#7 SignedData");
        let mut encoded_signers = signer_set.value;
        let mut signers = Vec::new();
        while !encoded_signers.is_empty() {
            ensure!(signers.len() < MAX_CMS_SIGNER_INFOS, "Too many SignerInfos in PKCS#7 block");
            signers.push(CmsSignerInfo::parse(take_tlv(&mut encoded_signers)?)?);
        }
        Ok(Self { certificates, signers })
    }

    fn verify_first(self, signed_data: &[u8]) -> Result<(Vec<Box<[u8]>>, Box<[u8]>)> {
        ensure!(!self.signers.is_empty(), "PKCS#7 block contains no SignerInfo");
        for signer in &self.signers {
            if let Some(certificate_index) = signer.verify(&self.certificates, signed_data)? {
                let certificate = &self.certificates[certificate_index];
                let public_key_der = certificate.public_key.public_key_to_der()?.into_boxed_slice();
                let chain = build_certificate_chain(&self.certificates, certificate_index);
                return Ok((chain, public_key_der));
            }
        }
        bail!("Failed to verify signature: no verified SignerInfos")
    }

    fn verify_all(self, signed_data: &[u8]) -> Result<Vec<Vec<Box<[u8]>>>> {
        ensure!(!self.signers.is_empty(), "PKCS#7 block contains no SignerInfo");
        let mut chains = Vec::new();
        for signer in &self.signers {
            if let Some(certificate_index) = signer.verify(&self.certificates, signed_data)? {
                chains.push(build_certificate_chain(&self.certificates, certificate_index));
            }
        }
        ensure!(!chains.is_empty(), "Failed to verify signature: no verified SignerInfos");
        Ok(chains)
    }
}

pub(crate) fn verify_detached_cms(
    signature_der: &[u8],
    signed_data: &[u8],
) -> Result<Vec<Vec<Box<[u8]>>>> {
    CmsSignedData::parse(signature_der)?.verify_all(signed_data)
}

impl CmsSignerInfo {
    fn parse(signer: Tlv<'_>) -> Result<Self> {
        signer.expect_tag(0x30, "PKCS#7 SignerInfo")?;
        let mut fields = signer.value;
        take_tlv(&mut fields)?.expect_tag(0x02, "PKCS#7 SignerInfo version")?;
        let issuer_and_serial = take_tlv(&mut fields)?;
        issuer_and_serial.expect_tag(0x30, "PKCS#7 issuer and serial")?;
        let mut identifier = issuer_and_serial.value;
        let issuer = take_tlv(&mut identifier)?;
        issuer.expect_tag(0x30, "PKCS#7 signer issuer")?;
        let serial = take_tlv(&mut identifier)?;
        serial.expect_tag(0x02, "PKCS#7 signer serial")?;
        ensure!(identifier.is_empty(), "Extra PKCS#7 signer identifier fields");
        let digest_algorithm = digest_algorithm(take_tlv(&mut fields)?)?;
        let authenticated_attributes = if fields.first() == Some(&0xa0) {
            Some(parse_authenticated_attributes(take_tlv(&mut fields)?)?)
        } else {
            None
        };
        let key_kind = signature_key_kind(take_tlv(&mut fields)?)?;
        let signature = take_tlv(&mut fields)?;
        signature.expect_tag(0x04, "PKCS#7 encrypted digest")?;
        if fields.first() == Some(&0xa1) {
            take_tlv(&mut fields)?;
        }
        ensure!(fields.is_empty(), "Extra fields at end of PKCS#7 SignerInfo");
        Ok(Self {
            issuer: canonical_name(issuer.encoded)?,
            serial: normalize_integer(serial.value),
            digest_algorithm,
            key_kind,
            authenticated_attributes,
            signature: signature.value.to_vec(),
        })
    }

    fn verify(
        &self,
        certificates: &[ParsedCertificate],
        signed_data: &[u8],
    ) -> Result<Option<usize>> {
        let certificate_index = certificates.iter().position(|certificate| {
            certificate.serial == self.serial && certificate.issuer == self.issuer
        });
        let Some(certificate_index) = certificate_index else {
            return Ok(None);
        };
        let certificate = &certificates[certificate_index];
        ensure!(
            !certificate.policy.unsupported_critical_extension,
            "Certificate has unsupported critical extension(s)"
        );
        if let Some(allows_signing) = certificate.policy.key_usage_allows_signing {
            ensure!(allows_signing, "Key usage restricted: cannot be used for digital signatures");
        }
        let public_key = &certificate.public_key;
        ensure!(self.key_kind.matches(public_key), "PKCS#7 signature key type mismatch");
        ensure!(
            match self.key_kind {
                KeyKind::Rsa => true,
                KeyKind::Ec => self.digest_algorithm != DigestAlgorithm::Md5,
                KeyKind::Dsa => matches!(
                    self.digest_algorithm,
                    DigestAlgorithm::Sha1 | DigestAlgorithm::Sha224 | DigestAlgorithm::Sha256
                ),
            },
            "Unsupported PKCS#7 digest and key algorithm combination"
        );

        let signed_bytes = if let Some(attributes) = &self.authenticated_attributes {
            let mut hasher = Hasher::new(self.digest_algorithm.message_digest())?;
            hasher.update(signed_data)?;
            let digest = hasher.finish()?;
            if !memcmp::eq(digest.as_ref(), &attributes.message_digest) {
                return Ok(None);
            }
            attributes.signed_encoding.as_slice()
        } else {
            signed_data
        };
        let verified = if self.key_kind == KeyKind::Dsa {
            crate::algorithms::verify_dsa_signature(
                public_key,
                self.digest_algorithm.message_digest(),
                signed_bytes,
                &self.signature,
            )?
        } else {
            let mut verifier = Verifier::new(self.digest_algorithm.message_digest(), public_key)?;
            verifier.update(signed_bytes)?;
            verifier.verify(&self.signature)?
        };
        if !verified {
            return Ok(None);
        }
        Ok(Some(certificate_index))
    }
}

fn rsa_public_key_from_certificate(encoded_certificate: &[u8]) -> Result<PKey<pkey::Public>> {
    let (certificate, trailing) = parse_tlv(encoded_certificate)?;
    ensure!(trailing.is_empty(), "Trailing bytes after X.509 certificate");
    certificate.expect_tag(0x30, "X.509 certificate")?;
    let mut certificate_fields = certificate.value;
    let tbs_certificate = take_tlv(&mut certificate_fields)?;
    tbs_certificate.expect_tag(0x30, "X.509 TBSCertificate")?;

    let mut fields = tbs_certificate.value;
    if fields.first() == Some(&0xa0) {
        take_tlv(&mut fields)?;
    }
    take_tlv(&mut fields)?.expect_tag(0x02, "X.509 serial number")?;
    take_tlv(&mut fields)?.expect_tag(0x30, "X.509 signature algorithm")?;
    take_tlv(&mut fields)?.expect_tag(0x30, "X.509 issuer")?;
    take_tlv(&mut fields)?.expect_tag(0x30, "X.509 validity")?;
    take_tlv(&mut fields)?.expect_tag(0x30, "X.509 subject")?;
    let subject_public_key_info = take_tlv(&mut fields)?;
    subject_public_key_info.expect_tag(0x30, "X.509 SubjectPublicKeyInfo")?;

    let mut public_key_fields = subject_public_key_info.value;
    let algorithm = take_tlv(&mut public_key_fields)?;
    ensure!(
        algorithm_oid(algorithm)? == OID_RSA_ENCRYPTION,
        "X.509 fallback public key is not RSA"
    );
    let public_key_bits = take_tlv(&mut public_key_fields)?;
    public_key_bits.expect_tag(0x03, "X.509 subjectPublicKey")?;
    ensure!(public_key_fields.is_empty(), "Extra X.509 SubjectPublicKeyInfo fields");
    ensure!(public_key_bits.value.first() == Some(&0), "RSA subjectPublicKey has unused bits");

    let (rsa_key, trailing) = parse_tlv(&public_key_bits.value[1..])?;
    ensure!(trailing.is_empty(), "Trailing bytes after RSA public key");
    rsa_key.expect_tag(0x30, "RSA public key")?;
    let mut rsa_fields = rsa_key.value;
    let modulus = take_tlv(&mut rsa_fields)?;
    modulus.expect_tag(0x02, "RSA modulus")?;
    let exponent = take_tlv(&mut rsa_fields)?;
    exponent.expect_tag(0x02, "RSA public exponent")?;
    ensure!(rsa_fields.is_empty(), "Extra RSA public key fields");
    ensure!(
        modulus.value.first().map(|byte| byte & 0x80 != 0).unwrap_or(false),
        "RSA fallback modulus is not a legacy negative INTEGER"
    );
    ensure!(
        !exponent.value.is_empty() && exponent.value[0] & 0x80 == 0,
        "RSA public exponent is negative or empty"
    );

    let modulus = BigNum::from_slice(&normalize_integer(modulus.value))?;
    let exponent = BigNum::from_slice(&normalize_integer(exponent.value))?;
    ensure!(modulus.num_bits() > 0 && exponent.num_bits() > 0, "Invalid RSA public key");
    Ok(PKey::from_rsa(Rsa::from_public_components(modulus, exponent)?)?)
}

pub(crate) fn public_key_from_certificate(
    certificate: &X509,
    encoded_certificate: &[u8],
) -> Result<PKey<pkey::Public>> {
    match certificate.public_key() {
        Ok(public_key) => Ok(public_key),
        Err(error) => {
            // Android accepts legacy RSA certificates whose modulus INTEGER omitted the
            // positive-sign padding byte. Preserve the certificate bytes, but reconstruct the
            // verification key from the unsigned modulus bytes for all signing schemes.
            rsa_public_key_from_certificate(encoded_certificate)
                .with_context(|| format!("Failed to decode X.509 public key: {error}"))
        }
    }
}

fn certificate_policy(encoded_certificate: &[u8]) -> Result<CertificatePolicy> {
    let (certificate, trailing) = parse_tlv(encoded_certificate)?;
    ensure!(trailing.is_empty(), "Trailing bytes after X.509 certificate");
    certificate.expect_tag(0x30, "X.509 certificate")?;
    let mut certificate_fields = certificate.value;
    let tbs_certificate = take_tlv(&mut certificate_fields)?;
    tbs_certificate.expect_tag(0x30, "X.509 TBSCertificate")?;

    let mut fields = tbs_certificate.value;
    if fields.first() == Some(&0xa0) {
        take_tlv(&mut fields)?;
    }
    for description in [
        "X.509 serial number",
        "X.509 signature algorithm",
        "X.509 issuer",
        "X.509 validity",
        "X.509 subject",
        "X.509 SubjectPublicKeyInfo",
    ] {
        take_tlv(&mut fields).with_context(|| format!("Missing {description}"))?;
    }

    let mut extensions = None;
    while !fields.is_empty() {
        let field = take_tlv(&mut fields)?;
        if field.tag == 0xa3 {
            ensure!(extensions.is_none(), "Duplicate X.509 extensions field");
            extensions = Some(field);
        }
    }
    let Some(wrapper) = extensions else {
        return Ok(CertificatePolicy::default());
    };
    let mut wrapper_fields = wrapper.value;
    let extension_sequence = take_tlv(&mut wrapper_fields)?;
    extension_sequence.expect_tag(0x30, "X.509 extensions")?;
    ensure!(wrapper_fields.is_empty(), "Extra data in X.509 extensions wrapper");

    let mut encoded_extensions = extension_sequence.value;
    let mut unsupported_critical_extension = false;
    let mut key_usage_values = Vec::new();
    while !encoded_extensions.is_empty() {
        let extension = take_tlv(&mut encoded_extensions)?;
        extension.expect_tag(0x30, "X.509 extension")?;
        let mut extension_fields = extension.value;
        let oid = take_tlv(&mut extension_fields)?;
        oid.expect_tag(0x06, "X.509 extension OID")?;
        let critical = if extension_fields.first() == Some(&0x01) {
            let critical = take_tlv(&mut extension_fields)?;
            ensure!(critical.value.len() == 1, "Invalid X.509 extension critical flag");
            critical.value[0] != 0
        } else {
            false
        };
        let value = take_tlv(&mut extension_fields)?;
        value.expect_tag(0x04, "X.509 extension value")?;
        ensure!(extension_fields.is_empty(), "Extra X.509 extension fields");

        if critical && !is_supported_critical_extension(oid.value) {
            unsupported_critical_extension = true;
        }
        if oid.value == [0x55, 0x1d, 0x0f] {
            key_usage_values.push(value.value);
        }
    }
    let key_usage_allows_signing = if key_usage_values.len() == 1 {
        parse_key_usage(key_usage_values[0]).ok()
    } else {
        // Conscrypt's X509_get_ext_d2i path reports no keyUsage for duplicates.
        None
    };
    Ok(CertificatePolicy { unsupported_critical_extension, key_usage_allows_signing })
}

fn is_supported_critical_extension(oid: &[u8]) -> bool {
    matches!(
        oid,
        // keyUsage, subjectAltName, basicConstraints, nameConstraints,
        // certificatePolicies, policyMappings, policyConstraints, extendedKeyUsage,
        // and inhibitAnyPolicy.
        [0x55, 0x1d, 0x0f]
            | [0x55, 0x1d, 0x11]
            | [0x55, 0x1d, 0x13]
            | [0x55, 0x1d, 0x1e]
            | [0x55, 0x1d, 0x20]
            | [0x55, 0x1d, 0x21]
            | [0x55, 0x1d, 0x24]
            | [0x55, 0x1d, 0x25]
            | [0x55, 0x1d, 0x36]
    ) || oid == [0x60, 0x86, 0x48, 0x01, 0x86, 0xf8, 0x42, 0x01, 0x01]
}

fn parse_key_usage(encoded_value: &[u8]) -> Result<bool> {
    let (bits, trailing) = parse_tlv(encoded_value)?;
    ensure!(trailing.is_empty(), "Trailing data in X.509 keyUsage");
    bits.expect_tag(0x03, "X.509 keyUsage")?;
    let (&unused_bits, bytes) = bits.value.split_first().context("Empty X.509 keyUsage")?;
    ensure!(unused_bits <= 7, "Invalid X.509 keyUsage unused-bit count");
    if bytes.is_empty() {
        ensure!(unused_bits == 0, "Invalid empty X.509 keyUsage");
        return Ok(false);
    }
    if unused_bits > 0 {
        let unused_mask = (1u8 << unused_bits) - 1;
        ensure!(bytes.last().unwrap() & unused_mask == 0, "Non-zero unused X.509 keyUsage bits");
    }
    Ok(bytes[0] & 0xc0 != 0)
}

fn build_certificate_chain(
    certificates: &[ParsedCertificate],
    signer_index: usize,
) -> Vec<Box<[u8]>> {
    let mut chain = vec![certificates[signer_index].encoded.clone()];
    let mut issuer = certificates[signer_index].issuer.clone();
    if certificates[signer_index].subject == issuer {
        return chain;
    }
    let mut used = BTreeSet::from([signer_index]);
    loop {
        let Some((index, certificate)) = certificates
            .iter()
            .enumerate()
            .find(|(index, certificate)| !used.contains(index) && certificate.subject == issuer)
        else {
            break;
        };
        chain.push(certificate.encoded.clone());
        used.insert(index);
        if certificate.subject == certificate.issuer {
            break;
        }
        issuer = certificate.issuer.clone();
    }
    chain
}

fn digest_algorithm(algorithm_identifier: Tlv<'_>) -> Result<DigestAlgorithm> {
    let oid = algorithm_oid(algorithm_identifier)?;
    match oid {
        [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x02, 0x05] => Ok(DigestAlgorithm::Md5),
        [0x2b, 0x0e, 0x03, 0x02, 0x1a] => Ok(DigestAlgorithm::Sha1),
        [0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x04] => Ok(DigestAlgorithm::Sha224),
        [0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01] => Ok(DigestAlgorithm::Sha256),
        [0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02] => Ok(DigestAlgorithm::Sha384),
        [0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03] => Ok(DigestAlgorithm::Sha512),
        _ => bail!("Unsupported PKCS#7 digest algorithm: {}", hex::encode(oid)),
    }
}

fn signature_key_kind(algorithm_identifier: Tlv<'_>) -> Result<KeyKind> {
    let oid = algorithm_oid(algorithm_identifier)?;
    if oid.starts_with(&[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01]) {
        return Ok(KeyKind::Rsa);
    }
    if oid == [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01]
        || oid == [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x01]
        || oid.starts_with(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03])
    {
        return Ok(KeyKind::Ec);
    }
    if oid == [0x2a, 0x86, 0x48, 0xce, 0x38, 0x04, 0x01]
        || oid == [0x2a, 0x86, 0x48, 0xce, 0x38, 0x04, 0x03]
        || oid.starts_with(&[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x03])
    {
        return Ok(KeyKind::Dsa);
    }
    bail!("Unsupported PKCS#7 signature algorithm: {}", hex::encode(oid))
}

fn algorithm_oid(algorithm_identifier: Tlv<'_>) -> Result<&[u8]> {
    algorithm_identifier.expect_tag(0x30, "PKCS#7 AlgorithmIdentifier")?;
    let mut fields = algorithm_identifier.value;
    let oid = take_tlv(&mut fields)?;
    oid.expect_tag(0x06, "PKCS#7 algorithm OID")?;
    if !fields.is_empty() {
        take_tlv(&mut fields)?;
    }
    ensure!(fields.is_empty(), "Extra PKCS#7 AlgorithmIdentifier fields");
    Ok(oid.value)
}

fn parse_authenticated_attributes(attributes: Tlv<'_>) -> Result<AuthenticatedAttributes> {
    attributes.expect_tag(0xa0, "PKCS#7 authenticated attributes")?;
    ensure!(
        !attributes.indefinite,
        "Indefinite authenticated attributes cannot be used as signed DER"
    );
    let mut encoded_attributes = attributes.value;
    let mut seen = BTreeSet::<Vec<u8>>::new();
    let mut content_type = None;
    let mut message_digest = None;
    while !encoded_attributes.is_empty() {
        let attribute = take_tlv(&mut encoded_attributes)?;
        attribute.expect_tag(0x30, "PKCS#7 authenticated attribute")?;
        let mut fields = attribute.value;
        let oid = take_tlv(&mut fields)?;
        oid.expect_tag(0x06, "PKCS#7 authenticated attribute OID")?;
        ensure!(seen.insert(oid.value.to_vec()), "Duplicate PKCS#7 authenticated attribute");
        let values = take_tlv(&mut fields)?;
        values.expect_tag(0x31, "PKCS#7 authenticated attribute values")?;
        ensure!(fields.is_empty(), "Extra PKCS#7 authenticated attribute fields");
        if oid.value == OID_CONTENT_TYPE {
            let mut value = values.value;
            let content = take_tlv(&mut value)?;
            content.expect_tag(0x06, "PKCS#7 authenticated content type")?;
            ensure!(value.is_empty(), "Multiple PKCS#7 content type values");
            content_type = Some(content.value.to_vec());
        } else if oid.value == OID_MESSAGE_DIGEST {
            let mut value = values.value;
            let digest = take_tlv(&mut value)?;
            digest.expect_tag(0x04, "PKCS#7 authenticated message digest")?;
            ensure!(value.is_empty(), "Multiple PKCS#7 message digest values");
            message_digest = Some(digest.value.to_vec());
        }
    }
    ensure!(content_type.as_deref() == Some(OID_PKCS7_DATA), "PKCS#7 content type does not match");
    let message_digest =
        message_digest.context("PKCS#7 authenticated message digest is missing")?;
    let mut signed_encoding = attributes.encoded.to_vec();
    signed_encoding[0] = 0x31;
    Ok(AuthenticatedAttributes { signed_encoding, message_digest })
}

fn canonical_name(encoded: &[u8]) -> Result<CanonicalName> {
    let (name, trailing) = parse_tlv(encoded)?;
    ensure!(trailing.is_empty(), "Trailing data in X.509 name");
    name.expect_tag(0x30, "X.509 name")?;
    let mut rdns = name.value;
    let mut result = Vec::new();
    while !rdns.is_empty() {
        let rdn = take_tlv(&mut rdns)?;
        rdn.expect_tag(0x31, "X.509 relative distinguished name")?;
        let mut attributes = rdn.value;
        let mut canonical_attributes = Vec::new();
        while !attributes.is_empty() {
            let attribute = take_tlv(&mut attributes)?;
            attribute.expect_tag(0x30, "X.509 name attribute")?;
            let mut fields = attribute.value;
            let oid = take_tlv(&mut fields)?;
            oid.expect_tag(0x06, "X.509 name attribute OID")?;
            let value = take_tlv(&mut fields)?;
            ensure!(fields.is_empty(), "Extra X.509 name attribute fields");
            canonical_attributes.push((oid.value.to_vec(), canonical_name_value(value)?));
        }
        canonical_attributes.sort();
        result.push(canonical_attributes);
    }
    Ok(result)
}

fn canonical_name_value(value: Tlv<'_>) -> Result<Vec<u8>> {
    let text = match value.tag {
        0x0c => std::str::from_utf8(value.value)?.to_owned(),
        0x12 | 0x13 | 0x16 | 0x1a => value.value.iter().map(|byte| char::from(*byte)).collect(),
        0x14 => value.value.iter().map(|byte| char::from(*byte)).collect(),
        0x1e => {
            ensure!(value.value.len() % 2 == 0, "Invalid BMPString in X.509 name");
            let units =
                value.value.chunks_exact(2).map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]]));
            char::decode_utf16(units).collect::<std::result::Result<String, _>>()?
        }
        _ => {
            let mut raw = vec![value.tag];
            raw.extend_from_slice(value.value);
            return Ok(raw);
        }
    };
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    Ok(normalized.into_bytes())
}

fn normalize_integer(bytes: &[u8]) -> Vec<u8> {
    let mut start = 0;
    while start + 1 < bytes.len() && bytes[start] == 0 {
        start += 1;
    }
    bytes[start..].to_vec()
}

#[derive(Clone, Copy)]
struct Tlv<'a> {
    tag: u8,
    encoded: &'a [u8],
    value: &'a [u8],
    indefinite: bool,
}

impl Tlv<'_> {
    fn expect_tag(self, tag: u8, description: &str) -> Result<()> {
        ensure!(self.tag == tag, "Expected {description} tag {tag:#x}, found {:#x}", self.tag);
        Ok(())
    }
}

fn take_tlv<'a>(input: &mut &'a [u8]) -> Result<Tlv<'a>> {
    let (value, remaining) = parse_tlv(input)?;
    *input = remaining;
    Ok(value)
}

fn parse_tlv(input: &[u8]) -> Result<(Tlv<'_>, &[u8])> {
    parse_tlv_at_depth(input, 0)
}

fn parse_tlv_at_depth(input: &[u8], depth: usize) -> Result<(Tlv<'_>, &[u8])> {
    ensure!(depth <= MAX_ASN1_DEPTH, "ASN.1 nesting exceeds limit");
    ensure!(input.len() >= 2, "Truncated ASN.1 element header");
    let tag = input[0];
    ensure!(tag & 0x1f != 0x1f, "High-tag-number ASN.1 form is unsupported");
    let first_length = input[1];
    if first_length == 0x80 {
        ensure!(tag & 0x20 != 0, "Primitive ASN.1 element has indefinite length");
        let header_size = 2;
        let mut position = header_size;
        loop {
            ensure!(position + 2 <= input.len(), "Unterminated indefinite ASN.1 element");
            if input[position] == 0 && input[position + 1] == 0 {
                let end = position + 2;
                return Ok((
                    Tlv {
                        tag,
                        encoded: &input[..end],
                        value: &input[header_size..position],
                        indefinite: true,
                    },
                    &input[end..],
                ));
            }
            let (_, remaining) = parse_tlv_at_depth(&input[position..], depth + 1)?;
            let consumed = input[position..].len() - remaining.len();
            ensure!(consumed > 0, "ASN.1 parser made no progress");
            position = position.checked_add(consumed).context("ASN.1 length overflow")?;
        }
    }

    let (header_size, length) = if first_length & 0x80 == 0 {
        (2usize, first_length as usize)
    } else {
        let length_bytes = (first_length & 0x7f) as usize;
        ensure!(
            (1..=std::mem::size_of::<usize>()).contains(&length_bytes),
            "ASN.1 length field is out of range"
        );
        ensure!(input.len() >= 2 + length_bytes, "Truncated ASN.1 length field");
        let mut length = 0usize;
        for byte in &input[2..2 + length_bytes] {
            length = length
                .checked_mul(256)
                .and_then(|value| value.checked_add(*byte as usize))
                .context("ASN.1 length overflow")?;
        }
        (2 + length_bytes, length)
    };
    let end = header_size.checked_add(length).context("ASN.1 element length overflow")?;
    ensure!(end <= input.len(), "Truncated ASN.1 element value");
    Ok((
        Tlv { tag, encoded: &input[..end], value: &input[header_size..end], indefinite: false },
        &input[end..],
    ))
}

fn decode_base64(input: &[u8]) -> Result<Vec<u8>> {
    let padding = input.iter().rev().take_while(|byte| **byte == b'=').count();
    ensure!(padding <= 2, "Invalid Base64 padding");
    let data_len = input.len() - padding;
    ensure!(!input[..data_len].contains(&b'='), "Invalid Base64 padding position");
    if padding > 0 {
        ensure!(input.len() % 4 == 0, "Padded Base64 length is not a multiple of four");
        ensure!(data_len % 4 == 4 - padding, "Invalid Base64 padding length");
    } else {
        ensure!(data_len % 4 != 1, "Invalid unpadded Base64 length");
    }

    let mut output = Vec::with_capacity((data_len * 6) / 8);
    let mut accumulator = 0u32;
    let mut bits = 0usize;
    for byte in &input[..data_len] {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => bail!("Invalid Base64 character"),
        } as u32;
        accumulator = (accumulator << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push((accumulator >> bits) as u8);
            accumulator &= (1u32 << bits).wrapping_sub(1);
        }
    }
    ensure!(accumulator == 0, "Non-zero unused bits in Base64 value");
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::fs;
    use std::io::Cursor;

    const RSA_APK: &[u8] = include_bytes!(
        "../../../../../../cts/hostsidetests/appsecurity/res/pkgsigverify/v1-only-with-rsa-pkcs1-sha256-1.2.840.113549.1.1.11-2048.apk"
    );
    const EC_APK: &[u8] = include_bytes!(
        "../../../../../../cts/hostsidetests/appsecurity/res/pkgsigverify/v1-only-with-ecdsa-sha256-1.2.840.10045.4.3.2-p256.apk"
    );
    const DSA_APK: &[u8] = include_bytes!(
        "../../../../../../cts/hostsidetests/appsecurity/res/pkgsigverify/v1-only-with-dsa-sha256-2.16.840.1.101.3.4.3.2-2048.apk"
    );
    const TWO_SIGNERS_APK: &[u8] = include_bytes!(
        "../../../../../../cts/hostsidetests/appsecurity/res/pkgsigverify/v1-only-two-signers.apk"
    );
    const TAMPERED_APK: &[u8] = include_bytes!(
        "../../../../../../cts/hostsidetests/appsecurity/res/pkgsigverify/v1-only-with-tampered-classes-dex.apk"
    );
    const V2_STRIPPED_APK: &[u8] = include_bytes!(
        "../../../../../../cts/hostsidetests/appsecurity/res/pkgsigverify/v2-stripped.apk"
    );
    const CERT_BAG_APK: &[u8] = include_bytes!(
        "../../../../../../cts/hostsidetests/appsecurity/res/pkgsigverify/v1-only-pkcs7-cert-bag-first-cert-not-used.apk"
    );
    const NON_DER_CERT_APK: &[u8] = include_bytes!(
        "../../../../../../cts/hostsidetests/appsecurity/res/pkgsigverify/v1-only-with-rsa-1024-cert-not-der.apk"
    );

    fn verify(bytes: &[u8]) -> Result<VerifiedSignatures> {
        verify_reader(Cursor::new(bytes))
    }

    fn verify_single_signer(apk: &[u8]) {
        let result = verify(apk).unwrap();
        assert_eq!(result.scheme(), SignatureScheme::V1);
        assert_eq!(result.signers().len(), 1);
        assert!(!result.signers()[0].signing_certificate_der().is_empty());
    }

    #[test]
    fn verifies_rsa_v1_signature() {
        verify_single_signer(RSA_APK);
    }

    #[test]
    fn verifies_ec_v1_signature() {
        verify_single_signer(EC_APK);
    }

    #[test]
    fn verifies_dsa_v1_signature() {
        verify_single_signer(DSA_APK);
    }

    #[test]
    fn verifies_multiple_signers_and_selects_signer_certificate_from_bag() {
        assert_eq!(verify(TWO_SIGNERS_APK).unwrap().signers().len(), 2);
        assert_eq!(verify(CERT_BAG_APK).unwrap().signers().len(), 1);
    }

    #[test]
    fn preserves_non_der_certificate_encoding() {
        let result = verify(NON_DER_CERT_APK).unwrap();
        assert_eq!(result.signers().len(), 1);
        assert!(!result.signers()[0].signing_certificate_der().is_empty());
    }

    #[test]
    fn rejects_entry_tampering_and_signature_scheme_stripping() {
        let tampered = verify(TAMPERED_APK).unwrap_err();
        assert!(format!("{tampered:#}").contains("invalid digest"));
        assert_eq!(
            verify_reader_with_integrity(Cursor::new(TAMPERED_APK), false).unwrap().scheme(),
            SignatureScheme::V1
        );
        let stripped = verify(V2_STRIPPED_APK).unwrap_err();
        assert!(format!("{stripped:#}").contains("Signature stripped"));
    }

    #[test]
    fn manifest_parser_rejects_nul_and_duplicate_named_sections() {
        assert!(JarManifest::parse(b"Manifest-Version: 1\0\n\n", true).is_err());
        let duplicate = b"Manifest-Version: 1\n\nName: a\nX: 1\n\nName: a\nX: 2\n\n";
        assert!(JarManifest::parse(duplicate, true).is_err());
        let trailing = b"Manifest-Version: 1\n\nName: a\nX: 1\n\nunterminated";
        assert!(JarManifest::parse(trailing, true).unwrap().entries.contains_key("a"));
    }

    #[test]
    fn asn1_and_base64_bounds_are_fail_closed() {
        assert!(parse_tlv(&[0x30, 0x80, 0x02, 0x01, 0x01]).is_err());
        assert!(parse_tlv(&[0x1f, 0x01, 0x00]).is_err());
        assert_eq!(decode_base64(b"YQ==").unwrap(), b"a");
        assert_eq!(decode_base64(b"YWI").unwrap(), b"ab");
        assert!(decode_base64(b"Y===").is_err());
    }

    fn der(tag: u8, value: &[u8]) -> Vec<u8> {
        let mut encoded = vec![tag];
        if value.len() < 128 {
            encoded.push(value.len() as u8);
        } else {
            assert!(value.len() <= u16::MAX as usize);
            encoded.push(0x82);
            encoded.extend_from_slice(&(value.len() as u16).to_be_bytes());
        }
        encoded.extend_from_slice(value);
        encoded
    }

    fn test_certificate_with_extensions(extensions: &[Vec<u8>]) -> Vec<u8> {
        let mut tbs = der(0x02, &[1]);
        for tag in [0x30, 0x30, 0x30, 0x30, 0x30] {
            tbs.extend_from_slice(&der(tag, &[]));
        }
        let extension_values: Vec<u8> = extensions.iter().flatten().copied().collect();
        tbs.extend_from_slice(&der(0xa3, &der(0x30, &extension_values)));
        der(0x30, &der(0x30, &tbs))
    }

    fn test_extension(oid: &[u8], critical: bool, value: &[u8]) -> Vec<u8> {
        let mut extension = der(0x06, oid);
        if critical {
            extension.extend_from_slice(&der(0x01, &[0xff]));
        }
        extension.extend_from_slice(&der(0x04, value));
        der(0x30, &extension)
    }

    #[test]
    fn enforces_signing_key_usage_and_unsupported_critical_extensions() {
        let digital_signature = test_extension(&[0x55, 0x1d, 0x0f], true, &der(0x03, &[7, 0x80]));
        let policy =
            certificate_policy(&test_certificate_with_extensions(&[digital_signature])).unwrap();
        assert!(!policy.unsupported_critical_extension);
        assert_eq!(policy.key_usage_allows_signing, Some(true));

        let key_encipherment = test_extension(&[0x55, 0x1d, 0x0f], false, &der(0x03, &[5, 0x20]));
        let policy =
            certificate_policy(&test_certificate_with_extensions(&[key_encipherment])).unwrap();
        assert_eq!(policy.key_usage_allows_signing, Some(false));

        let unknown = test_extension(&[0x2a, 0x03], true, &der(0x05, &[]));
        let policy = certificate_policy(&test_certificate_with_extensions(&[unknown])).unwrap();
        assert!(policy.unsupported_critical_extension);
    }

    #[test]
    #[ignore]
    fn verifies_android_14_cts_signature_fixture_matrix() {
        let fixture_dir = env::var_os("APKVERIFY_CTS_FIXTURE_DIR")
            .map(std::path::PathBuf::from)
            .expect("APKVERIFY_CTS_FIXTURE_DIR must name the CTS pkgsigverify directory");
        let mut algorithm_fixture_count = 0;
        let mut failures = Vec::new();
        for entry in fs::read_dir(&fixture_dir).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            let name = name.to_str().unwrap();
            let supported_algorithm_fixture = name.starts_with("v1-only-with-rsa-pkcs1-")
                || name.starts_with("v1-only-with-ecdsa-")
                || name.starts_with("v1-only-with-dsa-sha1-")
                || name.starts_with("v1-only-with-dsa-sha224-")
                || name.starts_with("v1-only-with-dsa-sha256-");
            if !supported_algorithm_fixture {
                continue;
            }
            algorithm_fixture_count += 1;
            if let Err(error) = verify_signatures(entry.path()) {
                failures.push(format!("{name}: {error:#}"));
            }
        }
        assert_eq!(algorithm_fixture_count, 120);
        assert!(failures.is_empty(), "{}", failures.join("\n"));

        let mut unsupported_dsa_fixture_count = 0;
        for entry in fs::read_dir(&fixture_dir).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            let name = name.to_str().unwrap();
            if !name.starts_with("v1-only-with-dsa-sha384-")
                && !name.starts_with("v1-only-with-dsa-sha512-")
            {
                continue;
            }
            unsupported_dsa_fixture_count += 1;
            assert!(verify_signatures(entry.path()).is_err(), "{name} unexpectedly verified");
        }
        assert_eq!(unsupported_dsa_fixture_count, 6);

        for name in [
            "v1-only-two-signers.apk",
            "v1-only-negative-modulus.apk",
            "v1-only-pkcs7-cert-bag-first-cert-not-used.apk",
            "v1-only-with-rsa-1024.apk",
            "v1-only-with-rsa-1024-cert-not-der.apk",
            "v1-only-max-sized-eocd-comment.apk",
            "v1-only-ephemeral.apk",
            "v1-ec-p256-two-signers-targetSdk-30.apk",
            "v1-with-apk-sig-block-but-without-apk-sig-scheme-v2-block.apk",
        ] {
            verify_signatures(fixture_dir.join(name))
                .unwrap_or_else(|error| panic!("{name}: {error:#}"));
        }

        for name in [
            "v1-only-with-tampered-classes-dex.apk",
            "v2-stripped.apk",
            "v2-stripped-with-ignorable-signing-schemes.apk",
            "v1-only-starts-with-00000000-magic.apk",
            "v1-only-starts-with-dex-magic.apk",
        ] {
            assert!(
                verify_signatures(fixture_dir.join(name)).is_err(),
                "{name} unexpectedly verified"
            );
        }

        let canonical = verify_signatures(fixture_dir.join("v1-only-with-rsa-1024.apk")).unwrap();
        let non_der =
            verify_signatures(fixture_dir.join("v1-only-with-rsa-1024-cert-not-der.apk")).unwrap();
        assert_ne!(
            canonical.signers()[0].signing_certificate_der(),
            non_der.signers()[0].signing_certificate_der()
        );

        let expected = verify_signatures(
            fixture_dir.join("v1-only-with-rsa-pkcs1-sha1-1.2.840.113549.1.1.1-2048.apk"),
        )
        .unwrap();
        let bag =
            verify_signatures(fixture_dir.join("v1-only-pkcs7-cert-bag-first-cert-not-used.apk"))
                .unwrap();
        assert_eq!(
            expected.signers()[0].signing_certificate_der(),
            bag.signers()[0].signing_certificate_der()
        );

        for name in [
            "v1-only-with-rsa-pkcs1-sha256-1.2.840.113549.1.1.11-2048.apk",
            "v1-with-apk-sig-block-but-without-apk-sig-scheme-v2-block.apk",
        ] {
            let result = crate::verify_signatures(fixture_dir.join(name), 34)
                .unwrap_or_else(|error| panic!("strongest-scheme {name}: {error:#}"));
            assert_eq!(result.scheme(), SignatureScheme::V1);
        }

        for (name, scheme) in [
            ("v1-only-negative-modulus.apk", SignatureScheme::V1),
            ("v2-only-negative-modulus.apk", SignatureScheme::V2),
            ("v3-only-negative-modulus.apk", SignatureScheme::V3),
        ] {
            let result = crate::verify_signatures(fixture_dir.join(name), 34)
                .unwrap_or_else(|error| panic!("negative-modulus {name}: {error:#}"));
            assert_eq!(result.scheme(), scheme);
        }

        let key_sizes = ["1024", "2048", "3072", "4096", "8192", "16384"];
        let ec_sizes = ["p256", "p384", "p521"];
        let mut v2_algorithm_fixture_count = 0;
        let mut v2_failures = Vec::new();
        for entry in fs::read_dir(&fixture_dir).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            let name = name.to_str().unwrap();
            let has_key_size =
                |sizes: &[&str]| sizes.iter().any(|size| name.ends_with(&format!("-{size}.apk")));
            let supported_algorithm_fixture = (name.starts_with("v2-only-with-dsa-sha256-")
                && has_key_size(&key_sizes[..3]))
                || (name.starts_with("v2-only-with-ecdsa-sha256-") && has_key_size(&ec_sizes))
                || (name.starts_with("v2-only-with-ecdsa-sha512-") && has_key_size(&ec_sizes))
                || (name.starts_with("v2-only-with-rsa-pkcs1-sha256-") && has_key_size(&key_sizes))
                || (name.starts_with("v2-only-with-rsa-pkcs1-sha512-") && has_key_size(&key_sizes))
                || (name.starts_with("v2-only-with-rsa-pss-sha256-") && has_key_size(&key_sizes))
                || (name.starts_with("v2-only-with-rsa-pss-sha512-")
                    && has_key_size(&key_sizes[1..]));
            if !supported_algorithm_fixture {
                continue;
            }
            v2_algorithm_fixture_count += 1;
            match crate::verify_signatures(entry.path(), 34) {
                Ok(result) if result.scheme() == SignatureScheme::V2 => {}
                Ok(result) => v2_failures
                    .push(format!("{name}: selected unexpected scheme {:?}", result.scheme())),
                Err(error) => v2_failures.push(format!("{name}: {error:#}")),
            }
        }
        assert_eq!(v2_algorithm_fixture_count, 32);
        assert!(v2_failures.is_empty(), "{}", v2_failures.join("\n"));

        for name in [
            "original.apk",
            "v2-only-unknown-pair-in-apk-sig-block.apk",
            "v2-only-with-ignorable-unsupported-sig-algs.apk",
            "two-signers.apk",
            "v2-only-two-signers.apk",
            "v2-only-max-sized-eocd-comment.apk",
            "v2-only-with-rsa-pkcs1-sha256-1024-cert-not-der.apk",
            "v2-only-ephemeral.apk",
            "v1-v2-ephemeral.apk",
        ] {
            let result = crate::verify_signatures(fixture_dir.join(name), 34)
                .unwrap_or_else(|error| panic!("v2 edge {name}: {error:#}"));
            assert_eq!(result.scheme(), SignatureScheme::V2, "{name}");
        }

        for name in [
            "v2-only-with-dsa-sha256-1024-sig-does-not-verify.apk",
            "v2-only-with-rsa-pkcs1-sha256-2048-sig-does-not-verify.apk",
            "v2-only-with-rsa-pss-sha256-2048-sig-does-not-verify.apk",
            "v2-only-with-ecdsa-sha256-p256-sig-does-not-verify.apk",
            "v2-only-with-rsa-pkcs1-sha512-4096-digest-mismatch.apk",
            "v2-only-with-ecdsa-sha256-p256-digest-mismatch.apk",
            "v2-only-wrong-apk-sig-block-magic.apk",
            "v2-only-garbage-between-cd-and-eocd.apk",
            "v2-only-truncated-cd.apk",
            "v2-only-apk-sig-block-size-mismatch.apk",
            "v2-only-signatures-and-digests-block-mismatch.apk",
            "v2-only-cert-and-public-key-mismatch.apk",
            "v2-only-no-certs-in-sig.apk",
            "two-signers-second-signer-v2-broken.apk",
            "v2-only-two-signers-second-signer-no-sig.apk",
            "v2-only-two-signers-second-signer-no-supported-sig.apk",
            "v2-only-starts-with-00000000-magic.apk",
            "v2-only-starts-with-dex-magic.apk",
            "v2-only-empty.apk",
        ] {
            assert!(
                crate::verify_signatures(fixture_dir.join(name), 34).is_err(),
                "{name} unexpectedly verified"
            );
        }
    }
}

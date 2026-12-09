// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Base/split APK signature verification for Package scan and reconciliation.
//!
//! Android's mature Rust `libapkverify` validates APK signing blocks and, for packages outside
//! verified system partitions, protected contents. This module binds those results to a package
//! cluster and to the current X.509 signer set persisted by Package settings.

use super::settings::CertificateBytes;
use super::settings::PackageSettingRecord;
use super::manifest::PackageManifest;
use openssl::x509::X509;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// Verified APK signing scheme for one base or split APK.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApkSignatureScheme {
    /// JAR/APK Signature Scheme v1.
    V1,
    /// APK Signature Scheme v2.
    V2,
    /// APK Signature Scheme v3.
    V3,
}

/// Fully verified current signer set for one package code path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedPackageSigning {
    apk_paths: Vec<PathBuf>,
    schemes: Vec<ApkSignatureScheme>,
    current_signing_certificates: Vec<CertificateBytes>,
    proof_of_rotation: Option<Vec<PastSigningCertificate>>,
}

impl VerifiedPackageSigning {
    /// Every verified base/split APK in stable path order.
    pub fn apk_paths(&self) -> &[PathBuf] {
        &self.apk_paths
    }

    /// Signing scheme used for each path at the corresponding index in `apk_paths`.
    pub fn schemes(&self) -> &[ApkSignatureScheme] {
        &self.schemes
    }

    /// Exact current X.509 signer certificate set in verbatim DER.
    pub fn current_signing_certificates(&self) -> &[CertificateBytes] {
        &self.current_signing_certificates
    }

    /// Base APK's verified oldest-to-current signing lineage, when v3 provides one.
    pub fn proof_of_rotation(&self) -> Option<&[PastSigningCertificate]> {
        self.proof_of_rotation.as_deref()
    }
}

/// Recreates AOSP's `new SigningDetails(ps.getSigningDetails())` cache hit. The caller must
/// establish the path, APK mtime and database-version conditions before using this value.
pub(crate) fn cached_package_signing(
    setting: &PackageSettingRecord,
    manifest: &PackageManifest,
) -> Result<VerifiedPackageSigning, SigningVerificationError> {
    let scheme = match setting.signing_scheme_version() {
        1 => ApkSignatureScheme::V1,
        2 => ApkSignatureScheme::V2,
        3 => ApkSignatureScheme::V3,
        version => return Err(SigningVerificationError::InvalidSettings(format!(
            "package {:?} has unknown cached signing scheme {version}", setting.name()
        ))),
    };
    validate_certificates(setting.current_signing_certificates())
        .map_err(SigningVerificationError::InvalidSettings)?;
    let apk_paths = std::iter::once(manifest.base_apk_path.clone())
        .chain(manifest.split_code_paths.values().cloned())
        .collect::<Vec<_>>();
    let past = setting.past_signing_certificates();
    let flags = setting.past_signing_certificate_flags();
    if past.len() != flags.len() {
        return Err(SigningVerificationError::InvalidSettings(format!(
            "package {:?} has mismatched signing lineage and capability counts", setting.name()
        )));
    }
    let proof_of_rotation = (!past.is_empty()).then(|| past.iter().zip(flags).map(
        |(certificate_der, flags)| PastSigningCertificate {
            certificate_der: certificate_der.clone(),
            flags: *flags,
        },
    ).collect());
    Ok(VerifiedPackageSigning {
        schemes: vec![scheme; apk_paths.len()],
        apk_paths,
        current_signing_certificates: setting.current_signing_certificates().to_vec(),
        proof_of_rotation,
    })
}

/// One certificate and its Android capability flags in a verified signing lineage.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PastSigningCertificate {
    certificate_der: CertificateBytes,
    flags: u32,
}

impl PastSigningCertificate {
    /// Verbatim X.509 certificate DER.
    pub fn certificate_der(&self) -> &[u8] {
        &self.certificate_der
    }

    /// Independent immutable holding without sharing this object's capability flags.
    pub fn shared_certificate_der(&self) -> CertificateBytes {
        self.certificate_der.clone()
    }

    /// `SigningDetails.CertCapabilities` granted to this lineage certificate.
    pub fn flags(&self) -> u32 {
        self.flags
    }
}

/// Package signing or code-path validation failure.
#[derive(Debug)]
pub enum SigningVerificationError {
    /// Code-path enumeration failed.
    Io(std::io::Error),
    /// Persisted Package signing state is malformed.
    InvalidSettings(String),
    /// Verified signing data for an APK is malformed.
    InvalidPackage {
        /// APK path containing malformed verified signer data.
        path: PathBuf,
        /// Validation failure detail.
        message: String,
    },
    /// APK signature or protected-content verification failed.
    Apk {
        /// APK path that failed cryptographic verification.
        path: PathBuf,
        /// Verifier failure detail.
        message: String,
    },
    /// A split or persisted package has a different current signer set.
    SignerMismatch {
        /// First APK path whose current signer set differs.
        path: PathBuf,
    },
}

impl fmt::Display for SigningVerificationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "package signing I/O: {error}"),
            Self::InvalidSettings(message) => {
                write!(formatter, "invalid persisted package signing: {message}")
            }
            Self::InvalidPackage { path, message } => {
                write!(
                    formatter,
                    "invalid APK signing data {}: {message}",
                    path.display()
                )
            }
            Self::Apk { path, message } => {
                write!(
                    formatter,
                    "APK signature verification {}: {message}",
                    path.display()
                )
            }
            Self::SignerMismatch { path } => {
                write!(
                    formatter,
                    "APK signer set does not match at {}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for SigningVerificationError {}

impl From<std::io::Error> for SigningVerificationError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

#[derive(Clone, Debug)]
struct VerifiedApkSignature {
    scheme: ApkSignatureScheme,
    certificates: Vec<CertificateBytes>,
    proof_of_rotation: Option<Vec<PastSigningCertificate>>,
}

/// Verifies every APK under a file or cluster code path and requires an exact current signer set
/// across the base and all splits.
pub fn verify_package_signing(
    code_path: &Path,
    current_sdk: u32,
) -> Result<VerifiedPackageSigning, SigningVerificationError> {
    verify_package_signing_with(code_path, current_sdk, |path, sdk| {
        verified_apk_signature(path, sdk, true)
    })
}

/// Collects authenticated certificates for an APK scanned from an already verified system
/// partition. Android's `PARSE_IS_SYSTEM_DIR` uses `unsafeGetCertsWithoutVerification`: v2/v3
/// verify their signed data, while v1 verifies the manifest entry; partition integrity covers
/// the APK contents without recomputing every APK's protected-content digest.
pub fn collect_system_package_signing(
    code_path: &Path,
    current_sdk: u32,
) -> Result<VerifiedPackageSigning, SigningVerificationError> {
    verify_package_signing_with(code_path, current_sdk, |path, sdk| {
        verified_apk_signature(path, sdk, false)
    })
}

/// Verifies a package code path and requires its current signer set to match `packages.xml`
/// exactly. Signer ordering is not significant, matching `SigningDetails.signaturesMatchExactly`.
pub fn verify_existing_package_signing(
    setting: &PackageSettingRecord,
    current_sdk: u32,
) -> Result<VerifiedPackageSigning, SigningVerificationError> {
    verify_existing_package_signing_with(setting, current_sdk, |path, sdk| {
        verified_apk_signature(path, sdk, true)
    })
}

fn verified_apk_signature(
    path: &Path,
    current_sdk: u32,
    verify_full: bool,
) -> Result<VerifiedApkSignature, String> {
    let result = if verify_full {
        apkverify::verify_signatures(path, current_sdk)
    } else {
        apkverify::verify_signatures_without_integrity(path, current_sdk)
    }
    .map_err(|error| error.to_string())?;
    let scheme = match result.scheme() {
        apkverify::SignatureScheme::V1 => ApkSignatureScheme::V1,
        apkverify::SignatureScheme::V2 => ApkSignatureScheme::V2,
        apkverify::SignatureScheme::V3 => ApkSignatureScheme::V3,
    };
    Ok(VerifiedApkSignature {
        scheme,
        certificates: result
            .signers()
            .iter()
            .map(|signer| CertificateBytes::new(signer.signing_certificate_der().to_vec()))
            .collect(),
        proof_of_rotation: result.signers().first().and_then(|signer| {
            signer.proof_of_rotation().map(|lineage| {
                lineage
                    .iter()
                    .map(|past| PastSigningCertificate {
                        certificate_der: CertificateBytes::new(past.certificate_der().to_vec()),
                        flags: past.flags(),
                    })
                    .collect()
            })
        }),
    })
}

fn verify_existing_package_signing_with<F>(
    setting: &PackageSettingRecord,
    current_sdk: u32,
    verify: F,
) -> Result<VerifiedPackageSigning, SigningVerificationError>
where
    F: FnMut(&Path, u32) -> Result<VerifiedApkSignature, String>,
{
    let expected = setting.current_signing_certificates();
    validate_certificates(expected).map_err(|message| {
        SigningVerificationError::InvalidSettings(format!(
            "package {:?}: {message}",
            setting.name()
        ))
    })?;
    let verified =
        verify_package_signing_with(Path::new(setting.code_path()), current_sdk, verify)?;
    if !signer_sets_match(expected, verified.current_signing_certificates()) {
        return Err(SigningVerificationError::SignerMismatch {
            path: verified.apk_paths()[0].clone(),
        });
    }
    Ok(verified)
}

fn verify_package_signing_with<F>(
    code_path: &Path,
    current_sdk: u32,
    mut verify: F,
) -> Result<VerifiedPackageSigning, SigningVerificationError>
where
    F: FnMut(&Path, u32) -> Result<VerifiedApkSignature, String>,
{
    let apk_paths = enumerate_apks(code_path)?;
    let mut schemes = Vec::with_capacity(apk_paths.len());
    let mut package_certificates: Option<Vec<CertificateBytes>> = None;
    let mut proof_of_rotation = None;
    for path in &apk_paths {
        let signature =
            verify(path, current_sdk).map_err(|message| SigningVerificationError::Apk {
                path: path.clone(),
                message,
            })?;
        validate_certificates(&signature.certificates).map_err(|message| {
            SigningVerificationError::InvalidPackage {
                path: path.clone(),
                message,
            }
        })?;
        if let Some(expected) = &package_certificates {
            if !signer_sets_match(expected, &signature.certificates) {
                return Err(SigningVerificationError::SignerMismatch { path: path.clone() });
            }
        } else {
            package_certificates = Some(signature.certificates);
            proof_of_rotation = signature.proof_of_rotation;
        }
        schemes.push(signature.scheme);
    }
    Ok(VerifiedPackageSigning {
        apk_paths,
        schemes,
        current_signing_certificates: package_certificates.expect("APK enumeration is non-empty"),
        proof_of_rotation,
    })
}

fn validate_certificates(certificates: &[CertificateBytes]) -> Result<(), String> {
    if certificates.is_empty() {
        return Err("current signer set is empty".to_owned());
    }
    for (index, certificate) in certificates.iter().enumerate() {
        X509::from_der(certificate)
            .map_err(|error| format!("current signer #{} is not X.509 DER: {error}", index + 1))?;
        if certificates[..index].contains(certificate) {
            return Err(format!("current signer #{} is duplicated", index + 1));
        }
    }
    Ok(())
}

fn signer_sets_match(left: &[CertificateBytes], right: &[CertificateBytes]) -> bool {
    left.len() == right.len()
        && left.iter().all(|certificate| right.contains(certificate))
        && right.iter().all(|certificate| left.contains(certificate))
}

fn enumerate_apks(code_path: &Path) -> Result<Vec<PathBuf>, SigningVerificationError> {
    let metadata = fs::metadata(code_path)?;
    if metadata.is_file() {
        if !is_apk(code_path) {
            return Err(SigningVerificationError::InvalidSettings(format!(
                "package code path {} is not an APK",
                code_path.display()
            )));
        }
        return Ok(vec![code_path.to_owned()]);
    }
    if !metadata.is_dir() {
        return Err(SigningVerificationError::InvalidSettings(format!(
            "package code path {} is neither APK nor directory",
            code_path.display()
        )));
    }
    let mut apks = Vec::new();
    for entry in fs::read_dir(code_path)? {
        let path = entry?.path();
        if is_apk(&path) {
            apks.push(path);
        }
    }
    apks.sort();
    if apks.is_empty() {
        return Err(SigningVerificationError::InvalidSettings(format!(
            "package cluster {} contains no APK",
            code_path.display()
        )));
    }
    let directory_name = code_path.file_name().and_then(|name| name.to_str());
    if let Some(index) = apks.iter().position(|path| {
        path.file_name().and_then(|name| name.to_str()) == Some("base.apk")
            || directory_name
                .zip(path.file_stem().and_then(|stem| stem.to_str()))
                .map(|(directory, stem)| directory == stem)
                .unwrap_or(false)
    }) {
        let base = apks.remove(index);
        apks.insert(0, base);
    }
    Ok(apks)
}

fn is_apk(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.ends_with(".apk"))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openssl::asn1::Asn1Time;
    use openssl::bn::BigNum;
    use openssl::hash::MessageDigest;
    use openssl::pkey::PKey;
    use openssl::rsa::Rsa;
    use openssl::x509::{X509NameBuilder, X509};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn certificate(common_name: &str, serial: u32) -> Vec<u8> {
        let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let mut name = X509NameBuilder::new().unwrap();
        name.append_entry_by_text("CN", common_name).unwrap();
        let name = name.build();
        let mut builder = X509::builder().unwrap();
        builder.set_version(2).unwrap();
        let serial = BigNum::from_u32(serial).unwrap().to_asn1_integer().unwrap();
        builder.set_serial_number(&serial).unwrap();
        builder.set_subject_name(&name).unwrap();
        builder.set_issuer_name(&name).unwrap();
        builder.set_pubkey(&key).unwrap();
        let not_before = Asn1Time::days_from_now(0).unwrap();
        let not_after = Asn1Time::days_from_now(1).unwrap();
        builder.set_not_before(&not_before).unwrap();
        builder.set_not_after(&not_after).unwrap();
        builder.sign(&key, MessageDigest::sha256()).unwrap();
        builder.build().to_der().unwrap()
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|value| format!("{value:02x}")).collect()
    }

    fn temporary_directory() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "native-package-signing-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn setting_xml(code_path: &Path, certificates: &[Vec<u8>]) -> String {
        let certs = certificates
            .iter()
            .enumerate()
            .map(|(index, certificate)| {
                format!(r#"<cert index="{index}" key="{}"/>"#, hex(certificate))
            })
            .collect::<String>();
        format!(
            r#"<packages><package name="com.example" codePath="{}" userId="10001"
                publicFlags="0" privateFlags="0"><sigs count="{}">{certs}</sigs>
                </package></packages>"#,
            code_path.display(),
            certificates.len()
        )
    }

    fn signature(scheme: ApkSignatureScheme, certificates: &[Vec<u8>]) -> VerifiedApkSignature {
        VerifiedApkSignature {
            scheme,
            certificates: certificates.iter().cloned().map(CertificateBytes::new).collect(),
            proof_of_rotation: None,
        }
    }

    #[test]
    fn verifies_every_cluster_apk_and_exact_multi_signer_set() {
        let root = temporary_directory();
        let cluster = root.join("Package");
        fs::create_dir_all(&cluster).unwrap();
        fs::write(cluster.join("base.apk"), b"base").unwrap();
        fs::write(cluster.join("split.apk"), b"split").unwrap();
        fs::write(cluster.join("ignored.APK"), b"ignored").unwrap();
        let cert_a = certificate("signer A", 1);
        let cert_b = certificate("signer B", 2);
        let settings = super::super::settings::PackageSettingsRegistry::parse(
            setting_xml(&cluster, &[cert_a.clone(), cert_b.clone()]).as_bytes(),
        )
        .unwrap();
        let mut visited = Vec::new();
        let verified = verify_existing_package_signing_with(
            settings.package("com.example").unwrap(),
            34,
            |path, sdk| {
                assert_eq!(sdk, 34);
                visited.push(path.to_owned());
                if path.ends_with("base.apk") {
                    Ok(signature(
                        ApkSignatureScheme::V3,
                        &[cert_a.clone(), cert_b.clone()],
                    ))
                } else {
                    Ok(signature(
                        ApkSignatureScheme::V1,
                        &[cert_b.clone(), cert_a.clone()],
                    ))
                }
            },
        )
        .unwrap();
        assert_eq!(
            visited,
            [cluster.join("base.apk"), cluster.join("split.apk")]
        );
        assert_eq!(verified.apk_paths(), visited);
        assert_eq!(
            verified.schemes(),
            [ApkSignatureScheme::V3, ApkSignatureScheme::V1]
        );
        assert!(signer_sets_match(
            verified.current_signing_certificates(),
            &[CertificateBytes::new(cert_a), CertificateBytes::new(cert_b)]
        ));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_split_and_settings_signer_mismatch() {
        let root = temporary_directory();
        let cluster = root.join("Package");
        fs::create_dir_all(&cluster).unwrap();
        fs::write(cluster.join("base.apk"), b"base").unwrap();
        fs::write(cluster.join("split.apk"), b"split").unwrap();
        let cert_a = certificate("signer A", 1);
        let cert_b = certificate("signer B", 2);
        let settings = super::super::settings::PackageSettingsRegistry::parse(
            setting_xml(&cluster, std::slice::from_ref(&cert_a)).as_bytes(),
        )
        .unwrap();
        let setting = settings.package("com.example").unwrap();
        assert!(matches!(
            verify_existing_package_signing_with(setting, 34, |path, _| {
                if path.ends_with("base.apk") {
                    Ok(signature(
                        ApkSignatureScheme::V3,
                        std::slice::from_ref(&cert_a),
                    ))
                } else {
                    Ok(signature(
                        ApkSignatureScheme::V3,
                        std::slice::from_ref(&cert_b),
                    ))
                }
            }),
            Err(SigningVerificationError::SignerMismatch { .. })
        ));

        fs::remove_file(cluster.join("split.apk")).unwrap();
        assert!(matches!(
            verify_existing_package_signing_with(setting, 34, |_, _| {
                Ok(signature(
                    ApkSignatureScheme::V3,
                    std::slice::from_ref(&cert_b),
                ))
            }),
            Err(SigningVerificationError::SignerMismatch { .. })
        ));
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "android")]
    #[test]
    fn verifies_every_live_active_package_apk_against_settings() {
        let settings =
            super::super::settings::PackageSettingsRegistry::load("/data/system/packages.xml").unwrap();
        let mut apk_count = 0;
        for (name, setting) in settings.packages() {
            let verified = verify_existing_package_signing(setting, 34)
                .unwrap_or_else(|error| panic!("{name} signing verification failed: {error}"));
            apk_count += verified.apk_paths().len();
        }
        // This test verifies the live Package authority, not one reference product's package
        // count. Native/OTA products can legitimately have a different inventory. Require the
        // framework package so an empty or unrelated settings input cannot pass vacuously.
        assert!(settings.package("android").is_some());
        assert!(apk_count >= settings.len());
        println!("verified {apk_count} APKs across {} active packages", settings.len());
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/SELinuxMMAC.java
// Copyright (C) 2012 The Android Open Source Project

//! PackageManager's Android 14 `SELinuxMMAC` install-policy projection.
//!
//! This Package-owned state translates `mac_permissions.xml` signer rules into the base `seinfo`
//! used by packages.list, installd, and process specialization. Final `seapp_contexts` lookup and
//! enforcement remain in Android's existing libselinux owner.

use super::settings::CertificateBytes;
use super::manifest::PackageManifestRegistry;
use super::scanner::PartitionKind;
use super::settings::PackageSettingsRegistry;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use xml::attribute::OwnedAttribute;
use xml::reader::{EventReader, XmlEvent};

const DEFAULT_SEINFO: &str = "default";

#[derive(Clone, Debug, Eq, PartialEq)]
struct Policy {
    certificates: BTreeSet<Vec<u8>>,
    global_seinfo: Option<String>,
    package_seinfo: BTreeMap<String, String>,
}

/// Fully validated install-label policy in API-34 matching order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SelinuxMmacPolicy {
    policies: Vec<Policy>,
}

/// Authoritative parsed/signing facts required by API-34 `SELinuxMMAC.getSeInfo`.
#[derive(Clone, Copy, Debug)]
pub struct PackageSeInfoFacts<'a> {
    package_name: &'a str,
    current_signers: &'a [CertificateBytes],
    past_signers: &'a [CertificateBytes],
    /// `None` is data; image/APEX packages retain Package scanner's existing partition kind.
    partition: Option<PartitionKind>,
    privileged: bool,
    target_sdk: i32,
}

impl<'a> PackageSeInfoFacts<'a> {
    /// `target_sdk` is the effective value after shared-UID and PlatformCompat handling, matching
    /// the integer passed to `SELinuxMMAC.getSeInfo(pkg, isPrivileged, targetSdkVersion)`.
    pub fn new(
        package_name: &'a str,
        current_signers: &'a [CertificateBytes],
        past_signers: &'a [CertificateBytes],
        partition: Option<PartitionKind>,
        privileged: bool,
        target_sdk: i32,
    ) -> Self {
        Self {
            package_name,
            current_signers,
            past_signers,
            partition,
            privileged,
            target_sdk,
        }
    }

    /// Returns the Package-authoritative package name.
    pub fn package_name(&self) -> &str {
        self.package_name
    }

    /// API-34 MMAC does not select on partition. Package's separately authoritative privileged
    /// fact includes updated system applications whose active code path is on data.
    pub fn partition(&self) -> Option<PartitionKind> {
        self.partition
    }

    /// Returns the Package-authoritative privileged status.
    pub fn privileged(&self) -> bool {
        self.privileged
    }

    /// Returns the effective target SDK used in the seinfo suffix.
    pub fn target_sdk_version(&self) -> i32 {
        self.target_sdk
    }

    fn validate(&self) -> Result<(), SelinuxMmacError> {
        validate_policy_value(self.package_name)?;
        if self.current_signers.is_empty() {
            return Err(error(format!(
                "package {:?} has unknown or empty current signing details",
                self.package_name
            )));
        }
        if self.current_signers.iter().any(|certificate| certificate.is_empty())
            || self.past_signers.iter().any(|certificate| certificate.is_empty())
        {
            return Err(error(format!(
                "package {:?} has an empty signing certificate",
                self.package_name
            )));
        }
        if self.current_signers.iter().collect::<BTreeSet<_>>().len() != self.current_signers.len()
        {
            return Err(error(format!(
                "package {:?} has duplicate current signing certificates",
                self.package_name
            )));
        }
        if self.target_sdk < 0 {
            return Err(error(format!(
                "package {:?} has negative seinfo target SDK {}",
                self.package_name, self.target_sdk
            )));
        }
        Ok(())
    }
}

/// Generation-bound category plus the exact suffix/value consumed downstream.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSeInfo {
    generation: u64,
    category: String,
    privileged: bool,
    target_sdk: i32,
    value: String,
}

impl PackageSeInfo {
    /// Returns the live policy generation used for this projection.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the signer/package-matched base seinfo category.
    pub fn category(&self) -> &str {
        &self.category
    }

    /// Returns whether the privileged suffix was applied.
    pub fn privileged(&self) -> bool {
        self.privileged
    }

    /// Returns the target SDK encoded in the seinfo value.
    pub fn target_sdk_version(&self) -> i32 {
        self.target_sdk
    }

    /// Returns the exact seinfo value consumed by downstream owners.
    pub fn value(&self) -> &str {
        &self.value
    }
}

/// Narrow Package-owned source for install, packages.list, AppData, and process launch.
pub trait PackageSeInfoSource: Send + Sync {
    /// Returns the current policy generation; zero is the original unread/empty policy state.
    fn policy_generation(&self) -> Result<u64, SelinuxMmacError>;

    /// Projects one package's seinfo from authoritative Package facts.
    fn get_se_info(
        &self,
        facts: &PackageSeInfoFacts<'_>,
    ) -> Result<PackageSeInfo, SelinuxMmacError>;
}

/// Live, atomically replaceable API-34 install policy. It creates no worker thread.
pub struct LiveSelinuxMmacPolicy {
    files: PolicyFiles,
    state: RwLock<LivePolicyState>,
}

#[derive(Clone, Debug)]
struct PolicyFiles {
    required: PathBuf,
    optional: Vec<PathBuf>,
}

#[derive(Debug)]
struct LivePolicyState {
    generation: u64,
    policy_read: bool,
    policy: Arc<SelinuxMmacPolicy>,
}

impl Default for LivePolicyState {
    fn default() -> Self {
        Self { generation: 0, policy_read: false,
            policy: Arc::new(SelinuxMmacPolicy { policies: Vec::new() }) }
    }
}

/// Structural, I/O, readiness, or Package-fact failure.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SelinuxMmacError(String);

impl fmt::Display for SelinuxMmacError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Package SELinuxMMAC: {}", self.0)
    }
}

impl std::error::Error for SelinuxMmacError {}

impl LiveSelinuxMmacPolicy {
    /// Constructs the device policy source without claiming loaded readiness.
    pub fn android() -> Self {
        Self::new(PolicyFiles::android())
    }

    fn new(files: PolicyFiles) -> Self {
        Self {
            files,
            state: RwLock::new(LivePolicyState::default()),
        }
    }

    /// API-34 `readInstallPolicy`: load once and publish only a complete policy.
    pub fn read_install_policy(&self) -> Result<u64, SelinuxMmacError> {
        if let Some(generation) = self.loaded_generation()? {
            return Ok(generation);
        }
        let policy = Arc::new(self.files.load()?);
        let mut state = self.write_state()?;
        if state.policy_read {
            return Ok(state.generation);
        }
        state.generation = 1;
        state.policy = policy;
        state.policy_read = true;
        Ok(1)
    }

    /// Reparses all files and atomically publishes a new generation.
    ///
    /// Failure leaves the previous state intact. Initial unread state uses API-34's default
    /// seinfo branch without claiming that the policy was successfully read.
    pub fn reload(&self) -> Result<u64, SelinuxMmacError> {
        let policy = Arc::new(self.files.load()?);
        let mut state = self.write_state()?;
        let next = state
            .generation
            .checked_add(1)
            .ok_or_else(|| error("install-policy generation exhausted"))?;
        state.generation = next;
        state.policy = policy;
        state.policy_read = true;
        Ok(next)
    }

    /// Reports whether one complete install-policy generation is published.
    pub fn is_policy_loaded(&self) -> Result<bool, SelinuxMmacError> {
        Ok(self.loaded_generation()?.is_some())
    }

    /// Projects the complete boot label map from the same published install-policy generation
    /// later consumed by ordinary Package installs.
    pub fn labels(
        &self,
        settings: &PackageSettingsRegistry,
        manifests: &PackageManifestRegistry,
    ) -> Result<BTreeMap<String, String>, SelinuxMmacError> {
        let (_, policy) = self.snapshot()?;
        policy.labels(settings, manifests)
    }

    fn loaded_generation(&self) -> Result<Option<u64>, SelinuxMmacError> {
        let state = self
            .state
            .read()
            .map_err(|_| error("live policy read lock poisoned"))?;
        Ok(state.policy_read.then_some(state.generation))
    }

    fn write_state(
        &self,
    ) -> Result<std::sync::RwLockWriteGuard<'_, LivePolicyState>, SelinuxMmacError> {
        self.state
            .write()
            .map_err(|_| error("live policy write lock poisoned"))
    }

    fn snapshot(&self) -> Result<(u64, Arc<SelinuxMmacPolicy>), SelinuxMmacError> {
        let state = self
            .state
            .read()
            .map_err(|_| error("live policy read lock poisoned"))?;
        let policy = Arc::clone(&state.policy);
        Ok((state.generation, policy))
    }
}

impl PackageSeInfoSource for LiveSelinuxMmacPolicy {
    fn policy_generation(&self) -> Result<u64, SelinuxMmacError> {
        Ok(self.state.read().map_err(|_| error("live policy read lock poisoned"))?.generation)
    }

    fn get_se_info(
        &self,
        facts: &PackageSeInfoFacts<'_>,
    ) -> Result<PackageSeInfo, SelinuxMmacError> {
        facts.validate()?;
        let (generation, policy) = self.snapshot()?;
        policy.project(generation, facts)
    }
}

impl PolicyFiles {
    fn android() -> Self {
        Self {
            required: PathBuf::from("/system/etc/selinux/plat_mac_permissions.xml"),
            optional: [
                "/system_ext/etc/selinux/system_ext_mac_permissions.xml",
                "/product/etc/selinux/product_mac_permissions.xml",
                "/vendor/etc/selinux/vendor_mac_permissions.xml",
                "/odm/etc/selinux/odm_mac_permissions.xml",
            ]
            .into_iter()
            .map(PathBuf::from)
            .collect(),
        }
    }

    fn load(&self) -> Result<SelinuxMmacPolicy, SelinuxMmacError> {
        let mut paths = vec![self.required.clone()];
        paths.extend(self.optional.iter().filter(|path| path.exists()).cloned());
        SelinuxMmacPolicy::load_files(&paths)
    }
}

impl SelinuxMmacPolicy {
    /// Immutable compatibility entry point retained for existing boot code.
    pub fn load_android() -> Result<Self, SelinuxMmacError> {
        PolicyFiles::android().load()
    }

    /// Boot projection with shared-UID target/privilege convergence.
    ///
    /// This adapter uses manifest target SDK. Install callers with a PlatformCompat override use
    /// `PackageSeInfoSource` and pass the already-effective target SDK.
    pub fn labels(
        &self,
        settings: &PackageSettingsRegistry,
        manifests: &PackageManifestRegistry,
    ) -> Result<BTreeMap<String, String>, SelinuxMmacError> {
        let mut shared = BTreeMap::<u32, (i32, bool)>::new();
        for (name, setting) in settings.packages() {
            // assignSeInfoValue is run over mPackages, not unscanned Settings awaiting cleanup.
            let Some(manifest) = manifests.package(name) else { continue; };
            if setting.has_shared_user() {
                let entry = shared
                    .entry(setting.app_id())
                    .or_insert((manifest.target_sdk_version, false));
                entry.0 = entry.0.min(manifest.target_sdk_version);
                entry.1 |= setting.is_privileged();
            }
        }

        let mut result = BTreeMap::new();
        for (name, setting) in settings.packages() {
            let Some(manifest) = manifests.package(name) else { continue; };
            let (target_sdk, privileged) = if setting.has_shared_user() {
                let shared = shared.get(&setting.app_id()).ok_or_else(|| {
                    error(format!(
                        "shared appId {} has no member state",
                        setting.app_id()
                    ))
                })?;
                (shared.0, shared.1 || setting.is_privileged())
            } else {
                (manifest.target_sdk_version, setting.is_privileged())
            };
            let facts = PackageSeInfoFacts::new(
                name,
                setting.current_signing_certificates(),
                setting.past_signing_certificates(),
                partition_from_setting(setting),
                privileged,
                target_sdk,
            );
            facts.validate()?;
            result.insert(name.to_owned(), self.project(1, &facts)?.value);
        }
        Ok(result)
    }

    fn load_files(paths: &[PathBuf]) -> Result<Self, SelinuxMmacError> {
        let mut policies = Vec::new();
        for path in paths {
            let input = File::open(path)
                .map_err(|cause| error(format!("open {}: {cause}", path.display())))?;
            parse_policy_file(path, input, &mut policies)?;
        }
        sort_policies(&mut policies)?;
        Ok(Self { policies })
    }

    fn project(
        &self,
        generation: u64,
        facts: &PackageSeInfoFacts<'_>,
    ) -> Result<PackageSeInfo, SelinuxMmacError> {
        let category = self
            .match_package(facts)
            .unwrap_or(DEFAULT_SEINFO)
            .to_owned();
        let value = format!(
            "{category}{}:targetSdkVersion={}",
            if facts.privileged { ":privapp" } else { "" },
            facts.target_sdk
        );
        Ok(PackageSeInfo {
            generation,
            category,
            privileged: facts.privileged,
            target_sdk: facts.target_sdk,
            value,
        })
    }

    fn match_package<'a>(&'a self, facts: &PackageSeInfoFacts<'_>) -> Option<&'a str> {
        let current = facts
            .current_signers
            .iter()
            .map(|certificate| certificate.as_slice())
            .collect::<BTreeSet<_>>();
        self.policies.iter().find_map(|policy| {
            let exact = current.len() == policy.certificates.len()
                && current.iter().copied().eq(policy.certificates.iter().map(Vec::as_slice));
            // SigningDetails.hasCertificate permits rotation only for one current signer.
            let rotated = current.len() == 1
                && policy.certificates.len() == 1
                && policy
                    .certificates
                    .iter()
                    .next()
                    .map_or(false, |certificate| {
                        current.iter().any(|signer| *signer == certificate.as_slice())
                            || facts
                                .past_signers
                                .iter()
                                // SigningDetails keeps current last and checks only older entries
                                // here before its separate current-signer check.
                                .take(facts.past_signers.len().saturating_sub(1))
                                .any(|past| past.as_slice() == certificate.as_slice())
                    });
            if !exact && !rotated {
                return None;
            }
            policy
                .package_seinfo
                .get(facts.package_name)
                .map(String::as_str)
                .or(policy.global_seinfo.as_deref())
        })
    }
}

fn partition_from_setting(
    setting: &super::settings::PackageSettingRecord,
) -> Option<PartitionKind> {
    if setting.is_system_ext() {
        Some(PartitionKind::SystemExt)
    } else if setting.is_product() {
        Some(PartitionKind::Product)
    } else if setting.is_vendor() {
        Some(PartitionKind::Vendor)
    } else if setting.is_odm() {
        Some(PartitionKind::Odm)
    } else if setting.is_oem() {
        Some(PartitionKind::Oem)
    } else if setting.is_system() {
        Some(PartitionKind::System)
    } else {
        None
    }
}

fn parse_policy_file(
    path: &Path,
    input: impl Read,
    policies: &mut Vec<Policy>,
) -> Result<(), SelinuxMmacError> {
    let mut events = EventReader::new(input).into_iter();
    loop {
        match next_event(path, &mut events)? {
            XmlEvent::StartElement { name, .. }
                if name.namespace.is_none() && name.local_name == "policy" =>
            {
                break
            }
            XmlEvent::StartDocument { .. }
            | XmlEvent::ProcessingInstruction { .. }
            | XmlEvent::Comment(_)
            | XmlEvent::Whitespace(_) => {}
            XmlEvent::EndDocument => {
                return Err(error(format!("missing policy root in {}", path.display())))
            }
            event => {
                return Err(error(format!(
                    "expected policy root in {}, found {event:?}",
                    path.display()
                )))
            }
        }
    }
    loop {
        match next_event(path, &mut events)? {
            XmlEvent::StartElement {
                name, attributes, ..
            } if name.local_name == "signer" => {
                policies.push(read_signer(path, attributes, &mut events)?);
            }
            XmlEvent::StartElement { .. } => skip_element(path, &mut events)?,
            XmlEvent::EndElement { name } if name.local_name == "policy" => break,
            XmlEvent::EndDocument => {
                return Err(error(format!(
                    "incomplete policy document {}",
                    path.display()
                )))
            }
            _ => {}
        }
    }
    loop {
        match next_event(path, &mut events)? {
            XmlEvent::EndDocument => return Ok(()),
            XmlEvent::Whitespace(_)
            | XmlEvent::Comment(_)
            | XmlEvent::ProcessingInstruction { .. } => {}
            event => {
                return Err(error(format!(
                    "unexpected content after policy root in {}: {event:?}",
                    path.display()
                )))
            }
        }
    }
}

fn read_signer<I>(
    path: &Path,
    attributes: Vec<OwnedAttribute>,
    events: &mut I,
) -> Result<Policy, SelinuxMmacError>
where
    I: Iterator<Item = Result<XmlEvent, xml::reader::Error>>,
{
    let mut policy = Policy {
        certificates: BTreeSet::new(),
        global_seinfo: None,
        package_seinfo: BTreeMap::new(),
    };
    if let Some(value) = attribute(&attributes, "signature") {
        policy.certificates.insert(decode_hex(value)?);
    }
    loop {
        match next_event(path, events)? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => match name.local_name.as_str() {
                "cert" => {
                    let value = required_attribute(&attributes, "signature", path)?;
                    policy.certificates.insert(decode_hex(value)?);
                    skip_element(path, events)?;
                }
                "seinfo" => {
                    let value = required_attribute(&attributes, "value", path)?;
                    set_global_seinfo(path, &mut policy, value)?;
                    skip_element(path, events)?;
                }
                "package" => read_package(path, attributes, events, &mut policy)?,
                _ => skip_element(path, events)?,
            },
            XmlEvent::EndElement { name } if name.local_name == "signer" => break,
            XmlEvent::EndDocument => {
                return Err(error(format!(
                    "incomplete signer stanza in {}",
                    path.display()
                )))
            }
            _ => {}
        }
    }
    if policy.certificates.is_empty()
        || (policy.global_seinfo.is_some() != policy.package_seinfo.is_empty())
    {
        return Err(error(format!(
            "invalid signer stanza in {}: require certificates and global XOR package seinfo",
            path.display()
        )));
    }
    Ok(policy)
}

fn read_package<I>(
    path: &Path,
    attributes: Vec<OwnedAttribute>,
    events: &mut I,
    policy: &mut Policy,
) -> Result<(), SelinuxMmacError>
where
    I: Iterator<Item = Result<XmlEvent, xml::reader::Error>>,
{
    let package = required_attribute(&attributes, "name", path)?.to_owned();
    validate_policy_value(&package)?;
    loop {
        match next_event(path, events)? {
            XmlEvent::StartElement {
                name, attributes, ..
            } if name.local_name == "seinfo" => {
                let value = required_attribute(&attributes, "value", path)?;
                validate_policy_value(value)?;
                if let Some(previous) = policy
                    .package_seinfo
                    .insert(package.clone(), value.to_owned())
                {
                    if previous != value {
                        return Err(error(format!(
                            "conflicting seinfo for package {package:?} in {}",
                            path.display()
                        )));
                    }
                }
                skip_element(path, events)?;
            }
            XmlEvent::StartElement { .. } => skip_element(path, events)?,
            XmlEvent::EndElement { name } if name.local_name == "package" => return Ok(()),
            XmlEvent::EndDocument => {
                return Err(error(format!(
                    "incomplete package stanza in {}",
                    path.display()
                )))
            }
            _ => {}
        }
    }
}

fn set_global_seinfo(
    path: &Path,
    policy: &mut Policy,
    value: &str,
) -> Result<(), SelinuxMmacError> {
    validate_policy_value(value)?;
    if let Some(previous) = policy.global_seinfo.replace(value.to_owned()) {
        if previous != value {
            return Err(error(format!(
                "conflicting global seinfo in {}",
                path.display()
            )));
        }
    }
    Ok(())
}

fn skip_element<I>(path: &Path, events: &mut I) -> Result<(), SelinuxMmacError>
where
    I: Iterator<Item = Result<XmlEvent, xml::reader::Error>>,
{
    let mut depth = 1usize;
    while depth != 0 {
        match next_event(path, events)? {
            XmlEvent::StartElement { .. } => depth += 1,
            XmlEvent::EndElement { .. } => depth -= 1,
            XmlEvent::EndDocument => {
                return Err(error(format!("incomplete element in {}", path.display())))
            }
            _ => {}
        }
    }
    Ok(())
}

fn next_event<I>(path: &Path, events: &mut I) -> Result<XmlEvent, SelinuxMmacError>
where
    I: Iterator<Item = Result<XmlEvent, xml::reader::Error>>,
{
    events
        .next()
        .ok_or_else(|| error(format!("unexpected parser EOF in {}", path.display())))?
        .map_err(|cause| error(format!("parse {}: {cause}", path.display())))
}

fn sort_policies(policies: &mut [Policy]) -> Result<(), SelinuxMmacError> {
    // SELinuxMMAC.PolicyComparator checks duplicates during the stable specificity sort,
    // not by enumerating all signer pairs. In particular, the original vendor policy repeats
    // the platform signer after other global stanzas (system/sepolicy/vendor/keys.conf).
    let mut duplicate_found = false;
    policies.sort_by(|left, right| {
        let order = left
            .package_seinfo
            .is_empty()
            .cmp(&right.package_seinfo.is_empty());
        if order != std::cmp::Ordering::Equal {
            return order;
        }
        if left.certificates == right.certificates
            && (left.global_seinfo.is_some()
                || left
                    .package_seinfo
                    .keys()
                    .any(|name| right.package_seinfo.contains_key(name)))
        {
            duplicate_found = true;
        }
        std::cmp::Ordering::Equal
    });
    if duplicate_found {
        return Err(error("duplicate mac_permissions.xml policy selector"));
    }
    Ok(())
}

fn attribute<'a>(attributes: &'a [OwnedAttribute], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        // XmlPullParser.getAttributeValue(null, ...) rejects namespaced attributes.
        .find(|attribute| attribute.name.namespace.is_none() && attribute.name.local_name == name)
        .map(|attribute| attribute.value.as_str())
}

fn required_attribute<'a>(
    attributes: &'a [OwnedAttribute],
    name: &str,
    path: &Path,
) -> Result<&'a str, SelinuxMmacError> {
    attribute(attributes, name)
        .ok_or_else(|| error(format!("missing {name:?} attribute in {}", path.display())))
}

fn validate_policy_value(value: &str) -> Result<(), SelinuxMmacError> {
    if value.is_empty()
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.'))
    {
        return Err(error(format!(
            "invalid mac_permissions.xml value {value:?}"
        )));
    }
    Ok(())
}

fn decode_hex(value: &str) -> Result<Vec<u8>, SelinuxMmacError> {
    if value.is_empty() || value.len() % 2 != 0 {
        return Err(error("invalid hex certificate"));
    }
    value
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let text = std::str::from_utf8(pair).map_err(|_| error("invalid certificate UTF-8"))?;
            u8::from_str_radix(text, 16).map_err(|_| error("invalid hex certificate"))
        })
        .collect()
}

fn error(message: impl Into<String>) -> SelinuxMmacError {
    SelinuxMmacError(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    fn policy(xml: &str) -> Result<SelinuxMmacPolicy, SelinuxMmacError> {
        let mut policies = Vec::new();
        parse_policy_file(
            Path::new("test_mac_permissions.xml"),
            xml.as_bytes(),
            &mut policies,
        )?;
        sort_policies(&mut policies)?;
        Ok(SelinuxMmacPolicy { policies })
    }

    fn facts<'a>(
        name: &'a str,
        current: &'a [CertificateBytes],
        past: &'a [CertificateBytes],
    ) -> PackageSeInfoFacts<'a> {
        PackageSeInfoFacts::new(name, current, past, None, false, 34)
    }

    #[test]
    fn package_refinement_precedes_global_and_nonmatch_falls_through() {
        let parsed = policy(
            r#"<policy>
                <signer signature="01"><seinfo value="global"/></signer>
                <signer signature="01">
                    <package name="com.selected"><seinfo value="specific"/></package>
                </signer>
            </policy>"#,
        )
        .unwrap();
        let current = vec![CertificateBytes::new(vec![1])];

        let selected = parsed
            .project(7, &facts("com.selected", &current, &[]))
            .unwrap();
        let other = parsed
            .project(7, &facts("com.other", &current, &[]))
            .unwrap();

        assert_eq!(selected.category(), "specific");
        assert_eq!(selected.value(), "specific:targetSdkVersion=34");
        assert_eq!(other.category(), "global");
    }

    #[test]
    fn multisigner_exact_match_and_single_signer_rotation_follow_aosp() {
        let parsed = policy(
            r#"<policy>
                <signer><cert signature="01"/><cert signature="02"/>
                    <seinfo value="multiple"/></signer>
                <signer signature="03"><seinfo value="rotated"/></signer>
            </policy>"#,
        )
        .unwrap();
        let multi = vec![CertificateBytes::new(vec![2]), CertificateBytes::new(vec![1])];
        let current = vec![CertificateBytes::new(vec![4])];
        let past = vec![CertificateBytes::new(vec![3]), CertificateBytes::new(vec![4])];

        assert_eq!(
            parsed
                .project(1, &facts("com.multi", &multi, &[]))
                .unwrap()
                .category(),
            "multiple"
        );
        assert_eq!(
            parsed
                .project(1, &facts("com.rotated", &current, &past))
                .unwrap()
                .category(),
            "rotated"
        );

        let multi_current = vec![CertificateBytes::new(vec![4]), CertificateBytes::new(vec![5])];
        assert_eq!(
            parsed
                .project(1, &facts("com.no_rotation", &multi_current, &past))
                .unwrap()
                .category(),
            DEFAULT_SEINFO
        );
    }

    #[test]
    fn output_preserves_privileged_and_effective_target_sdk_suffixes() {
        let parsed = policy(
            r#"<policy><signer signature="01"><seinfo value="platform"/></signer></policy>"#,
        )
        .unwrap();
        let current = vec![CertificateBytes::new(vec![1])];
        let facts = PackageSeInfoFacts::new(
            "android",
            &current,
            &[],
            Some(PartitionKind::System),
            true,
            10000,
        );

        let output = parsed.project(9, &facts).unwrap();
        assert_eq!(output.generation(), 9);
        assert!(output.privileged());
        assert_eq!(output.target_sdk_version(), 10000);
        assert_eq!(output.value(), "platform:privapp:targetSdkVersion=10000");
    }

    #[test]
    fn invalid_package_facts_fail_closed_at_source_boundary() {
        let temp = TempPolicy::new(
            r#"<policy><signer signature="01"><seinfo value="platform"/></signer></policy>"#,
        );
        let live = temp.live();
        live.read_install_policy().unwrap();

        assert!(live.get_se_info(&facts("android", &[], &[])).is_err());
        let duplicate = vec![CertificateBytes::new(vec![1]), CertificateBytes::new(vec![1])];
        assert!(live
            .get_se_info(&facts("android", &duplicate, &[]))
            .is_err());
    }

    #[test]
    fn unknown_elements_are_skipped_as_complete_subtrees() {
        let parsed = policy(
            r#"<policy>
                <unknown><signer signature="01"><seinfo value="forged"/></signer></unknown>
                <signer signature="02">
                    <unknown><seinfo value="forged"/></unknown>
                    <seinfo value="real"/>
                </signer>
            </policy>"#,
        )
        .unwrap();
        let forged = vec![CertificateBytes::new(vec![1])];
        let real = vec![CertificateBytes::new(vec![2])];

        assert_eq!(
            parsed
                .project(1, &facts("com.forged", &forged, &[]))
                .unwrap()
                .category(),
            DEFAULT_SEINFO
        );
        assert_eq!(
            parsed
                .project(1, &facts("com.real", &real, &[]))
                .unwrap()
                .category(),
            "real"
        );
    }

    #[test]
    fn duplicates_and_malformed_stanzas_reject_whole_policy() {
        // Original platform/vendor input: the repeated platform signer is not adjacent to
        // itself in the stable global run. PolicyComparator does not reject this input.
        assert!(policy(
            r#"<policy>
                <signer signature="01"><seinfo value="platform"/></signer>
                <signer signature="02"><seinfo value="sdk_sandbox"/></signer>
                <signer signature="03"><seinfo value="bluetooth"/></signer>
                <signer signature="04"><seinfo value="media"/></signer>
                <signer signature="05"><seinfo value="network_stack"/></signer>
                <signer signature="01"><seinfo value="platform"/></signer>
            </policy>"#
        )
        .is_ok());
        assert!(policy(
            r#"<policy>
                <signer signature="01"><seinfo value="one"/></signer>
                <signer signature="01"><seinfo value="two"/></signer>
            </policy>"#
        )
        .is_err());
        assert!(policy(
            r#"<policy><signer signature="01">
                <seinfo value="one"/>
                <package name="com.mixed"><seinfo value="two"/></package>
            </signer></policy>"#
        )
        .is_err());
    }

    #[test]
    fn failed_reload_keeps_last_generation_and_initial_state_uses_default() {
        let temp = TempPolicy::new(
            r#"<policy><signer signature="01"><seinfo value="one"/></signer></policy>"#,
        );
        let live = temp.live();
        let current = vec![CertificateBytes::new(vec![1])];
        let facts = facts("com.example", &current, &[]);

        assert!(!live.is_policy_loaded().unwrap());
        assert_eq!(live.policy_generation().unwrap(), 0);
        assert_eq!(live.get_se_info(&facts).unwrap().category(), DEFAULT_SEINFO);
        assert_eq!(live.read_install_policy().unwrap(), 1);
        assert_eq!(live.read_install_policy().unwrap(), 1);
        assert_eq!(live.get_se_info(&facts).unwrap().category(), "one");

        fs::write(&temp.file, "<policy><signer>").unwrap();
        assert!(live.reload().is_err());
        assert_eq!(live.policy_generation().unwrap(), 1);
        assert_eq!(live.get_se_info(&facts).unwrap().category(), "one");

        fs::write(
            &temp.file,
            r#"<policy><signer signature="01"><seinfo value="two"/></signer></policy>"#,
        )
        .unwrap();
        assert_eq!(live.reload().unwrap(), 2);
        let output = live.get_se_info(&facts).unwrap();
        assert_eq!(output.generation(), 2);
        assert_eq!(output.category(), "two");
    }

    #[test]
    fn failed_initial_parse_keeps_unread_default_policy() {
        let temp = TempPolicy::new("<policy><signer>");
        let live = temp.live();

        assert!(live.read_install_policy().is_err());
        assert!(!live.is_policy_loaded().unwrap());
        assert_eq!(live.policy_generation().unwrap(), 0);
        let current = vec![CertificateBytes::new(vec![1])];
        let output = live.get_se_info(&facts("com.example", &current, &[])).unwrap();
        assert_eq!(output.category(), DEFAULT_SEINFO);
        assert_eq!(output.generation(), 0);
    }

    struct TempPolicy {
        directory: PathBuf,
        file: PathBuf,
    }

    impl TempPolicy {
        fn new(contents: &str) -> Self {
            let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let directory = std::env::temp_dir()
                .join(format!("native-selinux-mmac-{}-{id}", std::process::id()));
            fs::create_dir(&directory).unwrap();
            let file = directory.join("plat_mac_permissions.xml");
            fs::write(&file, contents).unwrap();
            Self { directory, file }
        }

        fn live(&self) -> LiveSelinuxMmacPolicy {
            LiveSelinuxMmacPolicy::new(PolicyFiles {
                required: self.file.clone(),
                optional: Vec::new(),
            })
        }
    }

    impl Drop for TempPolicy {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.file);
            let _ = fs::remove_dir(&self.directory);
        }
    }
}

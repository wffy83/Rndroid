// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API 34 App Integrity rule model and formula evaluation.
//!
//! This module deliberately models the framework's integrity objects rather than Package state.
//! Package/signing pass verified facts across the owner-specific Binder boundary; no APK parser or
//! package registry is duplicated here.

use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityFormula::NativeIntegrityFormula;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityInstallRequest::NativeIntegrityInstallRequest;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityRule::NativeIntegrityRule;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityRuleSet::NativeIntegrityRuleSet;
use openssl::sha::sha256;
use std::collections::BTreeMap;

pub const FORMULA_COMPOUND: i32 = 0;
pub const FORMULA_STRING: i32 = 1;
pub const FORMULA_LONG: i32 = 2;
pub const FORMULA_BOOLEAN: i32 = 3;
pub const FORMULA_INSTALLER_ALLOWED_BY_MANIFEST: i32 = 4;

pub const EFFECT_DENY: i32 = 0;
pub const EFFECT_FORCE_ALLOW: i32 = 1;

pub const CONNECTOR_AND: i32 = 0;
pub const CONNECTOR_OR: i32 = 1;
pub const CONNECTOR_NOT: i32 = 2;

pub const OPERATOR_EQ: i32 = 0;
pub const OPERATOR_GT: i32 = 1;
pub const OPERATOR_GTE: i32 = 2;

pub const KEY_PACKAGE_NAME: i32 = 0;
pub const KEY_APP_CERTIFICATE: i32 = 1;
pub const KEY_INSTALLER_NAME: i32 = 2;
pub const KEY_INSTALLER_CERTIFICATE: i32 = 3;
pub const KEY_VERSION_CODE: i32 = 4;
pub const KEY_PRE_INSTALLED: i32 = 5;
pub const KEY_STAMP_TRUSTED: i32 = 6;
pub const KEY_STAMP_CERTIFICATE_HASH: i32 = 7;
pub const KEY_APP_CERTIFICATE_LINEAGE: i32 = 8;

pub const MAX_RULES: usize = 200_000;
pub const MAX_FORMULA_DEPTH: usize = 256;
/// Per-rule cap for the owner-specific flat Binder formula wire. It bounds untrusted parcel
/// expansion independently of the API-34 overall rule count.
pub const MAX_FORMULA_NODES: usize = 200_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AtomicKey {
    PackageName,
    AppCertificate,
    InstallerName,
    InstallerCertificate,
    VersionCode,
    PreInstalled,
    StampTrusted,
    StampCertificateHash,
    AppCertificateLineage,
}

impl AtomicKey {
    pub fn from_wire(value: i32) -> Result<Self, String> {
        match value {
            KEY_PACKAGE_NAME => Ok(Self::PackageName),
            KEY_APP_CERTIFICATE => Ok(Self::AppCertificate),
            KEY_INSTALLER_NAME => Ok(Self::InstallerName),
            KEY_INSTALLER_CERTIFICATE => Ok(Self::InstallerCertificate),
            KEY_VERSION_CODE => Ok(Self::VersionCode),
            KEY_PRE_INSTALLED => Ok(Self::PreInstalled),
            KEY_STAMP_TRUSTED => Ok(Self::StampTrusted),
            KEY_STAMP_CERTIFICATE_HASH => Ok(Self::StampCertificateHash),
            KEY_APP_CERTIFICATE_LINEAGE => Ok(Self::AppCertificateLineage),
            _ => Err(format!("unknown integrity atomic key {value}")),
        }
    }

    pub fn wire(self) -> i32 {
        match self {
            Self::PackageName => KEY_PACKAGE_NAME,
            Self::AppCertificate => KEY_APP_CERTIFICATE,
            Self::InstallerName => KEY_INSTALLER_NAME,
            Self::InstallerCertificate => KEY_INSTALLER_CERTIFICATE,
            Self::VersionCode => KEY_VERSION_CODE,
            Self::PreInstalled => KEY_PRE_INSTALLED,
            Self::StampTrusted => KEY_STAMP_TRUSTED,
            Self::StampCertificateHash => KEY_STAMP_CERTIFICATE_HASH,
            Self::AppCertificateLineage => KEY_APP_CERTIFICATE_LINEAGE,
        }
    }

    fn accepts_string(self) -> bool {
        matches!(
            self,
            Self::PackageName
                | Self::AppCertificate
                | Self::InstallerName
                | Self::InstallerCertificate
                | Self::StampCertificateHash
                | Self::AppCertificateLineage
        )
    }

    fn accepts_long(self) -> bool {
        self == Self::VersionCode
    }

    fn accepts_boolean(self) -> bool {
        matches!(self, Self::PreInstalled | Self::StampTrusted)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operator {
    Equal,
    GreaterThan,
    GreaterOrEqual,
}

impl Operator {
    pub fn from_wire(value: i32) -> Result<Self, String> {
        match value {
            OPERATOR_EQ => Ok(Self::Equal),
            OPERATOR_GT => Ok(Self::GreaterThan),
            OPERATOR_GTE => Ok(Self::GreaterOrEqual),
            _ => Err(format!("unknown integrity operator {value}")),
        }
    }

    pub fn wire(self) -> i32 {
        match self {
            Self::Equal => OPERATOR_EQ,
            Self::GreaterThan => OPERATOR_GT,
            Self::GreaterOrEqual => OPERATOR_GTE,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Connector {
    And,
    Or,
    Not,
}

impl Connector {
    pub fn from_wire(value: i32) -> Result<Self, String> {
        match value {
            CONNECTOR_AND => Ok(Self::And),
            CONNECTOR_OR => Ok(Self::Or),
            CONNECTOR_NOT => Ok(Self::Not),
            _ => Err(format!("unknown integrity connector {value}")),
        }
    }

    pub fn wire(self) -> i32 {
        match self {
            Self::And => CONNECTOR_AND,
            Self::Or => CONNECTOR_OR,
            Self::Not => CONNECTOR_NOT,
        }
    }

    fn validates_count(self, count: usize) -> bool {
        match self {
            Self::And | Self::Or => count >= 2,
            Self::Not => count == 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleEffect {
    Deny,
    ForceAllow,
}

impl RuleEffect {
    pub fn from_wire(value: i32) -> Result<Self, String> {
        match value {
            EFFECT_DENY => Ok(Self::Deny),
            EFFECT_FORCE_ALLOW => Ok(Self::ForceAllow),
            _ => Err(format!("unknown integrity rule effect {value}")),
        }
    }

    pub fn wire(self) -> i32 {
        match self {
            Self::Deny => EFFECT_DENY,
            Self::ForceAllow => EFFECT_FORCE_ALLOW,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Formula {
    Compound {
        connector: Connector,
        formulas: Vec<Formula>,
    },
    String {
        key: AtomicKey,
        value: String,
        is_hashed: bool,
    },
    Long {
        key: AtomicKey,
        operator: Operator,
        value: i64,
    },
    Boolean {
        key: AtomicKey,
        value: bool,
    },
    InstallerAllowedByManifest,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Rule {
    pub formula: Formula,
    pub effect: RuleEffect,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleSet {
    pub version: String,
    pub rules: Vec<Rule>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstallRequest {
    pub verification_id: i32,
    pub package_name: String,
    pub initiating_package_name: Option<String>,
    pub installer_uid: i32,
    pub originating_uid: i32,
    pub package_metadata_available: bool,
    pub version_code: i64,
    pub pre_installed: bool,
    pub app_certificate_hashes: Vec<String>,
    pub app_certificate_lineage_hashes: Vec<String>,
    pub allowed_installers: Option<String>,
    pub source_stamp_present: bool,
    pub source_stamp_verified: bool,
    pub source_stamp_certificate_hash: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppInstallMetadata {
    pub package_name: String,
    pub app_certificates: Vec<String>,
    pub app_certificate_lineage: Vec<String>,
    pub installer_name: String,
    pub installer_certificates: Vec<String>,
    pub version_code: i64,
    pub pre_installed: bool,
    pub stamp_present: bool,
    pub stamp_verified: bool,
    pub stamp_certificate_hash: Option<String>,
    pub allowed_installers_and_certificates: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EvaluationEffect {
    Allow,
    Deny,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoggingResponse {
    Allowed = 1,
    Denied = 2,
    ForceAllowed = 3,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Evaluation {
    pub effect: EvaluationEffect,
    pub logging_response: LoggingResponse,
    pub caused_by_app_certificate_rule: bool,
    pub caused_by_installer_rule: bool,
}

impl RuleSet {
    pub fn from_aidl(value: &NativeIntegrityRuleSet) -> Result<Self, String> {
        if value.rules.len() > MAX_RULES {
            return Err(format!(
                "integrity rule set has {} rules; maximum is {MAX_RULES}",
                value.rules.len()
            ));
        }
        Ok(Self {
            version: value.version.clone(),
            rules: value
                .rules
                .iter()
                .map(Rule::from_aidl)
                .collect::<Result<Vec<_>, _>>()?,
        })
    }

    pub fn to_aidl(&self) -> Result<NativeIntegrityRuleSet, String> {
        if self.rules.len() > MAX_RULES {
            return Err(format!(
                "integrity rule set has {} rules; maximum is {MAX_RULES}",
                self.rules.len()
            ));
        }
        Ok(NativeIntegrityRuleSet {
            version: self.version.clone(),
            rules: self
                .rules
                .iter()
                .map(Rule::to_aidl)
                .collect::<Result<Vec<_>, _>>()?,
        })
    }
}

impl Rule {
    pub fn from_aidl(value: &NativeIntegrityRule) -> Result<Self, String> {
        Ok(Self {
            formula: Formula::from_aidl_nodes(&value.formulaNodes)?,
            effect: RuleEffect::from_wire(value.effect)?,
        })
    }

    pub fn to_aidl(&self) -> Result<NativeIntegrityRule, String> {
        self.formula.validate_tree()?;
        let mut formula_nodes = Vec::new();
        self.formula.append_aidl_nodes(&mut formula_nodes)?;
        Ok(NativeIntegrityRule {
            formulaNodes: formula_nodes,
            effect: self.effect.wire(),
        })
    }
}

impl Formula {
    /// Native counterpart of the public `StringAtomicFormula(key, value)` constructor.  The
    /// owner-specific Binder form carries the resulting value and hash bit, so callers that
    /// already decoded a persisted rule should not apply this normalization a second time.
    pub fn string(key: AtomicKey, value: impl Into<String>) -> Result<Self, String> {
        if !key.accepts_string() {
            return Err(format!(
                "key {} is not valid for a string formula",
                key.wire()
            ));
        }
        let value = value.into();
        let normalized = match key {
            AtomicKey::PackageName | AtomicKey::InstallerName => normalize_name(&value),
            _ => value.clone(),
        };
        let is_hashed = matches!(
            key,
            AtomicKey::AppCertificate
                | AtomicKey::InstallerCertificate
                | AtomicKey::StampCertificateHash
                | AtomicKey::AppCertificateLineage
        ) || normalized != value;
        Ok(Self::String {
            key,
            value: normalized,
            is_hashed,
        })
    }

    pub fn long(key: AtomicKey, operator: Operator, value: i64) -> Result<Self, String> {
        if !key.accepts_long() {
            return Err(format!(
                "key {} is not valid for a long formula",
                key.wire()
            ));
        }
        Ok(Self::Long {
            key,
            operator,
            value,
        })
    }

    pub fn boolean(key: AtomicKey, value: bool) -> Result<Self, String> {
        if !key.accepts_boolean() {
            return Err(format!(
                "key {} is not valid for a boolean formula",
                key.wire()
            ));
        }
        Ok(Self::Boolean { key, value })
    }

    pub fn compound(connector: Connector, formulas: Vec<Formula>) -> Result<Self, String> {
        if formulas.len() > MAX_FORMULA_NODES {
            return Err(format!(
                "integrity compound has {} children; maximum is {MAX_FORMULA_NODES}",
                formulas.len()
            ));
        }
        if !connector.validates_count(formulas.len()) {
            return Err(match connector {
                Connector::And | Connector::Or => {
                    "AND and OR formulas need at least two children".to_owned()
                }
                Connector::Not => "NOT formula needs exactly one child".to_owned(),
            });
        }
        let compound = Self::Compound {
            connector,
            formulas,
        };
        compound.validate_tree()?;
        Ok(compound)
    }

    fn from_aidl_nodes(nodes: &[NativeIntegrityFormula]) -> Result<Self, String> {
        if nodes.is_empty() {
            return Err("integrity rule has no formula nodes".to_owned());
        }
        if nodes.len() > MAX_FORMULA_NODES {
            return Err(format!(
                "integrity formula has {} nodes; maximum is {MAX_FORMULA_NODES}",
                nodes.len()
            ));
        }
        let mut cursor = 0usize;
        let formula = Self::from_aidl_node(nodes, &mut cursor, 0)?;
        if cursor != nodes.len() {
            return Err("integrity formula has trailing nodes".to_owned());
        }
        Ok(formula)
    }

    fn from_aidl_node(
        nodes: &[NativeIntegrityFormula],
        cursor: &mut usize,
        depth: usize,
    ) -> Result<Self, String> {
        if depth >= MAX_FORMULA_DEPTH {
            return Err(format!(
                "integrity formula exceeds depth {MAX_FORMULA_DEPTH}"
            ));
        }
        let value = nodes
            .get(*cursor)
            .ok_or_else(|| "integrity formula is truncated".to_owned())?;
        *cursor += 1;
        match value.tag {
            FORMULA_COMPOUND => {
                require_compound_payload(value)?;
                let connector = Connector::from_wire(value.connector)?;
                let child_count = usize::try_from(value.childCount)
                    .map_err(|_| "integrity compound child count is negative".to_owned())?;
                if child_count > nodes.len().saturating_sub(*cursor) {
                    return Err("integrity compound formula is truncated".to_owned());
                }
                if !connector.validates_count(child_count) {
                    return Err(match connector {
                        Connector::And | Connector::Or => {
                            "AND and OR formulas need at least two children".to_owned()
                        }
                        Connector::Not => "NOT formula needs exactly one child".to_owned(),
                    });
                }
                let mut formulas = Vec::with_capacity(child_count);
                for _ in 0..child_count {
                    formulas.push(Self::from_aidl_node(nodes, cursor, depth + 1)?);
                }
                Ok(Self::Compound {
                    connector,
                    formulas,
                })
            }
            FORMULA_STRING => {
                require_string_payload(value)?;
                let key = AtomicKey::from_wire(value.key)?;
                if !key.accepts_string() {
                    return Err(format!(
                        "key {} is not valid for a string formula",
                        value.key
                    ));
                }
                Ok(Self::String {
                    key,
                    value: value
                        .stringValue
                        .clone()
                        .ok_or_else(|| "string formula has no value".to_owned())?,
                    is_hashed: value.hashedValue,
                })
            }
            FORMULA_LONG => {
                require_long_payload(value)?;
                let key = AtomicKey::from_wire(value.key)?;
                if !key.accepts_long() {
                    return Err(format!("key {} is not valid for a long formula", value.key));
                }
                Ok(Self::Long {
                    key,
                    operator: Operator::from_wire(value.operator)?,
                    value: value.longValue,
                })
            }
            FORMULA_BOOLEAN => {
                require_boolean_payload(value)?;
                let key = AtomicKey::from_wire(value.key)?;
                if !key.accepts_boolean() {
                    return Err(format!(
                        "key {} is not valid for a boolean formula",
                        value.key
                    ));
                }
                Ok(Self::Boolean {
                    key,
                    value: value.booleanValue,
                })
            }
            FORMULA_INSTALLER_ALLOWED_BY_MANIFEST => {
                require_installer_allowed_payload(value)?;
                Ok(Self::InstallerAllowedByManifest)
            }
            tag => Err(format!("unknown integrity formula tag {tag}")),
        }
    }

    fn append_aidl_nodes(&self, nodes: &mut Vec<NativeIntegrityFormula>) -> Result<(), String> {
        if nodes.len() >= MAX_FORMULA_NODES {
            return Err(format!(
                "integrity formula has more than {MAX_FORMULA_NODES} nodes"
            ));
        }
        let node = match self {
            Self::Compound {
                connector,
                formulas,
            } => NativeIntegrityFormula {
                tag: FORMULA_COMPOUND,
                key: 0,
                operator: 0,
                stringValue: None,
                hashedValue: false,
                longValue: 0,
                booleanValue: false,
                connector: connector.wire(),
                childCount: i32::try_from(formulas.len()).map_err(|_| {
                    "integrity compound child count overflows Binder wire".to_owned()
                })?,
            },
            Self::String {
                key,
                value,
                is_hashed,
            } => NativeIntegrityFormula {
                tag: FORMULA_STRING,
                key: key.wire(),
                operator: OPERATOR_EQ,
                stringValue: Some(value.clone()),
                hashedValue: *is_hashed,
                longValue: 0,
                booleanValue: false,
                connector: CONNECTOR_AND,
                childCount: 0,
            },
            Self::Long {
                key,
                operator,
                value,
            } => NativeIntegrityFormula {
                tag: FORMULA_LONG,
                key: key.wire(),
                operator: operator.wire(),
                stringValue: None,
                hashedValue: false,
                longValue: *value,
                booleanValue: false,
                connector: CONNECTOR_AND,
                childCount: 0,
            },
            Self::Boolean { key, value } => NativeIntegrityFormula {
                tag: FORMULA_BOOLEAN,
                key: key.wire(),
                operator: OPERATOR_EQ,
                stringValue: None,
                hashedValue: false,
                longValue: 0,
                booleanValue: *value,
                connector: CONNECTOR_AND,
                childCount: 0,
            },
            Self::InstallerAllowedByManifest => NativeIntegrityFormula {
                tag: FORMULA_INSTALLER_ALLOWED_BY_MANIFEST,
                key: 0,
                operator: 0,
                stringValue: None,
                hashedValue: false,
                longValue: 0,
                booleanValue: false,
                connector: CONNECTOR_AND,
                childCount: 0,
            },
        };
        nodes.push(node);
        if let Self::Compound { formulas, .. } = self {
            for formula in formulas {
                formula.append_aidl_nodes(nodes)?;
            }
        }
        Ok(())
    }

    /// Validates the original formula tree before it reaches the binary persistence codec. This
    /// is deliberately independent of the flat Binder parcel representation.
    pub(crate) fn validate_tree(&self) -> Result<(), String> {
        let mut nodes = 0usize;
        self.validate_tree_at(0, &mut nodes)
    }

    fn validate_tree_at(&self, depth: usize, nodes: &mut usize) -> Result<(), String> {
        if depth >= MAX_FORMULA_DEPTH {
            return Err(format!(
                "integrity formula exceeds depth {MAX_FORMULA_DEPTH}"
            ));
        }
        *nodes = nodes
            .checked_add(1)
            .ok_or_else(|| "integrity formula node count overflow".to_owned())?;
        if *nodes > MAX_FORMULA_NODES {
            return Err(format!(
                "integrity formula has more than {MAX_FORMULA_NODES} nodes"
            ));
        }
        match self {
            Self::Compound {
                connector,
                formulas,
            } => {
                if !connector.validates_count(formulas.len()) {
                    return Err("integrity compound formula has invalid arity".to_owned());
                }
                for formula in formulas {
                    formula.validate_tree_at(depth + 1, nodes)?;
                }
            }
            Self::String { key, .. } if !key.accepts_string() => {
                return Err(format!(
                    "key {} is not valid for a string formula",
                    key.wire()
                ));
            }
            Self::Long { key, .. } if !key.accepts_long() => {
                return Err(format!(
                    "key {} is not valid for a long formula",
                    key.wire()
                ));
            }
            Self::Boolean { key, .. } if !key.accepts_boolean() => {
                return Err(format!(
                    "key {} is not valid for a boolean formula",
                    key.wire()
                ));
            }
            _ => {}
        }
        Ok(())
    }

    pub fn matches(&self, metadata: &AppInstallMetadata) -> bool {
        match self {
            Self::Compound {
                connector,
                formulas,
            } => {
                if !connector.validates_count(formulas.len()) {
                    return false;
                }
                match connector {
                    Connector::And => formulas.iter().all(|formula| formula.matches(metadata)),
                    Connector::Or => formulas.iter().any(|formula| formula.matches(metadata)),
                    Connector::Not => !formulas[0].matches(metadata),
                }
            }
            Self::String { key, value, .. } => metadata_strings(*key, metadata)
                .iter()
                .any(|candidate| *candidate == value),
            Self::Long {
                key,
                operator,
                value,
            } => {
                let candidate = match key {
                    AtomicKey::VersionCode => metadata.version_code,
                    _ => return false,
                };
                match operator {
                    Operator::Equal => candidate == *value,
                    Operator::GreaterThan => candidate > *value,
                    Operator::GreaterOrEqual => candidate >= *value,
                }
            }
            Self::Boolean { key, value } => {
                let candidate = match key {
                    AtomicKey::PreInstalled => metadata.pre_installed,
                    AtomicKey::StampTrusted => metadata.stamp_verified,
                    _ => return false,
                };
                candidate == *value
            }
            Self::InstallerAllowedByManifest => {
                metadata.allowed_installers_and_certificates.is_empty()
                    || metadata
                        .allowed_installers_and_certificates
                        .get(&metadata.installer_name)
                        .map_or(false, |certificate| {
                            certificate.is_empty()
                                || metadata
                                    .installer_certificates
                                    .iter()
                                    .any(|candidate| candidate == certificate)
                        })
            }
        }
    }

    pub fn is_app_certificate_formula(&self) -> bool {
        match self {
            Self::Compound { formulas, .. } => {
                formulas.iter().any(Self::is_app_certificate_formula)
            }
            Self::String { key, .. } => *key == AtomicKey::AppCertificate,
            _ => false,
        }
    }

    pub fn is_installer_formula(&self) -> bool {
        match self {
            Self::Compound { formulas, .. } => formulas.iter().any(Self::is_installer_formula),
            Self::String { key, .. } => {
                matches!(
                    key,
                    AtomicKey::InstallerName | AtomicKey::InstallerCertificate
                )
            }
            Self::InstallerAllowedByManifest => true,
            _ => false,
        }
    }
}

fn require_leaf(value: &NativeIntegrityFormula) -> Result<(), String> {
    if value.childCount == 0 {
        Ok(())
    } else {
        Err("integrity leaf formula has children".to_owned())
    }
}

fn require_compound_payload(value: &NativeIntegrityFormula) -> Result<(), String> {
    if value.key == KEY_PACKAGE_NAME
        && value.operator == OPERATOR_EQ
        && value.stringValue.is_none()
        && !value.hashedValue
        && value.longValue == 0
        && !value.booleanValue
    {
        Ok(())
    } else {
        Err("integrity compound formula has unexpected payload".to_owned())
    }
}

fn require_string_payload(value: &NativeIntegrityFormula) -> Result<(), String> {
    require_leaf(value)?;
    if value.operator == OPERATOR_EQ
        && value.longValue == 0
        && !value.booleanValue
        && value.connector == CONNECTOR_AND
    {
        Ok(())
    } else {
        Err("integrity string formula has unexpected payload".to_owned())
    }
}

fn require_long_payload(value: &NativeIntegrityFormula) -> Result<(), String> {
    require_leaf(value)?;
    if value.stringValue.is_none()
        && !value.hashedValue
        && !value.booleanValue
        && value.connector == CONNECTOR_AND
    {
        Ok(())
    } else {
        Err("integrity long formula has unexpected payload".to_owned())
    }
}

fn require_boolean_payload(value: &NativeIntegrityFormula) -> Result<(), String> {
    require_leaf(value)?;
    if value.stringValue.is_none()
        && !value.hashedValue
        && value.longValue == 0
        && value.operator == OPERATOR_EQ
        && value.connector == CONNECTOR_AND
    {
        Ok(())
    } else {
        Err("integrity boolean formula has unexpected payload".to_owned())
    }
}

fn require_installer_allowed_payload(value: &NativeIntegrityFormula) -> Result<(), String> {
    require_leaf(value)?;
    if value.key == KEY_PACKAGE_NAME
        && value.operator == OPERATOR_EQ
        && value.stringValue.is_none()
        && !value.hashedValue
        && value.longValue == 0
        && !value.booleanValue
        && value.connector == CONNECTOR_AND
    {
        Ok(())
    } else {
        Err("integrity installer-allowed formula has unexpected payload".to_owned())
    }
}

impl InstallRequest {
    pub fn from_aidl(value: &NativeIntegrityInstallRequest) -> Result<Self, String> {
        if value.packageName.is_empty() {
            return Err("integrity install package name is empty".to_owned());
        }
        validate_certificate_hashes(&value.appCertificateHashes, "app certificate")?;
        validate_certificate_hashes(
            &value.appCertificateLineageHashes,
            "app certificate lineage",
        )?;
        validate_app_signing_facts(
            &value.appCertificateHashes,
            &value.appCertificateLineageHashes,
        )?;
        if let Some(hash) = &value.sourceStampCertificateHash {
            validate_certificate_hash(hash, "source stamp certificate")?;
        }
        if value.sourceStampVerified && !value.sourceStampPresent {
            return Err("a verified source stamp must be present".to_owned());
        }
        if value.sourceStampVerified && value.sourceStampCertificateHash.is_none() {
            return Err("a verified source stamp must provide a certificate hash".to_owned());
        }
        if value.sourceStampCertificateHash.is_some() && !value.sourceStampVerified {
            return Err("an unverified source stamp may not provide a certificate hash".to_owned());
        }
        Ok(Self {
            verification_id: value.verificationId,
            package_name: value.packageName.clone(),
            initiating_package_name: value.initiatingPackageName.clone(),
            installer_uid: value.installerUid,
            originating_uid: value.originatingUid,
            package_metadata_available: value.packageMetadataAvailable,
            version_code: value.versionCode,
            pre_installed: value.preInstalled,
            app_certificate_hashes: value.appCertificateHashes.clone(),
            app_certificate_lineage_hashes: value.appCertificateLineageHashes.clone(),
            allowed_installers: value.allowedInstallers.clone(),
            source_stamp_present: value.sourceStampPresent,
            source_stamp_verified: value.sourceStampVerified,
            source_stamp_certificate_hash: value.sourceStampCertificateHash.clone(),
        })
    }

    pub fn metadata(
        &self,
        installer_name: String,
        installer_certificates: Vec<String>,
    ) -> AppInstallMetadata {
        let allowed_installers_and_certificates =
            parse_allowed_installers(self.allowed_installers.as_deref());
        AppInstallMetadata {
            package_name: normalize_name(&self.package_name),
            app_certificates: self.app_certificate_hashes.clone(),
            app_certificate_lineage: self.app_certificate_lineage_hashes.clone(),
            installer_name,
            installer_certificates,
            version_code: self.version_code,
            pre_installed: self.pre_installed,
            stamp_present: self.source_stamp_present,
            stamp_verified: self.source_stamp_verified,
            stamp_certificate_hash: self.source_stamp_certificate_hash.clone(),
            allowed_installers_and_certificates,
        }
    }
}

/// Mirrors `AppIntegrityManagerServiceImpl.getAllowedInstallers`: comma entries have either an
/// installer package alone or an installer package plus one pipe-separated certificate. Java's
/// `String.split(regex)` drops trailing empty fields; a source with no delimiter still retains
/// its sole empty entry.
pub fn parse_allowed_installers(value: Option<&str>) -> BTreeMap<String, String> {
    let Some(value) = value else {
        return BTreeMap::new();
    };
    let mut allowed = BTreeMap::new();
    for entry in java_split(value, ',') {
        let pieces = java_split(entry, '|');
        match pieces.as_slice() {
            [package] => {
                allowed.insert(normalize_name(package), String::new());
            }
            [package, certificate] => {
                allowed.insert(normalize_name(package), (*certificate).to_owned());
            }
            _ => {}
        }
    }
    allowed
}

fn java_split(value: &str, delimiter: char) -> Vec<&str> {
    let mut values = value.split(delimiter).collect::<Vec<_>>();
    if value.contains(delimiter) {
        // String.split(regex) has limit=0: all trailing empty fields are removed. In particular,
        // "," becomes an empty array, while "" (which has no delimiter match) remains [""].
        while values.last() == Some(&"") {
            values.pop();
        }
    }
    values
}

pub fn evaluate(rules: &[Rule], metadata: &AppInstallMetadata) -> Evaluation {
    let matched = rules
        .iter()
        .filter(|rule| rule.formula.matches(metadata))
        .collect::<Vec<_>>();
    let force_allow = matched
        .iter()
        .filter(|rule| rule.effect == RuleEffect::ForceAllow)
        .copied()
        .collect::<Vec<_>>();
    let (effect, logging_response, causing_rules) = if !force_allow.is_empty() {
        (
            EvaluationEffect::Allow,
            LoggingResponse::ForceAllowed,
            force_allow,
        )
    } else {
        let denied = matched
            .iter()
            .filter(|rule| rule.effect == RuleEffect::Deny)
            .copied()
            .collect::<Vec<_>>();
        if denied.is_empty() {
            (EvaluationEffect::Allow, LoggingResponse::Allowed, denied)
        } else {
            (EvaluationEffect::Deny, LoggingResponse::Denied, denied)
        }
    };
    Evaluation {
        effect,
        logging_response,
        caused_by_app_certificate_rule: causing_rules
            .iter()
            .any(|rule| rule.formula.is_app_certificate_formula()),
        caused_by_installer_rule: causing_rules
            .iter()
            .any(|rule| rule.formula.is_installer_formula()),
    }
}

/// Mirrors `StringAtomicFormula` metadata matching.  A missing source stamp certificate is not
/// represented by an empty certificate: a concrete rule therefore cannot match it.
fn metadata_strings(key: AtomicKey, metadata: &AppInstallMetadata) -> Vec<&str> {
    match key {
        AtomicKey::PackageName => vec![&metadata.package_name],
        AtomicKey::AppCertificate => metadata
            .app_certificates
            .iter()
            .map(String::as_str)
            .collect(),
        AtomicKey::InstallerName => vec![&metadata.installer_name],
        AtomicKey::InstallerCertificate => metadata
            .installer_certificates
            .iter()
            .map(String::as_str)
            .collect(),
        AtomicKey::StampCertificateHash => metadata
            .stamp_certificate_hash
            .as_deref()
            .into_iter()
            .collect(),
        AtomicKey::AppCertificateLineage => metadata
            .app_certificate_lineage
            .iter()
            .map(String::as_str)
            .collect(),
        _ => Vec::new(),
    }
}

/// API 34 hashes package and installer names only when Java `String.length()` exceeds 32 UTF-16
/// code units, and hashes UTF-8 bytes to uppercase hexadecimal.
pub fn normalize_name(value: &str) -> String {
    if value.encode_utf16().count() > 32 {
        uppercase_hex(&sha256(value.as_bytes()))
    } else {
        value.to_owned()
    }
}

pub fn uppercase_hex(bytes: &[u8]) -> String {
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(&mut result, "{byte:02X}");
    }
    result
}

pub(crate) fn validate_certificate_hashes(values: &[String], field: &str) -> Result<(), String> {
    values
        .iter()
        .try_for_each(|value| validate_certificate_hash(value, field))
}

fn validate_app_signing_facts(current: &[String], lineage: &[String]) -> Result<(), String> {
    // `getSignatures` rejects a package with no current signer. `getSignatureLineage` starts
    // with that exact current-signer sequence, and appends proof-of-rotation certificates only
    // when there is one current signer.
    if current.is_empty() {
        return Err("package signing facts have no current signer".to_owned());
    }
    if lineage.len() < current.len() || lineage[..current.len()] != *current {
        return Err("package signing lineage does not begin with current signers".to_owned());
    }
    if current.len() > 1 && lineage.len() != current.len() {
        return Err("multi-signer package may not provide rotation lineage".to_owned());
    }
    Ok(())
}

fn validate_certificate_hash(value: &str, field: &str) -> Result<(), String> {
    if value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (byte.is_ascii_uppercase() && byte <= b'F'))
    {
        Ok(())
    } else {
        Err(format!(
            "{field} is not an uppercase SHA-256 hexadecimal digest"
        ))
    }
}

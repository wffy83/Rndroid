// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 DomainVerification authority and package/user state transitions.

use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainIntentFilter::NativeDomainIntentFilter;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainOwner::NativeDomainOwner;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainPackage::NativeDomainPackage;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainVerificationInfo::NativeDomainVerificationInfo;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainVerificationUserState::NativeDomainVerificationUserState;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use native_framework::native_array_set::StringSet;
use super::{collector::DomainVerificationCollector, error::DomainVerificationError};
use uuid::Uuid;

pub const STATUS_OK: i32 = 0;
pub const ERROR_DOMAIN_SET_ID_INVALID: i32 = 1;
pub const ERROR_UNKNOWN_DOMAIN: i32 = 2;
pub const ERROR_UNABLE_TO_APPROVE: i32 = 3;

pub const STATE_NO_RESPONSE: i32 = 0;
pub const STATE_SUCCESS: i32 = 1;
pub const STATE_APPROVED: i32 = 2;
pub const STATE_DENIED: i32 = 3;
pub const STATE_MIGRATED: i32 = 4;
pub const STATE_RESTORED: i32 = 5;
pub const STATE_LEGACY_FAILURE: i32 = 6;
pub const STATE_SYS_CONFIG: i32 = 7;
pub const STATE_FIRST_VERIFIER_DEFINED: i32 = 1 << 10;

pub const INFO_STATE_UNMODIFIABLE: i32 = 2;
pub const INFO_STATE_MODIFIABLE_UNVERIFIED: i32 = 3;
pub const INFO_STATE_MODIFIABLE_VERIFIED: i32 = 4;

pub const USER_STATE_NONE: i32 = 0;
pub const USER_STATE_SELECTED: i32 = 1;
pub const USER_STATE_VERIFIED: i32 = 2;

pub const APPROVAL_NOT_INSTALLED: i32 = -4;
pub const APPROVAL_DISABLED: i32 = -3;
pub const APPROVAL_UNDECLARED: i32 = -2;
pub const APPROVAL_UNVERIFIED: i32 = -1;
pub const APPROVAL_NONE: i32 = 0;
pub const APPROVAL_LEGACY_ASK: i32 = 1;
pub const APPROVAL_LEGACY_ALWAYS: i32 = 2;
pub const APPROVAL_SELECTION: i32 = 3;
pub const APPROVAL_VERIFIED: i32 = 4;
pub const APPROVAL_INSTANT_APP: i32 = 5;

pub const LEGACY_UNDEFINED: i32 = 0;
pub const LEGACY_ASK: i32 = 1;
pub const LEGACY_ALWAYS: i32 = 2;
pub const LEGACY_NEVER: i32 = 3;
pub const LEGACY_ALWAYS_ASK: i32 = 4;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserPackageFacts {
    pub installed: bool,
    pub enabled: bool,
    pub suspended: bool,
    pub instant_app: bool,
    pub first_install_time_millis: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IntentFilterFacts {
    pub auto_verify: bool,
    pub has_default_category: bool,
    pub handles_web_uris: bool,
    pub handles_auto_verify_web_uris: bool,
    pub hosts: Vec<String>,
}

impl From<&NativeDomainIntentFilter> for IntentFilterFacts {
    fn from(value: &NativeDomainIntentFilter) -> Self {
        Self {
            auto_verify: value.autoVerify,
            has_default_category: value.hasDefaultCategory,
            handles_web_uris: value.handlesWebUris,
            handles_auto_verify_web_uris: value.handlesAutoVerifyWebUris,
            hosts: value.hosts.clone(),
        }
    }
}

/// A one-operation projection of Package/SystemConfig/PlatformCompat/legacy input.
///
/// It is accepted by Domain state transitions and query calculations but is never stored in
/// [`DomainAuthority`]. This preserves Package's single authority for manifests, signatures, and
/// per-user package state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageFacts {
    pub package_name: String,
    pub domain_set_id: String,
    pub signature_sha256: Option<String>,
    pub system_package: bool,
    pub linked_system_app: bool,
    pub restrict_domains: bool,
    pub settings_api_v2: bool,
    pub intent_filters: Vec<IntentFilterFacts>,
    pub user_states: BTreeMap<i32, UserPackageFacts>,
    pub legacy_verification_status: i32,
    pub legacy_user_states: BTreeMap<i32, i32>,
}

impl PackageFacts {
    pub fn from_aidl(value: &NativeDomainPackage) -> Result<Self, String> {
        if value.packageName.is_empty() {
            return Err("package name cannot be empty".to_owned());
        }
        Uuid::parse_str(&value.domainSetId)
            .map_err(|error| format!("invalid domain-set UUID: {error}"))?;
        if value.legacyUserIds.len() != value.legacyUserStates.len() {
            return Err("legacy user ID/state lengths differ".to_owned());
        }
        let user_states = value
            .userStates
            .iter()
            .map(|item| {
                (
                    item.userId,
                    UserPackageFacts {
                        installed: item.installed,
                        enabled: item.enabled,
                        suspended: item.suspended,
                        instant_app: item.instantApp,
                        first_install_time_millis: item.firstInstallTimeMillis,
                    },
                )
            })
            .collect();
        let legacy_user_states = value
            .legacyUserIds
            .iter()
            .copied()
            .zip(value.legacyUserStates.iter().copied())
            .collect();
        Ok(Self {
            package_name: value.packageName.clone(),
            domain_set_id: value.domainSetId.clone(),
            signature_sha256: value.signatureSha256.clone(),
            system_package: value.systemPackage,
            linked_system_app: value.linkedSystemApp,
            restrict_domains: value.restrictDomains,
            settings_api_v2: value.settingsApiV2,
            intent_filters: value
                .intentFilters
                .iter()
                .map(IntentFilterFacts::from)
                .collect(),
            user_states,
            legacy_verification_status: value.legacyVerificationStatus,
            legacy_user_states,
        })
    }

    /// Matches PackageStateUtils#getEarliestFirstInstallTime: use the earliest non-zero
    /// first-install timestamp across the package's user states, or zero when none exists.
    pub fn earliest_first_install_time(&self) -> i64 {
        self.user_states
            .values()
            .map(|state| state.first_install_time_millis)
            .filter(|timestamp| *timestamp != 0)
            .min()
            .unwrap_or(0)
    }

}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserSelectionState {
    pub user_id: i32,
    pub enabled_hosts: BTreeSet<String>,
    pub link_handling_allowed: bool,
}

impl UserSelectionState {
    fn new(user_id: i32) -> Self {
        Self {
            user_id,
            enabled_hosts: BTreeSet::new(),
            link_handling_allowed: true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageDomainState {
    pub package_name: String,
    pub domain_set_id: String,
    pub has_auto_verify_domains: bool,
    pub state_map: BTreeMap<String, i32>,
    // ArrayMap permits a null domain key when a persisted <domain> omits its name.
    pub unnamed_domain_state: Option<i32>,
    pub user_states: BTreeMap<i32, UserSelectionState>,
    pub backup_signature_hash: Option<String>,
}

impl PackageDomainState {
    fn new(facts: &PackageFacts, has_auto_verify_domains: bool) -> Self {
        Self {
            package_name: facts.package_name.clone(),
            domain_set_id: facts.domain_set_id.clone(),
            has_auto_verify_domains,
            state_map: BTreeMap::new(),
            unnamed_domain_state: None,
            user_states: BTreeMap::new(),
            backup_signature_hash: None,
        }
    }

    fn user_state_mut(&mut self, user_id: i32) -> &mut UserSelectionState {
        self.user_states
            .entry(user_id)
            .or_insert_with(|| UserSelectionState::new(user_id))
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LegacyState {
    pub verification_status: Option<i32>,
    pub user_states: BTreeMap<i32, i32>,
    pub attached: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PersistedDomainState {
    pub active: BTreeMap<String, PackageDomainState>,
    pub restored: BTreeMap<String, PackageDomainState>,
    pub legacy: BTreeMap<Option<String>, LegacyState>,
}

impl PersistedDomainState {
    /// Backup and restore are scoped to one Android user. Domain state itself is package-global,
    /// while both modern and legacy selection state must never cross that user boundary.
    pub fn retain_user(&mut self, user_id: i32) {
        if user_id == -1 {
            return;
        }
        for package in self.active.values_mut().chain(self.restored.values_mut()) {
            package.user_states.retain(|id, _| *id == user_id);
        }
        for legacy in self.legacy.values_mut() {
            legacy.user_states.retain(|id, _| *id == user_id);
        }
    }
}

#[derive(Clone)]
pub struct DomainAuthority {
    // Same service collector / shared ownership / state, settings and debug matching / service exit.
    pub(crate) collector: Arc<DomainVerificationCollector>,
    attached: BTreeMap<String, PackageDomainState>,
    id_to_package: BTreeMap<String, String>,
    pending: BTreeMap<String, PackageDomainState>,
    restored: BTreeMap<String, PackageDomainState>,
    legacy: BTreeMap<Option<String>, LegacyState>,
}

impl DomainAuthority {
    pub(crate) fn new(collector: Arc<DomainVerificationCollector>) -> Self {
        Self { collector, attached: BTreeMap::new(), id_to_package: BTreeMap::new(),
            pending: BTreeMap::new(), restored: BTreeMap::new(), legacy: BTreeMap::new() }
    }
    pub fn read_package_settings(&mut self, state: PersistedDomainState) {
        // DomainSettings.readSettings puts only the packages present in this read. It does
        // not clear either map when a later resilient-file candidate omits an earlier entry.
        self.pending.extend(state.active);
        self.restored.extend(state.restored);
        for (package_name, incoming) in state.legacy {
            let existing = self.legacy.entry(package_name).or_default();
            if incoming.verification_status.is_some() {
                existing.verification_status = incoming.verification_status;
            }
            existing.user_states.extend(incoming.user_states);
            existing.attached |= incoming.attached;
        }
    }

    pub fn read_legacy_user_state(&mut self, package_name: Option<String>,
        user_state: Option<(i32, i32)>) {
        // LegacySettings creates the package before advancing to its first user-state.
        let state = self.legacy.entry(package_name).or_default();
        if let Some((user_id, value)) = user_state {
            state.user_states.insert(user_id, value);
        }
    }

    pub fn persisted(&self) -> PersistedDomainState {
        let mut active = self.pending.clone();
        active.extend(self.attached.clone());
        PersistedDomainState {
            active,
            restored: self.restored.clone(),
            legacy: self.legacy.clone(),
        }
    }

    /// Produces the backup view with signatures supplied by the caller's one short-lived Package
    /// snapshot. DomainVerification never retains those Package signatures between calls.
    pub fn persisted_with_signatures(
        &self,
        signatures: &BTreeMap<String, Option<String>>,
    ) -> PersistedDomainState {
        let mut persisted = self.persisted();
        for package in persisted
            .active
            .values_mut()
            .chain(persisted.restored.values_mut())
        {
            if let Some(signature) = signatures.get(&package.package_name) {
                package.backup_signature_hash = signature.clone();
            }
        }
        persisted
    }

    pub fn package_names(&self) -> Vec<String> {
        self.attached.keys().cloned().collect()
    }

    pub fn state(&self, package_name: &str) -> Option<&PackageDomainState> {
        self.attached.get(package_name)
    }

    pub fn state_by_id(&self, id: &str) -> Option<&PackageDomainState> {
        self.id_to_package
            .get(id)
            .and_then(|name| self.attached.get(name))
    }

    pub fn generate_id() -> String {
        Uuid::new_v4().to_string()
    }

    pub fn add_package(&mut self, facts: PackageFacts) -> Result<bool, DomainVerificationError> {
        let package_name = facts.package_name.clone();
        let mut send_broadcast = true;
        let mut existing = self.pending.remove(&package_name);
        if existing.is_some() {
            send_broadcast = false;
        } else if let Some(restored) = self.restored.remove(&package_name) {
            if restored.backup_signature_hash == facts.signature_sha256 {
                existing = Some(restored);
            }
        }
        let auto_domains = self.collector.collect_valid_auto_verify_domains(&facts)?;
        let was_restored = existing.is_some();
        let mut state = existing.unwrap_or_else(|| PackageDomainState::new(&facts, !auto_domains.is_empty()));
        state.domain_set_id = facts.domain_set_id.clone();
        state.has_auto_verify_domains = !auto_domains.is_empty();
        state
            .state_map
            .retain(|domain, _| auto_domains.contains(domain));
        state.unnamed_domain_state = None;
        if was_restored {
            let web_domains = self.collector.collect_all_web_domains(&facts)?;
            for user in state.user_states.values_mut() {
                user.enabled_hosts.retain(|domain| web_domains.contains(domain));
            }
        }
        state.backup_signature_hash = None;

        let legacy = self.legacy.entry(Some(package_name.clone())).or_default();
        if facts.legacy_verification_status != LEGACY_UNDEFINED {
            legacy.verification_status = Some(facts.legacy_verification_status);
        }
        legacy.user_states.extend(facts.legacy_user_states.clone());

        let needs_broadcast = apply_immutable_state(&facts, &auto_domains, &mut state.state_map);
        if needs_broadcast && !was_restored {
            let mut web_domains = None;
            for (&user_id, &legacy_state) in &legacy.user_states {
                if legacy_state == LEGACY_ALWAYS {
                    if web_domains.is_none() {
                        web_domains = Some(self.collector.collect_all_web_domains(&facts)?);
                    }
                    state
                        .user_state_mut(user_id)
                        .enabled_hosts
                        .extend(web_domains.as_ref().into_iter().flat_map(|set| set.iter()).map(str::to_owned));
                }
            }
            if !legacy.attached {
                legacy.attached = true;
                if legacy.verification_status == Some(LEGACY_ALWAYS) {
                    for domain in auto_domains.iter() {
                        state.state_map.insert(domain.to_owned(), STATE_MIGRATED);
                    }
                }
            }
        }
        self.insert_attached(state);
        Ok(send_broadcast && !auto_domains.is_empty())
    }

    pub fn update_package(&mut self, facts: PackageFacts) -> Result<bool, DomainVerificationError> {
        let package_name = facts.package_name.clone();
        let old = self.remove_attached(&package_name);
        let auto_domains = self.collector.collect_valid_auto_verify_domains(&facts)?;
        let mut next = PackageDomainState::new(&facts, !auto_domains.is_empty());
        if let Some(old) = old {
            for domain in auto_domains.iter() {
                if let Some(&state) = old.state_map.get(domain) {
                    if should_migrate(state) {
                        next.state_map.insert(domain.to_owned(), state);
                    }
                }
            }
            if !old.user_states.is_empty() {
                let web_domains = self.collector.collect_all_web_domains(&facts)?;
                for (user_id, mut user) in old.user_states {
                    user.enabled_hosts.retain(|domain| web_domains.contains(domain));
                    next.user_states.insert(user_id, user);
                }
            }
        }
        let needs_broadcast = apply_immutable_state(&facts, &auto_domains, &mut next.state_map);
        let send = !auto_domains.is_empty() && needs_broadcast;
        self.insert_attached(next);
        Ok(send)
    }

    fn insert_attached(&mut self, state: PackageDomainState) {
        self.remove_attached(&state.package_name);
        self.id_to_package
            .insert(state.domain_set_id.clone(), state.package_name.clone());
        self.attached.insert(state.package_name.clone(), state);
    }

    fn remove_attached(&mut self, package_name: &str) -> Option<PackageDomainState> {
        let state = self.attached.remove(package_name)?;
        // DomainVerificationStateMap removes the ID key only if it still points to this exact
        // value. Keep that behavior even for the (theoretically impossible) UUID collision case.
        if self.id_to_package.get(&state.domain_set_id) == Some(&state.package_name) {
            self.id_to_package.remove(&state.domain_set_id);
        }
        Some(state)
    }

    pub fn remove_package(&mut self, package_name: &str) {
        self.remove_attached(package_name);
        self.pending.remove(package_name);
        self.restored.remove(package_name);
    }

    pub fn clear_package_user(&mut self, package_name: &str, user_id: i32) {
        if let Some(state) = self.attached.get_mut(package_name) {
            state.user_states.remove(&user_id);
        }
        if let Some(state) = self.pending.get_mut(package_name) {
            state.user_states.remove(&user_id);
        }
        if let Some(state) = self.restored.get_mut(package_name) {
            state.user_states.remove(&user_id);
        }
    }

    pub fn clear_user(&mut self, user_id: i32) {
        for state in self
            .attached
            .values_mut()
            .chain(self.pending.values_mut())
            .chain(self.restored.values_mut())
        {
            state.user_states.remove(&user_id);
        }
    }

    pub fn query_valid_packages(&self) -> Vec<String> {
        self.attached
            .values()
            .filter(|state| state.has_auto_verify_domains)
            .map(|state| state.package_name.clone())
            .collect()
    }

    /// Builds the public info view from Domain state and the caller's just-read Package facts.
    /// `facts` is deliberately an argument, rather than a member of this authority.
    pub fn info(
        &self,
        package_name: &str,
        facts: &PackageFacts,
    ) -> Result<Option<NativeDomainVerificationInfo>, DomainVerificationError> {
        if facts.package_name != package_name {
            return Ok(None);
        }
        let Some(state) = self.attached.get(package_name) else { return Ok(None); };
        let domains = self.collector.collect_valid_auto_verify_domains(&facts)?;
        if domains.is_empty() {
            return Ok(None);
        }
        let mut hosts = Vec::with_capacity(domains.len());
        let mut states = Vec::with_capacity(domains.len());
        for host in domains.iter() {
            hosts.push(host.to_owned());
            states.push(convert_to_info_state(
                state
                    .state_map
                    .get(host)
                    .copied()
                    .unwrap_or(STATE_NO_RESPONSE),
            ));
        }
        Ok(Some(NativeDomainVerificationInfo {
            domainSetId: state.domain_set_id.clone(),
            packageName: package_name.to_owned(),
            hosts,
            states,
        }))
    }

    pub fn user_info(
        &self,
        package_name: &str,
        user_id: i32,
        facts: &PackageFacts,
    ) -> Result<Option<NativeDomainVerificationUserState>, DomainVerificationError> {
        if facts.package_name != package_name {
            return Ok(None);
        }
        let Some(state) = self.attached.get(package_name) else { return Ok(None); };
        let user = state.user_states.get(&user_id);
        let mut hosts = Vec::new();
        let mut states = Vec::new();
        for host in self.collector.collect_all_web_domains(&facts)?.iter() {
            let domain_state = if state
                .state_map
                .get(host)
                .copied()
                .map(is_verified)
                .unwrap_or(false)
            {
                USER_STATE_VERIFIED
            } else if user.map_or(false, |user| user.enabled_hosts.contains(host)) {
                USER_STATE_SELECTED
            } else {
                USER_STATE_NONE
            };
            hosts.push(host.to_owned());
            states.push(domain_state);
        }
        Ok(Some(NativeDomainVerificationUserState {
            domainSetId: state.domain_set_id.clone(),
            packageName: package_name.to_owned(),
            userId: user_id,
            linkHandlingAllowed: user.map_or(true, |user| user.link_handling_allowed),
            hosts,
            states,
        }))
    }

    pub fn set_status(
        &mut self,
        id: &str,
        domains: &[String],
        state: i32,
        facts: &PackageFacts,
    ) -> Result<i32, DomainVerificationError> {
        let Some(package_name) = self.id_to_package.get(id).cloned() else {
            return Ok(ERROR_DOMAIN_SET_ID_INVALID);
        };
        if facts.package_name != package_name {
            return Ok(ERROR_DOMAIN_SET_ID_INVALID);
        }
        let declared = self.collector.collect_valid_auto_verify_domains(&facts)?;
        if domains.is_empty() || domains.iter().any(|domain| !declared.contains(domain)) {
            return Ok(ERROR_UNKNOWN_DOMAIN);
        }
        let Some(package_state) = self.attached.get_mut(&package_name) else {
            return Ok(ERROR_DOMAIN_SET_ID_INVALID);
        };
        let mut newly_verified = Vec::new();
        for domain in domains {
            let old = package_state.state_map.get(domain).copied();
            if old == Some(state) || old.map_or(false, |value| !is_modifiable(value)) {
                continue;
            }
            if is_verified(state) && old.map_or(true, |value| !is_verified(value)) {
                newly_verified.push(domain.clone());
            }
            package_state.state_map.insert(domain.clone(), state);
        }
        for domain in newly_verified {
            self.remove_user_states_for_verified_domain(&package_name, &domain);
        }
        Ok(STATUS_OK)
    }

    pub fn set_status_internal(
        &mut self,
        package_name: Option<&str>,
        domains: Option<&BTreeSet<String>>,
        state: i32,
        facts_by_package: &BTreeMap<String, PackageFacts>,
    ) -> Result<(), DomainVerificationError> {
        // DomainVerificationService only mirrors public-API user-selection revocation for a
        // package-specific shell request. Its `--package all` branch writes the state maps but
        // intentionally leaves selections alone.
        let revoke_user_selections = package_name.is_some() && is_verified(state);
        let names = package_name.map_or_else(|| self.package_names(), |name| vec![name.to_owned()]);
        for name in names {
            let facts = live_facts(facts_by_package, &name)?;
            let declared = self.collector.collect_valid_auto_verify_domains(&facts)?;
            let valid = declared.iter().filter(|domain| domains.map_or(true, |set| set.contains(*domain)))
                .map(str::to_owned).collect::<Vec<_>>();
            let mut newly_verified = Vec::new();
            let package = self
                .attached
                .get_mut(&name)
                .ok_or_else(|| format!("package {name} unavailable"))?;
            for domain in valid {
                let old = package.state_map.insert(domain.clone(), state);
                if revoke_user_selections && old.map_or(true, |old| !is_verified(old)) {
                    newly_verified.push(domain);
                }
            }
            for domain in newly_verified {
                self.remove_user_states_for_verified_domain(&name, &domain);
            }
        }
        Ok(())
    }

    fn remove_user_states_for_verified_domain(&mut self, owner: &str, domain: &str) {
        let owner_states = self
            .attached
            .get(owner)
            .map(|state| state.user_states.clone())
            .unwrap_or_default();
        for state in self.attached.values_mut() {
            for (&user_id, user_state) in &mut state.user_states {
                if owner_states
                    .get(&user_id)
                    .map_or(false, |state| !state.link_handling_allowed)
                {
                    continue;
                }
                user_state.enabled_hosts.remove(domain);
            }
        }
    }

    pub fn set_link_handling(&mut self, package_name: &str, user_id: i32, allowed: bool) -> bool {
        let Some(state) = self.attached.get_mut(package_name) else { return false };
        state.user_state_mut(user_id).link_handling_allowed = allowed;
        true
    }

    pub fn set_user_selection(
        &mut self,
        id: &str,
        domains: &[String],
        enabled: bool,
        user_id: i32,
        facts_by_package: &BTreeMap<String, PackageFacts>,
    ) -> Result<i32, DomainVerificationError> {
        let Some(package_name) = self.id_to_package.get(id).cloned() else {
            return Ok(ERROR_DOMAIN_SET_ID_INVALID);
        };
        let facts = match live_facts(facts_by_package, &package_name) {
            Ok(facts) => facts,
            Err(_) => return Ok(ERROR_DOMAIN_SET_ID_INVALID),
        };
        let declared = self.collector.collect_all_web_domains(&facts)?;
        if domains.is_empty() || domains.iter().any(|domain| !declared.contains(domain)) {
            return Ok(ERROR_UNKNOWN_DOMAIN);
        }
        let Some(target) = self.attached.get_mut(&package_name) else {
            return Ok(ERROR_DOMAIN_SET_ID_INVALID);
        };
        target.user_state_mut(user_id);
        if enabled {
            // `revokeOtherUserSelectionsLocked()` first records only domains that are not
            // already selected by the target package.  In particular, re-applying an existing
            // selection must not opportunistically revoke another equal-priority selection.
            // Such multiple selections can exist after legacy/internal mutation and API 34
            // deliberately leaves them untouched until a new selection transition occurs.
            let mut revocations = Vec::new();
            for domain in domains {
                let already = self
                    .attached
                    .get(&package_name)
                    .and_then(|state| state.user_states.get(&user_id))
                    .map_or(false, |state| state.enabled_hosts.contains(domain));
                if already {
                    continue;
                }
                let (owners, level) = match self.approved_packages(
                    facts_by_package, domain, user_id, APPROVAL_NONE + 1) {
                    Ok(result) => result,
                    Err(DomainVerificationError::Existing(_)) => return Ok(ERROR_DOMAIN_SET_ID_INVALID),
                    Err(original @ DomainVerificationError::Original(_)) => return Err(original),
                };
                if level > APPROVAL_SELECTION {
                    return Ok(ERROR_UNABLE_TO_APPROVE);
                }
                revocations.push((domain.clone(), owners));
            }
            // This is intentionally a second pass.  A high-priority owner for any newly
            // selected domain rejects the entire request before any existing selection is
            // revoked, matching DomainVerificationService's public API transaction.
            for (domain, owners) in revocations {
                for owner in owners {
                    if let Some(user) = self
                        .attached
                        .get_mut(&owner)
                        .and_then(|state| state.user_states.get_mut(&user_id))
                    {
                        user.enabled_hosts.remove(&domain);
                    }
                }
            }
        }
        let Some(state) = self.attached.get_mut(&package_name) else {
            return Ok(ERROR_DOMAIN_SET_ID_INVALID);
        };
        let user = state.user_state_mut(user_id);
        for domain in domains {
            if enabled {
                user.enabled_hosts.insert(domain.clone());
            } else {
                user.enabled_hosts.remove(domain);
            }
        }
        Ok(STATUS_OK)
    }

    pub fn set_user_selection_internal(
        &mut self, package_name: &str, domains: Option<&BTreeSet<String>>, enabled: bool,
        user_ids: &[i32], facts_by_package: &BTreeMap<String, PackageFacts>,
    ) -> Result<(), DomainVerificationError> {
        if !self.attached.contains_key(package_name) {
            return Err(format!("package {package_name} unavailable").into());
        }
        let facts = live_facts(facts_by_package, package_name)?;
        let initial = match domains {
            Some(domains) => {
                let mut initial = StringSet::new();
                for domain in domains { initial.try_add(domain.clone())?; }
                initial
            },
            None => self.collector.collect_all_web_domains(facts)?,
        };
        let declared = self.collector.collect_all_web_domains(facts)?;
        let valid = initial.iter().filter(|domain| declared.contains(domain))
            .map(str::to_owned).collect::<Vec<_>>();
        for &user_id in user_ids {
            self.attached.get_mut(package_name)
                .ok_or_else(|| format!("package {package_name} unavailable"))?.user_state_mut(user_id);
            // The Android internal/Shell path deliberately ignores the aggregate revocation result,
            // then applies the requested state. It runs this two-pass/all-or-nothing revocation for
            // both enabling and disabling requests, matching DomainVerificationService's internal
            // shell path.
            let mut revocations = Vec::new();
            let mut can_revoke = true;
            for domain in &valid {
                let already = self
                    .attached
                    .get(package_name)
                    .and_then(|state| state.user_states.get(&user_id))
                    .map_or(false, |state| state.enabled_hosts.contains(domain));
                if already {
                    continue;
                }
                let (owners, level) =
                    self.approved_packages(facts_by_package, domain, user_id, APPROVAL_NONE + 1)?;
                if level > APPROVAL_SELECTION {
                    can_revoke = false;
                    break;
                }
                revocations.push((domain.clone(), owners));
            }
            if can_revoke {
                for (domain, owners) in revocations {
                    for owner in owners {
                        if let Some(user) = self
                            .attached
                            .get_mut(&owner)
                            .and_then(|state| state.user_states.get_mut(&user_id))
                        {
                            user.enabled_hosts.remove(&domain);
                        }
                    }
                }
            }
            let package = self
                .attached
                .get_mut(package_name)
                .ok_or_else(|| format!("package {package_name} unavailable"))?;
            let user = package.user_state_mut(user_id);
            for domain in &valid {
                if enabled {
                    user.enabled_hosts.insert(domain.clone());
                } else {
                    user.enabled_hosts.remove(domain);
                }
            }
        }
        Ok(())
    }

    pub fn set_legacy_user_state(&mut self, package_name: &str, user_id: i32, state: i32) {
        self.legacy
            .entry(Some(package_name.to_owned()))
            .or_default()
            .user_states
            .insert(user_id, state);
    }

    pub fn legacy_user_state(&self, package_name: &str, user_id: i32) -> i32 {
        self.legacy
            .get(&Some(package_name.to_owned()))
            .and_then(|state| state.user_states.get(&user_id))
            .copied()
            .unwrap_or(LEGACY_UNDEFINED)
    }

    /// Returns the Domain-owned legacy facts that Package Settings supplied during its original
    /// parser pass. The caller uses this transient snapshot only while composing one current
    /// Package projection; it is never a second Package registry.
    pub fn legacy_state(&self, package_name: &str) -> LegacyState {
        self.legacy.get(&Some(package_name.to_owned())).cloned().unwrap_or_default()
    }

    /// Mirrors `DomainVerificationLegacySettings.add(packageName, info)` during Package Settings
    /// parsing. The legacy `IntentFilterVerificationInfo` is intentionally Domain state even
    /// though Package owns the outer XML reader; it is not persisted in the modern/legacy sibling
    /// fragment because API-34 writes only the per-user legacy values there.
    pub fn set_legacy_verification_status(&mut self, package_name: String, status: i32) {
        self.legacy
            .entry(Some(package_name))
            .or_default()
            .verification_status = Some(status);
    }

    pub fn approval_level(
        &self,
        package_name: &str,
        host: &str,
        user_id: i32,
        facts: &PackageFacts,
    ) -> Result<i32, DomainVerificationError> {
        if facts.package_name != package_name {
            return Ok(APPROVAL_NONE);
        }
        let Some(package_user) = facts.user_states.get(&user_id) else {
            return Ok(APPROVAL_NONE);
        };
        if !package_user.installed || !package_user.enabled || package_user.suspended {
            return Ok(APPROVAL_NONE);
        }
        if !facts.settings_api_v2 {
            match self
                .legacy
                .get(&Some(package_name.to_owned()))
                .and_then(|state| state.user_states.get(&user_id))
                .copied()
                .unwrap_or(LEGACY_UNDEFINED)
            {
                LEGACY_NEVER => return Ok(APPROVAL_NONE),
                LEGACY_ASK | LEGACY_ALWAYS_ASK => return Ok(APPROVAL_LEGACY_ASK),
                LEGACY_ALWAYS => return Ok(APPROVAL_LEGACY_ALWAYS),
                _ => {}
            }
        }
        let Some(state) = self.attached.get(package_name) else { return Ok(APPROVAL_NONE) };
        let selection = state.user_states.get(&user_id);
        if selection.map_or(false, |selection| !selection.link_handling_allowed) {
            return Ok(APPROVAL_NONE);
        }
        // Instant applications are approved only for an exactly declared auto-verify host. Unlike
        // normal verification and user selection, this branch does not expand wildcards.
        if package_user.instant_app && self.collector.collect_valid_auto_verify_domains(facts)?.contains(host) {
            return Ok(APPROVAL_INSTANT_APP);
        }
        if state
            .state_map
            .iter()
            .any(|(domain, state)| is_verified(*state) && host_matches_domain(host, domain))
        {
            return Ok(APPROVAL_VERIFIED);
        }
        if selection.map_or(false, |selection| {
            domain_matches(&selection.enabled_hosts, host)
        }) {
            return Ok(APPROVAL_SELECTION);
        }
        Ok(APPROVAL_NONE)
    }

    pub fn approval_level_with_negative(
        &self,
        package_name: &str,
        host: &str,
        user_id: i32,
        include_negative: bool,
        facts: &PackageFacts,
    ) -> Result<i32, DomainVerificationError> {
        if facts.package_name != package_name {
            return Ok(APPROVAL_NONE);
        }
        if include_negative && !self.collector.contains_web_domain(facts, host)? {
            return Ok(APPROVAL_UNDECLARED);
        }
        let level = self.approval_level(package_name, host, user_id, facts)?;
        if !include_negative || level != APPROVAL_NONE {
            return Ok(level);
        }
        // `PackageUserStateInternal` is read through `getUserStateOrDefault()` in AOSP. A
        // missing projection is therefore the default uninstalled state, not an unknown approval
        // level. This is visible in the negative/debug owner paths.
        let Some(user) = facts.user_states.get(&user_id) else {
            return Ok(APPROVAL_NOT_INSTALLED);
        };
        Ok(if !user.installed {
            APPROVAL_NOT_INSTALLED
        } else if !user.enabled {
            APPROVAL_DISABLED
        } else if self.collector.contains_auto_verify_domain(facts, host)? {
            APPROVAL_UNVERIFIED
        } else {
            APPROVAL_NONE
        })
    }

    pub fn owners(
        &self,
        domain: &str,
        user_id: i32,
        facts_by_package: &BTreeMap<String, PackageFacts>,
    ) -> Result<Vec<NativeDomainOwner>, DomainVerificationError> {
        let mut owners: Vec<(i32, i64, String)> = self
            .attached
            .keys()
            .map(|name| {
                let facts = live_facts(facts_by_package, name)?;
                let level = self.approval_level(name, domain, user_id, facts)?;
                if level <= APPROVAL_NONE {
                    return Ok(None);
                }
                let install = facts
                    .user_states
                    .get(&user_id)
                    .map_or(-1, |state| state.first_install_time_millis);
                Ok(Some((level, install, name.clone())))
            })
            .collect::<Result<Vec<_>, DomainVerificationError>>()?
            .into_iter()
            .flatten()
            .collect();
        owners.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then(left.1.cmp(&right.1))
                .then(left.2.to_lowercase().cmp(&right.2.to_lowercase()))
        });
        Ok(owners
            .into_iter()
            .map(|(level, _, package)| NativeDomainOwner {
                packageName: package,
                overrideable: level <= APPROVAL_SELECTION,
            })
            .collect())
    }

    /// The grouped owner view consumed by `pm get-app-link-owners`. Unlike the public API,
    /// AOSP's debug surface includes NONE and UNVERIFIED entries and prints the approval level.
    pub fn debug_owners(
        &self,
        domain: &str,
        user_id: i32,
        facts_by_package: &BTreeMap<String, PackageFacts>,
    ) -> Result<BTreeMap<i32, Vec<String>>, DomainVerificationError> {
        let mut result: BTreeMap<i32, Vec<(i64, String)>> = BTreeMap::new();
        for name in self.attached.keys() {
            let facts = live_facts(facts_by_package, name)?;
            let level = self.approval_level_with_negative(name, domain, user_id, true, facts)?;
            if level < APPROVAL_UNVERIFIED {
                continue;
            }
            let install = facts
                .user_states
                .get(&user_id)
                .map_or(-1, |state| state.first_install_time_millis);
            result
                .entry(level)
                .or_default()
                .push((install, name.clone()));
        }
        Ok(result
            .into_iter()
            .map(|(level, mut packages)| {
                packages.sort_by(|left, right| {
                    left.0
                        .cmp(&right.0)
                        .then(left.1.to_lowercase().cmp(&right.1.to_lowercase()))
                });
                (level, packages.into_iter().map(|(_, name)| name).collect())
            })
            .collect())
    }

    pub fn approved_packages(
        &self,
        facts_by_package: &BTreeMap<String, PackageFacts>,
        domain: &str,
        user_id: i32,
        minimum: i32,
    ) -> Result<(Vec<String>, i32), DomainVerificationError> {
        let mut highest = minimum;
        let mut candidates = Vec::new();
        for name in self.attached.keys() {
            let facts = live_facts(facts_by_package, name)?;
            let level =
                self.approval_level_with_negative(name, domain, user_id, minimum < 0, facts)?;
            if level < minimum {
                continue;
            }
            if level > highest {
                highest = level;
                candidates.clear();
            }
            if level == highest {
                candidates.push(name.clone());
            }
        }
        if candidates.is_empty() {
            return Ok((candidates, APPROVAL_NONE));
        }
        let latest = candidates
            .iter()
            .filter_map(|name| {
                facts_by_package
                    .get(name)
                    .and_then(|facts| facts.user_states.get(&user_id))
            })
            .map(|state| state.first_install_time_millis)
            .max()
            .unwrap_or(i64::MIN);
        let latest_names = candidates
            .iter()
            .filter_map(|name| {
                facts_by_package
                    .get(name)
                    .and_then(|facts| facts.user_states.get(&user_id))
                    .filter(|state| state.first_install_time_millis == latest)
                    .map(|_| name.clone())
            })
            .collect();
        candidates = latest_names;
        Ok((candidates, highest))
    }

    pub fn should_broadcast(&self, package_name: &str, reverify: bool) -> bool {
        let Some(state) = self.attached.get(package_name) else { return false };
        state.has_auto_verify_domains
            && (reverify || state.state_map.values().all(|state| is_default(*state)))
    }

    pub fn clear_domain_states(
        &mut self,
        package_names: Option<&[String]>,
        facts_by_package: &BTreeMap<String, PackageFacts>,
    ) -> Result<(), DomainVerificationError> {
        let names = package_names.map_or_else(|| self.package_names(), <[String]>::to_vec);
        for name in names {
            let facts = live_facts(facts_by_package, &name)?;
            let Some(state) = self.attached.get_mut(&name) else { continue };
            state.state_map.retain(|_, value| {
                !matches!(*value, STATE_SUCCESS | STATE_RESTORED)
                    && *value < STATE_FIRST_VERIFIER_DEFINED
            });
            let auto_domains = self.collector.collect_valid_auto_verify_domains(facts)?;
            apply_immutable_state(facts, &auto_domains, &mut state.state_map);
        }
        Ok(())
    }

    pub fn clear_user_states(&mut self, package_names: Option<&[String]>, user_id: i32) {
        let names = package_names.map_or_else(|| self.package_names(), <[String]>::to_vec);
        for name in names {
            if let Some(state) = self.attached.get_mut(&name) {
                if user_id == -1 {
                    state.user_states.clear();
                } else {
                    state.user_states.remove(&user_id);
                }
            }
        }
    }

    pub fn restore(
        &mut self,
        restored: PersistedDomainState,
        facts_by_package: &BTreeMap<String, PackageFacts>,
    ) -> Result<(), DomainVerificationError> {
        let mut incoming = restored.restored;
        incoming.extend(restored.active);
        for (name, mut new_state) in incoming {
            if let Some(existing) = self.attached.get_mut(&name) {
                let valid = self.collector.collect_valid_auto_verify_domains(live_facts(facts_by_package, &name)?)?;
                merge_restored(existing, &new_state, &valid);
            } else if let Some(existing) = self.pending.get_mut(&name) {
                merge_restored(existing, &new_state, &StringSet::new());
            } else if let Some(existing) = self.restored.get_mut(&name) {
                merge_restored(existing, &new_state, &StringSet::new());
            } else {
                new_state.state_map.retain(|_, state| {
                    if matches!(*state, STATE_SUCCESS | STATE_RESTORED) {
                        *state = STATE_RESTORED;
                        true
                    } else {
                        false
                    }
                });
                self.restored.insert(name, new_state);
            }
        }
        Ok(())
    }
}

/// Accesses a short-lived Package projection assembled by the runtime before it acquires the
/// Domain authority lock. Missing facts are a live authority failure, never an empty substitute.
fn live_facts<'a>(
    facts_by_package: &'a BTreeMap<String, PackageFacts>,
    package_name: &str,
) -> Result<&'a PackageFacts, String> {
    let facts = facts_by_package
        .get(package_name)
        .ok_or_else(|| format!("fresh Package facts unavailable for {package_name}"))?;
    if facts.package_name != package_name {
        return Err(format!(
            "fresh Package facts name mismatch: requested {package_name:?}, received {:?}",
            facts.package_name
        ));
    }
    Ok(facts)
}

fn merge_restored(
    existing: &mut PackageDomainState,
    incoming: &PackageDomainState,
    valid_domains: &StringSet,
) {
    for (domain, state) in &incoming.state_map {
        if !valid_domains.contains(domain) {
            continue;
        }
        let old = existing
            .state_map
            .get(domain)
            .copied()
            .unwrap_or(STATE_NO_RESPONSE);
        if old == STATE_NO_RESPONSE && matches!(*state, STATE_SUCCESS | STATE_RESTORED) {
            existing.state_map.insert(domain.clone(), STATE_RESTORED);
        }
    }
    for (&user_id, incoming_user) in &incoming.user_states {
        let user = existing.user_state_mut(user_id);
        user.enabled_hosts
            .extend(incoming_user.enabled_hosts.clone());
        user.link_handling_allowed = incoming_user.link_handling_allowed;
    }
}

fn apply_immutable_state(
    facts: &PackageFacts,
    domains: &StringSet,
    states: &mut BTreeMap<String, i32>,
) -> bool {
    if facts.system_package && facts.linked_system_app {
        for domain in domains.iter() {
            states.insert(domain.to_owned(), STATE_SYS_CONFIG);
        }
        false
    } else {
        states.retain(|_, state| *state != STATE_SYS_CONFIG);
        true
    }
}

pub fn is_default(state: i32) -> bool {
    matches!(state, STATE_NO_RESPONSE | STATE_MIGRATED | STATE_RESTORED)
}

pub fn is_verified(state: i32) -> bool {
    matches!(
        state,
        STATE_SUCCESS | STATE_APPROVED | STATE_MIGRATED | STATE_RESTORED | STATE_SYS_CONFIG
    )
}

pub fn is_modifiable(state: i32) -> bool {
    matches!(
        state,
        STATE_NO_RESPONSE | STATE_SUCCESS | STATE_MIGRATED | STATE_RESTORED | STATE_LEGACY_FAILURE
    ) || state >= STATE_FIRST_VERIFIER_DEFINED
}

pub fn should_migrate(state: i32) -> bool {
    matches!(
        state,
        STATE_SUCCESS | STATE_MIGRATED | STATE_RESTORED | STATE_APPROVED | STATE_DENIED
    )
}

pub fn convert_to_info_state(state: i32) -> i32 {
    if state >= STATE_FIRST_VERIFIER_DEFINED {
        state
    } else if state == STATE_NO_RESPONSE {
        STATE_NO_RESPONSE
    } else if state == STATE_SUCCESS {
        STATE_SUCCESS
    } else if !is_modifiable(state) {
        INFO_STATE_UNMODIFIABLE
    } else if is_verified(state) {
        INFO_STATE_MODIFIABLE_VERIFIED
    } else {
        INFO_STATE_MODIFIABLE_UNVERIFIED
    }
}

fn domain_matches(domains: &BTreeSet<String>, host: &str) -> bool {
    domains
        .iter()
        .any(|domain| host_matches_domain(host, domain))
}

fn host_matches_domain(host: &str, domain: &str) -> bool {
    host == domain
        || domain
            .strip_prefix("*.")
            .map_or(false, |suffix| host.ends_with(suffix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn negative_approval_uses_default_uninstalled_user_state() {
        let mut authority = DomainAuthority::new(Arc::new(DomainVerificationCollector::new().unwrap()));
        let facts = PackageFacts {
            package_name: "com.android.test.links".to_owned(),
            domain_set_id: "01234567-89ab-cdef-0123-456789abcdef".to_owned(),
            signature_sha256: None,
            system_package: false,
            linked_system_app: false,
            restrict_domains: true,
            settings_api_v2: true,
            intent_filters: vec![IntentFilterFacts {
                auto_verify: true,
                has_default_category: true,
                handles_web_uris: true,
                handles_auto_verify_web_uris: true,
                hosts: vec!["example.com".to_owned()],
            }],
            user_states: BTreeMap::new(),
            legacy_verification_status: LEGACY_UNDEFINED,
            legacy_user_states: BTreeMap::new(),
        };
        authority.add_package(facts.clone()).unwrap();

        assert_eq!(
            authority.approval_level_with_negative(
                "com.android.test.links",
                "example.com",
                10,
                true,
                &facts,
            ).unwrap(),
            APPROVAL_NOT_INSTALLED,
        );
    }

    #[test]
    fn attached_domain_state_uses_the_current_package_projection_not_a_cached_manifest() {
        let mut authority = DomainAuthority::new(Arc::new(DomainVerificationCollector::new().unwrap()));
        let initial = PackageFacts {
            package_name: "com.android.test.links".to_owned(),
            domain_set_id: "01234567-89ab-cdef-0123-456789abcdef".to_owned(),
            signature_sha256: None,
            system_package: false,
            linked_system_app: false,
            restrict_domains: true,
            settings_api_v2: true,
            intent_filters: vec![IntentFilterFacts {
                auto_verify: true,
                has_default_category: true,
                handles_web_uris: true,
                handles_auto_verify_web_uris: true,
                hosts: vec!["old.example.com".to_owned()],
            }],
            user_states: BTreeMap::new(),
            legacy_verification_status: LEGACY_UNDEFINED,
            legacy_user_states: BTreeMap::new(),
        };
        authority.add_package(initial.clone()).unwrap();

        let mut refreshed = initial;
        refreshed.intent_filters[0].hosts = vec!["current.example.com".to_owned()];
        let info = authority
            .info("com.android.test.links", &refreshed).unwrap()
            .expect("attached state must use current Package facts");

        assert_eq!(info.hosts, vec!["current.example.com".to_owned()]);
    }
}

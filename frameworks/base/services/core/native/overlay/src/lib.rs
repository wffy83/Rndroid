// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native API-34 OverlayManager resources authority.
//!
//! Package supplies immutable package facts, idmap2 remains the idmap authority, and Resources
//! consumes only the generation-bound projection implemented here.

mod persistence;
mod idmap;
mod policy;
#[cfg(target_os = "android")]
mod service;
#[cfg(target_os = "android")]
pub use service::{publish_overlay_service, OverlayServiceEffects};
mod bootstrap;
pub use bootstrap::OverlayInitialResources;
pub use policy::OverlayPackageReconciliation;
pub use idmap::NativeIdmapDaemon;

use persistence::OverlaySettingsStore;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Package name used by AOSP for framework-res and its framework-targeting overlays.
pub const FRAMEWORK_PACKAGE: &str = "android";
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
/// AOSP overlay identity: the owning package and, for fabricated overlays, optional overlay name.
pub struct OverlayIdentifier {
    package_name: String,
    overlay_name: Option<String>,
}

impl OverlayIdentifier {
    /// Creates an identifier after rejecting empty or NUL-containing package and overlay names.
    pub fn new(
        package_name: impl Into<String>,
        overlay_name: Option<String>,
    ) -> Result<Self, String> {
        let value = Self {
            package_name: package_name.into(),
            overlay_name,
        };
        if invalid_name(&value.package_name)
            || value.overlay_name.as_deref().map_or(false, invalid_name)
        {
            return Err("invalid Overlay identifier".to_owned());
        }
        Ok(value)
    }
    /// Returns the package component used by `OverlayIdentifier` equality and persistence.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }
    /// Returns the named-overlay component, absent for ordinary APK overlays.
    pub fn overlay_name(&self) -> Option<&str> {
        self.overlay_name.as_deref()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
/// Observable API-34 `OverlayInfo` state, with the platform persistence numeric values.
pub enum OverlayState {
    /// State has not yet been derived from current target and overlay package truth.
    Unknown = -1,
    /// The overlay's declared target package is not installed for the user.
    MissingTarget = 0,
    /// No usable idmap exists for the installed target and overlay pair.
    NoIdmap = 1,
    /// A usable idmap exists, but this mutable overlay is disabled.
    Disabled = 2,
    /// A usable idmap exists and this mutable overlay is enabled.
    Enabled = 3,
    /// The target package is being replaced, so normal overlay state is temporarily unavailable.
    TargetReplacing = 4,
    /// The overlay package is being replaced, so normal overlay state is temporarily unavailable.
    OverlayReplacing = 5,
    /// The immutable overlay is enabled by `OverlayConfig`.
    EnabledImmutable = 6,
    /// The overlay is unavailable while a system update is being uninstalled.
    SystemUpdateUninstall = 7,
}

impl OverlayState {
    pub(in crate::overlay_resources) fn from_persisted(value: i32) -> Result<Self, String> {
        match value {
            -1 => Ok(Self::Unknown),
            0 => Ok(Self::MissingTarget),
            1 => Ok(Self::NoIdmap),
            2 => Ok(Self::Disabled),
            3 => Ok(Self::Enabled),
            4 => Ok(Self::TargetReplacing),
            5 => Ok(Self::OverlayReplacing),
            6 => Ok(Self::EnabledImmutable),
            7 => Ok(Self::SystemUpdateUninstall),
            _ => Err(format!("invalid persisted Overlay state {value}")),
        }
    }
    fn exposes_assets(self) -> bool {
        matches!(self, Self::Enabled | Self::EnabledImmutable)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Package-owned identity and APK facts for an overlay target installed for one user.
pub struct OverlayTargetPackageFacts {
    /// Installed package name used as the OverlayManager target key.
    pub package_name: String,
    /// Resource package name that must match the Package projection join key.
    pub resource_package_name: String,
    /// Installed target version used to reject stale resource projections.
    pub package_version_code: i64,
    /// Installed target UID used to reject cross-package or stale projections.
    pub uid: u32,
    /// Canonical absolute path of the target package's base APK supplied to idmap2.
    pub base_apk_path: String,
}

impl OverlayTargetPackageFacts {
    fn validate(&self) -> Result<(), String> {
        if invalid_name(&self.package_name)
            || invalid_name(&self.resource_package_name)
            || self.package_version_code < 0
            || !canonical_absolute_path(&self.base_apk_path)
        {
            return Err(format!(
                "invalid Overlay target facts for {:?}",
                self.package_name
            ));
        }
        Ok(())
    }
}

/// Complete Package and OverlayConfig truth for one installed overlay and user.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OverlayPackageFacts {
    /// Package and optional named-overlay identity.
    pub identifier: OverlayIdentifier,
    /// Package whose resources this overlay targets.
    pub target_package_name: String,
    /// Optional target overlayable declaration enforced by idmap2.
    pub target_overlayable_name: Option<String>,
    /// Canonical APK path, or fabricated overlay path, owned by the overlay package record.
    pub base_code_path: String,
    /// Legacy category used when resolving default overlays.
    pub category: Option<String>,
    /// Whether runtime enablement and priority mutations are permitted.
    pub mutable: bool,
    /// `OverlayConfig` enablement used when initializing or reinitializing this record.
    pub configured_enabled: bool,
    /// `OverlayConfig` priority used for deterministic settings-list insertion.
    pub priority: i32,
    /// Whether the record names a fabricated overlay rather than an overlay APK.
    pub fabricated: bool,
    /// idmap2 policy bitmask derived from partition, signature, actor, and configuration policy.
    pub fulfilled_policies: i32,
    /// Whether idmap2 must enforce the target package's overlayable declarations.
    pub enforce_overlayable: bool,
    /// Original FLAG_TARGET_IS_BEING_REPLACED; takes precedence over overlay replacement.
    pub target_replacing: bool,
    /// Whether Package currently reports the overlay package as being replaced.
    pub overlay_replacing: bool,
    /// Whether Package currently reports system-update uninstall state for this overlay.
    pub system_update_uninstall: bool,
}

impl OverlayPackageFacts {
    fn validate(&self) -> Result<(), String> {
        if invalid_name(&self.target_package_name)
            || self
                .target_overlayable_name
                .as_deref()
                .map_or(false, invalid_name)
            || self
                .category
                .as_deref()
                .map_or(false, |v| v.as_bytes().contains(&0))
            || !canonical_absolute_path(&self.base_code_path)
            || self.fulfilled_policies < 0
            || (self.fabricated && !self.mutable)
        {
            return Err(format!(
                "invalid Overlay package facts for {:?}",
                self.identifier
            ));
        }
        Ok(())
    }
}

/// Complete Package generation for one live Android user.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OverlayUserPackageSnapshot {
    /// Monotonic Package projection generation that binds subsequent Resources joins.
    pub package_generation: u64,
    /// Android user whose installed targets and overlays are represented.
    pub user_id: u32,
    /// Complete installed target-package truth relevant to overlays for this user.
    pub targets: Vec<OverlayTargetPackageFacts>,
    /// Complete installed overlay and `OverlayConfig` truth for this user.
    pub overlays: Vec<OverlayPackageFacts>,
}

impl OverlayUserPackageSnapshot {
    fn validate(&self) -> Result<BTreeMap<String, OverlayTargetPackageFacts>, String> {
        if self.package_generation == 0 {
            return Err("Overlay Package generation is zero".to_owned());
        }
        let mut targets = BTreeMap::new();
        for target in &self.targets {
            target.validate()?;
            if targets
                .insert(target.package_name.clone(), target.clone())
                .is_some()
            {
                return Err(format!(
                    "duplicate Overlay target {:?}",
                    target.package_name
                ));
            }
        }
        let mut identifiers = BTreeSet::new();
        for overlay in &self.overlays {
            overlay.validate()?;
            if !identifiers.insert(overlay.identifier.clone()) {
                return Err(format!(
                    "duplicate Overlay package {:?}",
                    overlay.identifier
                ));
            }
        }
        Ok(targets)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Inputs passed to the API-34 idmap2 verify-or-create authority.
pub struct IdmapRequest {
    /// Canonical target base-APK path.
    pub target_apk_path: String,
    /// Canonical overlay APK or fabricated-overlay path.
    pub overlay_path: String,
    /// Optional fabricated/named-overlay name.
    pub overlay_name: Option<String>,
    /// idmap2 policy bitmask already resolved by the package/configuration owners.
    pub fulfilled_policies: i32,
    /// Whether the target overlayable contract must be enforced.
    pub enforce_overlayable: bool,
    /// Android user requesting idmap verification, used for API-34 idmap ownership semantics.
    pub user_id: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Original IdmapManager verification/modification status, not an extra path lookup receipt.
pub struct VerifiedIdmap {
    /// Whether idmap2 created or replaced the artifact and Resources must be invalidated.
    pub modified: bool,
}

/// Narrow adapter to API-34 idmap2d. The implementation retains idmap2d process and idle lifetime.
pub trait OverlayIdmapAuthority: Send + Sync {
    /// Verifies an existing idmap or creates one, returning no artifact for expected rejection.
    fn verify_or_create(&self, request: &IdmapRequest) -> Result<Option<VerifiedIdmap>, String>;
    /// Original IdmapDaemon.idmapExists: File.isFile, with daemon failures reported and false.
    fn idmap_exists(&self, overlay_path: &str, user_id: u32) -> bool;
    /// Removes the shared idmap identified by overlay path when no enabled user still needs it.
    fn remove(&self, overlay_path: &str, user_id: u32) -> Result<bool, String>;
    /// Lists fabricated-overlay artifacts currently retained by idmap2d.
    fn fabricated_overlay_paths(&self) -> Result<Vec<String>, String>;
    /// Deletes a stale fabricated-overlay artifact by its idmap2 path.
    fn delete_fabricated_overlay(&self, path: &str) -> Result<bool, String>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Target package whose Resources/ApplicationInfo projection must be refreshed after a mutation.
pub struct OverlayAffectedTarget {
    /// Android user owning the affected target view.
    pub user_id: u32,
    /// Target package to refresh through the Package/Resources join seam.
    pub package_name: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Result of one committed OverlayManager settings mutation.
pub struct OverlayUpdateOutcome {
    /// New authority generation, or the unchanged generation for a semantic no-op.
    pub generation: u64,
    /// Deduplicated user/target pairs whose visible overlay resources may have changed.
    pub affected_targets: Vec<OverlayAffectedTarget>,
    /// AOSP retains the live mutation when AtomicFile persistence fails.
    pub persistence_error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Runtime priority operation supported by API-34 `OverlayManagerSettings`.
pub enum OverlayPriorityChange {
    /// Places the overlay immediately above another mutable overlay with the same target.
    Above(OverlayIdentifier),
    /// Places the overlay at the highest runtime priority.
    Highest,
    /// Places the overlay at the lowest runtime priority.
    Lowest,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::overlay_resources) struct PersistedOverlay {
    pub identifier: OverlayIdentifier,
    pub user_id: u32,
    pub target_package_name: String,
    pub target_overlayable_name: Option<String>,
    pub base_code_path: String,
    pub state: OverlayState,
    pub enabled: bool,
    pub mutable: bool,
    pub priority: i32,
    pub category: Option<String>,
    pub fabricated: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct OverlayRecord {
    persisted: PersistedOverlay,
    has_idmap: bool,
}

struct State {
    generation: u64,
    records: Vec<OverlayRecord>,
    package_generations: BTreeMap<u32, u64>,
    targets: BTreeMap<(u32, String), OverlayTargetPackageFacts>,
}

/// Per-system-server owner of API-34 overlay settings, idmaps, and Resources projections.
pub struct OverlayManagerResourcesAuthority {
    state: Mutex<State>,
    store: OverlaySettingsStore,
    idmap: Arc<dyn OverlayIdmapAuthority>,
    default_overlay_packages: Vec<String>,
    restore_error: Option<String>,
}

impl OverlayManagerResourcesAuthority {
    /// Restores overlays.xml, removes dead users and shell fabricated rows, then cleans stale
    /// fabricated idmaps before any projection can be observed.
    pub fn restore(
        data_root: impl AsRef<Path>,
        write_binary_xml: bool,
        idmap: Arc<dyn OverlayIdmapAuthority>,
        alive_user_ids: &BTreeSet<u32>,
        system_shell_package: Option<&str>,
        default_overlay_packages: Vec<String>,
    ) -> Result<Self, String> {
        let mut seen_defaults = BTreeSet::new();
        for package in &default_overlay_packages {
            if invalid_name(package) || !seen_defaults.insert(package.clone()) {
                return Err("invalid or duplicate default Overlay package".to_owned());
            }
        }
        let store = OverlaySettingsStore::for_data_root(data_root, write_binary_xml);
        let (restored, restore_error) = match store.load() {
            Ok(records) => (records, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        let records = restored
            .into_iter()
            .filter(|v| alive_user_ids.contains(&v.user_id))
            .filter(|v| {
                !(v.fabricated
                    && system_shell_package.map_or(false, |p| v.identifier.package_name() == p))
            })
            .map(|persisted| OverlayRecord {
                persisted,
                has_idmap: false,
            })
            .collect::<Vec<_>>();
        let mut authority = Self {
            state: Mutex::new(State {
                generation: allocate_generation()?,
                records,
                package_generations: BTreeMap::new(),
                targets: BTreeMap::new(),
            }),
            store,
            idmap,
            default_overlay_packages,
            restore_error,
        };
        if let Err(error) = authority.clean_stale_fabricated_overlays() {
            log::warn!("Overlay fabricated cache cleanup failed: {error}");
            authority.restore_error = Some(match authority.restore_error.take() {
                Some(restore) => format!("{restore}; fabricated cleanup: {error}"),
                None => format!("fabricated cleanup: {error}"),
            });
        }
        Ok(authority)
    }

    /// Returns the AtomicFile-backed `system/overlays.xml` path owned by OverlayManager.
    pub fn settings_path(&self) -> &Path {
        self.store.path()
    }
    /// Returns the current projection generation, failing if the owner lock is poisoned.
    pub fn generation(&self) -> Result<u64, String> {
        Ok(self.lock()?.generation)
    }
    /// Non-fatal boot restore failure which caused AOSP-compatible empty settings recovery.
    pub fn restore_error(&self) -> Option<&str> {
        self.restore_error.as_deref()
    }

    /// Mirrors updateOverlaysForUser: Package truth wins after restore, mutable enablement survives
    /// compatible updates, immutable configuration changes reinitialize, and idmaps are verified
    /// before a generation becomes visible.
    pub fn reconcile_user(
        &self,
        snapshot: OverlayUserPackageSnapshot,
    ) -> Result<OverlayUpdateOutcome, String> {
        let targets = snapshot.validate()?;
        let mut state = self.lock()?;
        let package_generation_changed =
            state.package_generations.get(&snapshot.user_id) != Some(&snapshot.package_generation);
        let current_targets = state
            .targets
            .iter()
            .filter(|((user_id, _), _)| *user_id == snapshot.user_id)
            .map(|((_, name), facts)| (name.clone(), facts.clone()))
            .collect::<BTreeMap<_, _>>();
        let targets_changed = current_targets != targets;
        let old = state
            .records
            .iter()
            .filter(|r| r.persisted.user_id == snapshot.user_id)
            .cloned()
            .map(|r| (r.persisted.identifier.clone(), r))
            .collect::<BTreeMap<_, _>>();
        // updateOverlaysForUser also returns every installed target overlaid by another
        // installed package, even when restored OverlayInfo/idmaps are unchanged. Package's
        // per-user overlay paths are not persisted; a new system_server or user initialization
        // must publish them again. Record deltas alone would silently lose RROs after restart.
        let mut affected: BTreeSet<_> = snapshot.overlays.iter()
            .filter(|overlay| targets.contains_key(&overlay.target_package_name))
            .map(|overlay| (snapshot.user_id, overlay.target_package_name.clone()))
            .collect();
        let mut seen = BTreeSet::new();
        for facts in &snapshot.overlays {
            seen.insert(facts.identifier.clone());
        }
        let removed = old
            .iter()
            .filter(|(id, _)| !seen.contains(*id))
            .map(|(_, record)| record.clone())
            .collect::<Vec<_>>();
        for record in &removed {
            affected.insert((
                snapshot.user_id,
                record.persisted.target_package_name.clone(),
            ));
        }
        state.records.retain(|record| {
            record.persisted.user_id != snapshot.user_id
                || seen.contains(&record.persisted.identifier)
        });

        for facts in &snapshot.overlays {
            let previous = old.get(&facts.identifier);
            let reinitialize = previous.map_or(true, |v| must_reinitialize(v, facts));
            let enabled = if reinitialize {
                facts.configured_enabled
            } else {
                previous.expect("present").persisted.enabled
            };
            if let Some(previous) = previous {
                if previous.persisted.target_package_name != facts.target_package_name {
                    affected.insert((
                        snapshot.user_id,
                        previous.persisted.target_package_name.clone(),
                    ));
                }
            }
            let (overlay_state, has_idmap, idmap_modified) = self.resolve_state(
                snapshot.user_id,
                facts,
                targets.get(&facts.target_package_name),
                enabled,
            )?;
            let record = OverlayRecord {
                persisted: PersistedOverlay {
                    identifier: facts.identifier.clone(),
                    user_id: snapshot.user_id,
                    target_package_name: facts.target_package_name.clone(),
                    target_overlayable_name: facts.target_overlayable_name.clone(),
                    base_code_path: facts.base_code_path.clone(),
                    state: overlay_state,
                    enabled,
                    mutable: facts.mutable,
                    priority: facts.priority,
                    category: facts.category.clone(),
                    fabricated: facts.fabricated,
                },
                has_idmap,
            };
            if previous != Some(&record) || idmap_modified {
                affected.insert((snapshot.user_id, facts.target_package_name.clone()));
            }
            match find_index_optional(&state.records, snapshot.user_id, &facts.identifier) {
                Some(index)
                    if !reinitialize
                        && state.records[index].persisted.priority == facts.priority =>
                {
                    // Compatible package refresh updates facts in place and preserves runtime
                    // priority order serialized by OverlayManagerSettings.
                    state.records[index] = record;
                }
                Some(index) => {
                    state.records.remove(index);
                    insert_configured_priority(&mut state.records, record);
                }
                None => insert_configured_priority(&mut state.records, record),
            }
        }
        // API-34 computes the category set once, then enables every legacy default whose category
        // was not already enabled. It intentionally does not add categories while iterating.
        let enabled_categories = state
            .records
            .iter()
            .filter(|record| {
                record.persisted.user_id == snapshot.user_id
                    && record.persisted.state.exposes_assets()
            })
            .map(|record| record.persisted.category.clone())
            .collect::<BTreeSet<_>>();
        for package in &self.default_overlay_packages {
            let identifier = OverlayIdentifier {
                package_name: package.clone(),
                overlay_name: None,
            };
            let Some(index) =
                find_index_optional(&state.records, snapshot.user_id, &identifier)
            else {
                continue;
            };
            if !enabled_categories.contains(&state.records[index].persisted.category)
                && state.records[index].persisted.mutable
                && !state.records[index].persisted.enabled
            {
                state.records[index].persisted.enabled = true;
                state.records[index].persisted.state = if state.records[index].has_idmap
                {
                    OverlayState::Enabled
                } else {
                    OverlayState::NoIdmap
                };
                affected.insert((
                    snapshot.user_id,
                    state.records[index].persisted.target_package_name.clone(),
                ));
            }
        }
        state
            .targets
            .retain(|(user, _), _| *user != snapshot.user_id);
        state.targets.extend(
            targets
                .into_iter()
                .map(|(name, facts)| ((snapshot.user_id, name), facts)),
        );
        state
            .package_generations
            .insert(snapshot.user_id, snapshot.package_generation);
        for record in removed {
            if !enabled_any_user(&state.records, &record.persisted.identifier) {
                let _ = self
                    .idmap
                    .remove(&record.persisted.base_code_path, record.persisted.user_id);
            }
        }
        if affected.is_empty() && !package_generation_changed && !targets_changed {
            return Ok(unchanged(&state));
        }
        self.finish(&mut state, affected)
    }

    /// Removes all settings and target truth for a deleted Android user and releases unused idmaps.
    pub fn remove_user(&self, user_id: u32) -> Result<OverlayUpdateOutcome, String> {
        let mut state = self.lock()?;
        let removed = state
            .records
            .iter()
            .filter(|r| r.persisted.user_id == user_id)
            .cloned()
            .collect::<Vec<_>>();
        let affected = removed
            .iter()
            .map(|r| (user_id, r.persisted.target_package_name.clone()))
            .collect();
        state.records.retain(|r| r.persisted.user_id != user_id);
        state.targets.retain(|(user, _), _| *user != user_id);
        state.package_generations.remove(&user_id);
        for record in removed {
            if !enabled_any_user(&state.records, &record.persisted.identifier) {
                let _ = self
                    .idmap
                    .remove(&record.persisted.base_code_path, record.persisted.user_id);
            }
        }
        self.finish(&mut state, affected)
    }

    /// Applies API-34 runtime enablement to a mutable overlay for one user.
    pub fn set_enabled(
        &self,
        user_id: u32,
        identifier: &OverlayIdentifier,
        enabled: bool,
    ) -> Result<OverlayUpdateOutcome, String> {
        let mut state = self.lock()?;
        let index = find_index(&state.records, user_id, identifier)?;
        let record = &mut state.records[index];
        if !record.persisted.mutable {
            return Err("cannot enable an immutable overlay at runtime".to_owned());
        }
        if record.persisted.enabled == enabled {
            return Ok(unchanged(&state));
        }
        record.persisted.enabled = enabled;
        record.persisted.state = if !record.has_idmap {
            OverlayState::NoIdmap
        } else if enabled {
            OverlayState::Enabled
        } else {
            OverlayState::Disabled
        };
        let affected = BTreeSet::from([(user_id, record.persisted.target_package_name.clone())]);
        self.finish(&mut state, affected)
    }

    /// Reorders a mutable overlay using `OverlayManagerSettings` target and identity constraints.
    pub fn change_priority(
        &self,
        user_id: u32,
        identifier: &OverlayIdentifier,
        change: OverlayPriorityChange,
    ) -> Result<OverlayUpdateOutcome, String> {
        let mut state = self.lock()?;
        let index = find_index(&state.records, user_id, identifier)?;
        if !state.records[index].persisted.mutable {
            return Err("cannot change priority of an immutable overlay".to_owned());
        }
        let target = state.records[index].persisted.target_package_name.clone();
        let insertion = match &change {
            OverlayPriorityChange::Above(parent) => {
                if parent == identifier {
                    return Ok(unchanged(&state));
                }
                let parent_index = find_index(&state.records, user_id, parent)?;
                if state.records[parent_index].persisted.target_package_name != target {
                    return Err("overlay priority parent has a different target".to_owned());
                }
                parent_index + 1
            }
            OverlayPriorityChange::Highest => state.records.len(),
            OverlayPriorityChange::Lowest => 0,
        };
        let record = state.records.remove(index);
        let adjusted = if index < insertion {
            insertion.saturating_sub(1)
        } else {
            insertion
        };
        if adjusted == index {
            state.records.insert(index, record);
            return Ok(unchanged(&state));
        }
        let adjusted = adjusted.min(state.records.len());
        state.records.insert(adjusted, record);
        self.finish(&mut state, BTreeSet::from([(user_id, target)]))
    }

    /// Removes the shared idmap and rejects resource projections until a Package reconciliation
    /// re-verifies or recreates it.
    pub fn invalidate_idmap(
        &self,
        user_id: u32,
        identifier: &OverlayIdentifier,
    ) -> Result<OverlayUpdateOutcome, String> {
        let mut state = self.lock()?;
        let index = find_index(&state.records, user_id, identifier)?;
        self.idmap
            .remove(&state.records[index].persisted.base_code_path, user_id)?;
        let mut affected = BTreeSet::new();
        for record in state
            .records
            .iter_mut()
            .filter(|r| r.persisted.identifier == *identifier)
        {
            if record.persisted.state.exposes_assets() {
                affected.insert((
                    record.persisted.user_id,
                    record.persisted.target_package_name.clone(),
                ));
            }
            record.has_idmap = false;
            record.persisted.state = OverlayState::NoIdmap;
        }
        self.finish(&mut state, affected)
    }

    fn resolve_state(
        &self,
        user_id: u32,
        facts: &OverlayPackageFacts,
        target: Option<&OverlayTargetPackageFacts>,
        enabled: bool,
    ) -> Result<(OverlayState, bool, bool), String> {
        // updateState attempts creation before calculateNewState's replacement/missing flags.
        // Immutable framework overlays skip creation, not the subsequent existence check.
        let verified = if let Some(target) = target.filter(|_| {
            facts.target_package_name != FRAMEWORK_PACKAGE || facts.mutable
        }) {
            let request = IdmapRequest {
                target_apk_path: target.base_apk_path.clone(),
                overlay_path: facts.base_code_path.clone(),
                overlay_name: facts.identifier.overlay_name.clone(),
                fulfilled_policies: facts.fulfilled_policies,
                enforce_overlayable: facts.enforce_overlayable,
                user_id,
            };
            match self.idmap.verify_or_create(&request) {
                Ok(result) => result,
                Err(error) => {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "OverlayManager",
                        &format!("failed to generate idmap for {} and {}: {error}",
                            request.target_apk_path, request.overlay_path));
                    None
                }
            }
        } else { None };
        let modified = verified.as_ref().map_or(false, |result| result.modified);
        if facts.target_replacing {
            return Ok((OverlayState::TargetReplacing, false, modified));
        }
        if facts.overlay_replacing {
            return Ok((OverlayState::OverlayReplacing, false, modified));
        }
        if facts.system_update_uninstall {
            return Ok((OverlayState::SystemUpdateUninstall, false, modified));
        }
        if target.is_none() {
            return Ok((OverlayState::MissingTarget, false, modified));
        }
        // A failed verify/create is not proof that the existing file disappeared. Conversely,
        // immutable/fabricated status is not proof of a usable idmap. Preserve the original
        // IDMAP_IS_VERIFIED short-circuit followed by IdmapDaemon.idmapExists.
        let exists = verified.is_some()
            || self.idmap.idmap_exists(&facts.base_code_path, user_id);
        Ok((if !exists { OverlayState::NoIdmap }
            else if enabled { OverlayState::Enabled }
            else { OverlayState::Disabled }, exists, modified))
    }

    fn finish(
        &self,
        state: &mut State,
        affected: BTreeSet<(u32, String)>,
    ) -> Result<OverlayUpdateOutcome, String> {
        state.generation = allocate_generation()?;
        let persistence_error = self
            .store
            .write(state.records.iter().map(|r| &r.persisted))
            .err();
        Ok(OverlayUpdateOutcome {
            generation: state.generation,
            affected_targets: affected
                .into_iter()
                .map(|(user_id, package_name)| OverlayAffectedTarget {
                    user_id,
                    package_name,
                })
                .collect(),
            persistence_error,
        })
    }

    fn clean_stale_fabricated_overlays(&self) -> Result<(), String> {
        let retained = self
            .lock()?
            .records
            .iter()
            .filter(|r| r.persisted.fabricated)
            .map(|r| r.persisted.base_code_path.clone())
            .collect::<BTreeSet<_>>();
        for path in self.idmap.fabricated_overlay_paths()? {
            if !retained.contains(&path) {
                self.idmap.delete_fabricated_overlay(&path)?;
            }
        }
        Ok(())
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, String> {
        self.state
            .lock()
            .map_err(|_| "Overlay state lock poisoned".to_owned())
    }
}

fn must_reinitialize(old: &OverlayRecord, facts: &OverlayPackageFacts) -> bool {
    old.persisted.target_package_name != facts.target_package_name
        || old.persisted.target_overlayable_name != facts.target_overlayable_name
        || old.persisted.fabricated
        || old.persisted.mutable != facts.mutable
        || (!facts.mutable && old.persisted.enabled != facts.configured_enabled)
}

fn records_for_target<'a>(
    records: &'a [OverlayRecord],
    user_id: u32,
    target: &str,
) -> Vec<&'a OverlayRecord> {
    records
        .iter()
        .filter(|r| r.persisted.user_id == user_id && r.persisted.target_package_name == target)
        .collect()
}

fn insert_configured_priority(records: &mut Vec<OverlayRecord>, record: OverlayRecord) {
    // OverlayManagerSettings.init scans from the end and inserts after the last item whose
    // configured priority is less than or equal to the new item.
    let index = records
        .iter()
        .rposition(|parent| parent.persisted.priority <= record.persisted.priority)
        .map_or(0, |index| index + 1);
    records.insert(index, record);
}

fn enabled_any_user(records: &[OverlayRecord], id: &OverlayIdentifier) -> bool {
    records
        .iter()
        .any(|r| r.persisted.identifier == *id && r.persisted.state.exposes_assets())
}

fn find_index(
    records: &[OverlayRecord],
    user_id: u32,
    id: &OverlayIdentifier,
) -> Result<usize, String> {
    records
        .iter()
        .position(|r| r.persisted.user_id == user_id && r.persisted.identifier == *id)
        .ok_or_else(|| format!("unknown overlay {:?} for user {user_id}", id))
}

fn find_index_optional(
    records: &[OverlayRecord],
    user_id: u32,
    id: &OverlayIdentifier,
) -> Option<usize> {
    records
        .iter()
        .position(|r| r.persisted.user_id == user_id && r.persisted.identifier == *id)
}

fn unchanged(state: &State) -> OverlayUpdateOutcome {
    OverlayUpdateOutcome {
        generation: state.generation,
        affected_targets: Vec::new(),
        persistence_error: None,
    }
}

fn allocate_generation() -> Result<u64, String> {
    NEXT_GENERATION
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |v| v.checked_add(1))
        .map_err(|_| "Overlay generation exhausted".to_owned())
}

fn invalid_name(value: &str) -> bool {
    value.is_empty() || value.as_bytes().contains(&0)
}

fn canonical_absolute_path(value: &str) -> bool {
    let path = Path::new(value);
    path.is_absolute()
        && !value.as_bytes().contains(&0)
        && path
            .components()
            .all(|v| matches!(v, Component::RootDir | Component::Normal(_)))
}

/// Returns the API-34 OverlayManager settings location below the supplied `/data` root.
pub fn default_settings_path(data_root: impl AsRef<Path>) -> PathBuf {
    data_root.as_ref().join("system/overlays.xml")
}

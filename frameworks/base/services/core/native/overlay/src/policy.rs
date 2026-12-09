// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IdmapManager policy and PackageManagerHelper user-inventory composition.
//! Package supplies facts/signature checks; OverlayActorEnforcer resolves the actor URI here.

use crate::overlay_resources::{OverlayIdentifier, OverlayManagerResourcesAuthority, OverlayPackageFacts,
    OverlayTargetPackageFacts, OverlayUpdateOutcome, OverlayUserPackageSnapshot};
use crate::native_package_service::{OverlayPaths, PackageOverlayFactsSource, PackageOverlayPathsUpdate,
    PackageOverlayPolicyInputs, PackageOverlayUserSnapshot};
use native_framework::native_uri::StringUri;
use overlayable_policy_aidl::aidl::android::os::OverlayablePolicy::OverlayablePolicy as Policy;
use std::collections::BTreeSet;
use std::sync::Mutex;

static VENDOR_IS_Q_OR_LATER: Mutex<Option<Result<bool, String>>> = Mutex::new(None);

/// Original OMS updateTargetPackagesLocked result before its FgThread notifications.
pub struct OverlayPackageReconciliation {
    /// Overlay selection/persistence outcome, including nonfatal persistence failure.
    pub overlay: OverlayUpdateOutcome,
    /// Committed Package paths; caller notifies AMS only for actually changed packages.
    pub package: PackageOverlayPathsUpdate,
}

fn enforce_overlayable(inputs: &PackageOverlayPolicyInputs) -> Result<bool, String> {
    if inputs.target_sdk_version >= 29 {
        return Ok(true);
    }
    if inputs.is_vendor {
        return VENDOR_IS_Q_OR_LATER.lock()
            .map_err(|_| "IdmapManager vendor version lock poisoned".to_owned())?
            .get_or_insert_with(|| {
            let value = rustutils::system_properties::read("ro.vndk.version")
                .map_err(|error| error.to_string())?
                .unwrap_or_else(|| "29".to_owned());
            // API-34 treats non-numeric development codenames as Q or later.
            Ok(value.parse::<i32>().map_or(true, |version| version >= 29))
        }).clone();
    }
    Ok(!(inputs.is_system || inputs.platform_signed))
}

pub(super) fn actor_package(source: &PackageOverlayFactsSource, actor: &str)
    -> Result<Option<String>, String>
{
    let uri = StringUri::parse(actor);
    if uri.scheme() != Some(&[111, 118, 101, 114, 108, 97, 121][..]) {
        return Ok(None);
    }
    let segments = uri.path_segments()?;
    if segments.len() != 1 {
        return Ok(None);
    }
    let Some(namespace) = uri.authority()? else { return Ok(None) };
    // SystemConfig XML keys cannot contain unpaired surrogates. Such a URI cannot match.
    let (Ok(namespace), Ok(name)) = (String::from_utf16(&namespace),
        String::from_utf16(&segments[0])) else { return Ok(None) };
    Ok(source.named_actor_package(&namespace, &name)?.filter(|name| !name.is_empty()))
}

fn fulfilled_policies(source: &PackageOverlayFactsSource, snapshot: &PackageOverlayUserSnapshot,
    package_name: &str, inputs: &PackageOverlayPolicyInputs) -> Result<i32, String>
{
    // Use the original generated AIDL values, also consumed by the idmap2 C++ owner.
    let mut policies = Policy::PUBLIC.0;
    if inputs.target_signatures_match {
        policies |= Policy::SIGNATURE.0;
    }
    // IdmapManager.matchesActorSignature catches IOException while reading overlayable info;
    // unreadable/missing info removes only the actor bit, not other independently met policies.
    if let Ok(Some(actor)) = &inputs.target_overlayable_actor {
        if let Some(actor_package) = actor_package(source, actor)? {
            if source.signatures_matching(&actor_package, package_name, snapshot)? {
                policies |= Policy::ACTOR_SIGNATURE.0;
            }
        }
    }
    if inputs.config_signatures_match {
        policies |= Policy::CONFIG_SIGNATURE.0;
    }
    // Order is significant: all read-only partitions also carry Package's system scan flag.
    policies |= if inputs.is_vendor { Policy::VENDOR_PARTITION.0 }
        else if inputs.is_product { Policy::PRODUCT_PARTITION.0 }
        else if inputs.is_odm { Policy::ODM_PARTITION.0 }
        else if inputs.is_oem { Policy::OEM_PARTITION.0 }
        else if inputs.is_system || inputs.is_system_ext { Policy::SYSTEM_PARTITION.0 }
        else { 0 };
    Ok(policies)
}

fn overlay_facts(source: &PackageOverlayFactsSource, snapshot: &PackageOverlayUserSnapshot)
    -> Result<OverlayUserPackageSnapshot, String> {
    let targets = snapshot.targets().iter().map(|target| OverlayTargetPackageFacts {
        package_name: target.package_name().to_owned(),
        resource_package_name: target.resource_package_name().to_owned(),
        package_version_code: target.package_version_code(),
        uid: target.uid(),
        base_apk_path: target.base_apk_path().to_owned(),
    }).collect();
    let overlays = snapshot.overlays().iter().map(|overlay| {
        Ok(OverlayPackageFacts {
            identifier: OverlayIdentifier::new(overlay.package_name(), None)?,
            target_package_name: overlay.target_package_name().to_owned(),
            target_overlayable_name: overlay.target_overlayable_name().map(str::to_owned),
            base_code_path: overlay.base_code_path().to_owned(),
            category: overlay.category().map(str::to_owned),
            mutable: overlay.mutable(),
            configured_enabled: overlay.configured_enabled(),
            priority: overlay.priority(),
            fabricated: overlay.fabricated(),
            fulfilled_policies: fulfilled_policies(source, snapshot,
                overlay.package_name(), overlay.policy_inputs())?,
            enforce_overlayable: enforce_overlayable(overlay.policy_inputs())?,
            target_replacing: false,
            overlay_replacing: overlay.overlay_replacing(),
            system_update_uninstall: overlay.system_update_uninstall(),
        })
    }).collect::<Result<Vec<_>, String>>()?;
    if !source.user_snapshot_is_current(snapshot)? {
        return Err("Package generation changed during Overlay policy calculation".to_owned());
    }
    Ok(OverlayUserPackageSnapshot { package_generation: snapshot.package_generation(),
        user_id: snapshot.user_id(), targets, overlays })
}

impl OverlayManagerResourcesAuthority {
    /// Reconciles installed APK overlays from the same live Package authority used by Resources.
    /// The SystemServer constructor/lifecycle calls this before publishing resource projections.
    /// No Package or SystemConfig lock is held during idmap IPC or Overlay persistence.
    pub fn reconcile_package_user(&self, source: &PackageOverlayFactsSource, user_id: u32,
        expected_package_generation: Option<u64>) -> Result<OverlayPackageReconciliation, String>
    {
        let snapshot = source.user_snapshot(user_id, expected_package_generation)?;
        let outcome = self.reconcile_user(overlay_facts(source, &snapshot)?)?;
        if !source.user_snapshot_is_current(&snapshot)? {
            // Resources joins still reject this old generation. The lifecycle caller must
            // reconcile the current Package generation before publishing its configuration.
            return Err("Package generation changed during Overlay reconciliation".to_owned());
        }
        let state = self.lock()?;
        if state.generation != outcome.generation {
            return Err("Overlay changed before Package path publication".to_owned());
        }
        let targets = outcome.affected_targets.iter().filter(|target| target.user_id == user_id)
            .map(|target| target.package_name.clone()).collect();
        let package = publish_package_paths(source, &snapshot, &state.records, targets)?;
        Ok(OverlayPackageReconciliation { overlay: outcome, package })
    }

    /// Original setEnabledExclusiveInCategory body after the Binder actor check.
    /// Mutates one user's category and publishes the selected paths to Package once.
    pub fn set_enabled_exclusive_in_category(&self, source: &PackageOverlayFactsSource,
        user_id: u32, identifier: &OverlayIdentifier) -> Result<OverlayPackageReconciliation, String> {
        let snapshot = source.user_snapshot(user_id, None)?;
        let facts = overlay_facts(source, &snapshot)?;
        let targets = facts.validate()?;
        let mut state = self.lock()?;
        let winner = crate::overlay_resources::find_index(&state.records, user_id, identifier)?;
        let selected = &state.records[winner].persisted;
        if !selected.mutable {
            return Err("cannot enable immutable overlay packages in runtime".to_owned());
        }
        let target = selected.target_package_name.clone();
        // Package Settings.systemReady and other unrelated changes advance its snapshot.
        // Check the actual target and its definitions before publishing against today's snapshot.
        if state.targets.get(&(user_id, target.clone())) != targets.get(&target) {
            return Err(format!("Overlay target changed before category selection: {target}"));
        }
        let records = crate::overlay_resources::records_for_target(&state.records, user_id, &target)
            .into_iter().filter(|record| !record.persisted.fabricated).collect::<Vec<_>>();
        let mut live_overlays = facts.overlays.iter().filter(|overlay| overlay.target_package_name == target
            && !overlay.fabricated);
        let published = live_overlays.try_fold(0, |count, overlay| {
            let record = records.iter().find(|record| record.persisted.identifier == overlay.identifier)?;
            let previous = &record.persisted;
            (!crate::overlay_resources::must_reinitialize(record, overlay) && previous.category == overlay.category
                && previous.base_code_path == overlay.base_code_path).then_some(count + 1)
        });
        if published != Some(records.len()) {
            return Err(format!("Overlay package definitions changed before category selection: {target}"));
        }
        let candidates = state.records.iter().enumerate().filter(|(index, record)| {
            let overlay = &record.persisted;
            *index != winner && overlay.user_id == user_id && overlay.mutable
                && overlay.target_package_name == target && overlay.category == selected.category
        }).map(|(index, _)| index).chain(std::iter::once(winner));
        // Resolve all original affected OverlayInfos before writing any of them.
        let candidates = candidates.map(|index| {
            let record = &state.records[index];
            facts.overlays.iter().find(|overlay| overlay.identifier == record.persisted.identifier)
                .map(|overlay| (index, overlay))
                .ok_or_else(|| format!("Overlay package facts changed for {:?}", record.persisted.identifier))
        }).collect::<Result<Vec<_>, _>>()?;
        let mut records = state.records.clone();
        let mut modified = false;
        for (index, facts) in candidates {
            let enabled = index == winner;
            let (status, has_idmap, idmap_modified) = self.resolve_state(user_id, facts,
                targets.get(&target), enabled)?;
            let entry = &mut records[index];
            entry.persisted.enabled = enabled;
            entry.persisted.state = status;
            entry.has_idmap = has_idmap;
            modified |= idmap_modified || *entry != state.records[index];
        }
        if !modified {
            return Ok(OverlayPackageReconciliation { overlay: crate::overlay_resources::unchanged(&state),
                package: PackageOverlayPathsUpdate { package_generation: snapshot.package_generation(),
                    updated_packages: BTreeSet::new(), invalid_packages: BTreeSet::new() } });
        }
        let package = publish_package_paths(source, &snapshot, &records, vec![target.clone()])?;
        state.records = records;
        let overlay = self.finish(&mut state, BTreeSet::from([(user_id, target)]))?;
        Ok(OverlayPackageReconciliation { overlay, package })
    }
}

fn publish_package_paths(source: &PackageOverlayFactsSource, snapshot: &PackageOverlayUserSnapshot,
    records: &[crate::overlay_resources::OverlayRecord], targets: Vec<String>) -> Result<PackageOverlayPathsUpdate, String> {
    let user_id = snapshot.user_id();
    let targets = if targets.iter().any(|name| name == crate::overlay_resources::FRAMEWORK_PACKAGE) {
        source.target_package_names(snapshot)?
    } else { targets };
    let enabled_paths = |target: &str, include_immutable: bool| {
        let mut paths = OverlayPaths::default();
        for record in crate::overlay_resources::records_for_target(records, user_id, target) {
            if !record.persisted.state.exposes_assets()
                || (!include_immutable && !record.persisted.mutable) { continue; }
            if record.persisted.fabricated {
                paths.add_non_apk_path(record.persisted.base_code_path.clone());
            } else {
                paths.add_apk_path(record.persisted.base_code_path.clone());
            }
        }
        paths
    };
    let framework = enabled_paths(crate::overlay_resources::FRAMEWORK_PACKAGE, false);
    let pending = targets.into_iter().map(|target| {
        let mut paths = OverlayPaths::default();
        paths.add_all(&framework);
        if target != crate::overlay_resources::FRAMEWORK_PACKAGE {
            paths.add_all(&enabled_paths(&target, true));
        }
        (target, paths)
    }).collect::<Vec<_>>();
    // Same direction as original mLock -> Package mOverlayPathsLock/mLock. Package never
    // queries Overlay while committing; notifications are returned for dispatch after unlock.
    source.set_enabled_overlay_packages(snapshot, &pending)
}

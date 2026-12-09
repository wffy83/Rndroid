// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PreBootBroadcaster's PackageManager.queryBroadcastReceiversAsUser with
//! MATCH_SYSTEM_ONLY. This projects one live Package snapshot; it owns no receiver list.
use super::{PackageSnapshotAuthority, UnpublishedNativePackageOwner};
use native_framework::native_intent::{ComponentName, Intent};
use native_framework::native_handler_runtime::CallbackFailure;
use crate::native_package_state::component_resolver::{ComponentQuery, ComponentResolver,
    MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE, MATCH_SYSTEM_ONLY};
use crate::native_package_state::manifest::ComponentKind;

const SYSTEM_UID: i32 = 1_000;

/// A Package-owner view of resolved PRE_BOOT_COMPLETED manifest receivers.
#[derive(Clone)]
pub struct NativePreBootPackageAdapter {
    package: PackageSnapshotAuthority,
    metadata: super::package_binder::MetadataSources,
}

impl NativePreBootPackageAdapter {
    pub(crate) fn new(package: PackageSnapshotAuthority,
        metadata: super::package_binder::MetadataSources) -> Self { Self { package, metadata } }

    /// Captures one Computer before the original UserManagerInternal query. No Package data
    /// lock crosses the User/Storage call, and no Controller state is passed as a PM flag.
    /// ComponentResolver retains the original sort/dedup and serial delivery order.
    pub fn query_pre_boot_receivers(&self, user_id: u32)
        -> Result<Vec<ComponentName>, CallbackFailure> {
        let native = |error: String| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, error));
        let computer = self.package.computer_snapshots.unfiltered(&self.package).map_err(native)?;
        let snapshot = &computer.state;
        let sources = self.metadata.lock()
            .map_err(|_| native("Package metadata source lock poisoned".to_owned()))?
            .clone().ok_or_else(|| native("Package metadata sources missing before publication".to_owned()))?;
        if !sources.users.exists(user_id).map_err(native)? {
            return Ok(Vec::new());
        }
        // MATCH_SYSTEM_ONLY is the original caller's sole PM flag; it expresses no direct-
        // boot opinion. PMS's existing source holds the SAME UMS authority as LocalService.
        let unlocking_or_unlocked = (sources.user_is_unlocking_or_unlocked)(user_id)
            .map_err(native)?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(||
            native("Package manifests are not restored for PRE_BOOT_COMPLETED".to_owned()))?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(||
            native("Package AppsFilter is not restored for PRE_BOOT_COMPLETED".to_owned()))?;
        let intent = Intent {
            action: Some("android.intent.action.PRE_BOOT_COMPLETED".to_owned()),
            ..Intent::default()
        };
        let flags = MATCH_SYSTEM_ONLY | MATCH_DIRECT_BOOT_AWARE |
            if unlocking_or_unlocked { MATCH_DIRECT_BOOT_UNAWARE } else { 0 };
        Ok(ComponentResolver::new(&snapshot.settings, manifests,
            &snapshot.user_states, apps_filter).query(&ComponentQuery {
                intent: intent.query(), kind: ComponentKind::Receiver, flags,
                user_id, calling_uid: SYSTEM_UID,
            }).into_iter().map(|receiver| ComponentName::new(
                receiver.package_name, receiver.class_name)).collect())
    }
}

impl UnpublishedNativePackageOwner {
    /// Same Package Computer and existing User metadata-source slot as public PM queries.
    /// The slot is retained before publication, then read live when the PRE_BOOT query runs.
    pub fn pre_boot_package_adapter(&self) -> Result<NativePreBootPackageAdapter, String> {
        let metadata = self.lock_composition()?.package_metadata_sources.clone();
        Ok(NativePreBootPackageAdapter::new(self.snapshot_authority(), metadata))
    }
}

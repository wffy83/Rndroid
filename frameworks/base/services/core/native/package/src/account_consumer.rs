// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned facts used by Account's API-34 `AccountAuthenticatorCache` path.

use super::PackageSnapshotAuthority;
use crate::native_package_state::component_resolver::{
    ComponentQuery, ComponentResolver, IntentQuery, MATCH_DIRECT_BOOT_AWARE,
    MATCH_DIRECT_BOOT_UNAWARE, MATCH_INSTANT,
};
use crate::native_package_state::manifest::{ComponentKind, ManifestMetaDataValue};
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeApplicationResources::NativeApplicationResources;

const ACCOUNT_AUTHENTICATOR_ACTION: &str = "android.accounts.AccountAuthenticator";
const ACCOUNT_AUTHENTICATOR_META_DATA: &str = "android.accounts.AccountAuthenticator";

/// One service returned by PackageManager's authenticator intent query.
#[derive(Debug)]
pub struct PackageAccountAuthenticatorCandidate {
    package_name: String,
    class_name: String,
    uid: u32,
    direct_boot_aware: bool,
    metadata_resource_id: Option<u32>,
    application_resources: NativeApplicationResources,
}

impl PackageAccountAuthenticatorCandidate {
    /// Package declaring the service.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Fully qualified service class.
    pub fn class_name(&self) -> &str {
        &self.class_name
    }

    /// Full per-user service UID.
    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// Effective ServiceInfo direct-Boot awareness.
    pub fn direct_boot_aware(&self) -> bool {
        self.direct_boot_aware
    }

    /// Resource named by `android.accounts.AccountAuthenticator` metadata. `None` matches an
    /// absent or non-resource metadata value, which RegisteredServicesCache skips after warning.
    pub fn metadata_resource_id(&self) -> Option<u32> {
        self.metadata_resource_id
    }
    /// The resolved ServiceInfo.applicationInfo's SAME immutable Package generation.
    /// RegisteredServicesCache opens XML later, at its original metadata-read point.
    pub fn application_resources(&self) -> &NativeApplicationResources { &self.application_resources }
}

/// One immutable Package generation containing the complete matching service query.
#[derive(Debug)]
pub struct PackageAccountAuthenticatorProjection {
    generation: u64,
    user_id: u32,
    candidates: Vec<PackageAccountAuthenticatorCandidate>,
}

impl PackageAccountAuthenticatorProjection {
    /// Package generation used by the complete query.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Android user queried by RegisteredServicesCache.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// ResolveInfo-ordered matching services.
    pub fn candidates(&self) -> &[PackageAccountAuthenticatorCandidate] {
        &self.candidates
    }
}

impl PackageSnapshotAuthority {
    /// Runs API-34 RegisteredServicesCache's PackageManager service query against one live
    /// Package snapshot. Account, not Package, owns XML attribute interpretation and selected
    /// service persistence; this projection stops at Package's ResolveInfo/ServiceInfo boundary.
    pub fn account_authenticator_services(
        &self,
        user_id: u32,
        bind_instant_service_allowed: bool,
    ) -> Result<PackageAccountAuthenticatorProjection, String> {
        let computer = self.computer_snapshots.unfiltered(self)?;
        let snapshot = &computer.state;
        let calling_uid = native_framework::native_binder_process::calling_uid();
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is incomplete for AccountAuthenticatorCache".to_owned()
        })?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
            "Package AppsFilter authority is incomplete for AccountAuthenticatorCache".to_owned()
        })?;
        let flags = MATCH_DIRECT_BOOT_AWARE
            | MATCH_DIRECT_BOOT_UNAWARE
            | if bind_instant_service_allowed {
                MATCH_INSTANT
            } else {
                0
            };
        let resolved = ComponentResolver::new(
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            apps_filter,
        )
        .query(&ComponentQuery {
            intent: IntentQuery {
                action: Some(ACCOUNT_AUTHENTICATOR_ACTION.to_owned()),
                ..IntentQuery::default()
            },
            kind: ComponentKind::Service,
            flags,
            user_id,
            calling_uid: calling_uid as i32,
        });

        let mut candidates = Vec::with_capacity(resolved.len());
        for service in resolved {
            let manifest = manifests.package(&service.package_name).ok_or_else(|| {
                format!(
                    "resolved authenticator service package {:?} lost its manifest",
                    service.package_name
                )
            })?;
            let component = manifest
                .components
                .iter()
                .find(|component| {
                    component.kind == ComponentKind::Service
                        && component.class_name == service.class_name
                })
                .ok_or_else(|| {
                    format!(
                        "resolved authenticator service {:?}/{} lost its manifest component",
                        service.package_name, service.class_name
                    )
                })?;
            let metadata_resource_id =
                match component.meta_data.get(ACCOUNT_AUTHENTICATOR_META_DATA) {
                    Some(ManifestMetaDataValue::Resource(resource_id)) if *resource_id != 0 => {
                        Some(*resource_id)
                    }
                    _ => None,
                };
            let setting = snapshot.settings.package(&service.package_name).ok_or_else(||
                "Resolved authenticator lost its PackageSetting".to_owned())?;
            let paths = super::activity_manager_consumer::loaded_package_facts(&service.package_name,
                manifest, setting.has_shared_user(), setting.volume_uuid(), user_id)?;
            let query = super::resource_assets_consumer::PackageResourceAssetQuery::new(
                &service.package_name, user_id, calling_uid as i32, Some(snapshot.generation))?;
            let assets = super::resource_assets_consumer::resource_assets_for_resolved_application(
                snapshot, self, &query)?;
            let base_configuration_splits = if assets.isolated_split_loading() && !assets.splits().is_empty() {
                Some(assets.split_dependencies().iter().find(|node| node.asset_index() == 0)
                    .ok_or_else(|| "Authenticator lacks base split dependency".to_owned())?
                    .configuration_asset_indices().iter().map(|index| i32::try_from(*index)
                        .map_err(|_| "Authenticator split index overflow".to_owned()))
                    .collect::<Result<Vec<_>, _>>()?)
            } else { None };
            let application_resources = NativeApplicationResources {
                packageName: service.package_name.clone(), uid: assets.uid() as i32,
                targetSdkVersion: manifest.target_sdk_version,
                requiresSmallestWidthDp: manifest.requires_smallest_width_dp,
                compatibleWidthLimitDp: manifest.compatible_width_limit_dp,
                largestWidthLimitDp: manifest.largest_width_limit_dp,
                packageGeneration: snapshot.generation as i64,
                debuggable: manifest.debuggable, dataDir: Some(paths.data_dir),
                credentialProtectedDataDir: paths.credential_protected_data_dir,
                deviceProtectedDataDir: paths.device_protected_data_dir,
                defaultToDeviceProtectedStorage: paths.default_to_device_protected_storage,
                baseResourcePath: assets.base_resource_path().to_owned(),
                splitResourcePaths: assets.splits().iter().map(|split| split.resource_path().to_owned()).collect(),
                sharedLibraryFiles: assets.shared_library_resource_paths().to_vec(),
                overlayPaths: assets.overlay_paths().map(|paths|
                    paths.overlay_paths().iter().cloned().map(Some).collect()),
                baseConfigurationSplits: base_configuration_splits,
            };
            candidates.push(PackageAccountAuthenticatorCandidate {
                package_name: service.package_name,
                class_name: service.class_name,
                uid: service.uid,
                direct_boot_aware: service.direct_boot_aware,
                metadata_resource_id,
                application_resources,
            });
        }
        Ok(PackageAccountAuthenticatorProjection {
            generation: snapshot.generation,
            user_id,
            candidates,
        })
    }

    /// Revalidates that no Package publication raced consumer adaptation.
    pub fn account_authenticator_services_are_current(
        &self,
        projection: &PackageAccountAuthenticatorProjection,
    ) -> Result<bool, String> {
        if projection.generation == 0 {
            return Ok(false);
        }
        Ok(self
            .snapshot
            .read()
            .map_err(|_| {
                "Package snapshot read lock poisoned while revalidating AccountAuthenticatorCache"
                    .to_owned()
            })?
            .generation
            == projection.generation)
    }
}

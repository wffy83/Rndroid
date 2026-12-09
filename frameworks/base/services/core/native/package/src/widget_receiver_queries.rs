// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The actual AppWidgetServiceImpl IPackageManager receiver query. Package owns
//! resolution and ActivityInfo generation; Widget retains parsing/state/persistence.
use super::{illegal_state, NativePackageManagerService};
use crate::native_package_state::component_resolver::{ComponentQuery, ComponentResolver,
    MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE, MATCH_SYSTEM_ONLY};
use crate::native_package_state::manifest::{ComponentKind, ManifestMetaDataValue};
pub(super) use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeReceiverResolveInfo::NativeReceiverResolveInfo;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeServiceMetaData::NativeServiceMetaData;

#[derive(Debug)]
struct QueryBoundary(&'static str);
impl std::fmt::Display for QueryBoundary {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Native Widget Package query {} is not paired", self.0)
    }
}
impl std::error::Error for QueryBoundary {}
pub(super) fn unpaired(path: &'static str) -> binder::Status {
    native_framework::native_binder_death::failure::callback_failure_to_status(
        native_framework::native_handler_runtime::CallbackFailure::new(QueryBoundary(path)))
}

impl NativePackageManagerService {
    pub(super) fn widget_receivers_on_computer(&self, computer: &super::super::computer::Computer,
        package: Option<&str>, component: Option<native_framework::native_intent::ComponentName>, flags: i64,
        user_id: i32, caller: i32, receiver_info: bool) -> binder::Result<Vec<NativeReceiverResolveInfo>> {
        const GET_META_DATA: u32 = 0x80;
        const GET_SHARED_LIBRARY_FILES: u32 = 0x400;
        // API 34 MATCH_DEBUG_TRIAGED_MISSING aliases MATCH_DIRECT_BOOT_AUTO, NOT 0x2000.
        const MATCH_DIRECT_BOOT_AUTO: u32 = 0x1000_0000;
        let sources = self.metadata.lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing"))?;
        let Ok(user) = u32::try_from(user_id) else { return Ok(Vec::new()); };
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(Vec::new()); }
        // ResolveIntentHelper uses requireFull=false/checkShell=false, not the
        // service-query helper's distinct cross-profile preflight permission.
        Self::enforce_provider_user_permission(&sources, caller, user,
            if receiver_info { "get receiver info" } else { "query intent receivers" })?;
        let snapshot = &computer.state;
        if Self::caller(snapshot, caller)?.is_instant_app() {
            return Err(unpaired("instant caller resolution"));
        }
        let mut flags = u32::try_from(flags).map_err(|_| unpaired("high receiver flag bits"))?;
        let expected = GET_META_DATA | GET_SHARED_LIBRARY_FILES | MATCH_DIRECT_BOOT_AUTO;
        let admitted = if receiver_info { component.is_some() && (flags == 0
            || flags == (GET_META_DATA | MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE)) }
            else { flags == expected || flags == (expected | MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE) };
        if !admitted {
            return Err(unpaired("other ActivityInfo generation flags"));
        }
        if !receiver_info && self.authority.safe_mode.load(std::sync::atomic::Ordering::Relaxed) {
            flags |= MATCH_SYSTEM_ONLY;
        }
        if flags & (MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE) == 0 {
            // Original updateFlagsForComponent consults the live User owner only
            // when BOTH direct-boot match bits are absent.
            let unlocked = (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
            flags |= MATCH_DIRECT_BOOT_AWARE | if unlocked { MATCH_DIRECT_BOOT_UNAWARE } else { 0 };
        }
        // Widget's query always clears identity to system_server. Preserve explicit
        // receiver resolution without inventing a class loader or filtering classes
        // here. Other callers' compatibility-gated intent matching remains unpaired.
        if !receiver_info && component.is_some() && !matches!(caller, 0 | 1000) {
            return Err(unpaired("explicit non-system intent-filter matching"));
        }
        let intent = native_framework::native_intent::Intent {
            action: Some("android.appwidget.action.APPWIDGET_UPDATE".to_owned()),
            package_name: package.map(str::to_owned),
            component, ..native_framework::native_intent::Intent::default()
        };
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| illegal_state("Package manifests missing"))?;
        let apps = snapshot.apps_filter.as_ref().ok_or_else(|| illegal_state("Package AppsFilter missing"))?;
        let query = ComponentQuery { intent: intent.query(), kind: ComponentKind::Receiver,
            flags, user_id: user, calling_uid: caller };
        let rows = ComponentResolver::new(&snapshot.settings, manifests, &snapshot.user_states, apps)
            .query(&query);
        let Some(user_state) = snapshot.user_states.registry(user) else { return Ok(Vec::new()); };
        rows.into_iter().filter(|row| !snapshot.visibility_state.is_hidden_until_installed(&row.package_name)
            || user_state.state(&row.package_name).installed).map(|row| {
            let manifest = manifests.package(&row.package_name)
                .ok_or_else(|| illegal_state("Resolved receiver lost Package manifest"))?;
            let declaration = manifest.components.iter().find(|entry|
                entry.kind == ComponentKind::Receiver && entry.class_name == row.class_name)
                .ok_or_else(|| illegal_state("Resolved receiver lost ParsedActivity"))?;
            let setting = snapshot.settings.package(&row.package_name)
                .ok_or_else(|| illegal_state("Resolved receiver lost PackageSetting"))?;
            let application_flags = super::super::activity_manager_consumer::application_info_flags(
                snapshot, setting, user_state, &row.package_name).public;
            // Generate paths from the selected Computer, without opening resources,
            // selecting a LoadedApk split, or doing a second Package lookup.
            let mut resources = Self::application_resource_fields_from_snapshot(snapshot, &row.package_name, user)?;
            if flags & GET_SHARED_LIBRARY_FILES == 0 { resources.sharedLibraryFiles.clear(); }
            let metadata_present = flags & GET_META_DATA != 0 && !declaration.meta_data.is_empty();
            let metadata = if metadata_present { declaration.meta_data.iter().map(|(name, value)| {
                let (kind, text, bits) = match value {
                    ManifestMetaDataValue::String(value) => (0, value.clone(), 0),
                    ManifestMetaDataValue::Boolean(value) => (1, String::new(), i64::from(*value)),
                    ManifestMetaDataValue::Integer(value) => (2, String::new(), i64::from(*value)),
                    ManifestMetaDataValue::FloatBits(value) => (3, String::new(), i64::from(*value)),
                    ManifestMetaDataValue::Resource(value) => (4, String::new(), i64::from(*value)),
                };
                NativeServiceMetaData { name: name.clone(), kind, text, bits }
            }).collect() } else { Vec::new() };
            Ok(NativeReceiverResolveInfo {
                packageName: row.package_name, className: row.class_name,
                flags: declaration.flags as i32, directBootAware: declaration.direct_boot_aware,
                metadataPresent: metadata_present, metadata, applicationFlags: application_flags as i32,
                applicationResources: resources, labelResourceId: declaration.label_resource_id as i32,
                nonLocalizedLabel: declaration.non_localized_label.clone(),
                applicationLabelResourceId: manifest.application_label_resource_id as i32,
                applicationNonLocalizedLabel: manifest.application_non_localized_label.clone(),
                iconResourceId: declaration.activity_icon_resource_id as i32,
                applicationIconResourceId: manifest.application_icon_resource_id as i32,
            })
        }).collect()
    }
}

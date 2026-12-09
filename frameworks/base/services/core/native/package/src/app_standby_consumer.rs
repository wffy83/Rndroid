// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The two live PackageManager list queries reached by AppStandby phase 500.
//! A single Computer snapshot owns each result; AppStandby owns all derived caches.

use super::PackageSnapshot;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::{
    NativeAppStandbyInstalledApplication::NativeAppStandbyInstalledApplication,
    NativeAppStandbyInstalledPackage::NativeAppStandbyInstalledPackage,
};
use crate::native_package_state::android_collections::insert_array_order;

const SYSTEM_USER: u32 = 0;

impl PackageSnapshot {
    /// Original HEADLESS_APP_CHECK_FLAGS MAIN/LAUNCHER resolver query.
    pub(super) fn app_standby_system_launcher_packages(&self, caller: i32)
        -> Result<Vec<String>, String> {
        use crate::native_package_state::component_resolver::{ComponentQuery, ComponentResolver,
            IntentQuery, MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE,
            MATCH_DISABLED_COMPONENTS, MATCH_SYSTEM_ONLY};
        use crate::native_package_state::manifest::ComponentKind;
        let manifests = self.manifests.as_ref().ok_or("Package manifests unavailable")?;
        let visibility = self.apps_filter.as_ref().ok_or("Package AppsFilter unavailable")?;
        let mut intent = IntentQuery { action: Some("android.intent.action.MAIN".to_owned()),
            ..IntentQuery::default() };
        intent.categories.insert("android.intent.category.LAUNCHER".to_owned());
        Ok(ComponentResolver::new(&self.settings, manifests, &self.user_states, visibility)
            .query(&ComponentQuery { intent, kind: ComponentKind::Activity,
                flags: MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE
                    | MATCH_DISABLED_COMPONENTS | MATCH_SYSTEM_ONLY,
                user_id: SYSTEM_USER, calling_uid: caller })
            .into_iter().map(|row| row.package_name).collect())
    }
    /// getInstalledPackagesAsUser(MATCH_DISABLED_COMPONENTS, 0). This flag does not
    /// request known/uninstalled packages: ComputerEngine traverses active mPackages order.
    pub(super) fn app_standby_installed_packages_for_system_user(
        &self,
        calling_uid: i32,
    ) -> Result<Vec<NativeAppStandbyInstalledPackage>, String> {
        self.app_standby_installed_packages(calling_uid, false)
    }

    pub(super) fn app_standby_headless_candidates(&self, calling_uid: i32)
        -> Result<Vec<String>, String> {
        self.app_standby_installed_packages(calling_uid, true)
            .map(|rows| rows.into_iter().map(|row| row.packageName).collect())
    }

    fn app_standby_installed_packages(&self, calling_uid: i32, system_only: bool)
        -> Result<Vec<NativeAppStandbyInstalledPackage>, String> {
        let user = self.user_states.registry(SYSTEM_USER).ok_or_else(|| {
            "Package system-user state is unavailable for AppStandby defaults".to_owned()
        })?;
        let manifests = self.manifests.as_ref().ok_or_else(|| {
            "Package manifests are unavailable for AppStandby defaults".to_owned()
        })?;
        let apex = self
            .active_apex_manifests
            .as_ref()
            .ok_or_else(|| "Package APEX scan is unavailable for AppStandby defaults".to_owned())?;
        let visibility = self.visibility().map_err(|error| error.to_string())?;
        let names = {
            let scan_order = self.permission_boot_scan_order.as_ref().ok_or_else(|| {
                "Package active scan order is unavailable for AppStandby defaults".to_owned()
            })?;
            let mut order = Vec::with_capacity(scan_order.len());
            for name in scan_order {
                if self.packages.package(name).is_some() {
                    insert_array_order(&mut order, name.clone());
                }
            }
            if order.len() != self.packages.packages().count() {
                return Err(
                    "Package active ArrayMap order is incomplete for AppStandby defaults"
                        .to_owned(),
                );
            }
            order
        };
        let mut rows = Vec::new();
        for name in names {
            let setting = self.settings.package(&name).ok_or_else(|| {
                format!("Package Setting {name:?} vanished during AppStandby defaults")
            })?;
            if system_only && !setting.is_system() { continue; }
            let active = self.packages.package(&name).is_some();
            if !active {
                continue;
            }
            if active && apex.package(&name).is_some() {
                continue;
            }
            let manifest = active.then(|| manifests.package(&name)).flatten();
            if active && manifest.is_none() {
                return Err(format!("Active Package {name:?} lost its manifest"));
            }
            if self.filter_shared_library_metadata(&name, calling_uid, SYSTEM_USER)?
                || visibility
                    .filter_app_access(&name, calling_uid, SYSTEM_USER, false)
                    .map_err(|error| error.to_string())?
            {
                continue;
            }
            let state = user.state(&name);
            let available = state.installed && !user.is_hidden(&name);
            // PackageInfoUtils.checkUseInstalledOrHidden has no MATCH_KNOWN fallback here.
            if !available {
                continue;
            }
            let package_name = manifest
                .and_then(|manifest| {
                    manifest
                        .static_shared_library_name
                        .as_ref()
                        .map(|_| manifest.manifest_package_name.as_str())
                })
                .or_else(|| manifest.map(|manifest| manifest.package_name.as_str()))
                .unwrap_or(&name)
                .to_owned();
            rows.push(NativeAppStandbyInstalledPackage {
                packageName: package_name,
                isSystemApp: setting.is_system(),
            });
        }
        Ok(rows)
    }

    /// getInstalledApplications(SYSTEM_PACKAGE_FLAGS) for the system Context. Those flags
    /// select Settings ArrayMap order, all users and system-only packages; they include
    /// MATCH_HIDDEN_UNTIL_INSTALLED_COMPONENTS, so neither hidden nor uninstalled rows
    /// are silently pruned. Do not de-duplicate shared-UID applications.
    pub(super) fn app_standby_installed_system_applications(
        &self,
        calling_uid: i32,
    ) -> Result<Vec<NativeAppStandbyInstalledApplication>, String> {
        let _user = self.user_states.registry(SYSTEM_USER).ok_or_else(|| {
            "Package system-user state is unavailable for AppStandby applications".to_owned()
        })?;
        let manifests = self.manifests.as_ref().ok_or_else(|| {
            "Package manifests are unavailable for AppStandby applications".to_owned()
        })?;
        let apex = self.active_apex_manifests.as_ref().ok_or_else(|| {
            "Package APEX scan is unavailable for AppStandby applications".to_owned()
        })?;
        let visibility = self.visibility().map_err(|error| error.to_string())?;
        let mut rows = Vec::new();
        for (name, setting) in self.settings.packages_in_array_map_order() {
            if !setting.is_system()
                || apex.package(name).is_some()
                || self.filter_shared_library_metadata(name, calling_uid, SYSTEM_USER)?
                || visibility
                    .filter_app_access(name, calling_uid, SYSTEM_USER, false)
                    .map_err(|error| error.to_string())?
            {
                continue;
            }
            let active = self.packages.package(name).is_some();
            let manifest = active.then(|| manifests.package(name)).flatten();
            if active && manifest.is_none() {
                return Err(format!("Active Package {name:?} lost its manifest"));
            }
            let package_name = manifest
                .and_then(|manifest| {
                    manifest
                        .static_shared_library_name
                        .as_ref()
                        .map(|_| manifest.manifest_package_name.as_str())
                })
                .or_else(|| manifest.map(|manifest| manifest.package_name.as_str()))
                .unwrap_or(name)
                .to_owned();
            let uid = i32::try_from(setting.app_id())
                .map_err(|_| format!("Package {name:?} appId exceeds Android UID range"))?;
            rows.push(NativeAppStandbyInstalledApplication {
                packageName: package_name,
                uid,
            });
        }
        Ok(rows)
    }
}

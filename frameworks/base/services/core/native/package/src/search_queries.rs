// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Searchables' original IPackageManager query on a single snapped Computer.
//! No Search state, filtering policy, resources cache or callbacks live here.
use super::{NativePackageManagerService, illegal_state};
use native_framework::native_binder_process::BinderTransactionContext;
use crate::native_package_state::component_resolver::{ComponentQuery, ComponentResolver,
    MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE, MATCH_INSTANT, MATCH_SYSTEM_ONLY};
use crate::native_package_state::manifest::{ComponentKind, ManifestMetaDataValue};
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::{
    NativeSearchActivity::NativeSearchActivity, NativeServiceMetaData::NativeServiceMetaData};

impl NativePackageManagerService {
    pub(super) fn search_activities(&self, action: &str, package: Option<&str>,
        component_package: Option<&str>, component_class: Option<&str>, flags: i64, user_id: i32)
        -> binder::Result<Vec<NativeSearchActivity>> {
        // IPackageManagerBase snapshots before entering Computer's original method.
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let sources = self.metadata.lock().map_err(|_| illegal_state("Package metadata lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing"))?;
        let Ok(user) = u32::try_from(user_id) else { return Ok(Vec::new()); };
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(Vec::new()); }
        let snapshot = &computer.state;
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        let visibility = snapshot.visibility()?;
        let instant = visibility.caller(caller).map_err(|error| illegal_state(error.to_string()))?
            .is_instant_app();
        super::super::computer::installed_applications::enforce_cross_user(&sources,
            caller, user_id, false, "query intent activities")?;
        // These are the actual Searchables Intents: action, optional package/component,
        // no data/selector. A caller's unsupported query never turns into an empty list.
        if !matches!(action, "android.intent.action.SEARCH" | "android.intent.action.WEB_SEARCH"
            | "android.search.action.GLOBAL_SEARCH") {
            return Err(super::resolve_activity_unpaired("Search query action"));
        }
        let component = match (component_package, component_class) {
            (None, None) => None,
            (Some(package), Some(class)) => Some(native_framework::native_intent::ComponentName::new(package,class)),
            _ => return Err(illegal_state("Search query incomplete ComponentName")),
        };
        let mut flags = flags as u32;
        if self.authority.safe_mode.load(std::sync::atomic::Ordering::Relaxed) { flags |= MATCH_SYSTEM_ONLY; }
        if instant {
            return Err(super::resolve_activity_unpaired("Search instant-app caller query"));
        }
        flags &= !0x0300_0000;
        // The actual Searchables refresh clears identity. MATCH_INSTANT is honored for
        // that real system caller, never stripped as in the old Launcher-only query.
        if flags & MATCH_INSTANT != 0 && caller >= 10_000 {
            return Err(super::resolve_activity_unpaired("Search canViewInstantApps permission"));
        }
        if flags & (MATCH_DIRECT_BOOT_AWARE|MATCH_DIRECT_BOOT_UNAWARE) == 0 {
            flags |= MATCH_DIRECT_BOOT_AWARE;
            if (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)? {
                flags |= MATCH_DIRECT_BOOT_UNAWARE;
            }
        }
        let intent = native_framework::native_intent::IntentQuery {
            action: Some(action.to_owned()), package_name: package.map(str::to_owned),
            component: component.clone(), ..Default::default() };
        let restrictions = snapshot.user_states.registry(user)
            .ok_or_else(|| illegal_state("Package user restrictions missing"))?;
        if component.is_none() && restrictions.has_matching_cross_profile_filter(&intent) {
            return Err(super::resolve_activity_unpaired("Search matching cross-profile forwarding"));
        }
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| illegal_state("Package manifests missing"))?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| illegal_state("Package AppsFilter missing"))?;
        let rows = ComponentResolver::new(&snapshot.settings, manifests, &snapshot.user_states, apps_filter)
            .query(&ComponentQuery { intent, kind: ComponentKind::Activity, flags,
                user_id: user, calling_uid: caller });
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            if component.is_none() && user != 0 && row.component_flags & 0x2000_0000 != 0 { continue; }
            if visibility.filter_component_access(&row.package_name,&row.class_name,
                ComponentKind::Activity,caller,user).map_err(|error| illegal_state(error.to_string()))? { continue; }
            let package = manifests.package(&row.package_name)
                .ok_or_else(|| illegal_state("Resolved Search activity lost package"))?;
            let activity = package.components.iter().find(|entry| entry.kind==ComponentKind::Activity
                && entry.class_name==row.class_name)
                .ok_or_else(|| illegal_state("Resolved Search activity lost declaration"))?;
            if activity.split_name.as_deref().map_or(false,|name| !package.split_code_paths.contains_key(name)) {
                return Err(super::resolve_activity_unpaired("Search missing dynamic split installer"));
            }
            let metadata = if flags & 0x80 != 0 { activity.meta_data.iter().map(|(name,value)| {
                let (kind,text,bits)=match value {
                    ManifestMetaDataValue::String(value)=>(0,value.clone(),0),
                    ManifestMetaDataValue::Boolean(value)=>(1,String::new(),i64::from(*value)),
                    ManifestMetaDataValue::Integer(value)=>(2,String::new(),i64::from(*value)),
                    ManifestMetaDataValue::FloatBits(value)=>(3,String::new(),i64::from(*value)),
                    ManifestMetaDataValue::Resource(value)=>(4,String::new(),i64::from(*value)),
                };
                NativeServiceMetaData { name:name.clone(),kind,text,bits }
            }).collect() } else { Vec::new() };
            result.push(NativeSearchActivity { packageName:row.package_name.clone(),className:row.class_name,
                // An explicit component creates new ResolveInfo with its original default
                // priority; it does not inherit an arbitrary manifest IntentFilter's rank.
                priority:if component.is_some(){0}else{row.priority},
                applicationFlags:row.application_flags as i32,
                applicationResources:Some(Self::application_resource_fields_from_snapshot(snapshot,
                    &row.package_name,user)?), metadata });
        }
        Ok(result)
    }
}

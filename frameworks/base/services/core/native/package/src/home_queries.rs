// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Package activity/home queries. Existing resolve/explicit queries
//! delegate to these SAME one-Computer bodies; their old scalar readers remain
//! adapters, not second resolutions or separate authority.
#[cfg(native_services_image)]
use crate::native_package_state;
use super::*;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::{
    NativeActivityInfo::NativeActivityInfo,NativeHomeActivities::NativeHomeActivities};
fn activity_info(snapshot: &PackageSnapshot, user: u32,
    activity: native_package_state::component_resolver::ResolvedComponent) -> NativeActivityInfo {
    let (label, icon) = snapshot.user_states.component_presentation(user, &activity.package_name,
        &activity.class_name, activity.activity_non_localized_label.as_deref(),
        activity.activity_icon_resource_id as i32);
    NativeActivityInfo {
        packageName: activity.package_name,
        name: activity.class_name,
        configChanges: activity.activity_config_changes,
        enabled: activity.component_enabled,
        applicationEnabled: activity.application_enabled,
        applicationInstalled: activity.application_installed,
        labelResourceId: activity.activity_label_resource_id as i32,
        nonLocalizedLabel: label,
        iconResourceId: icon,
        ..Default::default()
    }
}
impl NativePackageManagerService{
    pub(super) fn query_home_activities(&self)->binder::Result<NativeHomeActivities>{
        let computer=self.authority.computer_snapshots.unfiltered(&self.authority).map_err(illegal_state)?;
        let caller=Self::transaction_caller_uid()?;
        // Original IPackageManagerBase-only instant gate and calling-user selection.
        if Self::caller(&computer.state,caller)?.is_instant_app(){
            return Ok(NativeHomeActivities{homeComponent:None,candidates:Vec::new()});
        }
        let user_id=caller.div_euclid(PER_USER_RANGE as i32);
        u32::try_from(user_id).map_err(|_|illegal_argument("negative calling user for getHomeActivities"))?;
        let sources=self.metadata.lock().map_err(|_|illegal_state("Package metadata source lock poisoned"))?
            .clone().ok_or_else(||illegal_state("Package metadata sources missing before publication"))?;
        let mut output=Vec::new();
        let (home,_)=Self::home_activities_from_computer(&self.authority,&computer,&sources,caller,user_id,&mut |candidates|{
            output.try_reserve_exact(candidates.len()).map_err(|_|
                native_framework::native_binder_death::failure::callback_failure_to_status(
                    native_framework::native_throwable_sdk::out_of_memory_failure()))?;
            output.extend(candidates.iter().cloned().map(|activity|
                activity_info(&computer.state, user_id as u32, activity)));
            Ok(())
        })?;
        Ok(NativeHomeActivities{homeComponent:home.map(|value|value.flatten_to_string()),candidates:output})
    }
    // One original Computer.getHomeActivitiesAsUser body. Facade copies the
    // out-list at the original point; PMI consumes the same resolved candidates.
    pub(crate) fn home_activities_from_computer(authority:&PackageSnapshotAuthority,
        computer:&super::super::computer::Computer,sources:&PackageMetadataQuerySources,caller:i32,user_id:i32,
        append:&mut dyn FnMut(&[crate::native_package_state::component_resolver::ResolvedComponent])->binder::Result<()>)
        ->binder::Result<(Option<native_framework::native_intent::ComponentName>,Vec<crate::native_package_state::component_resolver::ResolvedComponent>)>{
        use crate::native_package_state::component_resolver::{ComponentQuery,ComponentResolver,MATCH_DIRECT_BOOT_AWARE,
            MATCH_DIRECT_BOOT_UNAWARE,MATCH_SYSTEM_ONLY};
        use crate::native_package_state::manifest::ComponentKind;
        let snapshot=&computer.state;
        let user=u32::try_from(user_id).map_err(|_|illegal_argument("negative calling user for getHomeActivities"))?;
        let default_intent:native_framework::native_intent::Intent=native_framework::native_intent::Intent::default();
        let mut intent=native_framework::native_intent::Intent{
            action:Some("android.intent.action.MAIN".to_owned()),..default_intent
        };
        intent.categories.insert("android.intent.category.HOME".to_owned());
        intent.categories.insert("android.intent.category.DEFAULT".to_owned());
        let exists=sources.users.exists(user).map_err(illegal_state)?;
        let candidates=if !exists{Vec::new()}else{
            Self::enforce_provider_user_permission(sources,Self::transaction_caller_uid()?,user,"query intent activities")?;
            let unlocked=(sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
            let mut flags=0x80|MATCH_DIRECT_BOOT_AWARE|if unlocked{MATCH_DIRECT_BOOT_UNAWARE}else{0};
            if authority.safe_mode.load(std::sync::atomic::Ordering::Relaxed){flags|=MATCH_SYSTEM_ONLY;}
            if snapshot.user_states.registry(user).map_or(false,|state|state.has_matching_cross_profile_filter(&intent.query())){
                return Err(resolve_activity_unpaired("getHomeActivities matching cross-profile forwarding"));
            }
            let manifests=snapshot.manifests.as_ref().ok_or_else(||illegal_state("Package manifest authority unavailable"))?;
            let apps_filter=snapshot.apps_filter.as_ref().ok_or_else(||illegal_state("Package AppsFilter authority unavailable"))?;
            ComponentResolver::new(&snapshot.settings,manifests,&snapshot.user_states,apps_filter).query(&ComponentQuery{
                intent:intent.query(),kind:ComponentKind::Activity,flags,user_id:user,calling_uid:caller,
            }).into_iter().filter(|component|user==0||component.component_flags&0x2000_0000==0).collect()
        };
        append(&candidates)?;
        let mut package=(sources.default_home_package)(user_id)?;
        if package.is_none(){
            // findPreferredActivityInternal reads Global outside the packages
            // lock, even for zero/one candidates; no resolve direct-winner gate.
            let provisioned=(sources.device_provisioned)()
                .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
            if let Some(registry)=snapshot.user_states.registry(user){
                let filtered=caller.rem_euclid(PER_USER_RANGE as i32)>=10_000;
                let wizard=snapshot.setup_wizard_package.as_ref().and_then(Option::as_deref);
                let decision=super::super::resolve_intent_helper::find_preferred_activity(&candidates,&intent.query(),registry,
                    false,provisioned,wizard,filtered);
                package=authority.apply_preferred_activity_decision(decision,user)?.map(|activity|activity.package_name);
            }
        }
        let home=package.and_then(|package|candidates.iter().find(|candidate|candidate.package_name==package))
            .map(|candidate|native_framework::native_intent::ComponentName::new(&candidate.package_name,&candidate.class_name));
        Ok((home,candidates))
    }
    pub(super) fn query_activity_info(&self, package_name: &str, class_name: &str,
        flags: i64, user_id: i32) -> binder::Result<Option<NativeActivityInfo>> {
        use crate::native_package_state::component_resolver::{ComponentQuery, ComponentResolver,
            MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE};
        const STOCK_PM_FLAGS: i64 = 0x0000_0400;
        const MATCH_DEBUG_TRIAGED_MISSING: i64 = 0x1000_0000;
        const GET_META_DATA: i64 = 0x80;
        if flags == GET_META_DATA {
            return self.query_activity_info_with_metadata(package_name, class_name, user_id);
        }
        if flags & !(STOCK_PM_FLAGS | MATCH_DEBUG_TRIAGED_MISSING) != 0 {
            return Err(illegal_argument("getActivityInfo flags outside the paired Component query"));
        }
        // ApplicationPackageManager's explicit resolveActivity is getActivityInfo: select
        // Computer first, then Component flags before cross-user permission, not Resolve policy.
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        let Ok(user) = u32::try_from(user_id) else { return Ok(None); };
        let sources = self.metadata.lock()
            .map_err(|_| illegal_state("Package metadata source lock poisoned"))?
            .clone().ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(None); }
        let caller = Self::transaction_caller_uid()?;
        let unlocked = (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
        Self::enforce_provider_user_permission(&sources, caller, user, "resolve activity")?;
        let snapshot = &computer.state;
        let manifests = snapshot.manifests.as_ref()
            .ok_or_else(|| illegal_state("Package manifest authority is unavailable"))?;
        let apps_filter = snapshot.apps_filter.as_ref()
            .ok_or_else(|| illegal_state("Package AppsFilter authority is unavailable"))?;
        let intent = native_framework::native_intent::Intent {
            component: Some(native_framework::native_intent::ComponentName::new(package_name, class_name)),
            ..native_framework::native_intent::Intent::default()
        };
        let flags = MATCH_DIRECT_BOOT_AWARE | if unlocked { MATCH_DIRECT_BOOT_UNAWARE } else { 0 };
        let selected = ComponentResolver::new(&snapshot.settings, manifests,
            &snapshot.user_states, apps_filter).query(&ComponentQuery {
                intent: intent.query(), kind: crate::native_package_state::manifest::ComponentKind::Activity,
                flags, user_id: user, calling_uid: caller,
            }).into_iter().next();
        Ok(selected.map(|activity| activity_info(snapshot, user, activity)))
    }

    fn query_activity_info_with_metadata(&self, package: &str, class: &str, user: i32)
        -> binder::Result<Option<NativeActivityInfo>> {
        use native_launcher_apps_aidl::aidl::com::android::server::pm::nativelauncherapps::
            NativeComponent::NativeComponent;
        let component = NativeComponent {
            packageName: package.to_utf16_vec(), className: class.to_utf16_vec(),
        };
        let adapter = super::super::launcher_apps_consumer::NativeLauncherAppsPackageAdapter::from_captured(
            self.authority.clone(), self.metadata.clone());
        let info = adapter.activity_info(Self::transaction_caller_uid()?, Some(&component), 0x80, user)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        let Some(info) = info else { return Ok(None); };
        let application = info.applicationInfo;
        Ok(Some(NativeActivityInfo {
            packageName: String::from_utf16(&info.component.packageName)
                .map_err(|_| illegal_state("Non-scalar package name in ActivityInfo"))?,
            name: String::from_utf16(&info.component.className)
                .map_err(|_| illegal_state("Non-scalar class name in ActivityInfo"))?,
            enabled: info.enabled, applicationEnabled: application.enabled,
            applicationInstalled: application.flags & 0x0080_0000 != 0,
            flags: info.flags, exported: info.exported, directBootAware: info.directBootAware,
            labelResourceId: info.labelResourceId, nonLocalizedLabel: info.nonLocalizedLabel,
            iconResourceId: info.iconResourceId, applicationUid: application.uid,
            applicationFlags: application.flags, applicationPrivateFlags: application.privateFlags,
            targetSdkVersion: application.targetSdkVersion,
            applicationCreateTimestamp: application.createTimestamp, applicationName: application.name,
            applicationLabelResourceId: application.labelResourceId,
            applicationNonLocalizedLabel: application.nonLocalizedLabel,
            applicationIconResourceId: application.iconResourceId,
            applicationResources: application.applicationResources,
            ..Default::default()
        }))
    }
    #[allow(clippy::too_many_arguments)] // Filter projection of one original Intent.
    pub(super) fn query_resolve_activity_info(&self, action: Option<&str>, categories: &[String],
        data_uri: Option<&str>, resolved_type: Option<&str>, package_name: Option<&str>,
        component_package: Option<&str>, component_class: Option<&str>, intent_flags: i32,
        flags: i64, user_id: i32) -> binder::Result<Option<NativeActivityInfo>> {
        // IPackageManagerBase obtains snapshot() before ResolveIntentHelper's live queries.
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
            .map_err(illegal_state)?;
        // ResolveIntentHelper's outer try/finally starts after IPackageManager's
        // snapshot(), before the first live UserManager query.
        const TRACE_TAG_PACKAGE_MANAGER: u64 = 1 << 18;
        struct ResolveTrace;
        impl Drop for ResolveTrace {
            fn drop(&mut self) {
                native_framework::native_trace_client::trace_end(TRACE_TAG_PACKAGE_MANAGER);
            }
        }
        native_framework::native_trace_client::trace_begin(
            TRACE_TAG_PACKAGE_MANAGER, Some("resolveIntent"));
        let _resolve_trace = ResolveTrace;
        let Ok(user) = u32::try_from(user_id) else { return Ok(None); };
        let sources = self.metadata.lock().map_err(|_|
            illegal_state("Package metadata source lock poisoned"))?.clone()
            .ok_or_else(|| illegal_state("Package metadata sources missing before publication"))?;
        if !sources.users.exists(user).map_err(illegal_state)? { return Ok(None); }
        let caller = Self::transaction_caller_uid()?;
        let mut flags = u32::try_from(flags).map_err(|_|
            native_framework::native_binder_death::failure::callback_failure_to_status(
                native_framework::native_handler_runtime::CallbackFailure::new(
                    ResolveActivityBoundary::HighFlags(flags))))?;
        let component = match (component_package, component_class) {
            (None, None) => None,
            (Some(package), Some(class)) => Some(
                native_framework::native_intent::ComponentName::new(package, class)),
            _ => return Err(native_framework::native_binder_death::failure::callback_failure_to_status(
                native_framework::native_handler_runtime::CallbackFailure::new(
                    ResolveActivityBoundary::IncompleteComponent))),
        };
        let mut intent = native_framework::native_intent::Intent {
            action: action.map(str::to_owned), package_name: package_name.map(str::to_owned),
            component, flags: intent_flags as u32,
            ..native_framework::native_intent::Intent::default()
        };
        intent.set_data_and_mime_type(data_uri.map(str::to_owned), resolved_type.map(str::to_owned));
        for category in categories { intent.categories.insert(category.clone()); }
        use crate::native_package_state::component_resolver::{MATCH_DIRECT_BOOT_AWARE,
            MATCH_DIRECT_BOOT_UNAWARE, MATCH_INSTANT, MATCH_SYSTEM_ONLY};
        // updateFlagsForResolve precedes the first cross-user check. Ordinary callers clear
        // the two instant-visibility bits; the instant-caller/permission branches require
        // their original receiver and do not silently become a no-match.
        let snapshot = &computer.state;
        if self.authority.safe_mode.load(std::sync::atomic::Ordering::Relaxed)
            || intent.is_implicit_image_capture_intent()
                && snapshot.user_states.registry(user).map_or(false, |state|
                    !state.is_implicit_camera_preferred_by_dpm(&intent, flags)) {
            flags |= MATCH_SYSTEM_ONLY;
        }
        if Self::caller(snapshot, caller)?.is_instant_app() {
            return Err(resolve_activity_unpaired("instant-app caller visibility"));
        }
        flags &= !(0x0100_0000 | 0x0200_0000);
        if flags & MATCH_INSTANT != 0 && caller >= 10_000 {
            return Err(resolve_activity_unpaired("canViewInstantApps permission/Home query"));
        }
        if flags & (MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE) == 0 {
            let unlocked = (sources.user_is_unlocking_or_unlocked)(user).map_err(illegal_state)?;
            flags |= MATCH_DIRECT_BOOT_AWARE | if unlocked { MATCH_DIRECT_BOOT_UNAWARE } else { 0 };
        }
        Self::enforce_provider_user_permission(&sources, caller, user, "resolve intent")?;
        native_framework::native_trace_client::trace_begin(
            TRACE_TAG_PACKAGE_MANAGER, Some("queryIntentActivities"));
        // Computer.queryIntentActivitiesInternal repeats the live existence/permission
        // prefix on the same captured Computer. Explicit Direct Boot bits now avoid a
        // second unlock query, exactly as its second updateFlagsForResolve does.
        if !sources.users.exists(user).map_err(illegal_state)? {
            native_framework::native_trace_client::trace_end(TRACE_TAG_PACKAGE_MANAGER);
            return Ok(None);
        }
        Self::enforce_provider_user_permission(&sources, Self::transaction_caller_uid()?, user,
            "query intent activities")?;
        if intent.component.is_none() && snapshot.user_states.registry(user)
            .map_or(false, |state| state.has_matching_cross_profile_filter(&intent.query())) {
            return Err(resolve_activity_unpaired("matching cross-profile Activity forwarding"));
        }
        let query_may_be_filtered = caller.rem_euclid(PER_USER_RANGE as i32) >= 10_000;
        self.authority.resolve_activity_on_computer(&computer, intent.query(), flags, 0, user,
            caller, sources.user_is_unlocking_or_unlocked.as_ref(), query_may_be_filtered,
            sources.device_provisioned.as_ref(), ||
                native_framework::native_trace_client::trace_end(TRACE_TAG_PACKAGE_MANAGER))
            .map(|selected| selected.map(|activity| activity_info(snapshot, user, activity.component)))
    }

}


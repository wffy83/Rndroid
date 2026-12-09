// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SAME preferred-record mutation/persistence suffix for Resolve and Home.
//! This moves the existing owner body; it adds no registry or policy state.
#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use crate::native_user_manager_internal as native_user_manager_internal_client;
use super::{PackageSnapshotAuthority,resolve_intent_helper::BestActivity};
use crate::native_package_state::component_resolver::ResolvedComponent;
impl PackageSnapshotAuthority{
    pub(crate) fn apply_preferred_activity_decision(&self,decision:BestActivity,user_id:u32)
        ->binder::Result<Option<ResolvedComponent>>{
        let illegal=|message:&str|binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,Some(message));
        let mut mutated=false;
        let selected=match decision{
            BestActivity::Candidate(candidate)=>Some(candidate),BestActivity::Resolver=>None,
            BestActivity::UpdatePreferred{candidate,record,mutation}=>{
                self.mutation_lock.with_lock(||{
                    let mut live=self.snapshot.write().map_err(|_|illegal("Package preferred activity snapshot lock poisoned"))?;
                    let registry=live.user_states.registry_mut(user_id).ok_or_else(||illegal("Package preferred activity user vanished before mutation"))?;
                    registry.mutate_preferred_activity(&record,mutation).map_err(|error|illegal(&error))?;
                    live.on_computer_state_changed();Ok::<_,binder::Status>(())
                })?;mutated=true;Some(candidate)
            }
            BestActivity::DropPreferred{record}=>{
                self.mutation_lock.with_lock(||{
                    let mut live=self.snapshot.write().map_err(|_|illegal("Package preferred activity snapshot lock poisoned"))?;
                    let registry=live.user_states.registry_mut(user_id).ok_or_else(||illegal("Package preferred activity user vanished before mutation"))?;
                    registry.mutate_preferred_activity(&record,crate::native_package_state::user_state::PreferredActivityMutation::LastChosen)
                        .map_err(|error|illegal(&error))?;
                    live.on_computer_state_changed();Ok::<_,binder::Status>(())
                })?;mutated=true;None
            }
        };
        if mutated{
            self.schedule_preferred_activity_write(user_id)?;
        }Ok(selected)
    }

    pub(super) fn schedule_preferred_activity_write(&self, user_id: u32) -> binder::Result<()> {
        let illegal = |message: &str| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some(message));
        let persistence = self.restrictions_persistence.lock()
            .map_err(|_| illegal("Package restrictions persistence lock poisoned"))?
            .clone()
            .ok_or_else(|| illegal("Package restrictions persistence is not attached"))?;
        persistence.schedule(user_id).map_err(|error| illegal(&error))
    }
}

#[cfg(target_os = "android")]
#[derive(Clone)]
pub(super) struct PackagePreferredActivities {
    pub(super) authority: PackageSnapshotAuthority,
    pub(super) package_handler: native_framework::native_handler_runtime::HandlerExecutor,
    pub(super) context: native_framework::native_context_impl::NativeApplicationContext,
    pub(super) main_executor: native_framework::native_handler_runtime::HandlerExecutor,
    pub(super) users: crate::native_user_client::UserSnapshotAuthority,
    pub(super) device_provisioned: std::sync::Arc<
        dyn Fn() -> Result<bool, super::CallbackFailure> + Send + Sync,
    >,
}

#[cfg(target_os = "android")]
impl PackagePreferredActivities {
    fn diagnostic(message: String) -> super::CallbackFailure {
        super::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, message),
        )
    }

    pub(super) fn replace_role_preferred_activity(
        &self,
        user_id: u32,
        filter: &native_framework::native_intent::IntentFilter,
        match_category: i32,
        candidates: &[native_framework::native_intent::ComponentName],
        component: &native_framework::native_intent::ComponentName,
    ) -> binder::Result<()> {
        use native_framework::native_binder_death::failure::callback_failure_to_status;

        let illegal = |message: &str| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some(message));
        let changed = self.authority.mutation_lock.with_lock(|| {
            let mut live = self.authority.snapshot.write()
                .map_err(|_| illegal("Package preferred activity snapshot lock poisoned"))?;
            let Some(registry) = live.user_states.registry_mut(user_id) else {
                return Ok(false);
            };
            let changed = registry.replace_role_preferred_activity(
                filter, match_category, candidates, component)
                .map_err(|error| illegal(&error))?;
            if changed {
                live.on_computer_state_changed();
            }
            Ok::<_, binder::Status>(changed)
        })?;
        if !changed {
            return Ok(());
        }
        self.authority.schedule_preferred_activity_write(user_id)?;
        let is_home = filter.actions.contains("android.intent.action.MAIN")
            && filter.categories.contains("android.intent.category.HOME")
            && filter.categories.contains("android.intent.category.DEFAULT");
        if is_home {
            let computer = self.authority.computer_snapshots.unfiltered(&self.authority)
                .map_err(|error| illegal(&error))?;
            if self.update_default_home_not_locked(&computer, user_id)
                .map_err(callback_failure_to_status)? {
                return Ok(());
            }
        }
        self.post_preferred_activity_changed(user_id as i32);
        Ok(())
    }

    /// PreferredActivityHelper.updateDefaultHomeNotLocked. The caller retains the original
    /// snapped Computer, but has already released mLock before querying Settings/User/Role.
    pub(super) fn update_default_home_not_locked(&self, computer: &super::computer::Computer,
        user_id: u32) -> Result<bool, super::CallbackFailure> {
        use native_framework::native_binder_death::failure::status_to_callback_failure;
        use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
        // This is the original PMS field, not a substitute "cleanup complete" or observer phase.
        if !self.authority.system_ready.load(std::sync::atomic::Ordering::Acquire) {
            return Ok(false);
        }
        let snapshot = &computer.state;
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        let intent = home_intent();
        let candidates = self.query_home_candidates(snapshot, user_id, caller)?;
        // findPreferredActivityNotLocked checks the live User owner again, even when the
        // preceding query has no candidates. It does not use Resolve's singleton winner shortcut.
        let preferred = if self.users.exists(user_id).map_err(Self::diagnostic)? {
            let provisioned = (self.device_provisioned)()?;
            if let Some(user) = snapshot.user_states.registry(user_id) {
                let wizard = snapshot.setup_wizard_package.as_ref().and_then(Option::as_deref);
                let decision = super::resolve_intent_helper::find_preferred_activity(
                    &candidates, &intent.query(), user, false, provisioned, wizard,
                    caller.rem_euclid(100_000) >= 10_000);
                self.authority.apply_preferred_activity_decision(decision, user_id)
                    .map_err(status_to_callback_failure)?.map(|activity| activity.package_name)
            } else { None }
        } else { None };
        let user_id = i32::try_from(user_id)
            .map_err(|_| Self::diagnostic("Preferred Home user exceeds Android signed range".to_owned()))?;
        // DefaultAppProvider.getDefaultHome: parent lookup precedes Context's cached RoleManager,
        // and only the Role call clears/restores Binder identity.
        let parent = self.users.profile_parent_id(user_id).map_err(Self::diagnostic)?;
        let current = if let Some(role) = self.context.role_manager().map_err(status_to_callback_failure)? {
            let _identity = BinderCallingIdentity::clear();
            role.role_holders_as_user("android.app.role.HOME", parent)
                .map_err(status_to_callback_failure)?.into_iter().next()
        } else { None };
        if current == preferred { return Ok(false); }
        if let Some(required) = snapshot.required_permission_controller_package.as_deref() {
            // Computer.getPackagesForUid's contains(required) predicate needs Settings,
            // installed state and visibility; it must not demand reconciled manifests for
            // unrelated shared-UID members still awaiting their own boot removal callback.
            let user = caller.div_euclid(100_000) as u32;
            let uid = if super::is_sdk_sandbox_uid(caller) {
                snapshot.uid_owners.base_sdk_sandbox_uid()
                    .map_err(|error| Self::diagnostic(error.to_string()))?
            } else { caller };
            if let Some(setting) = snapshot.settings.package(required)
                .filter(|setting| setting.app_id() == uid.rem_euclid(100_000) as u32) {
                let visibility = snapshot.visibility().map_err(status_to_callback_failure)?;
                let instant = visibility.caller(caller)
                    .map_err(|error| Self::diagnostic(error.to_string()))?.is_instant_app();
                if !(setting.has_shared_user() && instant)
                    && snapshot.user_states.state(user, required).unwrap_or_default().installed
                    && !visibility.filter_app_access(required, caller, user, false)
                        .map_err(|error| Self::diagnostic(error.to_string()))? {
                    return Ok(false);
                }
            }
        }
        // A removed preferred HOME must not clear the Role-selected default.
        let Some(package) = preferred else { return Ok(false); };
        let Some(role) = self.context.role_manager().map_err(status_to_callback_failure)? else {
            return Ok(false);
        };
        let handler = self.package_handler.clone();
        let _identity = BinderCallingIdentity::clear();
        role.add_role_holder_as_user("android.app.role.HOME", &package, 0, user_id,
            std::sync::Arc::new(self.main_executor.clone()), std::sync::Arc::new(move |successful| {
                if successful { post_preferred_activity_changed(&handler, user_id); }
            })).map_err(status_to_callback_failure)?;
        Ok(true)
    }

    pub(super) fn post_preferred_activity_changed(&self, user_id: i32) {
        post_preferred_activity_changed(&self.package_handler, user_id);
    }

    /// The non-web, no-package HOME branch of Computer.queryIntentActivitiesInternalBody.
    /// It consumes the same Settings filters/ComponentResolver/User owner, not a parent launcher
    /// shortcut. Forwarder ActivityInfo comes from the real framework manifest in the source user.
    fn query_home_candidates(&self, snapshot: &super::PackageSnapshot, user_id: u32, caller: i32)
        -> Result<Vec<ResolvedComponent>, super::CallbackFailure> {
        use crate::native_package_state::component_resolver::{resolve_priority_order,
            ComponentQuery, ComponentResolver,
            MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE, MATCH_SYSTEM_ONLY};
        if !self.users.exists(user_id).map_err(Self::diagnostic)? { return Ok(Vec::new()); }
        let intent = home_intent().query();
        let source = i32::try_from(user_id).map_err(|_|
            Self::diagnostic("Preferred Home user exceeds Android signed range".to_owned()))?;
        let skip_current = snapshot.user_states.registry(user_id).map_or(false, |user|
            user.matching_cross_profile_filters(&intent).any(|filter| filter.flags & 2 != 0));
        let mut flags = MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE;
        if self.authority.safe_mode.load(std::sync::atomic::Ordering::Relaxed) {
            flags |= MATCH_SYSTEM_ONLY;
        }
        let manifests = snapshot.manifests.as_ref().ok_or_else(||
            Self::diagnostic("Package Home query has no manifest authority".to_owned()))?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(||
            Self::diagnostic("Package Home query has no AppsFilter authority".to_owned()))?;
        let mut candidates = if skip_current { Vec::new() } else {
            ComponentResolver::new(&snapshot.settings, manifests, &snapshot.user_states, apps_filter)
                .query(&ComponentQuery { intent, kind: crate::native_package_state::manifest::ComponentKind::Activity,
                    flags, user_id, calling_uid: caller }).into_iter().filter(|component| user_id == 0
                    || component.component_flags & 0x2000_0000 == 0).collect::<Vec<_>>()
        };
        let mut visited = std::collections::BTreeSet::from([source]);
        let cross_profile = self.home_cross_profile_candidates(snapshot, source, flags,
            candidates.iter().any(|candidate| candidate.priority >= 0), &mut visited, caller)?;
        let sort = !skip_current && !cross_profile.is_empty();
        candidates.extend(cross_profile);
        // SKIP_CURRENT_PROFILE returns the already post-filtered answer directly; the ordinary
        // combined answer uses the original stable ResolvePrioritySorter.
        if sort {
            native_framework::native_arrays::stable_sort_by(&mut candidates, resolve_priority_order);
        }
        Ok(candidates)
    }

    fn home_cross_profile_candidates(&self, snapshot: &super::PackageSnapshot, source: i32,
        flags: u32, has_non_negative: bool, visited: &mut std::collections::BTreeSet<i32>, caller: i32)
        -> Result<Vec<ResolvedComponent>, super::CallbackFailure> {
        let intent = home_intent().query();
        let mut groups = std::collections::BTreeMap::<i32, Vec<_>>::new();
        if let Ok(source) = u32::try_from(source) {
            if let Some(user) = snapshot.user_states.registry(source) {
                for filter in user.matching_cross_profile_filters(&intent) {
                    groups.entry(filter.target_user_id).or_default().push(filter);
                }
            }
        }
        let mut result = Vec::new();
        for (target, filters) in groups {
            if visited.contains(&target) { continue; }
            // chooseCrossProfileResolver: HOME is a query, carries no MATCH_CLONE_PROFILE and
            // is not resolveForStart. A no-filtering pair therefore has no resolver, independent
            // of the clone feature flag; it must not fall back to the default forwarder strategy.
            if self.users.cross_profile_intent_resolution_strategy(source).map_err(Self::diagnostic)? == Some(1)
                || self.users.cross_profile_intent_resolution_strategy(target).map_err(Self::diagnostic)? == Some(1) {
                continue;
            }
            let mut forwarding = None;
            for _filter in filters.iter().filter(|filter| filter.flags & 2 != 0) {
                forwarding = self.home_forwarding_candidate(snapshot, source, target, flags, caller)?;
                if forwarding.is_some() { break; }
            }
            if forwarding.is_none() && filters.iter().any(|filter|
                filter.flags & 2 == 0 && (filter.flags & 4 == 0 || !has_non_negative)) {
                forwarding = self.home_forwarding_candidate(snapshot, source, target, flags, caller)?;
                // queryCrossProfileIntents checks enabled state again after resolution.
                let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
                if !self.users.user_info(target).map_err(Self::diagnostic)?
                    .map_or(false, |user| user.is_enabled()) { forwarding = None; }
            }
            let forwarding = forwarding.filter(|candidate| source == 0
                || candidate.component_flags & 0x2000_0000 == 0);
            let non_negative = forwarding.as_ref().map_or(false, |candidate| candidate.priority >= 0);
            result.extend(forwarding);
            visited.insert(target);
            if filters.iter().any(|filter| filter.flags & 0x10 != 0) {
                result.extend(self.home_cross_profile_candidates(snapshot, target, flags,
                    non_negative, visited, caller)?);
            }
        }
        Ok(result)
    }

    fn home_forwarding_candidate(&self, snapshot: &super::PackageSnapshot, source: i32,
        target: i32, flags: u32, caller: i32) -> Result<Option<ResolvedComponent>, super::CallbackFailure> {
        use crate::native_package_state::component_resolver::{ComponentQuery, ComponentResolver,
            MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE};
        use native_framework::native_binder_process::BinderCallingIdentity;
        let target_enabled = {
            let _identity = BinderCallingIdentity::clear();
            self.users.user_info(target).map_err(Self::diagnostic)?.map_or(false, |user| user.is_enabled())
        };
        if !target_enabled { return Ok(None); }
        let target_id = target;
        let target = u32::try_from(target).map_err(|_|
            Self::diagnostic("Enabled cross-profile HOME target has negative user ID".to_owned()))?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(||
            Self::diagnostic("Package Home forwarder has no manifest authority".to_owned()))?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(||
            Self::diagnostic("Package Home forwarder has no AppsFilter authority".to_owned()))?;
        let resolver = ComponentResolver::new(&snapshot.settings, manifests, &snapshot.user_states, apps_filter);
        let targets = resolver.query(&ComponentQuery { intent: home_intent().query(),
            kind: crate::native_package_state::manifest::ComponentKind::Activity, flags, user_id: target,
            calling_uid: caller });
        if !targets.iter().any(|candidate| !snapshot.user_states.state(target, &candidate.package_name)
            .unwrap_or_default().suspended) { return Ok(None); }
        // HOME has no web URI; original domain-approval calls return APPROVAL_LEVEL_NONE.
        // That value cannot affect this non-web candidate combine/preferred decision.
        let target_is_managed = {
            // createForwardingResolveInfoUnchecked re-reads UserInfo, rather than retaining the
            // earlier enabled-state copy across activity resolution and a concurrent removal.
            let _identity = BinderCallingIdentity::clear();
            self.users.user_info(target_id).map_err(Self::diagnostic)?
                .ok_or_else(|| Self::diagnostic("HOME forwarding target vanished before ActivityInfo creation".to_owned()))?
                .is_managed_profile()
        };
        let source = u32::try_from(source).map_err(|_|
            Self::diagnostic("Cross-profile HOME source has negative user ID".to_owned()))?;
        if !self.users.exists(source).map_err(Self::diagnostic)? {
            return Err(Self::diagnostic("Original HOME forwarding source user is unavailable".to_owned()));
        }
        let users = native_user_manager_internal_client::UserManagerInternal::get()
            .ok_or_else(|| Self::diagnostic("Package Home forwarder has no UserManagerInternal".to_owned()))?;
        let unlocked = users.is_user_unlocking_or_unlocked(source as i32)?;
        let component = native_framework::native_intent::ComponentName::new("android",
            if target_is_managed { "com.android.internal.app.ForwardIntentToManagedProfile" }
            else { "com.android.internal.app.ForwardIntentToParent" });
        let mut forwarding = resolver.query(&ComponentQuery {
            intent: native_framework::native_intent::Intent { component: Some(component),
                ..native_framework::native_intent::Intent::default() }.query(),
            kind: crate::native_package_state::manifest::ComponentKind::Activity,
            flags: MATCH_DIRECT_BOOT_AWARE | if unlocked { MATCH_DIRECT_BOOT_UNAWARE } else { 0 },
            user_id: source, calling_uid: caller,
        }).into_iter().next().ok_or_else(||
            Self::diagnostic("Original framework HOME forwarding ActivityInfo is unavailable".to_owned()))?;
        forwarding.priority = 0;
        forwarding.match_value = 0;
        forwarding.is_default = true;
        // Forwarding ResolveInfo is newly constructed; its `system` field keeps the default
        // false even though the borrowed ActivityInfo belongs to the real framework package.
        forwarding.system = false;
        Ok(Some(forwarding))
    }
}

#[cfg(any(target_os = "android", test))]
fn home_intent() -> native_framework::native_intent::Intent {
    let mut intent = native_framework::native_intent::Intent::with_action("android.intent.action.MAIN");
    intent.add_category("android.intent.category.HOME");
    intent.add_category("android.intent.category.DEFAULT");
    intent
}

#[cfg(any(target_os = "android", test))]
fn preferred_activity_changed_intent(user_id: i32) -> native_framework::native_intent::Intent {
    native_framework::native_intent::Intent {
        extra_user_handle: Some(user_id), flags: 0x0400_0000,
        ..native_framework::native_intent::Intent::with_action(
            "android.intent.action.ACTION_PREFERRED_ACTIVITY_CHANGED")
    }
}

#[cfg(target_os = "android")]
fn post_preferred_activity_changed(handler: &native_framework::native_handler_runtime::HandlerExecutor,
    user_id: i32) {
    // PMS.postPreferredActivityChangedBroadcast ignores Handler.post(false). A queued failure
    // remains an unchecked Package Handler failure, not a swallowed caller/scheduling error.
    let _ = handler.execute_fallible(move || {
        use native_framework::native_binder_death::{failure::status_to_callback_failure,
            is_remote_aidl_exception_status};
        let Some(_activity) = native_framework::native_activity_manager_framework_client::get_service()
            .map_err(status_to_callback_failure)? else { return Ok(()); };
        // This retained LocalService is the SAME AMS as the public Singleton. Its existing
        // null-caller body verifies the Intent, captures the real Binder caller and clears/restores
        // identity before the same BroadcastQueue. No app ProcessRecord/package is invented for
        // BroadcastHelper's original null IApplicationThread argument.
        let activity = ActivityManagerInternal::get()
            .ok_or_else(|| super::PackageBootSystemPackageCleanup::diagnostic(
                "ActivityManager Binder exists without its original LocalService".to_owned()))?;
        match activity.broadcast_intent(&preferred_activity_changed_intent(user_id), &[], user_id, None) {
            Err(status) if is_remote_aidl_exception_status(&status) => Ok(()),
            result => result.map_err(status_to_callback_failure),
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn preferred_broadcast_keeps_original_all_users_extra_and_before_boot_delivery() {
        // BroadcastHelper.sendPreferredActivityChangedBroadcast and Computer.getHomeIntent.
        // USER_ALL remains an extra and the recipient user; it is not rewritten to user zero.
        let intent = super::preferred_activity_changed_intent(-1);
        assert_eq!(intent.action.as_deref(), Some("android.intent.action.ACTION_PREFERRED_ACTIVITY_CHANGED"));
        assert_eq!(intent.extra_user_handle, Some(-1));
        assert_eq!(intent.flags, 0x0400_0000);
        assert!(intent.package_name.is_none());
        assert!(intent.component.is_none());
        let home = super::home_intent();
        assert_eq!(home.action.as_deref(), Some("android.intent.action.MAIN"));
        assert!(home.categories.contains("android.intent.category.HOME"));
        assert!(home.categories.contains("android.intent.category.DEFAULT"));
    }
}

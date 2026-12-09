// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PMS's enabled-setting mutation effects and original PackageHandler delivery.
//! This holds the existing PMS state/monitor/Handler; it is not another Package authority.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
use super::computer::Computer;
use super::package_binder::PackageMetadataQuerySources;
use super::{PackageInstallHandlerExecutor, PackageSnapshotAuthority};
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::{
    CallbackFailure, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use native_framework::native_intent::Intent;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

fn unpaired(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message.into()))
}

fn sent(result: Result<(), HandlerError>) -> Result<(), CallbackFailure> {
    match result {
        // Handler.post/sendEmptyMessageDelayed's original false result is ignored here.
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(HandlerError::CallbackFailed(error)) => Err(error),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

struct ChangedBroadcast {
    package: String,
    components: Vec<String>,
    uid: i32,
    dont_kill: bool,
    reason: Option<&'static str>,
    instant: bool,
    // Null is force-queryable, distinct from an empty allow list.
    allow_list: Option<Vec<i32>>,
}

enum Event {
    Pending(Arc<EnabledSettings>),
    Changed(Arc<EnabledSettings>, ChangedBroadcast),
}

struct Dispatcher;
impl TypedEventDispatcher<Event> for Dispatcher {
    fn dispatch(&self, _: Event) {
        unreachable!("PackageHandler consumes the explicit failure-returning dispatch")
    }

    fn try_dispatch(&self, event: Event) -> Result<(), CallbackFailure> {
        match event {
            // Runnable dispatchMessage bypasses PackageHandler.handleMessage's finally.
            Event::Changed(owner, broadcast) => owner.deliver(broadcast),
            Event::Pending(owner) => {
                let outcome = owner.send_pending();
                // The original finally's failure replaces the pending-broadcast failure.
                native_framework::native_process_priority::set_current_thread_priority(0)
                    .map_err(|error| unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) })?;
                outcome
            }
        }
    }
}

pub(super) struct EnabledSettings {
    authority: PackageSnapshotAuthority,
    events: TypedHandler<Event>,
    pending: super::pending_broadcasts::PendingPackageBroadcasts,
    // Captured by the original BroadcastHelper constructor, not queried on each send.
    activity_manager: Option<ActivityManagerInternal>,
    // PMS.mIsEngBuild is captured during construction, never a per-refresh Build query.
    is_eng_build: bool,
    // Original PMS constructor's uptime+60s, never lazily initialized by a setter.
    service_start_with_delay: AtomicU64,
}

impl EnabledSettings {
    pub(super) fn new(authority: PackageSnapshotAuthority,
        handler: &PackageInstallHandlerExecutor) -> Result<Arc<Self>, CallbackFailure> {
        let is_eng_build = native_framework::native_build_time::build_type()
            .map_err(CallbackFailure::new)? == "eng";
        Ok(Arc::new(Self {
            authority,
            events: handler.typed(Arc::new(Dispatcher)),
            pending: Default::default(),
            activity_manager: ActivityManagerInternal::get(),
            is_eng_build,
            service_start_with_delay: AtomicU64::new(0),
        }))
    }

    // Original constructor/updateInstantAppInstallerLocked both resolve on a fresh Computer
    // after their field guard. No Rust data guard spans the permission or User calls.
    pub(super) fn initialize(&self, users: &crate::native_user_client::UserSnapshotAuthority,
        permissions: &dyn crate::native_permission_client::PackageInfoPermissionSource)
        -> Result<(), CallbackFailure> {
        self.authority.mutation_lock.with_lock(|| self.refresh_installer(users, permissions, None, true))
    }

    pub(super) fn constructor_finished(&self) {
        self.service_start_with_delay.store(
            native_framework::native_handler_runtime::uptime_millis().wrapping_add(60_000),
            Ordering::SeqCst);
    }

    fn refresh_installer(&self, users: &crate::native_user_client::UserSnapshotAuthority,
        permissions: &dyn crate::native_permission_client::PackageInfoPermissionSource,
        modified: Option<&str>, initializing: bool) -> Result<(), CallbackFailure> {
        let refresh = {
            let state = self.authority.snapshot.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &state.instant_app_installer {
                Some(fields) => fields.needs_refresh(modified),
                None if initializing => true,
                None => return Err(unpaired("PMS constructor's instant installer fields are not initialized")),
            }
        };
        if !refresh { return Ok(()); }
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority).map_err(unpaired)?;
        let installer = super::instant_app_installer::resolve(&computer, users, permissions, self.is_eng_build,
            self.authority.safe_mode.load(Ordering::SeqCst))?;
        let mut state = self.authority.snapshot.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.instant_app_installer.get_or_insert_with(Default::default).set_up(installer);
        state.on_computer_state_changed();
        Ok(())
    }

    // Caller has completed both validation locks and original compressed-stub handling.
    // Preserve the original enabled-setting arguments and captured PackageSetting identity.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn set_application(self: &Arc<Self>, package: &str, new_state: i32,
        flags: i32, user: u32, calling_package: &str, sources: &PackageMetadataQuerySources,
        retained_app_id: u32) -> Result<(), CallbackFailure> {
        self.authority.mutation_lock.with_lock(|| -> Result<(), CallbackFailure> {
            let computer = self.authority.computer_snapshots.unfiltered(&self.authority).map_err(unpaired)?;
            {
                let mut state = self.authority.snapshot.write().unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.settings.package(package).is_none() {
                    return Err(unpaired("retained PackageSetting removal lifecycle is not paired"));
                }
                let notifications = state.computer_pending_version.clone();
                let registry = state.user_states.registry_mut(user).ok_or_else(||
                    unpaired("PMS lost the original user's restrictions registry"))?;
                registry.set_application_enabled_state(package, new_state, Some(calling_package), || {
                    notifications.fetch_add(1, Ordering::SeqCst);
                }).map_err(CallbackFailure::new)?;
                state.generation = state.generation.wrapping_add(1);
            }
            // State is already committed before this original conditional permission query.
            if matches!(new_state, 2 | 3) && sources.permissions.check_package_permission(
                Some(package), Some("android.permission.SUSPEND_APPS"), user as i32)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? == 0 {
                let _ = computer;
                return Err(unpaired("unsuspendForSuspendingPackage/removeAllDistractingPackageRestrictions are not paired"));
            }
            self.changed_locked(package, package, flags, user, sources)
        })?;
        let _identity = BinderCallingIdentity::clear();
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority).map_err(unpaired)?;
        if flags & 1 == 0 {
            self.post_changed(&computer, package, false, vec![package.to_owned()],
                (user as i32).wrapping_mul(100_000).wrapping_add(retained_app_id as i32), None)?;
        }
        Ok(())
    }

    // setEnabledSettings' component branch shares the original PMS effects, but not the
    // application-only caller field, compressed-stub or suspending-package operations.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn set_component(self: &Arc<Self>, package: &str, component: &str,
        new_state: i32, flags: i32, user: u32, sources: &PackageMetadataQuerySources,
        retained_app_id: u32) -> Result<(), CallbackFailure> {
        let changed = self.authority.mutation_lock.with_lock(|| {
            if new_state > 2 {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                    "PackageManager", &format!("Failed setComponentEnabledSetting: component {package}/{component} requested an invalid new component state: {new_state}"));
                return Ok(false);
            }
            let changed = {
                let mut state = self.authority.snapshot.write().unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.settings.package(package).is_none() {
                    return Err(unpaired("retained PackageSetting removal lifecycle is not paired"));
                }
                let registry = state.user_states.registry_mut(user)
                    .ok_or_else(|| unpaired("PMS lost the original user's restrictions registry"))?;
                let enabled = match new_state {
                    0 => crate::native_package_state::user_state::ComponentEnabledState::Default,
                    1 => crate::native_package_state::user_state::ComponentEnabledState::Enabled,
                    _ => crate::native_package_state::user_state::ComponentEnabledState::Disabled,
                };
                let changed = registry.set_component_enabled_state(package, component, enabled)
                    .map_err(CallbackFailure::new)?;
                if changed {
                    state.generation = state.generation.wrapping_add(1);
                    state.on_computer_state_changed();
                }
                changed
            };
            if changed { self.changed_locked(package, component, flags, user, sources)?; }
            Ok(changed)
        })?;
        if changed {
            let _identity = BinderCallingIdentity::clear();
            let computer = self.authority.computer_snapshots.unfiltered(&self.authority).map_err(unpaired)?;
            if flags & 1 == 0 {
                self.post_changed(&computer, package, false, vec![component.to_owned()],
                    (user as i32).wrapping_mul(100_000).wrapping_add(retained_app_id as i32), None)?;
            }
        }
        Ok(())
    }

    pub(super) fn component_presentation_changed(self: &Arc<Self>, package: &str,
        class: &str, user: i32) -> Result<(), CallbackFailure> {
        self.pending.add_component(user, package, class);
        self.schedule_pending_broadcast(1_000)
    }

    // Original second mLock region, after the actual PackageSetting mutation. Do not hold a
    // snapshot/registry data loan across installer resolution, user calls or Handler sends.
    fn changed_locked(self: &Arc<Self>, package: &str, component: &str, flags: i32,
        user: u32, sources: &PackageMetadataQuerySources) -> Result<(), CallbackFailure> {
        self.authority.changed_packages.update_sequence_number(package, &[user]);
        {
            let _identity = BinderCallingIdentity::clear();
            self.refresh_installer(&sources.users, sources.permissions.as_ref(), Some(package), false)?;
        }
        if flags & 1 == 0 {
            self.pending.remove_package(user as i32, package);
        } else {
            self.pending.add_component(user as i32, package, component);
        }
        let persistence = self.authority.restrictions_persistence.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(|| unpaired("PMS restrictions persistence is not attached"))?;
        if flags & 2 != 0 {
            persistence.flush_user_locked(user)?;
        } else {
            native_framework::native_package_framework_cache::invalidate_package_info_cache_original()?;
            if sources.users.exists(user).map_err(unpaired)? {
                persistence.mark_user_dirty_and_schedule(user)?;
            }
        }
        if flags & 1 != 0 {
            let delay = if native_framework::native_handler_runtime::uptime_millis()
                > self.service_start_with_delay.load(Ordering::SeqCst) { 1_000 } else { 10_000 };
            self.schedule_pending_broadcast(delay)?;
        }
        Ok(())
    }

    fn schedule_pending_broadcast(self: &Arc<Self>, delay: u64) -> Result<(), CallbackFailure> {
        if self.events.handler().has_messages(1, None) { return Ok(()); }
        sent(self.events.send_delayed(Event::Pending(self.clone()), delay,
            MessageOptions { what: 1, ..Default::default() }))
    }

    fn send_pending(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let broadcasts = self.authority.mutation_lock.with_lock(|| {
            let copied = self.pending.copied_map();
            let mut broadcasts = Vec::new();
            let state = self.authority.snapshot.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            for (user, packages) in copied {
                for (package, components) in packages.entries() {
                    let uid = state.settings.package(package).map_or(-1, |setting|
                        user.wrapping_mul(100_000).wrapping_add(setting.app_id() as i32));
                    broadcasts.push((package.to_owned(), components.to_vec(), uid));
                }
            }
            if !broadcasts.is_empty() { self.pending.clear(); }
            broadcasts
        });
        if broadcasts.is_empty() { return Ok(()); }
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority).map_err(unpaired)?;
        for (package, components, uid) in broadcasts {
            self.post_changed(&computer, &package, true, components, uid, None)?;
        }
        Ok(())
    }

    pub(super) fn on_overlay_changed(self: &Arc<Self>, package_name: Option<&str>)
        -> Result<(), CallbackFailure> {
        let Some(name) = package_name else { return Ok(()); };
        let computer = self.authority.computer_snapshots.unfiltered(&self.authority).map_err(unpaired)?;
        let manifests = computer.state.manifests.as_ref().ok_or_else(|| unpaired("Computer lost parsed packages"))?;
        let Some(package) = manifests.package(name) else { return Ok(()); };
        let Some(setting) = computer.state.settings.package(&package.package_name) else { return Ok(()); };
        self.post_changed(&computer, &package.package_name, true, vec![package.package_name.clone()],
            setting.app_id() as i32, Some("android.intent.action.OVERLAY_CHANGED"))
    }

    fn post_changed(self: &Arc<Self>, computer: &Computer, package: &str, dont_kill: bool,
        components: Vec<String>, uid: i32, reason: Option<&'static str>) -> Result<(), CallbackFailure> {
        if computer.state.settings.package(package).is_none() { return Ok(()); }
        let user = uid / 100_000; // Java integer division, including the original uid=-1 case.
        let instant = computer.state.user_states.state(user as u32, package)
            .unwrap_or_default().instant_app;
        let allow_list = if instant { None } else {
            computer.state.apps_filter.as_ref().ok_or_else(|| unpaired("Computer lost AppsFilter"))?
                .visibility_allow_list(&computer.state.settings, package, &[user as u32])
                .and_then(|mut list| list.remove(&(user as u32)))
                .map(|list| list.into_iter().map(|app_id| app_id as i32).collect())
        };
        sent(self.events.send(Event::Changed(self.clone(), ChangedBroadcast {
            package: package.to_owned(), components, uid, dont_kill, reason, instant, allow_list,
        }), MessageOptions::default()))
    }

    fn deliver(&self, broadcast: ChangedBroadcast) -> Result<(), CallbackFailure> {
        // Original BroadcastHelper catches RemoteException across Singleton lookup and send,
        // but not unchecked exceptions. This uses producer facts, never class/message strings.
        let result = native_framework::native_activity_manager_framework_client::get_service();
        let _service = match result {
            Ok(None) => return Ok(()),
            Ok(Some(service)) => service,
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => return Ok(()),
            Err(error) => return Err(native_framework::native_binder_death::failure::status_to_callback_failure(error)),
        };
        let mut intent = Intent::with_action("android.intent.action.PACKAGE_CHANGED");
        intent.set_data_uri(Some(native_framework::native_uri::from_parts("package", &broadcast.package, None)));
        intent.extra_changed_component_name = Some(Some(broadcast.components.first()
            .expect("PMS always posts a nonempty changed component list").clone()));
        intent.extra_changed_component_name_list = Some(Some(Arc::new(
            broadcast.components.iter().cloned().map(Some).collect())));
        intent.extra_dont_kill_app = Some(broadcast.dont_kill);
        intent.extra_reason = broadcast.reason.map(|reason| Some(reason.to_owned()));
        intent.extra_uid = Some(broadcast.uid);
        intent.extra_user_handle = Some(broadcast.uid / 100_000);
        intent.flags = 0x0400_0000 | if broadcast.components.contains(&broadcast.package) { 0 } else { 0x4000_0000 };
        let permissions = if broadcast.instant {
            vec!["android.permission.ACCESS_INSTANT_APPS".to_owned()]
        } else { Vec::new() };
        let manager = self.activity_manager.as_ref().ok_or_else(
            native_throwable_sdk::null_pointer_failure)?;
        match manager.broadcast_intent(&intent, &permissions, broadcast.uid / 100_000,
            broadcast.allow_list.as_deref()) {
            Ok(()) => Ok(()),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => Ok(()),
            Err(error) => Err(native_framework::native_binder_death::failure::status_to_callback_failure(error)),
        }
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppHibernationService's one mLock and live user/global maps. Constructor registration,
//! restore, LocalService, UsageStats and pull callbacks must all retain this same allocation.

use crate::native_app_hibernation_service::initialize::{global_states, put, user_states};
use crate::native_app_hibernation_service::service::AppHibernationAuthority;
use crate::native_app_hibernation_service::state::{GlobalLevelState, UserLevelState};
use crate::native_package_service::app_hibernation_consumer::AppHibernationPackageInfo;
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    ContextReceiverError, NativeApplicationContext, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_intent::IntentFilter;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, MutexGuard};

const ACTION_PACKAGE_ADDED: &str = "android.intent.action.PACKAGE_ADDED";
const ACTION_PACKAGE_REMOVED: &str = "android.intent.action.PACKAGE_REMOVED";
const USER_NULL: i32 = -10_000;

#[derive(Default)]
struct Maps {
    // SparseArray's user keys are ascending. Each user's values and the global values retain
    // the original ArrayMap hash/collision ordering through initialize::put.
    users: Vec<(i32, Vec<(String, UserLevelState)>)>,
    global: Vec<(String, GlobalLevelState)>,
}

/// One AppHibernationService state allocation, not an independent cached Package/User owner.
pub(in crate::native_app_hibernation_service) struct AppHibernationLiveState {
    monitor: Monitor,
    maps: Mutex<Maps>,
}

impl AppHibernationLiveState {
    pub(in crate::native_app_hibernation_service) fn new() -> Arc<Self> {
        Arc::new(Self { monitor: Monitor::new(), maps: Mutex::new(Maps::default()) })
    }

    fn maps(&self) -> MutexGuard<'_, Maps> {
        self.maps.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// PHASE_BOOT_COMPLETED worker: disk read happened before taking mLock. Package's one
    /// getInstalledPackages snapshot is queried under that lock, then the global ArrayMap is
    /// seeded and replayed without replacing this service's state allocation.
    pub(in crate::native_app_hibernation_service) fn restore_global(&self, disk: Option<Vec<GlobalLevelState>>,
        packages: impl FnOnce() -> binder::Result<Vec<AppHibernationPackageInfo>>)
        -> binder::Result<()> {
        let _monitor = self.monitor.enter();
        let packages = packages()?;
        let mut maps = self.maps();
        let previous = std::mem::take(&mut maps.global);
        maps.global = global_states(previous, &packages, disk);
        Ok(())
    }

    /// onUserUnlocking's queued worker. The cached UserManager check, Package query, CE map
    /// install, and global reconciliation all run under the same reentrant mLock. A reentrant
    /// global setter sees the exact partially installed user map, not a detached copy.
    pub(in crate::native_app_hibernation_service) fn restore_user(&self, user_id: i32, disk: Option<Vec<UserLevelState>>,
        unlocked: impl FnOnce() -> binder::Result<bool>,
        packages: impl FnOnce() -> binder::Result<Vec<AppHibernationPackageInfo>>,
        now: impl Fn() -> i64,
        mut clear_global: impl FnMut(&str) -> binder::Result<()>) -> binder::Result<()> {
        let _monitor = self.monitor.enter();
        if !unlocked()? { return Ok(()); }
        let packages = packages()?;
        let states = user_states(&packages, disk, now, user_id);
        {
            let mut maps = self.maps();
            match maps.users.binary_search_by_key(&user_id, |(user, _)| *user) {
                Ok(index) => maps.users[index].1 = states,
                Err(index) => maps.users.insert(index, (user_id, states)),
            }
        }
        // Java iterates the installed user's live ArrayMap values and calls its own global
        // setter under the same monitor. Do not treat a missing global entry as false: the
        // original dereference fails after the user map has already been installed.
        let users = self.maps().users.iter().find(|(user, _)| *user == user_id)
            .expect("just installed user states").1.clone();
        for (package, state) in users {
            let global_hibernated = self.maps().global.iter().find(|(name, _)| *name == package)
                .ok_or_else(|| binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER,
                    Some("AppHibernation global state missing during user restore")))?.1.hibernated;
            if global_hibernated && !state.hibernated { clear_global(&package)?; }
        }
        Ok(())
    }

    /// SystemService.onUserStopping removes the disk-store entry separately, then the CE map
    /// under mLock. The original TODO does not flush outstanding scheduled writes here.
    pub(in crate::native_app_hibernation_service) fn stop_user(&self, user_id: i32, remove_disk_store: impl FnOnce()) {
        let _monitor = self.monitor.enter();
        remove_disk_store();
        let mut maps = self.maps();
        if let Ok(index) = maps.users.binary_search_by_key(&user_id, |(user, _)| *user) {
            maps.users.remove(index);
        }
    }

    /// `onPackageAdded`: do not create user state before CE restore has installed that user.
    pub(in crate::native_app_hibernation_service) fn package_added(&self, package: &str, user_id: i32) {
        let _monitor = self.monitor.enter();
        let mut maps = self.maps();
        let Some((_, states)) = maps.users.iter_mut().find(|(user, _)| *user == user_id) else {
            return;
        };
        put(states, package.to_owned(), UserLevelState {
            package_name: Some(package.to_owned()), ..UserLevelState::default()
        });
        if !maps.global.iter().any(|(name, _)| name == package) {
            put(&mut maps.global, package.to_owned(), GlobalLevelState {
                package_name: Some(package.to_owned()), ..GlobalLevelState::default()
            });
        }
    }

    /// `onPackageRemoved`: global state remains until the distinct all-users extra is true.
    pub(in crate::native_app_hibernation_service) fn package_removed(&self, package: &str, user_id: i32) {
        let _monitor = self.monitor.enter();
        let mut maps = self.maps();
        if let Some((_, states)) = maps.users.iter_mut().find(|(user, _)| *user == user_id) {
            if let Some(index) = states.iter().position(|(name, _)| name == package) {
                states.remove(index);
            }
        }
    }

    pub(in crate::native_app_hibernation_service) fn package_removed_for_all_users(&self, package: &str) {
        let _monitor = self.monitor.enter();
        let mut maps = self.maps();
        if let Some(index) = maps.global.iter().position(|(name, _)| name == package) {
            maps.global.remove(index);
        }
    }

    /// The phase-500 global pull's count and wrapping long sum under the original mLock.
    pub(in crate::native_app_hibernation_service) fn global_hibernated_totals(&self) -> (i32, i64) {
        let _monitor = self.monitor.enter();
        let maps = self.maps();
        let mut count = 0i32;
        let mut saved_bytes = 0i64;
        for (_, state) in &maps.global {
            if state.hibernated {
                count = count.wrapping_add(1);
                saved_bytes = saved_bytes.wrapping_add(state.saved_byte);
            }
        }
        (count, saved_bytes)
    }

    /// The per-user LocalService query holds the original reentrant mLock while first checking
    /// UserManager state, then the CE map, then Package visibility. The Package query's current
    /// Native owner does not re-enter AppHibernation; no Rust map mutex spans that owner call.
    pub(in crate::native_app_hibernation_service) fn is_hibernating_for_user(
        &self, package: &str, user_id: i32,
        user_unlocked: impl FnOnce() -> binder::Result<bool>,
        visible: impl FnOnce() -> binder::Result<bool>,
    ) -> binder::Result<bool> {
        let _monitor = self.monitor.enter();
        if !user_unlocked()? { return Ok(false); }
        let state = {
            let maps = self.maps();
            let Some((_, states)) = maps.users.iter().find(|(user, _)| *user == user_id) else {
                return Ok(false);
            };
            states.iter().find(|(name, _)| name == package).map(|(_, state)| state.clone())
        };
        let Some(state) = state else { return Ok(false); };
        if !visible()? { return Ok(false); }
        Ok(state.hibernated)
    }

    /// StatsD's user pull calls the same public-style query, not a direct count of hibernated
    /// flags. Every installed row runs Package visibility in ArrayMap value order before its
    /// hibernated bit is tested; an absent CE user map logs and returns an empty list.
    pub(in crate::native_app_hibernation_service) fn hibernating_packages_for_user(&self, user_id: i32,
        user_unlocked: impl FnOnce() -> binder::Result<bool>,
        mut visible: impl FnMut(&str) -> binder::Result<bool>) -> binder::Result<Vec<String>> {
        let _monitor = self.monitor.enter();
        if !user_unlocked()? {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "AppHibernationService",
                &format!("Attempt to call getHibernatingPackagesForUser on stopped or nonexistent user {user_id}"));
            return Ok(Vec::new());
        }
        let states = {
            let maps = self.maps();
            let Some((_, states)) = maps.users.iter().find(|(user, _)| *user == user_id) else {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "AppHibernationService",
                    "Attempt to call getHibernatingPackagesForUser before states have been read from disk");
                return Ok(Vec::new());
            };
            states.clone()
        };
        let mut packages = Vec::new();
        for (_, state) in states {
            let name = state.package_name.as_deref().ok_or_else(||
                binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                    Some("AppHibernation UserLevelState.packageName is null")))?;
            if visible(name)? && state.hibernated { packages.push(name.to_owned()); }
        }
        Ok(packages)
    }

    /// Global LocalService query has no UserManager/AMS user normalization, but still checks
    /// Package visibility under the same reentrant mLock after finding a live global state.
    pub(in crate::native_app_hibernation_service) fn is_hibernating_globally(
        &self, package: &str, visible: impl FnOnce() -> binder::Result<bool>,
    ) -> binder::Result<bool> {
        let _monitor = self.monitor.enter();
        let state = self.maps().global.iter()
            .find(|(name, _)| name == package).map(|(_, state)| state.clone());
        let Some(state) = state else { return Ok(false); };
        if !visible()? { return Ok(false); }
        Ok(state.hibernated)
    }

    /// Original global false transition. Package visibility is checked while mLock is held;
    /// only an actual state change samples wall time and schedules the complete ArrayMap values
    /// snapshot. A failed delayed-write admission leaves the preceding in-memory mutation.
    pub(in crate::native_app_hibernation_service) fn set_hibernating_globally_false(&self, package: &str,
        visible: impl FnOnce() -> binder::Result<bool>, now: impl FnOnce() -> i64,
        schedule_write: impl FnOnce(Vec<GlobalLevelState>) -> binder::Result<()>)
        -> binder::Result<()> {
        let _monitor = self.monitor.enter();
        let exists = self.maps().global.iter().any(|(name, _)| name == package);
        if !exists || !visible()? {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "AppHibernationService",
                &format!("Package {package} is not installed for any user"));
            return Ok(());
        }
        let states = {
            let mut maps = self.maps();
            let (_, state) = maps.global.iter_mut().find(|(name, _)| name == package)
                .expect("state retained under AppHibernation mLock");
            if !state.hibernated { return Ok(()); }
            state.hibernated = false;
            state.saved_byte = 0;
            state.last_unhibernated_ms = now();
            maps.global.iter().map(|(_, state)| state.clone()).collect::<Vec<_>>()
        };
        schedule_write(states)
    }

    /// Reached Package Handler / Usage listener user-level false transition. The first queue
    /// admission happens immediately after mLock state mutation; only after it succeeds does
    /// Java sample currentTimeMillis, queue StatsLog, and request a delayed disk write. Each
    /// later failure leaves precisely the earlier mutation/effect in place.
    #[allow(clippy::too_many_arguments)] // Separate original call sites preserve evaluation and partial-effect order.
    pub(in crate::native_app_hibernation_service) fn set_hibernating_for_user_false(&self, package: &str, user_id: i32,
        user_unlocked: impl FnOnce() -> binder::Result<bool>,
        visible: impl FnOnce() -> binder::Result<bool>,
        enqueue_unhibernate: impl FnOnce() -> binder::Result<()>,
        now: impl FnOnce() -> i64,
        enqueue_stats: impl FnOnce(UserLevelState) -> binder::Result<()>,
        schedule_write: impl FnOnce(Vec<UserLevelState>) -> binder::Result<()>)
        -> binder::Result<()> {
        let _monitor = self.monitor.enter();
        if !user_unlocked()? {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "AppHibernationService",
                &format!("Attempt to call setHibernatingForUser on stopped or nonexistent user {user_id}"));
            return Ok(());
        }
        let user_exists = self.maps().users.iter().any(|(user, _)| *user == user_id);
        if !user_exists {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "AppHibernationService",
                "Attempt to call setHibernatingForUser before states have been read from disk");
            return Ok(());
        }
        let package_exists = self.maps().users.iter().find(|(user, _)| *user == user_id)
            .expect("checked user state").1.iter().any(|(name, _)| name == package);
        if !package_exists || !visible()? {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "AppHibernationService",
                &format!("Package {package} is not installed for user {user_id}"));
            return Ok(());
        }
        {
            let mut maps = self.maps();
            let state = &mut maps.users.iter_mut().find(|(user, _)| *user == user_id)
                .expect("user retained under AppHibernation mLock").1.iter_mut()
                .find(|(name, _)| name == package)
                .expect("package retained under AppHibernation mLock").1;
            if !state.hibernated { return Ok(()); }
            state.hibernated = false;
        }
        enqueue_unhibernate()?;
        let changed = {
            let mut maps = self.maps();
            let states = &mut maps.users.iter_mut().find(|(user, _)| *user == user_id)
                .expect("user retained under AppHibernation mLock").1;
            let state = &mut states.iter_mut().find(|(name, _)| name == package)
                .expect("package retained under AppHibernation mLock").1;
            state.last_unhibernated_ms = now();
            state.clone()
        };
        enqueue_stats(changed)?;
        let all = self.maps().users.iter().find(|(user, _)| *user == user_id)
            .expect("user retained under AppHibernation mLock").1.iter()
            .map(|(_, state)| state.clone()).collect::<Vec<_>>();
        schedule_write(all)
    }
}

/// Registered on the distinct UserHandle.ALL Context and dispatched by ActivityThread's
/// existing main Handler. It retains the complete service owner, never a copy of its maps.
pub(in crate::native_app_hibernation_service) struct AppHibernationPackageReceiver {
    target: Arc<PackageReceiverTarget>,
}

/// Original inner BroadcastReceiver keeps its outer AppHibernationService alive even when a
/// later constructor step fails. The authority does not keep this target, avoiding a Rust-only
/// strong cycle while the ActivityThread registration retains the complete service fields.
pub(in crate::native_app_hibernation_service) struct PackageReceiverTarget {
    owner: Mutex<Option<Arc<AppHibernationAuthority>>>,
}

impl PackageReceiverTarget {
    pub(in crate::native_app_hibernation_service) fn allocate() -> (NativeBroadcastReceiverObject, Arc<Self>) {
        let target = Arc::new(Self { owner: Mutex::new(None) });
        let receiver = NativeBroadcastReceiverObject::new(Box::new(
            AppHibernationPackageReceiver { target: Arc::clone(&target) }));
        (receiver, target)
    }

    pub(in crate::native_app_hibernation_service) fn bind(&self, owner: &Arc<AppHibernationAuthority>) {
        let mut slot = self.owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(slot.is_none(), "AppHibernation receiver bound twice");
        *slot = Some(Arc::clone(owner));
    }

    fn owner(&self) -> Arc<AppHibernationAuthority> {
        self.owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("AppHibernation receiver registered before owner construction")
            .clone()
    }
}

impl NativeBroadcastReceiver for AppHibernationPackageReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        let intent = &delivery.intent;
        let user_id = intent.extra_user_handle.unwrap_or(USER_NULL);
        if user_id == USER_NULL { return Ok(()); }
        let action = intent.action.as_deref();
        if action != Some(ACTION_PACKAGE_ADDED) && action != Some(ACTION_PACKAGE_REMOVED) {
            return Ok(());
        }
        // The registered `package:` IntentFilter ensures data exists on the normal path. If
        // malformed delivery still reaches this receiver, preserve the original null failure
        // instead of treating it as an empty/unknown package.
        let package = intent.data.scheme_specific_part.as_deref().ok_or_else(|| {
            ReceiverCallbackError::from(binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("AppHibernation package broadcast Intent.getData() is null")))
        })?;
        if intent.extra_replacing.unwrap_or(false) { return Ok(()); }
        let owner = self.target.owner();
        if action == Some(ACTION_PACKAGE_ADDED) {
            owner.live_state.package_added(package, user_id);
        } else {
            owner.live_state.package_removed(package, user_id);
            if intent.extra_removed_for_all_users.unwrap_or(false) {
                owner.live_state.package_removed_for_all_users(package);
            }
        }
        Ok(())
    }
}

/// Constructor's `createContextAsUser(ALL, 0)` followed by one receiver registration. The
/// returned dispatcher must stay with the service; neither registration failure nor dropping
/// this local handle invents an AMS unregister that Java's constructor never performed.
pub(in crate::native_app_hibernation_service) fn register_package_receiver(
    context: &NativeApplicationContext,
    thread: &NativeSystemActivityThread,
    receiver: &NativeBroadcastReceiverObject,
) -> Result<NativeRegisteredReceiver, ContextReceiverError> {
    let all_context = context.create_system_context_for_all_users();
    let registered = thread.broadcast_receiver_in_context(&all_context, receiver, None)?;
    let mut filter = IntentFilter::default();
    filter.add_action(ACTION_PACKAGE_ADDED);
    filter.add_action(ACTION_PACKAGE_REMOVED);
    filter.add_data_scheme("package");
    let registration = ReceiverRegistrationSpec {
        filter,
        package_name: all_context.package_name(),
        feature_id: None,
        receiver_id: Some(format!(
            "com.android.server.apphibernation.AppHibernationService$1@{}",
            receiver.identity_hash_code())),
        required_permission: None,
        user_id: all_context.registration_user_id(),
        flags: 0,
    };
    let _sticky = registered.register_filter(registration)?;
    Ok(registered)
}

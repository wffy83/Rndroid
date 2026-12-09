// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original SyncStorageEngine singleton and mAuthorities monitor. ContentService's
//! mSyncManagerLock serializes init callers; init never caches or rethrows an old failure.
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_calendar;
use native_framework::native_system;
#[cfg(not(native_services_image))]
use native_system_sdk as native_system;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::sync_storage::{accounts::AccountRestoreSources, calculate_default_flex_time,
    persistence::StorageError, AuthorityInfo, EndPoint, SyncStorageEngine};
use crate::native_account_state::Account;
use native_framework::native_bundle::Bundle;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, MessageOptions, TypedEventDispatcher, TypedHandler};
use once_cell::sync::OnceCell;
use native_monitor_client::Monitor;
use std::{path::Path, sync::{Arc, Mutex, Weak}};
use std::sync::atomic::{AtomicBool, Ordering};
pub use native_framework::native_sync_status_observer_contract::{SyncStatusDeathRegistration, SyncStatusObserver};

/// Original onSyncRequest target/reason/extras/exemption/calling UID/calling PID callback.
pub type SyncRequestListener = Arc<dyn Fn(&EndPoint, i32, Bundle, i32, i32, i32)
    -> Result<(), StorageError> + Send + Sync>;
/// Original onPeriodicSyncAdded target/extras/period/flex callback.
pub type PeriodicSyncAddedListener = Arc<dyn Fn(&EndPoint, Bundle, i64, i64)
    -> Result<(), StorageError> + Send + Sync>;
/// Original onAuthorityRemoved callback.
pub type AuthorityRemovedListener = Arc<dyn Fn(&EndPoint)
    -> Result<(), StorageError> + Send + Sync>;

/// Package/visibility facts used by SyncStorageEngine.reportChange, not a new
/// observer registry. The producer must use original ContentResolver/Package owner.
pub trait SyncStatusAccess: Send + Sync {
    /// Queries ContentResolver for the sync adapter package before notifying observers.
    fn adapter_package(&self, account_type: &str, authority: &str, user: i32)
        -> Result<Option<String>, StorageError>;
    /// Applies PackageManagerInternal visibility to an observer's registration UID.
    fn filter_app_access(&self, package: &str, register_uid: u32, user: i32)
        -> Result<bool, StorageError>;
}

/// Original SyncInfo object identity, retained by mCurrentSyncs and its ActiveSyncContext.
pub(in crate::sync_storage) struct SyncInfo {
    // Preserve the original SyncInfo field while its public projection is not connected.
    #[allow(dead_code)]
    pub authority_id: i32,
    pub target: EndPoint,
    // Preserve the original start clock with the retained active-sync object.
    #[allow(dead_code)]
    pub start_time: i64,
}
#[derive(Clone)]
pub(in crate::sync_storage) struct SyncHistoryItem {
    pub authority_id: i32, pub history_id: i32, pub event_time: i64, pub elapsed_time: i64,
    pub source: i32, pub reason: i32, pub extras: Bundle, pub event: i32,
    // Retain the original history value even before its diagnostic reader is connected.
    #[allow(dead_code)]
    pub initialization: bool,
    pub sync_exemption: i32, pub message: Option<String>,
    pub downstream_activity: i64, pub upstream_activity: i64,
}

struct StatusObserverEntry {
    identity: u64,
    mask: i32,
    uid: u32,
    callback: Arc<dyn SyncStatusObserver>,
    _death: Box<dyn SyncStatusDeathRegistration>,
}

#[derive(Default)]
struct Listeners {
    sync_request: Option<SyncRequestListener>,
    periodic: Option<PeriodicSyncAddedListener>,
    removed: Option<AuthorityRemovedListener>,
}
/// Process-lifetime SyncStorageEngine identity; its state is never exposed as another authority.
pub struct SyncStorageOwner {
    monitor: Monitor,
    authorities: Mutex<SyncStorageEngine>,
    sources: Arc<dyn AccountRestoreSources>,
    handler: OnceCell<TypedHandler<i32>>,
    listeners: Mutex<Listeners>,
    logger: OnceCell<Arc<dyn crate::sync_storage::manager::SyncLogger>>,
    calendar: Mutex<Option<native_calendar::SelectedCalendar>>,
    package_internal: OnceCell<Option<crate::sync_storage::manager::RetainedOwner>>,
    /// The same ActivityThread retained by original mContext.mMainThread, not package state.
    context_thread: OnceCell<Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>>,
    status_access: OnceCell<Arc<dyn SyncStatusAccess>>,
    status_observers: Mutex<Vec<StatusObserverEntry>>,
}
static SINGLETON: OnceCell<Arc<SyncStorageOwner>> = OnceCell::new();

struct StorageMessages(Weak<SyncStorageOwner>);
impl TypedEventDispatcher<i32> for StorageMessages {
    fn dispatch(&self, what: i32) {
        self.try_dispatch(what).expect("SyncStorageEngine MyHandler failed");
    }
    fn try_dispatch(&self, what: i32) -> Result<(), CallbackFailure> {
        let owner = self.0.upgrade().expect("process-lifetime SyncStorageEngine");
        match what {
            1 => { let _monitor = owner.monitor.enter(); owner.write_status_locked() },
            2 => { let _monitor = owner.monitor.enter(); owner.write_statistics_locked() },
            _ => Ok(()),
        }.map_err(crate::sync_storage::manager::storage_failure)
    }
}

impl SyncStorageOwner {
    fn concrete_target(spec: &crate::sync_storage::manager::SyncTarget) -> Result<EndPoint, StorageError> {
        Ok(EndPoint { account: spec.account.clone().ok_or_else(||
            Box::new(native_throwable_sdk::null_pointer_failure()) as StorageError)?,
            provider: spec.authority.clone(), user_id: spec.user })
    }
    /// Caller holds mAuthorities; no Rust state guard survives the constructor listener.
    pub(in crate::sync_storage) fn get_or_create_locked(&self, target: &EndPoint, write: bool) -> Result<i32, StorageError> {
        if let Some(id) = self.state().authority_for_target(target) { return Ok(id); }
        // getOrCreateAuthorityLocked publishes AccountInfo before constructing AuthorityInfo.
        self.state().prepare_account(target);
        let id = { let mut state = self.state(); let id = state.next_authority_id;
            state.next_authority_id = id.wrapping_add(1); id };
        let authority = AuthorityInfo::new(target.clone(), id);
        let listener = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).periodic.clone();
        if let Some(listener) = listener { listener(target, Bundle::empty(), 86_400,
            calculate_default_flex_time(86_400))?; }
        self.state().authorities.insert(id, authority);
        // A newly allocated ID forces createAuthorityLocked's write, even when its caller
        // passed false. AccountInfo.authorities is assigned only after that write succeeds.
        let _ = write;
        self.write_account_info_locked()?;
        self.state().index_authority(target, id);
        Ok(id)
    }
    pub(in crate::sync_storage) fn get_sync_automatically(&self, spec: &crate::sync_storage::manager::SyncTarget)
        -> Result<bool, StorageError> {
        let _monitor = self.monitor.enter(); let state = self.state();
        if let Some(account) = &spec.account {
            let target = EndPoint { account: account.clone(), provider: spec.authority.clone(), user_id: spec.user };
            return Ok(state.authority_for_target(&target).map_or(false, |id| state.authorities[&id].enabled));
        }
        Ok(state.authorities.values().rev().any(|authority| spec.matches(&authority.target) && authority.enabled))
    }
    pub(in crate::sync_storage) fn get_is_syncable(&self, account: Option<&Account>, provider: Option<&str>, user: i32)
        -> Result<i32, StorageError> {
        let _monitor = self.monitor.enter(); let state = self.state();
        if let Some(account) = account {
            let target = EndPoint { account: account.clone(), provider: provider.map(str::to_owned), user_id: user };
            return Ok(state.authority_for_target(&target).map_or(-1, |id| state.authorities[&id].syncable));
        }
        for authority in state.authorities.values().rev() {
            // Original target.provider.equals(providerName) dereferences only
            // this receiver, unlike the nullable comparison above.
            let actual = authority.target.provider.as_deref().ok_or_else(||
                Box::new(native_throwable_sdk::null_pointer_failure()) as StorageError)?;
            if Some(actual) == provider { return Ok(authority.syncable); }
        }
        Ok(-1)
    }
    pub(in crate::sync_storage) fn master_sync_automatically(&self, user: i32) -> bool {
        let _monitor = self.monitor.enter(); let state = self.state();
        state.master_sync_automatically.get(&user).copied().unwrap_or(state.default_master_sync_automatically)
    }
    fn request_sync(&self, target: &EndPoint, reason: i32, extras: Bundle, exemption: i32,
        uid: i32, pid: i32) -> Result<(), StorageError> {
        let listener = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sync_request.clone();
        if native_framework::native_process_uid::my_uid() == 1000 {
            if let Some(listener) = listener { return listener(target, reason, extras, exemption, uid, pid); }
        }
        let thread = self.context_thread.get().ok_or_else(||
            Box::new(native_throwable_sdk::null_pointer_failure()) as StorageError)?;
        native_framework::native_content_runtime::sync_adapter::request_sync(
            Some(&target.account), target.provider.as_deref(), Some(&extras), || thread.current_package_name())
            .map_err(|error| Box::new(error) as StorageError)
    }
    pub(in crate::sync_storage) fn set_sync_automatically(&self, spec: crate::sync_storage::manager::SyncTarget, enabled: bool,
        exemption: i32, uid: i32, pid: i32) -> Result<(), StorageError> {
        let target = Self::concrete_target(&spec)?;
        self.logger.get().ok_or_else(|| Box::new(native_throwable_sdk::null_pointer_failure()) as StorageError)?
            .log(format!("Set sync auto account={:?} user={} authority={} value={enabled} cuid={uid} cpid={pid}",
                target.account, target.user_id, target.provider.as_deref().unwrap_or("null")))?;
        { let _monitor = self.monitor.enter(); let id = self.get_or_create_locked(&target, false)?;
            { let mut state = self.state(); let authority = state.authorities.get_mut(&id).unwrap();
                if authority.enabled == enabled { return Ok(()); }
                if enabled && authority.syncable == 2 { authority.syncable = -1; }
                authority.enabled = enabled;
            } self.write_account_info_locked()?;
        }
        if enabled { self.request_sync(&target, -6, Bundle::empty(), exemption, uid, pid)?; }
        self.report_change(&target, 1)?;
        native_framework::native_backup_manager::data_changed("android").map_err(|error| Box::new(error) as StorageError)
    }
    pub(in crate::sync_storage) fn set_is_syncable(&self, spec: crate::sync_storage::manager::SyncTarget, value: i32, uid: i32, pid: i32)
        -> Result<(), StorageError> {
        let target = Self::concrete_target(&spec)?; let value = value.max(-1);
        self.logger.get().ok_or_else(|| Box::new(native_throwable_sdk::null_pointer_failure()) as StorageError)?
            .log(format!("Set syncable {target:?} value={value} cuid={uid} cpid={pid}"))?;
        { let _monitor = self.monitor.enter(); let id = self.get_or_create_locked(&target, false)?;
            { let mut state = self.state(); let authority = state.authorities.get_mut(&id).unwrap();
                if authority.syncable == value { return Ok(()); } authority.syncable = value;
            } self.write_account_info_locked()?;
        }
        if value == 1 { self.request_sync(&target, -5, Bundle::empty(), 0, uid, pid)?; }
        self.report_change(&target, 1)
    }
    pub(in crate::sync_storage) fn backoff(&self, target: &EndPoint) -> Option<(i64, i64)> {
        let _monitor = self.monitor.enter(); let state = self.state();
        state.authority_for_target(target).map(|id| { let authority = &state.authorities[&id];
            (authority.backoff_time, authority.backoff_delay) })
    }
    pub(in crate::sync_storage) fn delay_until(&self, target: &EndPoint) -> i64 {
        let _monitor = self.monitor.enter(); let state = self.state();
        state.authority_for_target(target).map_or(0, |id| state.authorities[&id].delay_until)
    }
    pub(in crate::sync_storage) fn set_delay_until(&self, target: &EndPoint, value: i64) -> Result<(), StorageError> {
        { let _monitor = self.monitor.enter(); let id = self.get_or_create_locked(target, true)?;
            let mut state = self.state(); let authority = state.authorities.get_mut(&id).unwrap();
            if authority.delay_until == value { return Ok(()); } authority.delay_until = value;
        } self.report_change(target, 1)
    }
    pub(in crate::sync_storage) fn set_backoff(&self, spec: &crate::sync_storage::manager::SyncTarget, time: i64, delay: i64)
        -> Result<(), StorageError> {
        let _monitor = self.monitor.enter(); let mut changed = Vec::new();
        if spec.account.is_some() && spec.authority.is_some() {
            let target = Self::concrete_target(spec)?; let id = self.get_or_create_locked(&target, true)?;
            let mut state = self.state(); let authority = state.authorities.get_mut(&id).unwrap();
            if (authority.backoff_time, authority.backoff_delay) != (time, delay) {
                authority.backoff_time = time; authority.backoff_delay = delay; changed.push(target);
            }
        } else {
            let mut state = self.state();
            for authority in state.authorities.values_mut() {
                if spec.account.as_ref().map_or(false, |account| account != &authority.target.account)
                    && spec.user != authority.target.user_id { continue; }
                if spec.authority.as_ref().map_or(false, |provider| Some(provider) != authority.target.provider.as_ref()) { continue; }
                if (authority.backoff_time, authority.backoff_delay) != (time, delay) {
                    authority.backoff_time = time; authority.backoff_delay = delay;
                    changed.push(authority.target.clone());
                }
            }
        }
        drop(_monitor);
        if !changed.is_empty() {
            if spec.account.is_some() && spec.authority.is_some() {
                self.report_change(&Self::concrete_target(spec)?, 1)?;
            } else { self.report_package_change(1, None, spec.user)?; }
        } Ok(())
    }
    pub(in crate::sync_storage) fn clear_all_backoffs(&self) -> Result<(), StorageError> {
        let users = { let _monitor = self.monitor.enter(); let mut state = self.state();
            let mut users = Vec::new();
            for authority in state.authorities.values_mut() { if (authority.backoff_time, authority.backoff_delay) != (-1, -1) {
                authority.backoff_time = -1; authority.backoff_delay = -1;
                if !users.contains(&authority.target.user_id) { users.push(authority.target.user_id); }
            } } users.sort_unstable(); users
        };
        // Preserve the original API-34 ArraySet reverse loop's strict i > 0 bound.
        for index in (1..users.len()).rev() { self.report_package_change(1, None, users[index])?; } Ok(())
    }
    pub(in crate::sync_storage) fn remove_authority(&self, target: &EndPoint) -> Result<(), StorageError> {
        let _monitor = self.monitor.enter(); let id = self.state().unindex_authority(target);
        let Some(id) = id else { return Ok(()); };
        // AccountInfo's index has removed before the listener, while mAuthorities still
        // retains the same AuthorityInfo. A thrown listener preserves that partial state.
        let listener = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).removed.clone();
        if let Some(listener) = listener { listener(target)?; }
        self.state().authorities.remove(&id); self.write_account_info_locked()
    }
    /// Attaches the single ContentResolver and Package visibility source for status changes.
    pub fn attach_status_access(&self, source: Arc<dyn SyncStatusAccess>)
        -> Result<(), StorageError> {
        self.status_access.set(source).map_err(|_| Box::new(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists, "SyncStorage status access already attached"))
            as StorageError)
    }

    /// Registers a status observer with Binder death cleanup and its original mask and UID.
    pub fn add_status_change_listener(self: &Arc<Self>, mask: i32, uid: u32,
        callback: Arc<dyn SyncStatusObserver>) -> Result<(), StorageError> {
        let identity = callback.identity();
        self.remove_status_change_listener(identity);
        let owner = Arc::downgrade(self);
        let dead = Arc::new(AtomicBool::new(false));
        let death_flag = dead.clone();
        let death = callback.link_death(Arc::new(move || {
            death_flag.store(true, Ordering::Release);
            if let Some(owner) = owner.upgrade() {
                owner.remove_status_change_listener(identity);
            }
        }))?;
        let mut entries = self.status_observers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !dead.load(Ordering::Acquire) {
            entries.push(StatusObserverEntry { identity, mask, uid, callback, _death: death });
        } else {
            drop(entries);
            drop(death);
            return Ok(());
        }
        Ok(())
    }

    /// Removes the observer with this Binder identity, including its death registration.
    pub fn remove_status_change_listener(&self, identity: u64) {
        let removed = {
            let mut entries = self.status_observers.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            entries.iter().position(|entry| entry.identity == identity)
                .map(|index| entries.remove(index))
        };
        drop(removed);
    }

    fn report_pending_change(&self, target: &EndPoint) -> Result<(), StorageError> {
        self.report_change(target, 2)
    }
    fn report_change(&self, target: &EndPoint, change_mask: i32) -> Result<(), StorageError> {
        // Original EndPoint overload does not query an adapter for a null provider.
        let package = if let Some(provider) = target.provider.as_deref() {
            let source = self.status_access.get().ok_or_else(|| Box::new(std::io::Error::new(
                std::io::ErrorKind::NotConnected, "SyncStorage status Package source unavailable"))
                as StorageError)?;
            source.adapter_package(&target.account.account_type, provider, target.user_id)?
        } else { None };
        self.report_package_change(change_mask, package.as_deref(), target.user_id)
    }
    pub(in crate::sync_storage) fn report_package_change(&self, change_mask: i32, package: Option<&str>, user: i32)
        -> Result<(), StorageError> {
        let source = self.status_access.get();
        let callbacks = {
            let _monitor = self.monitor.enter();
            let entries = self.status_observers.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter().map(|entry| (entry.mask, entry.uid, entry.callback.clone()))
                .collect::<Vec<_>>();
            let mut selected = Vec::new();
            for (mask, uid, callback) in entries.into_iter().rev() {
                if (mask & change_mask) == 0 || (uid / 100_000) as i32 != user {
                    continue;
                }
                if let Some(package) = package {
                    if source.ok_or_else(|| Box::new(native_throwable_sdk::null_pointer_failure()) as StorageError)?
                        .filter_app_access(package, uid, user)? {
                        continue;
                    }
                }
                selected.push(callback);
            }
            selected
        };
        for callback in callbacks.into_iter().rev() {
            if let Err(error) = callback.on_status_changed(change_mask) {
                if !native_framework::native_binder_death::is_remote_aidl_exception_status(&error) {
                    return Err(Box::new(error));
                }
            }
        }
        Ok(())
    }
    /// SyncStorageEngine.removeStaleAccounts. The authority-removal callback runs
    /// before each authority is deleted, while the original reentrant monitor is
    /// held, but without a Rust state guard crossing back into SyncManager.
    pub fn remove_stale_accounts(&self, current: Option<&[Account]>, user_id: i32)
        -> Result<(), StorageError> {
        let _monitor = self.monitor.enter();
        let mut removing = {
            let mut state = self.state();
            let stale: Vec<_> = state.account_authorities.keys().filter(|(name, kind, user)|
                *user == user_id && current.map_or(true, |accounts|
                    !accounts.iter().any(|account| account.name == *name && account.account_type == *kind)))
                .cloned().collect();
            let mut removing = Vec::new();
            for key in stale {
                // Remove every original AccountInfo before the first removal callback.
                let indexed = state.account_authorities.remove(&key).unwrap();
                for id in indexed.into_values() { removing.push((id, state.authorities[&id].target.clone())); }
            }
            removing
        };
        if removing.is_empty() { return Ok(()); }
        removing.sort_by_key(|(id, _)| *id);
        let listener = self.listeners.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).removed.clone();
        for (id, target) in removing.into_iter().rev() {
            if let Some(listener) = &listener { listener(&target)?; }
            let mut state = self.state();
            state.authorities.remove(&id);
            state.sync_status.remove(&id);
            state.history.retain(|item| item.authority_id != id);
        }
        self.write_account_info_locked()?;
        self.write_status_locked()?;
        self.write_statistics_locked()
    }

    /// Returns the number of persisted authority records in the storage owner.
    pub fn authority_count(&self) -> usize { self.state().authorities.len() }

    pub(in crate::sync_storage) fn add_active_sync(&self, operation: &crate::sync_storage::PersistedSyncOperation, start: i64)
        -> Result<Arc<SyncInfo>, StorageError> {
        let info = { let _monitor = self.monitor.enter();
            let id = self.get_or_create_locked(&operation.target, true)?;
            let info = Arc::new(SyncInfo { authority_id: id, target: operation.target.clone(), start_time: start });
            self.state().current_syncs.entry(operation.target.user_id).or_default().push(info.clone()); info
        };
        self.report_change(&operation.target, 4)?; Ok(info)
    }
    pub(in crate::sync_storage) fn remove_active_sync(&self, info: &Arc<SyncInfo>) -> Result<(), StorageError> {
        { let _monitor = self.monitor.enter();
            self.state().current_syncs.entry(info.target.user_id).or_default()
                .retain(|entry| !Arc::ptr_eq(entry, info));
        }
        self.report_change(&info.target, 4)
    }
    pub(in crate::sync_storage) fn insert_start_sync_event(&self, operation: &crate::sync_storage::PersistedSyncOperation, now: i64)
        -> Result<i64, StorageError> {
        let id = { let _monitor = self.monitor.enter();
            let authority = self.state().authority_for_target(&operation.target);
            let Some(authority_id) = authority else { return Ok(-1); };
            let initialization = operation.flag("initialize")?;
            let extras = operation.extras.shallow_copy().map_err(|error| Box::new(
                crate::sync_storage::manager::binder_failure(binder::Status::from(error))) as StorageError)?;
            let mut state = self.state(); let id = state.next_history_id;
            state.next_history_id = id.wrapping_add(1); if state.next_history_id < 0 { state.next_history_id = 0; }
            state.history.insert(0, SyncHistoryItem { authority_id, history_id: id, event_time: now,
                elapsed_time: 0, source: operation.source, reason: operation.reason, extras, event: 0,
                initialization, sync_exemption: operation.sync_exemption, message: None,
                downstream_activity: 0, upstream_activity: 0 });
            state.history.truncate(100); i64::from(id)
        };
        self.report_package_change(8, operation.owning_package.as_deref(), operation.target.user_id)?; Ok(id)
    }
    fn current_day_locked(&self, now: i64) -> Result<i32, StorageError> {
        let mut calendar = self.calendar.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let calendar = calendar.as_mut().ok_or_else(|| Box::new(native_throwable_sdk::null_pointer_failure()) as StorageError)?;
        calendar.set_time_in_millis(now); let [year, day] = calendar.year_and_day_of_year();
        if self.state().year != year {
            calendar.clear_and_set_year(year); let days = (calendar.time_in_millis() / 86_400_000) as i32;
            let mut state = self.state(); state.year = year; state.year_in_days = days;
        }
        Ok(day.wrapping_add(self.state().year_in_days))
    }
    // Keep the original completion arguments and their call-site evaluation order explicit.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::sync_storage) fn stop_sync_event(&self, history_id: i64, elapsed: i64, message: &str,
        downstream: i64, upstream: i64, package: Option<&str>, user: i32) -> Result<(), StorageError> {
        { let _monitor = self.monitor.enter();
            let item = { let mut state = self.state();
                let item = state.history.iter_mut().rev().find(|item| i64::from(item.history_id) == history_id);
                let Some(item) = item else {
                    native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                        "SyncManager", &format!("stopSyncEvent: no history for id {history_id}")); return Ok(()); };
                item.elapsed_time = elapsed; item.event = 1; item.message = Some(message.to_owned());
                item.downstream_activity = downstream; item.upstream_activity = upstream; item.clone()
            };
            let now = native_system::current_time_millis();
            // Original local-date comparison uses the process Calendar/TimeZone owner, not
            // UTC division. The storage day counters below separately use mCal's GMT zone.
            let previous_reset = self.state().sync_status.entry(item.authority_id).or_default().last_today_reset_time;
            let mut first = native_calendar::get_instance_owned()?;
            let mut second = native_calendar::get_instance_owned()?;
            first.set_time_in_millis(now); second.set_time_in_millis(previous_reset);
            let same_day = first.year_and_day_of_year() == second.year_and_day_of_year();
            let reset = !same_day && (now >= previous_reset || self.state().is_clock_valid);
            let day = self.current_day_locked(now)?;
            let event = crate::sync_storage::operation::history_event(&item, message, elapsed)?;
            let (write_status, write_statistics) = { let mut state = self.state();
                let write_statistics = state.day_stats[0].as_ref().map_or(false, |entry| entry.day != day);
                if write_statistics { for index in (1..28).rev() { state.day_stats[index] = state.day_stats[index-1].clone(); } }
                if state.day_stats[0].as_ref().map_or(true, |entry| entry.day != day) {
                    state.day_stats[0] = Some(crate::sync_storage::status::DayStats { day, ..Default::default() });
                }
                let status = state.sync_status.entry(item.authority_id).or_default(); status.authority_id = item.authority_id;
                if reset { status.last_today_reset_time = now; status.yesterday_stats = status.today_stats.clone();
                    status.today_stats = Default::default(); }
                for stats in [&mut status.total_stats, &mut status.today_stats] {
                    stats.num_syncs = stats.num_syncs.wrapping_add(1);
                    stats.total_elapsed_time = stats.total_elapsed_time.wrapping_add(elapsed);
                    let count = match item.source { 0 => Some(&mut stats.num_source_other), 1 => Some(&mut stats.num_source_local),
                        2 => Some(&mut stats.num_source_poll), 3 => Some(&mut stats.num_source_user),
                        4 => Some(&mut stats.num_source_periodic), 5 => Some(&mut stats.num_source_feed), _ => None };
                    if let Some(count) = count { *count = count.wrapping_add(1); }
                }
                let last_sync = item.event_time.wrapping_add(elapsed);
                let write_status = if message == "success" {
                    let write = status.last_success_time == 0 || status.last_failure_time != 0;
                    status.last_success_time = last_sync; status.last_success_source = item.source;
                    status.last_failure_time = 0; status.last_failure_source = -1; status.last_failure_message = None;
                    status.initial_failure_time = 0;
                    if (0..6).contains(&item.source) { status.per_source_last_success_times[item.source as usize] = last_sync; } write
                } else if message != "canceled" {
                    let write = status.last_failure_time == 0;
                    status.total_stats.num_failures = status.total_stats.num_failures.wrapping_add(1);
                    status.today_stats.num_failures = status.today_stats.num_failures.wrapping_add(1);
                    status.last_failure_time = last_sync; status.last_failure_source = item.source;
                    status.last_failure_message = Some(message.to_utf16_vec());
                    if status.initial_failure_time == 0 { status.initial_failure_time = last_sync; }
                    if (0..6).contains(&item.source) { status.per_source_last_failure_times[item.source as usize] = last_sync; } write
                } else {
                    status.total_stats.num_cancels = status.total_stats.num_cancels.wrapping_add(1);
                    status.today_stats.num_cancels = status.today_stats.num_cancels.wrapping_add(1); true
                };
                status.last_events.truncate(9); status.last_events.insert(0, (now, Some(event.to_utf16_vec())));
                let stats = state.day_stats[0].as_mut().unwrap();
                if message == "success" { stats.success_count = stats.success_count.wrapping_add(1);
                    stats.success_time = stats.success_time.wrapping_add(elapsed); }
                else if message != "canceled" { stats.failure_count = stats.failure_count.wrapping_add(1);
                    stats.failure_time = stats.failure_time.wrapping_add(elapsed); }
                (write_status, write_statistics)
            };
            let handler = self.handler.get().ok_or_else(|| Box::new(native_throwable_sdk::null_pointer_failure()) as StorageError)?;
            if write_status { self.write_status_locked()?; }
            else if !self.state().handler.as_ref().unwrap().has_messages(1, None) {
                handler.send_delayed(1, 600_000, MessageOptions { what: 1, ..Default::default() })?;
            }
            if write_statistics { self.write_statistics_locked()?; }
            else if !self.state().handler.as_ref().unwrap().has_messages(2, None) {
                handler.send_delayed(2, 1_800_000, MessageOptions { what: 2, ..Default::default() })?;
            }
        }
        self.report_package_change(8, package, user)
    }

    /// Reads the persisted namespace-migration and attribution-fix flags.
    pub fn job_migration_flags(&self) -> (bool, bool) {
        let state = self.state();
        (state.is_job_namespace_migrated, state.is_job_attribution_fixed)
    }

    /// Persists the result of JobScheduler namespace migration when it changes.
    pub fn set_job_namespace_migrated(&self, value: bool) -> Result<(), StorageError> {
        let changed = {
            let mut state = self.state();
            let changed = state.is_job_namespace_migrated != value;
            state.is_job_namespace_migrated = value;
            changed
        };
        if changed { self.schedule_status_write()?; }
        Ok(())
    }

    /// Persists the result of JobScheduler source-attribution repair when it changes.
    pub fn set_job_attribution_fixed(&self, value: bool) -> Result<(), StorageError> {
        let changed = {
            let mut state = self.state();
            let changed = state.is_job_attribution_fixed != value;
            state.is_job_attribution_fixed = value;
            changed
        };
        if changed { self.schedule_status_write()?; }
        Ok(())
    }

    fn schedule_status_write(&self) -> Result<(), StorageError> {
        let handler = self.handler.get().ok_or_else(|| std::io::Error::new(
            std::io::ErrorKind::NotConnected, "SyncStorageEngine handler unavailable"))?;
        // API-34 setters enqueue each message; the writer removes all pending copies.
        handler.send_delayed(1, 600_000,
            MessageOptions { what: 1, ..Default::default() })
            .map_err(|error| Box::new(error) as StorageError)
    }

    pub(in crate::sync_storage) fn mark_pending_target(&self, target: &crate::sync_storage::manager::SyncTarget,
        pending: bool) -> Result<(), StorageError> {
        let _monitor = self.monitor.enter();
        // AccountAndUser.hashCode executes at the original mAccounts lookup, before any
        // authority/state publication. A wildcard account must not silently skip this call.
        let account = target.account.clone().ok_or_else(||
            Box::new(native_throwable_sdk::null_pointer_failure()) as StorageError)?;
        let provider = target.authority.clone().ok_or_else(|| Box::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "SyncStorage nullable-provider AuthorityInfo/write partial state is not implemented")) as StorageError)?;
        self.mark_pending(&EndPoint { account, provider: Some(provider), user_id: target.user }, pending)
    }
    /// The persisted one-shot job projection into SyncStatusInfo.pending.
    pub fn mark_pending(&self, target: &EndPoint, pending: bool) -> Result<(), StorageError> {
        let _monitor = self.monitor.enter();
        let (id, new_authority) = {
            let mut state = self.state();
            match state.authority_for_target(target) {
                Some(id) => (id, None),
                None => {
                    // createAuthorityLocked advances mNextAuthorityId before constructing
                    // AuthorityInfo. A listener failure leaves this increment in place but
                    // does not publish the new authority or its pending status.
                    state.prepare_account(target);
                    let id = state.next_authority_id;
                    state.next_authority_id = id.wrapping_add(1);
                    (id, Some(AuthorityInfo::new(target.clone(), id)))
                }
            }
        };
        if let Some(authority) = new_authority {
            // AuthorityInfo.defaultInitialisation invokes this listener during construction,
            // before mAuthorities.put and writeAccountInfoLocked. Keep the Android monitor,
            // but release the Rust state guard before the listener enters SyncManager.
            let listener = self.listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).periodic.clone();
            if let Some(listener) = listener {
                const DEFAULT_POLL_FREQUENCY_SECONDS: i64 = 86_400;
                listener(target, Bundle::empty(), DEFAULT_POLL_FREQUENCY_SECONDS,
                    calculate_default_flex_time(DEFAULT_POLL_FREQUENCY_SECONDS))?;
            }
            self.state().authorities.insert(id, authority);
            self.write_account_info_locked()?;
            self.state().index_authority(target, id);
        }
        {
            let mut state = self.state();
            let status = state.sync_status.entry(id).or_default();
            status.authority_id = id;
            status.pending = pending;
        }
        drop(_monitor);
        self.report_pending_change(target)
    }
    /// The resource closure is evaluated after sSyncStorageEngine=this. If it or restoration
    /// throws, getSingleton still returns this partial object and the next init returns early.
    /// The SyncLogger/GMT Calendar constructor prelude belongs before the resource closure.
    pub fn init(background: &Handler, data_directory: &Path,
        sources: Arc<dyn AccountRestoreSources>,
        constructor_prelude_and_default: impl FnOnce() -> Result<bool, StorageError>)
        -> Result<(), StorageError> {
        if SINGLETON.get().is_some() { return Ok(()); }
        let handler = background.queue().create_handler(false, false);
        let owner = Arc::new(Self {
            monitor: Monitor::new(),
            authorities: Mutex::new(SyncStorageEngine::new_unrestored(false)), sources,
            handler: OnceCell::new(), listeners: Mutex::new(Listeners::default()),
            logger: OnceCell::new(), calendar: Mutex::new(None), package_internal: OnceCell::new(),
            status_access: OnceCell::new(), status_observers: Mutex::new(Vec::new()), context_thread: OnceCell::new(),
        });
        let typed = handler.typed(Arc::new(StorageMessages(Arc::downgrade(&owner))));
        let _ = owner.handler.set(typed);
        owner.authorities.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .handler = Some(handler);
        // Content's outer lock excludes a second simultaneous constructor. Do not defer
        // this assignment until disk I/O succeeds or remove it on a failure below.
        if SINGLETON.set(owner.clone()).is_err() { return Ok(()); }
        let default = constructor_prelude_and_default()?;
        owner.state().default_master_sync_automatically = default;
        // The Java constructor calls the *Locked methods without entering mAuthorities.
        // Keep the live singleton accessible during Account/Package/stream callbacks.
        // Only individual field accesses use the Rust data lock; no callback crosses it.
        owner.restore_files_locked(data_directory, owner.sources.as_ref())?;
        let logger = owner.logger.get().ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("SyncStorageEngine.mLogger")))?;
        if logger.enabled() {
            let count = owner.state().authorities.len();
            logger.log(format!("Loaded {count} items"))?;
            for index in 0..count {
                let authority = owner.state().authorities.values().nth(index).cloned()
                    .expect("constructor has no authority removal callback before listeners");
                logger.log(format!("{}/{}:u{}, enabled={}, syncable={}, backoff={}, delay={}",
                    authority.target.account.name, authority.target.provider.as_deref().unwrap_or("null"), authority.target.user_id,
                    authority.enabled, authority.syncable, authority.backoff_time, authority.delay_until))?;
            }
        }
        Ok(())
    }

    /// Original constructor prelude on the already-published singleton. Logger lookup is
    /// evaluated by the caller before assignment; GMT Calendar/default resource/LocalServices
    /// then execute here, with each successful field retained if the next operation throws.
    pub fn initialize_context_fields(&self,
        context: &native_framework::native_activity_thread_runtime::NativeApplicationContext,
        thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>,
        logger: Arc<dyn crate::sync_storage::manager::SyncLogger>,
        package_internal: impl FnOnce() -> crate::sync_storage::manager::SyncResult<Option<crate::sync_storage::manager::RetainedOwner>>,
        status_access: impl FnOnce(Option<&crate::sync_storage::manager::RetainedOwner>)
            -> crate::sync_storage::manager::SyncResult<Arc<dyn SyncStatusAccess>>)
        -> Result<bool, StorageError> {
        let _ = self.context_thread.set(thread);
        let _ = self.logger.set(logger);
        let zone = native_framework::native_core_oj::native_time_zone::TimeZone::get(&"GMT+0".to_utf16_vec())?;
        let calendar = native_calendar::get_instance_for_zone_owned(&zone)?;
        *self.calendar.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(calendar);
        let default = context.context_boolean_classified(0x0111_0212)?;
        self.state().default_master_sync_automatically = default;
        let _ = self.package_internal.set(package_internal()?);
        let _ = self.status_access.set(status_access(self.package_internal.get().and_then(Option::as_ref))?);
        Ok(default)
    }

    pub(in crate::sync_storage) fn state(&self) -> std::sync::MutexGuard<'_, SyncStorageEngine> {
        self.authorities.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Returns the original singleton, including a retained partially constructed instance.
    pub fn get_singleton() -> Option<Arc<Self>> { SINGLETON.get().cloned() }

    /// Installs only the first SyncManager request listener, matching the original null guard.
    pub fn set_on_sync_request_listener(&self, listener: SyncRequestListener) {
        let mut fields = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.sync_request.is_none() { fields.sync_request = Some(listener); }
    }
    /// Installs only the first periodic listener.
    pub fn set_periodic_sync_added_listener(&self, listener: PeriodicSyncAddedListener) {
        let mut fields = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.periodic.is_none() { fields.periodic = Some(listener); }
    }
    /// Installs only the first authority-removal listener.
    pub fn set_on_authority_removed_listener(&self, listener: AuthorityRemovedListener) {
        let mut fields = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.removed.is_none() { fields.removed = Some(listener); }
    }
    /// The accounts-version migration flag used by SyncManager's adapter access grant pass.
    pub fn should_grant_sync_adapters_account_access(&self) -> bool {
        self.state()
            .should_grant_sync_adapters_account_access()
    }
    /// Records that wall-clock time is now valid, logging only the first transition.
    pub fn set_clock_valid(&self) {
        let changed = {
            let mut state = self.state();
            let changed = !state.is_clock_valid;
            state.is_clock_valid = true;
            changed
        };
        if changed { log::warn!(target: "SyncManager", "Clock is valid now."); }
    }
    /// Shutdown's ordered status/statistics writes under the original authority monitor.
    pub fn write_all_state(&self) -> Result<(), StorageError> {
        let _monitor = self.monitor.enter();
        self.write_status_locked()?;
        self.write_statistics_locked()
    }
}

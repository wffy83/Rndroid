// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native API-34 ContentService observer authority.
//!
//! Observer dispatch and mCache remain in the original ContentService. SyncManager remains a
//! separate owner, constructed at phase 550 or the original getSyncManager API boundary.

#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod production_adapter;
pub mod binder_adapter;
pub mod sync_lifecycle;
#[cfg(target_os = "android")]
pub mod sync_settings;
#[cfg(target_os = "android")]
pub mod sync_accounts;
#[cfg(target_os = "android")]
pub mod sync_exemption;

use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_content_runtime::{
    ContentError, ContentUri, MODE_READ, MODE_WRITE, NOTIFY_SKIP_NOTIFY_FOR_DESCENDANTS,
    NOTIFY_NO_DELAY, NOTIFY_SYNC_TO_NETWORK, USER_ALL,
};
use native_framework::native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub const FIRST_APPLICATION_TARGET_SDK_REQUIRING_PROVIDER: i32 = 26;
const PROCESS_STATE_IMPORTANT_FOREGROUND: i32 = 6;
const BACKGROUND_OBSERVER_DELAY_MILLIS: u64 = 10_000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentCaller {
    pub pid: i32,
    pub uid: u32,
    pub package_name: String,
    pub target_sdk: i32,
}

/// Narrow D03/Permission/Package facts. No AMS provider or process state is copied here.
pub trait ContentAccessAuthority: Send + Sync + 'static {
    /// ContentService.getSyncAdapterPackageAsUser uses FULL cross-user permission
    /// before clearing Binder identity; URI grants and non-FULL grants do not apply.
    fn enforce_sync_cross_user_full(&self, _pid: i32, _uid: u32, _user: i32)
        -> Result<(), ContentError> {
        Err(ContentError::Operation(
            "ContentService sync cross-user permission source unavailable".to_owned()))
    }
    fn resolve_incoming_user(
        &self,
        uri: &ContentUri,
        calling_pid: i32,
        calling_uid: u32,
        mode: u32,
        allow_non_full: bool,
        requested_user_id: i32,
    ) -> Result<i32, ContentError>;
    fn check_provider_access(
        &self,
        authority: &str,
        user_id: i32,
        calling_pid: i32,
        calling_uid: u32,
        target_sdk: i32,
    ) -> Result<Option<String>, ContentError>;
    fn provider_package_name(
        &self,
        authority: &str,
        user_id: i32,
    ) -> Result<Option<String>, ContentError>;
}

pub trait ContentObserverCallback: Send + Sync + 'static {
    /// Stable Binder-object identity. Multiple registrations of one Binder use the same ID.
    fn observer_id(&self) -> u64;
    /// Stable identity hash of this server-side Binder observer object. As with Object's
    /// identity hash, its numeric value is not an application contract; equality is still ID.
    fn observer_identity_hash(&self) -> i32 {
        let id = self.observer_id();
        (id ^ (id >> 32)) as i32
    }
    /// Binder transport is oneway. Its client-side transport chooses direct versus Handler post.
    fn on_change(
        &self,
        self_change: bool,
        uris: Vec<ContentUri>,
        flags: u32,
        user_id: i32,
    ) -> Result<(), ContentError>;
}

/// ObserverCollector's live AMI query and BackgroundThread.postDelayed edge. No process state
/// or second Handler queue is stored in ContentService.
pub trait ContentObserverDispatchAuthority: Send + Sync + 'static {
    fn uid_process_state(&self, uid: u32) -> Result<i32, ContentError>;
    fn post_delayed(
        &self,
        task: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>,
        delay_millis: u64,
    ) -> Result<(), ContentError>;
}

pub trait ObserverDeathRegistration: Send + 'static {
    /// Original dispatcher unlink after this entry has already been removed from its node.
    /// The entry retains the same Binder and recipient until this operation returns.
    fn unlink(&mut self) -> Result<(), ContentError>;
}

pub trait ContentObserverDeathAuthority: Send + Sync + 'static {
    fn link_to_death(
        &self,
        observer: Arc<dyn ContentObserverCallback>,
        callback: Arc<dyn Fn() -> Result<(), ContentError> + Send + Sync>,
    ) -> Result<Option<Box<dyn ObserverDeathRegistration>>, ContentError>;
}

pub trait ContentNotifyEffects: Send + Sync + 'static {
    fn sync_api_manager(&self) -> Result<Arc<dyn sync_lifecycle::ContentSyncManager>, ContentError> {
        Err(ContentError::Operation("Content Sync API owner is not attached".to_owned()))
    }
    fn sync_adapter_package_as_user(&self, _account_type: &str, _authority: &str,
        _calling_uid: u32, _user: i32) -> Result<Option<String>, ContentError> {
        Err(ContentError::Operation(
            "SyncManager adapter package query owner not attached".to_owned()))
    }
    #[cfg(target_os = "android")]
    fn add_status_change_listener(&self, _mask: i32, _uid: u32,
        _observer: Arc<dyn native_framework::native_sync_status_observer_contract::SyncStatusObserver>)
        -> Result<(), ContentError> {
        Err(ContentError::Operation("Sync status observer owner not attached".to_owned()))
    }
    #[cfg(target_os = "android")]
    fn remove_status_change_listener(&self, _identity: u64) -> Result<(), ContentError> {
        Err(ContentError::Operation("Sync status observer owner not attached".to_owned()))
    }
    /// ContentService.onBootPhase. At 550 this must construct the same manager used below,
    /// then deliver its phase callback; construction failure escapes the lifecycle caller.
    fn on_boot_phase(&self, phase: i32) -> Result<(), ContentError>;
    fn on_start_user(&self, user: i32) -> Result<(), ContentError>;
    fn on_unlock_user(&self, user: i32) -> Result<(), ContentError>;
    fn on_stop_user(&self, user: i32) -> Result<(), ContentError>;
    /// Original getSyncManager(), unconditionally after collector.dispatch, even with no URIs
    /// or no NOTIFY_SYNC_TO_NETWORK flag. Missing implementation cannot mean empty accounts.
    fn acquire_sync_manager(&self) -> Result<(), ContentError>;
    fn schedule_local_sync(
        &self,
        calling_user_id: i32,
        calling_uid: u32,
        calling_pid: i32,
        calling_package: &str,
        authority: &str,
    ) -> Result<(), ContentError>;
    fn diagnostic(&self, detail: &str);
}

/// Late binding for the original SyncManager. ContentService's cache is its constructor field,
/// not a separately attached owner. Registration never consults this slot.
#[derive(Default)]
pub struct ContentNotifyEffectsAttachment {
    effects: Mutex<Option<Arc<dyn ContentNotifyEffects>>>,
}

impl ContentNotifyEffectsAttachment {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn attach(&self, effects: Arc<dyn ContentNotifyEffects>) -> Result<(), ContentError> {
        let mut slot = lock_unpoisoned(&self.effects);
        if slot.is_some() {
            return Err(ContentError::Operation(
                "ContentService notify effects were attached more than once".to_owned(),
            ));
        }
        *slot = Some(effects);
        Ok(())
    }

    fn attached(&self) -> Result<Arc<dyn ContentNotifyEffects>, ContentError> {
        lock_unpoisoned(&self.effects).clone().ok_or_else(|| {
            ContentError::Operation(
                "ContentService.getSyncManager: original SyncManager owner is not implemented/attached".to_owned(),
            )
        })
    }
}

impl ContentNotifyEffects for ContentNotifyEffectsAttachment {
    fn sync_api_manager(&self) -> Result<Arc<dyn sync_lifecycle::ContentSyncManager>, ContentError> {
        self.attached()?.sync_api_manager()
    }
    fn sync_adapter_package_as_user(&self, account_type: &str, authority: &str,
        calling_uid: u32, user: i32) -> Result<Option<String>, ContentError> {
        self.attached()?.sync_adapter_package_as_user(
            account_type, authority, calling_uid, user)
    }
    #[cfg(target_os = "android")]
    fn add_status_change_listener(&self, mask: i32, uid: u32,
        observer: Arc<dyn native_framework::native_sync_status_observer_contract::SyncStatusObserver>)
        -> Result<(), ContentError> {
        self.attached()?.add_status_change_listener(mask, uid, observer)
    }
    #[cfg(target_os = "android")]
    fn remove_status_change_listener(&self, identity: u64) -> Result<(), ContentError> {
        self.attached()?.remove_status_change_listener(identity)
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), ContentError> {
        let effects = lock_unpoisoned(&self.effects).clone();
        match effects {
            Some(effects) => effects.on_boot_phase(phase),
            None if phase != 550 => Ok(()),
            None => self.attached()?.on_boot_phase(phase),
        }
    }
    fn on_start_user(&self, user: i32) -> Result<(), ContentError> {
        let effects = lock_unpoisoned(&self.effects).clone();
        if let Some(effects) = effects { effects.on_start_user(user)?; }
        Ok(())
    }
    fn on_unlock_user(&self, user: i32) -> Result<(), ContentError> {
        let effects = lock_unpoisoned(&self.effects).clone();
        if let Some(effects) = effects { effects.on_unlock_user(user)?; }
        Ok(())
    }
    fn on_stop_user(&self, user: i32) -> Result<(), ContentError> {
        let effects = lock_unpoisoned(&self.effects).clone();
        if let Some(effects) = effects { effects.on_stop_user(user)?; }
        Ok(())
    }
    fn acquire_sync_manager(&self) -> Result<(), ContentError> {
        self.attached()?.acquire_sync_manager()
    }
    fn schedule_local_sync(
        &self,
        calling_user_id: i32,
        calling_uid: u32,
        calling_pid: i32,
        calling_package: &str,
        authority: &str,
    ) -> Result<(), ContentError> {
        self.attached()?.schedule_local_sync(
            calling_user_id,
            calling_uid,
            calling_pid,
            calling_package,
            authority,
        )
    }


    fn diagnostic(&self, detail: &str) {
        match self.attached() {
            Ok(effects) => effects.diagnostic(detail),
            Err(error) => log::error!("ContentService diagnostic unavailable: {detail}: {error}"),
        }
    }
}

struct ObserverEntry {
    observer: Arc<dyn ContentObserverCallback>,
    uid: u32,
    /// Registration provenance for API-34 observer diagnostics; never a permission identity.
    pid: i32,
    notify_for_descendants: bool,
    user_id: i32,
    death: Option<Box<dyn ObserverDeathRegistration>>,
}

/// Required source identity for one API-34 URI-tree notification walk.
///
/// A missing source observer is meaningful: `notifyChange` permits a null observer and therefore
/// no registration can be marked as a self change.
#[derive(Clone, Copy)]
enum ObserverNotificationSource {
    None,
    Observer(u64),
}

impl ObserverNotificationSource {
    fn is_self_change(self, observer_id: u64) -> bool {
        matches!(self, Self::Observer(source_id) if source_id == observer_id)
    }
}

/// Required facts for one API-34 URI-tree notification walk.
struct ObserverCollectionInput<'uri, 'segments> {
    uri: &'uri ContentUri,
    segments: &'segments [&'uri str],
    source: ObserverNotificationSource,
    source_wants_self: bool,
    flags: u32,
    target_user_id: i32,
}

#[derive(Default)]
struct ObserverNode {
    name: String,
    children: Vec<Arc<Mutex<ObserverNode>>>,
    observers: Vec<ObserverEntry>,
}

impl ObserverNode {
    fn root() -> Self {
        Self::default()
    }

    fn leaf(root: &Arc<Mutex<Self>>, segments: &[&str]) -> Arc<Mutex<Self>> {
        let mut node = root.clone();
        for segment in segments {
            let next = {
                let mut fields = lock_unpoisoned(&node);
                if let Some(child) = fields.children.iter()
                    .find(|child| lock_unpoisoned(child).name == *segment) {
                    child.clone()
                } else {
                    let child = Arc::new(Mutex::new(Self {
                        name: (*segment).to_owned(),
                        children: Vec::new(), observers: Vec::new(),
                    }));
                    fields.children.push(child.clone());
                    child
                }
            };
            node = next;
        }
        node
    }

    /// Mirrors API-34: recurse all nodes, remove the first matching entry at each node, prune.
    fn remove(node: &Arc<Mutex<Self>>, observer_id: u64) -> Result<bool, ContentError> {
        let mut index = 0;
        loop {
            let child = lock_unpoisoned(node).children.get(index).cloned();
            let Some(child) = child else { break; };
            if Self::remove(&child, observer_id)? {
                lock_unpoisoned(node).children.remove(index);
            } else {
                index += 1;
            }
        }
        let removed = {
            let mut fields = lock_unpoisoned(node);
            let index = fields.observers.iter()
                .position(|entry| entry.observer.observer_id() == observer_id);
            index.map(|index| fields.observers.remove(index))
        };
        if let Some(mut entry) = removed {
            // Root's original reentrant monitor remains held, but no Rust node borrow can
            // cross the Runtime unlink callback. A failure leaves this entry removed.
            if let Some(death) = &mut entry.death { death.unlink()?; }
        }
        let fields = lock_unpoisoned(node);
        Ok(fields.children.is_empty() && fields.observers.is_empty())
    }

    fn collect(
        &self,
        input: &ObserverCollectionInput<'_, '_>,
        index: usize,
        collector: &mut ObserverCollector,
    ) {
        let leaf = index >= input.segments.len();
        self.collect_here(input, leaf, collector);
        let segment = (!leaf).then(|| input.segments[index]);
        for child in &self.children {
            let child = lock_unpoisoned(child);
            if segment.map_or(true, |segment| child.name == segment) {
                child.collect(input, index + 1, collector);
                if segment.is_some() {
                    break;
                }
            }
        }
    }

    fn collect_here(
        &self,
        input: &ObserverCollectionInput<'_, '_>,
        leaf: bool,
        collector: &mut ObserverCollector,
    ) {
        for entry in &self.observers {
            let self_change = input.source.is_self_change(entry.observer.observer_id());
            if self_change && !input.source_wants_self {
                continue;
            }
            if input.target_user_id != USER_ALL
                && entry.user_id != USER_ALL
                && input.target_user_id != entry.user_id
            {
                continue;
            }
            if leaf {
                if input.flags & NOTIFY_SKIP_NOTIFY_FOR_DESCENDANTS != 0
                    && entry.notify_for_descendants
                {
                    continue;
                }
            } else if !entry.notify_for_descendants {
                continue;
            }
            collector.collect(
                entry,
                self_change,
                input.uri.clone(),
                input.flags,
                input.target_user_id,
            );
        }
    }
}

struct CollectedChange {
    observer: Arc<dyn ContentObserverCallback>,
    uid: u32,
    // API-34 collection groups by observer/uid, not PID. Retain first-registration provenance
    // without inventing a logging/catch boundary for an unchecked observer failure.
    _registration_pid: i32,
    self_change: bool,
    flags: u32,
    user_id: i32,
    uris: Vec<ContentUri>,
}

#[derive(Default)]
struct ObserverCollector(Vec<CollectedChange>);

impl ObserverCollector {
    fn collect(
        &mut self,
        entry: &ObserverEntry,
        self_change: bool,
        uri: ContentUri,
        flags: u32,
        user_id: i32,
    ) {
        if let Some(change) = self.0.iter_mut().find(|change| {
            change.observer.observer_id() == entry.observer.observer_id()
                && change.uid == entry.uid
                && change.self_change == self_change
                && change.flags == flags
                && change.user_id == user_id
        }) {
            change.uris.push(uri);
        } else {
            let change = CollectedChange {
                observer: entry.observer.clone(),
                uid: entry.uid,
                _registration_pid: entry.pid,
                self_change,
                flags,
                user_id,
                uris: vec![uri],
            };
            // ArrayMap stores signed Objects.hash(Key...) order and appends within collisions.
            let hash = change.key_hash();
            let index = self.0.iter().position(|old| old.key_hash() > hash)
                .unwrap_or(self.0.len());
            self.0.insert(index, change);
        }
    }
}

impl CollectedChange {
    fn key_hash(&self) -> i32 {
        [self.observer.observer_identity_hash(), self.uid as i32,
            if self.self_change { 1231 } else { 1237 }, self.flags as i32, self.user_id]
            .into_iter().fold(1i32, |hash, value| hash.wrapping_mul(31).wrapping_add(value))
    }

    fn deliver(self) -> Result<(), ContentError> {
        match self.observer.on_change(self.self_change, self.uris, self.flags, self.user_id) {
            // Original Runnable catches only RemoteException, on whichever thread executes it.
            Err(ContentError::RemoteObserver(_)) => Ok(()),
            result => result,
        }
    }
}

struct CachedContent {
    key: (String, Option<ContentUri>),
    // Retains the original Bundle's lazy Parcel, Binder and descriptor lifetimes. Notification
    // never reads the value. Cache get/put Binder consumers remain a separate unclosed path.
    _value: native_framework::native_bundle::Bundle,
}

type ProviderCache = Vec<(Option<String>, Vec<CachedContent>)>;

/// The original mCache constructor field. No dummy cache effect or mirror is hosted elsewhere.
#[derive(Default)]
struct ContentCache {
    users: Vec<(i32, ProviderCache)>,
}

impl ContentCache {
    fn invalidate(&mut self, user_id: i32, package: Option<&str>, uri: Option<&ContentUri>) {
        let Some((_, user)) = self.users.iter_mut().find(|(id, _)| *id == user_id) else { return };
        let Some((_, cache)) = user.iter_mut().find(|(name, _)| name.as_deref() == package) else { return };
        if let Some(uri) = uri {
            cache.retain(|entry| !entry.key.1.as_ref()
                .map_or(false, |key| key.encoded().starts_with(uri.encoded())));
        } else {
            cache.clear();
        }
    }
}

struct Inner {
    access: Arc<dyn ContentAccessAuthority>,
    death: Arc<dyn ContentObserverDeathAuthority>,
    effects: Arc<dyn ContentNotifyEffects>,
    observer_dispatch: Arc<dyn ContentObserverDispatchAuthority>,
    root: Arc<Mutex<ObserverNode>>,
    root_monitor: Monitor,
    cache: Mutex<ContentCache>,
    sync_access: Mutex<Option<Arc<dyn ContentSyncApiAccess>>>,
}

/// Live permission/Compat decisions and the AccountManagerInternal captured at the original
/// ContentService constructor tail. No Account, Package or UID policy state is copied here.
pub trait ContentSyncApiAccess: Send + Sync + 'static {
    fn enforce_permission(&self, permission: &'static str, message: &str)
        -> Result<(), CallbackFailure>;
    fn compat_change_enabled(&self, change: i64, uid: u32) -> Result<bool, CallbackFailure>;
    fn has_account_access(&self, account: &native_framework::native_account_framework_values::Account,
        uid: u32) -> Result<bool, CallbackFailure>;
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone)]
pub struct NativeContentService {
    inner: Arc<Inner>,
}

impl NativeContentService {
    /// Original ContentService.getSyncAdapterPackagesForAuthorityAsUser; the permission
    /// provider captures this same service and invokes the lazy manager only when queried.
    pub fn get_sync_adapter_packages_for_authority_as_user(&self, authority: &str, user: i32)
        -> Result<Vec<String>, ContentError> {
        let uid = native_framework::native_binder_process::calling_uid();
        if (uid / 100_000) as i32 != user {
            self.sync_api_access()?.enforce_permission("android.permission.INTERACT_ACROSS_USERS_FULL",
                &format!("no permission to read sync settings for user {user}"))
                .map_err(ContentError::Original)?;
        }
        let _identity = BinderCallingIdentity::clear();
        self.inner.effects.sync_api_manager()?.sync_adapter_packages_for_authority(authority, uid, user)
    }
    pub fn attach_sync_api_access(&self, access: Arc<dyn ContentSyncApiAccess>) -> Result<(), ContentError> {
        let mut slot = lock_unpoisoned(&self.inner.sync_access);
        if slot.is_some() { return Err(ContentError::Operation("Content sync access already attached".to_owned())); }
        *slot = Some(access); Ok(())
    }
    fn sync_api_access(&self) -> Result<Arc<dyn ContentSyncApiAccess>, ContentError> {
        lock_unpoisoned(&self.inner.sync_access).clone().ok_or_else(||
            ContentError::Operation("Original Content constructor sync access is not attached".to_owned()))
    }
    fn sync_permission(&self, write: bool) -> Result<(), ContentError> {
        self.sync_api_access()?.enforce_permission(if write {
            "android.permission.WRITE_SYNC_SETTINGS"
        } else { "android.permission.READ_SYNC_SETTINGS" }, if write {
            "no permission to write the sync settings"
        } else { "no permission to read the sync settings" }).map_err(ContentError::Original)
    }
    fn sync_cross_user(&self, caller: &ContentCaller, user: i32, message: &str)
        -> Result<(), ContentError> {
        if (caller.uid / 100_000) as i32 != user {
            self.sync_api_access()?.enforce_permission(
                "android.permission.INTERACT_ACROSS_USERS_FULL", message)
                .map_err(ContentError::Original)?;
        }
        Ok(())
    }
    fn sync_account_access(&self, caller: &ContentCaller,
        account: Option<&native_framework::native_account_framework_values::Account>)
        -> Result<bool, ContentError> {
        let Some(account) = account else { return Ok(true); };
        let access = self.sync_api_access()?;
        if !access.compat_change_enabled(201794303, caller.uid).map_err(ContentError::Original)? {
            return Ok(true);
        }
        let _identity = BinderCallingIdentity::clear();
        access.has_account_access(account, caller.uid).map_err(ContentError::Original)
    }
    fn sync_authority_access(&self, caller: &ContentCaller, authority: Option<&str>, user: i32)
        -> Result<bool, ContentError> {
        let Some(authority) = authority.filter(|authority| !authority.is_empty()) else { return Ok(true); };
        if !self.sync_api_access()?.compat_change_enabled(207133734, caller.uid)
            .map_err(ContentError::Original)? { return Ok(true); }
        self.sync_cross_user(caller, user, &format!("no permission to read sync settings for user {user}"))?;
        let _identity = BinderCallingIdentity::clear();
        Ok(!self.inner.effects.sync_api_manager()?.sync_adapter_packages_for_authority(
            authority, caller.uid, user)?.is_empty())
    }
    #[cfg(target_os = "android")]
    fn sync_invalid(message: &str) -> ContentError {
        ContentError::Original(native_throwable_sdk::illegal_argument_message(Some(
            &message.to_utf16_vec())))
    }
    #[cfg(target_os = "android")]
    fn sync_validate_virtual(&self, caller: &ContentCaller,
        extras: Option<&native_framework::native_bundle::Bundle>) -> Result<(), ContentError> {
        let extras = extras.ok_or_else(|| ContentError::Original(native_throwable_sdk::null_pointer_failure()))?;
        if extras.sync_contains_key("v_exemption").map_err(|error|
            ContentError::Original(native_binder_failure_sdk::status_to_callback_failure(
                binder::Status::from(error))))? && !matches!(caller.uid, 0 | 1000 | 2000) {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::MAIN,
                "ContentService", "Invalid extras specified. requestsync -f/-F needs to run on 'adb shell'");
            return Err(ContentError::Original(native_throwable_sdk::security_message(Some(
                &"Invalid extras specified.".to_utf16_vec()))));
        }
        Ok(())
    }
    #[cfg(target_os = "android")]
    fn sync_exemption(&self, caller: &ContentCaller,
        extras: Option<&native_framework::native_bundle::Bundle>) -> Result<i32, ContentError> {
        if let Some(extras) = extras {
            let exemption = extras.sync_get_int("v_exemption", -1).map_err(|error| match error {
                native_framework::native_bundle::SyncIntReadError::Parcel(error) =>
                    ContentError::Original(native_binder_failure_sdk::status_to_callback_failure(
                        binder::Status::from(error))),
                native_framework::native_bundle::SyncIntReadError::Output(error) =>
                    ContentError::Original(CallbackFailure::new(error)),
            })?;
            extras.sync_remove("v_exemption").map_err(|error|
                ContentError::Original(native_binder_failure_sdk::status_to_callback_failure(
                    binder::Status::from(error))))?;
            if exemption != -1 { return Ok(exemption); }
        }
        Ok(sync_exemption::for_caller(caller.uid as i32))
    }
    #[cfg(target_os = "android")]
    fn clamp_sync_period(period: i64) -> i64 {
        const MIN_PERIOD_SECONDS: i64 = 15 * 60;
        if period < MIN_PERIOD_SECONDS {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "ContentService", &format!("Requested poll frequency of {period} seconds being rounded up to {MIN_PERIOD_SECONDS}s."));
            MIN_PERIOD_SECONDS
        } else { period }
    }
    /// Original requestSync ingress, with validation before capturing access decisions.
    #[cfg(target_os = "android")]
    pub fn request_sync(&self, caller: &ContentCaller,
        account: Option<native_framework::native_account_framework_values::Account>, authority: Option<String>,
        extras: Option<native_framework::native_bundle::Bundle>, calling_package: Option<String>)
        -> Result<(), ContentError> {
        native_framework::native_content_runtime::sync_types::validate_sync_extras(extras.as_ref())
            .map_err(ContentError::Original)?;
        let user = (caller.uid / 100_000) as i32;
        if !self.sync_account_access(caller, account.as_ref())?
            || !self.sync_authority_access(caller, authority.as_deref(), user)? { return Ok(()); }
        self.sync_validate_virtual(caller, extras.as_ref())?;
        let exemption = self.sync_exemption(caller, extras.as_ref())?;
        let _identity = BinderCallingIdentity::clear();
        self.inner.effects.sync_api_manager()?.schedule_sync(sync_lifecycle::ContentSyncRequest {
            target: sync_lifecycle::ContentSyncTarget { account, authority, user }, extras,
            reason: caller.uid as i32, target_sync_state: -2, exemption,
            calling_uid: caller.uid as i32, calling_pid: caller.pid, calling_package })
    }
    #[cfg(target_os = "android")]
    pub fn sync_as_user(&self, caller: &ContentCaller,
        request: native_framework::native_content_runtime::sync_types::SyncRequest, user: i32,
        calling_package: Option<String>) -> Result<(), ContentError> {
        self.sync_cross_user(caller, user, &format!("no permission to request sync as user: {user}"))?;
        if !self.sync_account_access(caller, request.account.as_ref())?
            || !self.sync_authority_access(caller, request.authority.as_deref(), user)? { return Ok(()); }
        self.sync_validate_virtual(caller, request.extras.as_ref())?;
        let exemption = self.sync_exemption(caller, request.extras.as_ref())?;
        let _identity = BinderCallingIdentity::clear();
        let target = sync_lifecycle::ContentSyncTarget { account: request.account, authority: request.authority, user };
        if request.is_periodic {
            // The original permission check deliberately occurs after clearCallingIdentity.
            self.sync_permission(true)?;
            self.inner.effects.sync_api_manager()?.update_or_add_periodic_sync(target,
                Self::clamp_sync_period(request.run_time_seconds), request.flex_time_seconds, request.extras)
        } else {
            self.inner.effects.sync_api_manager()?.schedule_sync(sync_lifecycle::ContentSyncRequest {
                target, extras: request.extras, reason: caller.uid as i32, target_sync_state: -2,
                exemption, calling_uid: caller.uid as i32, calling_pid: caller.pid, calling_package })
        }
    }
    #[cfg(target_os = "android")]
    pub fn cancel_sync_as_user(&self, caller: &ContentCaller, target: sync_lifecycle::ContentSyncTarget)
        -> Result<(), ContentError> {
        if target.authority.as_deref() == Some("") { return Err(Self::sync_invalid("Authority must be non-empty")); }
        self.sync_cross_user(caller, target.user, &format!("no permission to modify the sync settings for user {}", target.user))?;
        let _identity = BinderCallingIdentity::clear();
        let manager = self.inner.effects.sync_api_manager()?;
        manager.clear_scheduled_sync_operations(target.clone())?;
        manager.cancel_active_sync(target, None, "API")
    }
    #[cfg(target_os = "android")]
    pub fn cancel_sync_request(&self, caller: &ContentCaller,
        request: native_framework::native_content_runtime::sync_types::SyncRequest) -> Result<(), ContentError> {
        if request.is_periodic { self.sync_permission(true)?; }
        let extras = request.extras.as_ref().ok_or_else(||
            ContentError::Original(native_throwable_sdk::null_pointer_failure()))?.shallow_copy()
            .map_err(|error| ContentError::Original(native_binder_failure_sdk::status_to_callback_failure(
                binder::Status::from(error))))?;
        self.sync_validate_virtual(caller, Some(&extras))?;
        let _identity = BinderCallingIdentity::clear();
        let target = sync_lifecycle::ContentSyncTarget { account: request.account,
            authority: request.authority, user: (caller.uid / 100_000) as i32 };
        let manager = self.inner.effects.sync_api_manager()?;
        if request.is_periodic { manager.remove_periodic_sync(target.clone(), Some(extras.clone()),
            &format!("cancelRequest() by uid={}", caller.uid))?; }
        manager.cancel_scheduled_sync_operation(target.clone(), extras.clone())?;
        manager.cancel_active_sync(target, Some(extras), "API")
    }
    #[cfg(target_os = "android")]
    pub fn get_sync_automatically(&self, caller: &ContentCaller, target: sync_lifecycle::ContentSyncTarget)
        -> Result<bool, ContentError> {
        self.sync_cross_user(caller, target.user, &format!("no permission to read the sync settings for user {}", target.user))?;
        self.sync_permission(false)?;
        if !self.sync_account_access(caller, target.account.as_ref())?
            || !self.sync_authority_access(caller, target.authority.as_deref(), target.user)? { return Ok(false); }
        let _identity = BinderCallingIdentity::clear();
        self.inner.effects.sync_api_manager()?.get_sync_automatically(target)
    }
    #[cfg(target_os = "android")]
    pub fn set_sync_automatically(&self, caller: &ContentCaller, target: sync_lifecycle::ContentSyncTarget,
        enabled: bool) -> Result<(), ContentError> {
        if target.authority.as_ref().map_or(true, String::is_empty) { return Err(Self::sync_invalid("Authority must be non-empty")); }
        self.sync_permission(true)?;
        self.sync_cross_user(caller, target.user, &format!("no permission to modify the sync settings for user {}", target.user))?;
        if !self.sync_account_access(caller, target.account.as_ref())?
            || !self.sync_authority_access(caller, target.authority.as_deref(), target.user)? { return Ok(()); }
        let exemption = self.sync_exemption(caller, None)?;
        let _identity = BinderCallingIdentity::clear();
        self.inner.effects.sync_api_manager()?.set_sync_automatically(target, enabled, exemption,
            caller.uid as i32, caller.pid)
    }
    #[cfg(target_os = "android")]
    pub fn get_is_syncable(&self, caller: &ContentCaller, target: sync_lifecycle::ContentSyncTarget)
        -> Result<i32, ContentError> {
        self.sync_cross_user(caller, target.user, &format!("no permission to read the sync settings for user {}", target.user))?;
        self.sync_permission(false)?;
        if !self.sync_account_access(caller, target.account.as_ref())?
            || !self.sync_authority_access(caller, target.authority.as_deref(), target.user)? { return Ok(0); }
        let _identity = BinderCallingIdentity::clear();
        self.inner.effects.sync_api_manager()?.get_is_syncable(target)
    }
    #[cfg(target_os = "android")]
    pub fn set_is_syncable(&self, caller: &ContentCaller, target: sync_lifecycle::ContentSyncTarget,
        syncable: i32) -> Result<(), ContentError> {
        if target.authority.as_ref().map_or(true, String::is_empty) { return Err(Self::sync_invalid("Authority must not be empty")); }
        self.sync_cross_user(caller, target.user, &format!("no permission to set the sync settings for user {}", target.user))?;
        self.sync_permission(true)?;
        let syncable = syncable.signum();
        if !self.sync_account_access(caller, target.account.as_ref())?
            || !self.sync_authority_access(caller, target.authority.as_deref(), target.user)? { return Ok(()); }
        let _identity = BinderCallingIdentity::clear();
        self.inner.effects.sync_api_manager()?.set_is_syncable(target, syncable, caller.uid as i32, caller.pid)
    }
    #[cfg(target_os = "android")]
    pub fn periodic_sync(&self, caller: &ContentCaller, target: sync_lifecycle::ContentSyncTarget,
        extras: Option<native_framework::native_bundle::Bundle>, period: Option<i64>) -> Result<(), ContentError> {
        if target.account.is_none() { return Err(Self::sync_invalid("Account must not be null")); }
        if target.authority.as_ref().map_or(true, String::is_empty) {
            return Err(Self::sync_invalid(if period.is_some() { "Authority must not be empty." } else { "Authority must not be empty" }));
        }
        self.sync_permission(true)?;
        if !self.sync_account_access(caller, target.account.as_ref())?
            || !self.sync_authority_access(caller, target.authority.as_deref(), target.user)? { return Ok(()); }
        self.sync_validate_virtual(caller, extras.as_ref())?;
        if let Some(period) = period {
            let period = Self::clamp_sync_period(period);
            let flex = if period < 5 { 0 } else { ((period.min(86400) as f64) * 0.04) as i64 };
            let _identity = BinderCallingIdentity::clear();
            self.inner.effects.sync_api_manager()?.update_or_add_periodic_sync(target, period, flex, extras)
        } else {
            let _identity = BinderCallingIdentity::clear();
            self.inner.effects.sync_api_manager()?.remove_periodic_sync(target, extras,
                &format!("removePeriodicSync() by uid={}", caller.uid))
        }
    }
    #[cfg(target_os = "android")]
    pub fn get_periodic_syncs(&self, caller: &ContentCaller, target: sync_lifecycle::ContentSyncTarget)
        -> Result<Vec<native_framework::native_content_runtime::sync_types::SyncRequest>, ContentError> {
        if target.account.is_none() { return Err(Self::sync_invalid("Account must not be null")); }
        if target.authority.as_ref().map_or(true, String::is_empty) { return Err(Self::sync_invalid("Authority must not be empty")); }
        self.sync_permission(false)?;
        if !self.sync_account_access(caller, target.account.as_ref())?
            || !self.sync_authority_access(caller, target.authority.as_deref(), target.user)? { return Ok(Vec::new()); }
        let _identity = BinderCallingIdentity::clear();
        self.inner.effects.sync_api_manager()?.periodic_syncs(target)
    }
    /// Original ContentService.getSyncAdapterPackageAsUser Binder method.
    pub fn get_sync_adapter_package_as_user(&self, caller: &ContentCaller,
        account_type: &str, authority: &str, user: i32)
        -> Result<Option<String>, ContentError> {
        self.inner.access.enforce_sync_cross_user_full(caller.pid, caller.uid, user)?;
        let calling_uid = caller.uid;
        let _identity = BinderCallingIdentity::clear();
        self.inner.effects.sync_adapter_package_as_user(
            account_type, authority, calling_uid, user)
    }
    /// ContentService.addStatusChangeListener captures calling UID before its
    /// clearCallingIdentity/finally restore boundary. A null callback is ignored.
    #[cfg(target_os = "android")]
    pub fn add_status_change_listener(&self, caller: &ContentCaller, mask: i32,
        observer: Option<Arc<dyn native_framework::native_sync_status_observer_contract::SyncStatusObserver>>)
        -> Result<(), ContentError> {
        let _identity = BinderCallingIdentity::clear();
        if let Some(observer) = observer {
            self.inner.effects.add_status_change_listener(mask, caller.uid, observer)?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub fn remove_status_change_listener(&self,
        observer: Option<Arc<dyn native_framework::native_sync_status_observer_contract::SyncStatusObserver>>)
        -> Result<(), ContentError> {
        let _identity = BinderCallingIdentity::clear();
        if let Some(observer) = observer {
            self.inner.effects.remove_status_change_listener(observer.identity())?;
        }
        Ok(())
    }
    pub fn on_boot_phase(&self, phase: i32) -> Result<(), ContentError> {
        self.inner.effects.on_boot_phase(phase)
    }

    pub fn on_start_user(&self, user: i32) -> Result<(), ContentError> {
        self.inner.effects.on_start_user(user)
    }

    pub fn on_unlock_user(&self, user: i32) -> Result<(), ContentError> {
        self.inner.effects.on_unlock_user(user)
    }

    pub fn on_stop_user(&self, user: i32) -> Result<(), ContentError> {
        self.inner.effects.on_stop_user(user)
    }

    /// Lifecycle.onUserStopped owns this separate cache cleanup, after onUserStopping's
    /// SyncManager callback. Neither callback constructs SyncManager.
    pub fn on_user_stopped(&self, user: i32) {
        lock_unpoisoned(&self.inner.cache).users.retain(|(id, _)| *id != user);
    }

    pub fn new(
        access: Arc<dyn ContentAccessAuthority>,
        death: Arc<dyn ContentObserverDeathAuthority>,
        effects: Arc<dyn ContentNotifyEffects>,
        observer_dispatch: Arc<dyn ContentObserverDispatchAuthority>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                access,
                death,
                effects,
                observer_dispatch,
                root: Arc::new(Mutex::new(ObserverNode::root())),
                root_monitor: Monitor::new(),
                cache: Mutex::new(ContentCache::default()),
                sync_access: Mutex::new(None),
            }),
        }
    }

    pub fn register_content_observer(
        &self,
        caller: &ContentCaller,
        uri: &ContentUri,
        notify_for_descendants: bool,
        observer: Arc<dyn ContentObserverCallback>,
        requested_user_id: i32,
    ) -> Result<bool, ContentError> {
        let uri = uri.without_user_id()?;
        let user_id = self.inner.access.resolve_incoming_user(
            &uri,
            caller.pid,
            caller.uid,
            MODE_READ,
            true,
            requested_user_id,
        )?;
        if let Some(message) = self.inner.access.check_provider_access(
            uri.authority(),
            user_id,
            caller.pid,
            caller.uid,
            caller.target_sdk,
        )? {
            if caller.target_sdk >= FIRST_APPLICATION_TARGET_SDK_REQUIRING_PROVIDER {
                // This is the original ContentService SecurityException throw point,
                // not a Native-only diagnostic acquiring a Throwable class in the codec.
                #[cfg(target_os = "android")]
                return Err(ContentError::Original(native_throwable_sdk::security_message(Some(
                    &message.to_utf16_vec()))));
                #[cfg(not(target_os = "android"))]
                return Err(ContentError::PermissionDenied(message));
            }
            if !message.starts_with("Failed to find provider") {
                native_framework::native_log_output::warning_record(
                    native_framework::native_log_output::MAIN, "ContentService",
                    &format!("Ignoring content changes for {} from {}: {}",
                        uri.encoded(), caller.uid, message));
                return Ok(false);
            }
        }
        let observer_id = observer.observer_id();
        if observer_id == 0 {
            return Err(ContentError::Operation(
                "observer Binder identity must be nonzero".to_owned(),
            ));
        }
        // Preserve synchronized(mRootNode) across linkToDeath, allowing its original
        // same-thread death callback to re-enter. Do not hold the Rust field borrow there.
        let _monitor = self.inner.root_monitor.enter();
        let segments = uri.observer_segments().collect::<Vec<_>>();
        // AOSP creates ancestor nodes before constructing the leaf's ObserverEntry.
        let leaf = ObserverNode::leaf(&self.inner.root, &segments);
        let weak_leaf = Arc::downgrade(&leaf);
        let weak = Arc::downgrade(&self.inner);
        let callback: Arc<dyn Fn() -> Result<(), ContentError> + Send + Sync> = Arc::new(move || {
            if let (Some(inner), Some(leaf)) = (Weak::upgrade(&weak), Weak::upgrade(&weak_leaf)) {
                let _monitor = inner.root_monitor.enter();
                // ObserverEntry.binderDied uses its outer leaf node, not the root node.
                ObserverNode::remove(&leaf, observer_id)?;
            }
            Ok(())
        });
        let death = self.inner.death.link_to_death(
            observer.clone(),
            callback.clone(),
        )?;
        // The original constructor calls binderDied on an already-dead target and still
        // appends the newly constructed entry. It is not a failed provider registration.
        if death.is_none() { callback()?; }
        lock_unpoisoned(&leaf).observers.push(ObserverEntry {
                observer,
                uid: caller.uid,
                pid: caller.pid,
                notify_for_descendants,
                user_id,
                death,
            });
        Ok(true)
    }

    pub fn unregister_content_observer(&self, observer_id: u64) -> Result<(), ContentError> {
        if observer_id == 0 {
            return Err(ContentError::Operation(
                "observer Binder identity must be nonzero".to_owned(),
            ));
        }
        let _monitor = self.inner.root_monitor.enter();
        ObserverNode::remove(&self.inner.root, observer_id)?;
        Ok(())
    }

    pub fn notify_change(
        &self,
        caller: &ContentCaller,
        uris: &[ContentUri],
        source_observer_id: Option<u64>,
        source_wants_self: bool,
        flags: u32,
        requested_user_id: i32,
    ) -> Result<(), ContentError> {
        let source = match source_observer_id {
            Some(observer_id) => ObserverNotificationSource::Observer(observer_id),
            None => ObserverNotificationSource::None,
        };
        let mut collector = ObserverCollector::default();
        let mut validated = Vec::<(String, i32, Option<String>)>::new();
        for original in uris {
            let uri = original.clone();
            let user_id = self.inner.access.resolve_incoming_user(
                &uri,
                caller.pid,
                caller.uid,
                MODE_WRITE,
                true,
                requested_user_id,
            )?;
            let index = validated.iter().position(|(authority, existing_user, _)| {
                authority == uri.authority() && *existing_user == user_id
            });
            if index.is_none() {
                let message = self.inner.access.check_provider_access(
                    uri.authority(),
                    user_id,
                    caller.pid,
                    caller.uid,
                    caller.target_sdk,
                )?;
                if let Some(message) = message {
                    if caller.target_sdk >= FIRST_APPLICATION_TARGET_SDK_REQUIRING_PROVIDER {
                        return Err(ContentError::PermissionDenied(message));
                    }
                    if !message.starts_with("Failed to find provider") {
                        log::warn!(target: "ContentService", "Ignoring notify for {} from {}: {}",
                            uri.encoded(), caller.uid, message);
                        continue;
                    }
                }
                let package = self.inner.access.provider_package_name(uri.authority(), user_id)?;
                // Pair<String,Integer>.hashCode is firstHash XOR secondHash; ArrayMap keeps
                // signed hash order, including insertion order among colliding providers.
                let hash = string_hash(uri.authority()) ^ user_id;
                let index = validated.iter().position(|(authority, user, _)|
                    (string_hash(authority) ^ *user) > hash).unwrap_or(validated.len());
                validated.insert(index, (uri.authority().to_owned(), user_id, package));
            }
            let segments = uri.observer_segments().collect::<Vec<_>>();
            let input = ObserverCollectionInput {
                uri: &uri,
                segments: &segments,
                source,
                source_wants_self,
                flags,
                target_user_id: user_id,
            };
            {
                let _monitor = self.inner.root_monitor.enter();
                lock_unpoisoned(&self.inner.root).collect(&input, 0, &mut collector);
            }
        }

        // API-34 holds no observer-tree lock and clears the inbound identity while dispatching.
        let _identity = BinderCallingIdentity::clear();
        for change in collector.0 {
            // AMI is consulted even if NOTIFY_NO_DELAY is set, just as ObserverCollector.dispatch.
            let proc_state = self.inner.observer_dispatch.uid_process_state(change.uid)?;
            if proc_state <= PROCESS_STATE_IMPORTANT_FOREGROUND || change.flags & NOTIFY_NO_DELAY != 0 {
                change.deliver()?;
            } else {
                self.inner.observer_dispatch.post_delayed(
                    Box::new(move || change.deliver().map_err(ContentError::into_callback_failure)),
                    BACKGROUND_OBSERVER_DELAY_MILLIS,
                )?;
            }
        }
        self.inner.effects.acquire_sync_manager()?;
        let calling_user_id = (caller.uid / 100_000) as i32;
        for (authority, user_id, provider_package) in validated {
            if flags & NOTIFY_SYNC_TO_NETWORK != 0 {
                self.inner.effects.schedule_local_sync(
                    calling_user_id,
                    caller.uid,
                    caller.pid,
                    &caller.package_name,
                    &authority,
                )?;
            }
            // AOSP holds mCache for this provider's complete original URI array, not only the
            // URIs routed to this resolved user and not a separately locked effect per URI.
            let mut cache = lock_unpoisoned(&self.inner.cache);
            for uri in uris {
                if uri.authority() == authority {
                    cache.invalidate(user_id, provider_package.as_deref(), Some(uri));
                }
            }
        }
        Ok(())
    }

    pub fn observer_count(&self) -> usize {
        fn count(node: &ObserverNode) -> usize {
            node.observers.len() + node.children.iter()
                .map(|child| count(&lock_unpoisoned(child))).sum::<usize>()
        }
        let _monitor = self.inner.root_monitor.enter();
        count(&lock_unpoisoned(&self.inner.root))
    }

    /// Original package receiver invalidation on this service's mCache monitor. Receiver
    /// registration/lifecycle beyond the current notification consumer is not implied here.
    pub fn invalidate_provider_package(&self, user_id: i32, provider_package: Option<&str>) {
        lock_unpoisoned(&self.inner.cache).invalidate(user_id, provider_package, None);
    }

    /// Original locale receiver clears the same constructor-owned mCache.
    pub fn invalidate_for_locale_change(&self) {
        lock_unpoisoned(&self.inner.cache).users.clear();
    }
}

fn string_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Access;

    impl ContentAccessAuthority for Access {
        fn resolve_incoming_user(
            &self,
            _uri: &ContentUri,
            _calling_pid: i32,
            _calling_uid: u32,
            _mode: u32,
            _allow_non_full: bool,
            requested_user_id: i32,
        ) -> Result<i32, ContentError> {
            Ok(requested_user_id)
        }

        fn check_provider_access(
            &self,
            _authority: &str,
            _user_id: i32,
            _calling_pid: i32,
            _calling_uid: u32,
            _target_sdk: i32,
        ) -> Result<Option<String>, ContentError> {
            Ok(None)
        }

        fn provider_package_name(
            &self,
            _authority: &str,
            _user_id: i32,
        ) -> Result<Option<String>, ContentError> {
            Ok(Some("com.android.providers.settings".to_owned()))
        }
    }

    struct DeathToken;
    impl ObserverDeathRegistration for DeathToken {
        fn unlink(&mut self) -> Result<(), ContentError> { Ok(()) }
    }
    struct Death;

    impl ContentObserverDeathAuthority for Death {
        fn link_to_death(
            &self,
            _observer: Arc<dyn ContentObserverCallback>,
            _callback: Arc<dyn Fn() -> Result<(), ContentError> + Send + Sync>,
        ) -> Result<Option<Box<dyn ObserverDeathRegistration>>, ContentError> {
            Ok(Some(Box::new(DeathToken)))
        }
    }

    #[derive(Default)]
    struct Effects(Mutex<Vec<String>>);

    impl ContentNotifyEffects for Effects {
        fn on_start_user(&self, _: i32) -> Result<(), ContentError> { Ok(()) }
        fn on_unlock_user(&self, _: i32) -> Result<(), ContentError> { Ok(()) }
        fn on_stop_user(&self, _: i32) -> Result<(), ContentError> { Ok(()) }
        fn on_boot_phase(&self, phase: i32) -> Result<(), ContentError> {
            if phase == 550 { self.acquire_sync_manager()?; }
            self.0.lock().unwrap().push(format!("phase:{phase}"));
            Ok(())
        }
        fn acquire_sync_manager(&self) -> Result<(), ContentError> {
            self.0.lock().unwrap().push("getSyncManager".to_owned());
            Ok(())
        }
        fn schedule_local_sync(
            &self,
            _calling_user_id: i32,
            _calling_uid: u32,
            _calling_pid: i32,
            _calling_package: &str,
            authority: &str,
        ) -> Result<(), ContentError> {
            self.0.lock().unwrap().push(format!("sync:{authority}"));
            Ok(())
        }

        fn diagnostic(&self, detail: &str) {
            self.0.lock().unwrap().push(format!("error:{detail}"));
        }
    }

    struct ForegroundDispatch;
    impl ContentObserverDispatchAuthority for ForegroundDispatch {
        fn uid_process_state(&self, _uid: u32) -> Result<i32, ContentError> { Ok(0) }
        fn post_delayed(&self, _task: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>,
            _delay_millis: u64) -> Result<(), ContentError> {
            panic!("existing foreground fixture must not enqueue background notifications")
        }
    }

    type ObserverCall = (bool, Vec<String>, u32, i32);

    struct Observer {
        id: u64,
        calls: Mutex<Vec<ObserverCall>>,
    }

    impl ContentObserverCallback for Observer {
        fn observer_id(&self) -> u64 {
            self.id
        }

        fn on_change(
            &self,
            self_change: bool,
            uris: Vec<ContentUri>,
            flags: u32,
            user_id: i32,
        ) -> Result<(), ContentError> {
            self.calls.lock().unwrap().push((
                self_change,
                uris.into_iter()
                    .map(|uri| uri.encoded().to_owned())
                    .collect(),
                flags,
                user_id,
            ));
            Ok(())
        }
    }

    struct FailingObserver {
        id: u64,
    }

    impl ContentObserverCallback for FailingObserver {
        fn observer_id(&self) -> u64 {
            self.id
        }

        fn on_change(
            &self,
            _self_change: bool,
            _uris: Vec<ContentUri>,
            _flags: u32,
            _user_id: i32,
        ) -> Result<(), ContentError> {
            Err(ContentError::Operation(
                "forced observer delivery failure".to_owned(),
            ))
        }
    }

    fn caller() -> ContentCaller {
        ContentCaller {
            pid: 41,
            uid: 10_123,
            package_name: "com.example".to_owned(),
            target_sdk: 34,
        }
    }

    #[test]
    fn descendants_self_change_grouping_and_unregister_match_api34() {
        let effects = Arc::new(Effects::default());
        let service = NativeContentService::new(Arc::new(Access), Arc::new(Death), effects.clone(),
            Arc::new(ForegroundDispatch));
        let parent = Arc::new(Observer {
            id: 1,
            calls: Mutex::new(Vec::new()),
        });
        let exact = Arc::new(Observer {
            id: 2,
            calls: Mutex::new(Vec::new()),
        });
        service
            .register_content_observer(
                &caller(),
                &ContentUri::parse("content://settings/secure").unwrap(),
                true,
                parent.clone(),
                0,
            )
            .unwrap();
        service
            .register_content_observer(
                &caller(),
                &ContentUri::parse("content://settings/secure/name").unwrap(),
                true,
                exact.clone(),
                0,
            )
            .unwrap();
        service
            .notify_change(
                &caller(),
                &[ContentUri::parse("content://settings/secure/name").unwrap()],
                Some(1),
                false,
                NOTIFY_SKIP_NOTIFY_FOR_DESCENDANTS | NOTIFY_SYNC_TO_NETWORK,
                0,
            )
            .unwrap();
        assert!(parent.calls.lock().unwrap().is_empty());
        assert!(exact.calls.lock().unwrap().is_empty());
        assert_eq!(service.observer_count(), 2);
        service.unregister_content_observer(1).unwrap();
        assert_eq!(service.observer_count(), 1);
        assert_eq!(
            *effects.0.lock().unwrap(),
            vec![
                "getSyncManager",
                "sync:settings",
            ]
        );
    }

    #[test]
    fn observer_unchecked_failure_escapes_before_sync_and_cache_effects() {
        let effects = Arc::new(Effects::default());
        let service = NativeContentService::new(Arc::new(Access), Arc::new(Death), effects.clone(),
            Arc::new(ForegroundDispatch));
        let registration_caller = ContentCaller {
            pid: 731,
            uid: 20_123,
            package_name: "com.registration.owner".to_owned(),
            target_sdk: 34,
        };
        service
            .register_content_observer(
                &registration_caller,
                &ContentUri::parse("content://settings/secure").unwrap(),
                false,
                Arc::new(FailingObserver { id: 7 }),
                0,
            )
            .unwrap();

        let result = service
            .notify_change(
                &caller(),
                &[ContentUri::parse("content://settings/secure").unwrap()],
                None,
                false,
                0,
                0,
            );

        assert!(matches!(result, Err(ContentError::Operation(_))));
        let effects = effects.0.lock().unwrap();
        assert!(effects.is_empty());
    }
}

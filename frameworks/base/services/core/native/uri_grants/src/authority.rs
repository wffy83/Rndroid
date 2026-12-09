// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use crate::native_uri_grants::model::*;
use crate::native_uri_grants::persistence::UriGrantsStore;
use native_framework::native_content_runtime::ContentUri;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const PERSIST_DELAY_MILLIS: u64 = 10_000;
const INTERACT_ACROSS_USERS: &str = "android.permission.INTERACT_ACROSS_USERS";
const MANAGE_DOCUMENTS: &str = "android.permission.MANAGE_DOCUMENTS";

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UriGrantCallingIdentity {
    pub pid: i32,
    pub uid: u32,
}

pub trait UriGrantCallingIdentitySource: Send + Sync + 'static {
    /// Binder adapters capture this before clearing identity. Request parcels never carry it.
    fn calling_identity(&self) -> Result<UriGrantCallingIdentity, String>;
}

pub trait UriGrantPackageSnapshot: Send + Sync {
    fn resolve_provider(
        &self,
        authority: &str,
        source_user_id: i32,
        calling_uid: u32,
    ) -> Result<Option<UriGrantProviderFacts>, String>;
    fn package_uid(
        &self,
        package_name: &str,
        user_id: i32,
        include_uninstalled: bool,
    ) -> Result<Option<u32>, String>;
}

pub trait UriGrantPackageSource: Send + Sync + 'static {
    /// One immutable Package snapshot is retained across an Intent/ClipData validation.
    /// Boot restore instead follows the original separate live Package calls below.
    fn snapshot(&self) -> Result<Box<dyn UriGrantPackageSnapshot>, String>;
    fn resolve_provider_for_restore(&self, authority: &str, source_user_id: i32)
        -> Result<Option<UriGrantProviderFacts>, String> {
        self.snapshot()?.resolve_provider(authority, source_user_id, SYSTEM_UID)
    }
    fn package_uid_for_restore(&self, package: &str, user_id: i32)
        -> Result<Option<u32>, String> {
        self.snapshot()?.package_uid(package, user_id, true)
    }
    fn grant_implicit_access(
        &self,
        target_user_id: i32,
        target_app_id: u32,
        provider_uid: u32,
        retain_on_update: bool,
    ) -> Result<(), String>;
}

pub trait UriGrantPermissionSource: Send + Sync + 'static {
    fn check_uid_permission(&self, permission: &str, uid: u32) -> Result<bool, String>;
    fn check_dynamic_provider_permission(
        &self,
        uri: &ContentUri,
        provider_user_id: i32,
        client_uid: u32,
        mode_flags: u32,
    ) -> Result<bool, String>;
    fn enforce_force_persistable(&self, identity: UriGrantCallingIdentity) -> Result<(), String>;
    fn enforce_get_granted(&self, identity: UriGrantCallingIdentity) -> Result<(), String>;
    fn enforce_clear_granted(&self, identity: UriGrantCallingIdentity) -> Result<(), String>;
}

pub trait UriGrantUserSource: Send + Sync + 'static {
    fn handle_incoming_user(
        &self,
        identity: UriGrantCallingIdentity,
        requested_user_id: i32,
        operation: &str,
    ) -> Result<i32, String>;
    fn is_isolated(&self, uid: u32) -> Result<bool, String>;
}

pub trait UriGrantClock: Send + Sync + 'static {
    fn wall_time_millis(&self) -> i64;
}

pub trait UriGrantScheduledWrite: Send + 'static {}
impl<T: Send + 'static> UriGrantScheduledWrite for T {}

pub trait UriGrantPersistenceScheduler: Send + Sync + 'static {
    /// Delegates to API-34's existing shared IoThread Handler; never creates a thread.
    fn schedule(
        &self,
        delay_millis: u64,
        task: Box<dyn FnOnce() + Send>,
    ) -> Result<Box<dyn UriGrantScheduledWrite>, String>;
}

pub trait UriPermissionOwnerDeathRegistration: Send + 'static {}
impl<T: Send + 'static> UriPermissionOwnerDeathRegistration for T {}

pub trait UriPermissionOwnerToken: Send + Sync + 'static {
    fn binder_identity(&self) -> u64;
    fn is_alive(&self) -> bool;
    fn link_death(
        &self,
        callback: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Option<Box<dyn UriPermissionOwnerDeathRegistration>>, String>;
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct PermissionKey {
    target_uid: u32,
    uri: GrantUri,
}

struct OwnerRecord {
    handle: UriPermissionOwnerHandle,
    _name: String,
    token: Option<Arc<dyn UriPermissionOwnerToken>>,
    read_permissions: BTreeSet<PermissionKey>,
    write_permissions: BTreeSet<PermissionKey>,
    _death: Option<Box<dyn UriPermissionOwnerDeathRegistration>>,
}

impl OwnerRecord {
    fn is_alive(&self) -> bool { self.token.as_ref().map_or(true, |token| token.is_alive()) }
}

#[derive(Clone, Debug)]
struct UriPermissionRecord {
    source_package: String,
    target_package: String,
    target_uid: u32,
    uri: GrantUri,
    mode_flags: u32,
    owned_mode_flags: u32,
    global_mode_flags: u32,
    persistable_mode_flags: u32,
    persisted_mode_flags: u32,
    persisted_create_time_millis: i64,
    read_owners: BTreeSet<UriPermissionOwnerHandle>,
    write_owners: BTreeSet<UriPermissionOwnerHandle>,
}

impl UriPermissionRecord {
    fn new(source_package: String, target_package: String, target_uid: u32, uri: GrantUri) -> Self {
        Self {
            source_package,
            target_package,
            target_uid,
            uri,
            mode_flags: 0,
            owned_mode_flags: 0,
            global_mode_flags: 0,
            persistable_mode_flags: 0,
            persisted_mode_flags: 0,
            persisted_create_time_millis: INVALID_TIME_MILLIS,
            read_owners: BTreeSet::new(),
            write_owners: BTreeSet::new(),
        }
    }

    fn update_modes(&mut self) {
        self.owned_mode_flags = (if self.read_owners.is_empty() {
            0
        } else {
            FLAG_GRANT_READ_URI_PERMISSION
        }) | if self.write_owners.is_empty() {
            0
        } else {
            FLAG_GRANT_WRITE_URI_PERMISSION
        };
        self.mode_flags =
            self.owned_mode_flags | self.global_mode_flags | self.persisted_mode_flags;
    }

    fn strength(&self, mode_flags: u32) -> u8 {
        let mode_flags = mode_flags & ACCESS_MODE_FLAGS;
        if self.persistable_mode_flags & mode_flags == mode_flags {
            STRENGTH_PERSISTABLE
        } else if self.global_mode_flags & mode_flags == mode_flags {
            STRENGTH_GLOBAL
        } else if self.owned_mode_flags & mode_flags == mode_flags {
            STRENGTH_OWNED
        } else {
            STRENGTH_NONE
        }
    }

    fn snapshot(&self) -> UriPermissionSnapshot {
        UriPermissionSnapshot {
            source_package: self.source_package.clone(),
            target_package: self.target_package.clone(),
            target_uid: self.target_uid,
            uri: self.uri.clone(),
            mode_flags: self.mode_flags,
            persisted_mode_flags: self.persisted_mode_flags,
            persisted_create_time_millis: self.persisted_create_time_millis,
        }
    }

    fn persisted(&self) -> Option<PersistedUriGrant> {
        (self.persisted_mode_flags != 0).then(|| PersistedUriGrant {
            source_user_id: self.uri.source_user_id,
            target_user_id: user_id(self.target_uid),
            source_package: self.source_package.clone(),
            target_package: self.target_package.clone(),
            uri: self.uri.uri.clone(),
            prefix: self.uri.prefix,
            mode_flags: self.persisted_mode_flags,
            created_time_millis: self.persisted_create_time_millis,
        })
    }
}

#[derive(Default)]
struct UriGrantState {
    by_target: BTreeMap<u32, BTreeMap<GrantUri, UriPermissionRecord>>,
    owners: BTreeMap<u64, OwnerRecord>,
    registering_owner_tokens: BTreeSet<u64>,
    next_owner_generation: u64,
    persist_scheduled: bool,
}

struct UriGrantsInner {
    monitor: parking_lot::ReentrantMutex<()>,
    state: Mutex<UriGrantState>,
    packages: Mutex<Option<Arc<dyn UriGrantPackageSource>>>,
    permissions: Mutex<Option<Arc<dyn UriGrantPermissionSource>>>,
    users: Mutex<Option<Arc<dyn UriGrantUserSource>>>,
    identity: Arc<dyn UriGrantCallingIdentitySource>,
    clock: Arc<dyn UriGrantClock>,
    scheduler: Arc<dyn UriGrantPersistenceScheduler>,
    store: UriGrantsStore,
    scheduled_write: Mutex<Option<Box<dyn UriGrantScheduledWrite>>>,
    last_persistence_error: Mutex<Option<String>>,
}

// Every access to mGrantedUriPermissions uses the same reentrant owner monitor. Rust's
// state borrow is short-lived and never retained across a Package callback during restore.
struct GrantStateGuard<'a> {
    state: MutexGuard<'a, UriGrantState>,
    _monitor: parking_lot::ReentrantMutexGuard<'a, ()>,
}
impl std::ops::Deref for GrantStateGuard<'_> {
    type Target = UriGrantState;
    fn deref(&self) -> &UriGrantState { &self.state }
}
impl std::ops::DerefMut for GrantStateGuard<'_> {
    fn deref_mut(&mut self) -> &mut UriGrantState { &mut self.state }
}
impl UriGrantsInner {
    fn lock_state(&self) -> GrantStateGuard<'_> {
        let monitor = self.monitor.lock();
        GrantStateGuard { state: lock_unpoisoned(&self.state), _monitor: monitor }
    }
}

#[derive(Clone)]
pub struct NativeUriGrantsAuthority {
    inner: Arc<UriGrantsInner>,
}

impl NativeUriGrantsAuthority {
    pub fn new(
        packages: Arc<dyn UriGrantPackageSource>,
        permissions: Arc<dyn UriGrantPermissionSource>,
        users: Arc<dyn UriGrantUserSource>,
        identity: Arc<dyn UriGrantCallingIdentitySource>,
        clock: Arc<dyn UriGrantClock>,
        scheduler: Arc<dyn UriGrantPersistenceScheduler>,
        store: UriGrantsStore,
    ) -> Self {
        let owner = Self::new_before_system_services_ready(identity, clock, scheduler, store);
        *lock_unpoisoned(&owner.inner.packages) = Some(packages);
        *lock_unpoisoned(&owner.inner.permissions) = Some(permissions);
        *lock_unpoisoned(&owner.inner.users) = Some(users);
        owner
    }

    /// Original construction precedes AMS and Package; unused future projections are not eager
    /// constructor dependencies. They remain explicit missing operations, never null stand-ins.
    pub fn new_before_system_services_ready(
        identity: Arc<dyn UriGrantCallingIdentitySource>, clock: Arc<dyn UriGrantClock>,
        scheduler: Arc<dyn UriGrantPersistenceScheduler>, store: UriGrantsStore,
    ) -> Self {
        Self {
            inner: Arc::new(UriGrantsInner {
                monitor: parking_lot::ReentrantMutex::new(()),
                state: Mutex::new(UriGrantState::default()),
                packages: Mutex::new(None),
                permissions: Mutex::new(None),
                users: Mutex::new(None),
                identity,
                clock,
                scheduler,
                store,
                scheduled_write: Mutex::new(None),
                last_persistence_error: Mutex::new(None),
            }),
        }
    }

    fn package_source(&self) -> Result<Arc<dyn UriGrantPackageSource>, UriGrantError> {
        lock_unpoisoned(&self.inner.packages).clone().ok_or_else(|| UriGrantError::Unavailable(
            "UGM nonempty PackageManagerInternal operations are unfinished".to_owned()))
    }

    pub(crate) fn attach_launch_sources(&self, packages: Arc<dyn UriGrantPackageSource>,
        permissions: Arc<dyn UriGrantPermissionSource>, users: Arc<dyn UriGrantUserSource>) -> Result<(), String> {
        let mut package_slot = lock_unpoisoned(&self.inner.packages);
        let mut permission_slot = lock_unpoisoned(&self.inner.permissions);
        let mut user_slot = lock_unpoisoned(&self.inner.users);
        if package_slot.is_some() || permission_slot.is_some() || user_slot.is_some() {
            return Err("UGM launch sources already attached".into());
        }
        *package_slot = Some(packages);
        *permission_slot = Some(permissions);
        *user_slot = Some(users);
        Ok(())
    }
    fn permission_source(&self) -> Result<Arc<dyn UriGrantPermissionSource>, UriGrantError> {
        lock_unpoisoned(&self.inner.permissions).clone().ok_or_else(|| UriGrantError::Unavailable(
            "UGM permission operations are unfinished".to_owned()))
    }
    fn user_source(&self) -> Result<Arc<dyn UriGrantUserSource>, UriGrantError> {
        lock_unpoisoned(&self.inner.users).clone().ok_or_else(|| UriGrantError::Unavailable(
            "UGM ActivityManagerInternal user operations are unfinished".to_owned()))
    }

    /// UriMetricsHelper counts original persisted records by target UID, not packages or modes.
    pub fn persistent_permission_counts(&self) -> BTreeMap<u32, i32> {
        let state = self.inner.lock_state();
        state.by_target.iter().filter_map(|(uid, permissions)| {
            let count = permissions.values().filter(|permission| permission.persisted_mode_flags != 0)
                .count() as i32;
            (count != 0).then_some((*uid, count))
        }).collect()
    }

    pub fn restore_persisted_grants(&self) -> Result<usize, UriGrantError> {
        // LocalService.onSystemReady holds mLock through open/parse, state updates and Package
        // effects. Reentrant callbacks see each installed grant; competing threads wait.
        let _monitor = self.inner.monitor.lock();
        let now = self.inner.clock.wall_time_millis();
        let mut restored = 0;
        let result = self.inner.store.read_grants(now, |grant| {
            let provider = self.package_source()?
                .resolve_provider_for_restore(grant.uri.authority(), grant.source_user_id)
                .map_err(UriGrantError::Unavailable)?;
            let provider = match provider {
                Some(provider) if provider.package_name == grant.source_package => provider,
                other => {
                    let message = format!("Persisted grant for {} had source {} but instead found {:?}",
                        grant.uri.encoded(), grant.source_package, other);
                    #[cfg(target_os = "android")]
                    native_framework::native_log_wtf::warning(native_framework::native_log_wtf::SYSTEM, "UriGrantsManagerService", &message);
                    #[cfg(not(target_os = "android"))]
                    log::warn!("{message}");
                    return Ok(());
                }
            };
            let target_uid = self.package_source()?
                .package_uid_for_restore(&grant.target_package, grant.target_user_id)
                .map_err(UriGrantError::Unavailable)?;
            let Some(target_uid) = target_uid else {
                return Ok(());
            };
            {
                let mut state = self.inner.lock_state();
                // GrantUri's AOSP constructor stores these fields without extra validation.
                let grant_uri = GrantUri { source_user_id: grant.source_user_id,
                    uri: grant.uri.clone(), prefix: grant.prefix };
                let permission = state
                    .by_target
                    .entry(target_uid)
                    .or_default()
                    .entry(grant_uri.clone())
                    .or_insert_with(|| {
                        UriPermissionRecord::new(
                            grant.source_package.clone(),
                            grant.target_package.clone(),
                            target_uid,
                            grant_uri,
                        )
                    });
                permission.persistable_mode_flags = grant.mode_flags & ACCESS_MODE_FLAGS;
                permission.persisted_mode_flags = grant.mode_flags & ACCESS_MODE_FLAGS;
                permission.persisted_create_time_millis = grant.created_time_millis;
                permission.update_modes();
            }
            self.package_source()?.grant_implicit_access(grant.target_user_id,
                app_id(target_uid), provider.uid, true).map_err(UriGrantError::Unavailable)?;
            restored += 1;
            Ok(())
        });
        match result {
            Ok(()) => {},
            Err(UriGrantError::Persistence(error)) => {
                // Original IOException/XmlPullParserException catch keeps the applied prefix.
                #[cfg(target_os = "android")]
                native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "UriGrantsManagerService",
                    "Failed reading Uri grants", Some(&error));
                #[cfg(not(target_os = "android"))]
                log::error!("Failed reading Uri grants: {error}");
            }
            Err(error) => return Err(error),
        }
        Ok(restored)
    }

    pub fn register_owner(
        &self,
        name: impl Into<String>,
        token: Arc<dyn UriPermissionOwnerToken>,
    ) -> Result<UriPermissionOwnerHandle, UriGrantError> {
        self.caller_not_isolated("newUriPermissionOwner")?;
        let name = name.into();
        let token_identity = token.binder_identity();
        if name.as_bytes().contains(&0) || token_identity == 0 || !token.is_alive() {
            return Err(UriGrantError::OwnerDead);
        }
        let generation = {
            let mut state = self.inner.lock_state();
            if state.owners.contains_key(&token_identity)
                || state.registering_owner_tokens.contains(&token_identity)
            {
                return Err(UriGrantError::IllegalArgument(
                    "URI permission owner token is already registered".to_owned(),
                ));
            }
            let generation = state
                .next_owner_generation
                .checked_add(1)
                .filter(|generation| *generation != 0)
                .ok_or_else(|| {
                    UriGrantError::Unavailable("URI owner generation exhausted".to_owned())
                })?;
            state.next_owner_generation = generation;
            state.registering_owner_tokens.insert(token_identity);
            generation
        };
        let handle = UriPermissionOwnerHandle {
            token_identity,
            generation,
        };
        let death_seen = Arc::new(AtomicBool::new(false));
        let weak = Arc::downgrade(&self.inner);
        let death_seen_callback = Arc::clone(&death_seen);
        let death = token
            .link_death(Arc::new(move || {
                death_seen_callback.store(true, Ordering::Release);
                if let Some(inner) = weak.upgrade() {
                    NativeUriGrantsAuthority { inner }.owner_died(handle);
                }
            }))
            .map_err(UriGrantError::Unavailable);
        let death = match death {
            Ok(death) => death,
            Err(error) => {
                self.inner.lock_state()
                    .registering_owner_tokens
                    .remove(&token_identity);
                return Err(error);
            }
        };
        let mut state = self.inner.lock_state();
        if death_seen.load(Ordering::Acquire) || !token.is_alive() {
            state.registering_owner_tokens.remove(&token_identity);
            return Err(UriGrantError::OwnerDead);
        }
        if !state.registering_owner_tokens.remove(&token_identity)
            || state.owners.contains_key(&token_identity)
        {
            return Err(UriGrantError::IllegalArgument(
                "URI permission owner registration raced replacement".to_owned(),
            ));
        }
        state.owners.insert(
            token_identity,
            OwnerRecord {
                handle,
                _name: name,
                token: Some(token),
                read_permissions: BTreeSet::new(),
                write_permissions: BTreeSet::new(),
                _death: death,
            },
        );
        Ok(handle)
    }

    #[cfg(target_os = "android")]
    pub(super) fn register_activity_owner(&self) -> Result<UriPermissionOwnerHandle, UriGrantError> {
        use native_framework::native_handler_runtime::ObjectToken;
        let token_identity = ObjectToken::new().as_raw();
        let mut state = self.inner.lock_state();
        if state.owners.contains_key(&token_identity) || state.registering_owner_tokens.contains(&token_identity) {
            return Err(UriGrantError::Unavailable("URI owner identity is already present".into()));
        }
        let generation = state.next_owner_generation.checked_add(1)
            .ok_or_else(|| UriGrantError::Unavailable("URI owner generation exhausted".into()))?;
        state.next_owner_generation = generation;
        let handle = UriPermissionOwnerHandle { token_identity, generation };
        state.owners.insert(token_identity, OwnerRecord {
            handle, _name: String::new(), token: None, _death: None,
            read_permissions: BTreeSet::new(), write_permissions: BTreeSet::new(),
        });
        Ok(handle)
    }

    #[cfg(target_os = "android")]
    pub(super) fn owner_entries(&self, handle: UriPermissionOwnerHandle, read: bool) -> Option<String> {
        let state = self.inner.lock_state();
        let owner = state.owners.get(&handle.token_identity).filter(|record| record.handle == handle)?;
        let keys = if read { &owner.read_permissions } else { &owner.write_permissions };
        (!keys.is_empty()).then(|| keys.iter().map(|key|
            format!("{} {}", key.uri.source_user_id, key.uri.uri.encoded())).collect::<Vec<_>>().join(", "))
    }

    fn owner_died(&self, handle: UriPermissionOwnerHandle) {
        let removed = self.remove_owner_locked(handle);
        drop(removed);
    }

    pub fn remove_owner(&self, handle: UriPermissionOwnerHandle) -> Result<(), UriGrantError> {
        self.remove_owner_locked(handle).map(drop).ok_or_else(|| {
            UriGrantError::IllegalArgument("unknown URI permission owner".to_owned())
        })
    }

    fn remove_owner_locked(&self, handle: UriPermissionOwnerHandle) -> Option<OwnerRecord> {
        let mut state = self.inner.lock_state();
        let current = state.owners.get(&handle.token_identity)?;
        if current.handle != handle {
            return None;
        }
        let owner = state.owners.remove(&handle.token_identity)?;
        let mut affected = owner.read_permissions.clone();
        affected.extend(owner.write_permissions.iter().cloned());
        for key in affected {
            let remove = if let Some(permission) = state
                .by_target
                .get_mut(&key.target_uid)
                .and_then(|permissions| permissions.get_mut(&key.uri))
            {
                permission.read_owners.remove(&handle);
                permission.write_owners.remove(&handle);
                permission.update_modes();
                permission.mode_flags == 0
            } else {
                false
            };
            if remove {
                remove_permission(&mut state, &key);
            }
        }
        Some(owner)
    }

    pub fn check_grant_from_intent(
        &self,
        calling_uid: u32,
        target_package: &str,
        target_user_id: i32,
        intent: &GrantIntent,
    ) -> Result<Option<NeededUriGrants>, UriGrantError> {
        if intent.mode_flags & ACCESS_MODE_FLAGS == 0
            || (intent.data.is_none() && intent.clip_items.is_empty()) {
            return Ok(None);
        }
        if target_package.is_empty() || target_user_id < 0 {
            return Err(UriGrantError::IllegalArgument(
                "invalid URI grant target".to_owned(),
            ));
        }
        let packages = self.package_source()?
            .snapshot()
            .map_err(UriGrantError::Unavailable)?;
        let Some(target_uid) = packages
            .package_uid(target_package, target_user_id, false)
            .map_err(UriGrantError::Unavailable)?
        else {
            return Ok(None);
        };
        let mode_flags = intent.mode_flags;
        let mut uris = BTreeSet::new();
        let mut implicit = BTreeSet::new();
        visit_grant_uris(intent, calling_uid, &mut |hint, uri| self.validate_grant(
            packages.as_ref(), calling_uid, target_package, target_uid,
            GrantUri::resolve(hint, uri.clone(), mode_flags)?, mode_flags, &mut uris, &mut implicit))?;
        for provider_uid in implicit {
            self.package_source()?
                .grant_implicit_access(user_id(target_uid), app_id(target_uid), provider_uid, false)
                .map_err(UriGrantError::Unavailable)?;
        }
        if uris.is_empty() {
            Ok(None)
        } else {
            Ok(Some(NeededUriGrants {
                target_package: target_package.to_owned(),
                target_uid,
                mode_flags,
                uris,
            }))
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn validate_grant(
        &self,
        packages: &dyn UriGrantPackageSnapshot,
        calling_uid: u32,
        _target_package: &str,
        target_uid: u32,
        grant_uri: GrantUri,
        mode_flags: u32,
        needed: &mut BTreeSet<GrantUri>,
        implicit: &mut BTreeSet<u32>,
    ) -> Result<(), UriGrantError> {
        if mode_flags & ACCESS_MODE_FLAGS == 0 {
            return Ok(());
        }
        if matches!(app_id(calling_uid), ROOT_UID | SYSTEM_UID)
            && !matches!(
                grant_uri.uri.authority(),
                "com.android.settings.files" | "com.android.settings.module_licenses"
            )
        {
            return Ok(());
        }
        let Some(provider) = packages
            .resolve_provider(
                grant_uri.uri.authority(),
                grant_uri.source_user_id,
                calling_uid,
            )
            .map_err(UriGrantError::Unavailable)?
        else {
            return Ok(());
        };
        provider.validate(grant_uri.uri.authority(), grant_uri.source_user_id)?;
        let mut target_holds = self
            .check_holding_permissions(&provider, &grant_uri, target_uid, mode_flags, true, true)?;
        if provider.force_uri_permissions {
            target_holds = false;
        }
        let basic = mode_flags
            & (FLAG_GRANT_PERSISTABLE_URI_PERMISSION | FLAG_GRANT_PREFIX_URI_PERMISSION)
            == 0;
        if basic && target_holds {
            implicit.insert(provider.uid);
            return Ok(());
        }
        let special_cross_user = user_id(target_uid) != grant_uri.source_user_id
            && self.check_holding_permissions(
                &provider,
                &grant_uri,
                calling_uid,
                mode_flags,
                false,
                false,
            )?;
        let path = uri_path(&grant_uri.uri);
        let grant_allowed = if provider.uri_permission_patterns.is_empty() {
            provider.grant_uri_permissions
        } else {
            provider
                .uri_permission_patterns
                .iter()
                .any(|pattern| pattern.matches(&path))
        };
        if !(grant_allowed || special_cross_user && basic) {
            return Err(UriGrantError::Security(format!(
                "provider {}/{} does not allow granting{} URI permissions",
                provider.package_name,
                provider.class_name,
                if special_cross_user { " advanced" } else { "" }
            )));
        }
        let caller_holds = self.check_holding_permissions(
            &provider,
            &grant_uri,
            calling_uid,
            mode_flags,
            true,
            true,
        )?;
        if !caller_holds && !self.check_uri_permission(&grant_uri, calling_uid, mode_flags) {
            let hint = if provider.read_permission.as_deref() == Some(MANAGE_DOCUMENTS) {
                "; access may be obtained through ACTION_OPEN_DOCUMENT"
            } else {
                ""
            };
            return Err(UriGrantError::Security(format!(
                "UID {calling_uid} does not have permission to {}{hint}",
                grant_uri.uri.encoded()
            )));
        }
        needed.insert(grant_uri);
        Ok(())
    }

    fn check_holding_permissions(
        &self,
        provider: &UriGrantProviderFacts,
        grant_uri: &GrantUri,
        uid: u32,
        mode_flags: u32,
        consider_uid_permissions: bool,
        enforce_cross_user: bool,
    ) -> Result<bool, UriGrantError> {
        if enforce_cross_user
            && user_id(uid) != grant_uri.source_user_id
            && !self.permission_source()?
                .check_uid_permission(INTERACT_ACROSS_USERS, uid)
                .map_err(UriGrantError::Unavailable)?
        {
            return Ok(false);
        }
        if provider.uid == uid {
            return Ok(true);
        }
        if !provider.exported {
            return Ok(false);
        }
        let mut read_met = mode_flags & FLAG_GRANT_READ_URI_PERMISSION == 0;
        let mut write_met = mode_flags & FLAG_GRANT_WRITE_URI_PERMISSION == 0;
        if !read_met && consider_uid_permissions {
            if let Some(permission) = provider.read_permission.as_deref() {
                read_met = self.permission_source()?
                    .check_uid_permission(permission, uid)
                    .map_err(UriGrantError::Unavailable)?;
            }
        }
        if !write_met && consider_uid_permissions {
            if let Some(permission) = provider.write_permission.as_deref() {
                write_met = self.permission_source()?
                    .check_uid_permission(permission, uid)
                    .map_err(UriGrantError::Unavailable)?;
            }
        }
        let mut allow_default_read = provider.read_permission.is_none();
        let mut allow_default_write = provider.write_permission.is_none();
        let path = uri_path(&grant_uri.uri);
        for permission in provider.path_permissions.iter().rev() {
            if (read_met && write_met) || !permission.pattern.matches(&path) {
                continue;
            }
            if !read_met {
                if let Some(required) = permission.read_permission.as_deref() {
                    if consider_uid_permissions
                        && self.permission_source()?
                            .check_uid_permission(required, uid)
                            .map_err(UriGrantError::Unavailable)?
                    {
                        read_met = true;
                    } else {
                        allow_default_read = false;
                    }
                }
            }
            if !write_met {
                if let Some(required) = permission.write_permission.as_deref() {
                    if consider_uid_permissions
                        && self.permission_source()?
                            .check_uid_permission(required, uid)
                            .map_err(UriGrantError::Unavailable)?
                    {
                        write_met = true;
                    } else {
                        allow_default_write = false;
                    }
                }
            }
        }
        read_met |= allow_default_read;
        write_met |= allow_default_write;
        let force_met = if provider.force_uri_permissions {
            if user_id(provider.uid) != user_id(uid) {
                false
            } else {
                self.permission_source()?
                    .check_dynamic_provider_permission(
                        &grant_uri.uri,
                        user_id(provider.uid),
                        uid,
                        mode_flags,
                    )
                    .map_err(UriGrantError::Unavailable)?
            }
        } else {
            true
        };
        Ok(read_met && write_met && force_met)
    }

    pub fn grant_unchecked(
        &self,
        needed: &NeededUriGrants,
        owner: Option<UriPermissionOwnerHandle>,
    ) -> Result<(), UriGrantError> {
        if needed.mode_flags & ACCESS_MODE_FLAGS == 0 {
            return Ok(());
        }
        let packages = self.package_source()?
            .snapshot()
            .map_err(UriGrantError::Unavailable)?;
        let mut validated = Vec::with_capacity(needed.uris.len());
        for uri in &needed.uris {
            let provider = packages
                .resolve_provider(uri.uri.authority(), uri.source_user_id, SYSTEM_UID)
                .map_err(UriGrantError::Unavailable)?
                .ok_or_else(|| {
                    UriGrantError::Unavailable("provider disappeared before URI grant".to_owned())
                })?;
            provider.validate(uri.uri.authority(), uri.source_user_id)?;
            validated.push((uri.clone(), provider.package_name, provider.uid));
        }
        preflight_grant_locked(
            &self.inner.lock_state(),
            needed,
            owner,
            &validated,
        )?;
        for (_, _, provider_uid) in &validated {
            self.package_source()?
                .grant_implicit_access(
                    user_id(needed.target_uid),
                    app_id(needed.target_uid),
                    *provider_uid,
                    needed.mode_flags & FLAG_GRANT_PERSISTABLE_URI_PERMISSION != 0,
                )
                .map_err(UriGrantError::Unavailable)?;
        }
        let mut state = self.inner.lock_state();
        preflight_grant_locked(&state, needed, owner, &validated)?;
        for (uri, source_package, _) in &validated {
            grant_modes_locked(
                &mut state,
                needed.target_uid,
                &needed.target_package,
                source_package,
                uri,
                needed.mode_flags,
                owner,
            )?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn grant_from_owner(
        &self,
        owner: UriPermissionOwnerHandle,
        from_uid: u32,
        target_package: &str,
        uri: ContentUri,
        mode_flags: u32,
        source_user_id: i32,
        target_user_id: i32,
    ) -> Result<(), UriGrantError> {
        let identity = self
            .inner
            .identity
            .calling_identity()
            .map_err(UriGrantError::Security)?;
        let target_user_id = self.user_source()?
            .handle_incoming_user(identity, target_user_id, "grantUriPermissionFromOwner")
            .map_err(UriGrantError::Security)?;
        if from_uid != identity.uid && identity.uid != SYSTEM_UID {
            return Err(UriGrantError::Security(
                "only system_server may grant URI permissions on behalf of another UID".to_owned(),
            ));
        }
        {
            let state = self.inner.lock_state();
            let record = state.owners.get(&owner.token_identity).ok_or_else(|| {
                UriGrantError::IllegalArgument("unknown URI permission owner".to_owned())
            })?;
            if record.handle != owner || !record.is_alive() {
                return Err(UriGrantError::OwnerDead);
            }
        }
        // This API requires an already de-user-qualified URI; embedded user routing is rejected.
        GrantUri::new(source_user_id, uri.clone(), mode_flags)?;
        let request = GrantIntent {
            mode_flags,
            content_user_hint: source_user_id,
            data: Some(uri),
            clip_items: Vec::new(),
        };
        if let Some(needed) =
            self.check_grant_from_intent(from_uid, target_package, target_user_id, &request)?
        {
            self.grant_unchecked(&needed, Some(owner))?;
        }
        Ok(())
    }

    pub fn revoke_uri_permission(
        &self,
        target_package: Option<&str>,
        calling_uid: u32,
        grant_uri: &GrantUri,
        mode_flags: u32,
    ) -> Result<(), UriGrantError> {
        let packages = self.package_source()?
            .snapshot()
            .map_err(UriGrantError::Unavailable)?;
        let Some(provider) = packages
            .resolve_provider(
                grant_uri.uri.authority(),
                grant_uri.source_user_id,
                calling_uid,
            )
            .map_err(UriGrantError::Unavailable)?
        else {
            return Ok(());
        };
        provider.validate(grant_uri.uri.authority(), grant_uri.source_user_id)?;
        let caller_holds = self.check_holding_permissions(
            &provider,
            grant_uri,
            calling_uid,
            mode_flags,
            true,
            true,
        )?;
        let schedule = {
            let mut state = self.inner.lock_state();
            let keys = if caller_holds {
                state
                    .by_target
                    .iter()
                    .flat_map(|(target_uid, permissions)| {
                        permissions.values().filter_map(|permission| {
                            (target_package
                                .map_or(true, |package| package == permission.target_package)
                                && grant_uri.matches_path_prefix(&permission.uri))
                            .then(|| PermissionKey {
                                target_uid: *target_uid,
                                uri: permission.uri.clone(),
                            })
                        })
                    })
                    .collect::<Vec<_>>()
            } else {
                state
                    .by_target
                    .get(&calling_uid)
                    .into_iter()
                    .flat_map(BTreeMap::values)
                    .filter_map(|permission| {
                        (target_package
                            .map_or(true, |package| package == permission.target_package)
                            && grant_uri.matches_path_prefix(&permission.uri))
                        .then(|| PermissionKey {
                            target_uid: calling_uid,
                            uri: permission.uri.clone(),
                        })
                    })
                    .collect::<Vec<_>>()
            };
            let mut persist_changed = false;
            for key in keys {
                revoke_record_locked(
                    &mut state,
                    &key,
                    mode_flags | FLAG_GRANT_PERSISTABLE_URI_PERMISSION,
                    caller_holds && target_package.is_none(),
                    &mut persist_changed,
                );
            }
            persist_changed && mark_persist_locked(&mut state)
        };
        if schedule {
            self.schedule_persist()?;
        }
        Ok(())
    }

    pub fn check_uri_permission(&self, uri: &GrantUri, uid: u32, mode_flags: u32) -> bool {
        if uid == ROOT_UID {
            return true;
        }
        let min_strength = if mode_flags & FLAG_GRANT_PERSISTABLE_URI_PERMISSION != 0 {
            STRENGTH_PERSISTABLE
        } else {
            STRENGTH_OWNED
        };
        let state = self.inner.lock_state();
        let Some(permissions) = state.by_target.get(&uid) else {
            return false;
        };
        if permissions.get(uri).map_or(false, |permission| {
            permission.strength(mode_flags) >= min_strength
        }) {
            return true;
        }
        permissions.values().any(|permission| {
            permission.uri.prefix
                && permission.uri.matches_path_prefix(uri)
                && permission.strength(mode_flags) >= min_strength
        })
    }

    /// Checks ContentService's live exact-or-prefix URI grant against this one shared registry.
    ///
    /// The URI must already have had any embedded user projected into `source_user_id` by the
    /// Content client/service boundary. This call performs no Binder identity transition and
    /// follows the current original grant table even before onSystemReady; AOSP has no restore
    /// readiness latch on this query.
    pub fn check_content_service_uri_permission(
        &self,
        uri: &ContentUri,
        source_user_id: i32,
        uid: u32,
        mode_flags: u32,
    ) -> Result<bool, UriGrantError> {
        if mode_flags & ACCESS_MODE_FLAGS == 0 || mode_flags & !ACCESS_MODE_FLAGS != 0 {
            return Err(UriGrantError::IllegalArgument(
                "ContentService URI check requires read and/or write access mode".to_owned(),
            ));
        }
        let grant_uri = GrantUri::new(source_user_id, uri.clone(), 0)?;
        Ok(self.check_uri_permission(&grant_uri, uid, mode_flags))
    }

    pub fn check_authority_grants(
        &self,
        calling_uid: u32,
        provider_authorities: &[String],
        source_user_id: i32,
        check_user: bool,
    ) -> bool {
        let state = self.inner.lock_state();
        state
            .by_target
            .get(&calling_uid)
            .map_or(false, |permissions| {
                permissions.values().any(|permission| {
                    (!check_user || permission.uri.source_user_id == source_user_id)
                        && provider_authorities
                            .iter()
                            .any(|authority| authority == permission.uri.uri.authority())
                })
            })
    }

    pub fn take_persistable(
        &self,
        uri: ContentUri,
        mode_flags: u32,
        to_package: Option<&str>,
        source_user_id: i32,
    ) -> Result<(), UriGrantError> {
        validate_access_flags(mode_flags)?;
        let identity = self.caller_not_isolated("takePersistableUriPermission")?;
        let uid = self.persistable_target(identity, to_package, source_user_id)?;
        let exact = GrantUri::new(source_user_id, uri.clone(), 0)?;
        let prefix = GrantUri::new(source_user_id, uri, FLAG_GRANT_PREFIX_URI_PERMISSION)?;
        let now = self.inner.clock.wall_time_millis();
        let schedule = {
            let mut state = self.inner.lock_state();
            let permissions = state.by_target.get_mut(&uid);
            let exact_valid = permissions
                .as_ref()
                .and_then(|permissions| permissions.get(&exact))
                .map_or(false, |permission| {
                    permission.persistable_mode_flags & mode_flags == mode_flags
                });
            let prefix_valid = permissions
                .as_ref()
                .and_then(|permissions| permissions.get(&prefix))
                .map_or(false, |permission| {
                    permission.persistable_mode_flags & mode_flags == mode_flags
                });
            if !exact_valid && !prefix_valid {
                return Err(UriGrantError::Security(format!(
                    "no persistable permission grant for UID {uid}"
                )));
            }
            let permissions = permissions.ok_or_else(|| {
                UriGrantError::Unavailable("validated URI permission map disappeared".to_owned())
            })?;
            let mut changed = false;
            for key in [&exact, &prefix] {
                if let Some(permission) = permissions.get_mut(key) {
                    let before = permission.persisted_mode_flags;
                    permission.persisted_mode_flags |=
                        permission.persistable_mode_flags & mode_flags;
                    if permission.persisted_mode_flags != 0 {
                        permission.persisted_create_time_millis = now;
                    }
                    permission.update_modes();
                    changed |= before != permission.persisted_mode_flags;
                }
            }
            changed |= prune_persisted_locked(&mut state, uid);
            changed && mark_persist_locked(&mut state)
        };
        if schedule {
            self.schedule_persist()?;
        }
        Ok(())
    }

    pub fn release_persistable(
        &self,
        uri: ContentUri,
        mode_flags: u32,
        to_package: Option<&str>,
        source_user_id: i32,
    ) -> Result<(), UriGrantError> {
        validate_access_flags(mode_flags)?;
        let identity = self.caller_not_isolated("releasePersistableUriPermission")?;
        let uid = self.persistable_target(identity, to_package, source_user_id)?;
        let exact = GrantUri::new(source_user_id, uri.clone(), 0)?;
        let prefix = GrantUri::new(source_user_id, uri, FLAG_GRANT_PREFIX_URI_PERMISSION)?;
        let schedule = {
            let mut state = self.inner.lock_state();
            let found = state.by_target.get(&uid).map_or(false, |permissions| {
                permissions.contains_key(&exact) || permissions.contains_key(&prefix)
            });
            if !found && to_package.is_none() {
                return Err(UriGrantError::Security(format!(
                    "no permission grant for UID {uid}"
                )));
            }
            let mut changed = false;
            for key in [&exact, &prefix] {
                let remove = if let Some(permission) = state
                    .by_target
                    .get_mut(&uid)
                    .and_then(|permissions| permissions.get_mut(key))
                {
                    let before = permission.persisted_mode_flags;
                    permission.persisted_mode_flags &= !mode_flags;
                    if permission.persisted_mode_flags == 0 {
                        permission.persisted_create_time_millis = INVALID_TIME_MILLIS;
                    }
                    permission.update_modes();
                    changed |= before != permission.persisted_mode_flags;
                    permission.mode_flags == 0
                } else {
                    false
                };
                if remove {
                    remove_permission(
                        &mut state,
                        &PermissionKey {
                            target_uid: uid,
                            uri: key.clone(),
                        },
                    );
                }
            }
            changed && mark_persist_locked(&mut state)
        };
        if schedule {
            self.schedule_persist()?;
        }
        Ok(())
    }

    fn persistable_target(
        &self,
        identity: UriGrantCallingIdentity,
        to_package: Option<&str>,
        target_user_id: i32,
    ) -> Result<u32, UriGrantError> {
        if let Some(package) = to_package {
            self.permission_source()?
                .enforce_force_persistable(identity)
                .map_err(UriGrantError::Security)?;
            self.package_source()?
                .snapshot()
                .map_err(UriGrantError::Unavailable)?
                .package_uid(package, target_user_id, false)
                .map_err(UriGrantError::Unavailable)?
                .ok_or_else(|| UriGrantError::IllegalArgument("unknown target package".to_owned()))
        } else {
            Ok(identity.uid)
        }
    }

    pub fn remove_for_package(
        &self,
        package_name: Option<&str>,
        user_handle: i32,
        persistable: bool,
        target_only: bool,
    ) -> Result<(), UriGrantError> {
        if user_handle == USER_ALL && package_name.is_none() {
            return Err(UriGrantError::IllegalArgument(
                "must narrow URI grant removal by package or user".to_owned(),
            ));
        }
        let mut persist_changed = false;
        let schedule = {
            let mut state = self.inner.lock_state();
            let keys = state
                .by_target
                .iter()
                .flat_map(|(target_uid, permissions)| {
                    permissions.values().filter_map(|permission| {
                        let matches_user =
                            user_handle == USER_ALL || user_id(*target_uid) == user_handle;
                        let matches_package = package_name.map_or(true, |package| {
                            permission.target_package == package
                                || !target_only && permission.source_package == package
                        });
                        (matches_user && matches_package).then(|| PermissionKey {
                            target_uid: *target_uid,
                            uri: permission.uri.clone(),
                        })
                    })
                })
                .collect::<Vec<_>>();
            for key in keys {
                // API-34 keeps non-persistable DownloadManager grants across force-stop.
                let downloads = key.uri.uri.authority() == "downloads";
                if downloads && !persistable {
                    continue;
                }
                revoke_record_locked(
                    &mut state,
                    &key,
                    if persistable {
                        u32::MAX
                    } else {
                        !FLAG_GRANT_PERSISTABLE_URI_PERMISSION
                    },
                    true,
                    &mut persist_changed,
                );
            }
            persist_changed && mark_persist_locked(&mut state)
        };
        if schedule {
            self.schedule_persist()?;
        }
        Ok(())
    }

    pub fn revoke_from_owner(
        &self,
        owner: UriPermissionOwnerHandle,
        uri: Option<GrantUri>,
        mode_flags: u32,
        target_package: Option<&str>,
        target_user_id: i32,
    ) -> Result<(), UriGrantError> {
        let mut state = self.inner.lock_state();
        let record = state.owners.get(&owner.token_identity).ok_or_else(|| {
            UriGrantError::IllegalArgument("unknown URI permission owner".to_owned())
        })?;
        if record.handle != owner {
            return Err(UriGrantError::IllegalArgument(
                "stale URI permission owner generation".to_owned(),
            ));
        }
        let mut keys = BTreeSet::new();
        if mode_flags & FLAG_GRANT_READ_URI_PERMISSION != 0 {
            keys.extend(record.read_permissions.iter().cloned());
        }
        if mode_flags & FLAG_GRANT_WRITE_URI_PERMISSION != 0 {
            keys.extend(record.write_permissions.iter().cloned());
        }
        for key in keys {
            let matches = state
                .by_target
                .get(&key.target_uid)
                .and_then(|permissions| permissions.get(&key.uri))
                .map_or(false, |permission| {
                    uri.as_ref().map_or(true, |uri| uri == &permission.uri)
                        && target_package
                            .map_or(true, |package| package == permission.target_package)
                        && (target_user_id == USER_ALL
                            || target_user_id == user_id(permission.target_uid))
                });
            if matches {
                remove_owner_modes_locked(&mut state, &key, owner, mode_flags);
            }
        }
        Ok(())
    }

    pub fn permissions_for_package(
        &self,
        package_name: &str,
        incoming: bool,
        persisted_only: bool,
    ) -> Result<Vec<UriPermissionSnapshot>, UriGrantError> {
        let identity = self.caller_not_isolated("getUriPermissions")?;
        let package_uid = self.package_source()?
            .snapshot()
            .map_err(UriGrantError::Unavailable)?
            .package_uid(package_name, user_id(identity.uid), false)
            .map_err(UriGrantError::Unavailable)?;
        if package_uid != Some(identity.uid) {
            return Err(UriGrantError::Security(format!(
                "package {package_name} does not belong to calling UID {}",
                identity.uid
            )));
        }
        let state = self.inner.lock_state();
        if incoming {
            Ok(state
                .by_target
                .get(&identity.uid)
                .into_iter()
                .flat_map(BTreeMap::values)
                .filter(|permission| {
                    permission.target_package == package_name
                        && (!persisted_only || permission.persisted_mode_flags != 0)
                })
                .map(UriPermissionRecord::snapshot)
                .collect())
        } else {
            Ok(state
                .by_target
                .values()
                .flat_map(BTreeMap::values)
                .filter(|permission| {
                    permission.source_package == package_name
                        && (!persisted_only || permission.persisted_mode_flags != 0)
                })
                .map(UriPermissionRecord::snapshot)
                .collect())
        }
    }

    pub fn persisted_grants_for_target(
        &self,
        package_name: Option<&str>,
        target_user_id: i32,
    ) -> Result<Vec<UriPermissionSnapshot>, UriGrantError> {
        let identity = self
            .inner
            .identity
            .calling_identity()
            .map_err(UriGrantError::Security)?;
        self.permission_source()?
            .enforce_get_granted(identity)
            .map_err(UriGrantError::Security)?;
        let state = self.inner.lock_state();
        Ok(state
            .by_target
            .values()
            .flat_map(BTreeMap::values)
            .filter(|permission| {
                permission.persisted_mode_flags != 0
                    && user_id(permission.target_uid) == target_user_id
                    && package_name.map_or(true, |package| permission.target_package == package)
            })
            .map(UriPermissionRecord::snapshot)
            .collect())
    }

    pub fn clear_persisted_grants_for_target(
        &self,
        package_name: &str,
        target_user_id: i32,
    ) -> Result<(), UriGrantError> {
        let identity = self
            .inner
            .identity
            .calling_identity()
            .map_err(UriGrantError::Security)?;
        self.permission_source()?
            .enforce_clear_granted(identity)
            .map_err(UriGrantError::Security)?;
        self.remove_for_package(Some(package_name), target_user_id, true, true)
    }

    fn caller_not_isolated(
        &self,
        operation: &str,
    ) -> Result<UriGrantCallingIdentity, UriGrantError> {
        let identity = self
            .inner
            .identity
            .calling_identity()
            .map_err(UriGrantError::Security)?;
        if self.user_source()?
            .is_isolated(identity.uid)
            .map_err(UriGrantError::Unavailable)?
        {
            return Err(UriGrantError::Security(format!(
                "isolated process may not call {operation}"
            )));
        }
        Ok(identity)
    }

    fn schedule_persist(&self) -> Result<(), UriGrantError> {
        let weak: Weak<UriGrantsInner> = Arc::downgrade(&self.inner);
        let scheduled = self
            .inner
            .scheduler
            .schedule(
                PERSIST_DELAY_MILLIS,
                Box::new(move || {
                    if let Some(inner) = weak.upgrade() {
                        let authority = NativeUriGrantsAuthority { inner };
                        if let Err(error) = authority.flush_persisted_grants() {
                            *lock_unpoisoned(&authority.inner.last_persistence_error) =
                                Some(error.to_string());
                        }
                    }
                }),
            )
            .map_err(|error| {
                self.inner.lock_state().persist_scheduled = false;
                UriGrantError::Persistence(error)
            })?;
        *lock_unpoisoned(&self.inner.scheduled_write) = Some(scheduled);
        Ok(())
    }

    pub fn flush_persisted_grants(&self) -> Result<(), UriGrantError> {
        let snapshot = {
            let mut state = self.inner.lock_state();
            state.persist_scheduled = false;
            state
                .by_target
                .values()
                .flat_map(BTreeMap::values)
                .filter_map(UriPermissionRecord::persisted)
                .collect::<Vec<_>>()
        };
        lock_unpoisoned(&self.inner.scheduled_write).take();
        self.inner.store.write(&snapshot)
    }

    pub fn last_persistence_error(&self) -> Option<String> {
        lock_unpoisoned(&self.inner.last_persistence_error).clone()
    }
}

fn validate_access_flags(mode_flags: u32) -> Result<(), UriGrantError> {
    if mode_flags == 0 || mode_flags & !ACCESS_MODE_FLAGS != 0 {
        Err(UriGrantError::IllegalArgument(format!(
            "invalid access mode flags 0x{mode_flags:x}"
        )))
    } else {
        Ok(())
    }
}

fn visit_grant_uris(intent: &GrantIntent, calling_uid: u32,
    visit: &mut impl FnMut(i32, &ContentUri) -> Result<(), UriGrantError>)
    -> Result<(), UriGrantError> {
    let hint = if intent.content_user_hint == USER_CURRENT { user_id(calling_uid) }
        else { intent.content_user_hint };
    if let Some(uri) = &intent.data { visit(hint, uri)?; }
    for item in &intent.clip_items {
        match item {
            GrantClipItem::Uri(uri) => visit(hint, uri)?,
            GrantClipItem::Intent(intent) => visit_grant_uris(intent, calling_uid, visit)?,
            GrantClipItem::Neither => {}
        }
    }
    Ok(())
}

fn uri_path(uri: &ContentUri) -> String {
    let encoded = uri.encoded();
    let after_authority = encoded
        .strip_prefix("content://")
        .and_then(|value| value.find('/').map(|index| &value[index..]))
        .unwrap_or("");
    let end = after_authority
        .find(|character| matches!(character, '?' | '#'))
        .unwrap_or(after_authority.len());
    after_authority[..end].to_owned()
}

fn preflight_grant_locked(
    state: &UriGrantState,
    needed: &NeededUriGrants,
    owner: Option<UriPermissionOwnerHandle>,
    providers: &[(GrantUri, String, u32)],
) -> Result<(), UriGrantError> {
    if let Some(owner) = owner {
        let record = state.owners.get(&owner.token_identity).ok_or_else(|| {
            UriGrantError::IllegalArgument("unknown URI permission owner".to_owned())
        })?;
        if record.handle != owner || !record.is_alive() {
            return Err(UriGrantError::OwnerDead);
        }
    }
    for (uri, source_package, _) in providers {
        if let Some(existing) = state
            .by_target
            .get(&needed.target_uid)
            .and_then(|permissions| permissions.get(uri))
        {
            if existing.source_package != *source_package
                || existing.target_package != needed.target_package
            {
                return Err(UriGrantError::Security(
                    "URI grant key changed package ownership".to_owned(),
                ));
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn grant_modes_locked(
    state: &mut UriGrantState,
    target_uid: u32,
    target_package: &str,
    source_package: &str,
    uri: &GrantUri,
    mode_flags: u32,
    owner: Option<UriPermissionOwnerHandle>,
) -> Result<(), UriGrantError> {
    let access = mode_flags & ACCESS_MODE_FLAGS;
    let permission = state
        .by_target
        .entry(target_uid)
        .or_default()
        .entry(uri.clone())
        .or_insert_with(|| {
            UriPermissionRecord::new(
                source_package.to_owned(),
                target_package.to_owned(),
                target_uid,
                uri.clone(),
            )
        });
    if permission.source_package != source_package || permission.target_package != target_package {
        return Err(UriGrantError::Security(
            "URI grant key changed package ownership".to_owned(),
        ));
    }
    if mode_flags & FLAG_GRANT_PERSISTABLE_URI_PERMISSION != 0 {
        permission.persistable_mode_flags |= access;
    }
    if let Some(owner) = owner {
        if access & FLAG_GRANT_READ_URI_PERMISSION != 0 {
            permission.read_owners.insert(owner);
        }
        if access & FLAG_GRANT_WRITE_URI_PERMISSION != 0 {
            permission.write_owners.insert(owner);
        }
    } else {
        permission.global_mode_flags |= access;
    }
    permission.update_modes();
    if let Some(owner) = owner {
        let key = PermissionKey {
            target_uid,
            uri: uri.clone(),
        };
        let owner_record = state.owners.get_mut(&owner.token_identity).ok_or_else(|| {
            UriGrantError::Unavailable(
                "validated URI owner disappeared under authority lock".to_owned(),
            )
        })?;
        if access & FLAG_GRANT_READ_URI_PERMISSION != 0 {
            owner_record.read_permissions.insert(key.clone());
        }
        if access & FLAG_GRANT_WRITE_URI_PERMISSION != 0 {
            owner_record.write_permissions.insert(key);
        }
    }
    Ok(())
}

fn remove_owner_modes_locked(
    state: &mut UriGrantState,
    key: &PermissionKey,
    owner: UriPermissionOwnerHandle,
    mode_flags: u32,
) {
    let remove = if let Some(permission) = state
        .by_target
        .get_mut(&key.target_uid)
        .and_then(|permissions| permissions.get_mut(&key.uri))
    {
        if mode_flags & FLAG_GRANT_READ_URI_PERMISSION != 0 {
            permission.read_owners.remove(&owner);
        }
        if mode_flags & FLAG_GRANT_WRITE_URI_PERMISSION != 0 {
            permission.write_owners.remove(&owner);
        }
        permission.update_modes();
        permission.mode_flags == 0
    } else {
        false
    };
    if let Some(owner_record) = state.owners.get_mut(&owner.token_identity) {
        if mode_flags & FLAG_GRANT_READ_URI_PERMISSION != 0 {
            owner_record.read_permissions.remove(key);
        }
        if mode_flags & FLAG_GRANT_WRITE_URI_PERMISSION != 0 {
            owner_record.write_permissions.remove(key);
        }
    }
    if remove {
        remove_permission(state, key);
    }
}

fn revoke_record_locked(
    state: &mut UriGrantState,
    key: &PermissionKey,
    mode_flags: u32,
    including_owners: bool,
    persist_changed: &mut bool,
) {
    let access = mode_flags & ACCESS_MODE_FLAGS;
    let persistable = mode_flags & FLAG_GRANT_PERSISTABLE_URI_PERMISSION != 0;
    let (read_owners, write_owners, changed, remove) = {
        let Some(permission) = state
            .by_target
            .get_mut(&key.target_uid)
            .and_then(|permissions| permissions.get_mut(&key.uri))
        else {
            return;
        };
        let before = permission.persisted_mode_flags;
        let mut read_owners = BTreeSet::new();
        let mut write_owners = BTreeSet::new();
        if access & FLAG_GRANT_READ_URI_PERMISSION != 0 {
            permission.global_mode_flags &= !FLAG_GRANT_READ_URI_PERMISSION;
            if persistable {
                permission.persistable_mode_flags &= !FLAG_GRANT_READ_URI_PERMISSION;
                permission.persisted_mode_flags &= !FLAG_GRANT_READ_URI_PERMISSION;
            }
            if including_owners {
                read_owners = std::mem::take(&mut permission.read_owners);
            }
        }
        if access & FLAG_GRANT_WRITE_URI_PERMISSION != 0 {
            permission.global_mode_flags &= !FLAG_GRANT_WRITE_URI_PERMISSION;
            if persistable {
                permission.persistable_mode_flags &= !FLAG_GRANT_WRITE_URI_PERMISSION;
                permission.persisted_mode_flags &= !FLAG_GRANT_WRITE_URI_PERMISSION;
            }
            if including_owners {
                write_owners = std::mem::take(&mut permission.write_owners);
            }
        }
        if permission.persisted_mode_flags == 0 {
            permission.persisted_create_time_millis = INVALID_TIME_MILLIS;
        }
        permission.update_modes();
        (
            read_owners,
            write_owners,
            before != permission.persisted_mode_flags,
            permission.mode_flags == 0,
        )
    };
    for owner in read_owners {
        if let Some(record) = state.owners.get_mut(&owner.token_identity) {
            record.read_permissions.remove(key);
        }
    }
    for owner in write_owners {
        if let Some(record) = state.owners.get_mut(&owner.token_identity) {
            record.write_permissions.remove(key);
        }
    }
    *persist_changed |= changed;
    if remove {
        remove_permission(state, key);
    }
}

fn remove_permission(state: &mut UriGrantState, key: &PermissionKey) {
    if let Some(permissions) = state.by_target.get_mut(&key.target_uid) {
        permissions.remove(&key.uri);
        if permissions.is_empty() {
            state.by_target.remove(&key.target_uid);
        }
    }
}

fn prune_persisted_locked(state: &mut UriGrantState, uid: u32) -> bool {
    let Some(permissions) = state.by_target.get(&uid) else {
        return false;
    };
    if permissions.len() < MAX_PERSISTED_URI_GRANTS {
        return false;
    }
    let mut persisted = permissions
        .values()
        .filter(|permission| permission.persisted_mode_flags != 0)
        .map(|permission| {
            (
                permission.persisted_create_time_millis,
                permission.uri.clone(),
            )
        })
        .collect::<Vec<_>>();
    let trim = persisted.len().saturating_sub(MAX_PERSISTED_URI_GRANTS);
    if trim == 0 {
        return false;
    }
    persisted.sort();
    for (_, uri) in persisted.into_iter().take(trim) {
        let key = PermissionKey {
            target_uid: uid,
            uri,
        };
        let remove = if let Some(permission) = state
            .by_target
            .get_mut(&uid)
            .and_then(|permissions| permissions.get_mut(&key.uri))
        {
            permission.persisted_mode_flags = 0;
            permission.persisted_create_time_millis = INVALID_TIME_MILLIS;
            permission.update_modes();
            permission.mode_flags == 0
        } else {
            false
        };
        if remove {
            remove_permission(state, &key);
        }
    }
    true
}

fn mark_persist_locked(state: &mut UriGrantState) -> bool {
    if state.persist_scheduled {
        false
    } else {
        state.persist_scheduled = true;
        true
    }
}

/// Zero-state adapter used by AMS's composite `ContentProviderAccessSource`. It delegates every
/// check to the one shared URI-grants authority and retains no provider, package or grant state.
#[derive(Clone)]
pub struct ContentProviderUriGrantAdapter {
    authority: NativeUriGrantsAuthority,
}

impl ContentProviderUriGrantAdapter {
    pub fn new(authority: NativeUriGrantsAuthority) -> Self {
        Self { authority }
    }

    pub fn check_authority_grant(
        &self,
        calling_uid: u32,
        provider_authorities: &[String],
        source_user_id: i32,
        check_cross_user: bool,
    ) -> Result<bool, String> {
        Ok(self.authority.check_authority_grants(
            calling_uid,
            provider_authorities,
            source_user_id,
            check_cross_user,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_intent::{DataPattern, PatternKind};
    use std::sync::atomic::{AtomicI64, AtomicUsize};
    use std::time::{SystemTime, UNIX_EPOCH};

    const CAMERA_UID: u32 = 10_100;
    const SOCIAL_UID: u32 = 10_101;

    struct Snapshot;

    impl UriGrantPackageSnapshot for Snapshot {
        fn resolve_provider(
            &self,
            authority: &str,
            source_user_id: i32,
            _calling_uid: u32,
        ) -> Result<Option<UriGrantProviderFacts>, String> {
            if authority != "camera" || source_user_id != 0 {
                return Ok(None);
            }
            Ok(Some(UriGrantProviderFacts {
                package_generation: 1,
                package_name: "camera".to_owned(),
                class_name: "CameraProvider".to_owned(),
                authorities: vec!["camera".to_owned()],
                uid: CAMERA_UID,
                exported: true,
                read_permission: Some("camera.read".to_owned()),
                write_permission: Some("camera.write".to_owned()),
                path_permissions: Vec::new(),
                grant_uri_permissions: true,
                force_uri_permissions: false,
                uri_permission_patterns: vec![
                    DataPattern::new(PatternKind::Prefix, "/images").unwrap()
                ],
            }))
        }

        fn package_uid(
            &self,
            package_name: &str,
            user_id: i32,
            _include_uninstalled: bool,
        ) -> Result<Option<u32>, String> {
            Ok((package_name == "social" && user_id == 0).then_some(SOCIAL_UID))
        }
    }

    #[derive(Default)]
    struct Packages {
        implicit: AtomicUsize,
    }

    impl UriGrantPackageSource for Packages {
        fn snapshot(&self) -> Result<Box<dyn UriGrantPackageSnapshot>, String> {
            Ok(Box::new(Snapshot))
        }

        fn grant_implicit_access(
            &self,
            _target_user_id: i32,
            _target_app_id: u32,
            _provider_uid: u32,
            _retain_on_update: bool,
        ) -> Result<(), String> {
            self.implicit.fetch_add(1, Ordering::AcqRel);
            Ok(())
        }
    }

    struct Permissions;

    impl UriGrantPermissionSource for Permissions {
        fn check_uid_permission(&self, permission: &str, uid: u32) -> Result<bool, String> {
            Ok(uid == CAMERA_UID && permission.starts_with("camera."))
        }

        fn check_dynamic_provider_permission(
            &self,
            _uri: &ContentUri,
            _provider_user_id: i32,
            _client_uid: u32,
            _mode_flags: u32,
        ) -> Result<bool, String> {
            Ok(false)
        }

        fn enforce_force_persistable(
            &self,
            _identity: UriGrantCallingIdentity,
        ) -> Result<(), String> {
            Ok(())
        }

        fn enforce_get_granted(&self, _identity: UriGrantCallingIdentity) -> Result<(), String> {
            Ok(())
        }

        fn enforce_clear_granted(&self, _identity: UriGrantCallingIdentity) -> Result<(), String> {
            Ok(())
        }
    }

    struct Users;

    impl UriGrantUserSource for Users {
        fn handle_incoming_user(
            &self,
            _identity: UriGrantCallingIdentity,
            requested_user_id: i32,
            _operation: &str,
        ) -> Result<i32, String> {
            Ok(requested_user_id)
        }

        fn is_isolated(&self, _uid: u32) -> Result<bool, String> {
            Ok(false)
        }
    }

    struct Identity;

    impl UriGrantCallingIdentitySource for Identity {
        fn calling_identity(&self) -> Result<UriGrantCallingIdentity, String> {
            Ok(UriGrantCallingIdentity {
                pid: 123,
                uid: CAMERA_UID,
            })
        }
    }

    struct Clock(AtomicI64);

    impl UriGrantClock for Clock {
        fn wall_time_millis(&self) -> i64 {
            self.0.load(Ordering::Acquire)
        }
    }

    #[derive(Default)]
    struct Scheduler {
        tasks: Mutex<Vec<Box<dyn FnOnce() + Send>>>,
    }

    impl UriGrantPersistenceScheduler for Scheduler {
        fn schedule(
            &self,
            _delay_millis: u64,
            task: Box<dyn FnOnce() + Send>,
        ) -> Result<Box<dyn UriGrantScheduledWrite>, String> {
            lock_unpoisoned(&self.tasks).push(task);
            Ok(Box::new(()))
        }
    }

    struct Token {
        id: u64,
        alive: AtomicBool,
        callback: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    }

    impl Token {
        fn new(id: u64) -> Arc<Self> {
            Arc::new(Self {
                id,
                alive: AtomicBool::new(true),
                callback: Mutex::new(None),
            })
        }

        fn die(&self) {
            self.alive.store(false, Ordering::Release);
            if let Some(callback) = lock_unpoisoned(&self.callback).take() {
                callback();
            }
        }
    }

    impl UriPermissionOwnerToken for Token {
        fn binder_identity(&self) -> u64 {
            self.id
        }

        fn is_alive(&self) -> bool {
            self.alive.load(Ordering::Acquire)
        }

        fn link_death(
            &self,
            callback: Arc<dyn Fn() + Send + Sync>,
        ) -> Result<Option<Box<dyn UriPermissionOwnerDeathRegistration>>, String> {
            *lock_unpoisoned(&self.callback) = Some(callback);
            Ok(Some(Box::new(())))
        }
    }

    fn authority() -> NativeUriGrantsAuthority {
        let root = std::env::temp_dir().join(format!(
            "native-uri-authority-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        NativeUriGrantsAuthority::new(
            Arc::new(Packages::default()),
            Arc::new(Permissions),
            Arc::new(Users),
            Arc::new(Identity),
            Arc::new(Clock(AtomicI64::new(1_000))),
            Arc::new(Scheduler::default()),
            UriGrantsStore::for_data_root(root, true),
        )
    }

    #[test]
    fn overlapping_owner_death_preserves_other_capability_and_rejects_aba() {
        let authority = authority();
        let first = Token::new(1);
        let second = Token::new(2);
        let first_handle = authority.register_owner("activity", first.clone()).unwrap();
        let second_handle = authority.register_owner("service", second.clone()).unwrap();
        let uri = GrantUri::new(
            0,
            ContentUri::parse("content://camera/images/1").unwrap(),
            FLAG_GRANT_READ_URI_PERMISSION,
        )
        .unwrap();
        let needed = NeededUriGrants {
            target_package: "social".to_owned(),
            target_uid: SOCIAL_UID,
            mode_flags: FLAG_GRANT_READ_URI_PERMISSION,
            uris: BTreeSet::from([uri.clone()]),
        };
        authority
            .grant_unchecked(&needed, Some(first_handle))
            .unwrap();
        authority
            .grant_unchecked(&needed, Some(second_handle))
            .unwrap();
        first.die();
        assert!(authority.check_uri_permission(&uri, SOCIAL_UID, FLAG_GRANT_READ_URI_PERMISSION));
        assert!(authority.remove_owner(first_handle).is_err());
        second.die();
        assert!(!authority.check_uri_permission(&uri, SOCIAL_UID, FLAG_GRANT_READ_URI_PERMISSION));
    }

    #[test]
    fn mixed_clip_validation_is_atomic_on_disallowed_provider() {
        let authority = authority();
        let request = GrantIntent {
            mode_flags: FLAG_GRANT_READ_URI_PERMISSION,
            content_user_hint: 0,
            data: Some(ContentUri::parse("content://camera/images/1").unwrap()),
            clip_items: vec![GrantClipItem::Uri(
                ContentUri::parse("content://camera/private/2").unwrap(),
            )],
        };
        assert!(authority
            .check_grant_from_intent(CAMERA_UID, "social", 0, &request)
            .is_err());
        assert!(!authority.check_uri_permission(
            &GrantUri::new(
                0,
                ContentUri::parse("content://camera/images/1").unwrap(),
                0
            )
            .unwrap(),
            SOCIAL_UID,
            FLAG_GRANT_READ_URI_PERMISSION
        ));
    }
}

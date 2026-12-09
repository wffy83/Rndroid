// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/Computer.java
// Copyright (C) 2021 The Android Open Source Project

//! PMS's shared snapped Computer path. LiveComputer is not represented by this type.
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

use super::{PackageSnapshot, PackageSnapshotAuthority};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
#[path = "installed_applications.rs"]
pub(crate) mod installed_applications;
#[path = "installed_packages.rs"]
mod installed_packages;
#[path = "resource_activities.rs"]
mod resource_activities;
#[path = "sms_application_query.rs"]
mod sms_application_query;

pub(crate) struct Computer {
    pub(crate) state: PackageSnapshot,
    // Original snapped reference, not a live read of PMS's field. Install/session consumers
    // remain incomplete and must consume this reference when their existing diagnostic gates close.
    #[allow(dead_code)]
    pub(crate) external_sources_policy:
        Option<native_package_manager_internal_client::ExternalSourcesPolicyRef>,
    version: i32,
    used: AtomicI32,
}

pub(crate) struct ComputerSnapshots {
    pending: Arc<AtomicI32>,
    // Reference loads/stores only; never held across mLock, cloning or callbacks.
    current: Mutex<Option<Arc<Computer>>>,
    snapshot_lock: Mutex<()>,
}
impl ComputerSnapshots {
    pub(crate) fn new(pending: Arc<AtomicI32>) -> Self {
        Self {
            pending,
            current: Mutex::new(None),
            snapshot_lock: Mutex::new(()),
        }
    }
    fn current(&self) -> Option<Arc<Computer>> {
        self.current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
    fn use_snapshot(snapshot: Arc<Computer>) -> Arc<Computer> {
        snapshot.used.fetch_add(1, Ordering::SeqCst);
        snapshot
    }
    fn capture(
        owner: &PackageSnapshotAuthority,
        version: i32,
    ) -> Result<Arc<Computer>, String> {
        let state = owner
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?
            .clone();
        #[cfg(target_os = "android")]
        let state = {
            let mut state = state;
            state.instant_app_installer = state.instant_app_installer.as_ref()
                .map(super::instant_app_installer::InstantAppInstallerFields::snapped);
            state
        };
        let external_sources_policy = owner
            .external_sources_policy
            .read()
            .expect("PMS external sources policy field")
            .clone();
        Ok(Arc::new(Computer {
            state,
            external_sources_policy,
            version,
            used: AtomicI32::new(0),
        }))
    }
    fn rebuild(
        &self,
        owner: &PackageSnapshotAuthority,
        version: i32,
    ) -> Result<Arc<Computer>, String> {
        let snapshot = Self::capture(owner, version)?;
        let previous = {
            self.current
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .replace(snapshot.clone())
        };
        // Releasing the last reader can destroy the old payload; do not do that
        // while holding the reference-publication lock.
        drop(previous);
        Ok(Self::use_snapshot(snapshot))
    }
    /// ApplicationInfo's existing point-in-time query, with a fresh view under mLock.
    /// Unlike snapshotComputer(false), the Java default bypasses the cached Computer
    /// when mLock is already held: live state may be changed before invalidation.
    /// Keep this Native query's existing owned point-read in that case, without
    /// publishing an in-progress transaction or holding a read guard across callbacks.
    pub(crate) fn for_application_info(
        &self,
        owner: &PackageSnapshotAuthority,
    ) -> Result<Arc<Computer>, String> {
        if owner.mutation_lock.inner.is_owned_by_current_thread() {
            return Self::capture(owner, self.pending.load(Ordering::SeqCst))
                .map(Self::use_snapshot);
        }
        self.unfiltered(owner)
    }
    /// snapshotComputer(false): an already-held mLock must not acquire mSnapshotLock.
    pub(crate) fn unfiltered(
        &self,
        owner: &PackageSnapshotAuthority,
    ) -> Result<Arc<Computer>, String> {
        let holding_package_lock = owner.mutation_lock.inner.is_owned_by_current_thread();
        let old = self.current();
        let version = self.pending.load(Ordering::SeqCst);
        if let Some(old) = old.filter(|old| old.version == version) {
            return Ok(Self::use_snapshot(old));
        }
        if holding_package_lock {
            return self.rebuild(owner, version);
        }
        let _snapshot_lock = self
            .snapshot_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let old = self.current();
        let version = self.pending.load(Ordering::SeqCst);
        if let Some(old) = old.filter(|old| old.version == version) {
            return Ok(Self::use_snapshot(old));
        }
        owner.mutation_lock.with_lock(|| {
            let old = self.current();
            let version = self.pending.load(Ordering::SeqCst);
            if let Some(old) = old.filter(|old| old.version == version) {
                return Ok(Self::use_snapshot(old));
            }
            self.rebuild(owner, version)
        })
    }
}

impl Computer {
    /// The Property predicate is getPackageStateForInstalledAndFiltered, not an
    /// installed ApplicationInfo query: a Setting without a live parsed package
    /// still reaches the original including-uninstalled visibility predicate.
    #[cfg(target_os = "android")]
    pub(crate) fn property_package_is_filtered(&self, package: &[u16],
        calling_uid: i32, user_id: i32)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::CallbackFailure;
        let Ok(package) = String::from_utf16(package) else { return Ok(true); };
        let binder_caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        let name = self.state.resolve_internal_package_name(&package, None,
            binder_caller.calling_uid() as i32).map_err(|error|
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, error)))?;
        if self.state.settings.package(&name).is_none() { return Ok(true); }
        let visibility = self.state.visibility()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        visibility.filter_app_access(&name, calling_uid, user_id as u32, true)
            .map_err(CallbackFailure::new)
    }

    /// PackageManagerInternalBase.forEachInstalledPackage snapshots once, then walks
    /// `Computer.getPackageStates().valueAt()` in Settings ArrayMap order. Parsed-package
    /// presence and per-user installation are checked just before each synchronous callback.
    pub(crate) fn for_each_installed_package<E>(
        &self,
        user_id: i32,
        mut action: impl FnMut(i32, bool) -> Result<(), E>,
    ) -> Result<(), E> {
        let snapshot = &self.state;
        for (name, setting) in snapshot.settings.packages_in_array_map_order() {
            let package = snapshot
                .manifests
                .as_ref()
                .and_then(|packages| packages.package(name))
                .or_else(|| {
                    snapshot
                        .active_apex_manifests
                        .as_ref()
                        .and_then(|packages| packages.package(name))
                });
            let Some(package) = package else { continue; };
            let installed = u32::try_from(user_id)
                .ok()
                .and_then(|user| snapshot.user_states.state(user, name))
                .unwrap_or_default()
                .installed;
            if installed {
                action(setting.app_id() as i32, package.shared_user_id.is_some())?;
            }
        }
        Ok(())
    }

    /// API-34 `PackageManagerInternalBase.getPackage(uid)` on this one snapped Computer.
    /// The system caller is not instant and bypasses AppsFilter. Keep the queried user's
    /// component when SDK-sandbox normalization replaces only the appId, and stop at the first
    /// installed member whose parsed AndroidPackage exists; unrelated metadata is not read.
    pub(crate) fn package_for_uid_internal(&self, uid: i32) -> binder::Result<Option<String>> {
        let user_id = uid / 100_000;
        let normalized_uid = if crate::native_package_state::uid_state::is_sdk_sandbox_uid(uid) {
            self.state
                .uid_owners
                .base_sdk_sandbox_uid()
                .map_err(|error| super::remote_error(&error.to_string()))?
        } else {
            uid
        };
        let app_id = normalized_uid % 100_000;
        let Ok(app_id) = u32::try_from(app_id) else { return Ok(None); };
        let Ok(user_id) = u32::try_from(user_id) else { return Ok(None); };
        let is_shared = self.state.settings.shared_user_name(app_id).is_some();
        for name in self
            .state
            .settings
            .active_package_names_for_app_id_in_membership_order(app_id)
        {
            let Some(setting) = self.state.settings.package(&name) else { continue; };
            if setting.has_shared_user() != is_shared
                || !self
                    .state
                    .user_states
                    .state(user_id, &name)
                    .unwrap_or_default()
                    .installed
            {
                continue;
            }
            if self
                .state
                .manifests
                .as_ref()
                .and_then(|manifests| manifests.package(&name))
                .is_some()
            {
                return Ok(Some(name));
            }
        }
        Ok(None)
    }

    /// Shared ComputerEngine.getPackageUidInternal body. Public callers retain their actual
    /// Binder UID; only the original PMI entry supplies SYSTEM_UID. No metadata-wide lookup.
    pub(crate) fn package_uid_internal(
        &self,
        package_name: Option<&str>,
        flags: i64,
        user: i32,
        calling_uid: i32,
    ) -> binder::Result<i32> {
        let snapshot = &self.state;
        let Some(package_name) = package_name else { return Ok(-1); };
        let manifests = snapshot
            .manifests
            .as_ref()
            .ok_or_else(|| super::remote_error("Package manifest authority unavailable"))?;
        let package = snapshot.settings.package(package_name);
        let matches = |package: &crate::native_package_state::settings::PackageSettingRecord| {
            flags & 0x0010_0000 == 0 || package.is_system()
        };
        let uid = |app_id: u32| {
            user.wrapping_mul(100_000)
                .wrapping_add((app_id as i32) % 100_000)
        };
        if manifests.package(package_name).is_some() {
            if let Some(package) = package.filter(|package| matches(package)) {
                let name = snapshot
                    .resolve_internal_package_name(package_name, None, calling_uid)
                    .map_err(|error| super::remote_error(&error))?;
                if let Some(resolved) = snapshot.settings.package(&name) {
                    if snapshot
                        .user_states
                        .state(user as u32, resolved.name())
                        .unwrap_or_default()
                        .installed
                        && !snapshot
                            .visibility()?
                            .filter_app_access(resolved.name(), calling_uid, user as u32, false)
                            .map_err(|error| super::remote_error(&error.to_string()))?
                    {
                        return Ok(uid(package.app_id()));
                    }
                }
            }
        }
        if flags & (0x0000_2000 | 0x0040_0000) != 0 {
            if let Some(package) = package.filter(|package| matches(package)) {
                if !snapshot
                    .visibility()?
                    .filter_app_access(package.name(), calling_uid, user as u32, false)
                    .map_err(|error| super::remote_error(&error.to_string()))?
                {
                    return Ok(uid(package.app_id()));
                }
            }
        }
        Ok(-1)
    }
}

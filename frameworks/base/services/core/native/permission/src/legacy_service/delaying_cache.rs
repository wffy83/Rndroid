// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! DefaultPermissionGrantPolicy's call-local DelayingPackageManagerCache (API 34).
//! Permission and Package remain the authorities. This stages only the original policy's
//! per-UID changes; it is neither persistent state nor an all-or-nothing transaction.

use super::{DefaultPermissionPolicyError as Error, LegacyPermissionEnvironment};
use crate::native_permission_manager::owner::{PermissionCaller, PermissionManagerOwner, PermissionOwnerError};
use binder::ThreadState;
use native_framework::native_context_abi::PackageManagerRef;
use crate::native_permission_client::DefaultPermissionPackageFacts;
use crate::native_permission_state::state::{PermissionDefinition,
    FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT,
    FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT,
    FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT, PERMISSION_GRANTED};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

const RESTRICTION_EXEMPT: u32 = FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT
    | FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT | FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT;

pub(super) struct PolicyPackage {
    pub name: String,
    pub facts: DefaultPermissionPackageFacts,
    // Original PackageInfo array keeps its length when entries are replaced with null.
    // Retaining only matching names must not suppress the next group's PackageInfo query.
    pub had_requested_permissions: bool,
}

impl PolicyPackage {
    pub fn new(name: String, facts: DefaultPermissionPackageFacts) -> Self {
        let had_requested_permissions = !facts.requested_permissions.is_empty();
        Self { name, facts, had_requested_permissions }
    }
}

// PackageInfo objects are shared within this one synchronous policy call. In particular,
// mutating requestedPermissions must be visible through both package and permission caches.
pub(super) type CachedPackage = Rc<RefCell<PolicyPackage>>;

struct PermissionState {
    name: String,
    requesting_package: CachedPackage,
    user: u32,
    // Flags and granted state are independently lazy; neither query initializes the other.
    flags: Option<(u32, u32)>,
    granted: Option<(bool, bool)>,
}

struct UserPackageManager(PackageManagerRef);

impl Drop for UserPackageManager {
    fn drop(&mut self) {
        if self.0.data.is_null() { return; }
        if let Some(release) = self.0.release {
            // SAFETY: the factory transfers this owned handle exactly once. Its allocating
            // Framework image supplies release and retains the Context until this call.
            unsafe { release(self.0.data) };
        }
    }
}

pub(super) struct DelayingPackageManagerCache<'a> {
    owner: &'a PermissionManagerOwner,
    environment: &'a dyn LegacyPermissionEnvironment,
    // SparseArray traverses signed UID order; valid Android full UIDs are nonnegative.
    permissions: BTreeMap<i32, Vec<PermissionState>>,
    user_contexts: BTreeMap<u32, UserPackageManager>,
    permission_infos: BTreeMap<String, Option<PermissionDefinition>>,
    package_infos: BTreeMap<String, Option<CachedPackage>>,
}

fn caller() -> PermissionCaller {
    PermissionCaller { uid: ThreadState::get_calling_uid(), pid: ThreadState::get_calling_pid() }
}

impl<'a> DelayingPackageManagerCache<'a> {
    pub fn new(owner: &'a PermissionManagerOwner, environment: &'a dyn LegacyPermissionEnvironment)
        -> Self
    {
        Self { owner, environment, permissions: BTreeMap::new(), user_contexts: BTreeMap::new(),
            permission_infos: BTreeMap::new(), package_infos: BTreeMap::new() }
    }

    pub fn add_package_info(&mut self, name: String, facts: DefaultPermissionPackageFacts)
        -> CachedPackage
    {
        let package = Rc::new(RefCell::new(PolicyPackage::new(name.clone(), facts)));
        self.package_infos.insert(name, Some(package.clone()));
        package
    }

    pub fn package_info(&mut self, name: Option<&str>) -> Result<Option<CachedPackage>, Error> {
        let Some(name) = name else { return Ok(None); };
        if let Some(package) = self.package_infos.get(name) { return Ok(package.clone()); }
        let facts = self.environment.default_permission_package_facts(name).map_err(Error::Binder)?;
        let package = facts.map(|(canonical_name, facts)|
            Rc::new(RefCell::new(PolicyPackage::new(canonical_name, facts))));
        if package.is_none() { log::error!("Package not found: {name}"); }
        // Missing metadata is cached, but an authority failure is never cached as absence.
        self.package_infos.insert(name.to_owned(), package.clone());
        Ok(package)
    }

    pub fn permission_info(&mut self, name: &str) -> Result<Option<PermissionDefinition>, Error> {
        if let Some(info) = self.permission_infos.get(name) { return Ok(info.clone()); }
        let info = self.owner.permission_definition(caller(), name, "android")
            .map_err(Error::Permission)?;
        if info.is_none() { log::warn!("Permission not found: {name}"); }
        self.permission_infos.insert(name.to_owned(), info.clone());
        Ok(info)
    }

    pub fn system_package_info(&mut self, name: Option<&str>) -> Result<Option<CachedPackage>, Error> {
        Ok(self.package_info(name)?.filter(|package| package.borrow().facts.system))
    }

    fn state(&mut self, permission: &str, package: &CachedPackage, user: u32)
        -> Result<&mut PermissionState, Error>
    {
        let app_id = package.borrow().facts.app_id;
        let uid = user.checked_mul(100_000).and_then(|base| base.checked_add(app_id))
            .and_then(|uid| i32::try_from(uid).ok())
            .ok_or_else(|| Error::InvalidArgument("Default permission UID exceeds Android range".to_owned()))?;
        let states = self.permissions.entry(uid).or_default();
        let index = match states.iter().position(|state| state.name == permission) {
            Some(index) => index,
            None => {
                let hash = super::default_exceptions::java_hash(permission);
                let index = states.partition_point(|state|
                    super::default_exceptions::java_hash(&state.name) <= hash);
                states.insert(index, PermissionState { name: permission.to_owned(),
                    requesting_package: package.clone(), user, flags: None, granted: None });
                index
            }
        };
        let state = &mut states[index];
        // Original shared-UID correction: keep the first package unless it does not request
        // this permission and the new package does. Do not duplicate state per package.
        let replace = !state.requesting_package.borrow().facts.requested_permissions
            .iter().any(|name| name == permission)
            && package.borrow().facts.requested_permissions.iter().any(|name| name == permission);
        if replace { state.requesting_package = package.clone(); }
        Ok(state)
    }

    pub fn permission_flags(&mut self, permission: &str, package: &CachedPackage, user: u32)
        -> Result<u32, Error>
    {
        let owner = self.owner;
        let state = self.state(permission, package, user)?;
        if let Some((_, flags)) = state.flags { return Ok(flags); }
        let flags = owner.permission_flags(caller(), &state.requesting_package.borrow().name,
            permission, user).map_err(Error::Permission)?;
        state.flags = Some((flags, flags));
        Ok(flags)
    }

    pub fn update_permission_flags(&mut self, permission: &str, package: &CachedPackage,
        user: u32, mask: u32, values: u32) -> Result<(), Error>
    {
        let flags = self.permission_flags(permission, package, user)?;
        let state = self.state(permission, package, user)?;
        state.flags.as_mut().expect("flags initialized above").1 = (flags & !mask) | (values & mask);
        Ok(())
    }

    pub fn is_granted(&mut self, permission: &str, package: &CachedPackage, user: u32)
        -> Result<bool, Error>
    {
        let package_name = {
            let state = self.state(permission, package, user)?;
            if let Some((_, granted)) = state.granted { return Ok(granted); }
            let name = state.requesting_package.borrow().name.clone();
            name
        };
        if let std::collections::btree_map::Entry::Vacant(entry) = self.user_contexts.entry(user) {
            let manager = self.environment.default_permission_user_package_manager(user)
                .map_err(Error::Binder)?.ok_or_else(|| Error::Binder(binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER, Some("Context PackageManager is null"))))?;
            let manager = UserPackageManager(manager);
            if manager.0.data.is_null() || manager.0.release.is_none() || manager.0.check_permission.is_none() {
                return Err(Error::Authority("Invalid owned Context PackageManager handle".to_owned()));
            }
            entry.insert(manager);
        }
        let manager = &self.user_contexts[&user].0;
        // SAFETY: the allocating Context supplies the matched callback and owned handle,
        // retained in user_contexts throughout this synchronous check and until cache drop.
        let granted = unsafe { native_framework::native_context_abi::check_package_permission(manager.data,
            manager.check_permission.expect("validated Context callback"), Some(permission),
            Some(&package_name)) }.map_err(Error::Binder)? == PERMISSION_GRANTED;
        self.state(permission, package, user)?.granted = Some((granted, granted));
        Ok(granted)
    }

    pub fn set_granted(&mut self, permission: &str, package: &CachedPackage, user: u32,
        granted: bool) -> Result<(), Error>
    {
        self.is_granted(permission, package, user)?;
        self.state(permission, package, user)?.granted.as_mut()
            .expect("grant state initialized above").1 = granted;
        Ok(())
    }

    pub fn apply(&self) -> Result<(), Error> {
        use native_framework::native_package_framework_cache as package_cache;
        package_cache::cork_package_info_cache()
            .map_err(|code| Error::Authority(format!("PackageInfo cork failed: {code}")))?;
        for (uid, states) in &self.permissions {
            for state in states {
                match state.apply(self.owner) {
                    Ok(()) => {},
                    Err(PermissionOwnerError::InvalidArgument(message)
                        | PermissionOwnerError::UnknownPackage(message)) => {
                        log::warn!("Cannot set permission {} of uid {}: {}", state.name, uid, message);
                    }
                    Err(error) => return Err(Error::Permission(error)),
                }
            }
        }
        // AOSP does not put uncork in finally: non-IllegalArgument failures leave this loop
        // immediately. Do not replace that behavior with a scope guard or transactional rollback.
        package_cache::uncork_package_info_cache()
            .map_err(|code| Error::Authority(format!("PackageInfo uncork failed: {code}")))
    }
}

impl PermissionState {
    fn apply(&self, owner: &PermissionManagerOwner) -> Result<(), PermissionOwnerError> {
        let package = self.requesting_package.borrow();
        let (add, remove) = self.flags.map_or((0, 0), |(original, new)|
            (new & !original, original & !new));
        if remove != 0 {
            owner.update_permission_flags(caller(), &package.name, &self.name, self.user, remove, 0, true)?;
        }
        if add & RESTRICTION_EXEMPT != 0 {
            owner.update_permission_flags(caller(), &package.name, &self.name, self.user,
                add & RESTRICTION_EXEMPT, u32::MAX, true)?;
        }
        if let Some((original, new)) = self.granted {
            if new != original {
                if new {
                    owner.grant_runtime_permission(caller(), &package.name, &self.name, self.user)?;
                } else {
                    owner.revoke_runtime_permission(caller(), &package.name, &self.name, self.user, None)?;
                }
            }
        }
        if add & !RESTRICTION_EXEMPT != 0 {
            owner.update_permission_flags(caller(), &package.name, &self.name, self.user,
                add & !RESTRICTION_EXEMPT, u32::MAX, true)?;
        }
        Ok(())
    }
}

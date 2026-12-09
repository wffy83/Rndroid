// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ShortcutServiceInternal launcher reads, on the same User/Package state.
#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(target_os = "android")]
use native_framework::native_array_set;

use super::*;

pub(super) struct NonPersistentUser {
    host_packages: crate::native_shortcut_state::ShortcutStringMap<String>,
    host_package_set: native_array_set::StringSet,
}
impl NonPersistentUser {
    fn new() -> Self {
        Self { host_packages: crate::native_shortcut_state::ShortcutStringMap::new(), host_package_set: native_array_set::StringSet::new() }
    }
}

impl ShortcutAuthority {
    pub fn set_shortcut_host_package(&self, kind: &str, package: Option<&str>, user: u32) {
        let _monitor = self.non_persistent_monitor.enter();
        let mut users = lock(&self.non_persistent_users);
        let fields = users.entry(user).or_insert_with(NonPersistentUser::new);
        match package {
            Some(package) => { fields.host_packages.insert(kind.into(), package.into()); },
            None => { fields.host_packages.remove(kind); },
        }
        fields.host_package_set.clear();
        for package in fields.host_packages.values() { fields.host_package_set.add(package.clone()); }
    }

    fn can_see_any_pinned_original(&self, caller: CallerIdentity, package: &str, user: u32)
        -> Result<bool, ShortcutError> {
        if self.boot.has_access_shortcuts(caller)? { return Ok(true); }
        let _monitor = self.non_persistent_monitor.enter();
        let mut users = lock(&self.non_persistent_users);
        Ok(users.entry(user).or_insert_with(NonPersistentUser::new).host_package_set.contains(package))
    }

    /// Original LocalService method has no package-UID verification of its own.
    /// LauncherApps verifies the caller before entering this same owner.
    pub fn has_shortcut_host_permission_original(&self, caller: CallerIdentity, package: &str,
        user: u32) -> Result<bool, ShortcutError> {
        if self.can_see_any_pinned_original(caller, package, user)? { return Ok(true); }
        let start = self.boot.stat_start_time();
        let result = (|| {
            let _monitor = self.owner_lock.enter();
            self.throw_if_user_locked_l(user)?;
            Ok(self.default_launcher_original(user)?.as_deref() == Some(package))
        })();
        self.boot.log_duration_stat(4, start)?;
        result
    }

    fn default_launcher_original(&self, user: u32) -> Result<Option<String>, ShortcutError> {
        let start = self.boot.stat_start_time();
        let result = {
            let _identity = native_binder_process::BinderCallingIdentity::clear();
            (|| {
                let _monitor = self.owner_lock.enter();
                self.throw_if_user_locked_l(user)?;
                self.ensure_user_loaded(user)?;
                let fields = lock(&self.state).users[&user].clone();
                if let Some(cached) = fields.fields().cached_launcher.clone() { return Ok(Some(cached)); }
                let home_start = self.boot.stat_start_time();
                let launcher = self.boot.home_role_holder(user)?;
                self.boot.log_duration_stat(0, home_start)?;
                if let Some(launcher) = &launcher { fields.fields().cached_launcher = Some(launcher.clone()); }
                else { self.boot.log_package_error(&format!("Default launcher not found. user: {user}"))?; }
                Ok(launcher)
            })()
        }; // Original finally restores identity before recording duration.
        self.boot.log_duration_stat(16, start)?;
        result
    }

    fn launcher_for_read(&self, package: &str, target: u32, launcher_user: u32)
        -> Result<ShortcutUserObject, ShortcutError> {
        self.ensure_user_loaded(target)?;
        let user = lock(&self.state).users[&target].clone();
        let key = (launcher_user, package.to_owned());
        let exists = user.fields().launchers.contains_key(&key);
        if !exists {
            // ShortcutLauncher (unlike ShortcutPackage) does not query package UID
            // or allocate its own background executor in the original constructor.
            user.fields().launchers.insert(key.clone(), ShortcutLauncher::new(package.into(), launcher_user, target));
        }
        // Existing getLauncherShortcuts and the explicit following caller each
        // attempt restore. The first original non-shadow branch is a true NOP.
        let attempts = if exists { 2 } else { 1 };
        for _ in 0..attempts {
            let shadow = user.fields().launchers[&key].package_info.shadow;
            if shadow {
                if !self.boot.is_package_installed(package, launcher_user as i32)? { continue; }
                return Err(ShortcutError::Dependency("NativeBoundary: selected restored Launcher signature/restore supply is not paired".into()));
            }
        }
        Ok(user)
    }

    /// Original LocalService.getShortcuts. Only LauncherApps' selected default
    /// query shapes enter here; no ShortcutEnvironment/APP-local substitute.
    pub fn get_shortcuts_original(&self, caller: CallerIdentity, package: &str,
        launcher_user: u32, target: u32, query_package: Option<&str>, flags: u32) -> Result<Vec<ShortcutInfo>, ShortcutError> {
        if !matches!(flags, 2 | 6 | 11 | 1055) {
            return Err(ShortcutError::Dependency("NativeBoundary: unselected Shortcut query shape is not paired".into()));
        }
        let clone_flags = if flags & GET_KEY_FIELDS_ONLY != 0 { CLONE_REMOVE_NON_KEY_INFO }
            else { CLONE_REMOVE_FOR_LAUNCHER };
        let _monitor = self.owner_lock.enter();
        self.throw_if_user_locked_l(target)?;
        self.throw_if_user_locked_l(launcher_user)?;
        let user = self.launcher_for_read(package, target, launcher_user)?;
        // Original forAllPackages is ArrayMap forward order; Package.forEachShortcut
        // walks its own ArrayMap backwards. Keep the service monitor, not storage
        // Mutex guards, across restore and permission owner calls.
        let packages = if let Some(package) = query_package { vec![package.to_owned()] }
            else { user.fields().packages.values().map(|package|
                package.fields().package_name.clone()).collect::<Vec<_>>() };
        let mut result = Vec::new();
        for name in packages {
            self.attempt_restore_package(target, &name)?;
            let current = user.fields().packages.get(&name).cloned();
            let Some(current) = current else { continue; };
            let can_access_all = self.can_see_any_pinned_original(caller, package, launcher_user)?;
            let pinned_by_any = can_access_all && flags & MATCH_PINNED_BY_ANY_LAUNCHER != 0;
            let _package_monitor = current.monitor().enter();
            if current.fields().package_info.shadow { continue; }
            // findAll obtains the same launcher again, including its existing
            // getLauncherShortcuts restore attempt before reading pinned IDs.
            let key = (launcher_user, package.to_owned());
            let launcher_shadow = user.fields().launchers[&key].package_info.shadow;
            if launcher_shadow && self.boot.is_package_installed(package, launcher_user as i32)? {
                return Err(ShortcutError::Dependency("NativeBoundary: selected Launcher restore is not paired".into()));
            }
            let pinned = user.fields().launchers[&key].pinned_shortcuts.get(&(target, name.clone())).cloned();
            let shortcuts={let fields=current.fields();
                fields.shortcuts.values().rev().cloned().collect::<Vec<_>>()};
            for info in shortcuts {
                let pinned_by_caller = pinned.as_ref().map_or(false, |ids| ids.contains(&info.id()));
                if !pinned_by_any && info.is_floating() && !info.has_flags(FLAG_CACHED_ALL) && !pinned_by_caller { continue; }
                let mut info=info.clone_filtered(clone_flags)?;
                if !pinned_by_any && !pinned_by_caller { info.fields_mut().flags &= !FLAG_PINNED; }
                if info.last_changed_timestamp() < 0 { continue; } // Default changedSince=0.
                if (flags & MATCH_DYNAMIC != 0 && info.has_flags(FLAG_DYNAMIC))
                    || ((flags & MATCH_PINNED != 0 || pinned_by_any) && info.has_flags(FLAG_PINNED))
                    || (flags & MATCH_MANIFEST != 0 && info.has_flags(FLAG_MANIFEST))
                    || (flags & MATCH_CACHED != 0 && info.has_flags(FLAG_CACHED_ALL)) {
                    if !pinned_by_caller { info.fields_mut().flags &= !FLAG_PINNED; }
                    result.push(info);
                }
            }
        }
        // Original setReturnedByServer only after the entire read completes.
        for info in result.iter_mut().rev() { info.fields_mut().flags |= FLAG_RETURNED_BY_SERVICE; }
        Ok(result)
    }
}

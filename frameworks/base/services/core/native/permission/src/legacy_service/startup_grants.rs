// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original default-policy grant/revoke algorithms using the one call-local delayed cache.
//! Startup must call all four phases before apply; these methods do not commit individually.

use super::{DefaultPermissionPolicyError as Error, NativeDefaultPermissionGrantPolicy};
use super::delaying_cache::{CachedPackage, DelayingPackageManagerCache};
mod system_handlers;
use crate::native_permission_state::state::{
    FLAG_PERMISSION_GRANTED_BY_DEFAULT as DEFAULT,
    FLAG_PERMISSION_POLICY_FIXED as POLICY_FIXED,
    FLAG_PERMISSION_SYSTEM_FIXED as SYSTEM_FIXED,
    FLAG_PERMISSION_USER_SET as USER_SET,
    FLAG_PERMISSION_USER_FIXED as USER_FIXED,
    FLAG_PERMISSION_REVIEW_REQUIRED as REVIEW_REQUIRED,
    FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT as SYSTEM_EXEMPT,
    FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT as INSTALLER_EXEMPT,
    FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT as UPGRADE_EXEMPT,
};

struct GrantOptions {
    system_fixed: bool,
    ignore_system_package: bool,
    whitelist_restricted: bool,
}

impl NativeDefaultPermissionGrantPolicy {
    /// Original LegacyPermissionManagerInternal entry. All phases share one cache and only
    /// the final apply mutates permissions; no Handler hop, identity clear or once-only gate.
    pub(in crate::native_permission_manager) fn grant_default_permissions(&self, user: u32) -> Result<(), String> {
        let grant = || -> Result<(), Error> {
            let mut pm = DelayingPackageManagerCache::new(&self.owner, self.environment.as_ref());
            self.grant_permissions_to_sys_components_and_priv_apps(&mut pm, user)?;
            self.grant_default_system_handler_permissions(&mut pm, user)?;
            self.grant_signature_apps_notification_permissions(&mut pm, user)?;
            self.grant_default_permission_exceptions(&mut pm, user)?;
            pm.apply()
        };
        grant().map_err(|error| error.to_string())
    }

    fn grant_permissions_to_sys_components_and_priv_apps(&self,
        pm: &mut DelayingPackageManagerCache<'_>, user: u32) -> Result<(), Error> {
        log::info!("Granting permissions to platform components for user {user}");
        let packages = self.environment.default_permission_packages().map_err(Error::Binder)?;
        let mut cached = Vec::with_capacity(packages.len());
        for (name, facts) in packages {
            // Cache each PackageInfo at its original iteration, not all packages in advance.
            let package = pm.add_package_info(name.clone(), facts.clone());
            cached.push(package.clone());
            if !super::is_sys_component_or_persistent_platform_priv_app(
                self.environment.as_ref(), &name, &facts, Some(pm))?
                || facts.target_sdk_version < 23 || !package.borrow().had_requested_permissions {
                continue;
            }
            self.grant_runtime_permissions_for_system_package(pm, &package, None, user)?;
        }
        // Undo R's fixed READ_PHONE_STATE grant, keeping the original short-circuit query
        // order. The source does not add a system-app condition to this second loop.
        for package in cached {
            let (name, facts, has_requests) = {
                let package = package.borrow();
                (package.name.clone(), package.facts.clone(), package.had_requested_permissions)
            };
            if facts.target_sdk_version < 23 || !has_requests
                || !pm.is_granted(super::READ_PRIVILEGED_PHONE_STATE, &package, user)?
                || !pm.is_granted(super::READ_PHONE_STATE, &package, user)?
                || super::is_sys_component_or_persistent_platform_priv_app(
                    self.environment.as_ref(), &name, &facts, Some(pm))? { continue; }
            pm.update_permission_flags(super::READ_PHONE_STATE, &package, user, SYSTEM_FIXED, 0)?;
        }
        Ok(())
    }

    fn grant_signature_apps_notification_permissions(&self,
        pm: &mut DelayingPackageManagerCache<'_>, user: u32) -> Result<(), Error> {
        log::info!("Granting Notification permissions to platform signature apps for user {user}");
        // This is a fresh original installed-package query, not the first phase's list or
        // PMS.isPlatformSigned lineage predicate. Do not replace entries in pm's cache here.
        for (name, facts) in self.environment.default_permission_packages().map_err(Error::Binder)? {
            if !facts.system || !facts.platform_signed { continue; }
            let package = std::rc::Rc::new(std::cell::RefCell::new(
                super::delaying_cache::PolicyPackage::new(name, facts)));
            self.grant_runtime_permissions_for_system_package(pm, &package,
                Some(super::NOTIFICATION_PERMISSIONS), user)?;
        }
        Ok(())
    }

    fn grant_runtime_permissions_for_system_package(&self, pm: &mut DelayingPackageManagerCache<'_>,
        package: &CachedPackage, filter: Option<&[&str]>, user: u32) -> Result<(), Error> {
        if !package.borrow().had_requested_permissions { return Ok(()); }
        let requested = package.borrow().facts.requested_permissions.clone();
        let mut permissions = Vec::new();
        for permission in &requested {
            let info = pm.permission_info(permission)?;
            if filter.map_or(false, |filter| !filter.contains(&permission.as_str())) { continue; }
            if info.map_or(false, |info| info.is_runtime()) { permissions.push(permission.as_str()); }
        }
        if !permissions.is_empty() {
            self.grant_runtime_permissions(pm, Some(package), &permissions,
                GrantOptions { system_fixed: true, ignore_system_package: false,
                    whitelist_restricted: true }, user)?;
        }
        Ok(())
    }

    fn grant_default_permission_exceptions(&self, pm: &mut DelayingPackageManagerCache<'_>,
        user: u32) -> Result<(), Error>
    {
        self.handler.handler().remove_messages(super::READ_DEFAULT_PERMISSION_EXCEPTIONS);
        let exceptions = {
            let mut state = self.state.lock().map_err(|_| Error::Authority(
                "Default permission policy lock poisoned".to_owned()))?;
            if state.exceptions.is_none() {
                state.exceptions = Some(std::sync::Arc::new(
                    self.load_default_permission_exceptions_with_cache(Some(pm))?));
            }
            state.exceptions.as_ref().expect("exception cache initialized above").clone()
        };
        for (name, grants) in &exceptions.packages {
            let package = pm.system_package_info(Some(name))?;
            for grant in grants {
                if !pm.permission_info(&grant.name)?.map_or(false, |info| info.is_runtime()) {
                    log::warn!("Ignoring permission {} which isn't dangerous", grant.name);
                    continue;
                }
                // XML whitelisted overrides the factory-package restriction, independently
                // of restricted-permission allowlisting, which this call always enables.
                self.grant_runtime_permissions(pm, package.as_ref(), &[&grant.name],
                    GrantOptions { system_fixed: grant.fixed, ignore_system_package: grant.whitelisted,
                        whitelist_restricted: true }, user)?;
            }
        }
        Ok(())
    }

    fn grant_runtime_permissions(&self, pm: &mut DelayingPackageManagerCache<'_>,
        package: Option<&CachedPackage>, permissions_without_splits: &[&str],
        options: GrantOptions, user: u32) -> Result<(), Error>
    {
        let GrantOptions { system_fixed, ignore_system_package, whitelist_restricted } = options;
        let Some(package) = package else { return Ok(()); };
        let (name, target_sdk, updated_system) = {
            let package = package.borrow();
            if !package.had_requested_permissions { return Ok(()); }
            (package.name.clone(), package.facts.target_sdk_version, package.facts.updated_system_app)
        };
        // The source PackageInfo may be a factory object; intersect its mutable array with
        // the ordinary current lookup. Keep the original array's nonempty fact even when
        // all entries are nulled, so later groups still perform their required queries.
        let current = pm.package_info(Some(&name))?.ok_or_else(|| Error::Binder(
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("Current PackageInfo is null"))))?;
        let current_requested = current.borrow().facts.requested_permissions.clone();
        let mut requested = {
            let mut package = package.borrow_mut();
            package.facts.requested_permissions.retain(|permission| current_requested.contains(permission));
            package.facts.requested_permissions.clone()
        };
        let mut permissions: Vec<String> = permissions_without_splits.iter()
            .map(|permission| (*permission).to_owned()).collect();
        let mut new_flags = DEFAULT | if system_fixed { SYSTEM_FIXED } else { 0 };
        // Query the original Context's cached PermissionManager at this point, not a private
        // copy of SystemConfig/PermissionStore. Only the input set triggers a split.
        for (source, additions, sdk) in self.environment.default_permission_splits().map_err(Error::Binder)? {
            if target_sdk < sdk && permissions_without_splits.contains(&source.as_str()) {
                for permission in additions {
                    if !permissions.contains(&permission) { permissions.push(permission); }
                }
            }
        }
        let mut grantable = None;
        if !ignore_system_package && updated_system {
            let disabled_name = self.environment.default_permission_disabled_system_package_name(&name)
                .map_err(Error::Authority)?;
            if let Some(disabled) = pm.system_package_info(disabled_name.as_deref())? {
                let disabled = disabled.borrow();
                if !disabled.had_requested_permissions { return Ok(()); }
                if requested != disabled.facts.requested_permissions {
                    grantable = Some(requested);
                    requested = disabled.facts.requested_permissions.clone();
                }
            }
        }
        // API 34 constructs a foreground-first array but actually iterates the original
        // requested order. Its metadata queries remain observable; do not reorder grants.
        for permission in &requested {
            drop(pm.permission_info(permission)?);
        }
        for permission in &requested {
            if grantable.as_ref().map_or(false, |grantable| !grantable.contains(permission))
                || !permissions.contains(permission) { continue; }
            let flags = pm.permission_flags(permission, package, user)?;
            let changing_fixed = system_fixed && flags & SYSTEM_FIXED != 0;
            if flags & (USER_SET | USER_FIXED | POLICY_FIXED | SYSTEM_FIXED) == 0
                || ignore_system_package || changing_fixed {
                if flags & POLICY_FIXED != 0 { continue; }
                // newFlags carries exemptions across this same group, as in AOSP.
                new_flags |= flags & (SYSTEM_EXEMPT | INSTALLER_EXEMPT | UPGRADE_EXEMPT);
                if whitelist_restricted && pm.permission_info(permission)?.map_or(false,
                    |info| info.is_hard_restricted() || info.is_soft_restricted()) {
                    pm.update_permission_flags(permission, package, user, SYSTEM_EXEMPT, SYSTEM_EXEMPT)?;
                }
                if changing_fixed {
                    pm.update_permission_flags(permission, package, user, flags, flags & !SYSTEM_FIXED)?;
                }
                if !pm.is_granted(permission, package, user)? {
                    pm.set_granted(permission, package, user, true)?;
                }
                pm.update_permission_flags(permission, package, user,
                    new_flags | REVIEW_REQUIRED, new_flags)?;
            }
            if flags & DEFAULT != 0 && flags & SYSTEM_FIXED != 0 && !system_fixed {
                pm.update_permission_flags(permission, package, user, SYSTEM_FIXED, 0)?;
            }
        }
        Ok(())
    }

    fn revoke_runtime_permissions(&self, pm: &mut DelayingPackageManagerCache<'_>,
        name: Option<&str>, permissions: &[&str], system_fixed: bool, user: u32)
        -> Result<(), Error>
    {
        let Some(package) = pm.system_package_info(name)? else { return Ok(()); };
        if !package.borrow().had_requested_permissions { return Ok(()); }
        let requested = package.borrow().facts.requested_permissions.clone();
        // Callers supply AOSP ArraySet groups, whose traversal uses signed String hash.
        let mut ordered = Vec::new();
        for permission in permissions {
            if !ordered.contains(permission) { ordered.push(*permission); }
        }
        ordered.sort_by_key(|permission| super::default_exceptions::java_hash(permission));
        for permission in ordered {
            if !requested.iter().any(|name| name == permission) { continue; }
            let current = pm.package_info(name)?.ok_or_else(|| Error::Binder(
                binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                    Some("Current PackageInfo is null"))))?;
            let flags = pm.permission_flags(permission, &current, user)?;
            if flags & DEFAULT == 0 || flags & POLICY_FIXED != 0
                || (flags & SYSTEM_FIXED != 0 && !system_fixed) { continue; }
            pm.set_granted(permission, &package, user, false)?;
            // SYSTEM_FIXED and exemption bits remain sticky on revoke.
            pm.update_permission_flags(permission, &package, user, DEFAULT, 0)?;
        }
        Ok(())
    }
}

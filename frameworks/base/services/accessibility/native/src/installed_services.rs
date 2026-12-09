// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Owner-side discovery of ordinary installed accessibility services.
use super::{AccessibilityManagerService, Result, ui_automation::ServiceInfo};
use native_framework::{
    native_binder_death::failure::status_to_callback_failure,
    native_binder_process::BinderCallingIdentity,
    native_intent::{ComponentName, Intent},
    native_log_output::{self as log, SYSTEM}, native_package_client::ServiceResolveInfo,
};
use native_throwable_text_abi::CatchMembership;
use std::sync::Arc;

pub(super) const SERVICE_INTERFACE: &str = "android.accessibilityservice.AccessibilityService";
const GET_SERVICES: i64 = 0x0004;
const GET_META_DATA: i64 = 0x0080;
const MATCH_DISABLED_UNTIL_USED_COMPONENTS: i64 = 0x8000;
const MATCH_DIRECT_BOOT_UNAWARE: i64 = 0x40000;
const MATCH_DIRECT_BOOT_AWARE: i64 = 0x80000;

pub(super) struct InstalledAccessibilityService {
    pub(super) component: ComponentName,
    pub(super) resolve: Arc<ServiceResolveInfo>,
    pub(super) config: ServiceInfo,
}

impl AccessibilityManagerService {
    pub(super) fn installed_service_infos(&self, requested_user: i32)
        -> Result<Vec<(ServiceInfo, Arc<ServiceResolveInfo>)>> {
        let caller = super::Caller::capture();
        let (user, services) = {
            let _monitor = self.monitor.enter();
            let current = self.current_user();
            let user = self.security.resolve_calling_user_locked(caller, requested_user, current)?;
            let state = self.state.lock();
            let services = state.users.get(&user).map(|entry| {
                entry.installed_services.iter().map(|installed| {
                    let info = entry.connections.iter().find(|service| Arc::ptr_eq(&service.installed, installed))
                        .map_or(&installed.config, |service| &service.info);
                    (info.clone(), installed.resolve.clone())
                }).collect::<Vec<_>>()
            }).unwrap_or_default();
            (user, services)
        };

        if caller.in_system_server() { return Ok(services); }
        // Package visibility is resolved after dropping the AccessibilityManagerService lock.
        let mut visible = Vec::with_capacity(services.len());
        for (info, resolve) in services {
            if self.security.can_see_installed_service(caller, &resolve.service.packageName, user)? {
                visible.push((info, resolve));
            }
        }
        Ok(visible)
    }

    pub(super) fn enabled_service_infos(&self, feedback: i32, requested_user: i32)
        -> Result<Vec<(ServiceInfo, Arc<ServiceResolveInfo>)>> {
        let _monitor = self.monitor.enter();
        let current = self.current_user();
        let user = self.security.resolve_calling_user_locked(super::Caller::capture(), requested_user, current)?;
        let state = self.state.lock();
        if state.suppress_services() { return Ok(Vec::new()); }
        Ok(state.users.get(&user).map(|entry| {
            entry.connections.iter()
                .filter(|service| service.events().is_some() && service.info.matches_feedback(feedback))
                .map(|service| (service.info.clone(), service.installed.resolve.clone())).collect()
        }).unwrap_or_default())
    }

    pub(in crate::native_accessibility_service) fn refresh_installed_services(&self, user: i32) -> Result<()> {
        let _monitor = self.monitor.enter();
        if user != self.current_user() { return Ok(()); }
        let _identity = BinderCallingIdentity::clear();
        let packages = self.context.package_manager().map_err(status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let flags = GET_SERVICES | GET_META_DATA | MATCH_DISABLED_UNTIL_USED_COMPONENTS
            | MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE;
        let candidates = packages.query_intent_services_as_user(&Intent::with_action(SERVICE_INTERFACE), flags, user)?;

        let mut installed = Vec::new();
        for candidate in candidates {
            let service = &candidate.service;
            let component = ComponentName::new(&service.packageName, &service.className);
            if !self.security.can_register_service(&self.context, &component, &candidate)? {
                continue;
            }
            let config = match ServiceInfo::from_manifest(&packages, &candidate) {
                Ok(Some(config)) => config,
                Ok(None) => continue,
                Err(error) if [CatchMembership::NameNotFound, CatchMembership::XmlPullParser]
                    .into_iter().any(|kind| native_throwable_sdk::has_catch_membership(&error, kind)) => {
                    log::error_record(SYSTEM, "AccessibilityManagerService", &error.to_string());
                    continue;
                }
                Err(error) => return Err(error),
            };
            installed.push(Arc::new(InstalledAccessibilityService { component, resolve: Arc::new(candidate), config }));
        }

        let mut state = self.state.lock();
        if state.current_user == user {
            state.user(user).installed_services = installed;
        }
        Ok(())
    }

}

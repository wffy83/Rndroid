// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NMS startup methods on the parent's same retained fields and owners.
use super::*;

impl NotificationManagerServiceProduction {
    pub(super) fn finish_system_services_ready(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let roles = self.context.role_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let packages = self.package_client.get().and_then(Option::as_ref)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone();
        let preferences = self.preferences.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS Preferences"))?.clone();
        let main = self.context.main_thread_handler()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let role = crate::notification_manager_service::role_observer::RoleObserver::new(roles, packages, preferences, main);
        let users = self.context.user_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        role.init(&users)?;
        *lock(&self.role_observer) = Some(role);
        let launcher = self.context.launcher_apps()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let users = self.context.user_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let helper = Arc::new(crate::notification_manager_service::shortcut_helper::ShortcutHelper::new(launcher,
            Arc::downgrade(self), native_framework::native_local_services::LocalService::get(
                "android.content.pm.ShortcutServiceInternal"), users));
        *lock(&self.shortcut_helper) = Some(helper.clone());
        self.ranking_helper.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS Ranking"))?
            .set_shortcut_helper(&helper);
        self.register_notification_preferences_pullers()?;
        let utilities = native_framework::native_lock_pattern_utils_constructor::LockPatternUtils::new(
            &self.context.manager_outer_reference())?;
        let tracker = self.strong_auth_tracker.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS StrongAuthTracker"))?;
        utilities.register_strong_auth_tracker(&tracker.binder().as_binder())
    }

    pub(super) fn update_notification_permissions_at_boot(&self) -> Result<(), CallbackFailure> {
        let preferences = self.preferences.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS Preferences"))?;
        let permissions = self.permission_helper.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS PermissionHelper"))?;
        let users = self.user_manager.get().and_then(Option::as_ref)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let first = users.users().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        preferences.update_fixed_importance(&first.iter().map(|user| user.id).collect::<Vec<_>>(), permissions)?;
        let second = users.users().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        preferences.migrate_notification_permissions(&second.iter().map(|user| user.id).collect::<Vec<_>>(), permissions)
    }

    pub(super) fn register_device_config_change(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let weak = Arc::downgrade(self);
        let listener: Arc<native_device_config_read::HandlerListener> = Arc::new(move |properties| {
            if properties.namespace != "systemui" { return Ok(()); }
            for name in properties.properties.keys() {
                if name == "nas_default_service" {
                    let owner = weak.upgrade().ok_or_else(|| Self::uninitialized_policy_owner("NMS DeviceConfig listener"))?;
                    owner.assistants.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS Assistants"))?
                        .reset_default_assistants_if_necessary()?;
                }
            }
            Ok(())
        });
        *lock(&self.device_config_listener) = Some(listener.clone());
        let config = self.device_config.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS DeviceConfig"))?;
        let exempt = config.get_boolean("device_policy_manager", "application_exemptions", true)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        self.system_exempt_from_dismissal.store(exempt, Ordering::Relaxed);
        let worker = self.worker.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS Worker"))?;
        let registration = config.register_handler_namespace_listener("systemui", HandlerExecutor::new(&worker.handler()), listener)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        *lock(&self.device_config_registration) = Some(registration);
        Ok(())
    }

    pub(super) fn migrate_default_nas(&self) -> Result<(), CallbackFailure> {
        let users = self.user_manager.get().and_then(Option::as_ref)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let assistants = self.assistants.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS Assistants"))?;
        for user in users.users().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
            if self.is_nas_migration_done(user.id)? || user.flags & 0x20 != 0
                || user.userType == "android.os.usertype.profile.CLONE" { continue; }
            if assistants.approvals().allowed_components(user.id).is_empty() {
                native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM,
                    "NotificationService", "NAS Migration: user set to none, disable new NAS setting");
                self.set_nas_migration_done(user.id)?;
                assistants.clear_defaults();
            } else {
                native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM,
                    "NotificationService", "Reset NAS setting and migrate to new default");
                self.check_system_or_shell_for_default_grant().map_err(Self::uncaught_policy_failure)?;
                assistants.approvals().set_user_changed_from_xml(user.id, false);
                self.handle_save_policy_file()?;
                assistants.reset_default_assistants_if_necessary()?;
            }
        }
        Ok(())
    }

    pub(super) fn maybe_show_initial_review_notification(&self) -> Result<(), CallbackFailure> {
        if !self.show_review_permissions_notification.load(Ordering::Relaxed) { return Ok(()); }
        let settings = self.settings.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS Settings"))?;
        let state = settings.global("review_permissions_notification_state", -1)?;
        if !matches!(state, 0 | 3) { return Ok(()); }
        // Enabled-product Action/deleteIntent support remains outside the selected reference
        // product, whose config_notificationReviewPermissions resource is false.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Review notification enabled product payload remains unpaired")))
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManagerService's package/user lifecycle coordination point.
//!
//! Android performs force-stop while holding its component authority lock, then fans the same
//! transition through ProcessList, ActiveServices, ContentProviderHelper, BroadcastQueue and
//! PendingIntentController.
//! The state remains in those existing sub-owners; this type only preserves AMS ordering for the
//! Package and User process-local consumers.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::app_exit_info::AppExitInfoAuthority;
use super::app_errors::AppErrorsAuthority;
use super::boot_phase::ActivityManagerBootFlags;
use super::broadcast::BroadcastQueueAuthority;
use super::content_provider::ActivityManagerContentProviderAuthority;
use super::pending_intent::{PendingIntentControllerAuthority, PendingIntentError};
use super::process::ProcessListAuthority;
use super::services::{ActiveServicesAuthority, ActiveServicesError};
use super::user_controller::UserControllerAuthority;
use std::collections::BTreeSet;
use std::fmt;
use native_framework::native_handler_runtime::CallbackFailure;

const USER_ALL: i32 = -1;

#[derive(Debug)]
/// Failures reported while AMS coordinates Package/User lifecycle cleanup.
pub enum ActivityManagerLifecycleError {
    /// The caller supplied an Android user identifier below `USER_ALL`.
    InvalidUser(i32),
    /// A request attempted to remove every package across every user.
    AllUsersWithoutPackage,
    /// Package lifecycle cleanup requires the package's appId but none was resolved.
    MissingAppId(String),
    /// ActiveServices rejected or failed its portion of the transition.
    Services(ActiveServicesError),
    /// ContentProviderHelper rejected or failed its portion of the transition.
    ContentProviders(native_framework::native_content_runtime::ContentError),
    /// The original ProcessList/ATMS/UriGrants failure at its ordered call site.
    Original(CallbackFailure),
    /// PendingIntent cancellation failed after its original partial side effects.
    PendingIntent(PendingIntentError),
    /// UserController rejected or failed its portion of the transition.
    User(String),
    /// Original result delivery failed during BroadcastQueue's cleanup portion.
    Broadcast(super::broadcast::BroadcastError),
}

impl fmt::Display for ActivityManagerLifecycleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Original(error) => error.fmt(formatter),
            Self::Broadcast(error) => error.fmt(formatter),
            Self::InvalidUser(user_id) => write!(formatter, "invalid Android user {user_id}"),
            Self::AllUsersWithoutPackage => {
                formatter.write_str("cannot force-stop every package for every Android user")
            }
            Self::MissingAppId(package_name) => {
                write!(
                    formatter,
                    "Package owner did not supply appId for {package_name}"
                )
            }
            Self::Services(message) => {
                write!(formatter, "ActiveServices cleanup failed: {message}")
            }
            Self::ContentProviders(message) => {
                write!(formatter, "ContentProvider cleanup failed: {message}")
            }
            Self::PendingIntent(error) => std::fmt::Display::fmt(error, formatter),
            Self::User(message) => write!(formatter, "UserController cleanup failed: {message}"),
        }
    }
}

impl std::error::Error for ActivityManagerLifecycleError {}

impl From<ActiveServicesError> for ActivityManagerLifecycleError {
    fn from(error: ActiveServicesError) -> Self {
        Self::Services(error)
    }
}

impl ActivityManagerLifecycleError {
    /// Transfers the original exception instead of replacing it with lifecycle diagnostics.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Original(failure) => failure,
            Self::Services(error) => error.into_callback_failure(),
            Self::ContentProviders(native_framework::native_content_runtime::ContentError::Original(failure)) => failure,
            Self::Broadcast(super::broadcast::BroadcastError::Original(status)) => {
                // Same Arc<Status> owns every borrowed field through the actual copy.
                let status = unsafe {
                    native_framework::native_context_abi::StatusRef::borrow(&status).copy_result()
                }.expect_err("Broadcast failure contained success");
                native_framework::native_binder_death::failure::status_to_callback_failure(status)
            }
            other => CallbackFailure::new(other),
        }
    }
}

/// AMS-local lifecycle fan-out used by the real Package and User owners.
#[derive(Clone)]
pub struct ActivityManagerLifecycleAuthority {
    processes: ProcessListAuthority,
    oom_adjuster: std::sync::Arc<super::oom_adjuster::OomAdjusterAuthority>,
    services: ActiveServicesAuthority,
    content_providers: ActivityManagerContentProviderAuthority,
    broadcasts: BroadcastQueueAuthority,
    pending_intents: PendingIntentControllerAuthority,
    users: UserControllerAuthority,
    app_exit_info: AppExitInfoAuthority,
    app_errors: AppErrorsAuthority,
    boot_flags: ActivityManagerBootFlags,
    #[cfg(target_os = "android")]
    uri_grants: Option<std::sync::Arc<crate::native_uri_grants_internal_client::UriGrantsManagerInternal>>,
}

impl ActivityManagerLifecycleAuthority {
    /// Binds the existing AMS sub-owner authorities into their lifecycle coordination point.
    #[allow(clippy::too_many_arguments)] // Original AMS sub-owner dependencies, not a new bundle.
    pub fn new(
        processes: ProcessListAuthority,
        oom_adjuster: std::sync::Arc<super::oom_adjuster::OomAdjusterAuthority>,
        services: ActiveServicesAuthority,
        content_providers: ActivityManagerContentProviderAuthority,
        broadcasts: BroadcastQueueAuthority,
        pending_intents: PendingIntentControllerAuthority,
        users: UserControllerAuthority,
        app_exit_info: AppExitInfoAuthority,
        app_errors: AppErrorsAuthority,
        boot_flags: ActivityManagerBootFlags,
        #[cfg(target_os = "android")]
        uri_grants: Option<std::sync::Arc<crate::native_uri_grants_internal_client::UriGrantsManagerInternal>>,
    ) -> Self {
        Self {
            processes,
            oom_adjuster,
            services,
            content_providers,
            broadcasts,
            pending_intents,
            users,
            app_exit_info,
            app_errors,
            boot_flags,
            #[cfg(target_os = "android")]
            uri_grants,
        }
    }

    /// Executes API-34 `forceStopPackageLocked`'s D03-owned portion. Before calling, Package must
    /// make either its stopped-state transition or its live PackageFreezer state visible through
    /// ProcessList's attached Package source, preventing a killed dependency from being restarted
    /// against code/data being changed.
    #[allow(clippy::too_many_arguments)]
    pub fn force_stop_package(
        &self,
        package_name: Option<&str>,
        app_id: Option<u32>,
        user_id: i32,
        do_it: bool,
        even_persistent: bool,
        uninstalling: bool,
        reason: &str,
    ) -> Result<bool, ActivityManagerLifecycleError> {
        let state = self.processes.shared_state();
        let _ams = state.lock_owner();
        validate_selection(package_name, user_id)?;
        if package_name.is_some() && app_id.is_none() {
            return Err(ActivityManagerLifecycleError::MissingAppId(
                package_name.unwrap_or_default().to_owned(),
            ));
        }

        if do_it {
            let message = match package_name {
                Some(package) => format!("Force stopping {package} appid={} user={user_id}: {reason}",
                    app_id.unwrap_or_default()),
                None => format!("Force stopping u{user_id}: {reason}"),
            };
            native_framework::native_log_println::println_buffer(3, 4,
                &"ActivityManager".to_utf16_vec(),
                &message.to_utf16_vec());
            self.app_errors.reset_process_crash_time(package_name.is_none(),
                app_id.map_or(-1, |id| id as i32), user_id);
        }
        let (activity_removed, removed_processes) = self.processes.with_process_monitor(|| {
            let activity_task = self.processes.cached_activity_task_internal()
                .ok_or_else(|| ActivityManagerLifecycleError::Original(CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other, "AMS.mAtmInternal is null"))))?;
            let activity = activity_task.on_force_stop_package(package_name, do_it,
                even_persistent, user_id).map_err(ActivityManagerLifecycleError::Original)?;
            let processes = self.processes.remove_package_processes(
            package_name,
            app_id,
            user_id,
            do_it,
            even_persistent,
            uninstalling,
            true,
            &match package_name {
                Some(package) => format!("stop {package} due to {reason}"),
                None => format!("stop user {user_id} due to {reason}"),
            },
            &self.oom_adjuster,
            ).map_err(ActivityManagerLifecycleError::Original)?;
            Ok::<_, ActivityManagerLifecycleError>((activity, processes))
        })?;
        let services_removed = self.services.bring_down_disabled_package_services(
            package_name,
            None,
            user_id,
            even_persistent,
            true,
            do_it,
        )?;
        if services_removed && !do_it { return Ok(true); }
        if package_name.is_none() { self.broadcasts.remove_sticky_broadcasts_for_user(user_id); }
        let providers_removed = self
            .content_providers
            .cleanup_disabled_package_providers(package_name, None, user_id, even_persistent, do_it)
            .map_err(ActivityManagerLifecycleError::ContentProviders)?;
        if providers_removed && !do_it { return Ok(true); }
        #[cfg(target_os = "android")]
        self.uri_grants.as_ref().ok_or_else(|| ActivityManagerLifecycleError::Original(
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "AMS.mUgmInternal is null"))))?
            .remove_uri_permissions_for_package(package_name, user_id, false, false)
            .map_err(ActivityManagerLifecycleError::Original)?;
        let receivers_removed = do_it
            && self.broadcasts.cleanup_disabled_package_receivers(
                package_name,
                None,
                user_id,
                true,
            ).map_err(ActivityManagerLifecycleError::Broadcast)?;
        let pending_intents_removed = if package_name.is_none() || uninstalling {
            self.pending_intents.remove_for_package(
                package_name,
                user_id,
                app_id.unwrap_or_default(),
                do_it,
            ).map_err(ActivityManagerLifecycleError::PendingIntent)?
        } else {
            false
        };
        if do_it && self.boot_flags.is_booted() {
            self.processes.cached_activity_task_internal()
                .ok_or_else(|| ActivityManagerLifecycleError::Original(
                    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                        "AMS.mAtmInternal is not attached"))))?
                .resume_top_activities(true)
                .map_err(ActivityManagerLifecycleError::Original)?;
        }
        Ok(activity_removed || !removed_processes.is_empty()
            || services_removed
            || providers_removed
            || receivers_removed
            || pending_intents_removed)
    }

    /// Applies Package's enabled-component/package transition without killing unrelated process
    /// state. The caller separately decides whether the AOSP package event requires force-stop.
    pub fn cleanup_disabled_package_components(
        &self,
        package_name: &str,
        filter_by_classes: Option<&BTreeSet<String>>,
        user_id: i32,
        even_persistent: bool,
    ) -> Result<bool, ActivityManagerLifecycleError> {
        validate_selection(Some(package_name), user_id)?;
        let services_removed = self.services.bring_down_disabled_package_services(
            Some(package_name),
            filter_by_classes,
            user_id,
            even_persistent,
            false,
            true,
        )?;
        let providers_removed = self
            .content_providers
            .cleanup_disabled_package_providers(
                Some(package_name),
                filter_by_classes,
                user_id,
                even_persistent,
                true,
            )
            .map_err(ActivityManagerLifecycleError::ContentProviders)?;
        let receivers_removed = self.broadcasts.cleanup_disabled_package_receivers(
            Some(package_name),
            filter_by_classes,
            user_id,
            true,
        ).map_err(ActivityManagerLifecycleError::Broadcast)?;
        Ok(services_removed || providers_removed || receivers_removed)
    }

    /// Completes the D03 portion of UserManager's ordered user removal after USER_REMOVED has
    /// finished. D04 ActivityTaskManager and D06 BatteryStats retain their separate callbacks.
    ///
    /// AppExitInfoTracker receives the same user-removal event on `ActivityManager:kill` in
    /// API-34. Its queued history purge is deliberately best effort here: accepting the user
    /// removal cannot be undone because that independent persistence handoff is unavailable.
    pub fn on_user_removed(&self, user_id: u32) -> Result<bool, ActivityManagerLifecycleError> {
        let user_id_i32 = i32::try_from(user_id)
            .map_err(|_| ActivityManagerLifecycleError::InvalidUser(i32::MAX))?;
        let did_something =
            self.force_stop_package(None, None, user_id_i32, true, false, false, "user removed")?;
        self.users
            .remove_user_state(user_id)
            .map_err(ActivityManagerLifecycleError::User)?;
        if let Err(error) = self.app_exit_info.remove_user(user_id_i32) {
            log::error!(
                "AppExitInfoTracker user-removal cleanup for user {user_id} could not be queued: {error}"
            );
        }
        Ok(did_something)
    }
}

fn validate_selection(
    package_name: Option<&str>,
    user_id: i32,
) -> Result<(), ActivityManagerLifecycleError> {
    if user_id < USER_ALL {
        return Err(ActivityManagerLifecycleError::InvalidUser(user_id));
    }
    if package_name.is_none() && user_id == USER_ALL {
        return Err(ActivityManagerLifecycleError::AllUsersWithoutPackage);
    }
    Ok(())
}

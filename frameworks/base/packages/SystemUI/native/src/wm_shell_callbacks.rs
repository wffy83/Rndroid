// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WMShell's ConfigurationController and UserTracker callbacks on SystemUI MAIN.

use crate::configuration_controller::{ConfigurationControllerImpl, ConfigurationListener};
use crate::concurrency::executor_impl::ExecutorImpl;
use crate::keyguard_state_controller::{Callback as KeyguardCallback, KeyguardStateController};
use crate::settings::user_tracker_impl::{Callback as UserCallback, UserTrackerImpl};
use native_application_client::InwardApplicationContext;
use native_configuration_client::Configuration;
use native_context_sdk::{Context, UserProfile};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::ResourceReadError;
use native_wm_shell_sysui::shell_controller::{ShellController, ShellInterface};
use std::sync::{Arc, Weak};

struct ConfigurationCallback(Arc<ShellController>);
impl ConfigurationListener for ConfigurationCallback {
    fn on_config_changed(&self, configuration: &Configuration) -> Result<(), CallbackFailure> {
        self.0.on_configuration_changed(configuration.clone())
    }
}

struct UserChangedCallback(Arc<ShellController>);
impl UserCallback for UserChangedCallback {
    fn on_user_changed(&self, user: i32, context: &Context) -> Result<(), CallbackFailure> {
        self.0.on_user_changed(user, context.clone())
    }

    fn on_profiles_changed(&self, profiles: &Arc<Vec<UserProfile>>) -> Result<(), CallbackFailure> {
        self.0.on_user_profiles_changed(profiles.clone())
    }
}

struct KeyguardVisibilityCallback {
    shell: Arc<ShellController>,
    state: Weak<KeyguardStateController>,
}
impl KeyguardCallback for KeyguardVisibilityCallback {
    fn on_showing_changed(&self) -> Result<(), CallbackFailure> {
        let state = self.state.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let current = state.state();
        self.shell.on_keyguard_visibility_changed(current.showing, current.occluded,
            state.animating_surface_behind()?)
    }
}

/// WMShell holds its original subscriber objects. The ConfigurationController
/// keeps its registration strongly, while UserTracker holds a weak callback.
/// The callbacks retain only the Shell they notify, omitting the Java enclosing
/// WMShell edge because neither reads its other fields.
pub(crate) struct WmShellCallbacks {
    shell: Arc<ShellController>,
    configuration: Arc<dyn ConfigurationListener>,
    user: Arc<dyn UserCallback>,
}

impl WmShellCallbacks {
    pub(crate) fn new(shell: Arc<ShellController>) -> Self {
        Self {
            configuration: Arc::new(ConfigurationCallback(shell.clone())),
            user: Arc::new(UserChangedCallback(shell.clone())),
            shell,
        }
    }

    /// First WMShell.start step, before registering the keyguard callbacks.
    pub(crate) fn register_configuration(&self, context: &InwardApplicationContext,
        configuration_controller: &ConfigurationControllerImpl) -> Result<(), CallbackFailure> {
        let application = context.rooted()?;
        let context = Context::from(&application);
        let resources = context.context_resources().map_err(ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.shell.on_configuration_changed(resources.configuration()?)?;
        configuration_controller.add_callback(self.configuration.clone())
    }

    /// Add the original Shell callback after initial configuration, before UserTracker.
    pub(crate) fn register_keyguard_visibility(&self, state: &Arc<KeyguardStateController>)
        -> Result<Arc<dyn KeyguardCallback>, CallbackFailure> {
        let callback: Arc<dyn KeyguardCallback> = Arc::new(KeyguardVisibilityCallback {
            shell: self.shell.clone(), state: Arc::downgrade(state),
        });
        state.add_callback(callback.clone())?;
        Ok(callback)
    }

    /// Called by the original UpdateMonitor after the keyguard dismiss animation.
    pub(crate) fn on_keyguard_dismiss_animation_finished(&self) -> Result<(), CallbackFailure> {
        self.shell.on_keyguard_dismiss_animation_finished()
    }

    /// Original registration immediately after keyguard callbacks. Registration
    /// itself does not replay the user or construct a replacement Context.
    pub(crate) fn register_user_tracker(&self, context: &InwardApplicationContext,
        user_tracker: &UserTrackerImpl) -> Result<(), CallbackFailure> {
        let application = context.rooted()?;
        let attached = Context::from(&application);
        let handler = attached.main_executor_handler()?;
        let executor = ExecutorImpl::from_handler(handler, context.source_binding().clone());
        user_tracker.add_callback(&self.user, executor);
        Ok(())
    }
}

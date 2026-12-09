// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/compatui/CompatUIConfiguration.java
// Copyright (C) 2022 The Android Open Source Project

//! Original CompatUIConfiguration resources, DeviceConfig membership and same preference files.
use crate::handler_executor::{HandlerExecutor, Runnable};
use native_application_abi::{SharedReference, SourceBinding};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_device_config_read::{HandlerListener, NativeDeviceConfigProperties};
use native_handler_runtime::CallbackFailure;
use native_shared_preferences_client::NativeSharedPreferences;
use once_cell::sync::OnceCell;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
mod resources {
    include!(concat!(
        env!("OUT_DIR"),
        "/compat_configuration_resource_ids.rs"
    ));
}
const RESTART: &str = "enable_letterbox_restart_confirmation_dialog";
const REACHABILITY: &str = "enable_letterbox_education_for_reachability";
/// Same configuration object registered as this original OnPropertiesChangedListener.
pub struct CompatUIConfiguration {
    restart_enabled: AtomicBool,
    reachability_enabled: AtomicBool,
    restart_override: AtomicBool,
    reachability_override: AtomicBool,
    restart_allowed: AtomicBool,
    reachability_allowed: AtomicBool,
    compat_preferences: OnceCell<Arc<NativeSharedPreferences>>,
    letterbox_preferences: OnceCell<Arc<NativeSharedPreferences>>,
    source: SourceBinding,
}
// Accepted static membership is an outward root, not a resident field on the config.
// Fields release before actual Application/code root, and ConfigInfra separately
// holds code outside the foreign callback release RETURN.
struct RegistrationRoot {
    owner: Arc<CompatUIConfiguration>,
    _application: SharedReference,
}
impl CompatUIConfiguration {
    /// Original two resource reads -> two static flags -> listener put/observer -> two prefs.
    pub fn new(
        context: InwardApplicationContext,
        executor: Arc<HandlerExecutor>,
        source: SourceBinding,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let application = context.rooted()?;
        let root = application.application_reference();
        let context = Context::from_borrowed(application.as_abi());
        let owner = Arc::new(Self {
            restart_enabled: AtomicBool::new(false),
            reachability_enabled: AtomicBool::new(false),
            restart_override: AtomicBool::new(false),
            reachability_override: AtomicBool::new(false),
            restart_allowed: AtomicBool::new(false),
            reachability_allowed: AtomicBool::new(false),
            compat_preferences: OnceCell::new(),
            letterbox_preferences: OnceCell::new(),
            source,
        });
        owner.restart_enabled.store(
            crate::display_layout::context_resources(&context)?
                .boolean(resources::CONFIG_LETTERBOXISRESTARTDIALOGENABLED)
                .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?,
            Ordering::Relaxed,
        );
        owner.reachability_enabled.store(
            crate::display_layout::context_resources(&context)?
                .boolean(resources::CONFIG_LETTERBOXISREACHABILITYEDUCATIONENABLED)
                .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?,
            Ordering::Relaxed,
        );
        owner
            .restart_allowed
            .store(flag(RESTART)?, Ordering::Relaxed);
        owner
            .reachability_allowed
            .store(flag(REACHABILITY)?, Ordering::Relaxed);
        let registration = Arc::new(RegistrationRoot {
            owner: owner.clone(),
            _application: unsafe { SharedReference::from_owned(root.clone()) },
        });
        let listener: Arc<HandlerListener> = Arc::new(move |properties| {
            let same = registration.clone();
            // SAME ShellExecutor: inline on its thread, otherwise one accepted
            // rooted Runnable; post rejection escapes rather than being ignored.
            executor.execute(Runnable::new(move || {
                same.owner.on_properties_changed(&properties)
            }))
        });
        // The source metadata is the independent code lease, not a strong inward App field.
        native_device_config_read::register_current_namespace_listener(
            "app_compat",
            listener,
            owner.source.reference(),
        )
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        // DeviceConfig retains this even when either later preference lookup fails.
        let compat = context
            .shared_preferences(
                &"dont_show_restart_dialog"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
                0,
            )
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        assert!(
            owner.compat_preferences.set(Arc::new(compat)).is_ok(),
            "original final preference assigned once"
        );
        let letterbox = context
            .shared_preferences(
                &"has_seen_letterbox_education"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
                0,
            )
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        assert!(
            owner.letterbox_preferences.set(Arc::new(letterbox)).is_ok(),
            "original final preference assigned once"
        );
        Ok(owner.clone())
    }
    fn on_properties_changed(
        &self,
        properties: &NativeDeviceConfigProperties,
    ) -> Result<(), CallbackFailure> {
        if properties.properties.contains_key(RESTART) {
            self.restart_allowed
                .store(flag(RESTART)?, Ordering::Relaxed);
        }
        if properties.properties.contains_key(REACHABILITY) {
            self.reachability_allowed
                .store(flag(REACHABILITY)?, Ordering::Relaxed);
        }
        Ok(())
    }
    /// Original override OR resource/backend conjunction.
    pub fn is_restart_dialog_enabled(&self) -> bool {
        self.restart_override.load(Ordering::Relaxed)
            || (self.restart_enabled.load(Ordering::Relaxed)
                && self.restart_allowed.load(Ordering::Relaxed))
    }
    /// Original command setter, no forced layout or additional registration.
    pub fn set_restart_dialog_override_enabled(&self, enabled: bool) {
        self.restart_override.store(enabled, Ordering::Relaxed);
    }
    /// Original command setter, no forced layout or additional registration.
    pub fn set_reachability_education_override_enabled(&self, enabled: bool) {
        self.reachability_override.store(enabled, Ordering::Relaxed);
    }
    fn compat(&self) -> Result<&NativeSharedPreferences, CallbackFailure> {
        self.compat_preferences
            .get()
            .map(Arc::as_ref)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn letterbox(&self) -> Result<&NativeSharedPreferences, CallbackFailure> {
        self.letterbox_preferences
            .get()
            .map(Arc::as_ref)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original exact user key in the SAME letterbox preference object.
    pub fn has_seen_letterbox_education(&self, user: i32) -> Result<bool, CallbackFailure> {
        self.letterbox()?.get_boolean(&user.to_string(), false)
    }
    /// Original Editor memory publication/disk queue, not a consumer preference map.
    pub fn set_seen_letterbox_education(&self, user: i32) -> Result<(), CallbackFailure> {
        self.letterbox()?
            .edit()?
            .put_boolean(&user.to_string(), true)?
            .apply()
    }
    /// Original package@user restart key; actual TaskInfo supplies the package.
    pub fn should_show_restart_dialog_again(
        &self,
        user: i32,
        package: &str,
    ) -> Result<bool, CallbackFailure> {
        self.compat()?
            .get_boolean(&format!("{package}@{user}"), false)
            .map(|value| !value)
    }
    /// Original Editor applied to SAME restart/reachability preference object.
    pub fn set_dont_show_restart_dialog_again(
        &self,
        user: i32,
        package: &str,
    ) -> Result<(), CallbackFailure> {
        self.compat()?
            .edit()?
            .put_boolean(&format!("{package}@{user}"), true)?
            .apply()
    }
    /// Original horizontal education key in the SAME preference object.
    pub fn has_seen_horizontal_reachability_education(
        &self,
        user: i32,
    ) -> Result<bool, CallbackFailure> {
        self.compat()?.get_boolean(
            &format!("has_seen_horizontal_reachability_education@{user}"),
            false,
        )
    }
    /// Original vertical education key in the SAME preference object.
    pub fn has_seen_vertical_reachability_education(
        &self,
        user: i32,
    ) -> Result<bool, CallbackFailure> {
        self.compat()?.get_boolean(
            &format!("has_seen_vertical_reachability_education@{user}"),
            false,
        )
    }
    /// Original horizontal education Editor.apply.
    pub fn set_seen_horizontal_reachability_education(
        &self,
        user: i32,
    ) -> Result<(), CallbackFailure> {
        self.compat()?
            .edit()?
            .put_boolean(
                &format!("has_seen_horizontal_reachability_education@{user}"),
                true,
            )?
            .apply()
    }
    /// Original vertical education Editor.apply.
    pub fn set_seen_vertical_reachability_education(
        &self,
        user: i32,
    ) -> Result<(), CallbackFailure> {
        self.compat()?
            .edit()?
            .put_boolean(
                &format!("has_seen_vertical_reachability_education@{user}"),
                true,
            )?
            .apply()
    }
    /// Original short circuit: enabled before horizontal before vertical preference read.
    pub fn should_show_reachability_education(&self, user: i32) -> Result<bool, CallbackFailure> {
        let enabled = self.reachability_override.load(Ordering::Relaxed)
            || (self.reachability_enabled.load(Ordering::Relaxed)
                && self.reachability_allowed.load(Ordering::Relaxed));
        Ok(enabled
            && (!self.has_seen_horizontal_reachability_education(user)?
                || !self.has_seen_vertical_reachability_education(user)?))
    }
}
fn flag(name: &str) -> Result<bool, CallbackFailure> {
    native_device_config_read::get_boolean("window_manager", name, true)
        .map_err(native_device_config_read::AppError::into_callback_failure)
}

// Copyright (C) 2018 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original statusbar/policy/ConfigurationController.java and
//! statusbar/phone/ConfigurationControllerImpl.kt, including live-list filtering.
use native_application_client::InwardApplicationContext;
use native_configuration_client::Configuration;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_locale_list_client::LocaleList;
use std::sync::{Arc, Mutex, MutexGuard};

/// Original interface default methods. Consumers override the events they use.
pub trait ConfigurationListener: Send + Sync {
    fn on_config_changed(&self, _configuration: &Configuration) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_density_or_font_scale_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_smallest_screen_width_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_max_bounds_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_ui_mode_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_theme_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_locale_list_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_layout_direction_changed(&self, _rtl: bool) -> Result<(), CallbackFailure> { Ok(()) }
}

struct Fields {
    listeners: Vec<Arc<dyn ConfigurationListener>>,
    density: i32,
    smallest_screen_width: i32,
    max_bounds: [i32; 4],
    font_scale: f32,
    ui_mode: i32,
    locales: Option<LocaleList>,
    layout_direction: i32,
}

// The original Context dependency, with just this consumer's two operations.
// Tests supply the same mocked Context facet as ConfigurationControllerImplTest;
// production always uses the actual inward Application Context below.
trait ConfigurationContext: Send + Sync {
    fn configuration(&self) -> Result<Configuration, CallbackFailure>;
    fn reapply_theme(&self) -> Result<(), CallbackFailure>;
}
impl ConfigurationContext for InwardApplicationContext {
    fn configuration(&self) -> Result<Configuration, CallbackFailure> {
        let application = self.rooted()?;
        let context = Context::from(&application);
        context.context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.configuration()
    }
    fn reapply_theme(&self) -> Result<(), CallbackFailure> {
        let application = self.rooted()?;
        let context = Context::from(&application);
        // getTheme is evaluated first: it may select the original default ID.
        let theme = context.theme()?;
        let resource = context.theme_resource_id()?;
        theme.apply_style(resource, true)
    }
}

/// SystemUI's same singleton; Resources and Configuration remain Framework owned.
///
/// Holding table:
/// * context / inward application member / original constructor Context / rooted
///   only while invoking its APIs, ends with the Application component.
/// * last_config / owned SDK object / original Configuration() field / controller drop.
/// * fields.listeners / strong registrations / callback list / removeCallback or drop;
///   a dispatch separately retains its original snapshot until that dispatch ends.
/// * fields.locales / strong immutable LocaleList / original cached locale list /
///   next locale assignment or drop.
/// * max_bounds / copied value / original final Rect.set / replaced at each change.
///
/// Main-thread invocation follows the original owner. Mutexes protect short field
/// accesses only; no listener, Context, Locale or Configuration API runs under them.
pub struct ConfigurationControllerImpl {
    context: Arc<dyn ConfigurationContext>,
    last_config: Configuration,
    in_car_mode: bool,
    fields: Mutex<Fields>,
}

impl ConfigurationControllerImpl {
    pub fn new(context: InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        Self::construct(Arc::new(context))
    }

    fn construct(context: Arc<dyn ConfigurationContext>) -> Result<Arc<Self>, CallbackFailure> {
        // Kotlin field initializers run before the init block's Context lookup.
        let last_config = Configuration::new()?;
        let current = context.configuration()?;
        let font_scale = current.font_scale()?;
        let density = current.density_dpi()?;
        let smallest_screen_width = current.smallest_screen_width_dp()?;
        let max_bounds = current.window_max_bounds()?;
        let in_car_mode = current.ui_mode() & 0x0f == 3;
        let ui_mode = current.ui_mode() & 0x30;
        let locales = Some(current.locales()?);
        let layout_direction = current.layout_direction()?;
        Ok(Arc::new(Self { context, last_config, in_car_mode,
            fields: Mutex::new(Fields { listeners: Vec::new(), density,
                smallest_screen_width, max_bounds, font_scale, ui_mode, locales,
                layout_direction }) }))
    }

    /// Original ArrayList.add permits duplicate registrations. The callback
    /// happens after insertion, and failure does not undo the registration.
    pub fn add_callback(&self, listener: Arc<dyn ConfigurationListener>)
        -> Result<(), CallbackFailure> {
        lock(&self.fields).listeners.push(listener.clone());
        listener.on_density_or_font_scale_changed()
    }

    /// Original ArrayList.remove removes the first matching object only.
    pub fn remove_callback(&self, listener: &Arc<dyn ConfigurationListener>) {
        let retired = {
            let mut fields = lock(&self.fields);
            fields.listeners.iter().position(|entry| Arc::ptr_eq(entry, listener))
                .map(|index| fields.listeners.remove(index))
        };
        drop(retired);
    }

    pub fn is_layout_rtl(&self) -> bool { lock(&self.fields).layout_direction == 1 }

    /// Retain the snapshot, but check the current registration before EACH call.
    /// A removed listener is skipped; a listener added during dispatch waits for
    /// a subsequent dispatch unless it already occurs in this original snapshot.
    fn notify(&self, snapshot: &[Arc<dyn ConfigurationListener>],
        call: impl Fn(&dyn ConfigurationListener) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        for listener in snapshot {
            let registered = lock(&self.fields).listeners.iter()
                .any(|current| Arc::ptr_eq(current, listener));
            if registered { call(listener.as_ref())?; }
        }
        Ok(())
    }

    pub fn notify_theme_changed(&self) -> Result<(), CallbackFailure> {
        let snapshot = lock(&self.fields).listeners.clone();
        self.notify(&snapshot, |listener| listener.on_theme_changed())
    }

    pub fn on_configuration_changed(&self, configuration: &Configuration)
        -> Result<(), CallbackFailure> {
        let snapshot = lock(&self.fields).listeners.clone();
        self.notify(&snapshot, |listener| listener.on_config_changed(configuration))?;
        // Read AFTER onConfigChanged: callbacks may mutate the same input.
        let font_scale = configuration.font_scale()?;
        let density = configuration.density_dpi()?;
        let ui_mode = configuration.ui_mode() & 0x30;
        let ui_mode_changed = ui_mode != lock(&self.fields).ui_mode;
        let density_changed = {
            let fields = lock(&self.fields);
            density != fields.density || font_scale != fields.font_scale
                || self.in_car_mode && ui_mode_changed
        };
        if density_changed {
            self.notify(&snapshot, |listener| listener.on_density_or_font_scale_changed())?;
            // Unlike the other branches, original assignments follow callbacks.
            let mut fields = lock(&self.fields);
            fields.density = density;
            fields.font_scale = font_scale;
        }

        let width = configuration.smallest_screen_width_dp()?;
        let width_changed = width != lock(&self.fields).smallest_screen_width;
        if width_changed {
            lock(&self.fields).smallest_screen_width = width;
            self.notify(&snapshot, |listener| listener.on_smallest_screen_width_changed())?;
        }

        let bounds = configuration.window_max_bounds()?;
        let bounds_changed = bounds != lock(&self.fields).max_bounds;
        if bounds_changed {
            lock(&self.fields).max_bounds = bounds;
            self.notify(&snapshot, |listener| listener.on_max_bounds_changed())?;
        }

        let locales = configuration.locales()?;
        let previous = lock(&self.fields).locales.clone();
        let locales_changed = previous.as_ref() != Some(&locales);
        drop(previous);
        if locales_changed {
            let retired = lock(&self.fields).locales.replace(locales);
            drop(retired);
            self.notify(&snapshot, |listener| listener.on_locale_list_changed())?;
        }

        if ui_mode_changed {
            self.context.reapply_theme()?;
            lock(&self.fields).ui_mode = ui_mode;
            self.notify(&snapshot, |listener| listener.on_ui_mode_changed())?;
        }

        let direction = configuration.layout_direction()?;
        if lock(&self.fields).layout_direction != direction {
            // Kotlin reads the input again for the assignment.
            let direction = configuration.layout_direction()?;
            lock(&self.fields).layout_direction = direction;
            self.notify(&snapshot, |listener| {
                listener.on_layout_direction_changed(self.is_layout_rtl())
            })?;
        }

        if self.last_config.update_from(configuration)? & 0x8000_0000 != 0 {
            self.notify(&snapshot, |listener| listener.on_theme_changed())?;
        }
        Ok(())
    }
}

impl crate::application_startables::ConfigurationController for ConfigurationControllerImpl {
    fn class_simple_name(&self) -> &'static str { "ConfigurationControllerImpl" }
    fn on_configuration_changed(&self, configuration: &Configuration)
        -> Result<(), CallbackFailure> {
        ConfigurationControllerImpl::on_configuration_changed(self, configuration)
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

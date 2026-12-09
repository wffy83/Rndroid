// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Activity's real superclass theme body and the same TaskDescription submission.
//! A selected APP calls this body for super.onApplyThemeResource; successful APP dispatch
//! alone never implies that this body or its Task/ACC receiver ran.
use crate::native_activity::{ActivityBaseReference, ActivityCallbackReference};
use crate::native_activity_manager_task_values::TaskDescription;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{Theme, styleables};
use std::sync::Arc;

impl ActivityBaseReference {
    /// The inherited ContextThemeWrapper.getTheme, including the actual synchronous virtual
    /// onApplyThemeResource. This is the original super body, not the APP's getTheme override.
    /// # Safety
    /// callback is this factory's same component capability on its actual calling thread.
    pub unsafe fn theme(&self, callback: &ActivityCallbackReference)
        -> Result<Option<Theme>, CallbackFailure> {
        self.0.context.theme(&|| callback.resources(), &|theme, resource, first|
            callback.on_apply_theme_resource(theme, resource, first))
    }

    /// Activity.setTheme first runs the actual ContextThemeWrapper body, then writes the
    /// same attached PhoneWindow. Both virtual calls target this same component.
    /// # Safety
    /// callback is this factory's same component capability on its original call thread.
    pub unsafe fn set_theme(&self, callback: &ActivityCallbackReference, resource: u32)
        -> Result<(), CallbackFailure> {
        self.0.context.set_theme(resource, &|| callback.resources(), &|theme, resource, first|
            callback.on_apply_theme_resource(theme, resource, first))?;
        let window = self.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        window.borrow_on_owner().set_theme(resource)
    }

    /// Original Activity.onApplyThemeResource, including embedded-parent Exception catch,
    /// explicit TypedArray.recycle and the same description's ActivityClient call. Every
    /// getColor reads the already-resolved value with this retained Theme/Resources owner.
    /// # Safety
    /// Called as the selected component's real synchronous super invocation on its owner.
    pub unsafe fn on_apply_theme_resource(&self, theme: &Theme, resource: u32, _first: bool)
        -> Result<(), CallbackFailure> {
        let parent = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .parent.clone();
        if let Some(parent) = parent {
            let copy = (|| {
                let parent = parent.retain()?;
                let source = parent.theme()?;
                theme.set_to(source.as_ref())
            })();
            if let Err(error) = copy {
                // Original catch(Exception): only the actual producer's positive
                // class facts match. Error/ThreadDeath/opaque CF remain untouched.
                if !native_throwable_sdk::is_exception(&error) { return Err(error); }
            }
            theme.apply_style(resource, false)?;
        } else {
            // The original ContextThemeWrapper.onApplyThemeResource uses force=true.
            theme.apply_style(resource, true)?;
        }

        let mut values = theme.obtain_styled_attributes_null_classified(
            &styleables::ACTIVITYTASKDESCRIPTION, 0, 0)?;
        let description = &self.0.task_description;
        if description.primary_color() == 0 {
            let color = values.get_color(styleables::ACTIVITYTASKDESCRIPTION_COLORPRIMARY, 0)?;
            if opaque_nonzero(color) { description.set_primary_color(color)?; }
        }
        let color = values.get_color(styleables::ACTIVITYTASKDESCRIPTION_COLORBACKGROUND, 0)?;
        if opaque_nonzero(color) { description.set_background_color(color)?; }
        let color = values.get_color(
            styleables::ACTIVITYTASKDESCRIPTION_COLORBACKGROUNDFLOATING, 0)?;
        if opaque_nonzero(color) { description.set_background_color_floating(color)?; }
        let color = values.get_color(styleables::ACTIVITYTASKDESCRIPTION_STATUSBARCOLOR, 0)?;
        if color != 0 { description.set_status_bar_color(color); }
        let color = values.get_color(styleables::ACTIVITYTASKDESCRIPTION_NAVIGATIONBARCOLOR, 0)?;
        if color != 0 { description.set_navigation_bar_color(color); }
        // Keep the actual getApplicationInfo at this point, after all five color mutations.
        // The H record's projected targetSdk cannot substitute the attached Context's value.
        if self.0.context.application_target_sdk()? >= 29 {
            description.set_ensure_status_bar_contrast_when_transparent(values.get_boolean_classified(
                styleables::ACTIVITYTASKDESCRIPTION_ENFORCESTATUSBARCONTRAST, false)?);
            description.set_ensure_navigation_bar_contrast_when_transparent(values.get_boolean_classified(
                styleables::ACTIVITYTASKDESCRIPTION_ENFORCENAVIGATIONBARCONTRAST, true)?);
        }
        // Java has an explicit recycle here, not a finally around the reads. An earlier
        // failure preserves color/contrast changes and does not synthesize a recycle call.
        values.recycle_classified()?;
        self.set_task_description(Some(description))
    }

    /// Activity.setTaskDescription preserves the receiver's hidden fields and sends its own
    /// TaskDescription allocation to the existing ActivityClientController.
    pub fn set_task_description(&self, description: Option<&Arc<TaskDescription>>)
        -> Result<(), CallbackFailure> {
        let current = &self.0.task_description;
        let description = description.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !Arc::ptr_eq(description, current) {
            current.copy_from_preserve_hidden_fields(description);
            if description.icon_filename().is_none() {
                if let Some(bitmap) = description.in_memory_icon()? {
                    let resources = self.paired_callback()?.resources_on_calling_thread()?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let size = crate::native_activity_manager_task_values::launcher_large_icon_size(&resources)?;
                    current.set_scaled_bitmap_icon(&bitmap, size)?;
                }
            }
        }
        let token = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .token.clone();
        crate::native_activity_task_manager_framework::activity_client::ActivityClient::get_instance()
            .set_task_description(token.as_ref(), current)
    }
}

fn opaque_nonzero(color: i32) -> bool { color != 0 && (color as u32 >> 24) == 255 }

// The existing Theme client still exposes an owned Native diagnostic for obtain and
// TypedArray's older Boolean/recycle APIs. It is deliberately Unknown, never an invented
// Throwable or evidence for the embedded-parent Exception catch. This legacy limit remains
// separate from getColor's required real Throwable/complex-Color producer pairing.
#[derive(Debug)]
struct ThemeDiagnostic(String);
impl std::fmt::Display for ThemeDiagnostic {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(&self.0)
    }
}
impl std::error::Error for ThemeDiagnostic {}
pub(super) fn theme_diagnostic(message: String) -> CallbackFailure {
    CallbackFailure::new(ThemeDiagnostic(message))
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View class compatibility fields, initialized by its first Context constructor.
//! This is the sole View class state, not a configuration, Activity or drawable cache.
use native_handler_runtime::CallbackFailure;
use std::sync::Mutex;

#[derive(Default)]
#[allow(dead_code)]
struct Fields {
    compatibility_done: bool,
    use_broken_make_measure_spec: bool,
    ignore_measure_cache: bool,
    use_zero_unspecified_measure_spec: bool,
    always_remeasure_exactly: bool,
    texture_view_ignores_drawable_setters: bool,
    preserve_margin_params_in_layout_param_conversion: bool,
    cascaded_drag_drop: bool,
    has_focusable_exclude_auto_focusable: bool,
    auto_focusable_off_ui_thread_wont_notify_parents: bool,
    use_default_focus_highlight: bool,
    throw_on_invalid_float_properties: bool,
    can_focus_zero_sized: bool,
    always_assign_focus: bool,
    accept_zero_size_drag_shadow: bool,
    broken_insets_dispatch: bool,
    broken_window_background: bool,
    force_layout_when_insets_changed: bool,
}
static FIELDS: Mutex<Fields> = Mutex::new(Fields {
    compatibility_done: false, use_broken_make_measure_spec: false,
    ignore_measure_cache: false, use_zero_unspecified_measure_spec: false,
    always_remeasure_exactly: false, texture_view_ignores_drawable_setters: false,
    preserve_margin_params_in_layout_param_conversion: false, cascaded_drag_drop: false,
    has_focusable_exclude_auto_focusable: false,
    auto_focusable_off_ui_thread_wont_notify_parents: false, use_default_focus_highlight: false,
    throw_on_invalid_float_properties: false, can_focus_zero_sized: false,
    always_assign_focus: false, accept_zero_size_drag_shadow: false,
    broken_insets_dispatch: false, broken_window_background: false,
    force_layout_when_insets_changed: false,
});

pub(super) fn auto_focus_off_ui_thread() -> bool {
    FIELDS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .auto_focusable_off_ui_thread_wont_notify_parents
}
pub(super) fn has_focusable_exclude_auto_focusable() -> bool {
    FIELDS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .has_focusable_exclude_auto_focusable
}

/// Original class-wide sBrokenWindowBackground, initialized by the first View
/// Context constructor rather than reclassified for each Decor/window.
pub(super) fn broken_window_background() -> bool {
    FIELDS.lock().unwrap_or_else(|error| error.into_inner()).broken_window_background
}

pub(super) fn throw_on_invalid_float_properties() -> bool {
    FIELDS.lock().unwrap_or_else(|error| error.into_inner()).throw_on_invalid_float_properties
}

pub(super) fn force_layout_when_insets_changed() -> bool {
    FIELDS.lock().unwrap_or_else(|error| error.into_inner()).force_layout_when_insets_changed
}

pub(super) fn preserve_margin_conversion() -> bool {
    FIELDS.lock().unwrap_or_else(|error| error.into_inner()).preserve_margin_params_in_layout_param_conversion
}
pub(super) fn ignore_measure_cache() -> bool {
    FIELDS.lock().unwrap_or_else(|error| error.into_inner()).ignore_measure_cache
}
pub(super) fn always_remeasure_exactly() -> bool {
    FIELDS.lock().unwrap_or_else(|error| error.into_inner()).always_remeasure_exactly
}
pub(super) fn use_zero_unspecified_measure_spec() -> bool {
    FIELDS.lock().unwrap_or_else(|error| error.into_inner()).use_zero_unspecified_measure_spec
}
pub(super) fn use_broken_make_measure_spec() -> bool {
    FIELDS.lock().unwrap_or_else(|error| error.into_inner()).use_broken_make_measure_spec
}
pub(super) fn can_focus_zero_sized() -> bool {
    FIELDS.lock().unwrap_or_else(|error| error.into_inner()).can_focus_zero_sized
}
pub(super) fn always_assign_focus()->bool{
    FIELDS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).always_assign_focus
}
pub(super) fn use_default_focus_highlight() -> bool {
    FIELDS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).use_default_focus_highlight
}
pub(super) fn broken_insets_dispatch() -> bool {
    FIELDS.lock().unwrap_or_else(|error| error.into_inner()).broken_insets_dispatch
}

/// Executes the original field writes around the actual second Context resource query.
/// No field lock spans that virtual read or the original other-owner static assignment.
/// # Safety
/// Called by View's actual Context constructor on its original callback owner.
pub(super) unsafe fn initialize<C: super::ViewContext + ?Sized>(context: &C,
    use_default_focus_highlight_resource: u32) -> Result<(), CallbackFailure> {
    if FIELDS.lock().unwrap_or_else(|error| error.into_inner()).compatibility_done {
        return Ok(());
    }
    let target = context.application_target_sdk()?;
    {
        let mut fields = FIELDS.lock().unwrap_or_else(|error| error.into_inner());
        fields.use_broken_make_measure_spec = target <= 17;
        fields.ignore_measure_cache = target < 19;
        fields.use_zero_unspecified_measure_spec = target < 23;
        fields.always_remeasure_exactly = target <= 23;
        fields.texture_view_ignores_drawable_setters = target <= 23;
        fields.preserve_margin_params_in_layout_param_conversion = target >= 24;
        fields.cascaded_drag_drop = target < 24;
        fields.has_focusable_exclude_auto_focusable = target < 26;
        fields.auto_focusable_off_ui_thread_wont_notify_parents = target < 26;
    }
    let resources = context.configuration_resources()?;
    let default_focus = resources.boolean(use_default_focus_highlight_resource)
        .map_err(super::resource_failure)?;
    {
        let mut fields = FIELDS.lock().unwrap_or_else(|error| error.into_inner());
        fields.use_default_focus_highlight = default_focus;
        fields.throw_on_invalid_float_properties = target >= 28;
        fields.can_focus_zero_sized = target < 28;
        fields.always_assign_focus = target < 28;
        fields.accept_zero_size_drag_shadow = target < 28;
        fields.broken_insets_dispatch = target < 30;
        fields.broken_window_background = target < 29;
    }
    // Original GradientDrawable class field belongs to that original drawable owner.
    // Do not put a duplicate angle flag in View, or always use rem_euclid in its inflater.
    crate::native_graphics_drawable::set_wrap_negative_angle_measurements(target >= 29);
    let mut fields = FIELDS.lock().unwrap_or_else(|error| error.into_inner());
    fields.force_layout_when_insets_changed = target < 30;
    fields.compatibility_done = true;
    Ok(())
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CompatibilityInfo.Translator, only its actual window/Insets callers.
//! The two final scales belong to this same per-CompatibilityInfo object. This
//! internal crate does not move process override state or create a display cache.
use crate::native_default_compatibility_info_client::CompatibilityInfo;
use native_handler_runtime::CallbackFailure;
use crate::native_insets_source_control::ControlList;
use crate::native_insets_state::InsetsState;
use crate::native_rect::Rect;
use std::sync::Arc;

/// Original CompatibilityInfo.applyOverrideScaleIfNeeded(MergedConfiguration).
/// The no-override return precedes nullable receiver dereference. Each argument
/// reads the same process field again, then mutates its original Configuration
/// object; the merged value is not recomputed from the first two.
pub fn apply_override_scale_to_merged_if_needed(
    merged: Option<&crate::native_configuration::MergedConfiguration>) -> Result<(), CallbackFailure> {
    if crate::native_default_compatibility_info_client::override_inverted_scale() == 1.0 {
        return Ok(());
    }
    let scale = crate::native_default_compatibility_info_client::override_inverted_scale();
    merged.ok_or_else(native_throwable_sdk::null_pointer_failure)?.global_reference()
        .with_fields_mut(|configuration| crate::native_default_compatibility_info_client::
            scale_configuration(scale, configuration));
    let scale = crate::native_default_compatibility_info_client::override_inverted_scale();
    merged.ok_or_else(native_throwable_sdk::null_pointer_failure)?.override_reference()
        .with_fields_mut(|configuration| crate::native_default_compatibility_info_client::
            scale_configuration(scale, configuration));
    let scale = crate::native_default_compatibility_info_client::override_inverted_scale();
    merged.ok_or_else(native_throwable_sdk::null_pointer_failure)?.merged_reference()
        .with_fields_mut(|configuration| crate::native_default_compatibility_info_client::
            scale_configuration(scale, configuration));
    Ok(())
}

/// The original immutable final fields. Stateful Canvas/Region buffers are not
/// represented by substitutes and must be paired at their actual consumers.
pub struct Translator {
    application_scale: f32,
    application_inverted_scale: f32,
}
impl Translator {
    /// Original getTranslator allocates only for SCALING_REQUIRED, rather than
    /// treating a process override or a scale comparison as that flag.
    pub fn for_info(info: &CompatibilityInfo) -> Option<Arc<Self>> {
        if info.compatibility_flags & 1 == 0 { None }
        else { Some(Arc::new(Self { application_scale: info.application_scale,
            application_inverted_scale: info.application_inverted_scale })) }
    }
    /// Same original final application scale for Surface/Window consumers.
    pub fn application_scale(&self) -> f32 { self.application_scale }
    /// Same original final reciprocal, not the live process override.
    pub fn application_inverted_scale(&self) -> f32 { self.application_inverted_scale }
    /// Original translateEventInScreenToAppWindow mutates this same event.
    pub fn translate_event_in_screen_to_app_window(&self, event: &crate::native_motion_event::MotionEvent) {
        event.scale(self.application_inverted_scale);
    }
    /// Original translateWindowLayout invokes the LayoutParams four-scalar
    /// scaling operation. Positive dimensions scale; sentinel dimensions stay.
    pub fn translate_window_layout(&self, params: &crate::native_window_manager_layout_params::WindowAttributes) {
        params.scale(self.application_scale);
    }
    /// Original length translation uses the final application scale, without
    /// integer rounding or a live process-override read.
    pub fn translate_length_in_app_window_to_screen(&self, length: f32) -> f32 {
        length * self.application_scale
    }
    /// Original PointF translation. dispatchMoved performs the subsequent
    /// double-precision +0.5 and Java narrowing, not rounding within Translator.
    pub fn translate_point_in_screen_to_app_window(&self, point: &mut [f32; 2]) {
        if self.application_inverted_scale != 1.0 {
            point[0] *= self.application_inverted_scale;
            point[1] *= self.application_inverted_scale;
        }
    }
    /// Original nullable Rect translation; no callback or owner lookup occurs.
    pub fn translate_rect_in_screen_to_app_window(&self, rect: Option<&mut Rect>) {
        if let Some(rect) = rect { rect.scale(self.application_inverted_scale); }
    }
    /// Original nullable app-window-to-screen Rect.scale uses the final scale.
    pub fn translate_rect_in_app_window_to_screen(&self, rect: Option<&mut Rect>) {
        if let Some(rect) = rect { rect.scale(self.application_scale); }
    }
    /// Original translateInsetsState always dereferences State, including at one.
    pub fn translate_insets_state_in_screen_to_app_window(&self, state: Option<&mut InsetsState>)
        -> Result<(), CallbackFailure> {
        state.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .scale(self.application_inverted_scale)
    }
    /// Original fixed array and live elements; null array and scale==1 return
    /// before element reads, null elements skip, and a null hint still throws.
    pub fn translate_source_controls_in_screen_to_app_window(&self, controls: Option<&ControlList>)
        -> Result<(), CallbackFailure> {
        let Some(controls) = controls else { return Ok(()); };
        let scale = self.application_inverted_scale;
        if scale == 1.0 { return Ok(()); }
        for index in 0..controls.len() {
            let Some(control) = (unsafe { controls.get(index) }) else { continue; };
            let hint = control.insets_hint().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            control.set_insets_hint(Some(hint.map(|value| (scale * value as f32) as i32)));
        }
        Ok(())
    }
}

// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original tutorial constructor and synchronous display-layout replay.
//! No tutorial/background view is created by these original entry calls.
use crate::{background_window_manager::BackgroundWindowManager,
    display_layout::DisplayLayout, one_handed_settings_util::OneHandedSettingsUtil,
    one_handed_state::OnStateChangedListener,
    one_handed_transition_callback::{OneHandedTransitionCallback, TransitionBounds}};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_value_animator_client::ValueAnimator;
use std::sync::{Arc, Mutex, MutexGuard};
struct Fields {
    current_state: i32,
    display_bounds: Option<Arc<Mutex<[i32; 4]>>>,
    tutorial_area_height: i32,
    alpha_transition_start: f32,
    _alpha_animator: Option<ValueAnimator>,
    _tutorial_view: Option<native_view_client::ViewMember>,
    _target_view_container: Option<native_view_client::ViewMember>,
}
/// Same original Shell tutorial owner and its not-yet-created view fields.
pub struct OneHandedTutorialHandler {
    _context: InwardApplicationContext,
    // This is the actual provided WindowManager object; it is never fabricated
    // from Context WM metrics or replaced by a second Windowless superclass.
    _window_manager: native_context_sdk::WindowManager,
    background: Arc<BackgroundWindowManager>,
    tutorial_height_ratio: f32,
    _alpha_animation_duration_millis: i32,
    fields: Mutex<Fields>,
}
impl OneHandedTutorialHandler {
    /// Original field assignments, then fraction and duration resource reads.
    pub fn new(context: InwardApplicationContext, settings: &OneHandedSettingsUtil,
        window_manager: native_context_sdk::WindowManager, background: Arc<BackgroundWindowManager>)
        -> Result<Arc<Self>, CallbackFailure> {
        let actual = context.rooted()?;
        let view = Context::from_borrowed(actual.as_abi());
        let ratio = settings.translation_fraction(&view)?;
        let duration = settings.transition_duration(&view)?;
        Ok(Arc::new(Self { _context: context, _window_manager: window_manager,
            background, tutorial_height_ratio: ratio, _alpha_animation_duration_millis: duration,
            fields: Mutex::new(Fields { current_state: 0, display_bounds: None,
                tutorial_area_height: 0, alpha_transition_start: 0.0, _alpha_animator: None,
                _tutorial_view: None, _target_view_container: None }) }))
    }
    /// Original newly allocated Rect, height/alpha commits, then same background callback.
    pub fn on_display_changed(&self, layout: &DisplayLayout) {
        let bounds = Arc::new(Mutex::new([0, 0, layout.width(), layout.height()]));
        let retired = lock(&self.fields).display_bounds.replace(bounds.clone());
        drop(retired);
        let height = {
            let bounds = lock(&bounds);
            bounds[3].wrapping_sub(bounds[1])
        };
        let height = native_java_math_sdk::round_float(height as f32 * self.tutorial_height_ratio);
        lock(&self.fields).tutorial_area_height = height;
        let height = { lock(&self.fields).tutorial_area_height };
        lock(&self.fields).alpha_transition_start = height as f32 * 0.6;
        self.background.on_display_changed(layout);
    }
    /// Current constructor state getter for the same owner, without a copied tutorial.
    pub fn current_state(&self) -> i32 { lock(&self.fields).current_state }
    /// Original background callback precedes removal and the active-state guard.
    /// The initial STATE_NONE/null target returns normally even when the feature
    /// setting is enabled. Positive view/attachment and animation work is not
    /// replaced with a no-op or guessed isAttachedToWindow result.
    pub fn on_configuration_changed(&self) -> Result<(), CallbackFailure> {
        self.background.on_configuration_changed()?;
        if lock(&self.fields)._target_view_container.is_some() {
            return Err(unpaired("OneHanded Tutorial existing target attachment/removal is not migrated"));
        }
        let current = lock(&self.fields).current_state;
        if current == 1 || current == 2 {
            return Err(unpaired("OneHanded Tutorial configuration view attach/theme/transition is not migrated"));
        }
        Ok(())
    }
}
impl OnStateChangedListener for OneHandedTutorialHandler {
    fn on_state_changed(&self, state: i32) -> Result<(), CallbackFailure> {
        lock(&self.fields).current_state = state;
        self.background.on_state_changed(state);
        match state {
            1 => Err(unpaired("OneHanded Tutorial view attach/theme/alpha transition is not migrated")),
            2 => Err(unpaired("OneHanded Tutorial checkTransitionEnd/setupAlphaTransition is not migrated")),
            0 | 3 => {
                let positive = { let fields = lock(&self.fields);
                    fields._alpha_animator.is_some() || fields._target_view_container.is_some() };
                if positive { return Err(unpaired("OneHanded Tutorial existing animation/window retirement is not migrated")); }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}
impl OneHandedTransitionCallback for OneHandedTutorialHandler {
    fn on_start_finished(&self, _bounds: TransitionBounds) -> Result<(), CallbackFailure> {
        if lock(&self.fields)._target_view_container.is_none() { return Ok(()); }
        Err(unpaired("OneHanded Tutorial target background-color update is not migrated"))
    }
    fn on_stop_finished(&self, _bounds: TransitionBounds) -> Result<(), CallbackFailure> {
        self.background.remove_background_layer()
    }
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        format!("NativeDiagnostic: {message}")))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/statusbar/phone/PhoneStatusBarTransitions.java
// Copyright (C) 2013 The Android Open Source Project

//! PhoneStatusBarTransitions and the original BarBackgroundDrawable on the window child.
use crate::{status_bar_content_insets_provider::ids, status_bar_window_controller::ids as framework_ids};
use native_canvas_sdk::Canvas;
use native_drawable_client::{Drawable, DrawableCallbacks, DrawableClass, DrawableOverrides};
use native_graphics_paint_client::Paint;
use native_handler_runtime::{CallbackFailure, Looper, LooperError};
use native_system_clock_client::elapsed_realtime;
use native_system_resources_client::ResourceReadError;
use native_throwable_sdk::null_pointer_failure;
use native_view_client::{View, ViewMember};
use std::{cell::{Cell, RefCell}, rc::Rc};

const BACKGROUND_DURATION: i64 = 200;
const LIGHTS_OUT_DURATION: i64 = 1500;
const DEFAULT_DURATION: i64 = 300;
const DRAWABLE: &str = "com.android.systemui.statusbar.phone.BarTransitions$BarBackgroundDrawable";

/// Original BarTransitions mode identities used by the status and navigation bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Transparent,
    SemiTransparent,
    Translucent,
    LightsOut,
    Opaque,
    Warning,
    LightsOutTransparent,
}

impl Mode {
    pub(crate) fn lights_out(self) -> bool {
        matches!(self, Self::LightsOut | Self::LightsOutTransparent)
    }

    pub(crate) fn opaque(self) -> bool {
        matches!(self, Self::LightsOut | Self::Opaque | Self::Warning)
    }

    pub(crate) fn transparent(self) -> bool {
        matches!(self, Self::Transparent | Self::LightsOutTransparent)
    }

    pub(crate) fn with_opaque_fallback(self, always_opaque: bool) -> Self {
        if !always_opaque { return self; }
        match self {
            Self::Transparent | Self::SemiTransparent | Self::Translucent => Self::Opaque,
            Self::LightsOutTransparent => Self::LightsOut,
            _ => self,
        }
    }
}

/// Same collapsed status bar, with transitions applied to its original three children.
pub struct PhoneStatusBarTransitions {
    background: BarBackground,
    start: ViewMember,
    icons: ViewMember,
    battery: ViewMember,
    opaque_alpha: f32,
    always_opaque: Cell<bool>,
    mode: Cell<Mode>,
}

impl PhoneStatusBarTransitions {
    /// Both original window Views stay borrowed through the installation.
    pub fn new(bar: &View, background: &View) -> Result<Rc<Self>, CallbackFailure> {
        let resources = bar.resources()?.ok_or_else(null_pointer_failure)?;
        let opaque_alpha = resources.fraction(ids::STATUS_BAR_ICON_DRAWING_ALPHA, 1, 1)
            .map_err(ResourceReadError::into_callback_failure)?;
        let child = |id| -> Result<ViewMember, CallbackFailure> {
            Ok(bar.find_view_by_id(id)?.ok_or_else(null_pointer_failure)?.into_member())
        };
        let original = BarBackground::new(background, ids::STATUS_BACKGROUND)?;
        background.set_background(Some(original.drawable()))?;
        let transitions = Rc::new(Self {
            background: original, opaque_alpha,
            start: child(ids::START_SIDE_EXCEPT_HEADS_UP as i32)?,
            icons: child(ids::STATUS_ICONS as i32)?,
            battery: child(ids::BATTERY as i32)?,
            always_opaque: Cell::new(false), mode: Cell::new(Mode::Transparent),
        });
        transitions.background.apply_mode(Mode::Transparent, false)?;
        transitions.apply_mode(Mode::Transparent, false)?;
        Ok(transitions)
    }

    pub fn set_always_opaque(&self, always_opaque: bool) {
        self.always_opaque.set(always_opaque);
    }

    /// Changes the original child and background alpha on SystemUI MAIN.
    pub fn transition_to(&self, mode: Mode, animate: bool) -> Result<(), CallbackFailure> {
        let mode = mode.with_opaque_fallback(self.always_opaque.get());
        if self.mode.replace(mode) == mode { return Ok(()); }
        self.background.apply_mode(mode, animate)?;
        self.apply_mode(mode, animate)
    }

    fn apply_mode(&self, mode: Mode, animate: bool) -> Result<(), CallbackFailure> {
        let alpha = if mode.lights_out() { 0.0 } else if mode.opaque() { self.opaque_alpha } else { 1.0 };
        let battery_alpha = if mode.lights_out() { 0.5 } else { alpha };
        let duration = if mode.lights_out() { LIGHTS_OUT_DURATION } else { DEFAULT_DURATION };
        let targets = [(&self.start, alpha), (&self.icons, alpha), (&self.battery, battery_alpha)];
        for (child, _) in targets {
            child.with_rooted(|child| child.view().animate()?.cancel())?;
        }
        for (child, alpha) in targets {
            child.with_rooted(|child| {
                if animate {
                    let animator = child.view().animate()?;
                    animator.set_start_delay(0)?.set_duration(duration)?.alpha(alpha)?;
                    Ok(())
                } else {
                    child.view().set_alpha(alpha)
                }
            })?;
        }
        Ok(())
    }

    /// Called before the fragment removes its original visual tree.
    pub fn destroy(&self) -> Result<(), CallbackFailure> {
        for child in [&self.start, &self.icons, &self.battery] {
            child.with_rooted(|child| child.view().animate()?.cancel())?;
        }
        self.background.finish_animation()
    }
}

#[derive(Clone, Copy)]
struct Transition {
    start: i64,
    from_color: u32,
    from_gradient_alpha: i32,
}

#[derive(Clone, Copy, Default)]
struct BackgroundState {
    mode: Option<Mode>,
    transition: Option<Transition>,
    color: u32,
    gradient_alpha: i32,
}

struct BarBackgroundDrawable {
    opaque: u32,
    semi_transparent: u32,
    transparent: u32,
    warning: u32,
    gradient: Drawable,
    paint: RefCell<Paint>,
    state: Cell<BackgroundState>,
}

/// The original drawable and the exact MAIN fields installed by its constructor.
pub(crate) struct BarBackground {
    drawable: Drawable,
    fields: Rc<BarBackgroundDrawable>,
}

impl BarBackground {
    pub(crate) fn new(view: &View, gradient_id: u32) -> Result<Self, CallbackFailure> {
        if !Looper::is_current_main_thread() {
            return Err(CallbackFailure::new(LooperError::WrongThread));
        }
        let resources = view.resources()?.ok_or_else(null_pointer_failure)?;
        let theme = view.context()?.theme()?.ok_or_else(null_pointer_failure)?;
        let color = |id| resources.color_with_theme(id, Some(&theme))
            .map_err(ResourceReadError::into_callback_failure);
        let mut error = theme.obtain_styled_attributes_null_classified(&[framework_ids::COLOR_ERROR], 0, 0)?;
        let warning = error.get_color(0, 0)? as u32;
        error.recycle_classified()?;
        let gradient = resources.drawable_for_density(gradient_id, 0, Some(&theme))?
            .ok_or_else(null_pointer_failure)?;
        let fields = Rc::new(BarBackgroundDrawable {
            opaque: color(ids::BAR_BACKGROUND_OPAQUE)?,
            semi_transparent: color(framework_ids::BAR_BACKGROUND_SEMI_TRANSPARENT)?,
            transparent: color(ids::BAR_BACKGROUND_TRANSPARENT)?,
            warning, gradient, paint: RefCell::new(Paint::new(0)?),
            state: Cell::new(BackgroundState::default()),
        });
        let drawable = Drawable::new_subclass(CLASS.local::<Overrides>(fields.clone()))?;
        Ok(Self { drawable, fields })
    }

    pub(crate) fn drawable(&self) -> &Drawable { &self.drawable }

    pub(crate) fn apply_mode(&self, mode: Mode, animate: bool) -> Result<(), CallbackFailure> {
        let mut state = self.fields.state.get();
        if state.mode == Some(mode) { return Ok(()); }
        state.mode = Some(mode);
        state.transition = animate.then(|| Transition {
            start: elapsed_realtime(), from_color: state.color, from_gradient_alpha: state.gradient_alpha,
        });
        self.fields.state.set(state);
        // The typed fields retain the matching declaring class on SystemUI MAIN.
        self.drawable.invalidate_self()
    }

    pub(crate) fn finish_animation(&self) -> Result<(), CallbackFailure> {
        let mut state = self.fields.state.get();
        if state.transition.take().is_none() { return Ok(()); }
        self.fields.state.set(state);
        self.drawable.invalidate_self()
    }
}

impl BarBackgroundDrawable {
    unsafe fn draw(&self, owner: &Drawable, canvas: &Canvas) -> Result<(), CallbackFailure> {
        let mut state = self.state.get();
        let target = match state.mode {
            Some(Mode::Warning) => self.warning,
            Some(Mode::Translucent | Mode::SemiTransparent) => self.semi_transparent,
            Some(Mode::Transparent | Mode::LightsOutTransparent) => self.transparent,
            _ => self.opaque,
        };
        if let Some(transition) = state.transition {
            let elapsed = elapsed_realtime().saturating_sub(transition.start);
            if elapsed < BACKGROUND_DURATION {
                let fraction = (elapsed as f32 / BACKGROUND_DURATION as f32).clamp(0.0, 1.0);
                state.color = interpolate_color(transition.from_color, target, fraction);
                state.gradient_alpha = (transition.from_gradient_alpha as f32 * (1.0 - fraction)) as i32;
            } else {
                state.transition = None;
            }
        }
        if state.transition.is_none() {
            state.color = target;
            state.gradient_alpha = 0;
        }
        self.state.set(state);
        if state.gradient_alpha > 0 {
            unsafe { self.gradient.set_alpha(state.gradient_alpha) }?;
            self.gradient.draw(canvas)?;
        }
        if state.color >> 24 != 0 {
            let mut paint = self.paint.borrow_mut();
            paint.set_color(state.color);
            canvas.draw_paint(&paint)?;
        }
        if state.transition.is_some() { owner.invalidate_self()?; }
        Ok(())
    }
}

fn interpolate_color(from: u32, to: u32, fraction: f32) -> u32 {
    let component = |shift| {
        let start = ((from >> shift) & 255u32) as f32;
        let target = ((to >> shift) & 255u32) as f32;
        ((fraction * target + start * (1.0 - fraction)) as u32) << shift
    };
    component(24) | component(16) | component(8) | component(0)
}

static CLASS: DrawableClass<BarBackgroundDrawable> = DrawableClass::new(DRAWABLE);

struct Overrides;
impl DrawableOverrides<BarBackgroundDrawable> for Overrides {
    const CALLBACKS: DrawableCallbacks<BarBackgroundDrawable> = DrawableCallbacks {
        draw: Some(|fields, drawable, canvas| unsafe { fields.draw(drawable, canvas) }),
        on_bounds_change: Some(|fields, _, l, t, r, b| fields.gradient.set_bounds([l, t, r, b])),
        set_alpha: Some(|_, _, _| Ok(())),
        set_color_filter: Some(|_, _, _| Ok(())),
        get_opacity: Some(|_, _| Ok(-3)),
        ..DrawableCallbacks::INHERITED
    };
}

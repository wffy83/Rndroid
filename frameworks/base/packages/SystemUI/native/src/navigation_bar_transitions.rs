// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/navigationbar/NavigationBarTransitions.java
// Copyright (C) 2020 The Android Open Source Project

//! NavigationBarTransitions on the original NavigationBarView and its current nav_buttons.
use crate::{
    navigation_bar::layout_ids,
    navigation_bar_inflater_view::GESTURAL_MODE,
    navigation_bar_view::{self, NavigationBarView},
    phone_status_bar_transitions::{BarBackground, Mode},
};
use native_handler_runtime::{CallbackFailure, Handler};
use native_system_resources_client::ResourceReadError;
use native_throwable_sdk::null_pointer_failure;
use native_view_client::{OwnedView, ViewMember, ViewOwner};
use std::{cell::Cell, rc::Rc};

const APPEARANCE_OPAQUE_NAVIGATION_BARS: i32 = 1 << 1;
const APPEARANCE_LOW_PROFILE_BARS: i32 = 1 << 2;
const APPEARANCE_SEMI_TRANSPARENT_NAVIGATION_BARS: i32 = 1 << 6;
const LIGHTS_OUT_DURATION: i64 = 1500;
const LIGHTS_IN_DURATION: i64 = 250;

pub(crate) struct NavigationBarTransitions {
    view: ViewMember<NavigationBarView>,
    handler: Handler,
    background: BarBackground,
    mode: Cell<Mode>,
    dark_intensity: Cell<f32>,
    lights_out: Cell<bool>,
    auto_dim: Cell<bool>,
    wallpaper_visible: Cell<bool>,
    allow_dim_without_wallpaper: bool,
}

impl NavigationBarTransitions {
    /// Uses the same BarBackground implementation used by the status bar.
    pub(crate) fn new(bar: &OwnedView<NavigationBarView>, handler: Handler)
        -> Result<Rc<Self>, CallbackFailure> {
        let resources = bar.view().resources()?.ok_or_else(null_pointer_failure)?;
        let allow_dim_without_wallpaper = resources.boolean(layout_ids::ALLOW_AUTO_DIM_NO_WALLPAPER)
            .map_err(ResourceReadError::into_callback_failure)?;
        let background = BarBackground::new(bar.view(), layout_ids::NAV_BACKGROUND)?;
        bar.view().set_background(Some(background.drawable()))?;
        let transitions = Rc::new(Self {
            view: bar.member(), handler, background, allow_dim_without_wallpaper,
            mode: Cell::new(Mode::Transparent), dark_intensity: Cell::new(0.0),
            lights_out: Cell::new(false), auto_dim: Cell::new(false),
            wallpaper_visible: Cell::new(false),
        });
        navigation_bar_view::set_transitions(bar, Rc::downgrade(&transitions));
        transitions.background.apply_mode(Mode::Transparent, false)?;
        transitions.apply_lights_out(false, true)?;
        Ok(transitions)
    }

    pub(crate) fn transition_to(&self, mode: Mode, animate: bool) -> Result<(), CallbackFailure> {
        if self.mode.replace(mode) == mode {
            return Ok(());
        }
        self.background.apply_mode(mode, animate)?;
        self.apply_lights_out(animate, false)
    }

    pub(crate) fn set_wallpaper_visibility(&self, visible: bool) -> Result<(), CallbackFailure> {
        self.wallpaper_visible.set(visible);
        self.apply_lights_out(true, false)
    }

    pub(crate) fn set_auto_dim(&self, requested: bool, display: i32, default_display: i32, nav_mode: i32)
        -> Result<(), CallbackFailure> {
        if requested && display == default_display && nav_mode == GESTURAL_MODE {
            return Ok(());
        }
        if self.auto_dim.replace(requested) == requested {
            return Ok(());
        }
        self.apply_lights_out(true, false)
    }

    pub(crate) fn apply_dark_intensity(&self, intensity: f32) -> Result<(), CallbackFailure> {
        self.dark_intensity.set(intensity);
        if self.auto_dim.get() {
            self.apply_lights_out(false, true)?;
        }
        Ok(())
    }

    pub(crate) fn apply_lights_out(&self, animate: bool, force: bool) -> Result<(), CallbackFailure> {
        let mode = self.mode.get();
        let lights_out = mode.lights_out() || (self.allow_dim_without_wallpaper && self.auto_dim.get()
            && !self.wallpaper_visible.get() && mode != Mode::Warning);
        if self.lights_out.replace(lights_out) == lights_out && !force {
            return Ok(());
        }
        let bar = self.view.acquire(&ViewOwner::on_handler(&self.handler)?)?;
        let buttons = navigation_bar_view::current_nav_buttons(&bar)?;
        let animator = buttons.view().animate()?;
        animator.cancel()?;
        let alpha = if lights_out { 0.6 + self.dark_intensity.get() / 10.0 } else { 1.0 };
        if animate {
            let duration = if lights_out { LIGHTS_OUT_DURATION } else { LIGHTS_IN_DURATION };
            animator.alpha(alpha)?.set_duration(duration)?.start()
        } else {
            buttons.view().set_alpha(alpha)
        }
    }

    pub(crate) fn destroy(&self) -> Result<(), CallbackFailure> {
        let canceled = ViewOwner::on_handler(&self.handler)
            .and_then(|owner| self.view.acquire(&owner))
            .and_then(|bar| {
                navigation_bar_view::set_transitions(&bar, std::rc::Weak::new());
                navigation_bar_view::current_nav_buttons(&bar)?.view().animate()?.cancel()
            });
        canceled.and(self.background.finish_animation())
    }
}

pub(crate) fn transition_mode(transient: bool, appearance: i32) -> Mode {
    if transient {
        return Mode::SemiTransparent;
    }
    let low_profile = appearance & APPEARANCE_LOW_PROFILE_BARS != 0;
    let opaque = appearance & APPEARANCE_OPAQUE_NAVIGATION_BARS != 0;
    match (low_profile, opaque) {
        (true, true) => Mode::LightsOut,
        (true, false) => Mode::LightsOutTransparent,
        (false, true) => Mode::Opaque,
        (false, false) if appearance & APPEARANCE_SEMI_TRANSPARENT_NAVIGATION_BARS != 0 =>
            Mode::SemiTransparent,
        _ => Mode::Transparent,
    }
}

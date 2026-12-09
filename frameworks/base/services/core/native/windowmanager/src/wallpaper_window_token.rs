// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/WallpaperWindowToken.java
// Copyright (C) 2016 The Android Open Source Project

//! WallpaperWindowToken's real subclass fields on its same WindowToken allocation.
//! Its token stays in DisplayContent's existing map and WallpaperController list.
use crate::window_manager::{display_area::DisplayAreaObject, display_content::DisplayContent,
    window_token::WindowToken, wms_instance::WindowManagerService};
use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

pub(super) struct WallpaperFields { show_when_locked: AtomicBool }

impl WindowToken {
    pub(in crate::window_manager) fn new_wallpaper(service: &Arc<WindowManagerService>,
        atm: &ActivityTaskManagerAuthority, token: binder::SpIBinder,
        display: &Arc<DisplayContent>,
        options: Option<&native_framework::native_bundle_object::BundleReference>)
        -> Result<Arc<Self>, CallbackFailure> {
        // super registers with the display before the original subclass suffix.
        let token = Self::construct(service, atm, token, 2013, display,
            crate::window_manager::window_token::WindowTokenOptions::registered(options),
            Some(WallpaperFields { show_when_locked: AtomicBool::new(false) }))?;
        display.wallpaper_controller_for_window()?.add_wallpaper_token(token.clone());
        token.set_wallpaper_fullscreen()?;
        Ok(token)
    }
    pub(in crate::window_manager) fn is_wallpaper_token(&self) -> bool { self.wallpaper.is_some() }
    pub(in crate::window_manager) fn can_show_when_locked(&self) -> Result<bool, CallbackFailure> {
        Ok(self.wallpaper.as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            "asWallpaperToken called on an ordinary WindowToken"))?
            .show_when_locked.load(Ordering::Relaxed))
    }
    pub(in crate::window_manager) fn set_show_when_locked(self: &Arc<Self>, value: bool)
        -> Result<(), CallbackFailure> {
        let fields = self.wallpaper.as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            "setShowWhenLocked called on an ordinary WindowToken"))?;
        if fields.show_when_locked.load(Ordering::Relaxed) == value { return Ok(()); }
        // Commit precedes the original resource/property-derived policy and reordering.
        fields.show_when_locked.store(value, Ordering::Relaxed);
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if display.wallpaper_controller_for_window()?.lockscreen_live_wallpaper_enabled()? {
            self.parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .position_child(self.clone(), if value { i32::MIN } else { i32::MAX }, false)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn update_wallpaper_windows_in_transition(self: &Arc<Self>, visible: bool)
        -> Result<(), CallbackFailure> {
        let transition = self.fields(|state| state.container.transition_controller())?;
        if transition.is_collecting() && self.fields(|state| state.container.visible_requested())? != visible {
            self.waiting_to_show.store(true, Ordering::Relaxed);
        }
        self.update_wallpaper_windows(visible)
    }

    pub(in crate::window_manager) fn update_wallpaper_windows(self: &Arc<Self>, visible: bool) -> Result<(), CallbackFailure> {
        if self.fields(|state| state.container.visible_requested())? != visible {
            if native_framework::native_protolog_owner::wm_debug_wallpaper_enabled() {
                let token = self.binder_diagnostic_text()?;
                native_framework::native_protolog_owner::debug_wm_debug_wallpaper_token(0, &token, visible)?;
            }
            self.set_wallpaper_visibility(visible)?;
        }
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let target = display.wallpaper_controller_for_window()?.wallpaper_target_for_surface();
        if visible {
            if let Some(target) = target {
                let service = self.service_for_window()?;
                if service.recents_animation_controller_for_keep_clear().is_some() {
                    return Err(crate::window_manager::display_area::ordering_failure(
                        "WallpaperWindowToken live Recents fixed-rotation query is not paired"));
                }
                if target.activity_record()?.map_or(true, |activity| activity.is_visible_requested())
                    && target.token.fixed_rotation_transform_state()?.is_some() {
                    crate::window_manager::window_token::WindowTokenReference::Token(self.clone())
                        .link_fixed_rotation(&target.token)?;
                }
            }
        }
        if self.fields(|state| state.container.transition_controller())?.is_shell_transitions_enabled() {
            return Ok(());
        }
        self.set_wallpaper_visible(visible)
    }

    fn set_wallpaper_visible(&self, visible: bool) -> Result<(), CallbackFailure> {
        let was_visible = self.fields(|state| state.client_visible)?;
        self.set_client_visible(visible)?;
        if visible && !was_visible {
            let count = self.animation_children()?.len();
            for index in (0..count).rev() {
                let child = self.animation_children()?.get(index).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                child.as_window_state().expect("WallpaperWindowToken children have WindowState class")
                    .retained_window_reference().window.request_update_wallpaper_for_visibility()?;
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn set_wallpaper_visibility(self: &Arc<Self>, visible: bool) -> Result<(), CallbackFailure> {
        let transition = self.fields(|state| state.container.transition_controller())?;
        if self.fields(|state| state.container.visible_requested())? != visible {
            transition.collect_transition_participant(self.clone(), false)?;
            self.set_visible_requested(visible)?;
        }
        if !visible && (transition.in_transition()
            || self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .app_transition_for_launch()?.is_running()) {
            return Ok(());
        }
        self.commit_wallpaper_visibility(visible)
    }

    pub(in crate::window_manager) fn commit_wallpaper_visibility(&self, visible: bool) -> Result<(), CallbackFailure> {
        if visible == self.is_visible() || self.waiting_to_show.load(Ordering::Relaxed) { return Ok(()); }
        if native_framework::native_protolog_owner::wm_debug_app_transitions_enabled() {
            let token = self.diagnostic_name()?;
            let actual_visible = self.is_visible();
            let requested = self.fields(|state| state.container.visible_requested())?;
            native_framework::native_protolog_owner::verbose_wm_debug_app_transitions_token(
                0, &token, actual_visible, requested)?;
        }
        self.set_visible_requested(visible)?;
        self.set_wallpaper_visible(visible)
    }

    // WallpaperController.wallpaperTransitionReady is outside the current receiver prefix.
    #[allow(dead_code)]
    pub(in crate::window_manager) fn has_visible_not_drawn_wallpaper(&self) -> Result<bool, CallbackFailure> {
        if !self.is_visible() { return Ok(false); }
        let count = self.animation_children()?.len();
        for index in (0..count).rev() {
            let child = self.animation_children()?.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let window = child.as_window_state().expect("WallpaperWindowToken children have WindowState class")
                .retained_window_reference();
            if !window.window.is_drawn() && window.is_visible() { return Ok(true); }
        }
        Ok(false)
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! TextView's selected lifecycle overrides on its same whole allocation.
use super::TextView;
use native_handler_runtime::CallbackFailure;
use crate::native_view::{View, ViewObject};

impl TextView {
    pub(super) unsafe fn on_window_focus_changed(&self, has_focus: bool, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.view.on_window_focus_changed_super(self, has_focus,read)?;
        if let Some(editor) = self.editor() { editor.on_window_focus_changed(has_focus,read)?; }
        self.start_stop_marquee(has_focus)
    }
    pub(super) unsafe fn on_attached_to_window(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.view.on_attached_to_window_super(self, read)?;
        if let Some(editor) = self.editor() { editor.on_attached_to_window(read)?; }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).pre_draw_listener_detached {
            let observer = self.view.observer_in_read(read)?;
            observer.add_on_pre_draw_listener(Some(self.pre_draw_callback()))?;
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).pre_draw_listener_detached = false;
        }
        Ok(())
    }

    pub(super) unsafe fn on_detached_from_window_internal(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.stop_marquee()?;
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).pre_draw_registered {
            let observer = self.view.observer_in_read(read)?;
            observer.remove_on_pre_draw_listener(Some(&self.pre_draw_callback()))?;
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).pre_draw_listener_detached = true;
        }
        self.reset_compound_drawables();
        if let Some(editor) = self.editor() { editor.on_detached_from_window(read)?; }
        self.view.on_detached_from_window_internal_super(self, read)
    }

    pub(super) unsafe fn jump_drawables_to_current_state(&self, source: Option<&crate::native_view::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        <View as ViewObject>::jump_drawables_to_current_state(self.view.as_ref(), source)?;
        self.jump_compound_drawables()
    }

    pub(super) unsafe fn drawable_state_changed(&self, source: Option<&crate::native_view::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        self.view.drawable_state_changed_super(self,source)?;
        let mut stateful = false;
        for slot in 0..3 {
            let color = {
                let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                match slot { 0 => fields.text_color.clone(), 1 => fields.hint_color.clone(),
                    _ => fields.link_color.clone() }
            };
            if match color.as_ref() { Some(color) => color.is_stateful()?, None => false } {
                stateful = true;
                break;
            }
        }
        if stateful { self.update_text_colors(source)?; }
        self.update_compound_drawable_state(source)
    }
}

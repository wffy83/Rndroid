// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Base View accessibility actions on the original hierarchy owner.
use super::{View, ViewObject, ViewReference};
use crate::{native_accessibility_node_info::action, native_bundle_object::BundleReference};
use native_handler_runtime::CallbackFailure;

type Result<T> = std::result::Result<T, CallbackFailure>;

impl ViewReference {
    pub(crate) unsafe fn perform_accessibility_action(&self, action: i32,
        arguments: Option<&BundleReference>,
    ) -> Result<bool> {
        if unsafe { self.allocation()?.perform_accessibility_action_internal(action, arguments)? } {
            return Ok(true);
        }
        if let Some(delegate) = self.view().accessibility_delegate() {
            return unsafe { delegate.perform_action(self, action) };
        }
        Ok(false)
    }
}

impl View {
    pub(crate) unsafe fn perform_accessibility_action_super(&self, receiver: &dyn ViewObject,
        action: i32, _arguments: Option<&BundleReference>,
    ) -> Result<bool> {
        match action {
            action::CLICK if self.is_clickable() => {
                unsafe { self.perform_click_internal(receiver)?; }
                Ok(true)
            }
            action::LONG_CLICK if self.is_long_clickable() => {
                unsafe { receiver.perform_long_click()?; }
                Ok(true)
            }
            action::FOCUS if !receiver.has_focus() => {
                let root = self.view_root()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                unsafe { root.ensure_touch_mode(false)?; }
                unsafe { receiver.request_focus(130, None) }
            }
            action::CLEAR_FOCUS if receiver.has_focus() => {
                unsafe { receiver.clear_focus()?; }
                Ok(!receiver.is_focused()?)
            }
            action::SELECT | action::CLEAR_SELECTION => {
                let selected = action == action::SELECT;
                if self.is_selected() == selected { return Ok(false); }
                unsafe { receiver.set_selected(selected)?; }
                Ok(self.is_selected() == selected)
            }
            action::ACCESSIBILITY_FOCUS => self.reference()?.with_read(|read| {
                unsafe { self.request_accessibility_focus(read) }
            }),
            action::CLEAR_ACCESSIBILITY_FOCUS if self.is_accessibility_focused() => {
                unsafe { self.clear_accessibility_focus()?; }
                Ok(true)
            }
            action::SHOW_ON_SCREEN if self.attach_info().is_some() => {
                unsafe { self.request_rectangle_on_screen(self.drawing_rect(), true) }
            }
            action::SHOW_TOOLTIP if !self.tooltip_showing() => {
                unsafe { self.show_long_click_tooltip(0.0, 0.0) }
            }
            action::HIDE_TOOLTIP if self.tooltip_showing() => {
                unsafe { self.hide_tooltip()?; }
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn is_accessibility_focused(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags2 & 0x0400_0000 != 0
    }
}

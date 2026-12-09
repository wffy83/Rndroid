// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/DropDownListView.java
//   Copyright (C) 2015 The Android Open Source Project

//! Original DropDownListView hover selection and deferred drawable-state update.
use super::{ListView, Result, ViewObject, ViewReadLoan, INVALID_POSITION};
use crate::{
    native_motion_event::MotionEvent,
    native_view::{QueuedActionRoot, QueuedViewAction},
};
use native_handler_runtime::CallbackToken;
use std::sync::{Arc, Weak};

impl ListView {
    pub(super) unsafe fn on_dropdown_hover(&self, event: &MotionEvent) -> Result<bool> {
        let navigation = self
            .state()
            .class
            .dropdown()
            .and_then(|state| state.menu.clone());
        if let Some(navigation) = navigation {
            unsafe { navigation.dispatch_hover(self, event)? };
        }
        let action = event.action_masked();
        if action == 10 && self.state().resolve_hover.is_none() {
            let source = self.inherited_view().reference()?;
            let callback = Arc::new(ResolveHover {
                list: self.same.clone(),
                token: CallbackToken::new(),
            });
            self.state().resolve_hover = Some(callback.clone());
            if let Err(error) = unsafe { source.post_queued_action(callback, 0) } {
                self.state().resolve_hover.take();
                return Err(error);
            }
        }
        let handled = unsafe { self.base.view().on_hover_event_super(self, event)? };
        if matches!(action, 7 | 9) {
            let point = event.point(0)?;
            let position = unsafe { self.point_to_position(point.x as i32, point.y as i32)? };
            if position != INVALID_POSITION && position != self.base.state().selected_position {
                let row = self.dropdown_row(position)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if row.view().is_enabled() {
                    unsafe { self.request_focus(130, None)? };
                    self.position_selector(position, &row)?;
                    self.base.set_selected_position_int(self, position)?;
                    self.base.set_next_selected_position_int(self, position)?;
                }
                unsafe { self.update_selector_state()? };
            }
        } else if !self.should_show_base_selector()? {
            self.clear_dropdown_selected_positions()?;
        }
        Ok(handled)
    }

    pub(super) fn cancel_resolve_hover(&self, read: Option<&ViewReadLoan<'_>>) -> Result<()> {
        let retired = self.state().resolve_hover.take();
        if let Some(callback) = retired {
            if let Some(read) = read {
                read.remove_queued_action(callback.as_ref())?;
            } else {
                self.inherited_view()
                    .reference()?
                    .remove_queued_action(callback.as_ref())?;
            }
        }
        Ok(())
    }
}

pub(super) struct ResolveHover {
    // ListView / weak target / resolve the original hover exit / touch, detach, or dispatch clears it.
    list: Weak<ListView>,
    token: CallbackToken,
}

impl QueuedViewAction for ResolveHover {
    fn callback_token(&self) -> CallbackToken {
        self.token
    }

    fn callback_class_name(&self) -> Option<Vec<u16>> {
        Some(
            crate::native_view::declaration_name!(
                "android.widget.DropDownListView$ResolveHoverRunnable"
            )
            .to_vec(),
        )
    }

    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>> {
        // This native callback upgrades its actual ListView at execution.
        Ok(None)
    }

    unsafe fn run(&self) -> Result<()> {
        if let Some(list) = self.list.upgrade() {
            let pending = list.state().resolve_hover.take_if(|pending| std::ptr::eq(pending.as_ref(), self));
            if pending.is_some() {
                unsafe { list.drawable_state_changed(None)? };
            }
        }
        Ok(())
    }
}

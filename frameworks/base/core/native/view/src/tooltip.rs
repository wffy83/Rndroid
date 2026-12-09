// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/View.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original View.TooltipInfo and input/queued callback handling.
use super::{
    tooltip_popup::TooltipPopup, ConstructorResources, QueuedActionRoot, QueuedViewAction,
    ReleasedViewAllocation, View, ViewReference,
};
use crate::{
    native_key_event::KeyEvent, native_motion_event::MotionEvent, native_spannable::TextRef,
    native_view_configuration::ViewConfiguration,
};
use native_handler_runtime::{CallbackFailure, CallbackToken};
use std::sync::{Arc, PoisonError, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;
pub(super) const TOOLTIP: i32 = 0x4000_0000;
const FINGER_DOWN: i32 = 0x0002_0000;
const HOVER_SHOW_MS: i64 = 500;
const HOVER_HIDE_MS: i64 = 15_000;
const HOVER_HIDE_SHORT_MS: i64 = 3_000;
const LONG_PRESS_HIDE_MS: i64 = 1_500;

pub(super) struct TooltipInfo {
    text: TextRef,
    show: Arc<TooltipAction>,
    hide: Arc<TooltipAction>,
    popup: Option<Arc<TooltipPopup>>,
    long_click: bool,
    anchor: Option<[i32; 2]>,
    hover_slop: i32,
}

struct TooltipAction {
    same: Weak<Self>,
    view: Weak<View>,
    token: CallbackToken,
    show: bool,
}

impl TooltipAction {
    fn new(view: &View, show: bool) -> Arc<Self> {
        Arc::new_cyclic(|same| Self {
            same: same.clone(),
            view: view.self_reference.clone(),
            token: CallbackToken::new(),
            show,
        })
    }
}

impl QueuedViewAction for TooltipAction {
    fn callback_token(&self) -> CallbackToken {
        self.token
    }

    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>> {
        let action = self
            .same
            .upgrade()
            .ok_or_else(|| CallbackFailure::new(ReleasedViewAllocation))?;
        let view = self
            .view
            .upgrade()
            .ok_or_else(|| CallbackFailure::new(ReleasedViewAllocation))?;
        let reference = view.reference()?;
        Ok(Some(QueuedActionRoot::new(
            action,
            Some(reference.source_lease()),
        )))
    }

    unsafe fn run(&self) -> Result<()> {
        let view = self
            .view
            .upgrade()
            .ok_or_else(|| CallbackFailure::new(ReleasedViewAllocation))?;
        if !self.show {
            return unsafe { view.hide_tooltip() };
        }
        let anchor = view
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .tooltip
            .as_ref()
            .and_then(|info| info.anchor);
        if let Some(anchor) = anchor {
            unsafe {
                view.show_tooltip(anchor, false)?;
            }
        }
        Ok(())
    }
}

impl View {
    pub(crate) unsafe fn set_tooltip_text(&self, text: Option<TextRef>) -> Result<()> {
        let present = if let Some(text) = text.as_ref() {
            text.text().len()? != 0
        } else {
            false
        };
        if !present {
            self.fields
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .view_flags &= !TOOLTIP;
            unsafe { self.dismiss_tooltip_and_remove_callbacks()? };
            let retired = self
                .fields
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .tooltip
                .take();
            drop(retired);
            return Ok(());
        }
        let text = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            fields.view_flags |= TOOLTIP;
            if let Some(info) = &mut fields.tooltip {
                let retired = std::mem::replace(&mut info.text, text);
                drop(fields);
                drop(retired);
                return Ok(());
            }
        }
        let context = self
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let config = unsafe {
            ViewConfiguration::get(
                context.as_ref(),
                &ConstructorResources::framework().configuration,
            )?
        };
        let info = Box::new(TooltipInfo {
            text,
            show: TooltipAction::new(self, true),
            hide: TooltipAction::new(self, false),
            popup: None,
            long_click: false,
            anchor: None,
            hover_slop: config.scaled_hover_slop(),
        });
        let retired = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .tooltip
            .replace(info);
        drop(retired);
        Ok(())
    }

    pub(crate) fn tooltip_text(&self) -> Option<TextRef> {
        self.fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .tooltip
            .as_ref()
            .map(|info| info.text.clone())
    }

    pub(super) fn tooltip_showing(&self) -> bool {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner).tooltip.as_ref()
            .is_some_and(|info| info.popup.is_some())
    }

    unsafe fn show_tooltip(&self, [x, y]: [i32; 2], long_click: bool) -> Result<bool> {
        let Some(attach) = self.attach_info() else {
            return Ok(false);
        };
        let Some(text) = self.tooltip_text() else {
            return Ok(false);
        };
        if (long_click && !self.is_enabled()) || text.text().len()? == 0 {
            return Ok(false);
        }
        unsafe { self.hide_tooltip()? };
        let from_touch = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(info) = &mut fields.tooltip {
                info.long_click = long_click;
            }
            fields.private_flags3 & FINGER_DOWN != 0
        };
        let context = self
            .context()
            .cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let popup = unsafe { TooltipPopup::new(context)? };
        {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(info) = &mut fields.tooltip else {
                return Ok(false);
            };
            info.popup = Some(popup.clone());
        }
        let view = self.reference()?;
        unsafe { popup.show(&view, x, y, from_touch, &text)? };
        attach
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .tooltip_host = Some(view.inward_binding().weak_binding());
        unsafe { self.tooltip_accessibility_changed()? };
        Ok(true)
    }

    pub(crate) unsafe fn hide_tooltip(&self) -> Result<()> {
        let (show, popup) = {
            let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(info) = &fields.tooltip else {
                return Ok(());
            };
            (info.show.clone(), info.popup.clone())
        };
        self.reference()?.remove_queued_action(show.as_ref())?;
        let Some(popup) = popup else {
            return Ok(());
        };
        unsafe { popup.hide()? };
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            fields.tooltip.as_mut().and_then(|info| {
                info.long_click = false;
                info.anchor = None;
                info.popup.take()
            })
        };
        drop(retired);
        if let Some(attach) = self.attach_info() {
            attach
                .fields
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .tooltip_host = None;
        }
        unsafe { self.tooltip_accessibility_changed() }
    }

    unsafe fn tooltip_accessibility_changed(&self) -> Result<()> {
        let context = self
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if self.attach_info().is_some() && unsafe { context.accessibility_enabled()? } {
            unsafe {
                self.reference()?
                    .allocation()?
                    .send_accessibility_event(2048)?;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn show_long_click_tooltip(&self, x: f32, y: f32) -> Result<bool> {
        let actions = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .tooltip
            .as_ref()
            .map(|info| (info.show.clone(), info.hide.clone()));
        let Some((show, hide)) = actions else {
            return Ok(false);
        };
        let view = self.reference()?;
        view.remove_queued_action(show.as_ref())?;
        view.remove_queued_action(hide.as_ref())?;
        unsafe { self.show_tooltip([x as i32, y as i32], true) }
    }

    pub(super) unsafe fn tooltip_up(&self) -> Result<()> {
        let action = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .tooltip
            .as_ref()
            .filter(|info| info.popup.is_some())
            .map(|info| info.hide.clone());
        if let Some(action) = action {
            let view = self.reference()?;
            view.remove_queued_action(action.as_ref())?;
            unsafe {
                view.post_queued_action(action, LONG_PRESS_HIDE_MS)?;
            }
        }
        Ok(())
    }

    pub(crate) unsafe fn tooltip_key(&self, event: &KeyEvent) -> Result<()> {
        match event.action() {
            0 if event.repeat_count() == 0 => unsafe { self.hide_tooltip() },
            1 => unsafe { self.tooltip_up() },
            _ => Ok(()),
        }
    }

    pub(super) unsafe fn dismiss_tooltip_and_remove_callbacks(&self) -> Result<()> {
        let hide = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .tooltip
            .as_ref()
            .map(|info| info.hide.clone());
        if let Some(hide) = hide {
            // Retiring the tooltip also retires the timer that owns this View.
            self.reference()?.remove_queued_action(hide.as_ref())?;
            unsafe {
                self.hide_tooltip()?;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn tooltip_hover(&self, event: &MotionEvent) -> Result<bool> {
        match event.action() {
            7 => {
                let position = event.point(0)?;
                let position = [position.x as i32, position.y as i32];
                let (show, hide) = {
                    let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
                    if fields.view_flags & TOOLTIP == 0 {
                        return Ok(false);
                    }
                    let Some(info) = fields.tooltip.as_mut() else {
                        return Ok(false);
                    };
                    if info.long_click
                        || info.anchor.is_some_and(|old| {
                            old[0].abs_diff(position[0]) <= info.hover_slop as u32
                                && old[1].abs_diff(position[1]) <= info.hover_slop as u32
                        })
                    {
                        return Ok(true);
                    }
                    info.anchor = Some(position);
                    (
                        info.popup.is_none().then(|| info.show.clone()),
                        info.hide.clone(),
                    )
                };
                let view = self.reference()?;
                if let Some(show) = show {
                    view.remove_queued_action(show.as_ref())?;
                    unsafe {
                        view.post_queued_action(show, HOVER_SHOW_MS)?;
                    }
                }
                let delay = if self.window_system_ui_visibility() & 1 != 0 {
                    HOVER_HIDE_SHORT_MS
                } else {
                    HOVER_HIDE_MS
                };
                view.remove_queued_action(hide.as_ref())?;
                unsafe {
                    view.post_queued_action(hide, delay)?;
                }
                Ok(true)
            }
            10 => {
                let hide = {
                    let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
                    fields.tooltip.as_mut().is_some_and(|info| {
                        info.anchor = None;
                        !info.long_click
                    })
                };
                if hide {
                    unsafe {
                        self.hide_tooltip()?;
                    }
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    }
}

impl ViewReference {
    pub(crate) unsafe fn dispatch_tooltip_hover(&self, event: &MotionEvent) -> Result<bool> {
        if let Some(group) = self.allocation()?.inherited_group() {
            return unsafe { group.dispatch_tooltip_hover(self, event) };
        }
        unsafe { self.view().tooltip_hover(event) }
    }
}

impl super::AttachInfo {
    pub(crate) fn tooltip_host(&self) -> Result<Option<ViewReference>> {
        let host = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .tooltip_host
            .clone();
        host.and_then(|host| host.binding())
            .map(|host| host.rooted())
            .transpose()
    }
}

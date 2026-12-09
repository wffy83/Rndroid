// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! ListView.FocusSelector preserves the focused row when the list is resized.
use super::{ListView, Result, ViewReadLoan};
use crate::native_view::{QueuedActionRoot, QueuedViewAction};
use native_handler_runtime::CallbackToken;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Action {
    #[default]
    Idle,
    SetSelection,
    WaitForLayout,
    RequestFocus,
}

#[derive(Default)]
struct Selection {
    action: Action,
    position: i32,
    top: i32,
}

pub(super) struct FocusSelector {
    list: Weak<ListView>,
    token: CallbackToken,
    selection: Mutex<Selection>,
}

impl FocusSelector {
    fn new(list: Weak<ListView>) -> Arc<Self> {
        Arc::new(Self {
            list,
            token: CallbackToken::new(),
            selection: Mutex::default(),
        })
    }

    fn selection(&self) -> MutexGuard<'_, Selection> {
        self.selection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl QueuedViewAction for FocusSelector {
    fn callback_token(&self) -> CallbackToken {
        self.token
    }

    fn callback_class_name(&self) -> Option<Vec<u16>> {
        Some(
            crate::native_view::declaration_name!("android.widget.ListView$FocusSelector").to_vec(),
        )
    }

    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>> {
        // The queued action can retire without keeping a detached list alive.
        Ok(None)
    }

    unsafe fn run(&self) -> Result<()> {
        let Some(list) = self.list.upgrade() else {
            return Ok(());
        };
        let (action, position, top) = {
            let selection = self.selection();
            (selection.action, selection.position, selection.top)
        };
        match action {
            Action::SetSelection => {
                list.set_selection_from_top(position, top)?;
                self.selection().action = Action::WaitForLayout;
            }
            Action::RequestFocus => {
                let index = position.wrapping_sub(list.base.first_visible_position());
                if let Some(child) = list.child(index)? {
                    unsafe { child.allocation()?.request_focus(130, None)? };
                }
                self.selection().action = Action::Idle;
            }
            _ => {}
        }
        Ok(())
    }
}

impl ListView {
    pub(super) unsafe fn resized(&self, height: i32) -> Result<()> {
        let group = self.base.group();
        if group.child_count() != 0 {
            if let Some(child) = group.focused_child()? {
                let index = group.index_of_child(&child.allocation()?);
                let [_, top, _, bottom] = child.view().bounds();
                let offset = bottom
                    .wrapping_sub(height.wrapping_sub(self.base.view().padding()[1]))
                    .max(0);
                let position = self.base.first_visible_position().wrapping_add(index);
                let selector = self
                    .state()
                    .focus_selector
                    .get_or_insert_with(|| FocusSelector::new(self.same.clone()))
                    .clone();
                *selector.selection() = Selection {
                    action: Action::SetSelection,
                    position,
                    top: top.wrapping_sub(offset),
                };
                unsafe {
                    self.base
                        .view()
                        .reference()?
                        .post_queued_action(selector, 0)?
                };
            }
        }
        unsafe { self.handle_bounds_change()? };
        unsafe { self.layout_fast_scroll() }
    }

    pub(super) unsafe fn handle_bounds_change(&self) -> Result<()> {
        let count = self.base.group().child_count() as i32;
        if count == 0 || self.base.state().in_layout {
            return Ok(());
        }
        self.base.state().data_changed = true;
        self.base.remember_sync_state(self)?;
        for index in 0..count {
            let child = self.required_child(index)?;
            let params = child.view().layout_params();
            let known_size = params.as_ref().and_then(|params| params.group_parameters());
            if known_size.is_none_or(|params| {
                let (width, height) = params.base().size();
                width < 1 || height < 1
            }) {
                unsafe { child.allocation()?.force_layout() };
            }
        }
        Ok(())
    }

    pub(super) unsafe fn request_focus_after_layout(&self, position: i32) -> Result<()> {
        let Some(selector) = self.state().focus_selector.clone() else {
            return Ok(());
        };
        {
            let mut selection = selector.selection();
            if selection.action != Action::WaitForLayout || selection.position != position {
                return Ok(());
            }
            selection.action = Action::RequestFocus;
        }
        unsafe {
            self.base
                .view()
                .reference()?
                .post_queued_action(selector, 0)?
        };
        Ok(())
    }

    pub(super) fn finish_focus_selector_layout(&self) {
        if let Some(selector) = self.state().focus_selector.clone() {
            let mut selection = selector.selection();
            if selection.action == Action::WaitForLayout {
                selection.action = Action::Idle;
            }
        }
    }

    pub(super) fn cancel_focus_selector(&self, read: &ViewReadLoan<'_>) -> Result<()> {
        let selector = self.state().focus_selector.take();
        if let Some(selector) = selector {
            read.remove_queued_action(selector.as_ref())?;
        }
        Ok(())
    }
}

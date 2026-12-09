// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ListPopupWindow.java
//   Copyright (C) 2010 The Android Open Source Project

//! Forwarded keyboard and pre-IME Back keys on the original list and anchor.
use super::{ListPopupWindow, Result, INPUT_METHOD_NEEDED, INPUT_METHOD_NOT_NEEDED};
use crate::{native_key_event::KeyEvent, native_view::ViewObject};

const UP: i32 = 19;
const DOWN: i32 = 20;
const CENTER: i32 = 23;
const SPACE: i32 = 62;
const ENTER: i32 = 66;
const NUMPAD_ENTER: i32 = 160;
const BACK: i32 = 4;
const ESCAPE: i32 = 111;

impl ListPopupWindow {
    pub(super) unsafe fn on_key_down(&self, code: i32, event: &KeyEvent) -> Result<bool> {
        if !self.is_showing() || code == SPACE {
            return Ok(false);
        }
        let (position, _) = self.require_list()?.dropdown_selection_identity();
        if position < 0 && KeyEvent::is_confirm_key(code) {
            return Ok(false);
        }
        let below = !self.popup.is_above_anchor();
        let adapter = self.fields().adapter.clone();
        let (first, last) = if let Some(adapter) = adapter {
            if adapter.are_all_items_enabled()? {
                (0, adapter.count()?.wrapping_sub(1))
            } else {
                (
                    self.require_list()?.dropdown_selectable_position(0, true)?,
                    self.require_list()?.dropdown_selectable_position(adapter.count()?.wrapping_sub(1), false)?,
                )
            }
        } else {
            (i32::MAX, i32::MIN)
        };
        if (below && code == UP && position <= first)
            || (!below && code == DOWN && position >= last)
        {
            self.clear_list_selection()?;
            self.popup.state().options.input_method_mode = INPUT_METHOD_NEEDED;
            unsafe { self.show()? };
            return Ok(true);
        }
        self.require_list()?.set_dropdown_selection_hidden(false);
        if unsafe { self.require_list()?.on_key_down(code, event)? } {
            self.popup.state().options.input_method_mode = INPUT_METHOD_NOT_NEEDED;
            unsafe {
                self.require_list()?.inherited_view().request_focus_from_touch()?;
                self.show()?;
            }
            return Ok(matches!(code, ENTER | CENTER | DOWN | UP | NUMPAD_ENTER));
        }
        Ok((below && code == DOWN && position == last)
            || (!below && code == UP && position == first))
    }

    pub(super) unsafe fn on_key_up(&self, code: i32, event: &KeyEvent) -> Result<bool> {
        if !self.is_showing() {
            return Ok(false);
        }
        let list = self.require_list()?;
        if list.dropdown_selection_identity().0 < 0 {
            return Ok(false);
        }
        let consumed = unsafe { list.on_key_up(code, event)? };
        if consumed && KeyEvent::is_confirm_key(code) {
            unsafe { self.dismiss()? };
        }
        Ok(consumed)
    }

    pub(super) unsafe fn on_key_pre_ime(&self, code: i32, event: &KeyEvent) -> Result<bool> {
        if !matches!(code, BACK | ESCAPE) || !self.popup.is_showing() {
            return Ok(false);
        }
        let down = event.action() == 0 && event.repeat_count() == 0;
        if !down && event.action() != 1 { return Ok(false); }
        let anchor = self.anchor()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let dispatcher = anchor.view().key_dispatcher_state();
        if down {
            if let Some(dispatcher) = dispatcher {
                dispatcher.start_tracking(event, Some(self.key_target))?;
            }
            return Ok(true);
        }
        if let Some(dispatcher) = dispatcher {
            dispatcher.handle_up_event(event)?;
        }
        if !event.is_tracking() || event.is_canceled() { return Ok(false); }
        unsafe { self.dismiss()? };
        Ok(true)
    }
}

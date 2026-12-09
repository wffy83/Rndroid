// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Physical keyboard focus and paging for the existing Overview surface.
use super::*;
use crate::util::looper_executor::Runnable;
use native_key_event_client::BorrowedKeyEvent;

const ACTION_DOWN: i32 = 0;
const DPAD_LEFT: i32 = 21;
const DPAD_RIGHT: i32 = 22;
const TAB: i32 = 61;
const DEL: i32 = 67;
const FORWARD_DEL: i32 = 112;
const NUMPAD_DOT: i32 = 158;
const META_SHIFT_ON: i32 = 1;
const META_ALT_ON: i32 = 2;

impl RecentsView {
    pub(crate) unsafe fn focus_keyboard_selection(&self, view: &View) -> Result<(), CallbackFailure> {
        let root = view.view_root_impl()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { root.touch_mode_changed(false) }?;
        let next = self.running_task_page(view)?.map_or(0, |page| page + 1);
        let destination = match self.task_at(view, next)? {
            Some(task) => Some(task),
            None => self.task_at(view, 0)?,
        };
        let binding = match destination.as_ref() {
            Some(task) => task.weak_binding()?,
            None => self.original_view()?,
        };
        let focus_target = binding.clone();
        let focus = Runnable::new(move || {
            if !focus_target.is_alive() { return Ok(()); }
            let target = focus_target.rooted()?;
            if target.view().is_attached_to_window()? {
                target.view().request_focus()?;
                target.view().request_accessibility_focus()?;
            }
            Ok(())
        });
        focus.post_to_view(destination.as_ref().map_or(view, |destination| destination.view()), &binding)?;
        Ok(())
    }

    pub(super) unsafe fn dispatch_overview_key(&self, view: &View, event: BorrowedKeyEvent<'_>)
        -> Result<bool, CallbackFailure> {
        let (action, code) = event.action_and_code()?;
        if self.overview_enabled.get() && action == ACTION_DOWN {
            match code {
                TAB => {
                    let modifiers = event.meta_state()?;
                    let delta = if modifiers & META_SHIFT_ON == 0 { 1 } else { -1 };
                    return unsafe { self.snap_keyboard_relative(view, self.task_view_count(view)?, delta,
                        modifiers & META_ALT_ON != 0) };
                }
                DPAD_LEFT | DPAD_RIGHT => {
                    let forward = (code == DPAD_RIGHT) != self.paged.is_rtl();
                    let delta = if forward { 1 } else { -1 };
                    return unsafe { self.snap_keyboard_relative(view, view.child_count()?, delta, false) };
                }
                DEL | FORWARD_DEL => {
                    unsafe { self.dismiss_keyboard_task(view) }?;
                    return Ok(true);
                }
                NUMPAD_DOT if event.meta_state()? & META_ALT_ON != 0 => {
                    unsafe { self.dismiss_keyboard_task(view) }?;
                    return Ok(true);
                }
                _ => {}
            }
        }
        view.super_dispatch_key_event(event)
    }

    unsafe fn snap_keyboard_relative(&self, view: &View, count: i32, delta: i32, cycle: bool)
        -> Result<bool, CallbackFailure> {
        if count == 0 { return Ok(false); }
        let next = self.paged.next_page() + delta;
        if !cycle && !(0..count).contains(&next) { return Ok(false); }
        self.paged.snap_to_page_with_default_duration(view, self, next.rem_euclid(count))?;
        if let Some(child) = view.child_at(self.paged.next_page())? {
            child.view().request_focus()?;
        }
        Ok(true)
    }
}

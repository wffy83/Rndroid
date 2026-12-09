// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ScrollView's original arrow, page and endpoint navigation.

use super::ScrollView;
use crate::{
    native_key_event::KeyEvent,
    native_rect::Rect,
    native_view::ViewReference,
};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

const UP: i32 = 33;
const DOWN: i32 = 130;
const FOCUS_BEFORE_DESCENDANTS: i32 = 0x20000;

type Result<T> = std::result::Result<T, CallbackFailure>;

impl ScrollView {
    /// Handles a keyboard event on this same scroll hierarchy.
    /// # Safety
    /// Both the receiver and event remain on their original UI owner through callbacks.
    pub(crate) unsafe fn execute_key_event(&self, event: &KeyEvent) -> Result<bool> {
        let view = self.frame.view();
        let key = event.key_code();
        if !self.can_scroll()? {
            if view.is_focused() && !matches!(key, 4 | 111) {
                let current = self.focused_descendant()?;
                let next = unsafe {
                    self.frame
                        .group()
                        .find_next_focus(current.as_ref(), None, DOWN)?
                };
                if let Some(next) = next.filter(|next| !Arc::ptr_eq(next.view(), view)) {
                    return unsafe { next.allocation()?.request_focus(DOWN, None) };
                }
            }
            return Ok(false);
        }
        if event.action() != 0 {
            return Ok(false);
        }
        let meta = event.meta_state();
        match key {
            19 | 20 => {
                let direction = if key == 19 { UP } else { DOWN };
                if meta & 2 == 0 {
                    unsafe { self.scroll_arrow(direction) }
                } else {
                    unsafe { self.scroll_full(direction) }
                }
            }
            122 => unsafe { self.scroll_full(UP) },
            123 => unsafe { self.scroll_full(DOWN) },
            92 => unsafe { self.scroll_page(UP) },
            93 => unsafe { self.scroll_page(DOWN) },
            62 => {
                unsafe { self.scroll_page(if meta & 1 != 0 { UP } else { DOWN })? };
                Ok(false) // Android scrolls on SPACE and lets dispatch continue.
            }
            _ => Ok(false),
        }
    }

    fn focused_descendant(&self) -> Result<Option<ViewReference>> {
        let view = self.frame.view();
        Ok(view
            .reference()?
            .find_focus()?
            .filter(|focus| !Arc::ptr_eq(focus.view(), view)))
    }

    pub(super) unsafe fn scroll_page(&self, direction: i32) -> Result<bool> {
        let view = self.frame.view();
        let height = view.height();
        let y = view.scroll()[1];
        let top = if direction == DOWN {
            let top = y.wrapping_add(height);
            if let Some(child) = self.child()? {
                let bottom = child.view().bounds()[3];
                if top.wrapping_add(height) > bottom {
                    bottom.wrapping_sub(height)
                } else {
                    top
                }
            } else {
                top
            }
        } else {
            y.wrapping_sub(height).max(0)
        };
        unsafe { self.scroll_and_focus(direction, top, top.wrapping_add(height)) }
    }

    pub(super) unsafe fn scroll_full(&self, direction: i32) -> Result<bool> {
        let view = self.frame.view();
        let height = view.height();
        let (top, bottom) = if direction == DOWN {
            if let Some(child) = self.child()? {
                let bottom = child.view().bounds()[3].wrapping_add(view.padding()[3]);
                (bottom.wrapping_sub(height), bottom)
            } else {
                (0, height)
            }
        } else {
            (0, height)
        };
        unsafe { self.scroll_and_focus(direction, top, bottom) }
    }

    unsafe fn scroll_and_focus(&self, direction: i32, top: i32, bottom: i32) -> Result<bool> {
        let view = self.frame.view();
        let visible_top = view.scroll()[1];
        let visible_bottom = visible_top.wrapping_add(view.height());
        let up = direction == UP;
        let focus = unsafe { self.focus_in_bounds(up, top, bottom)? };
        let focus = match focus {
            Some(focus) => focus,
            None => view.reference()?,
        };
        let handled = top < visible_top || bottom > visible_bottom;
        if handled {
            let delta = if up {
                top.wrapping_sub(visible_top)
            } else {
                bottom.wrapping_sub(visible_bottom)
            };
            unsafe { self.scroll_y_by(delta)? };
        }
        if view
            .reference()?
            .find_focus()?
            .is_none_or(|current| !current.same_instance(&focus))
        {
            unsafe { focus.allocation()?.request_focus(direction, None)? };
        }
        Ok(handled)
    }

    unsafe fn focus_in_bounds(
        &self,
        up: bool,
        top: i32,
        bottom: i32,
    ) -> Result<Option<ViewReference>> {
        let focusables = unsafe { self.frame.group().ordered_focusables()? };
        let mut candidate = None;
        for view in focusables {
            // Android compares these two original fields in the view's immediate parent.
            let [_, view_top, _, view_bottom] = view.view().bounds();
            if top >= view_bottom || view_top >= bottom {
                continue;
            }
            let contained = top < view_top && view_bottom < bottom;
            let edge = if up { view_top } else { view_bottom };
            if candidate
                .as_ref()
                .is_none_or(|(_, fully_contained, best_edge)| {
                    let closer = if up {
                        edge < *best_edge
                    } else {
                        edge > *best_edge
                    };
                    contained && !fully_contained || contained == *fully_contained && closer
                })
            {
                candidate = Some((view, contained, edge));
            }
        }
        Ok(candidate.map(|(view, _, _)| view))
    }

    pub(super) unsafe fn scroll_arrow(&self, direction: i32) -> Result<bool> {
        let view = self.frame.view();
        let group = self.frame.group();
        let current = self.focused_descendant()?;
        let next = unsafe { group.find_next_focus(current.as_ref(), None, direction)? };
        let max_jump = self.max_scroll_amount();
        let height = view.height();
        let mut revealed = false;
        if let Some(next) = next {
            let rect = self.descendant_rect(&next)?;
            if self.rect_near_screen(rect, max_jump, height) {
                unsafe { self.scroll_y_by(self.scroll_delta_to_reveal(rect)?)? };
                unsafe { next.allocation()?.request_focus(direction, None)? };
                revealed = true;
            }
        }
        if !revealed {
            let y = view.scroll()[1];
            let mut delta = max_jump;
            if direction == UP && y < delta {
                delta = y;
            } else if direction == DOWN {
                if let Some(child) = self.child()? {
                    let screen_bottom = y.wrapping_add(height).wrapping_sub(view.padding()[3]);
                    delta = delta.min(child.view().bounds()[3].wrapping_sub(screen_bottom));
                }
            }
            if delta == 0 {
                return Ok(false);
            }
            unsafe {
                self.scroll_y_by(if direction == DOWN {
                    delta
                } else {
                    delta.wrapping_neg()
                })?
            };
        }
        if let Some(current) = current.filter(|current| current.view().is_focused()) {
            if !self.rect_near_screen(self.descendant_rect(&current)?, 0, height) {
                let original = group.descendant_focusability();
                group.set_descendant_focusability(FOCUS_BEFORE_DESCENDANTS)?;
                let focused = view.reference().and_then(|reference| reference.allocation())
                    .and_then(|receiver| unsafe { receiver.request_focus(DOWN, None) });
                let restored = group.set_descendant_focusability(original);
                focused.and(restored)?;
            }
        }
        Ok(true)
    }

    fn rect_near_screen(&self, [_, top, _, bottom]: [i32; 4], delta: i32, height: i32) -> bool {
        let y = self.frame.view().scroll()[1];
        bottom.wrapping_add(delta) >= y && top.wrapping_sub(delta) <= y.wrapping_add(height)
    }

    pub(super) unsafe fn request_focus_in_visible_descendants(
        &self,
        direction: i32,
        previous: Option<&Rect>,
    ) -> Result<bool> {
        let direction = match direction {
            1 => UP,
            2 => DOWN,
            direction => direction,
        };
        let Some(target) = (unsafe {
            self.frame
                .group()
                .find_next_focus(None, previous, direction)?
        }) else {
            return Ok(false);
        };
        if !self.rect_near_screen(
            self.descendant_rect(&target)?,
            0,
            self.frame.view().height(),
        ) {
            return Ok(false);
        }
        unsafe { target.allocation()?.request_focus(direction, previous) }
    }
}

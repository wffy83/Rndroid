// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! TextView's original one-shot pre-draw registration/removal on the same VTO.
//! Its resident inward binding is weak; Root traversal's actual View source
//! and a rooted whole allocation cover the callback and all failure returns.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{TextView, unpaired};
use native_handler_runtime::CallbackFailure;
use crate::native_text_layout::Alignment;
use crate::native_view_tree_observer::OnPreDrawListener;
use std::sync::{Arc, Weak};

struct PreDraw {
    view: Weak<TextView>,
    class_name: Vec<u16>,
}
impl OnPreDrawListener for PreDraw {
    fn class_name(&self) -> &[u16] { &self.class_name }
    fn capture_callback(&self)
        -> Result<Option<native_application_abi::fields::CallbackSource>, CallbackFailure> {
        let view = self.view.upgrade().ok_or_else(|| unpaired("TextView pre-draw lost same whole allocation"))?;
        view.view.reference().map(|source| Some(source.callback_source()))
    }
    unsafe fn on_pre_draw(&self) -> Result<bool, CallbackFailure> {
        let view = self.view.upgrade().ok_or_else(|| unpaired("TextView pre-draw lost same whole allocation"))?;
        let source = view.view.reference()?.callback_source();
        // The direct entry owns this same target before its callback/code
        // source, including the failure RETURN. Observer dispatch already
        // supplies its original selected source to on_pre_draw_in_borrow.
        let retained = (view, source);
        let borrow = native_application_abi::fields::CallbackBorrow::from_source(self as *const Self as usize, &retained.1);
        self.on_pre_draw_in_borrow(&borrow)
    }
    unsafe fn on_pre_draw_in_borrow(&self, borrow: &native_application_abi::fields::CallbackBorrow<'_>)
        -> Result<bool, CallbackFailure> {
        let view = self.view.upgrade().ok_or_else(|| unpaired("TextView pre-draw lost same whole allocation"))?;
        let read = view.view.read_in_callback(self as *const Self as usize, borrow)?;
        view.on_pre_draw(&read.loan())
    }
}
impl TextView {
    pub(super) fn pre_draw_callback(&self) -> Arc<dyn OnPreDrawListener> {
        let mut listener = self.pre_draw_listener.lock().unwrap_or_else(|e| e.into_inner());
        listener.get_or_insert_with(|| Arc::new(PreDraw { view: self.self_reference.clone(),
            class_name: "android.widget.TextView".to_utf16_vec() })).clone()
    }
    pub(super) unsafe fn register_for_pre_draw(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if !self.fields.lock().unwrap_or_else(|e| e.into_inner()).pre_draw_registered {
            let observer = self.view.observer_in_read(read)?;
            observer.add_on_pre_draw_listener(Some(self.pre_draw_callback()))?;
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).pre_draw_registered = true;
        }
        Ok(())
    }
    unsafe fn unregister_for_pre_draw(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let observer = self.view.observer_in_read(read)?;
        observer.remove_on_pre_draw_listener(Some(&self.pre_draw_callback()))?;
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.pre_draw_registered = false;
        fields.pre_draw_listener_detached = false;
        Ok(())
    }
    unsafe fn on_pre_draw(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<bool, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout.is_none() { self.assume_layout(read)?; }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).movement.is_some() {
            let text = self.read_fields(|fields| fields.text.clone());
            {
                let mut cursor = crate::native_spannable::selection::get_selection_end(Some(text.text()))?;
                if let Some(editor) = self.editor() {
                    if editor.selection_start_dragged()? {
                        cursor = crate::native_spannable::selection::get_selection_start(Some(text.text()))?;
                    }
                }
                if cursor < 0 && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).gravity & 0x70 == 0x50 {
                    cursor = text.text().len()?;
                }
                if cursor >= 0 { self.bring_point_into_view(cursor, read)?; }
            }
        } else { self.bring_text_into_view(read)?; }
        if let Some(editor) = self.editor() {
            if editor.created_with_selection() { editor.refresh_text_action_mode()?; editor.clear_created_with_selection(); }
        }
        self.unregister_for_pre_draw(read)?;
        Ok(true)
    }
    pub(super) unsafe fn bring_point_into_view(&self, offset: i32, read: &crate::native_view::ViewReadLoan<'_>) -> Result<bool, CallbackFailure> {
        if self.view.is_layout_requested() {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).defer_scroll = offset;
            return Ok(false);
        }
        let offset = self.transformed_cursor_offset(offset)?;
        let hint = self.is_showing_hint(read)?;
        let layout = self.read_fields(|fields|
            if hint { fields.hint_layout.clone() } else { fields.layout.clone() });
        let Some(layout) = layout else { return Ok(false); };
        let result = crate::native_text_layout::LayoutRead::new(&layout).with(|layout| {
            let line = layout.line_for_offset(offset)?;
            let grav = match layout.paragraph_alignment(line)? {
                Some(Alignment::Left) => 1, Some(Alignment::Right) => -1,
                Some(Alignment::Normal) => layout.paragraph_direction(line)?,
                Some(Alignment::Opposite) => -layout.paragraph_direction(line)?, _ => 0,
            };
            let x = layout.primary_horizontal(offset, grav > 0)? as i32;
            let top = layout.line_top(line)?;
            let bottom = layout.line_top(line.wrapping_add(1))?;
            let left = layout.line_left(line)?.floor() as i32;
            let mut right = layout.line_right(line)?.ceil() as i32;
            let height = layout.height()?;
            let bounds = self.view.bounds();
            let padding = self.compound_padding()?;
            let hspace = bounds[2].wrapping_sub(bounds[0]).wrapping_sub(padding[0]).wrapping_sub(padding[2]);
            let bounds = self.view.bounds();
            let vspace = bounds[3].wrapping_sub(bounds[1]).wrapping_sub(self.extended_padding(false, read)?)
                .wrapping_sub(self.extended_padding(true, read)?);
            if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).horizontally_scrolling
                && right.wrapping_sub(left) > hspace && right > x {
                right = x.max(left.wrapping_add(hspace));
            }
            let mut hslack = bottom.wrapping_sub(top) / 2;
            let mut vslack = hslack;
            if vslack > vspace / 4 { vslack = vspace / 4; }
            if hslack > hspace / 4 { hslack = hspace / 4; }
            let [mut hs, mut vs] = self.view.scroll();
            if top.wrapping_sub(vs) < vslack { vs = top.wrapping_sub(vslack); }
            if bottom.wrapping_sub(vs) > vspace.wrapping_sub(vslack) { vs = bottom.wrapping_sub(vspace.wrapping_sub(vslack)); }
            if height.wrapping_sub(vs) < vspace { vs = height.wrapping_sub(vspace); }
            if 0i32.wrapping_sub(vs) > 0 { vs = 0; }
            if grav != 0 {
                if x.wrapping_sub(hs) < hslack { hs = x.wrapping_sub(hslack); }
                if x.wrapping_sub(hs) > hspace.wrapping_sub(hslack) { hs = x.wrapping_sub(hspace.wrapping_sub(hslack)); }
            }
            if grav < 0 {
                if left.wrapping_sub(hs) > 0 { hs = left; }
                if right.wrapping_sub(hs) < hspace { hs = right.wrapping_sub(hspace); }
            } else if grav > 0 {
                if right.wrapping_sub(hs) < hspace { hs = right.wrapping_sub(hspace); }
                if left.wrapping_sub(hs) > 0 { hs = left; }
            } else if right.wrapping_sub(left) <= hspace { hs = left.wrapping_sub(hspace.wrapping_sub(right.wrapping_sub(left)) / 2); }
            else if x > right.wrapping_sub(hslack) { hs = right.wrapping_sub(hspace); }
            else if x < left.wrapping_add(hslack) || left > hs { hs = left; }
            else if right < hs.wrapping_add(hspace) { hs = right.wrapping_sub(hspace); }
            else {
                if x.wrapping_sub(hs) < hslack { hs = x.wrapping_sub(hslack); }
                if x.wrapping_sub(hs) > hspace.wrapping_sub(hslack) { hs = x.wrapping_sub(hspace.wrapping_sub(hslack)); }
            }
            let mut changed = false;
            if [hs, vs] != self.view.scroll() {
                if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).scroller.is_some() {
                    return Err(unpaired("TextView existing Scroller duration/start/abort path"));
                }
                self.view.scroll_to(hs, vs)?;
                changed = true;
            }
            if !self.view.is_focused() { return Ok((changed, None)); }
            // getInterestingRect: viewport to content coordinates, first/last-line padding,
            // then the current scroll, before requestRectangleOnScreen.
            let [scroll_x, scroll_y] = self.view.scroll();
            let horizontal = padding[0].wrapping_sub(scroll_x);
            let mut vertical = self.extended_padding(false, read)?.wrapping_sub(scroll_y);
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).gravity & 0x70 != 0x30 {
                vertical = vertical.wrapping_add(self.vertical_offset(false, read)?);
            }
            let mut rect = [x - 2 + horizontal, top + vertical, x + 2 + horizontal, bottom + vertical];
            if line == 0 { rect[1] = rect[1].wrapping_sub(self.extended_padding(false, read)?); }
            if line == layout.line_count()?.wrapping_sub(1) {
                rect[3] = rect[3].wrapping_add(self.extended_padding(true, read)?);
            }
            Ok((changed, Some([rect[0] + scroll_x, rect[1] + scroll_y, rect[2] + scroll_x, rect[3] + scroll_y])))
        });
        let (mut changed, rect) = result?;
        if let Some(rect) = rect {
            if self.view.request_rectangle_on_screen(rect, false)? { changed = true; }
        }
        Ok(changed)
    }
    unsafe fn bring_text_into_view(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<bool, CallbackFailure> {
        let show_hint = self.is_showing_hint(read)?;
        let (layout, gravity) = self.read_fields(|fields| {
            (if show_hint { fields.hint_layout.clone() } else { fields.layout.clone() }, fields.gravity)
        });
        let layout = layout.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_text_layout::LayoutRead::new(&layout).with(|layout| {
        let line = if gravity & 0x70 == 0x50 { layout.line_count()?.wrapping_sub(1) } else { 0 };
        let alignment = layout.paragraph_alignment(line)?;
        let direction = layout.paragraph_direction(line)?;
        let alignment = match alignment {
            Some(Alignment::Normal) => Some(if direction == 1 { Alignment::Left } else { Alignment::Right }),
            Some(Alignment::Opposite) => Some(if direction == 1 { Alignment::Right } else { Alignment::Left }),
            other => other,
        };
        let bounds = self.view.bounds();
        let padding = self.compound_padding()?;
        let hspace = bounds[2].wrapping_sub(bounds[0]).wrapping_sub(padding[0]).wrapping_sub(padding[2]);
        let bounds = self.view.bounds();
        let vspace = bounds[3].wrapping_sub(bounds[1]).wrapping_sub(self.extended_padding(false, read)?)
            .wrapping_sub(self.extended_padding(true, read)?);
        let height = layout.height()?;
        let scroll_x = match alignment {
            Some(Alignment::Center) => {
                let left = layout.line_left(line)?.floor() as i32;
                let right = layout.line_right(line)?.ceil() as i32;
                if right.wrapping_sub(left) < hspace {
                    (right.wrapping_add(left) / 2).wrapping_sub(hspace / 2)
                } else if direction < 0 { right.wrapping_sub(hspace) } else { left }
            }
            Some(Alignment::Right) => (layout.line_right(line)?.ceil() as i32).wrapping_sub(hspace),
            _ => layout.line_left(line)?.floor() as i32,
        };
        let scroll_y = if height < vspace { 0 }
            else if gravity & 0x70 == 0x50 { height.wrapping_sub(vspace) } else { 0 };
        let current = self.view.scroll();
        if [scroll_x, scroll_y] != current { self.view.scroll_to(scroll_x, scroll_y)?; Ok(true) } else { Ok(false) }
        })
    }
    pub(super) fn is_showing_hint(&self, _read: &crate::native_view::ViewReadLoan<'_>) -> Result<bool, CallbackFailure> {
        let text = self.read_fields(|fields| fields.text.clone());
        if text.text().len()? != 0 { return Ok(false); }
        let hint = self.read_fields(|fields| fields.hint.clone());
        let hint = match hint { Some(hint) => hint, None => return Ok(false) };
        let nonempty = hint.text().len()? != 0;
        let hide_hint = self.fields.lock().unwrap_or_else(|error| error.into_inner()).hide_hint;
        Ok(nonempty && !hide_hint)
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TextView touch dispatch around its original View superclass and Editor owner.
//! Every post-callback field read selects the current value; no event/source is cached.
use super::{TextView, unpaired};
use native_handler_runtime::CallbackFailure;
use crate::native_input_event::InputEvent;
use crate::native_motion_event::MotionEvent;
use crate::native_text_layout::{Alignment, LayoutRead};
use crate::native_text_method::MovementTouchTarget;
use crate::native_view::{ViewObject, ViewReadLoan};

struct TextTouch<'a, 'scope> {
    text_view: &'a TextView,
    read: &'a ViewReadLoan<'scope>,
}

impl TextView {
    fn is_from_prime_pointer(&self, event: &MotionEvent, from_handle: bool) -> Result<bool, CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut result = true;
        if fields.prime_pointer_id == -1 {
            fields.prime_pointer_id = event.point(0)?.id;
            fields.prime_pointer_from_handle = from_handle;
        } else if fields.prime_pointer_id != event.point(0)?.id {
            result = fields.prime_pointer_from_handle && from_handle;
        }
        if matches!(event.action_masked(), 1 | 3) { fields.prime_pointer_id = -1; }
        Ok(result)
    }

    pub(super) unsafe fn on_text_touch_event(&self, event: &MotionEvent) -> Result<bool, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_input_source = event.source();
        let action = event.action_masked();
        if self.editor().is_some() {
            if !self.is_from_prime_pointer(event, false)? { return Ok(true); }
            self.editor().ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_touch_event(event)?;
            if self.editor().ok_or_else(native_throwable_sdk::null_pointer_failure)?.cursor_consumes_touch()? {
                return Ok(true);
            }
        }
        let super_result = self.view.on_touch_event_super(self, event)?;
        // The View superclass can dispatch callbacks/focus changes. Re-read the actual Editor.
        if let Some(editor) = self.editor() {
            if editor.discard_next_action_up() && action == 1 {
                editor.discard_action_up()?;
                return Ok(super_result);
            }
        }
        let touch_finished = action == 1
            && self.editor().map_or(true, |editor| !editor.ignore_action_up_event()) && self.view.is_focused();
        let has_movement = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).movement.is_some();
        if (has_movement || self.on_check_is_text_editor()?) && self.view.is_enabled() {
            let (text, layout, movement) = self.read_fields(|fields|
                (fields.text.clone(), fields.layout.is_some(), fields.movement.clone()));
            let text = text.rooted();
            if let Some(buffer) = text.text().spannable().filter(|_| layout) {
                let handled = if let Some(movement) = movement {
                    self.view.reference()?.with_read(|read|
                        movement.on_touch_event(&TextTouch { text_view: self, read }, buffer, event))?
                } else { false };
                let selectable = self.is_text_selectable();
                let links = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).links_clickable;
                let auto_link = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).auto_link_mask;
                if touch_finished && links && auto_link != 0 && selectable {
                    return Err(unpaired("TextView actual selected ClickableSpan.onClick is not connected"));
                }
                if touch_finished && (self.is_text_editable()? || selectable) {
                    self.finish_text_touch(event)?;
                    return Ok(true);
                }
                if handled { return Ok(true); }
            }
        }
        Ok(super_result)
    }

    unsafe fn finish_text_touch(&self, event: &MotionEvent) -> Result<(), CallbackFailure> {
        let context = self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let editor = self.editor().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(imm) = context.input_method_manager()? {
            let imm = crate::native_input_method_manager::InputMethodManager::from_reference(&imm);
            let view = self.view.reference()?;
            imm.view_clicked(&view)?;
            if self.is_text_editable()? && editor.show_soft_input_on_focus() {
                let show_dialog = if let Some(manager) = context.autofill_manager()? {
                    crate::native_autofill_manager::AutofillManager::from_reference(&manager).show_dialog_on_editor_focus()?
                } else { false };
                if !show_dialog { imm.show_soft_input(&view, 0)?; }
            }
        }
        editor.on_touch_up_event(event)
    }

    fn transformed_to_touch_offset(&self, offset: i32) -> Result<i32, CallbackFailure> {
        let transformed = self.read_fields(|fields|
            if fields.transformation.is_some() { fields.transformed.clone() } else { None });
        if let Some(text) = transformed {
            let text = text.rooted();
            if let Some(mapping) = text.text().offset_mapping() {
                return mapping.transformed_to_original(offset, crate::native_text_method_offset::MAP_STRATEGY_CURSOR);
            }
        }
        Ok(offset)
    }

    unsafe fn touch_padding(&self, read: &ViewReadLoan<'_>) -> Result<[i32; 4], CallbackFailure> {
        let [left, _, right, _] = self.compound_padding()?;
        let offset_top = self.vertical_offset(true, read)?;
        let top = self.extended_padding(false, read)?.wrapping_add(offset_top);
        let bottom_offset = self.bottom_vertical_offset(true, read)?;
        let bottom = self.extended_padding(true, read)?.wrapping_add(bottom_offset);
        Ok([left, top, right, bottom])
    }

    pub(super) unsafe fn touch_offset(&self, x: f32, y: f32, read: &ViewReadLoan<'_>)
        -> Result<i32, CallbackFailure> {
        let Some(layout) = self.read_fields(|fields| fields.layout.clone()) else { return Ok(-1); };
        let [left, top, right, bottom] = self.touch_padding(read)?;
        let [sx, sy] = self.view.scroll();
        let x = (x - left as f32).max(0.0).min(self.view.width().wrapping_sub(right).wrapping_sub(1) as f32)
            + sx as f32;
        let y = (y - top as f32).max(0.0).min(self.view.height().wrapping_sub(bottom).wrapping_sub(1) as f32)
            + sy as f32;
        let offset = LayoutRead::new(&layout).with(|layout|
            layout.offset_for_horizontal(layout.line_for_vertical(y as i32)?, x, true))?;
        self.transformed_to_touch_offset(offset)
    }
    /// Original final predicate uses the last delivered input source, initially touchscreen.
    pub fn show_ui_for_touch_screen(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_input_source & 0x1002 == 0x1002
    }
}

impl MovementTouchTarget for TextTouch<'_, '_> {
    fn focused(&self) -> bool { self.text_view.view.is_focused() }
    fn did_touch_focus_select(&self) -> bool {
        self.text_view.editor().is_some_and(|editor| editor.did_touch_focus_select())
    }
    fn request_focus(&self) -> Result<bool, CallbackFailure> {
        unsafe { self.text_view.request_focus(130, None) }
    }
    fn disallow_interception(&self) -> Result<(), CallbackFailure> {
        let parent = self.text_view.view.parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { parent.request_disallow_intercept_touch_event(true) }
    }
    fn offset_at(&self, x: f32, y: f32) -> Result<i32, CallbackFailure> {
        unsafe { self.text_view.touch_offset(x, y, self.read) }
    }
    fn scroll(&self) -> [i32; 2] { self.text_view.view.scroll() }
    fn touch_slop(&self) -> Result<i32, CallbackFailure> {
        let context = self.text_view.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(unsafe { crate::native_view_configuration::ViewConfiguration::get(context.as_ref(),
            &crate::native_view::ConstructorResources::framework().configuration)? }.scaled_touch_slop())
    }
    fn cancel_long_press(&self) -> Result<(), CallbackFailure> {
        unsafe { self.text_view.cancel_long_press_super() }
    }
    fn scroll_for_drag(&self, mut x: i32, y: i32) -> Result<(), CallbackFailure> {
        let text = self.text_view;
        let layout = text.read_fields(|fields| fields.layout.clone()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let [left, top, right, bottom] = unsafe { text.touch_padding(self.read)? };
        let width = text.view.width().wrapping_sub(left).wrapping_sub(right);
        let height = text.view.height().wrapping_sub(top).wrapping_sub(bottom);
        let horizontal = text.read_fields(|fields| fields.horizontally_scrolling);
        // The TextTouch loan keeps the original View and Layout on their UI owner.
        let (x, y) = LayoutRead::new(&layout).with(|layout| unsafe {
            let y = y.min(layout.height()?.wrapping_sub(height)).max(0);
            let top = layout.line_for_vertical(y)?;
            let alignment = layout.paragraph_alignment(top)?;
            let ltr = layout.paragraph_direction(top)? > 0;
            let (mut left, mut right) = (0, width);
            if horizontal {
                left = i32::MAX;
                right = 0;
                for line in top..=layout.line_for_vertical(y.wrapping_add(height))? {
                    left = (left as f32).min(layout.line_left(line)?) as i32;
                    right = (right as f32).max(layout.line_right(line)?) as i32;
                }
            }
            let actual = right.wrapping_sub(left);
            if actual < width {
                let spare = width.wrapping_sub(actual);
                x = match alignment {
                    Some(Alignment::Center) => left.wrapping_sub(spare / 2),
                    Some(Alignment::Right) => left.wrapping_sub(spare),
                    Some(Alignment::Opposite) if ltr => left.wrapping_sub(spare),
                    Some(Alignment::Normal) if !ltr => left.wrapping_sub(spare),
                    _ => left,
                };
            } else {
                x = x.min(right.wrapping_sub(width)).max(left);
            }
            Ok((x, y))
        })?;
        unsafe { text.view.scroll_to(x, y) }
    }

    fn move_cursor_to_visible_offset(&self) -> Result<(), CallbackFailure> {
        let view = self.text_view;
        let text = view.text()?;
        let Some(buffer) = text.text().spannable() else { return Ok(()); };
        let start = view.transformed_cursor_offset(crate::native_spannable::selection::get_selection_start(Some(text.text()))?)?;
        let end = view.transformed_cursor_offset(crate::native_spannable::selection::get_selection_end(Some(text.text()))?)?;
        if start != end { return Ok(()); }
        let layout = view.read_fields(|fields| fields.layout.clone()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let [left, _, right, _] = view.compound_padding()?;
        let width = view.view.width().wrapping_sub(left).wrapping_sub(right);
        let height = unsafe { view.view.height().wrapping_sub(view.extended_padding(false, self.read)?)
            .wrapping_sub(view.extended_padding(true, self.read)?) };
        let [sx, sy] = view.view.scroll();
        // Geometry is read under the same TextView hierarchy loan.
        let next = LayoutRead::new(&layout).with(|layout| unsafe {
            let mut line = layout.line_for_offset(start)?;
            let top = layout.line_top(line)?;
            let bottom = layout.line_top(line.wrapping_add(1))?;
            let line_height = bottom.wrapping_sub(top);
            let slack = (line_height / 2).min(height / 4);
            let visible_top = sy.wrapping_add(slack);
            let visible_bottom = sy.wrapping_add(height).wrapping_sub(slack);
            if top < visible_top {
                line = layout.line_for_vertical(visible_top.wrapping_add(line_height))?;
            } else if bottom > visible_bottom {
                line = layout.line_for_vertical(visible_bottom.wrapping_sub(line_height))?;
            }
            let left = layout.offset_for_horizontal(line, sx as f32, true)?;
            let right = layout.offset_for_horizontal(line, sx.wrapping_add(width) as f32, true)?;
            Ok(start.clamp(left.min(right), left.max(right)))
        })?;
        if next != start {
            crate::native_spannable::selection::set_selection(buffer, view.transformed_to_touch_offset(next)?)?;
        }
        Ok(())
    }
}

impl TextView {
    /// Original View listener/context-menu first, current Editor second, with normal-only resets.
    pub(super) unsafe fn perform_text_long_click(&self)->Result<bool,CallbackFailure>{
        if let Some(editor)=self.editor(){editor.set_being_long_clicked(true);}
        let performed_haptic=self.view.perform_long_click_super(self)?;
        let mut handled=performed_haptic;
        if let Some(editor)=self.editor(){
            handled|=editor.perform_long_click_after_view(handled)?;
            // Java re-reads mEditor after its callback; do not reset a retired old value.
            self.editor().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_being_long_clicked(false);
        }
        if handled{
            if !performed_haptic{return Err(unpaired("TextView Editor-handled long-press haptic feedback"));}
            if let Some(editor)=self.editor(){editor.discard_next_action_up_after_long_click();}
        }else{
            let mut log=crate::native_metrics_logger_client::LogMaker::new(629);
            log.set_type(4).set_subtype(0);
            crate::native_metrics_logger_client::MetricsLogger::action(&mut log).map_err(|error|
                CallbackFailure::from_uncaught(crate::native_metrics_logger_client::into_uncaught(error)))?;
        }
        Ok(handled)
    }
}

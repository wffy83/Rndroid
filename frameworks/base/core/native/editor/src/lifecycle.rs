// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::{boundary, Editor, PositionListener};
use super::callbacks::{EditorRunnable, RunnableKind};
use super::touch::CursorKind;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{SpanKind, TextRange};
use crate::native_view_tree_observer::OnDrawListener;
use std::sync::{Arc, atomic::Ordering};

const BLINK_MILLIS: u64 = 500;

impl Editor {
    /// Draws the actual editor text layout. Its normal background/highlight/text
    /// renderer also works with the hardware canvas used by the View display list.
    /// The caller must keep ownership of the View and selected layout through drawing.
    pub unsafe fn draw_layout(&self, canvas: &crate::native_view::DrawingCanvas<'_>,
        layout: &Arc<dyn crate::native_text_layout::Layout>, highlights: &crate::native_text_layout::Highlights<'_>,
        cursor: Option<crate::native_view::DrawableReference>)
        -> Result<(), CallbackFailure> {
        self.report_extract_while_drawing()?;
        if let Some(cursor) = cursor {
            let handle = cursor.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle();
            let offset = highlights.cursor_offset as f32;
            if offset != 0.0 { canvas.translate(0.0, offset); }
            crate::native_graphics_drawable::borrow_instance(handle).draw(canvas)?;
            if offset != 0.0 { canvas.translate(0.0, -offset); }
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert_mode_controller.is_some() {
            return Err(boundary("Editor InsertModeController.onDraw"));
        }
        crate::native_text_layout::LayoutRead::new(layout).with(|layout| layout.draw(canvas, highlights))
    }

    /// Whether the editable caret is visible during the current blink cycle.
    pub fn should_render_cursor(&self) -> Result<bool, CallbackFailure> {
        let (visible, since) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.cursor_visible, fields.show_cursor)
        };
        Ok(visible && self.host()?.is_text_editable()?
            && native_handler_runtime::uptime_millis().wrapping_sub(since) % (2 * BLINK_MILLIS) < BLINK_MILLIS)
    }

    /// Checks the original unchanged-error guard; a required setError(null,null)
    /// retains its existing unpaired failure instead of clearing the field here.
    pub fn hide_error_if_unchanged(&self) -> Result<(), CallbackFailure> {
        let clear = { let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.error.is_some() && !fields.error_was_changed };
        if clear { return Err(boundary("Editor nonnull error setError(null,null)")); }
        Ok(())
    }
    fn position_listener(&self) -> Arc<PositionListener> {
        self.position_listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(|| PositionListener::new(&self.same.upgrade().expect("actual enclosing Editor caller"))).clone()
    }
    /// Stores the same Editor's original mSelectionMoved field.
    pub fn set_selection_moved(&self, value: bool) { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).selection_moved = value; }
    /// Reads the original mCreatedWithASelection field of this same Editor.
    pub fn created_with_selection(&self) -> bool { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).created_with_selection }
    /// Clears only the original mCreatedWithASelection field.
    pub fn clear_created_with_selection(&self) { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).created_with_selection = false; }
    /// Stores mCursorVisible; this field write does not schedule a Blink.
    pub fn set_cursor_visible(&self, value: bool) { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cursor_visible = value; }
    /// Stores the original mSelectAllOnFocus field without changing selection.
    pub fn set_select_all_on_focus(&self, value: bool) { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).select_all_on_focus = value; }
    /// Reads the same Editor's original mTextIsSelectable flag.
    pub fn is_text_selectable(&self) -> bool { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text_is_selectable }
    /// Applies the original text-class, NO_SUGGESTIONS and variation checks to
    /// this Editor's current inputType.
    pub fn suggestions_enabled(&self) -> bool {
        let input_type = self.input_type();
        if input_type & 0xf != 1 || input_type & 0x80000 != 0 { return false; }
        matches!(input_type & 0xff0, 0 | 0x30 | 0x50 | 0x40 | 0xa0)
    }
    /// Takes the original error-popup branch; absent popup needs no window
    /// work, while an occupied popup retains the existing unpaired update error.
    /// # Safety
    /// Keep the actual Editor/TextView and component sources alive on the
    /// original hierarchy caller through this call and escaping failure release.
    pub unsafe fn set_frame(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).error_popup.is_some() {
            return Err(boundary("Editor error PopupWindow update on setFrame is unpaired"));
        }
        Ok(())
    }
    /// Derives controller flags from the same root window type, Layout and text
    /// state, then processes disabled controllers in their original order.
    /// Existing occupied controller paths preserve their explicit failures.
    /// # Safety
    /// The complete Editor/TextView, hierarchy and Context/component sources
    /// remain on the original serialized owner through virtual getters,
    /// controller cleanup and any returned failure's final release.
    pub unsafe fn prepare_cursor_controllers(&self) -> Result<(), CallbackFailure> {
        let host = self.host()?;
        let root = host.view().root_view()?;
        let params = root.view().layout_params();
        let supported = params.as_ref().and_then(|params| params.window_attributes())
            .map_or(false, |params| {
                let kind = params.attributes().window_type.load(Ordering::Relaxed);
                !(1000..=1999).contains(&kind)
            });
        let enabled = supported && host.layout_present();
        let cursor = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.draw_cursor_on_magnifier, fields.cursor_visible)
        };
        let insertion = enabled && (cursor.0 || (cursor.1 && host.is_text_editable()?));
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insertion_controller_enabled = insertion;
        let selection = enabled && host.text_can_be_selected()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).selection_controller_enabled = selection;
        if !insertion { self.remove_cursor_controller(CursorKind::Insertion)?; }
        if !selection {
            self.stop_text_action_mode()?;
            self.remove_cursor_controller(CursorKind::Selection)?;
        }
        Ok(())
    }
    /// Runs the original observer-liveness gate, spell-check/selection prefix,
    /// position subscription and Blink resume in order. Existing unsupported
    /// occupied fields retain their failures and completed side-effect prefix.
    /// # Safety
    /// Retain the actual complete receiving TextView/Editor and Context/image
    /// on its original attach owner through observer/queue operations and any
    /// escaping failure release; registrations use their same source roots.
    pub unsafe fn on_attached_to_window(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).show_error_after_attach {
            return Err(boundary("Editor pending error show/clear after attach is unpaired"));
        }
        let host = self.host()?;
        let observer = host.view().observer_in_read(read)?;
        if observer.is_alive() {
            for kind in [CursorKind::Insertion, CursorKind::Selection] {
                if let Some(controller) = self.existing_cursor_controller(kind) {
                    self.register_cursor_controller(&controller, true)?;
                }
            }
            let listener: Arc<dyn OnDrawListener> = self.magnifier_draw.get().expect("original member initialized").clone();
            observer.add_on_draw_listener(Some(listener))?;
        }
        let text = host.text()?;
        let end = text.text().len()?;
        self.update_spell_check_spans(0, end, true)?;
        if self.has_selection()? { self.refresh_text_action_mode()?; }
        self.position_listener().add_notifier(self.cursor_notifier.get().expect("original member initialized").clone(), true, read)?;
        self.resume_blink(read)
    }
    /// Removes the position subscription first, then cancels the same queued
    /// identities and draw listener before the original final cleanup suffix.
    /// A failure stops that suffix after its already completed changes.
    /// # Safety
    /// Keep the same Editor/TextView, Context/component source and callback
    /// images on the original detach owner through removals and their release
    /// returns, including an escaping failure's final release.
    pub unsafe fn on_detached_from_window(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.position_listener().remove_notifier(self.cursor_notifier.get().expect("original member initialized"), read)?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).error.is_some() {
            return Err(boundary("Editor actual error hide on detach is unpaired"));
        }
        self.suspend_blink(read)?;
        for kind in [CursorKind::Insertion, CursorKind::Selection] {
            if let Some(controller) = self.existing_cursor_controller(kind) {
                self.register_cursor_controller(&controller, false)?;
                controller.reset_touch_offsets();
            }
        }
        let host = self.host()?;
        let suggestion = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).suggestion_runnable.clone();
        if let Some(runnable) = suggestion { read.remove_queued_action(runnable.as_ref())?; }
        let insertion = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insertion_action_mode.clone();
        if let Some(runnable) = insertion { read.remove_queued_action(runnable.as_ref())?; }
        read.remove_queued_action(self.show_toolbar.get().expect("original member initialized").as_ref())?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text_render_nodes.is_some() {
            return Err(boundary("Editor actual text display-list discard is unpaired"));
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spell_checker.is_some() {
            return Err(boundary("Editor SpellChecker.closeSession before null assignment is unpaired"));
        }
        let observer = host.view().observer_in_read(read)?;
        if observer.is_alive() {
            let listener: Arc<dyn OnDrawListener> = self.magnifier_draw.get().expect("original member initialized").clone();
            observer.remove_on_draw_listener(Some(&listener))?;
        }
        self.hide_cursor_and_span_controllers()?;
        self.stop_text_action_mode_preserving_selection()?;
        self.clear_receive_content_input_connection();
        self.unregister_back_callback()
    }

    /// TextView's original default content receiver forgets the finished input connection.
    pub fn clear_receive_content_input_connection(&self) {
        self.default_receive_content.clear_input_connection_info();
    }

    /// Updates selection, caret timing, and the current edit when View focus changes.
    /// # Safety
    /// The Editor, TextView, and current text must remain on their hierarchy owner.
    pub unsafe fn on_focus_changed(&self, focused: bool, direction: i32,
        read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).show_cursor =
            native_handler_runtime::uptime_millis();
        self.ensure_ime_batch_ended()?;
        let host = self.host()?;
        if focused {
            let text = host.text()?;
            let start = crate::native_spannable::selection::get_selection_start(Some(text.text()))?;
            let end = crate::native_spannable::selection::get_selection_end(Some(text.text()))?;
            let (frozen, select_all, selection_moved) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.frozen_with_focus, fields.select_all_on_focus, fields.selection_moved)
            };
            let highlighted = select_all && start == 0 && end == text.text().len()?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).created_with_selection =
                frozen && start >= 0 && start != end && !highlighted;
            if !frozen || start < 0 || end < 0 {
                if let Some(controller) = self.existing_cursor_controller(CursorKind::Selection) {
                    let offset = controller.last_tap_offset();
                    if offset >= 0 {
                        let current = host.text()?;
                        let buffer = current.text().spannable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        crate::native_spannable::selection::set_selection(buffer, offset.min(buffer.len()?))?;
                    }
                }
                host.movement_on_take_focus(direction)?;
                if (host.in_extracted_mode() || selection_moved) && start >= 0 && end >= 0 {
                    let current = host.text()?;
                    let buffer = current.text().spannable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    crate::native_spannable::selection::set_selection_range(buffer, start, end)?;
                }
                if select_all {
                    let current = host.text()?;
                    let buffer = current.text().spannable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    crate::native_spannable::selection::set_selection_range(buffer, 0, buffer.len()?)?;
                }
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).touch_focus_selected = true;
            }
            let show_error = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.frozen_with_focus = false;
                fields.selection_moved = false;
                fields.error.is_some()
            };
            if show_error { return Err(boundary("Editor error popup on View focus")); }
            return self.make_blink(read);
        }

        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).error.is_some() {
            return Err(boundary("Editor error popup on View focus loss"));
        }
        self.hide_cursor_and_span_controllers()?;
        if host.in_extracted_mode() || host.view().is_temporarily_detached() {
            self.stop_text_action_mode_preserving_selection()?;
        } else {
            self.stop_text_action_mode()?;
            let text = host.text()?;
            if let Some(buffer) = text.text().spannable() {
                let spans = buffer.get_spans_rooted(TextRange { start: 0, end: buffer.len()? },
                    Some(SpanKind::Suggestion), true)?;
                if !spans.is_empty() { return Err(boundary("Editor downgrade easy-correction spans on focus loss")); }
            }
        }
        if let Some(controller) = self.existing_cursor_controller(CursorKind::Selection) {
            controller.reset_touch_offsets();
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert_mode_controller.is_some() {
            return Err(boundary("Editor exit insertion mode on focus loss"));
        }
        self.clear_nonselectable_selection()
    }

    fn clear_nonselectable_selection(&self) -> Result<(), CallbackFailure> {
        let host = self.host()?;
        if !host.text_can_be_selected()? && self.has_selection()? {
            let text = host.text()?;
            let buffer = text.text().spannable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            crate::native_spannable::selection::set_selection(buffer, buffer.len()?)?;
        }
        Ok(())
    }
    /// Runs the original gained/lost-focus branches for Blink, selection and
    /// action mode; loss preserves the hide-before-selection-cleanup order.
    /// # Safety
    /// The actual Editor/TextView, text, IMM/Context and complete sources remain
    /// on their original hierarchy owner through reentry and failure release.
    pub unsafe fn on_window_focus_changed(&self, focused: bool, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if focused {
            self.resume_blink(read)?;
            if self.has_selection()? && !self.extracted_mode_will_start()? { self.refresh_text_action_mode()?; }
        } else {
            self.suspend_blink(read)?;
            let content = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_content_type.clone();
            if let Some(content) = content { content.lock().unwrap_or_else(std::sync::PoisonError::into_inner).enter_down = false; }
            self.hide_cursor_and_span_controllers()?;
            self.stop_text_action_mode_preserving_selection()?;
            self.ensure_ime_batch_ended()?;
            self.clear_nonselectable_selection()?;
        }
        Ok(())
    }
    /// Hides cursor/span controllers before stopping action mode while
    /// preserving selection; failures retain the original completed prefix.
    /// # Safety
    /// Keep the same whole receiver and component/source code on the original
    /// hierarchy owner through cleanup calls and final failure release.
    pub unsafe fn on_visibility_changed(&self) -> Result<(), CallbackFailure> {
        self.hide_cursor_and_span_controllers()?;
        self.stop_text_action_mode_preserving_selection()
    }
    /// Marks the existing PositionListener scrolled before the action-mode
    /// content-rectangle branch, whose occupied path keeps its current failure.
    pub fn on_scroll_changed(&self) -> Result<(), CallbackFailure> {
        let listener = self.position_listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(listener) = listener { listener.on_scroll_changed(); }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text_action_mode.is_some() {
            return Err(boundary("Editor actual action-mode invalidateContentRect is unpaired"));
        }
        Ok(())
    }
    /// Reads start then end from the actual text lease, testing start >= 0 and
    /// start != end; the same text sources accompany a selection-read failure.
    pub fn has_selection(&self) -> Result<bool, CallbackFailure> {
        let text = self.host()?.text()?;
        let start = crate::native_spannable::selection::get_selection_start(Some(text.text()))?;
        let end = crate::native_spannable::selection::get_selection_end(Some(text.text()))?;
        Ok(start >= 0 && start != end)
    }
    pub(super) unsafe fn extracted_mode_will_start(&self) -> Result<bool, CallbackFailure> {
        let host = self.host()?;
        if host.in_extracted_mode() { return Ok(false); }
        let context = host.view().context().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(context.input_method_manager()?.as_ref().map_or(false, |imm|
            crate::native_input_method_manager::InputMethodManager::from_reference(imm).is_fullscreen_mode()))
    }
    /// Applies the original extracted-mode gate and selection/controller/action
    /// branches. Restart state is cleared only at its original store points;
    /// unpaired positive controller or action-mode work remains an error.
    /// # Safety
    /// Retain the same complete Editor/TextView, text, Context/IMM and their
    /// source images on the original hierarchy caller through virtual methods,
    /// reentry and any escaping failure's final release.
    pub unsafe fn refresh_text_action_mode(&self) -> Result<(), CallbackFailure> {
        if self.extracted_mode_will_start()? {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).restart_action_mode = false;
            return Ok(());
        }
        let selection = self.has_selection()?;
        self.cursor_controller(CursorKind::Selection)?;
        self.cursor_controller(CursorKind::Insertion)?;
        if selection {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.restart_action_mode || fields.text_action_mode.is_some() {
                return Err(boundary("Editor positive selection action-mode restart is unpaired"));
            }
        } else { self.stop_text_action_mode()?; }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).restart_action_mode = false;
        Ok(())
    }
    pub(super) fn stop_text_action_mode(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text_action_mode.is_some() {
            return Err(boundary("same TextActionMode.finish is unpaired"));
        }
        self.unregister_back_callback()
    }
    fn stop_text_action_mode_preserving_selection(&self) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.text_action_mode.is_some() { fields.restart_action_mode = true; }
            fields.preserve_selection = true;
        }
        self.stop_text_action_mode()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).preserve_selection = false;
        Ok(())
    }
    fn unregister_back_callback(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).back_callback_registered {
            return Err(boundary("Editor actual registered back callback unregister is unpaired"));
        }
        Ok(())
    }
    pub(super) fn hide_cursor_and_span_controllers(&self) -> Result<(), CallbackFailure> {
        // Construction and tap tracking allocate no handle window. A popup
        // path is required before there is a cursor or span window to hide.
        Ok(())
    }
    unsafe fn should_blink(&self) -> Result<bool, CallbackFailure> {
        let host = self.host()?;
        if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cursor_visible
            || !host.is_text_editable()? || !host.view().is_focused()
            || host.view().window_visibility()? != 0 { return Ok(false); }
        let text = host.text()?;
        let start = crate::native_spannable::selection::get_selection_start(Some(text.text()))?;
        if start < 0 { return Ok(false); }
        let end = crate::native_spannable::selection::get_selection_end(Some(text.text()))?;
        Ok(end >= 0 && start == end)
    }
    /// Resets the caret's blink interval or removes the pending blink.
    /// # Safety
    /// Keep the original Editor/TextView, text and component sources on their
    /// hierarchy owner through queue operations, callback and release returns,
    /// including any escaping failure's final release.
    pub unsafe fn make_blink(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let active = self.should_blink()?;
        let blink = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if active {
                fields.show_cursor = native_handler_runtime::uptime_millis();
                fields.blink_cancelled = false;
                fields.blink.get_or_insert_with(|| {
                    EditorRunnable::new(&self.same.upgrade().expect("live Editor"), RunnableKind::Blink)
                });
            }
            fields.blink.clone()
        };
        if let Some(blink) = blink {
            read.remove_queued_action(blink.as_ref())?;
            if active { read.post_queued_action(blink, BLINK_MILLIS as i64)?; }
        }
        Ok(())
    }
    pub(super) unsafe fn run_blink(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let blink = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.blink_cancelled { return Ok(()); }
            fields.blink.clone().expect("posted Blink belongs to its Editor")
        };
        read.remove_queued_action(blink.as_ref())?;
        if self.should_blink()? {
            let host = self.host()?;
            if host.layout_present() { host.invalidate_caret(read)?; }
            read.post_queued_action(blink, BLINK_MILLIS as i64)?;
        }
        Ok(())
    }
    unsafe fn resume_blink(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).blink.is_some() {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).blink_cancelled = false;
        }
        self.make_blink(read)
    }
    fn suspend_blink(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let blink = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).blink.clone();
        if let Some(blink) = blink {
            if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).blink_cancelled {
                read.remove_queued_action(blink.as_ref())?;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).blink_cancelled = true;
            }
        }
        Ok(())
    }
    pub(super) fn update_spell_check_spans(&self, start: i32, end: i32, create_spell_checker: bool)
        -> Result<(), CallbackFailure> {
        self.remove_adjacent_suggestion_spans(start)?;
        self.remove_adjacent_suggestion_spans(end)?;
        let host = self.host()?;
        if host.is_text_editable()? && host.suggestions_enabled()? && !host.in_extracted_mode() {
            // Original query precedes even create=false. Do not manufacture a
            // checker for a later setInputType/setText notification, or close
            // an existing checker when the current binding suppresses it.
            let context = host.view().context().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let manager = context.input_method_manager()?;
            let result = (|| {
                if manager.as_ref().map_or(false, |manager|
                    crate::native_input_method_manager::InputMethodManager::from_reference(manager)
                        .is_input_method_suppressing_spell_checker()) { return Ok(()); }
                let exists = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .spell_checker.is_some();
                if !exists && create_spell_checker {
                    return Err(boundary("positive Editor SpellChecker creation/session is unpaired"));
                }
                if exists { return Err(boundary("Editor existing SpellChecker.spellCheck is unpaired")); }
                Ok(())
            })();
            return result;
        }
        Ok(())
    }
    fn remove_adjacent_suggestion_spans(&self, pos: i32) -> Result<(), CallbackFailure> {
        let text = self.host()?.text()?;
        if text.text().editable().is_none() { return Ok(()); }
        let spanned = text.text().spanned().ok_or_else(|| boundary("actual Editable must be Spanned"))?;
        let spans = spanned.get_spans_rooted(TextRange { start: pos, end: pos }, Some(SpanKind::Suggestion), true)?;
        for span in &spans {
            let start = spanned.span_start(span.span())?;
            let end = spanned.span_end(span.span())?;
            if start == pos || end == pos {
                return Err(boundary("SpellChecker.haveWordBoundariesChanged for actual adjacent SuggestionSpan is unpaired"));
            }
        }
        Ok(())
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TextView's real EditableInputConnection and initial EditorInfo, on the View owner.
use super::TextView;
use crate::native_character_client::{get_type, is_letter};
use crate::native_editor_info::EditorInfo;
use native_handler_runtime::CallbackFailure;
use crate::native_input_binding::InputConnection;
use crate::native_input_binding::remote_text::{Query, Reply};
use crate::native_input_method_manager::{dispatch_default_editor_action, InputMethodManager};
use crate::native_spannable::{selection, Text, TextRange};
use parking_lot::ReentrantMutex;
use std::{cell::Cell, sync::{Arc, PoisonError, Weak}};

const ACTION_MASK: i32 = 0xff;
const ACTION_NEXT: i32 = 5;
const ACTION_DONE: i32 = 6;
const ACTION_PREVIOUS: i32 = 7;
const NAVIGATE_PREVIOUS: i32 = 0x0400_0000;
const NAVIGATE_NEXT: i32 = 0x0800_0000;
const NO_ENTER_ACTION: i32 = 0x4000_0000;
const PORTRAIT: i32 = 1;

struct EditableInputConnection {
    editor: Arc<crate::native_editor::Editor>,
    // The connection's own contribution to TextView's nested edit count.
    // Negative means closeConnection has finished draining this connection.
    batch_edit_nesting: ReentrantMutex<Cell<i32>>,
    // The original escaping connection keeps this same whole TextView and
    // component alive. Editor has only an inward edge back to that View.
    target: crate::native_view::ViewReference,
    // The original Context cache owns this manager. The served connection
    // must not form a strong cycle through its manager.
    manager: Weak<InputMethodManager>,
    composing_spans: crate::native_input_method_manager::ComposingSpans,
}

impl EditableInputConnection {
    fn with_target<R>(&self, call: impl FnOnce(&TextView) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        crate::native_view::object_owner::check_ui_owner(self.target.view())?;
        let receiver = self.target.allocation()?;
        let text = receiver.text_view_superclass().map(|text| text.text_view_owner())
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        call(text)
    }
}

impl InputConnection for EditableInputConnection {
    fn as_any(&self) -> &dyn std::any::Any { self }

    fn report_fullscreen_mode(&self, _enabled: bool) -> Result<bool, CallbackFailure> {
        Ok(true)
    }

    fn finish_composing_text(&self) -> Result<bool, CallbackFailure> {
        self.editor.finish_ime_composition()
    }

    fn set_composing_text(&self, text: Option<&crate::native_spannable::TextRef>, cursor: i32)
        -> Result<bool, CallbackFailure> {
        let content = self.editor.input_connection_text()?;
        if let Some(editable) = content.text().editable() {
            self.begin_batch_edit()?;
            let changed = crate::native_input_method_manager::set_composing_editable(
                editable, text, cursor, &self.composing_spans, Some(&self.target));
            let ended = self.end_batch_edit();
            changed.and(ended)?;
        }
        Ok(true)
    }

    fn set_selection(&self, start: i32, end: i32) -> Result<bool, CallbackFailure> {
        let content = self.editor.input_connection_text()?;
        let Some(editable) = content.text().editable() else { return Ok(false); };
        crate::native_input_method_manager::set_editable_selection(editable, start, end)?;
        Ok(true)
    }

    fn perform_editor_action(&self, action: i32) -> Result<bool, CallbackFailure> {
        self.with_target(|text| unsafe { text.on_editor_action(action) })?;
        Ok(true)
    }

    fn set_composing_region(&self, start: i32, end: i32) -> Result<bool, CallbackFailure> {
        let content = self.editor.input_connection_text()?;
        if let Some(editable) = content.text().editable() {
            self.begin_batch_edit()?;
            let changed = crate::native_input_method_manager::mark_composing_region(editable, start, end,
                &self.composing_spans, Some(&self.target));
            let ended = self.end_batch_edit();
            changed.and(ended)?;
            self.with_target(|text| unsafe { text.notify_content_capture_text_changed() })?;
        }
        Ok(true)
    }

    fn query_text(&self, query: Query) -> Result<Reply, CallbackFailure> {
        if let Query::Extracted { request, flags } = query {
            return self.with_target(|_| request.map(|request| self.editor.get_extracted_text(request, flags & 1 != 0))
                .transpose().map(Reply::Extracted));
        }
        crate::native_input_method_manager::validate_text_query(query)?;
        let content = self.editor.input_connection_text()?;
        if content.text().editable().is_none() { return Ok(query.unavailable()); }
        crate::native_input_method_manager::query_editable(content.text(), query)
    }

    fn commit_text(&self, text: Option<&crate::native_spannable::TextRef>, cursor: i32)
        -> Result<bool, CallbackFailure> {
        self.editor.commit_ime_text(text, cursor)
    }

    fn begin_batch_edit(&self) -> Result<bool, CallbackFailure> {
        let nesting = self.batch_edit_nesting.lock();
        if nesting.get() < 0 { return Ok(false); }
        self.editor.begin_batch_edit()?;
        nesting.set(nesting.get().wrapping_add(1));
        Ok(true)
    }

    fn end_batch_edit(&self) -> Result<bool, CallbackFailure> {
        let nesting = self.batch_edit_nesting.lock();
        if nesting.get() <= 0 { return Ok(false); }
        let ended = self.editor.end_batch_edit();
        // Editor has already decremented its counter even if sending the
        // final selection update failed.
        nesting.set(nesting.get().wrapping_sub(1));
        ended.map(|()| nesting.get() > 0)
    }

    fn send_key_event(&self, event: Option<Arc<crate::native_key_event::KeyEvent>>)
        -> Result<bool, CallbackFailure> {
        let manager = self.manager.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { manager.dispatch_key_event_from_input_method(Some(&self.target), event)?; }
        Ok(false)
    }

    fn delete_surrounding_text(&self, before: i32, after: i32) -> Result<bool, CallbackFailure> {
        self.editor.delete_ime_surrounding_text(before, after, false)
    }

    fn delete_surrounding_text_in_code_points(&self, before: i32, after: i32) -> Result<bool, CallbackFailure> {
        self.editor.delete_ime_surrounding_text(before, after, true)
    }

    fn close_connection(&self) -> Result<(), CallbackFailure> {
        let nesting = self.batch_edit_nesting.lock();
        if nesting.get() < 0 { return Ok(()); }
        let mut result = self.finish_composing_text().map(|_| ());
        while nesting.get() > 0 {
            result = result.and(self.end_batch_edit().map(|_| ()));
        }
        nesting.set(-1);
        result
    }
}

impl TextView {
    /// Handles the IME's original EditorInfo action on this TextView.
    pub(super) unsafe fn on_editor_action(&self, action: i32) -> Result<(), CallbackFailure> {
        if let Some(content) = self.editor().and_then(|editor| editor.input_content_type()) {
            let listener = content.lock().unwrap_or_else(PoisonError::into_inner)
                .on_editor_action_listener.clone();
            if let Some(listener) = listener {
                if unsafe { self.call_editor_action(&listener, action, None)? } {
                    return Ok(());
                }
            }
            match action {
                ACTION_NEXT | ACTION_PREVIOUS => {
                    let direction = if action == ACTION_NEXT { 2 } else { 1 };
                    if let Some(target) = unsafe { self.view.focus_search(direction)? } {
                        if !unsafe { target.allocation()?.request_focus(direction, None)? } {
                            let message: Vec<u16> = "focus search returned a view that wasn't able to take focus!"
                                .encode_utf16().collect();
                            return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
                        }
                    }
                    return Ok(());
                }
                ACTION_DONE => {
                    let context = self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if let Some(manager) = context.input_method_manager()? {
                        let manager = InputMethodManager::from_reference(&manager);
                        if unsafe { manager.is_active_view(Some(&self.view.reference()?))? } {
                            unsafe { manager.hide_soft_input_from_window(self.view.get_window_token()?, 0)?; }
                        }
                    }
                    return Ok(());
                }
                _ => {}
            }
        }
        if let Some(root) = self.view.view_root()? {
            dispatch_default_editor_action(|event| root.dispatch_key_from_ime(Some(event)))?;
        }
        Ok(())
    }

    pub(super) unsafe fn create_editable_connection(&self, attributes: &Arc<EditorInfo>)
        -> Result<Option<Arc<dyn InputConnection>>, CallbackFailure> {
        let editor = self.editor().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        editor.prepare_input_connection();
        let input_type = editor.input_type();
        attributes.fields.lock().unwrap_or_else(PoisonError::into_inner).input_type = input_type;
        if let Some(content) = editor.input_content_type() {
            let (options, private, label, action, extras, locales) = {
                let content = content.lock().unwrap_or_else(PoisonError::into_inner);
                (content.ime_options, content.private_ime_options.clone(), content.ime_action_label.clone(),
                    content.ime_action_id, content.extras.clone(), content.ime_hint_locales.clone())
            };
            let label = label.as_ref().map(|label| text_units(label.text())).transpose()?;
            let extras = extras.as_ref().map(|extras| unsafe {
                native_application_abi::SharedReference::from_owned(extras.as_reference())
            });
            let mut fields = attributes.fields.lock().unwrap_or_else(PoisonError::into_inner);
            fields.ime_options = options;
            fields.private_ime_options = private;
            fields.action_label = label;
            fields.action_id = action;
            fields.extras = extras;
            fields.hint_locales = locales;
        }

        for (down, flag) in [(true, NAVIGATE_NEXT), (false, NAVIGATE_PREVIOUS)] {
            if let Some(candidate) = self.view.find_vertical_focus(down)? {
                if candidate.allocation()?.on_check_is_text_editor()? {
                    attributes.fields.lock().unwrap_or_else(PoisonError::into_inner).ime_options |= flag;
                }
            }
        }
        let context = self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let orientation = resources.configuration()?.orientation();
        let hint = self.hint()?.as_ref().map(|hint| text_units(hint.text())).transpose()?;
        {
            let mut fields = attributes.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if fields.ime_options & ACTION_MASK == 0 {
                fields.ime_options |= if fields.ime_options & NAVIGATE_NEXT != 0 { ACTION_NEXT } else { ACTION_DONE };
                if !self.should_advance_focus_on_enter() { fields.ime_options |= NO_ENTER_ACTION; }
            }
            if orientation == PORTRAIT { fields.internal_ime_options |= 1; }
            if input_type & 0x2000f == 0x20001 { fields.ime_options |= NO_ENTER_ACTION; }
            fields.hint_text = hint;
        }

        let text = self.text()?;
        let contents = text.text();
        if contents.editable().is_none() { return Ok(None); }
        let manager = context.input_method_manager()?.as_ref()
            .map_or_else(Weak::new, |manager| Arc::downgrade(&InputMethodManager::from_reference(manager)));
        let connection = Arc::new(EditableInputConnection {
            editor,
            batch_edit_nesting: ReentrantMutex::new(Cell::new(0)),
            target: self.view.reference()?,
            manager,
            composing_spans: crate::native_input_method_manager::ComposingSpans::default(),
        });
        let start = selection::get_selection_start(Some(contents))?;
        let end = selection::get_selection_end(Some(contents))?;
        let caps = cursor_caps_mode(contents, start.min(end), input_type)?;
        {
            let mut fields = attributes.fields.lock().unwrap_or_else(PoisonError::into_inner);
            fields.initial_sel_start = start;
            fields.initial_sel_end = end;
            fields.initial_caps_mode = caps;
        }
        // EditorInfo excludes password content before publishing the snapshot.
        if !matches!(input_type & 0xfff, 0x0081 | 0x00e1 | 0x0012) {
            attributes.set_initial_surrounding_sub_text(&text_units(contents)?, 0)?;
        }
        Ok(Some(connection))
    }
}

fn text_units(text: &dyn Text) -> Result<Vec<u16>, CallbackFailure> {
    let end = text.len()?;
    let mut value = vec![0; end as usize];
    text.get_chars(TextRange { start: 0, end }, &mut value, 0)?;
    Ok(value)
}

fn cursor_caps_mode(text: &dyn Text, offset: i32, modes: i32) -> Result<i32, CallbackFailure> {
    const CHARACTERS: i32 = 0x1000;
    const WORDS: i32 = 0x2000;
    const SENTENCES: i32 = 0x4000;
    if offset < 0 { return Ok(0); }
    let mode = modes & CHARACTERS;
    if modes & (WORDS | SENTENCES) == 0 { return Ok(mode); }
    let mut opening = offset;
    while opening > 0 {
        let value = text.char_at(opening - 1)?;
        if !matches!(value, 34 | 39) && get_type(i32::from(value)) != 21 { break; }
        opening -= 1;
    }
    let mut space = opening;
    while space > 0 && matches!(text.char_at(space - 1)?, 32 | 9) { space -= 1; }
    if space == 0 || text.char_at(space - 1)? == 10 { return Ok(mode | WORDS); }
    if modes & SENTENCES == 0 { return Ok(if opening == space { mode } else { mode | WORDS }); }
    if opening == space { return Ok(mode); }
    while space > 0 {
        let value = text.char_at(space - 1)?;
        if !matches!(value, 34 | 39) && get_type(i32::from(value)) != 22 { break; }
        space -= 1;
    }
    if space == 0 { return Ok(mode); }
    match text.char_at(space - 1)? {
        63 | 33 => Ok(mode | SENTENCES),
        46 => {
            for index in (0..space - 1).rev() {
                let value = text.char_at(index)?;
                if value == 46 { return Ok(mode); }
                if !is_letter(i32::from(value)) { break; }
            }
            Ok(mode | SENTENCES)
        }
        _ => Ok(mode),
    }
}

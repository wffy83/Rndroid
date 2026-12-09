// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::{boundary, Editor};
use super::edit_operation::{copy_units, EditOperation};
use native_application_abi::LocalFieldValue;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{InputFilter, Span, SpanChange, SpanObject, SpanWatcher, Spanned,
    Spannable, Text, TextLease, TextRange};
use std::{any::Any, sync::{Arc, Mutex, Weak}};

// These two private callbacks do not extend the UI lifetime merely because
// an Editable survives it. Uninitialized hosts remain errors; only an actual
// ended owner retires the callback. Independent outputs still acquire it.
fn live_editor(weak: &Weak<Editor>) -> Result<Option<Arc<Editor>>, CallbackFailure> {
    let Some(editor) = weak.upgrade() else { return Ok(None); };
    let host = editor.host.get().ok_or_else(|| boundary("Editor host not initialized"))?;
    if host.strong_count() == 0 { return Ok(None); }
    Ok(Some(editor))
}

pub(super) struct SpanController { editor: Weak<Editor>, popup: Mutex<Option<LocalFieldValue>> }
impl SpanController { pub fn new(editor: &Arc<Editor>) -> Arc<Self> {
    Arc::new(Self { editor: Arc::downgrade(editor), popup: Mutex::new(None) }) } }
impl SpanController {
    fn selection_changed(&self, text: &dyn Spannable, what: &Span) -> Result<bool, CallbackFailure> {
        let editor = self.editor.upgrade().ok_or_else(|| boundary("same Editor SpanController source required"))?;
        if (what.same_object(&crate::native_spannable::selection::start_marker())
            || what.same_object(&crate::native_spannable::selection::end_marker()))
            && text.span_flags(what)? & 0x200 == 0 {
            editor.send_update_selection()?;
            return Ok(true);
        }
        Ok(false)
    }
}
impl SpanObject for SpanController {
    fn as_any(&self) -> &dyn Any { self }
    fn span_watcher(&self) -> Option<&dyn SpanWatcher> { Some(self) }
    fn source_root(&self) -> Result<Option<native_application_abi::fields::CallbackSource>, CallbackFailure> {
        let Some(editor) = live_editor(&self.editor)? else { return Ok(None); };
        let (_, source) = editor.independent_callback_source()?;
        Ok(Some(super::editor_callback_source(editor, source)))
    }

}
impl SpanController {
    fn added_in_read(&self, text: &dyn Spannable, what: &Span, _: TextRange, _read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if !self.selection_changed(text, what)? && what.object().is_easy_edit_span() {
            return Err(boundary("Editor actual EasyEditPopupWindow constructor/set/show"));
        }
        Ok(())
    }
    fn removed_in_read(&self, text: &dyn Spannable, what: &Span, _: TextRange, _read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if !self.selection_changed(text, what)?
            && self.popup.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            return Err(boundary("same EasyEditPopupWindow.mEasyEditSpan identity/hide"));
        }
        Ok(())
    }
    fn changed_in_read(&self, text: &dyn Spannable, what: &Span, _: SpanChange, _read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if !self.selection_changed(text, what)?
            && self.popup.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
            && what.object().is_easy_edit_span() {
            return Err(boundary("same EasyEditPopupWindow span notification/remove"));
        }
        Ok(())
    }
}

impl SpanWatcher for SpanController {
    fn on_span_added(&self, text: &dyn Spannable, what: &Span, range: TextRange) -> Result<(), CallbackFailure> {
        let Some(source) = self.source_root()? else { return Ok(()); };
        let borrow = unsafe { native_application_abi::fields::CallbackBorrow::from_source(self as *const Self as usize, &source) };
        self.on_span_added_in_borrow(text, what, range, &borrow)
    }
    fn on_span_added_in_borrow(&self, text: &dyn Spannable, what: &Span, range: TextRange,
        borrow: &native_application_abi::fields::CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        let Some(editor) = live_editor(&self.editor)? else { return Ok(()); };
        editor.with_callback_read(self as *const Self as usize, borrow,
            |read| self.added_in_read(text, what, range, read))
    }
    fn on_span_removed(&self, text: &dyn Spannable, what: &Span, range: TextRange) -> Result<(), CallbackFailure> {
        let Some(source) = self.source_root()? else { return Ok(()); };
        let borrow = unsafe { native_application_abi::fields::CallbackBorrow::from_source(self as *const Self as usize, &source) };
        self.on_span_removed_in_borrow(text, what, range, &borrow)
    }
    fn on_span_removed_in_borrow(&self, text: &dyn Spannable, what: &Span, range: TextRange,
        borrow: &native_application_abi::fields::CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        let Some(editor) = live_editor(&self.editor)? else { return Ok(()); };
        editor.with_callback_read(self as *const Self as usize, borrow,
            |read| self.removed_in_read(text, what, range, read))
    }
    fn on_span_changed(&self, text: &dyn Spannable, what: &Span, change: SpanChange) -> Result<(), CallbackFailure> {
        let Some(source) = self.source_root()? else { return Ok(()); };
        let borrow = unsafe { native_application_abi::fields::CallbackBorrow::from_source(self as *const Self as usize, &source) };
        self.on_span_changed_in_borrow(text, what, change, &borrow)
    }
    fn on_span_changed_in_borrow(&self, text: &dyn Spannable, what: &Span, change: SpanChange,
        borrow: &native_application_abi::fields::CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        let Some(editor) = live_editor(&self.editor)? else { return Ok(()); };
        editor.with_callback_read(self as *const Self as usize, borrow,
            |read| self.changed_in_read(text, what, change, read))
    }
}

#[derive(Default)]
struct UndoFields { user_edit: bool, composition: bool, expanding: bool, previous_same_batch: bool }
pub(super) struct UndoInputFilter { editor: Weak<Editor>, fields: Mutex<UndoFields> }
impl UndoInputFilter {
    pub fn new(editor: &Arc<Editor>) -> Arc<Self> {
        Arc::new(Self { editor: Arc::downgrade(editor), fields: Mutex::new(UndoFields::default()) })
    }

    pub(super) fn begin_batch_edit(&self) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).user_edit = true;
    }

    pub(super) fn end_batch_edit(&self) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.user_edit = false;
        fields.previous_same_batch = false;
    }

    pub(super) fn save_instance_state(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        let values = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            [fields.user_edit, fields.composition, fields.expanding, fields.previous_same_batch]
        };
        for value in values {
            native_binder_death::proxy::write_int(parcel, i32::from(value))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        }
        Ok(())
    }

    pub(super) fn restore_instance_state(&self, parcel: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        let flag = || parcel.read::<i32>().map(|value| value != 0)
            .map_err(|status| native_binder_failure_sdk::status_to_callback_failure(status.into()));
        let saved = UndoFields {
            user_edit: flag()?,
            composition: flag()?,
            expanding: flag()?,
            previous_same_batch: flag()?,
        };
        *self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = saved;
        Ok(())
    }
}
impl InputFilter for UndoInputFilter {
    fn source_root(&self) -> Result<Option<native_application_abi::fields::CallbackSource>, CallbackFailure> {
        let Some(editor) = live_editor(&self.editor)? else { return Ok(None); };
        let (_, source) = editor.independent_callback_source()?;
        Ok(Some(super::editor_callback_source(editor, source)))
    }

    fn filter(&self, source: &dyn Text, from: TextRange, dest: &dyn Spanned, to: TextRange)
        -> Result<Option<TextLease>, CallbackFailure> {
        let Some(accepted) = self.source_root()? else { return Ok(None); };
        let borrow = unsafe { native_application_abi::fields::CallbackBorrow::from_source(self as *const Self as usize, &accepted) };
        self.filter_in_borrow(source, from, dest, to, &borrow)
    }
    fn filter_in_borrow(&self, source: &dyn Text, from: TextRange, dest: &dyn Spanned, to: TextRange,
        borrow: &native_application_abi::fields::CallbackBorrow<'_>) -> Result<Option<TextLease>, CallbackFailure> {
        let Some(editor) = live_editor(&self.editor)? else { return Ok(None); };
        editor.with_callback_read(self as *const Self as usize, borrow,
            |read| self.filter_in_read(source, from, dest, to, read))
    }
}
impl UndoInputFilter {
    fn filter_in_read(&self, source: &dyn Text, from: TextRange, dest: &dyn Spanned, to: TextRange, _read: &crate::native_view::ViewReadLoan<'_>)
        -> Result<Option<TextLease>, CallbackFailure> {
        let editor = self.editor.upgrade().ok_or_else(|| boundary("same UndoInputFilter receiver required"))?;
        if !editor.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).allow_undo { return Ok(None); }
        if editor.undo_manager.is_in_undo() { return Ok(None); }
        // canUndoEdit short-circuit order and real virtual lengths precede the
        // no-op test; a constructor never invents an undo operation for it.
        let valid = |text: &dyn Text, range: TextRange| -> Result<bool, CallbackFailure> {
            Ok(range.start >= 0 && range.start <= range.end && range.end <= text.len()?)
        };
        if !valid(source, from)? || !valid(dest.as_text(), to)? { return Ok(None); }
        if from.start == from.end && to.start == to.end { return Ok(None); }
        let composition = if let Some(spannable) = source.spannable() {
            let start = crate::native_input_method_manager::get_composing_span_start(Some(spannable))?;
            let end = crate::native_input_method_manager::get_composing_span_end(Some(spannable))?;
            start < end
        } else { false };
        let (user_edit, previous_same_batch, separate) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let had_composition = fields.composition;
            let was_expanding = fields.expanding;
            fields.composition = composition;
            if from.end.wrapping_sub(from.start) != to.end.wrapping_sub(to.start) {
                fields.expanding = from.end.wrapping_sub(from.start) > to.end.wrapping_sub(to.start);
            }
            (fields.user_edit, fields.previous_same_batch, had_composition && was_expanding != fields.expanding)
        };
        let current = editor.host()?.text()?;
        let from_watcher = current.text().editable().is_some_and(|buffer| buffer.text_watcher_depth() > 0);
        let new_text = copy_units(source, from)?;
        let old_text = copy_units(dest.as_text(), to)?;
        let old_cursor = crate::native_spannable::selection::get_selection_start(Some(current.text()))?;
        if composition && old_text == new_text { return Ok(None); }
        let next = EditOperation::new(&editor, old_text, new_text, to.start, old_cursor, composition);
        let manager = &editor.undo_manager;
        let owner = editor.current_undo_owner();
        manager.begin_update()?;
        if let Some(previous) = manager.last_operation_unique::<EditOperation>(&owner)? {
            let previous = previous.as_any().downcast_ref::<EditOperation>()
                .expect("same EditOperation class");
            if previous_same_batch || from_watcher {
                previous.force_merge(&next)?;
            } else if !user_edit || separate || !previous.merge_with(&next) {
                manager.commit_state(&owner)?;
                manager.add_operation(&owner, next)?;
            }
        } else {
            manager.add_operation(&owner, next)?;
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).previous_same_batch = user_edit;
        manager.end_update()?;
        Ok(None)
    }
}
impl Editor {
    /// Installs the current key listener, then the same lazy SpanController,
    /// over the original full text range with inclusive-inclusive flags. Stored
    /// spans retain those objects; their weak Editor edge uses existing sources.
    pub fn add_span_watchers(self: &Arc<Self>, text: &dyn Spannable) -> Result<(), CallbackFailure> {
        let end = text.len()?;
        if let Some(listener) = self.key_listener() { text.set_span(listener.span(), TextRange { start: 0, end }, 0x12)?; }
        let controller = self.span_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(|| SpanController::new(self)).clone();
        text.set_span(Span::new(controller), TextRange { start: 0, end }, 0x12)
    }
    pub(super) fn send_update_selection(&self) -> Result<(), CallbackFailure> {
        {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.pending_restart || fields.input_method_state.as_ref()
                .is_none_or(|state| state.batch_edit_nesting > 0) { return Ok(()); }
        }
        let host = self.host()?;
        let view = host.view();
        let context = view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // This callback already runs on the same TextView owner. The View
        // reference retains its constructor and hierarchy through IMM reentry.
        let Some(imm) = context.input_method_manager()? else { return Ok(()); };
        let root = view.reference()?;
        let text = host.text()?;
        let text = text.text();
        let selection = [crate::native_spannable::selection::get_selection_start(Some(text))?,
            crate::native_spannable::selection::get_selection_end(Some(text))?];
        let candidates = match text.spannable() {
            Some(text) => [crate::native_input_method_manager::get_composing_span_start(Some(text))?,
                crate::native_input_method_manager::get_composing_span_end(Some(text))?],
            None => [-1; 2],
        };
        unsafe { crate::native_input_method_manager::InputMethodManager::from_reference(&imm)
            .update_selection(&root, selection, candidates) }
    }
}

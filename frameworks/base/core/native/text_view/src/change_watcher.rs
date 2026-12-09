// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original buffer owns ChangeWatcher; its private View backedge is weak.
//! Escaping span/callback leases hold a live View. After that owner ends, this
//! private notification is retired; keeping text alone does not keep UI alive.
use super::{TextView, unpaired};
use crate::native_accessibility_manager::event::{AccessibilityEvent, VIEW_TEXT_CHANGED};
use native_handler_runtime::CallbackFailure;
use native_application_abi::fields::CallbackBorrow;
use crate::native_spannable::{PlainText, Span, SpanChange, SpanObject, SpanWatcher, Spannable, SpannableStringBuilder, Text, TextChange, TextLease, TextRange, TextRef, TextWatcher, Editable};
use crate::native_view::ViewObject;
use std::{any::Any, sync::{Arc, Mutex, Weak}};

pub(super) struct ChangeWatcher {
    view: Weak<TextView>,
    // Immutable snapshot of the previously displayed text, until its event is sent.
    before_text: Mutex<Option<TextRef>>,
}
impl ChangeWatcher {
    pub fn new(view: Weak<TextView>) -> Arc<Self> {
        Arc::new(Self { view, before_text: Mutex::new(None) })
    }
}
impl ChangeWatcher {
    fn in_borrow(&self, borrow: &native_application_abi::fields::CallbackBorrow<'_>,
        body: impl FnOnce(&TextView, &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let Some(view) = self.view.upgrade() else { return Ok(()); };
        // SAFETY: the original span callback runs on this View's owner, with
        // this exact watcher entry and its signed receiver held by the borrow.
        let read = unsafe { view.view.read_in_callback(self as *const Self as usize, borrow) }?;
        body(&view, &read.loan())
    }

    fn with_source(&self, body: impl FnOnce(&CallbackBorrow<'_>) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let Some(source) = self.source_root()? else { return Ok(()); };
        let borrow = unsafe { CallbackBorrow::from_source(self as *const Self as usize, &source) };
        body(&borrow)
    }
}

fn callback_text(view: &TextView, argument: &dyn Text) -> Result<TextLease, CallbackFailure> {
    if let Some(builder) = argument.as_any().downcast_ref::<SpannableStringBuilder>() {
        return Ok(builder.rooted_receiver());
    }
    let current = view.text()?;
    if current.text().object_identity() == argument.object_identity() {
        return Ok(current);
    }
    Err(unpaired("ChangeWatcher original replaced foreign Editable argument"))
}
impl SpanObject for ChangeWatcher {
    fn as_any(&self) -> &dyn Any { self }
    fn text_watcher(&self) -> Option<&dyn TextWatcher> { Some(self) }
    fn span_watcher(&self) -> Option<&dyn SpanWatcher> { Some(self) }
    fn source_root(&self) -> Result<Option<native_application_abi::fields::CallbackSource>, CallbackFailure> {
        let Some(view) = self.view.upgrade() else { return Ok(None); };
        view.view.reference().map(|source| Some(source.callback_source()))
    }

}
impl SpanWatcher for ChangeWatcher {
    fn on_span_added(&self, text: &dyn Spannable, what: &Span, range: TextRange) -> Result<(), CallbackFailure> {
        let Some(source) = self.source_root()? else { return Ok(()); };
        let borrow = unsafe { native_application_abi::fields::CallbackBorrow::from_source(self as *const Self as usize, &source) };
        self.on_span_added_in_borrow(text, what, range, &borrow)
    }
    fn on_span_removed(&self, text: &dyn Spannable, what: &Span, range: TextRange) -> Result<(), CallbackFailure> {
        let Some(source) = self.source_root()? else { return Ok(()); };
        let borrow = unsafe { native_application_abi::fields::CallbackBorrow::from_source(self as *const Self as usize, &source) };
        self.on_span_removed_in_borrow(text, what, range, &borrow)
    }
    fn on_span_changed(&self, text: &dyn Spannable, what: &Span, change: SpanChange) -> Result<(), CallbackFailure> {
        let Some(source) = self.source_root()? else { return Ok(()); };
        let borrow = unsafe { native_application_abi::fields::CallbackBorrow::from_source(self as *const Self as usize, &source) };
        self.on_span_changed_in_borrow(text, what, change, &borrow)
    }
    fn on_span_added_in_borrow(&self, text: &dyn Spannable, what: &Span, range: TextRange,
        borrow: &native_application_abi::fields::CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        self.in_borrow(borrow, |view, read| unsafe { view.span_change(text, what,
            SpanChange { old: TextRange { start: -1, end: -1 }, new: range }, read) })
    }
    fn on_span_removed_in_borrow(&self, text: &dyn Spannable, what: &Span, range: TextRange,
        borrow: &native_application_abi::fields::CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        self.in_borrow(borrow, |view, read| unsafe { view.span_change(text, what,
            SpanChange { old: range, new: TextRange { start: -1, end: -1 } }, read) })
    }
    fn on_span_changed_in_borrow(&self, text: &dyn Spannable, what: &Span, change: SpanChange,
        borrow: &native_application_abi::fields::CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        self.in_borrow(borrow, |view, read| unsafe { view.span_change(text, what, change, read) })
    }
}

impl TextWatcher for ChangeWatcher {
    fn before_text_changed(&self, text: &dyn Text, change: TextChange) -> Result<(), CallbackFailure> {
        self.with_source(|borrow| self.before_text_changed_in_borrow(text, change, borrow))
    }
    fn on_text_changed(&self, text: &dyn Text, change: TextChange) -> Result<(), CallbackFailure> {
        self.with_source(|borrow| self.on_text_changed_in_borrow(text, change, borrow))
    }
    fn after_text_changed(&self, text: &dyn Editable) -> Result<(), CallbackFailure> {
        self.with_source(|borrow| self.after_text_changed_in_borrow(text, borrow))
    }

    fn before_text_changed_in_borrow(&self, text: &dyn Text, change: TextChange,
        borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        self.in_borrow(borrow, |view, read| unsafe {
            let context = view.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if context.accessibility_enabled()? {
                let displayed = view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).transformed.clone();
                if let Some(displayed) = displayed {
                    let snapshot = PlainText::from_owned(displayed.text().to_utf16()?);
                    let retired = self.before_text.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .replace(snapshot);
                    drop(retired);
                }
            }
            let argument = callback_text(view, text)?;
            view.send_before_text_changed(&argument.resident(), read, change)
        })
    }

    fn on_text_changed_in_borrow(&self, text: &dyn Text, change: TextChange,
        borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        self.in_borrow(borrow, |view, read| unsafe {
            let argument = callback_text(view, text)?;
            view.handle_live_text_changed(&argument, change, read)?;
            let context = view.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if context.accessibility_enabled()? && (view.view.is_focused()
                || (view.view.is_selected() && view.view.is_shown()?)) {
                let mut event = AccessibilityEvent::new(VIEW_TEXT_CHANGED);
                event.record.from_index = change.start;
                event.record.removed_count = change.before;
                event.record.added_count = change.after;
                event.record.before_text = self.before_text.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                view.view.send_accessibility_event_unchecked(event)?;
                let retired = self.before_text.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                drop(retired);
            }
            Ok(())
        })
    }

    fn after_text_changed_in_borrow(&self, text: &dyn Editable,
        borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        self.in_borrow(borrow, |view, _| unsafe {
            let buffer = text.as_spannable();
            let argument = callback_text(view, buffer.as_text())?;
            view.send_after_text_changed(&argument)?;
            if crate::native_text_method::meta_key::get_meta_state(Some(buffer.as_text()),
                crate::native_text_method::meta_key::SELECTING)? != 0 {
                crate::native_text_method::meta_key::stop_selecting(Some(buffer))?;
            }
            Ok(())
        })
    }
}
impl TextView {
    unsafe fn handle_live_text_changed(&self, argument: &TextLease, change: TextChange,
        read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let editor = self.editor();
        if editor.as_ref().is_none_or(|editor| !editor.in_ime_batch()) {
            self.update_after_live_edit(read)?;
        }
        if let Some(editor) = editor {
            editor.note_text_changed(change);
        }
        self.send_on_text_changed(argument, change)?;
        self.dispatch_declared_text_changed(argument, change)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hide_hint = false;
        Ok(())
    }

    pub(super) unsafe fn update_after_live_edit(&self, read: &crate::native_view::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        self.view.invalidate()?;
        let current = self.text()?;
        let cursor = crate::native_spannable::selection::get_selection_start(Some(current.text()))?;
        if cursor >= 0 || self.read_fields(|fields| fields.gravity & 0x70 == 0x50) {
            self.register_for_pre_draw(read)?;
        }
        self.check_for_resize(read)?;
        if cursor >= 0 {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).highlight_path_bogus = true;
            if let Some(editor) = self.editor() { editor.make_blink(read)?; }
            self.bring_point_into_view(cursor, read)?;
        }
        Ok(())
    }

    pub(super) unsafe fn span_change(&self, text: &dyn Spannable, what: &Span, change: SpanChange, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let selection_end = what.same_object(&crate::native_spannable::selection::end_marker());
        let selection_start = what.same_object(&crate::native_spannable::selection::start_marker());
        if selection_end && (change.old.start >= 0 || change.new.start >= 0) {
            self.invalidate_cursor_range(crate::native_spannable::selection::get_selection_start(Some(text.as_spanned().as_text()))?,
                change.old.start, change.new.start, read)?;
            self.check_for_resize(read)?;
            self.register_for_pre_draw(read)?;
            if let Some(editor) = self.editor() { editor.make_blink(read)?; }
        }
        if selection_start && (change.old.start >= 0 || change.new.start >= 0) {
            self.invalidate_cursor_range(crate::native_spannable::selection::get_selection_end(Some(text.as_spanned().as_text()))?,
                change.old.start, change.new.start, read)?;
        }
        if selection_start || selection_end {
            // The real gesture-preview fields are initially null; no preview
            // object is allocated or cleared by this constructor path.
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).highlight_path_bogus = true;
            if let Some(editor) = self.editor().filter(|_| !self.view.is_focused()) { editor.set_selection_moved(true); }
            if text.span_flags(what)? & 0x200 == 0 {
                let _start = if selection_start && change.new.start >= 0 { change.new.start }
                    else { crate::native_spannable::selection::get_selection_start(Some(text.as_spanned().as_text()))? };
                let _end = if selection_end && change.new.start >= 0 { change.new.start }
                    else { crate::native_spannable::selection::get_selection_end(Some(text.as_spanned().as_text()))? };
                if let Some(editor) = self.editor() {
                    editor.refresh_text_action_mode()?;
                    if !editor.has_selection()? && !editor.has_action_mode() && self.view.has_transient_state() {
                        self.view.set_has_transient_state(false)?;
                    }
                }
                ViewObject::send_accessibility_event(self, 8192)?;
            }
        }
        if what.object().update_appearance() || what.object().paragraph_style()
            || what.object().character_style().is_some() {
            if self.editor().map_or(false, |editor| editor.has_input_method_state()) {
                return Err(unpaired("TextView actual InputMethodState batch-edit span state"));
            }
            self.view.invalidate()?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).highlight_path_bogus = true;
            self.check_for_resize(read)?;
            if let Some(editor) = self.editor() {
                editor.invalidate_text_display_list()?;
                editor.invalidate_handles_and_action_mode()?;
            }
        }
        if crate::native_text_method::meta_key::is_selecting_meta_tracker(what) {
            if let Some(editor) = self.editor() { editor.note_selection_mode_changed(); }
        }
        Ok(())
    }
    unsafe fn invalidate_cursor_range(&self, a: i32, b: i32, c: i32, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if a < 0 && b < 0 && c < 0 { return Ok(()); }
        self.invalidate_text_cursor_lines(a.min(b).min(c), a.max(b).max(c), read)
    }
    pub(super) unsafe fn check_for_resize(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).layout.is_none() { return Ok(()); }
        let params = self.view.layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let size = match params {
            crate::native_view::ViewLayoutParamsReference::Group(params) => params.base().size(),
            crate::native_view::ViewLayoutParamsReference::Window(params) => { let attrs = params.attributes();
                (attrs.width.load(std::sync::atomic::Ordering::Relaxed), attrs.height.load(std::sync::atomic::Ordering::Relaxed)) }
        };
        let mut changed = false;
        if size.0 == -2 { changed = true; self.view.invalidate()?; }
        let measured = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).desired_height_at_measure;
        if size.1 == -2 || (size.1 == -1 && measured >= 0) {
            let desired = self.desired_height(read)?;
            let bounds = self.view.bounds();
            if desired != if size.1 == -2 { bounds[3].wrapping_sub(bounds[1]) } else { measured } { changed = true; }
        }
        if changed { self.view.request_layout()?; }
        Ok(())
    }
}

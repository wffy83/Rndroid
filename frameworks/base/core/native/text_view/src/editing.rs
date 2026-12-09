// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Editor member, factories and the real Editable branch of TextView.
//! All reverse/source edges use the same View's existing field graph.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{TextView, unpaired, filters::FilterArray};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{Span, SpanKind, TextChange, TextLease, TextRange};
use crate::native_view::ViewObject;
use std::sync::Arc;

impl TextView {
    pub(crate) unsafe fn set_raw_input_type(
        &self,
        input_type: i32,
        read: &crate::native_view::ViewReadLoan<'_>,
    ) -> Result<(), CallbackFailure> {
        if input_type != 0 || self.editor().is_some() {
            let editor = unsafe { self.create_editor_if_needed(read)? };
            editor.set_raw_input_type(input_type);
        }
        Ok(())
    }

    pub(crate) unsafe fn set_ime_options(
        &self,
        options: i32,
        read: &crate::native_view::ViewReadLoan<'_>,
    ) -> Result<(), CallbackFailure> {
        let editor = unsafe { self.create_editor_if_needed(read)? };
        editor.content_type().lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .ime_options = options;
        Ok(())
    }

    /// Original public setInputType for non-password text and TYPE_NULL.
    /// KeyListener assignment precedes Editable conversion.
    pub(super) unsafe fn set_input_type_public(&self,value:i32,read:&crate::native_view::ViewReadLoan<'_>)->Result<(),CallbackFailure>{
        let is_text = value & 0xf == 1;
        let is_password = matches!(value & 0xfff, 0x81 | 0x91 | 0xe1);
        if value != 0 && (!is_text || is_password) {
            return Err(unpaired("TextView public other input class/password transformation"));
        }
        let previous_type=self.editor().map_or(0,|editor|editor.input_type());
        let previous_listener=self.key_listener();
        self.set_input_type_direct(value,read)?;
        let listener=self.key_listener();
        let changed=match(&previous_listener,&listener){(Some(a),Some(b))=>
            !std::ptr::eq(Arc::as_ptr(a).cast::<()>(),Arc::as_ptr(b).cast::<()>()),(None,None)=>false,_=>true};
        if changed{
            let text = self.read_fields(|fields|fields.text.clone());
            if listener.is_some()&&text.text().editable().is_none(){
                self.set_captured_text_value(&text, read)?;
            }
            // setText and its callbacks may have replaced the current field.
            let text = self.read_fields(|fields|fields.text.clone());
            if let Some(editable)=text.text().editable(){
                let filters=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).filters.clone();
                self.set_editable_filters(editable,filters,read)?;
            }
        }
        if matches!(previous_type&0xfff,0x81|0xe1|0x12|0x91){
            return Err(unpaired("TextView previous password typeface/transformation cleanup"));
        }
        let single_line=value&(0xf|0x20000)!=(1|0x20000);
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).single_line!=single_line{
            self.apply_single_line(single_line,true,true,true,read)?;
        }
        if !self.suggestions_enabled(){
            let text = self.read_fields(|fields|fields.text.clone());
            (|| {
                let input=super::filters::TextInput::Borrowed(text.clone());
                let text=self.remove_suggestion_spans(&input)?;
                self.replace_field(|fields| std::mem::replace(&mut fields.text, text.resident()));
                Ok(())
            })()?;
        }
        let context=self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(reference)=context.input_method_manager()?{
            crate::native_input_method_manager::InputMethodManager::from_reference(&reference)
                .restart_input(Some(&read.rooted()?))?;
        }
        Ok(())
    }
    pub(super) unsafe fn set_editor_action_listener(&self, listener: Option<&super::listener_abi::EditorActionInput>, read: &crate::native_view::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        crate::native_view::object_owner::check_ui_owner(&self.view)?;
        let content = self.create_editor_if_needed(read)?.content_type();
        let listener = listener.map(|listener| super::watchers::bind_listener(&self.view, listener)).transpose()?;
        let old = {
            let mut content = content.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut content.on_editor_action_listener, listener)
        };
        drop(old);
        Ok(())
    }
    pub(super) fn has_text_watchers(&self) -> bool {
        self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map_or(false, |list| list.size() != 0)
    }
    pub(super) unsafe fn send_before_text_changed(&self, text: &crate::native_spannable::TextRef,
        read: &crate::native_view::ViewReadLoan<'_>,
        change: TextChange) -> Result<(), CallbackFailure> {
        self.dispatch_before_text_watchers(text, change)?;
        // Each helper reads CURRENT mText after the callbacks and after the
        // preceding removal. The previous argument is only the watcher input.
        self.remove_intersecting_nonadjacent_spans(change.start, change.start.wrapping_add(change.before),
            SpanKind::of::<crate::native_spell_check_span::SpellCheckSpan>(), read)?;
        self.remove_intersecting_nonadjacent_spans(change.start, change.start.wrapping_add(change.before),
            SpanKind::Suggestion, read)
    }
    pub(super) unsafe fn send_on_text_changed(&self, text: &TextLease, change: TextChange)
        -> Result<(), CallbackFailure> {
        self.dispatch_text_watchers(text, change, 1)?;
        if let Some(editor) = self.editor() { editor.send_on_text_changed(change)?; }
        Ok(())
    }

    pub(super) unsafe fn dispatch_declared_text_changed(&self, text: &TextLease, change: TextChange)
        -> Result<(), CallbackFailure> {
        if let Some(class) = self.view.application_class() {
            let argument = super::sdk::text_argument(text.clone());
            if let Some(result) = class.on_text_changed(&self.view, &argument,
                change.start, change.before, change.after) {
                result?;
            }
        }
        self.parent_methods.on_text_changed(self)
    }
    pub(super) unsafe fn send_after_text_changed(&self, text: &TextLease)
        -> Result<(), CallbackFailure> {
        self.dispatch_text_watchers(text, TextChange { start: 0, before: 0, after: 0 }, 2)?;
        self.notify_listening_managers_after_text_changed()?;
        if let Some(editor) = self.editor() { editor.hide_error_if_unchanged()?; }
        Ok(())
    }
    pub(super) fn editor(&self) -> Option<Arc<crate::native_editor::Editor>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).editor.clone()
    }
    pub(super) fn key_listener(&self) -> Option<Arc<dyn crate::native_text_method::KeyListener>> {
        self.editor().and_then(|editor| editor.key_listener())
    }
    pub(super) unsafe fn create_editor_if_needed(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<Arc<crate::native_editor::Editor>, CallbackFailure> {
        if let Some(editor) = self.editor() { return Ok(editor); }
        let host: Arc<dyn crate::native_editor::EditorHost> = self.self_reference.upgrade()
            .ok_or_else(|| unpaired("same constructing TextView allocation required"))?;
        // The actual assignment is AFTER the complete constructor. Its
        // setFilters prefix therefore still sees the original old mEditor.
        let editor = crate::native_editor::Editor::new(&host, read)?;
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).editor.replace(editor.clone());
        drop(retired);
        Ok(editor)
    }
    /// Reads the same Editor's text-selectable flag, or false without an Editor.
    pub fn is_text_selectable(&self) -> bool { self.editor().map_or(false, |editor| editor.is_text_selectable()) }
    /// Tests actual Editable text, then the original onCheckIsTextEditor and
    /// enabled state in short-circuit order, preserving the virtual call failure.
    pub fn is_text_editable(&self) -> Result<bool, CallbackFailure> {
        let editable = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text.text().editable().is_some();
        Ok(editable && self.on_check_is_text_editor()? && self.view.is_enabled())
    }
    /// Tests the same movement method's arbitrary-selection capability before
    /// the original editable or selectable/Spannable/enabled alternatives.
    pub fn text_can_be_selected(&self) -> Result<bool, CallbackFailure> {
        let movement = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).movement.clone();
        if !movement.map_or(false, |movement| movement.can_select_arbitrarily()) { return Ok(false); }
        if self.is_text_editable()? { return Ok(true); }
        Ok(self.is_text_selectable()
            && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text.text().spannable().is_some()
            && self.view.is_enabled())
    }
    /// Tests the same Editor's input-type suggestion flags; absent Editor is false.
    pub fn suggestions_enabled(&self) -> bool { self.editor().map_or(false, |editor| editor.suggestions_enabled()) }
    pub(super) unsafe fn set_input_type_direct(&self, input_type: i32, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        use crate::native_text_method::{Capitalize, TextKeyListener};
        let listener: Arc<dyn crate::native_text_method::KeyListener> = match input_type & 0xf {
            1 => TextKeyListener::get_instance(input_type & 0x8000 != 0,
                if input_type & 0x1000 != 0 { Capitalize::Characters }
                else if input_type & 0x2000 != 0 { Capitalize::Words }
                else if input_type & 0x4000 != 0 { Capitalize::Sentences }
                else { Capitalize::None }),
            2..=4 => return Err(unpaired("TextView actual Digits/Date/Dialer input-type listener")),
            _ => TextKeyListener::default_instance(),
        };
        let editor = self.create_editor_if_needed(read)?;
        editor.set_raw_input_type(input_type);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).listener_changed = false;
        editor.set_key_listener(Some(listener));
        Ok(())
    }
    pub(super) fn set_editable_filters(&self, editable: &dyn crate::native_spannable::Editable,
        filters: FilterArray, _read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let Some(editor) = self.editor() else { return editable.set_filters(Some(filters)); };
        let key = editor.key_listener().and_then(|listener| listener.input_filter());
        let mut actual = Vec::new();
        actual.try_reserve_exact(filters.len() + 1 + usize::from(key.is_some()))
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        actual.extend(filters.iter().cloned());
        actual.push(Some(editor.undo_filter()));
        if let Some(key) = key { actual.push(Some(key)); }
        editable.set_filters(Some(Arc::from(actual.into_boxed_slice())))
    }
    pub(super) unsafe fn install_span_watchers(&self, text: &TextLease, transformed: &TextLease)
        -> Result<(), CallbackFailure> {
        let end = text.text().len()?;
        let Some(spannable) = text.text().spannable() else { return Ok(()); };
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).allow_transformation_length_change
            && transformed.text().offset_mapping().is_none() { return Ok(()); }
        let watchers = spannable.get_spans_rooted(TextRange { start: 0, end: spannable.len()? },
            Some(SpanKind::of::<super::change_watcher::ChangeWatcher>()), true)?;
        for watcher in &watchers { spannable.remove_span(watcher.span(), 0)?; }
        let watcher = self.change_watcher.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(|| super::change_watcher::ChangeWatcher::new(self.self_reference.clone())).clone();
        spannable.set_span(Span::new(watcher), TextRange { start: 0, end }, 0x12 | (100 << 16))?;
        if let Some(editor) = self.editor() { editor.add_span_watchers(spannable)?; }
        let transformation = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).transformation.clone();
        if let Some(transformation) = transformation {
            let priority = if transformed.text().offset_mapping().is_some() { 200 } else { 0 };
            spannable.set_span(transformation.span().clone(), TextRange { start: 0, end }, 0x12 | (priority << 16))?;
        }
        let movement = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).movement.clone();
        if let Some(movement) = movement {
            movement.initialize(spannable)?;
            if let Some(editor) = self.editor() { editor.set_selection_moved(false); }
        }
        Ok(())
    }
    pub(super) unsafe fn notify_listening_managers_after_text_changed(&self) -> Result<(), CallbackFailure> {
        if self.is_text_editable()? {
            let context = self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(manager) = context.autofill_manager()? {
                if crate::native_autofill_manager::verbose() {
                    native_log_println::println(2, &"TextView".to_utf16_vec(),
                        &"notifyAutoFillManagerAfterTextChanged".to_utf16_vec());
                }
                let result = crate::native_autofill_manager::AutofillManager::from_reference(&manager).notify_value_changed(self);
                result?;
            }
        }
        self.notify_content_capture_text_changed()
    }

    pub(super) unsafe fn notify_content_capture_text_changed(&self) -> Result<(), CallbackFailure> {
        if self.view.is_laid_out() && self.view.is_important_for_content_capture()?
            && self.view.notified_content_capture_appeared() {
            return Err(unpaired("TextView positive content-capture manager/session notification"));
        }
        Ok(())
    }
    pub(super) unsafe fn remove_intersecting_nonadjacent_spans(&self, start: i32, end: i32,
        kind: SpanKind, _read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let text = self.read_fields(|fields| fields.text.clone());
        // Java checks the CURRENT field's type before getSpans or ArrayList.
        let Some(editable) = text.text().editable() else { return Ok(()); };
        let spans = editable.get_spans_rooted(TextRange { start, end }, Some(kind), true)?;
        let to_remove = native_core_oj::native_array_list::ArrayList::new();
        for span in &spans {
            let span_start = editable.span_start(span.span())?;
            let span_end = editable.span_end(span.span())?;
            if span_end == start || span_start == end { continue; }
            // This Framework transport owns the already accepted span,
            // including its supplying image. Its identity is the span.
            let object = crate::native_spannable::sdk::span_reference(span.clone());
            to_remove.add(Some(native_core_oj::native_array_list::Element::new_with_original_identity(
                object,  span.span().identity() as u64)))?;
        }
        // Finish the original collection before the first removeSpan
        // callback; reentry cannot change this array/list or old text.
        for index in 0..to_remove.size() {
            let element = to_remove.get(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let span = crate::native_spannable::sdk::acquire_span(element.as_reference())?;
            editable.remove_span(span.span(), 0)?;
        }
        Ok(())
    }
}
impl crate::native_editor::EditorHost for TextView {
    fn view(&self) -> Arc<crate::native_view::View> { self.view.clone() }
    fn source_root(&self) -> Result<native_application_abi::fields::CallbackSource, CallbackFailure> {
        self.view.reference().map(|view| view.callback_source())
    }


    fn text(&self) -> Result<TextLease, CallbackFailure> { self.text() }
    fn hint(&self) -> Result<Option<TextLease>, CallbackFailure> { self.hint() }
    fn is_single_line(&self) -> bool { self.read_fields(|fields| fields.single_line) }
    fn synchronize_filters(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let filters = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).filters.clone();
        self.set_filters(Some(filters), read)
    }
    fn layout_present(&self) -> bool { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).layout.is_some() }
    fn touch_offset(&self, x: f32, y: f32) -> Result<i32, CallbackFailure> {
        self.view.reference()?.with_read(|read| unsafe { self.touch_offset(x, y, read) })
    }
    fn movement_on_take_focus(&self, direction: i32) -> Result<(), CallbackFailure> {
        let (movement, has_layout) = self.read_fields(|fields| (fields.movement.clone(), fields.layout.is_some()));
        if let Some(movement) = movement {
            let text = self.text()?;
            let buffer = text.text().spannable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            movement.on_take_focus(buffer, direction, has_layout)?;
        }
        Ok(())
    }
    fn update_after_edit(&self) -> Result<(), CallbackFailure> {
        self.view.reference()?.with_read(|read| unsafe { self.update_after_live_edit(read) })
    }
    unsafe fn invalidate_caret(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let text = self.text()?;
        let selection = crate::native_spannable::selection::get_selection_end(Some(text.text()))?;
        self.invalidate_text_cursor_lines(selection, selection, read)
    }
    fn is_text_editable(&self) -> Result<bool, CallbackFailure> { self.is_text_editable() }
    fn text_can_be_selected(&self) -> Result<bool, CallbackFailure> { self.text_can_be_selected() }
    fn suggestions_enabled(&self) -> Result<bool, CallbackFailure> { Ok(self.suggestions_enabled()) }
    fn in_extracted_mode(&self) -> bool { false }
    fn text_locales(&self) -> Result<native_locale_list_client::LocaleList, CallbackFailure> {
        let paint = self.text_paint();
        let paint = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        unsafe { crate::native_graphics_paint::text_locales(paint.paint.as_borrowed_native_handle()) }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn text_locale(&self) -> Result<Option<native_locale_client::LocaleValue>, CallbackFailure> {
        crate::native_view::TextLocaleView::text_locale(self)
    }
    fn highlight_color(&self) -> u32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).highlight_color }
}
impl crate::native_autofill_manager::ValueChangedView for TextView {
    fn original_view(&self) -> Arc<crate::native_view::View> { self.view.clone() }
    fn original_edit_text(&self) -> Result<Option<TextLease>, CallbackFailure> {
        if self.parent_methods.is_edit_text() { self.text().map(Some) } else { Ok(None) }
    }
    unsafe fn set_autofilled(&self, filled: bool, hide: bool) -> Result<(), CallbackFailure> {
        self.view.set_autofilled(self, filled, hide)
    }
}

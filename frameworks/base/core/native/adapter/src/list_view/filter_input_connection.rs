// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! AbsListView.InputConnectionWrapper delegates editing to its original lazy editor.

use super::{text_filter::TYPE_TEXT_FILTER, ListView, Result, ViewReference};
use crate::{
    native_editor_info::EditorInfo,
    native_input_binding::InputConnection,
    native_input_binding::remote_text::{Query, Reply},
    native_input_method_manager::InputMethodManager,
    native_key_event::KeyEvent,
    native_spannable::TextRef,
    native_view::object_owner::check_ui_owner,
};
use native_handler_runtime::Handler;
use std::sync::{Arc, Mutex, PoisonError};

const IME_ACTION_DONE: i32 = 6;

pub(super) struct FilterInputConnection {
    // The escaping connection keeps its original served ListView live. The
    // ListView stores only a weak connection reference to avoid a self-cycle.
    list: ViewReference,
    attributes: Arc<EditorInfo>,
    target: Mutex<Option<Arc<dyn InputConnection>>>,
}

impl ListView {
    pub(super) fn create_filter_input_connection(
        &self,
        attributes: &Arc<EditorInfo>,
    ) -> Result<Option<Arc<dyn InputConnection>>> {
        if !self.is_text_filter_enabled() {
            return Ok(None);
        }
        let existing = self.state().filter_input_connection.upgrade();
        let connection = match existing {
            Some(connection) => connection,
            None => {
                let list = self.base.view().reference()?;
                let mut state = self.state();
                // The original wrapper writes the private editor's attributes
                // to its constructor's EditorInfo even after the list is served again.
                // Keep that object independently of the escaping connection lease.
                let first_attributes = state.filter_connection_attributes
                    .get_or_insert_with(|| attributes.clone()).clone();
                let connection = Arc::new(FilterInputConnection {
                    list,
                    attributes: first_attributes,
                    target: Mutex::new(None),
                });
                state.filter_input_connection = Arc::downgrade(&connection);
                connection
            }
        };
        let mut fields = attributes.fields.lock().unwrap_or_else(PoisonError::into_inner);
        fields.input_type = TYPE_TEXT_FILTER;
        fields.ime_options = IME_ACTION_DONE;
        Ok(Some(connection))
    }
}

impl FilterInputConnection {
    fn existing_target(&self) -> Option<Arc<dyn InputConnection>> {
        self.target.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn target(&self) -> Result<Arc<dyn InputConnection>> {
        check_ui_owner(self.list.view())?;
        if let Some(target) = self.existing_target() {
            return Ok(target);
        }
        let owner = self.list.allocation()?;
        let list = owner.list_view_superclass()
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let editor = unsafe { list.text_filter_editor()? };
        let target = unsafe { editor.allocation()?.on_create_input_connection(&self.attributes)? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        *self.target.lock().unwrap_or_else(PoisonError::into_inner) = Some(target.clone());
        Ok(target)
    }
}

impl InputConnection for FilterInputConnection {
    fn as_any(&self) -> &dyn std::any::Any { self }

    fn handler(&self) -> Result<Option<Handler>> {
        self.target()?.handler()
    }

    fn report_fullscreen_mode(&self, _enabled: bool) -> Result<bool> {
        // The original delegate is the list's BaseInputConnection, whose
        // implementation accepts the report without opening the popup editor.
        Ok(true)
    }

    fn finish_composing_text(&self) -> Result<bool> {
        self.existing_target().map_or(Ok(true), |target| target.finish_composing_text())
    }

    fn set_composing_text(&self, text: Option<&TextRef>, cursor: i32) -> Result<bool> {
        self.target()?.set_composing_text(text, cursor)
    }

    fn set_selection(&self, start: i32, end: i32) -> Result<bool> {
        self.target()?.set_selection(start, end)
    }

    fn set_composing_region(&self, start: i32, end: i32) -> Result<bool> {
        self.target()?.set_composing_region(start, end)
    }

    fn perform_editor_action(&self, action: i32) -> Result<bool> {
        if action != IME_ACTION_DONE {
            return Ok(false);
        }
        check_ui_owner(self.list.view())?;
        let context = self.list.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(manager) = context.input_method_manager()? {
            let manager = InputMethodManager::from_reference(&manager);
            unsafe { manager.hide_soft_input_from_window(self.list.view().get_window_token()?, 0)?; }
        }
        Ok(true)
    }

    fn query_text(&self, query: Query) -> Result<Reply> {
        // Extraction opens the lazy editor and can register a monitor before
        // the IME makes its first edit. Ordinary cursor queries leave it lazy.
        if matches!(query, Query::Extracted { .. }) {
            return self.target()?.query_text(query);
        }
        if let Some(target) = self.existing_target() {
            return target.query_text(query);
        }
        match query {
            Query::CapsMode { .. } => Ok(Reply::CapsMode(0x4000)),
            Query::Surrounding { .. } => Ok(Reply::Surrounding(None)),
            _ => Ok(Reply::Text(Some(crate::native_spannable::PlainText::from_owned(Vec::new()).rooted()))),
        }
    }

    fn commit_text(&self, text: Option<&TextRef>, cursor: i32) -> Result<bool> {
        self.target()?.commit_text(text, cursor)
    }

    fn begin_batch_edit(&self) -> Result<bool> {
        self.target()?.begin_batch_edit()
    }

    fn end_batch_edit(&self) -> Result<bool> {
        self.target()?.end_batch_edit()
    }

    fn send_key_event(&self, event: Option<Arc<KeyEvent>>) -> Result<bool> {
        let context = self.list.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let manager = context.input_method_manager()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // The list's original hierarchy handles this event even while the
        // typing editor has no window and cannot receive dispatched keys.
        unsafe { InputMethodManager::from_reference(&manager).dispatch_key_event_from_input_method(Some(&self.list), event)? };
        Ok(false)
    }

    fn delete_surrounding_text(&self, before: i32, after: i32) -> Result<bool> {
        self.target()?.delete_surrounding_text(before, after)
    }

    fn delete_surrounding_text_in_code_points(&self, before: i32, after: i32) -> Result<bool> {
        self.target()?.delete_surrounding_text_in_code_points(before, after)
    }

    fn close_connection(&self) -> Result<()> {
        self.target()?.close_connection()
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Editor's original extraction and monitored text updates on the served View.

use super::Editor;
use crate::native_editor_info::extracted_text::{ExtractedText, ExtractedTextRequest};
use crate::native_input_method_manager::InputMethodManager;
use crate::native_spannable::{selection, PlainText, SpanKind, TextRange};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, OnceLock, PoisonError};

impl Editor {
    pub(crate) fn get_extracted_text(&self, request: ExtractedTextRequest, monitor: bool)
        -> Result<Arc<ExtractedText>, CallbackFailure> {
        let value = self.extract_text(request, -1, -1, 0)?;
        if monitor {
            if let Some(state) = self.fields.lock().unwrap_or_else(PoisonError::into_inner).input_method_state.as_mut() {
                state.extracted_text_request = Some(request);
            }
            self.hide_cursor_and_span_controllers()?;
            self.stop_text_action_mode()?;
            if let Some(controller) = self.existing_cursor_controller(super::touch::CursorKind::Selection) {
                controller.reset_touch_offsets();
            }
        }
        Ok(value)
    }

    fn extract_text(&self, request: ExtractedTextRequest, mut start: i32, mut end: i32, delta: i32)
        -> Result<Arc<ExtractedText>, CallbackFailure> {
        const EXTRACT_NOTHING: i32 = -2;
        let host = self.host()?;
        let content = host.text()?;
        let content = content.text();
        let (text, partial_start_offset, partial_end_offset) = if start == EXTRACT_NOTHING {
            (PlainText::from_owned(Vec::new()).rooted(), 0, 0)
        } else {
            let length = content.len()?;
            let (partial_start, partial_end) = if start < 0 {
                start = 0;
                end = length;
                (-1, -1)
            } else {
                end = end.wrapping_add(delta);
                if let Some(spanned) = content.spanned() {
                    let spans = spanned.get_spans_rooted(TextRange { start, end }, Some(SpanKind::Parcelable), true)?;
                    for span in spans.iter().rev() {
                        start = start.min(spanned.span_start(span.span())?);
                        end = end.max(spanned.span_end(span.span())?);
                    }
                }
                (start, end.wrapping_sub(delta))
            };
            let range = TextRange { start: start.clamp(0, length), end: end.clamp(0, length) };
            let text = if request.flags & 1 != 0 {
                content.sub_sequence(range)?
            } else {
                let value = unsafe { crate::native_text_utils::substring_borrowed(Some(content), range)? };
                PlainText::from_owned(Arc::unwrap_or_clone(value)).rooted()
            };
            (text, partial_start, partial_end)
        };
        let selecting = crate::native_text_method_meta::get_meta_state(Some(content),
            crate::native_text_method_meta::SELECTING)? != 0;
        Ok(Arc::new(ExtractedText {
            text: Some(text), start_offset: 0, partial_start_offset, partial_end_offset,
            selection_start: selection::get_selection_start(Some(content))?,
            selection_end: selection::get_selection_end(Some(content))?,
            flags: i32::from(host.is_single_line()) | (i32::from(selecting) << 1),
            hint: host.hint()?, identity_hash: OnceLock::new(),
        }))
    }

    pub(super) fn report_extracted_text(&self) -> Result<(), CallbackFailure> {
        const EXTRACT_NOTHING: i32 = -2;
        let (content_changed, request, start, end, delta) = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(state) = fields.input_method_state.as_mut() else { return Ok(()); };
            if !state.content_changed && !state.selection_mode_changed { return Ok(()); }
            let content_changed = std::mem::take(&mut state.content_changed);
            state.selection_mode_changed = false;
            let Some(request) = state.extracted_text_request else { return Ok(()); };
            (content_changed, request, state.changed_start, state.changed_end, state.changed_delta)
        };
        let view = self.host()?.view();
        let context = view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(manager) = context.input_method_manager()? else { return Ok(()); };
        let start = if start < 0 && !content_changed { EXTRACT_NOTHING } else { start };
        let text = self.extract_text(request, start, end, delta)?;
        let reference = view.reference()?;
        unsafe { InputMethodManager::from_reference(&manager).update_extracted_text(&reference, request.token, text)?; }
        if let Some(state) = self.fields.lock().unwrap_or_else(PoisonError::into_inner).input_method_state.as_mut() {
            state.changed_start = -1;
            state.changed_end = -1;
            state.changed_delta = 0;
            state.content_changed = false;
        }
        Ok(())
    }

    pub(super) fn report_extract_while_drawing(&self) -> Result<(), CallbackFailure> {
        let pending = self.fields.lock().unwrap_or_else(PoisonError::into_inner).input_method_state.as_ref()
            .is_some_and(|state| state.batch_edit_nesting == 0 && state.extracted_text_request.is_some()
                && (state.content_changed || state.selection_mode_changed));
        if !pending { return Ok(()); }
        let view = self.host()?.view();
        let context = view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(manager) = context.input_method_manager()? else { return Ok(()); };
        let reference = view.reference()?;
        if unsafe { InputMethodManager::from_reference(&manager).is_active_view(Some(&reference))? } {
            self.report_extracted_text()?;
        }
        Ok(())
    }
}

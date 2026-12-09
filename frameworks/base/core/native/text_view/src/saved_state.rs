// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! Original TextView.SavedState data, Parcel layout and hierarchy save/restore.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
use super::{unpaired, TextView};
use binder::binder_impl::BorrowedParcel;
use crate::native_abs_saved_state::{
    AbsSavedState, SavedState, SavedStateCreator, SavedStateLease, SavedStateObject,
    TextViewSavedStateFields,
};
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use crate::native_parcelable_parcel::ParcelableParcel;
use crate::native_spannable::{selection, PlainText, SpannableStringBuilder, TextRef};
use crate::native_text_utils::parcel::{read_char_sequence, write_char_sequence};
use crate::native_view::BaseSavedState;
use std::{any::Any, sync::{Arc, PoisonError}};

type Result<T> = std::result::Result<T, CallbackFailure>;

struct TextViewSavedState {
    base: BaseSavedState,
    selection: [i32; 2],
    frozen_with_focus: bool,
    text: Option<TextRef>,
    error: Option<TextRef>,
    editor_state: Option<Arc<ParcelableParcel>>,
}

impl TextViewSavedStateFields for TextViewSavedState {
    fn selection(&self) -> [i32; 2] { self.selection }
    fn frozen_with_focus(&self) -> bool { self.frozen_with_focus }
    fn text(&self) -> Option<&TextRef> { self.text.as_ref() }
    fn error(&self) -> Option<&TextRef> { self.error.as_ref() }
    fn editor_state(&self) -> Option<&Arc<ParcelableParcel>> { self.editor_state.as_ref() }
}

impl SavedStateObject for TextViewSavedState {
    fn class_name(&self) -> &'static str { "android.widget.TextView$SavedState" }

    fn describe_contents(&self) -> Result<i32> { Ok(self.base.describe_contents()) }

    fn abs_saved_state(&self) -> Option<&AbsSavedState> { Some(self.base.abs_saved_state()) }

    fn view_base_saved_state(&self) -> Option<&(dyn Any + Send + Sync)> { Some(&self.base) }

    fn text_view_saved_state(&self) -> Option<&dyn TextViewSavedStateFields> { Some(self) }

    fn object_to_string_utf16(&self, identity_hash_code: i32) -> Result<Vec<u16>> {
        let [start, end] = self.selection;
        let mut message: Vec<_> = format!(
            "TextView.SavedState{{{:x} start={start} end={end}", identity_hash_code as u32,
        ).encode_utf16().collect();
        if let Some(text) = &self.text {
            message.extend(" text=".encode_utf16());
            message.extend(text.text().to_utf16()?);
        }
        message.push(u16::from(b'}'));
        Ok(message)
    }

    unsafe fn write_to_parcel(
        &self,
        destination: Option<&mut BorrowedParcel<'_>>,
        flags: i32,
    ) -> Result<()> {
        let destination = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.base.write_to_parcel(Some(destination), flags)?;
        for value in [self.selection[0], self.selection[1], i32::from(self.frozen_with_focus)] {
            proxy::write_int(destination, value).map_err(status_to_callback_failure)?;
        }
        write_char_sequence(self.text.as_ref(), destination, flags)?;
        proxy::write_int(destination, i32::from(self.error.is_some())).map_err(status_to_callback_failure)?;
        if let Some(error) = &self.error {
            write_char_sequence(Some(error), destination, flags)?;
        }
        proxy::write_int(destination, i32::from(self.editor_state.is_some()))
            .map_err(status_to_callback_failure)?;
        if let Some(state) = &self.editor_state {
            state.write_to_parcel(Some(destination), flags)?;
        }
        Ok(())
    }
}

/// Original TextView.SavedState.CREATOR, selected by the containing window's hierarchy reader.
pub fn create_saved_state_from_parcel(
    source: Option<&BorrowedParcel<'_>>,
    creator: &dyn SavedStateCreator,
) -> Result<SavedStateLease> {
    let (base, _super_state) = BaseSavedState::read_fields(source, creator)?;
    let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let selection = [proxy::read_int(source), proxy::read_int(source)];
    let frozen_with_focus = proxy::read_int(source) != 0;
    let text = read_char_sequence(source)?;
    let error = if proxy::read_int(source) != 0 { read_char_sequence(source)? } else { None };
    let editor_state = if proxy::read_int(source) != 0 {
        Some(ParcelableParcel::from_parcel(Some(source))?)
    } else {
        None
    };
    SavedState::new(Arc::new(TextViewSavedState {
        base, selection, frozen_with_focus, text, error, editor_state,
    })).rooted()
}

impl TextView {
    pub(super) unsafe fn save_text_state(&self) -> Result<Option<SavedStateLease>> {
        let parent = self.view.on_save_instance_state_super()?;
        let freezes = self.parent_methods.always_freezes_text()
            || self.fields.lock().unwrap_or_else(PoisonError::into_inner).freezes_text;
        let text = self.text()?;
        let start = selection::get_selection_start(Some(text.text()))?;
        let end = selection::get_selection_end(Some(text.text()))?;
        if !freezes && start < 0 && end < 0 {
            return Ok(parent);
        }
        let base = BaseSavedState::new(parent.as_ref())?;
        let text = if freezes {
            Some(if text.text().spanned().is_some() {
                TextRef::new(SpannableStringBuilder::new(text.text())?)
            } else {
                PlainText::from_owned(text.text().to_utf16()?)
            })
        } else {
            None
        };
        let editor = self.editor();
        let error = editor.as_ref().and_then(|editor| editor.saved_error());
        let editor_state = editor.as_ref().map(|editor| editor.save_instance_state()).transpose()?;
        SavedState::new(Arc::new(TextViewSavedState {
            base, text, error, editor_state, selection: [start, end],
            frozen_with_focus: self.view.is_focused() && start >= 0 && end >= 0,
        })).rooted().map(Some)
    }

    pub(super) unsafe fn restore_text_state(&self, lease: Option<&SavedStateLease>) -> Result<()> {
        let Some((lease, state)) = lease.and_then(|lease| {
            lease.object().text_view_saved_state().map(|state| (lease, state))
        }) else {
            return self.view.on_restore_instance_state_super(self, lease);
        };
        let base = lease.object().abs_saved_state()
            .ok_or_else(|| unpaired("TextView SavedState missing its inherited state"))?;
        let parent = base.super_state().map(SavedState::rooted).transpose()?;
        self.view.on_restore_instance_state_super(self, parent.as_ref())?;
        self.view.reference()?.with_read(|read| {
            if let Some(text) = state.text() {
                self.set_text_value(Some(text.rooted()), read)?;
            }
            let [start, end] = state.selection();
            if start >= 0 && end >= 0 {
                let text = self.text_in_read(read)?;
                if let Some(spannable) = text.text().spannable() {
                    let length = text.text().len()?;
                    if start > length || end > length {
                        let restored = if state.text().is_some() { "(restored) " } else { "" };
                        let mut message: Vec<_> = format!(
                            "Saved cursor position {start}/{end} out of range for {restored}text ",
                        ).encode_utf16().collect();
                        message.extend(text.text().to_utf16()?);
                        native_log_println::println(6, &"TextView".encode_utf16().collect::<Vec<_>>(), &message);
                    } else {
                        selection::set_selection_range(spannable, start, end)?;
                        if state.frozen_with_focus() {
                            self.create_editor_if_needed(read)?.set_frozen_with_focus();
                        }
                    }
                }
            }
            if state.error().is_some() {
                return Err(unpaired("TextView saved error popup and deferred setError"));
            }
            if let Some(editor_state) = state.editor_state() {
                self.create_editor_if_needed(read)?.restore_instance_state(editor_state)?;
            }
            Ok(())
        })
    }
}

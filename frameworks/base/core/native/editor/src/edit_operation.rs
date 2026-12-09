// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/Editor.java
// Copyright (C) 2012 The Android Open Source Project

//! Editor's UTF-16 insert, delete, and replace operations in the shared UndoManager.
use super::{boundary, Editor};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{Editable, PlainText, Text, TextRange};
use crate::native_undo_manager::UndoOperation;
use std::{any::Any, sync::{Arc, Mutex, Weak}};

#[derive(Clone, Copy, Eq, PartialEq)]
enum Kind { Insert, Delete, Replace }

#[derive(Clone)]
struct Edit {
    kind: Kind,
    before: Vec<u16>,
    after: Vec<u16>,
    start: i32,
    old_cursor: i32,
    new_cursor: i32,
    frozen: bool,
    composing: bool,
}

impl Edit {
    fn end(&self, use_new: bool) -> i32 {
        let length = if use_new { self.after.len() } else { self.before.len() };
        self.start.wrapping_add(length as i32)
    }

    fn contains_replacement(&self, next: &Self) -> bool {
        self.start <= next.start && self.end(true) >= next.end(false)
    }

    fn update_composing_text(&mut self, next: &Self) {
        let start = (next.start - self.start) as usize;
        let end = (next.end(false) - self.start) as usize;
        self.after.splice(start..end, next.after.iter().copied());
        self.new_cursor = next.new_cursor;
        self.composing = next.composing;
    }

    fn merge(&mut self, next: &Self) -> bool {
        if self.frozen { return false; }
        match (self.kind, next.kind) {
            (Kind::Insert, Kind::Insert) if self.end(true) == next.start => {
                self.after.extend_from_slice(&next.after);
                self.new_cursor = next.new_cursor;
                self.frozen = next.frozen;
                self.composing = next.composing;
            }
            (Kind::Insert, Kind::Replace) if self.composing && self.contains_replacement(next) => {
                self.update_composing_text(next);
            }
            (Kind::Delete, Kind::Delete) if self.start == next.end(false) => {
                self.start = next.start;
                self.before.splice(0..0, next.before.iter().copied());
                self.new_cursor = next.new_cursor;
                self.composing = next.composing;
            }
            (Kind::Replace, Kind::Insert) if self.end(true) == next.start => {
                self.after.extend_from_slice(&next.after);
                self.new_cursor = next.new_cursor;
            }
            (Kind::Replace, Kind::Delete) if self.composing && self.contains_replacement(next) => {
                self.update_composing_text(next);
                if self.after.is_empty() { self.kind = Kind::Delete; }
            }
            (Kind::Replace, Kind::Replace) if self.composing && self.start == next.start
                && self.after == next.before => {
                self.after.clone_from(&next.after);
                self.new_cursor = next.new_cursor;
                self.composing = next.composing;
            }
            _ => return false,
        }
        true
    }

    fn range(&self, redo: bool) -> TextRange {
        TextRange { start: self.start, end: self.end(!redo) }
    }
}

pub(super) struct EditOperation {
    editor: Weak<Editor>,
    state: Mutex<Edit>,
}

impl EditOperation {
    pub(super) const PARCEL_CLASS_NAME: &'static str = "android.widget.Editor$EditOperation";

    pub(super) fn from_parcel(editor: &Arc<Editor>, parcel: &BorrowedParcel<'_>)
        -> Result<Arc<Self>, CallbackFailure> {
        let read_int = || parcel.read::<i32>().map_err(|status| status_to_callback_failure(status.into()));
        let kind = match read_int()? {
            0 => Kind::Insert,
            1 => Kind::Delete,
            2 => Kind::Replace,
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        let before = proxy::read_string16_original(parcel)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let after = proxy::read_string16_original(parcel)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let edit = Edit {
            kind, before, after,
            start: read_int()?, old_cursor: read_int()?, new_cursor: read_int()?,
            frozen: read_int()? == 1, composing: read_int()? == 1,
        };
        Ok(Arc::new(Self { editor: Arc::downgrade(editor), state: Mutex::new(edit) }))
    }

    pub(super) fn new(editor: &Arc<Editor>, before: Vec<u16>, after: Vec<u16>,
        start: i32, old_cursor: i32, composing: bool) -> Arc<Self> {
        let kind = match (before.is_empty(), after.is_empty()) {
            (true, false) => Kind::Insert,
            (false, true) => Kind::Delete,
            _ => Kind::Replace,
        };
        let new_cursor = start.wrapping_add(after.len() as i32);
        Arc::new(Self { editor: Arc::downgrade(editor), state: Mutex::new(Edit {
            kind, before, after, start, old_cursor, new_cursor, frozen: false, composing,
        }) })
    }

    fn snapshot(&self) -> Edit {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub(super) fn merge_with(&self, next: &Self) -> bool {
        let next = next.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).merge(&next)
    }

    pub(super) fn force_merge(&self, next: &Self) -> Result<(), CallbackFailure> {
        if self.merge_with(next) { return Ok(()); }
        let editor = self.editor.upgrade().ok_or_else(|| boundary("EditOperation owner retired"))?;
        let current = editor.host()?.text()?.text().to_utf16()?;
        let previous = self.snapshot();
        let next = next.snapshot();
        let mut before = current.clone();
        let mut after = current;
        apply_to_copy(&mut before, previous.range(false), &previous.before);
        apply_to_copy(&mut after, next.range(true), &next.after);
        *self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Edit {
            kind: Kind::Replace, before, after, start: 0,
            old_cursor: previous.old_cursor, new_cursor: next.new_cursor,
            frozen: previous.frozen, composing: next.composing,
        };
        Ok(())
    }

    fn apply(&self, redo: bool) -> Result<(), CallbackFailure> {
        let editor = self.editor.upgrade().ok_or_else(|| boundary("EditOperation owner retired"))?;
        let text = editor.host()?.text()?;
        let text = text.text().editable().ok_or_else(|| boundary("EditOperation requires its original Editable"))?;
        let edit = self.snapshot();
        let (replacement, cursor) = if redo { (edit.after.as_slice(), edit.new_cursor) }
            else { (edit.before.as_slice(), edit.old_cursor) };
        modify_text(text, edit.range(redo), replacement, cursor)
    }
}

impl UndoOperation for EditOperation {
    fn as_any(&self) -> &dyn Any { self }
    fn undo(&self) -> Result<(), CallbackFailure> { self.apply(false) }
    fn redo(&self) -> Result<(), CallbackFailure> { self.apply(true) }
    fn parcel_class_name(&self) -> &'static str { Self::PARCEL_CLASS_NAME }

    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        let edit = self.snapshot();
        let kind = match edit.kind { Kind::Insert => 0, Kind::Delete => 1, Kind::Replace => 2 };
        proxy::write_int(parcel, kind).map_err(status_to_callback_failure)?;
        proxy::write_string16(parcel, Some(&edit.before)).map_err(status_to_callback_failure)?;
        proxy::write_string16(parcel, Some(&edit.after)).map_err(status_to_callback_failure)?;
        for value in [edit.start, edit.old_cursor, edit.new_cursor,
            i32::from(edit.frozen), i32::from(edit.composing)] {
            proxy::write_int(parcel, value).map_err(status_to_callback_failure)?;
        }
        Ok(())
    }
}

fn valid_range(length: i32, range: TextRange) -> bool {
    range.start >= 0 && range.start <= range.end && range.end <= length
}

fn apply_to_copy(text: &mut Vec<u16>, range: TextRange, new_text: &[u16]) {
    if valid_range(text.len() as i32, range) {
        text.splice(range.start as usize..range.end as usize, new_text.iter().copied());
    }
}

fn modify_text(text: &dyn Editable, range: TextRange, replacement: &[u16], cursor: i32)
    -> Result<(), CallbackFailure> {
    if valid_range(text.len()?, range) {
        if range.start != range.end {
            let empty = PlainText::from_owned(Vec::new());
            text.replace(range, empty.text(), TextRange { start: 0, end: 0 })?;
        }
        if !replacement.is_empty() {
            let source = PlainText::from_owned(replacement.to_vec());
            text.replace(TextRange { start: range.start, end: range.start }, source.text(),
                TextRange { start: 0, end: replacement.len() as i32 })?;
        }
    }
    if cursor >= 0 && cursor <= text.len()? {
        crate::native_spannable::selection::set_selection_range(text.as_spannable(), cursor, cursor)?;
    }
    Ok(())
}

pub(super) fn copy_units(text: &dyn Text, range: TextRange) -> Result<Vec<u16>, CallbackFailure> {
    let length = (range.end - range.start) as usize;
    let mut units = Vec::new();
    units.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    units.resize(length, 0);
    text.get_chars(range, &mut units, 0)?;
    Ok(units)
}

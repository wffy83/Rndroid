// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/Checkable.java
// Copyright (C) 2007 The Android Open Source Project

//! Checkable dispatch for the built-in text controls and declared APP Views.
use super::{ApplicationClass, View, ViewObject};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

fn declared(receiver: &dyn ViewObject) -> Option<(Arc<View>, Arc<ApplicationClass>)> {
    let view = receiver.inherited_view();
    let class = view.application_class().filter(|class| class.implements_checkable())?;
    Some((view, class))
}

/// Set the checked state on the actual hierarchy owner, reading it only for a Checkable.
/// # Safety
/// The caller retains the receiver and its APP declaration on their Looper.
pub(crate) unsafe fn set(receiver: &dyn ViewObject, checked: impl Fn() -> Result<bool, CallbackFailure>) -> Result<bool, CallbackFailure> {
    if let Some(text) = receiver.text_view_superclass() {
        return unsafe { text.text_view_owner().set_checked_if_checkable_with(checked) };
    }
    match declared(receiver).and_then(|(view, class)| unsafe { class.set_checked(&view, checked) }) {
        Some(result) => result.map(|()| true),
        None => Ok(false),
    }
}

pub(super) unsafe fn get(receiver: &dyn ViewObject) -> Result<Option<bool>, CallbackFailure> {
    if let Some(text) = receiver.text_view_superclass() {
        return unsafe { text.text_view_owner().checked_state() };
    }
    declared(receiver).and_then(|(view, class)| unsafe { class.query_checked(&view) }).transpose()
}

pub(super) unsafe fn toggle(receiver: &dyn ViewObject) -> Result<bool, CallbackFailure> {
    if let Some(text) = receiver.text_view_superclass() {
        return unsafe { text.text_view_owner().toggle_if_checkable() };
    }
    match declared(receiver).and_then(|(view, class)| unsafe { class.toggle_checked(&view) }) {
        Some(result) => result.map(|()| true),
        None => Ok(false),
    }
}

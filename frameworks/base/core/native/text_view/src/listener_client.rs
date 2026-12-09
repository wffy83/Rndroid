// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! Safe TextView callback declarations on the receiving View's Looper.
use super::{listener_abi::{EditorActionInput, TextWatcherInput}, TextView, check};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_key_event_client::BorrowedKeyEvent;
use native_spannable_client::CharSequence;
use native_view_client::View;
use std::{ffi::c_void, panic::{catch_unwind, AssertUnwindSafe}, rc::Rc};

/// Original TextWatcher callbacks in order, over the actual text objects.
pub trait TextWatchAction: 'static {
    /// Receives the original text prior to replacement.
    fn before_text_changed(&self, _text: &CharSequence, _start: i32, _count: i32, _after: i32)
        -> Result<(), CallbackFailure> { Ok(()) }

    /// Receives the changed text with the original modified range.
    fn on_text_changed(&self, _text: &CharSequence, _start: i32, _before: i32, _count: i32)
        -> Result<(), CallbackFailure> { Ok(()) }

    /// Receives the original Editable after the text change.
    fn after_text_changed(&self, _text: &CharSequence) -> Result<(), CallbackFailure> { Ok(()) }
}

/// Owns a TextWatcher from its registering Looper. Listener identity is its
/// original allocation, as with inherited Object.equals.
#[derive(Clone)]
pub struct TextWatcher(TextWatcherInput);

impl TextWatcher {
    /// Pairs the same local listener allocation with its original callbacks.
    pub fn new<T: TextWatchAction>(listener: Rc<T>) -> Self {
        Self(TextWatcherInput {
            instance: local_reference(listener),
            before: before_text_changed::<T>,
            changed: on_text_changed::<T>,
            after: after_text_changed::<T>,
        })
    }
}

/// Original TextView.OnEditorActionListener on the TextView's Looper.
pub trait EditorAction: 'static {
    /// Returns the original handled flag. Keyboard actions include the original KeyEvent.
    fn on_editor_action(&self, view: &View<'_>, action: i32, event: Option<BorrowedKeyEvent<'_>>)
        -> Result<bool, CallbackFailure>;
}

/// Owns one original editor-action listener from its registering Looper.
#[derive(Clone)]
pub struct EditorActionListener(EditorActionInput);

impl EditorActionListener {
    /// Pairs the original instance with its action method.
    pub fn new<T: EditorAction>(listener: Rc<T>) -> Self {
        Self(EditorActionInput { instance: local_reference(listener), invoke: on_editor_action::<T> })
    }
}

extern "C" {
    fn native_text_view_sdk_change_text_watcher(view: &Reference, value: *const TextWatcherInput,
        add: bool) -> *mut c_void;
    fn native_text_view_sdk_set_editor_action(view: &Reference, listener: *const EditorActionInput)
        -> *mut c_void;
}

impl TextView {
    /// Appends a listener to the original TextView's live notification order.
    pub fn add_text_changed_listener(view: &View<'_>, value: Option<&TextWatcher>)
        -> Result<(), CallbackFailure> {
        change_watcher(view, value, true)
    }

    /// Removes the first occurrence of the original listener.
    pub fn remove_text_changed_listener(view: &View<'_>, value: Option<&TextWatcher>)
        -> Result<(), CallbackFailure> {
        change_watcher(view, value, false)
    }

    /// Sets the original nullable editor-action listener.
    pub fn set_editor_action_listener(view: &View<'_>, listener: Option<&EditorActionListener>)
        -> Result<(), CallbackFailure> {
        let listener = listener.map_or(std::ptr::null(), |listener| &listener.0);
        unsafe { check(native_text_view_sdk_set_editor_action(view.as_reference(), listener)) }
    }
}

fn change_watcher(view: &View<'_>, value: Option<&TextWatcher>, add: bool)
    -> Result<(), CallbackFailure> {
    let value = value.map_or(std::ptr::null(), |value| &value.0);
    unsafe { check(native_text_view_sdk_change_text_watcher(view.as_reference(), value, add)) }
}

fn local_reference<T: 'static>(value: Rc<T>) -> Reference {
    // API: M:android.widget.TextView#addTextChangedListener(android.text.TextWatcher), M:android.widget.TextView#setOnEditorActionListener(android.widget.TextView.OnEditorActionListener)
    unsafe extern "C" fn retain<T>(data: *const c_void) {
        unsafe { Rc::increment_strong_count(data.cast::<T>()) };
    }
    // API: M:android.widget.TextView#addTextChangedListener(android.text.TextWatcher), M:android.widget.TextView#setOnEditorActionListener(android.widget.TextView.OnEditorActionListener)
    unsafe extern "C" fn release<T>(data: *const c_void) {
        drop(unsafe { Rc::from_raw(data.cast::<T>()) });
    }
    unsafe { Reference::from_raw_parts(Rc::into_raw(value).cast(), retain::<T>, release::<T>) }
}

fn invoke(call: impl FnOnce() -> Result<(), CallbackFailure>) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(call))
        .unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("TextView listener panicked"))))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.text.TextWatcher#beforeTextChanged(CharSequence,int,int,int)
unsafe extern "C" fn before_text_changed<T: TextWatchAction>(data: *const c_void,
    text: &Reference, start: i32, count: i32, after: i32) -> *mut c_void {
    invoke(|| {
        let listener = unsafe { &*data.cast::<T>() };
        let text = unsafe { CharSequence::from_reference(text.clone()) };
        listener.before_text_changed(&text, start, count, after)
    })
}

// API: M:android.text.TextWatcher#onTextChanged(CharSequence,int,int,int)
unsafe extern "C" fn on_text_changed<T: TextWatchAction>(data: *const c_void,
    text: &Reference, start: i32, before: i32, count: i32) -> *mut c_void {
    invoke(|| {
        let listener = unsafe { &*data.cast::<T>() };
        let text = unsafe { CharSequence::from_reference(text.clone()) };
        listener.on_text_changed(&text, start, before, count)
    })
}

// API: M:android.text.TextWatcher#afterTextChanged(android.text.Editable)
unsafe extern "C" fn after_text_changed<T: TextWatchAction>(data: *const c_void,
    text: &Reference) -> *mut c_void {
    invoke(|| {
        let listener = unsafe { &*data.cast::<T>() };
        let text = unsafe { CharSequence::from_reference(text.clone()) };
        listener.after_text_changed(&text)
    })
}

// API: M:android.widget.TextView.OnEditorActionListener#onEditorAction(android.widget.TextView,int,android.view.KeyEvent)
unsafe extern "C" fn on_editor_action<T: EditorAction>(data: *const c_void,
    view: &View<'_>, action: i32, event: *const c_void, handled: &mut bool) -> *mut c_void {
    invoke(|| {
        let listener = unsafe { &*data.cast::<T>() };
        let event = (!event.is_null()).then(|| unsafe { BorrowedKeyEvent::from_raw(event) });
        *handled = listener.on_editor_action(view, action, event)?;
        Ok(())
    })
}

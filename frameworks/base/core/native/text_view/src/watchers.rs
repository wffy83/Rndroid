// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! TextView.mListeners is the original Core ArrayList, with live forward
//! indexed dispatch. Each element owns its Looper-local callback data; no parallel
//! sources array, field publisher or publication transaction is needed.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use super::{unpaired, listener_abi::TextWatcherInput, TextView};
use crate::native_handler_runtime_owner::OwnerLocalValue;
use native_application_abi::{Reference, SourceLease};
use native_handler_runtime::CallbackFailure;
use native_core_oj::native_array_list::{ArrayList, Element};
use crate::native_spannable::{TextChange, TextLease, TextWatcher};
use std::{ffi::c_void, sync::Arc};

enum Watcher {
    Framework(Arc<dyn TextWatcher>),
    App { local: OwnerLocalValue<TextWatcherInput>, identity: usize },
}
pub(super) struct ListenerList { values: Arc<ArrayList> }

pub(super) fn bind_listener<T: Clone + 'static>(view: &crate::native_view::View, listener: &T)
    -> Result<OwnerLocalValue<T>, CallbackFailure> {
    let context = view.context();
    let constructors = context.as_ref().map(|context| unsafe {
        context.declared_view_constructors()
    }).transpose()?.flatten();
    // Keep the existing code lease through owner-Looper release without retaining the View.
    let source = constructors.map(|constructors| SourceLease::Rust(Arc::new(constructors)));
    OwnerLocalValue::bind(listener.clone(), source)
        .map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))
}

impl Watcher {
    fn from_element(value: &Element) -> Result<&Self, CallbackFailure> {
        let value = value.as_reference();
        if !value.has_class(REFERENCE_CLASS.identity()) {
            return Err(unpaired("same TextView.TextWatcher field issuer required"));
        }
        Ok(unsafe { &*value.as_ptr().cast::<Self>() })
    }
    fn element(view: &crate::native_view::View, methods: &TextWatcherInput) -> Result<Arc<Element>, CallbackFailure> {
        Ok(Self::App { local: bind_listener(view, methods)?, identity: methods.instance.as_ptr().addr() }.into_element())
    }
    fn into_element(self) -> Arc<Element> {
        let watcher = Arc::new(self);
        // The ArrayList owns this Arc. Its lease retires the listener on the Looper.
        unsafe { Element::new(Reference::from_class_parts(
            Arc::into_raw(watcher).cast(), retain, release, REFERENCE_CLASS.identity(),
        )) }
    }
}
impl ListenerList {
    fn add(&self, value: Option<Arc<Element>>) -> Result<(), CallbackFailure> {
        // Keep Core's original modCount/growth/OOME prefix and exact element.
        self.values.add(value).map(|_| ())
    }
    fn remove(&self, incoming: Option<&TextWatcherInput>) -> Result<(), CallbackFailure> {
        let identity = incoming.map(|listener| listener.instance.as_ptr().addr());
        let index = self.values.index_of(&mut |element| {
            match (identity, element) {
                (None, None) => Ok(true),
                (Some(identity), Some(element)) => Ok(matches!(Watcher::from_element(element)?,
                    Watcher::App { identity: stored, .. } if identity == *stored)),
                _ => Ok(false),
            }
        })?;
        if index < 0 { return Ok(()); }
        // Core returns the actual removed element after releasing its storage
        // lock. Retire it here, with no second metadata transaction.
        drop(self.values.remove(index)?);
        Ok(())
    }
    pub fn size(&self) -> i32 { self.values.size() }
    pub(super) fn has_listener(&self) -> bool {
        self.values.index_of(&mut |element| Ok(element.is_some()))
            .map_or(true, |index| index >= 0)
    }
    unsafe fn dispatch(&self, text: &TextLease, change: TextChange, which: u8) -> Result<(), CallbackFailure> {
        self.dispatch_with_text(change, which, || Ok(text.clone()))
    }
    unsafe fn dispatch_with_text(&self, change: TextChange, which: u8,
        text: impl FnOnce() -> Result<TextLease, CallbackFailure>) -> Result<(), CallbackFailure> {
        let count = self.values.size();
        if count == 0 { return Ok(()); }
        let text = text()?;
        let mut app_argument = None;
        for index in 0..count {
            // Real live get(i), not a snapshot: listener mutation/reentrancy
            // keeps Java's captured count and original index/error behavior.
            let element = self.values.get(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            match Watcher::from_element(&element)? {
                Watcher::Framework(watcher) => match which {
                    0 => watcher.before_text_changed(text.text(), change)?,
                    1 => watcher.on_text_changed(text.text(), change)?,
                    _ => watcher.after_text_changed(text.text().editable()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?,
                },
                Watcher::App { local, .. } => {
                    let argument = app_argument.get_or_insert_with(|| super::sdk::text_argument(text.clone()));
                    let result = local.with(|methods| {
                        let instance = methods.instance.as_ptr();
                        match which {
                            0 => (methods.before)(instance, argument, change.start, change.before, change.after),
                            1 => (methods.changed)(instance, argument, change.start, change.before, change.after),
                            _ => (methods.after)(instance, argument),
                        }
                    }).map_err(CallbackFailure::new)?;
                    check(result)?;
                }
            }
        }
        Ok(())
    }
}
impl TextView {
    pub(crate) fn add_framework_text_watcher(&self, watcher: Arc<dyn TextWatcher>)
        -> Result<(), CallbackFailure> {
        crate::native_view::object_owner::check_ui_owner(&self.view)?;
        self.text_watchers(true).expect("text watchers created")
            .add(Some(Watcher::Framework(watcher).into_element()))
    }

    pub(super) fn change_text_watcher(&self, incoming: Option<&TextWatcherInput>, add: bool)
        -> Result<(), CallbackFailure> {
        crate::native_view::object_owner::check_ui_owner(&self.view)?;
        let Some(list) = self.text_watchers(add) else {
            return Ok(());
        };
        if add { list.add(incoming.map(|value| Watcher::element(&self.view, value)).transpose()?) } else { list.remove(incoming) }
    }

    fn text_watchers(&self, create: bool) -> Option<Arc<ListenerList>> {
        let mut listeners = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if create {
            listeners.get_or_insert_with(|| Arc::new(ListenerList { values: ArrayList::new() }));
        }
        listeners.clone()
    }
    pub(super) unsafe fn dispatch_before_text_watchers(&self, text: &crate::native_spannable::TextRef,
        change: TextChange) -> Result<(), CallbackFailure> {
        let list = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match list {
            None => Ok(()),
            Some(list) => list.dispatch_with_text(change, 0, || Ok(text.clone().rooted())),
        }
    }
    pub(super) unsafe fn dispatch_text_watchers(&self, text: &TextLease, change: TextChange, which: u8)
        -> Result<(), CallbackFailure> {
        let list = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match list { None => Ok(()), Some(list) => list.dispatch(text, change, which) }
    }
}
unsafe fn check(value: *mut c_void) -> Result<(), CallbackFailure> {
    if value.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(value)) }
}
// API: M:android.widget.TextView#addTextChangedListener(android.text.TextWatcher)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Watcher>()); }
// API: M:android.widget.TextView#addTextChangedListener(android.text.TextWatcher)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Watcher>())); }

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

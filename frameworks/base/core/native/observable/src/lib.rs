// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/database/Observable.java
// Copyright (C) 2007 The Android Open Source Project

//! Original android.database.Observable, retained in the Framework product.
//! Registration uses the original mObservers monitor. Its actual ArrayList is
//! never copied into AndroidX; protected field reads loan that same live array.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure, LooperError};
use crate::native_handler_runtime_owner::OwnerLocalValue;
use native_core_oj::native_array_list::{ArrayList, Element};
use crate::native_view::{object_owner::{check_ui_owner, weak_view}, View, ViewReference};
use std::{ffi::c_void, sync::{Arc, Weak}};
use crate::native_view::object_abi as view_abi;
mod abi;
mod data_set;
mod sdk_owner;

pub(crate) use data_set::{DataSetObservable, DataSetObserver};

enum Observer {
    Local {
        identity: usize,
        local: OwnerLocalValue<Reference>,
        enclosing: Option<Weak<View>>,
    },
    DataSet(Arc<dyn DataSetObserver>),
}
/// Original Framework Observable owner of one shared mObservers ArrayList.
struct Observable { observers: Arc<ArrayList> }

impl Observer {
    unsafe fn new(value: &abi::Observer) -> Result<Arc<Self>, CallbackFailure> {
        let enclosing = observer_view(value)?;
        let identity = value.instance.as_ptr().addr();
        let local = OwnerLocalValue::bind(value.instance.clone(), None)
            .map_err(|_| CallbackFailure::new(LooperError::WrongThread))?;
        Ok(Arc::new(Self::Local { identity, local, enclosing }))
    }
    fn with<R>(&self, call: impl FnOnce(&Reference) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        let Self::Local { local, enclosing, .. } = self else {
            return Err(unpaired("Observable array element belongs to a native DataSetObserver"));
        };
        // The registration owns the callback. Hold the enclosing View only
        // through the selected synchronous invocation, including its return.
        let _view = retain_observer_view(enclosing.as_ref())?;
        local.with(call).map_err(CallbackFailure::new)?
    }
    fn from_element(value: &Element) -> Result<&Self, CallbackFailure> {
        let reference = value.as_reference();
        if !reference.has_class(OBSERVER_REFERENCE_CLASS.identity()) { return Err(unpaired("Observable array element issuer mismatch")); }
        // This class is assigned only by element(). The Element owns that Observer.
        Ok(unsafe { &*reference.as_ptr().cast::<Self>() })
    }
    unsafe fn element(this: &Arc<Self>) -> Arc<Element> {
        Element::new(unsafe { Reference::from_class_parts(Arc::into_raw(this.clone()).cast(), retain_observer, release_observer, OBSERVER_REFERENCE_CLASS.identity()) })
    }
}
impl Observable {
    /// Own the original ArrayList directly. Passive aliases do not retain UI.
    fn new() -> Self {
        Self { observers: ArrayList::new() }
    }
    /// Original public registration. The optional argument is checked before
    /// entering the same mObservers monitor, including its error message.
    /// # Safety
    /// The nullable declaration describes the same original local observer with
    /// valid callbacks and actual owned data. The enclosing View is accepted
    /// when called or returned independently, never by passive registration.
    unsafe fn register(&self, incoming: Option<&abi::Observer>) -> Result<(), CallbackFailure> {
        let incoming = incoming.ok_or_else(null_observer)?;
        let identity = incoming.instance.as_ptr().addr();
        self.register_entry(
            |observer| Ok(matches!(observer, Observer::Local { identity: other, .. } if *other == identity)),
            || Observer::new(incoming),
            || observer_state_error(incoming, " is already registered."),
        )
    }

    /// Removes the same registered observer under the original mObservers
    /// monitor; null and absent observers retain their original errors.
    /// # Safety
    /// Use the original local observer declaration and identity, retaining its
    /// callback data through removal. Error toString accepts its original
    /// capture before invoking foreign code and retains it with a thrown error.
    unsafe fn unregister(&self, incoming: Option<&abi::Observer>) -> Result<(), CallbackFailure> {
        let incoming = incoming.ok_or_else(null_observer)?;
        let identity = incoming.instance.as_ptr().addr();
        self.unregister_entry(
            |observer| Ok(matches!(observer, Observer::Local { identity: other, .. } if *other == identity)),
            || observer_state_error(incoming, " was not registered."),
        )
    }

    fn register_entry(
        &self,
        matches: impl FnMut(&Observer) -> Result<bool, CallbackFailure>,
        create: impl FnOnce() -> Result<Arc<Observer>, CallbackFailure>,
        duplicate: impl FnOnce() -> Result<CallbackFailure, CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        let monitor = self.observers.monitor().enter();
        if self.index_of(matches)? >= 0 {
            return Err(duplicate()?);
        }
        let observer = create()?;
        // SAFETY: element retains the same Arc under the sealed Observer class.
        let element = unsafe { Observer::element(&observer) };
        self.observers.add(Some(element.clone()))?;
        // Keep the incoming argument until after the original monitor exits.
        drop(monitor);
        drop(element);
        Ok(())
    }

    fn unregister_entry(
        &self,
        matches: impl FnMut(&Observer) -> Result<bool, CallbackFailure>,
        absent: impl FnOnce() -> Result<CallbackFailure, CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        let _monitor = self.observers.monitor().enter();
        let index = self.index_of(matches)?;
        if index < 0 { return Err(absent()?); }
        drop(self.observers.remove(index)?);
        Ok(())
    }
    /// Clear original slots under the same monitor. Core retires each entry
    /// outside its storage lock, preserving size/modCount and reentrant release.
    fn unregister_all(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.observers.monitor().enter();
        self.observers.clear()
    }

    fn index_of(&self, mut matches: impl FnMut(&Observer) -> Result<bool, CallbackFailure>)
        -> Result<i32, CallbackFailure> {
        self.observers.index_of(&mut |value| {
            let Some(value) = value else { return Ok(false); };
            matches(Observer::from_element(value)?)
        })
    }

    // Each get reads the actual protected list, without a monitor or snapshot
    // across delivery. Removal stops future delivery while the selected value
    // and its enclosing View stay live through return.
    fn visit(&self, index: i32, call: impl FnOnce(&Reference) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        self.visit_entry(index, |observer| observer.with(call))
    }

    fn visit_entry(&self, index: i32, call: impl FnOnce(&Observer) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let value = self.observers.get(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        call(Observer::from_element(&value)?)
    }
}
fn null_observer() -> CallbackFailure { native_throwable_sdk::illegal_argument_message(Some(
    &"The observer is null.".to_utf16_vec())) }
unsafe fn observer_view(observer: &abi::Observer) -> Result<Option<Weak<View>>, CallbackFailure> {
    observer.enclosing_view.as_ref()
        .map(|view| weak_view(view.object.as_reference())).transpose()
}

fn retain_observer_view(enclosing: Option<&Weak<View>>) -> Result<Option<ViewReference>, CallbackFailure> {
    enclosing.map(|enclosing| {
        let view = enclosing.upgrade().ok_or_else(|| unpaired("Observable required enclosing View was released"))?;
        check_ui_owner(&view)?;
        view.reference()
    }).transpose()
}

unsafe fn observer_state_error(observer: &abi::Observer, suffix: &str) -> Result<CallbackFailure, CallbackFailure> {
    let enclosing = observer_view(observer)?;
    let _view = retain_observer_view(enclosing.as_ref())?;
    let mut text = "Observer ".to_utf16_vec();
    let failure = (observer.to_string)(observer.instance.as_ptr(),
        (&mut text as *mut Vec<u16>).cast(), receive_text);
    sdk_owner::check(failure)?;
    text.extend(suffix.encode_utf16());
    Ok(native_throwable_sdk::illegal_state_message(Some(&text)))
}
fn unpaired(message: &'static str) -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message)) }
// API: M:android.database.Observable#registerObserver(T), F:android.database.Observable#mObservers
unsafe extern "C" fn retain_observer(data: *const c_void) { Arc::increment_strong_count(data.cast::<Observer>()); }
// API: M:android.database.Observable#registerObserver(T), F:android.database.Observable#mObservers
unsafe extern "C" fn release_observer(data: *const c_void) { drop(Arc::from_raw(data.cast::<Observer>())); }
// API: M:android.database.Observable#registerObserver(T), M:android.database.Observable#unregisterObserver(T)
unsafe extern "C" fn receive_text(output: *mut c_void, text: *const u16, length: usize) -> *mut c_void {
    let output = &mut *output.cast::<Vec<u16>>();
    if output.try_reserve(length).is_err() { return native_throwable_sdk::out_of_memory_failure().into_owned_handle(); }
    if length != 0 { output.extend_from_slice(std::slice::from_raw_parts(text, length)); }
    std::ptr::null_mut()
}

static OBSERVER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

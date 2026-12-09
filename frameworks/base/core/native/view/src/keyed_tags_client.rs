// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Typed access to the original objects stored by both View.setTag overloads.
use crate::{tag_value::{Equals, LocalTag, Value}, View, ViewTag};
use native_application_abi::{DeclaredReferenceClass, Reference, ReferenceClass, SharedReference, SourceBinding};
use native_boolean_client::Boolean;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, marker::PhantomData, mem::MaybeUninit, rc::Rc, sync::Arc};

/// A strong local reference to the same original keyed tag object.
#[derive(Clone)]
pub struct KeyedTag(Reference);

impl KeyedTag {
    pub(crate) fn from_owner(reference: Reference) -> Self { Self(reference) }
    pub(crate) fn as_reference(&self) -> &Reference { &self.0 }
    /// Uses the original process-wide Boolean constant.
    pub fn boolean(value: bool) -> Self {
        Self(Boolean::value_of(value).as_reference().clone())
    }

    /// Compares original object identity.
    pub fn is_same_object(&self, other: &Self) -> bool {
        self.0.same_allocation(&other.0)
    }
}

/// Explicit equals override of an original APP class usable as a View tag.
pub trait ViewTagEquality {
    /// Compare using the query object's original override. The candidate can
    /// be absent or belong to another class.
    fn equals_view_tag(&self, other: Option<&ViewTag>) -> Result<bool, CallbackFailure>;
}

/// One static declaration for this class's local and shared tag values.
pub struct ViewTagClass<T> {
    shared: DeclaredReferenceClass,
    local: DeclaredReferenceClass,
    equality: Option<Equals>,
    value: PhantomData<fn(T) -> T>,
}

impl<T: 'static> ViewTagClass<T> {
    /// Declares the actual APP tag class. Place it in a static.
    pub const fn new() -> Self {
        Self {
            shared: DeclaredReferenceClass::new(),
            local: DeclaredReferenceClass::new(),
            equality: None,
            value: PhantomData,
        }
    }

    /// Transfers a strong reference to the original local allocation.
    pub fn tag(&'static self, value: Rc<T>) -> KeyedTag {
        KeyedTag(self.local_reference(value))
    }

    /// Owns the same local object as an unkeyed tag. The declaring source
    /// retains its code through final release without rooting an Application.
    pub fn local_tag(&'static self, value: Rc<T>, source: &SourceBinding) -> ViewTag {
        ViewTag(Value::Local(LocalTag {
            value: self.local_reference(value),
            class: self.local.identity(),
            equals: self.equality,
            _code: source.clone(),
        }))
    }

    fn local_reference(&'static self, value: Rc<T>) -> Reference {
        // API: M:android.view.View#setTag(int,Object), M:android.view.View#setTag(Object)
        unsafe extern "C" fn retain<T>(data: *const c_void) {
            unsafe { Rc::increment_strong_count(data.cast::<T>()) };
        }
        // API: M:android.view.View#setTag(int,Object), M:android.view.View#setTag(Object)
        unsafe extern "C" fn release<T>(data: *const c_void) {
            drop(unsafe { Rc::from_raw(data.cast::<T>()) });
        }
        unsafe {
            Reference::from_class_parts(
                Rc::into_raw(value).cast(), retain::<T>, release::<T>, self.local.identity(),
            )
        }
    }

    /// Borrows this declared class's value after checking its original class.
    pub fn borrow<'tag>(&'static self, tag: &'tag KeyedTag) -> Option<&'tag T> {
        self.borrow_local_reference(&tag.0)
    }

    /// Borrows the same local object after checking its statically declared class.
    pub fn borrow_local<'tag>(&'static self, tag: &'tag ViewTag) -> Option<&'tag T> {
        self.borrow_local_reference(tag.reference()?)
    }

    fn borrow_local_reference<'tag>(&'static self, reference: &'tag Reference) -> Option<&'tag T> {
        if !reference.has_class(self.local.identity()) {
            return None;
        }
        // Only local_reference above issues this identity. The strong tag retains
        // that exact Rc allocation and cannot leave its owner thread.
        Some(unsafe { &*reference.as_ptr().cast::<T>() })
    }
}

impl<T: ViewTagEquality + 'static> ViewTagClass<T> {
    /// Declares a tag class whose original equals overrides object identity.
    /// The callback runs on the UI owner performing the lookup.
    pub const fn with_equality() -> Self {
        Self {
            equality: Some(Self::compare),
            ..Self::new()
        }
    }

    // API: M:android.view.View#findViewWithTag(Object)
    unsafe extern "C" fn compare(class: ReferenceClass, query: &ViewTag,
        other: Option<&ViewTag>, matched: &mut bool) -> *mut c_void {
        let result = match query.reference() {
            Some(reference) if reference.has_class(class) => {
                // Only this class's declaration pairs its identity and callback
                // with its Rc<T> or Arc<T>. The input lease keeps T alive through the call.
                unsafe { &*reference.as_ptr().cast::<T>() }.equals_view_tag(other)
            }
            _ => Err(native_throwable_sdk::class_cast_message(None)),
        };
        match result {
            Ok(value) => { *matched = value; std::ptr::null_mut() }
            Err(failure) => failure.into_owned_handle(),
        }
    }
}

impl<T: Send + Sync + 'static> ViewTagClass<T> {
    /// Owns the existing shared object as an unkeyed View tag.
    pub fn shared_tag(&'static self, value: Arc<T>) -> ViewTag {
        // API: M:android.view.View#setTag(Object)
        unsafe extern "C" fn retain<T>(data: *const c_void) {
            unsafe { Arc::increment_strong_count(data.cast::<T>()) };
        }
        // API: M:android.view.View#setTag(Object)
        unsafe extern "C" fn release<T>(data: *const c_void) {
            drop(unsafe { Arc::from_raw(data.cast::<T>()) });
        }
        let class = self.shared.identity();
        let object = unsafe {
            Reference::from_class_parts(
                Arc::into_raw(value).cast(), retain::<T>, release::<T>, class,
            )
        };
        // Its optional comparer and the reference were issued by this declaration.
        unsafe { ViewTag::object(SharedReference::from_owned(object), class, self.equality) }
    }

    /// Borrows the original shared value within this tag's lease.
    pub fn borrow_shared<'tag>(&'static self, tag: &'tag ViewTag) -> Option<&'tag T> {
        let reference = tag.reference()?;
        if !reference.has_class(self.shared.identity()) {
            return None;
        }
        Some(unsafe { &*reference.as_ptr().cast::<T>() })
    }

    /// Retains the same original shared allocation after checking its declaration.
    pub fn clone_shared(&'static self, value: &ViewTag) -> Option<Arc<T>> {
        let object = std::ptr::from_ref(self.borrow_shared(value)?);
        // This shared declaration is only issued by shared_tag above.
        unsafe {
            Arc::increment_strong_count(object);
            Some(Arc::from_raw(object))
        }
    }
}

impl View<'_> {
    /// Returns the current tag after the original owner admits the receiver.
    pub fn get_keyed_tag(&self, key: i32) -> Result<Option<KeyedTag>, CallbackFailure> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        unsafe {
            complete(native_view_sdk_get_keyed_tag(self.as_reference(), key, &mut present, output.as_mut_ptr()))?;
            Ok(present.then(|| KeyedTag(output.assume_init())))
        }
    }

    /// Sets or clears this View's original keyed tag.
    pub fn set_keyed_tag(&self, key: i32, tag: Option<&KeyedTag>) -> Result<(), CallbackFailure> {
        let tag = tag.map_or(std::ptr::null(), |tag| &tag.0);
        complete(unsafe { native_view_sdk_set_keyed_tag(self.as_reference(), key, tag) })
    }
}

fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

extern "C" {
    fn native_view_sdk_get_keyed_tag(view: *const Reference, key: i32, present: *mut bool,
        output: *mut Reference) -> *mut c_void;
    fn native_view_sdk_set_keyed_tag(view: *const Reference, key: i32, object: *const Reference) -> *mut c_void;
}

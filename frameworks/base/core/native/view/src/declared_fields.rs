// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! SDK ownership of the typed fields in an erased, Looper-local declaration.
use native_application_abi::{DeclaredReferenceClass, Reference};
use std::{ffi::c_void, marker::PhantomData, rc::Rc};

pub(super) struct DeclaredFields<T> {
    class: DeclaredReferenceClass,
    fields: PhantomData<fn(T) -> T>,
}

// API: C:android.view.ViewGroup.LayoutParams#<init>(int,int), C:android.view.View.AccessibilityDelegate#<init>()
unsafe extern "C" fn retain<T>(data: *const c_void) {
    unsafe { Rc::increment_strong_count(data.cast::<T>()) };
}

// API: C:android.view.ViewGroup.LayoutParams#<init>(int,int), C:android.view.View.AccessibilityDelegate#<init>()
unsafe extern "C" fn release<T>(data: *const c_void) {
    drop(unsafe { Rc::from_raw(data.cast::<T>()) });
}

impl<T: 'static> DeclaredFields<T> {
    pub(super) const fn new() -> Self {
        Self { class: DeclaredReferenceClass::new(), fields: PhantomData }
    }

    pub(super) fn declare(&'static self, value: T) -> Reference {
        unsafe { Reference::from_class_parts(
            Rc::into_raw(Rc::new(value)).cast(), retain::<T>, release::<T>, self.class.identity(),
        ) }
    }

    /// # Safety
    /// The resident owner has loaned this declaration on its allocating Looper.
    pub(super) unsafe fn get<'a>(&'static self, instance: &'a Reference) -> Option<&'a T> {
        if !instance.has_class(self.class.identity()) {
            return None;
        }
        Some(unsafe { &*instance.as_ptr().cast::<T>() })
    }
}

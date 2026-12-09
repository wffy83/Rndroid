// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/database/DataSetObserver.java
//   Copyright (C) 2007 The Android Open Source Project

//! Safe registration of an Adapter's original DataSetObserver.
#![deny(unsafe_op_in_unsafe_fn)]

use super::{abi, check, receive, ListAdapter};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    marker::PhantomData,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr,
    rc::Rc,
};

type Result<T> = std::result::Result<T, CallbackFailure>;

/// The original data-set notification delivered to an observer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataSetChange {
    /// The adapter's data changed and can be read again.
    Changed,
    /// The adapter's data became invalid.
    Invalidated,
}

/// The lifetime and registration identity of one observer on its owning thread.
#[derive(Clone)]
pub struct DataSetObserver(Reference, PhantomData<Rc<()>>);

impl DataSetObserver {
    /// Declares an observer on the calling thread.
    pub fn new<F: Fn(DataSetChange) -> Result<()> + 'static>(callback: F) -> Result<Self> {
        let data = Rc::into_raw(Rc::new(callback));
        let instance = unsafe { Reference::from_raw_parts(data.cast(), retain::<F>, release::<F>) };
        receive(|output| unsafe {
            native_data_set_observer_sdk_new(&instance, notify::<F>, output)
        })
        .map(|value| Self(value, PhantomData))
    }
}

impl ListAdapter {
    /// Registers this original observer. Duplicate registration is an error.
    pub fn register_data_set_observer(&self, observer: Option<&DataSetObserver>) -> Result<()> {
        self.change_data_set_observer(observer, true)
    }

    /// Unregisters this same observer. An unregistered observer is an error.
    pub fn unregister_data_set_observer(&self, observer: Option<&DataSetObserver>) -> Result<()> {
        self.change_data_set_observer(observer, false)
    }

    fn change_data_set_observer(
        &self,
        observer: Option<&DataSetObserver>,
        install: bool,
    ) -> Result<()> {
        check(unsafe {
            native_list_adapter_sdk_observe(
                self.as_reference(),
                observer.map(|observer| &observer.0),
                install,
            )
        })
    }
}

// API: C:android.database.DataSetObserver#<init>()
unsafe extern "C" fn retain<F>(data: *const c_void) {
    unsafe { Rc::increment_strong_count(data.cast::<F>()) };
}

// API: C:android.database.DataSetObserver#<init>()
unsafe extern "C" fn release<F>(data: *const c_void) {
    drop(unsafe { Rc::from_raw(data.cast::<F>()) });
}

// API: M:android.database.DataSetObserver#onChanged(), M:android.database.DataSetObserver#onInvalidated()
unsafe extern "C" fn notify<F: Fn(DataSetChange) -> Result<()>>(
    data: *const c_void,
    invalidated: bool,
) -> *mut c_void {
    let callback = unsafe { &*data.cast::<F>() };
    let change = if invalidated {
        DataSetChange::Invalidated
    } else {
        DataSetChange::Changed
    };
    catch_unwind(AssertUnwindSafe(|| callback(change)))
        .unwrap_or_else(|_| {
            Err(CallbackFailure::new(std::io::Error::other(
                "DataSetObserver callback panicked",
            )))
        })
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

extern "C" {
    fn native_data_set_observer_sdk_new(
        instance: &Reference,
        callback: abi::DataSetEvent,
        result: *mut Reference,
    ) -> *mut c_void;
    fn native_list_adapter_sdk_observe(
        adapter: &Reference,
        observer: Option<&Reference>,
        install: bool,
    ) -> *mut c_void;
}

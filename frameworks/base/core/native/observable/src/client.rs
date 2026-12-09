// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/database/Observable.java
// Copyright (C) 2007 The Android Open Source Project

//! Typed SDK access to Framework Observable and its original live observer list.
use native_application_abi::{DeclaredReferenceClass, Reference};
use native_handler_runtime::CallbackFailure;
use native_view_client::{object_abi as view_abi, ViewWeak};
use std::{ffi::c_void, marker::PhantomData, mem::MaybeUninit, rc::Rc};

mod abi;

/// Declares an observer that uses the original inherited Object.equals and toString.
pub trait Observer {
    /// Original binary class name used when constructing an exception message.
    fn class_name(&self) -> &'static str;
    /// A View owned elsewhere that must remain live during callback delivery.
    fn enclosing_view(&self) -> Option<&ViewWeak> { None }
}

/// One static identity for this concrete observer type.
pub struct ObserverClass<T> {
    identity: DeclaredReferenceClass,
    observer: PhantomData<fn(T) -> T>,
}

impl<T> ObserverClass<T> {
    /// Declares the observer class. Place it in a static.
    pub const fn new() -> Self {
        Self { identity: DeclaredReferenceClass::new(), observer: PhantomData }
    }
}

/// The original Observable, with its actual observer type admitted on the Looper.
pub struct Observable<T: 'static> {
    object: Reference,
    class: &'static ObserverClass<T>,
}

impl<T: Observer + 'static> Observable<T> {
    /// Constructs the original Framework Observable.
    pub fn new(class: &'static ObserverClass<T>) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_database_observable_sdk_new_v2(output.as_mut_ptr()))?;
            Ok(Self { object: output.assume_init(), class })
        }
    }

    /// Registers the same original nullable observer.
    pub fn register(&self, observer: Option<&Rc<T>>) -> Result<(), CallbackFailure> {
        self.update_registration(observer, native_database_observable_sdk_register)
    }

    /// Unregisters that same original observer.
    pub fn unregister(&self, observer: Option<&Rc<T>>) -> Result<(), CallbackFailure> {
        self.update_registration(observer, native_database_observable_sdk_unregister)
    }

    fn update_registration(
        &self, observer: Option<&Rc<T>>,
        update: unsafe extern "C" fn(*const Reference, *const abi::Observer) -> *mut c_void,
    ) -> Result<(), CallbackFailure> {
        let declaration = observer.map(|observer| {
            let instance = unsafe {
                Reference::from_class_parts(Rc::into_raw(observer.clone()).cast(),
                    retain::<T>, release::<T>, self.class.identity.identity())
            };
            abi::Observer {
                instance,
                enclosing_view: observer.enclosing_view().map_or(std::ptr::null(), |view| view.as_metadata()),
                to_string: observer_text::<T>,
            }
        });
        let input = declaration.as_ref().map_or(std::ptr::null(), |value| value);
        check(unsafe { update(&self.object, input) })
    }

    /// Clears the original protected observer list.
    pub fn unregister_all(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_database_observable_sdk_unregister_all(&self.object) })
    }

    /// Reads the size of the original live list.
    pub fn observer_count(&self) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        check(unsafe { native_database_observable_sdk_observers_size(&self.object, &mut output) })?;
        Ok(output)
    }

    /// Calls a closure with the observer selected by a fresh read of the original slot.
    /// Reentrant registration or removal does not keep a list borrow across the call.
    pub fn with_observer<F>(&self, index: i32, call: F) -> Result<(), CallbackFailure>
    where F: FnOnce(&T) -> Result<(), CallbackFailure>,
    {
        // The receiver and class come from this same sealed Observable<T>.
        let mut visit = Visit { class: self.class, call: Some(call) };
        check(unsafe { native_database_observable_sdk_observers_get(
            &self.object, index, (&mut visit as *mut Visit<T, F>).cast(), receive::<T, F>,
        ) })
    }
}

struct Visit<T: 'static, F> {
    class: &'static ObserverClass<T>,
    call: Option<F>,
}

// API: F:android.database.Observable#mObservers
unsafe extern "C" fn receive<T: 'static, F>(data: *mut c_void, instance: *const Reference) -> *mut c_void
where F: FnOnce(&T) -> Result<(), CallbackFailure>,
{
    finish(|| {
        let visit = unsafe { &mut *data.cast::<Visit<T, F>>() };
        let instance = unsafe { &*instance };
        if !instance.has_class(visit.class.identity.identity()) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "Observable returned an observer of another declaring class")));
        }
        let call = visit.call.take().expect("one observer loan");
        // The observer owner retains the original Rc on this Looper through our return.
        call(unsafe { &*instance.as_ptr().cast::<T>() })
    })
}

// API: M:android.database.Observable#registerObserver(T)
unsafe extern "C" fn retain<T>(data: *const c_void) {
    unsafe { Rc::increment_strong_count(data.cast::<T>()) };
}

// API: M:android.database.Observable#registerObserver(T)
unsafe extern "C" fn release<T>(data: *const c_void) {
    drop(unsafe { Rc::from_raw(data.cast::<T>()) });
}

// API: M:java.lang.Object#toString()
unsafe extern "C" fn observer_text<T: Observer>(
    data: *const c_void, output: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void,
) -> *mut c_void {
    finish(|| {
        let observer = unsafe { &*data.cast::<T>() };
        let text = native_object_sdk::default_to_string(observer.class_name(), data as usize as u32 as i32)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        check(unsafe { receive(output, text.as_ptr(), text.len()) })
    })
}

fn finish(call: impl FnOnce() -> Result<(), CallbackFailure>) -> *mut c_void {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(call)).unwrap_or_else(|_| {
        Err(CallbackFailure::new(std::io::Error::other("Observable observer panicked")))
    }).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}

extern "C" {
    fn native_database_observable_sdk_new_v2(output: *mut Reference) -> *mut c_void;
    fn native_database_observable_sdk_register(value: *const Reference, observer: *const abi::Observer) -> *mut c_void;
    fn native_database_observable_sdk_unregister(value: *const Reference, observer: *const abi::Observer) -> *mut c_void;
    fn native_database_observable_sdk_unregister_all(value: *const Reference) -> *mut c_void;
    fn native_database_observable_sdk_observers_size(value: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_database_observable_sdk_observers_get(value: *const Reference, index: i32, data: *mut c_void,
        receive: abi::ReceiveObserver) -> *mut c_void;
}

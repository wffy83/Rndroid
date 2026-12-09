// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AdapterView.java
//   Copyright (C) 2006 The Android Open Source Project

//! Owner-local AdapterView listener facade for native APP callers.

use super::{abi, check, receive, CallbackView, ListView, Reference, View};
use crate::ScopedViewResult;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    marker::PhantomData,
    mem::MaybeUninit,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr,
    rc::Rc,
};

/// Original AdapterView.OnItemClickListener on the owning View's Looper.
pub trait ItemClickAction: 'static {
    /// Receives the original parent, nullable row, adapter position and row ID.
    fn item_click(
        &self,
        parent: &ScopedViewResult<'_>,
        row: Option<&ScopedViewResult<'_>>,
        position: i32,
        id: i64,
    ) -> Result<(), CallbackFailure>;
}

/// Original AdapterView.OnItemLongClickListener on the owning View's Looper.
pub trait ItemLongClickAction: 'static {
    /// Returns whether the original long press was handled.
    fn item_long_click(
        &self,
        parent: &ScopedViewResult<'_>,
        row: Option<&ScopedViewResult<'_>>,
        position: i32,
        id: i64,
    ) -> Result<bool, CallbackFailure>;
}

/// Original AdapterView.OnItemSelectedListener on the owning View's Looper.
pub trait ItemSelectedAction: 'static {
    /// Receives the original selected row when the owning list has completed layout.
    fn item_selected(
        &self,
        parent: &ScopedViewResult<'_>,
        row: Option<&ScopedViewResult<'_>>,
        position: i32,
        id: i64,
    ) -> Result<(), CallbackFailure>;

    /// Receives the original parent when there is no longer a selected item.
    fn nothing_selected(&self, parent: &ScopedViewResult<'_>) -> Result<(), CallbackFailure>;
}

macro_rules! retained_item_listener {
    ($listener:ident, $kind:expr, $get:ident, $set:ident) => {
        /// The original installed AdapterView callback on its owner's Looper.
        #[derive(Clone)]
        pub struct $listener(abi::ItemListenerResult, PhantomData<Rc<()>>);

        impl $listener {
            /// Compares the original listener allocation retained by both handles.
            pub fn is_same_listener(&self, other: &Self) -> bool {
                self.0.identity == other.0.identity
            }
        }

        impl ListView {
            /// Returns the current original listener, if one is installed.
            pub fn $get(&self) -> Result<Option<$listener>, CallbackFailure> {
                get_listener(self.view(), $kind).map(|value| value.map(|value| $listener(value, PhantomData)))
            }

            /// Reinstalls the original listener or clears this slot.
            pub fn $set(&self, listener: Option<&$listener>) -> Result<(), CallbackFailure> {
                replace_listener(self.view(), $kind, listener.map(|listener| &listener.0.reference))
            }
        }

        impl super::Spinner {
            /// Returns the current original listener, if one is installed.
            pub fn $get(&self) -> Result<Option<$listener>, CallbackFailure> {
                get_listener(self.view(), $kind).map(|value| value.map(|value| $listener(value, PhantomData)))
            }

            /// Writes the inherited slot subject to the Spinner's original listener rules.
            pub fn $set(&self, listener: Option<&$listener>) -> Result<(), CallbackFailure> {
                replace_listener(self.view(), $kind, listener.map(|listener| &listener.0.reference))
            }
        }
    };
}

retained_item_listener!(ItemClickListener, 0, item_click_listener, set_item_click_listener);
retained_item_listener!(ItemLongClickListener, 1, item_long_click_listener, set_item_long_click_listener);
retained_item_listener!(ItemSelectedListener, 2, item_selected_listener, set_item_selected_listener);

impl ItemClickListener {
    /// Calls the original listener with the specified AdapterView and optional row.
    pub fn on_item_click(&self, parent: &View<'_>, row: Option<&View<'_>>, position: i32, id: i64)
        -> Result<(), CallbackFailure> {
        invoke_listener(&self.0.reference, 0, parent, row, position, id).map(|_| ())
    }
}

impl ItemLongClickListener {
    /// Calls the original listener and returns whether it handled the event.
    pub fn on_item_long_click(&self, parent: &View<'_>, row: Option<&View<'_>>, position: i32, id: i64)
        -> Result<bool, CallbackFailure> {
        invoke_listener(&self.0.reference, 1, parent, row, position, id)
    }
}

impl ItemSelectedListener {
    /// Calls the original listener with the specified selected row, position and ID.
    pub fn on_item_selected(&self, parent: &View<'_>, row: Option<&View<'_>>, position: i32, id: i64)
        -> Result<(), CallbackFailure> {
        invoke_listener(&self.0.reference, 2, parent, row, position, id).map(|_| ())
    }

    /// Calls the original listener's no-selection method.
    pub fn on_nothing_selected(&self, parent: &View<'_>) -> Result<(), CallbackFailure> {
        invoke_listener(&self.0.reference, 3, parent, None, 0, 0).map(|_| ())
    }
}

fn get_listener(view: &View<'_>, kind: u8) -> Result<Option<abi::ItemListenerResult>, CallbackFailure> {
    let mut present = false;
    let mut result = MaybeUninit::uninit();
    check(unsafe {
        native_adapter_view_sdk_item_listener(view.as_reference(), kind, false, None,
            &mut present, result.as_mut_ptr())
    })?;
    Ok(present.then(|| unsafe { result.assume_init() }))
}

fn replace_listener(view: &View<'_>, kind: u8, listener: Option<&Reference>) -> Result<(), CallbackFailure> {
    check(unsafe {
        native_adapter_view_sdk_item_listener(view.as_reference(), kind, true, listener,
            ptr::null_mut(), ptr::null_mut())
    })
}

fn invoke_listener(listener: &Reference, invoke: u8, parent: &View<'_>, row: Option<&View<'_>>,
    position: i32, id: i64) -> Result<bool, CallbackFailure> {
    receive(|handled| unsafe {
        native_adapter_view_sdk_invoke_item_listener(listener, invoke, parent.as_reference(),
            row.map(View::as_reference), position, id, handled)
    })
}

impl ListView {
    /// Installs or clears the item click listener on the original View Looper.
    pub fn set_item_click_action<T: ItemClickAction>(
        &self,
        listener: Option<Rc<T>>,
    ) -> Result<(), CallbackFailure> {
        install_click(self.view().as_reference(), listener, native_list_view_sdk_set_on_item_click_listener)
    }

    /// Installs or clears the item long-click listener on the original View Looper.
    pub fn set_item_long_click_action<T: ItemLongClickAction>(
        &self,
        listener: Option<Rc<T>>,
    ) -> Result<(), CallbackFailure> {
        install_long_click(self.view().as_reference(), listener)
    }

    /// Installs or clears the item selection listener on the original View Looper.
    pub fn set_item_selected_action<T: ItemSelectedAction>(
        &self,
        listener: Option<Rc<T>>,
    ) -> Result<(), CallbackFailure> {
        install_selected(self.view().as_reference(), listener, native_list_view_sdk_set_on_item_selected_listener)
    }

    /// Performs the normal choice update and item-click notification for this position.
    pub fn perform_item_click(
        &self,
        row: Option<&View<'_>>,
        position: i32,
        id: i64,
    ) -> Result<bool, CallbackFailure> {
        perform_item_click(self.view(), row, position, id)
    }
}

pub(super) fn perform_item_click(
    receiver: &View<'_>,
    row: Option<&View<'_>>,
    position: i32,
    id: i64,
) -> Result<bool, CallbackFailure> {
    receive(|handled| unsafe {
        native_list_view_sdk_perform_item_click(
            receiver.as_reference(),
            row.map_or(ptr::null(), |row| row.as_reference()),
            position,
            id,
            handled,
        )
    })
}

pub(crate) fn install_click<T: ItemClickAction>(
    receiver: &Reference,
    listener: Option<Rc<T>>,
    register: unsafe extern "C" fn(&Reference, *const abi::ItemListener) -> *mut c_void,
) -> Result<(), CallbackFailure> {
    set(receiver, listener, click::<T>, register)
}

pub(super) fn install_long_click<T: ItemLongClickAction>(
    receiver: &Reference,
    listener: Option<Rc<T>>,
) -> Result<(), CallbackFailure> {
    set(receiver, listener, long_click::<T>, native_list_view_sdk_set_on_item_long_click_listener)
}

pub(crate) fn install_selected<T: ItemSelectedAction>(
    receiver: &Reference,
    listener: Option<Rc<T>>,
    register: unsafe extern "C" fn(&Reference, *const abi::ItemListener) -> *mut c_void,
) -> Result<(), CallbackFailure> {
    set(receiver, listener, selection::<T>, register)
}

fn set<T: 'static>(
    receiver: &Reference,
    listener: Option<Rc<T>>,
    invoke: abi::Invoke,
    register: unsafe extern "C" fn(&Reference, *const abi::ItemListener) -> *mut c_void,
) -> Result<(), CallbackFailure> {
    let descriptor = listener.map(|listener| abi::ItemListener {
        instance: unsafe {
            Reference::from_raw_parts(Rc::into_raw(listener).cast(), retain::<T>, release::<T>)
        },
        invoke,
    });
    let pointer = descriptor.as_ref().map_or(ptr::null(), ptr::from_ref);
    check(unsafe { register(receiver, pointer) })
}

// API: M:android.widget.AdapterView#setOnItemClickListener(android.widget.AdapterView.OnItemClickListener), M:android.widget.AdapterView#setOnItemLongClickListener(android.widget.AdapterView.OnItemLongClickListener), M:android.widget.AdapterView#setOnItemSelectedListener(android.widget.AdapterView.OnItemSelectedListener)
unsafe extern "C" fn retain<T>(data: *const c_void) {
    unsafe { Rc::increment_strong_count(data.cast::<T>()) };
}

// API: M:android.widget.AdapterView#setOnItemClickListener(android.widget.AdapterView.OnItemClickListener), M:android.widget.AdapterView#setOnItemLongClickListener(android.widget.AdapterView.OnItemLongClickListener), M:android.widget.AdapterView#setOnItemSelectedListener(android.widget.AdapterView.OnItemSelectedListener)
unsafe extern "C" fn release<T>(data: *const c_void) {
    drop(unsafe { Rc::from_raw(data.cast::<T>()) });
}

// API: M:android.widget.AdapterView.OnItemClickListener#onItemClick(android.widget.AdapterView<?>,android.view.View,int,long)
unsafe extern "C" fn click<T: ItemClickAction>(
    data: *const c_void,
    parent: &CallbackView,
    child: *const CallbackView,
    position: i32,
    id: i64,
    _selected: bool,
    handled: *mut bool,
) -> *mut c_void {
    let action = unsafe { &*data.cast::<T>() };
    let parent = ScopedViewResult::borrowed(parent);
    let child = unsafe { child.as_ref() }.map(ScopedViewResult::borrowed);
    complete(handled, || {
        action
            .item_click(&parent, child.as_ref(), position, id)
            .map(|_| true)
    })
}

// API: M:android.widget.AdapterView.OnItemLongClickListener#onItemLongClick(android.widget.AdapterView<?>,android.view.View,int,long)
unsafe extern "C" fn long_click<T: ItemLongClickAction>(
    data: *const c_void,
    parent: &CallbackView,
    child: *const CallbackView,
    position: i32,
    id: i64,
    _selected: bool,
    handled: *mut bool,
) -> *mut c_void {
    let action = unsafe { &*data.cast::<T>() };
    let parent = ScopedViewResult::borrowed(parent);
    let child = unsafe { child.as_ref() }.map(ScopedViewResult::borrowed);
    complete(handled, || {
        action.item_long_click(&parent, child.as_ref(), position, id)
    })
}

// API: M:android.widget.AdapterView.OnItemSelectedListener#onItemSelected(android.widget.AdapterView<?>,android.view.View,int,long), M:android.widget.AdapterView.OnItemSelectedListener#onNothingSelected(android.widget.AdapterView<?>)
unsafe extern "C" fn selection<T: ItemSelectedAction>(
    data: *const c_void,
    parent: &CallbackView,
    child: *const CallbackView,
    position: i32,
    id: i64,
    selected: bool,
    handled: *mut bool,
) -> *mut c_void {
    let action = unsafe { &*data.cast::<T>() };
    let parent = ScopedViewResult::borrowed(parent);
    let child = unsafe { child.as_ref() }.map(ScopedViewResult::borrowed);
    complete(handled, || {
        if selected {
            action.item_selected(&parent, child.as_ref(), position, id)?;
        } else {
            action.nothing_selected(&parent)?;
        }
        Ok(true)
    })
}

fn complete(
    handled: *mut bool,
    call: impl FnOnce() -> Result<bool, CallbackFailure>,
) -> *mut c_void {
    match catch_unwind(AssertUnwindSafe(call)).unwrap_or_else(|_| {
        Err(CallbackFailure::new(std::io::Error::other(
            "AdapterView listener panicked",
        )))
    }) {
        Ok(value) => {
            // The provider lends the writable handled slot for this callback.
            unsafe { handled.write(value) };
            ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}

extern "C" {
    fn native_adapter_view_sdk_item_listener(
        view: &Reference, kind: u8, replace: bool, listener: Option<&Reference>,
        present: *mut bool, output: *mut abi::ItemListenerResult,
    ) -> *mut c_void;
    fn native_adapter_view_sdk_invoke_item_listener(
        listener: &Reference, invoke: u8, parent: &Reference, row: Option<&Reference>,
        position: i32, id: i64, handled: *mut bool,
    ) -> *mut c_void;
    pub(super) fn native_list_view_sdk_set_on_item_click_listener(
        view: &Reference,
        listener: *const abi::ItemListener,
    ) -> *mut c_void;
    fn native_list_view_sdk_set_on_item_long_click_listener(
        view: &Reference,
        listener: *const abi::ItemListener,
    ) -> *mut c_void;
    pub(super) fn native_list_view_sdk_set_on_item_selected_listener(
        view: &Reference,
        listener: *const abi::ItemListener,
    ) -> *mut c_void;
    fn native_list_view_sdk_perform_item_click(
        view: &Reference,
        row: *const Reference,
        position: i32,
        id: i64,
        handled: *mut bool,
    ) -> *mut c_void;
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View listener arguments. These are constructor/capture metadata,
//! not a Java type table or a second listener registry.
use native_application_abi::Reference;
#[cfg(native_framework_libcore)]
use crate::native_motion_event_client;
pub(super) use native_motion_event_client::BorrowedMotionEvent;
use std::{ffi::c_void,sync::Arc};

/// The exact listener object and its original optional enclosing View. The
/// Frame owner retains opaque MAIN-local ownership; it never interprets APP Rc.
/// The instance owns its callback data. Enclosing metadata is a non-owning edge,
/// accepted for invocation/queue escape, not a passive field-support graph.
#[repr(C)]
pub struct Listener {
    /// Original opaque listener allocation.
    pub instance: Reference,
    /// Actual captured View's inward backedge, if present.
    pub enclosing: *const super::object_abi::Weak,
    /// Original listener invocation with the same View and event boolean.
    pub invoke: unsafe extern "C" fn(*const c_void, &super::object_abi::Object, bool) -> *mut c_void,
    /// Original enclosing Activity capability's inward field metadata, if any.
    /// Borrowed through the same retained instance; not an outward self-root.
    pub enclosing_activity:*const Reference,
    /// Constructor-issued locality of this actual listener, not of its View.
    pub resident:bool,
}
impl Listener{
    /// Retains the original listener data on MAIN for an owner-only callback.
    pub fn local_rc<T: 'static>(instance: std::rc::Rc<T>,
        invoke: unsafe extern "C" fn(*const c_void, &super::object_abi::Object, bool) -> *mut c_void)
        -> Self {
        // API: M:android.view.View#setOnClickListener(android.view.View.OnClickListener)
        unsafe extern "C" fn retain<T>(data: *const c_void) { std::rc::Rc::increment_strong_count(data.cast::<T>()); }
        // API: M:android.view.View#setOnClickListener(android.view.View.OnClickListener)
        unsafe extern "C" fn release<T>(data: *const c_void) { drop(std::rc::Rc::from_raw(data.cast::<T>())); }
        Self { instance: unsafe { Reference::from_raw_parts(std::rc::Rc::into_raw(instance).cast(), retain::<T>, release::<T>) },
            enclosing: std::ptr::null(), invoke, enclosing_activity: std::ptr::null(), resident: false }
    }
    /// Actual Arc allocation proof for a worker-created original listener.
    /// Erased captures still require their own resident/inward issuer proof.
    pub fn resident_arc<T:Send+Sync+'static>(instance:Arc<T>,enclosing:*const super::object_abi::Weak,
        invoke:unsafe extern "C" fn(*const c_void,&super::object_abi::Object,bool)->*mut c_void,
        enclosing_activity:*const Reference)->Self{
        // API: M:android.view.View#setOnClickListener(android.view.View.OnClickListener)
        unsafe extern "C" fn retain<T>(data:*const c_void){Arc::increment_strong_count(data.cast::<T>());}
        // API: M:android.view.View#setOnClickListener(android.view.View.OnClickListener)
        unsafe extern "C" fn release<T>(data:*const c_void){drop(Arc::from_raw(data.cast::<T>()));}
        Self{instance:unsafe { Reference::from_raw_parts(Arc::into_raw(instance).cast(),retain::<T>,release::<T>) },
            enclosing,invoke,enclosing_activity,resident:true}
    }
}
/// Actual independent OnLongClickListener, whose callback returns a boolean.
#[repr(C)]
pub struct LongClickListener{
    /// Same original long-click listener allocation.
    pub instance:Reference,
    /// Original captured View's inward backedge, if any.
    pub enclosing:*const super::object_abi::Weak,
    /// Original callback, writing its handled result and returning owned CF or null.
    pub invoke:unsafe extern "C" fn(*const c_void,&super::object_abi::Object,*mut bool)->*mut c_void,
    /// Same constructor's inward Activity metadata, not an outward Activity root.
    pub enclosing_activity:*const Reference,
}
/// The invocation borrows the same event and captures, with the captured View identity or zero.
pub type TouchInvoke = unsafe extern "C" fn(*const c_void, &super::object_abi::Object,
    BorrowedMotionEvent<'_>, *const Reference, usize, *mut bool) -> *mut c_void;

/// Actual OnTouchListener receiver, with its original enclosing View backedge.
#[repr(C)]
pub struct TouchListener{
    /// Same original touch listener allocation.
    pub instance:Reference,
    /// Original captured View's inward backedge, if any.
    pub enclosing:*const super::object_abi::Weak,
    /// Original View/event plus actual listener-and-captures source for queue acceptance.
    /// Source is borrowed through RETURN; a queue must explicitly retain it.
    pub invoke: TouchInvoke,
}
/// Actual OnApplyWindowInsetsListener receiver, with its original enclosing backedges.
#[repr(C)]
pub struct ApplyWindowInsetsListener {
    /// Same original listener allocation.
    pub instance: Reference,
    /// Original captured View's inward backedge, if any.
    pub enclosing: *const super::object_abi::Weak,
    /// Original enclosing Activity capability's inward field metadata, if any.
    pub enclosing_activity: *const Reference,
    /// Original callback receiving (instance, view, nullable WindowInsets, out present, out WindowInsets).
    pub invoke: unsafe extern "C" fn(
        *const c_void,
        &super::object_abi::Object,
        Option<&super::object_abi::WindowInsetsValue>,
        *mut bool,
        *mut super::object_abi::WindowInsetsValue,
    ) -> *mut c_void,
    /// Constructor-issued locality of this actual listener.
    pub resident: bool,
}
impl ApplyWindowInsetsListener {
    /// Actual Arc allocation proof for an ApplyWindowInsetsListener.
    pub fn resident_arc<T: Send + Sync + 'static>(
        instance: Arc<T>,
        enclosing: *const super::object_abi::Weak,
        enclosing_activity: *const Reference,
        invoke: unsafe extern "C" fn(
            *const c_void,
            &super::object_abi::Object,
            Option<&super::object_abi::WindowInsetsValue>,
            *mut bool,
            *mut super::object_abi::WindowInsetsValue,
        ) -> *mut c_void,
    ) -> Self {
        // API: M:android.view.View#setOnApplyWindowInsetsListener(android.view.View.OnApplyWindowInsetsListener)
        unsafe extern "C" fn retain<T>(data: *const c_void) { Arc::increment_strong_count(data.cast::<T>()); }
        // API: M:android.view.View#setOnApplyWindowInsetsListener(android.view.View.OnApplyWindowInsetsListener)
        unsafe extern "C" fn release<T>(data: *const c_void) { drop(Arc::from_raw(data.cast::<T>())); }
        Self {
            instance: unsafe { Reference::from_raw_parts(
                Arc::into_raw(instance).cast(),
                retain::<T>,
                release::<T>,
            ) },
            enclosing,
            enclosing_activity,
            invoke,
            resident: true,
        }
    }
}

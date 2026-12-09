// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Fragment.java
// Copyright (C) 2010 The Android Open Source Project

//! Same original Fragment SDK; callbacks transport only existing owner metadata.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
#[path="sdk_abi.rs"]mod abi;
mod declaration_client;
pub use abi::{Fragment, Source as FragmentSource};
pub use declaration_client::{FragmentCallbacks, FragmentOverrides};
fn checked(error:*mut c_void)->Result<(),CallbackFailure>{
    if error.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}
}
impl FragmentSource{
    /// Original SAME Fragment, rooted independently through call/release RETURN.
    pub fn rooted(&self)->Result<Fragment,CallbackFailure>{
        let mut result=MaybeUninit::uninit();
        unsafe{checked((self.root)(self.object.as_ptr(),result.as_mut_ptr()))?;Ok(result.assume_init())}
    }

    /// Retains the original enclosing Fragment for an accepted callback and its retirement.
    pub fn rooted_shared(&self) -> Result<native_application_abi::SharedReference, CallbackFailure> {
        // The resident Source supplies an Arc-backed outward root. Its local fields
        // are still accessed through the Fragment and Activity owner checks.
        let fragment = self.rooted()?;
        Ok(unsafe { native_application_abi::SharedReference::from_owned(fragment.0) })
    }
}
impl Fragment{
    /// Borrows this same original Fragment reference for its paired API calls.
    pub fn as_reference(&self)->&Reference{&self.0}
    /// Enables this Fragment's contribution to its Activity's options menu.
    pub fn set_has_options_menu(&self, enabled: bool) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_fragment_sdk_set_has_options_menu(fragment: &Reference, enabled: bool) -> *mut c_void;
        }
        checked(unsafe { native_fragment_sdk_set_has_options_menu(&self.0, enabled) })
    }

    /// Updates the original menu visibility hint and invalidates the active menu when needed.
    pub fn set_menu_visibility(&self, visible: bool) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_fragment_sdk_set_menu_visibility(fragment: &Reference, visible: bool) -> *mut c_void;
        }
        checked(unsafe { native_fragment_sdk_set_menu_visibility(&self.0, visible) })
    }
    /// Actual null before attachment/after detachment; no Application replacement.
    pub fn context(&self)->Result<Option<native_view_client::ConstructorContext>,CallbackFailure>{
        extern "C"{fn native_fragment_sdk_context(input:*const Reference,present:*mut bool,
            output:*mut native_view_client::ConstructorContext)->*mut c_void;}
        let mut present=false;let mut output=MaybeUninit::uninit();
        unsafe{checked(native_fragment_sdk_context(&self.0,&mut present,output.as_mut_ptr()))?;
            Ok(present.then(||output.assume_init()))}
    }
    /// Invokes the original Fragment superclass onCreate body on this instance.
    pub fn super_on_create(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_fragment_sdk_super_create(input:*const Reference)->*mut c_void;}
        unsafe{checked(native_fragment_sdk_super_create(&self.0))}
    }
    /// Invokes the original superclass onResume body without APP redispatch.
    pub fn super_on_resume(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_fragment_sdk_super_resume(input:*const Reference)->*mut c_void;}
        unsafe{checked(native_fragment_sdk_super_resume(&self.0))}
    }
    /// Invokes the original superclass onPause on the same actual Fragment.
    pub fn super_on_pause(&self) -> Result<(), CallbackFailure> {
        extern "C" { fn native_fragment_sdk_super_pause(input: *const Reference) -> *mut c_void; }
        unsafe { checked(native_fragment_sdk_super_pause(&self.0)) }
    }
    /// Invokes the original superclass onDestroy body on the same Fragment.
    pub fn super_on_destroy(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_fragment_sdk_super_destroy(input:*const Reference)->*mut c_void;}
        unsafe{checked(native_fragment_sdk_super_destroy(&self.0))}
    }
    /// Original Fragment.onDestroyView superclass body on the same Fragment.
    pub fn super_on_destroy_view(&self) -> Result<(), CallbackFailure> {
        extern "C" { fn native_fragment_sdk_super_destroy_view(input: *const Reference) -> *mut c_void; }
        unsafe { checked(native_fragment_sdk_super_destroy_view(&self.0)) }
    }
}

/// Same FragmentController and context-only FragmentHostCallback.
pub struct FragmentController(Reference);

impl FragmentController {
    /// # Safety
    /// Actual original host root and Handler on the original Fragment/UI Looper.
    pub unsafe fn create(root: &native_view_client::View, handler: &native_handler_runtime::Handler)
        -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        checked(native_fragment_sdk_context_host(root.as_reference(),
            handler.clone().into_owned_native_handle(), output.as_mut_ptr()))?;
        Ok(Self(output.assume_init()))
    }
    /// Attaches the same root host with a null parent Fragment.
    pub fn attach_host(&self) -> Result<(), CallbackFailure> {
        unsafe { checked(native_fragment_sdk_attach_host(&self.0)) }
    }
    /// Dispatches creation to the bound FragmentManager.
    pub fn dispatch_create(&self) -> Result<(), CallbackFailure> {
        unsafe { checked(native_fragment_sdk_dispatch_create(&self.0)) }
    }
    /// Advances the bound FragmentManager to its original started state.
    pub fn dispatch_start(&self) -> Result<(), CallbackFailure> {
        unsafe { checked(native_fragment_sdk_dispatch_start(&self.0)) }
    }
    /// Advances the bound FragmentManager to its original resumed state.
    pub fn dispatch_resume(&self) -> Result<(), CallbackFailure> {
        unsafe { checked(native_fragment_sdk_dispatch_resume(&self.0)) }
    }
    /// Dispatches pause to the original added fragments.
    pub fn dispatch_pause(&self) -> Result<(), CallbackFailure> {
        unsafe { checked(native_fragment_sdk_dispatch_pause(&self.0)) }
    }
    /// Dispatches stop to the original added fragments.
    pub fn dispatch_stop(&self) -> Result<(), CallbackFailure> {
        unsafe { checked(native_fragment_sdk_dispatch_stop(&self.0)) }
    }
    /// Destroys the bound FragmentManager and releases its host attachment.
    pub fn dispatch_destroy(&self) -> Result<(), CallbackFailure> {
        unsafe { checked(native_fragment_sdk_dispatch_destroy(&self.0)) }
    }
    /// Begins a transaction on the bound controller's original FragmentManager.
    pub fn begin_transaction(&self) -> Result<FragmentTransaction, CallbackFailure> {
        begin_transaction(&self.0)
    }
    /// Runs the original pending transactions synchronously on the host Looper.
    pub fn execute_pending_transactions(&self) -> Result<bool, CallbackFailure> {
        execute_pending_transactions(&self.0)
    }
}

/// The original manager owned by an Activity.
#[repr(transparent)]
pub struct FragmentManager(Reference);

impl FragmentManager {
    /// Allocates a transaction on this Activity's manager.
    pub fn begin_transaction(&self) -> Result<FragmentTransaction, CallbackFailure> {
        begin_transaction(&self.0)
    }

    /// Runs its pending transactions on the original host Looper.
    pub fn execute_pending_transactions(&self) -> Result<bool, CallbackFailure> {
        execute_pending_transactions(&self.0)
    }
}

fn begin_transaction(manager: &Reference) -> Result<FragmentTransaction, CallbackFailure> {
    let mut output = MaybeUninit::uninit();
    unsafe {
        checked(native_fragment_sdk_begin_transaction(manager, output.as_mut_ptr()))?;
        Ok(FragmentTransaction(output.assume_init()))
    }
}

fn execute_pending_transactions(manager: &Reference) -> Result<bool, CallbackFailure> {
    let mut output = false;
    unsafe { checked(native_fragment_sdk_execute_pending(manager, &mut output))?; }
    Ok(output)
}

/// One original transaction allocated by the host FragmentManager.
pub struct FragmentTransaction(Reference);

impl FragmentTransaction {
    /// Records a replacement in the supplied container with the original nullable tag.
    pub fn replace(&self, container: i32, fragment: &Fragment, tag: Option<&[u16]>)
        -> Result<(), CallbackFailure> {
        let (tag, length) = tag.map_or((std::ptr::null(), 0), |tag| (tag.as_ptr(), tag.len()));
        unsafe { checked(native_fragment_sdk_replace(&self.0, container, fragment.as_reference(), tag, length)) }
    }
    /// Hides the same Fragment and leaves it added to its manager.
    pub fn hide(&self, fragment: &Fragment) -> Result<(), CallbackFailure> {
        self.operation(0, fragment)
    }
    /// Shows the same previously hidden Fragment.
    pub fn show(&self, fragment: &Fragment) -> Result<(), CallbackFailure> {
        self.operation(1, fragment)
    }
    /// Removes the Fragment from the manager and advances its lifecycle.
    pub fn remove(&self, fragment: &Fragment) -> Result<(), CallbackFailure> {
        self.operation(2, fragment)
    }
    fn operation(&self, operation: u32, fragment: &Fragment) -> Result<(), CallbackFailure> {
        unsafe { checked(native_fragment_sdk_transaction_operation(&self.0, operation, fragment.as_reference())) }
    }
    /// Queues the record on the original host Handler and returns its back stack index.
    pub fn commit(&self) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        unsafe { checked(native_fragment_sdk_commit(&self.0, &mut output))?; }
        Ok(output)
    }
}

extern "C" {
    fn native_fragment_sdk_context_host(root: *const Reference, handler: *const c_void,
        output: *mut Reference) -> *mut c_void;
    fn native_fragment_sdk_attach_host(reference: *const Reference) -> *mut c_void;
    fn native_fragment_sdk_dispatch_create(reference: *const Reference) -> *mut c_void;
    fn native_fragment_sdk_dispatch_start(reference: *const Reference) -> *mut c_void;
    fn native_fragment_sdk_dispatch_resume(reference: *const Reference) -> *mut c_void;
    fn native_fragment_sdk_dispatch_pause(reference: *const Reference) -> *mut c_void;
    fn native_fragment_sdk_dispatch_stop(reference: *const Reference) -> *mut c_void;
    fn native_fragment_sdk_dispatch_destroy(reference: *const Reference) -> *mut c_void;
    fn native_fragment_sdk_begin_transaction(reference: *const Reference, output: *mut Reference) -> *mut c_void;
    fn native_fragment_sdk_replace(reference: *const Reference, container: i32,
        fragment: *const Reference, tag: *const u16, length: usize) -> *mut c_void;
    fn native_fragment_sdk_transaction_operation(reference: *const Reference, operation: u32,
        fragment: *const Reference) -> *mut c_void;
    fn native_fragment_sdk_commit(reference: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_fragment_sdk_execute_pending(reference: *const Reference, output: *mut bool) -> *mut c_void;
}

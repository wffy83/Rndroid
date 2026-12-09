// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/LayoutInflater.java
// Copyright (C) 2007 The Android Open Source Project

//! Stateless public LayoutInflater SDK; no Context, constructor or cursor owner is linked.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_view_client::{TransferredView, View, ViewResult, ViewObjectResult};
use std::{ffi::c_void, mem::MaybeUninit};

extern "C" {
    fn native_layout_inflater_sdk_inflate(inflater: *const Reference, resource: u32,
        root: *const Reference, output: *mut ViewObjectResult) -> *mut c_void;
    fn native_layout_inflater_sdk_context(inflater: *const Reference,
        output: *mut Reference,constructor:*mut native_view_client::ConstructorContext) -> *mut c_void;
    fn native_layout_inflater_sdk_from(context: *const native_view_client::ConstructorContext,
        resident:bool,output: *mut Reference) -> *mut c_void;
    fn native_layout_inflater_sdk_clone(inflater:*const Reference,context:*const native_view_client::ConstructorContext,
        output:*mut Reference)->*mut c_void;
    fn native_layout_inflater_sdk_inflate_attach(inflater: *const Reference, resource: u32,
        root: *const Reference, attach: bool, detached_owner: *const c_void,
        output: *mut ViewObjectResult, transferred: *mut TransferredView) -> *mut c_void;
}

/// An outward inflater lease issued by the original Framework owner.
#[repr(transparent)]
pub struct LayoutInflaterLease(Reference);

impl LayoutInflaterLease {
    /// Reinterprets the original issuer's owned result without replacing its Context.
    ///
    /// # Safety
    /// The reference is the live outward LayoutInflater from its Framework owner.
    pub unsafe fn issue(reference: Reference) -> Self { Self(reference) }

    /// Acquires an independent SDK view of the same callback argument.
    pub fn retain(&self) -> LayoutInflater {
        LayoutInflater::from_lease(Self(self.0.clone()))
    }
}

/// One original inflater and its opaque Context/component/image lease.
#[derive(Clone)]
pub struct LayoutInflater {
    object: Reference,
    // Last: the same original outer Context remains rooted until all resident
    // release code returns. Old Activity results already carry their own root.
    _context_root: Option<Reference>,
}

/// A separate inflater for background construction with the original parent layout parameters.
pub struct DetachedInflater {
    inflater: SharedReference,
    parent: Option<SharedReference>,
    owner: std::thread::ThreadId,
    _context_root: Option<SharedReference>,
}

impl DetachedInflater {
    /// Runs the normal XML inflation without attaching or granting access to the parent View.
    pub fn inflate(&self, resource: u32) -> Result<TransferredView, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let parent = self.parent.as_ref().map_or(std::ptr::null(), |parent| parent.as_reference());
        unsafe {
            let failure = native_layout_inflater_sdk_inflate_attach(self.inflater.as_reference(),
                resource, parent, false, std::ptr::from_ref(&self.owner).cast(),
                std::ptr::null_mut(), output.as_mut_ptr());
            if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
            Ok(output.assume_init())
        }
    }
}
/// Inward member of the same Context/APP graph. It owns the actual cached
/// inflater and Frame Context allocation, not an outward APP root backedge.
#[derive(Clone)]
#[repr(transparent)]
pub struct LayoutInflaterResident(SharedReference);
impl LayoutInflaterResident {
    /// Gets the constructor Context's original inward inflater member.
    pub fn from_context(context: &native_view_client::ConstructorContext) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { native_layout_inflater_sdk_from(context, true, output.as_mut_ptr()) };
        if failure.is_null() {
            // The checked resident issuer owns the original inflater and its inward Context.
            Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Returns the same original inflater Context and its constructor metadata.
    pub fn context(&self)->Result<native_view_client::ConstructorContext,CallbackFailure>{context(self.0.as_reference())}
    /// Clones the resident inflater into an issuer-checked target Context.
    pub fn clone_in_context(&self, context: &native_view_client::ConstructorContext)
        -> Result<LayoutInflater, CallbackFailure> {
        unsafe { clone_context(self.0.as_reference(), context) }
    }
    /// Performs resource inflation with the original Context root held through return.
    pub fn inflate_with_attach(&self,resource:u32,root:Option<&View>,attach:bool)->Result<ViewResult,CallbackFailure>{
        self.outward()?.inflate_with_attach(resource,root,attach)
    }
    /// Issues the original inward Context result at the Framework boundary.
    ///
    /// # Safety
    /// The reference transfers the original cached inflater and its thread-safe
    /// resident ownership. The Context issuer remains responsible for that pair.
    pub unsafe fn issue(reference: Reference) -> Self {
        Self(unsafe { SharedReference::from_owned(reference) })
    }

    /// A real escape retains the same original outer Context, never a base
    /// substituted for the Application or a second inflater/cache.
    pub fn outward(&self) -> Result<LayoutInflater, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { native_layout_inflater_sdk_context(self.0.as_reference(), output.as_mut_ptr(),std::ptr::null_mut()) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(LayoutInflater { object: self.0.clone().into_reference(),
            _context_root: Some(unsafe { output.assume_init() }) })
    }

    /// Holds the original outer Context through inflation, dispatch and release.
    pub fn inflate(&self, resource: u32, root: Option<&View>)
        -> Result<ViewResult, CallbackFailure> {
        self.outward()?.inflate(resource, root)
    }
}
impl LayoutInflater {
    /// Returns this same original inflater's Context constructor facet.
    pub fn context(&self)->Result<native_view_client::ConstructorContext,CallbackFailure>{context(&self.object)}
    /// Clones the original inflater in the issuer-checked target Context.
    pub fn clone_in_context(&self, context: &native_view_client::ConstructorContext)
        -> Result<Self, CallbackFailure> {
        unsafe { clone_context(&self.object, context) }
    }
    /// Original from(Context) at the actual Factory2's argument, including an
    /// XML-created ContextThemeWrapper and its one original inflater cache.
    /// The Context issuer checks its construction thread before any virtual call.
    pub fn from_context(context: &native_view_client::ConstructorContext)
        -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            let error = native_layout_inflater_sdk_from(context, false, output.as_mut_ptr());
            if !error.is_null() { return Err(CallbackFailure::from_owned_handle(error)); }
            Ok(Self::from_lease(LayoutInflaterLease::issue(output.assume_init())))
        }
    }

    /// Original resource overload with explicit attachToRoot, not a client-side
    /// hierarchy edit or constructor emulation.
    pub fn inflate_with_attach(&self, resource: u32, root: Option<&View>, attach: bool)
        -> Result<ViewResult, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let parent = root.map_or(std::ptr::null(), |view| view.as_reference());
        unsafe {
            let failure = native_layout_inflater_sdk_inflate_attach(&self.object, resource, parent,
                attach, std::ptr::null(), output.as_mut_ptr(), std::ptr::null_mut());
            if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }

    /// Prepares this inflater for detached worker construction for the calling
    /// UI thread. The retained parent is used only by that inflation.
    pub fn into_background_inflation(self, parent: Option<&View<'static>>) -> DetachedInflater {
        // The owner-issued outward inflater and parent use thread-safe retirement.
        let inflater = unsafe { SharedReference::from_owned(self.object) };
        let parent = parent.map(|view| unsafe { SharedReference::from_owned(view.as_reference().clone()) });
        let context_root = self._context_root.map(|context| unsafe { SharedReference::from_owned(context) });
        DetachedInflater { inflater, parent, owner: std::thread::current().id(), _context_root: context_root }
    }
    /// Adopts the original outward Window or Fragment lease issued by Framework.
    pub fn from_lease(lease: LayoutInflaterLease) -> Self {
        Self { object: lease.0, _context_root: None }
    }

    /// Original inflate(resource, root), not a client-side XML constructor or snapshot.
    pub fn inflate(&self, resource: u32, root: Option<&View>)
        -> Result<ViewResult, CallbackFailure> {
        unsafe {
            let mut output = MaybeUninit::uninit();
            let failure = native_layout_inflater_sdk_inflate(&self.object, resource,
                root.map_or(std::ptr::null(), |view| view.as_reference() as *const Reference),
                output.as_mut_ptr());
            if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }
}

fn context(inflater:&Reference)->Result<native_view_client::ConstructorContext,CallbackFailure>{
    let mut output=MaybeUninit::uninit();
    let failure=unsafe{native_layout_inflater_sdk_context(inflater,std::ptr::null_mut(),output.as_mut_ptr())};
    if failure.is_null(){Ok(unsafe{output.assume_init()})}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
unsafe fn clone_context(inflater:&Reference,context:&native_view_client::ConstructorContext)->Result<LayoutInflater,CallbackFailure>{
    let mut output=MaybeUninit::uninit();let failure=native_layout_inflater_sdk_clone(inflater,context,output.as_mut_ptr());
    if failure.is_null(){Ok(LayoutInflater::from_lease(LayoutInflaterLease::issue(output.assume_init())))}else{Err(CallbackFailure::from_owned_handle(failure))}
}

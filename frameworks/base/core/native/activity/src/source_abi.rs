// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Inward lifetime metadata issued by the SAME Activity() constructor. This
//! carries no Android field/cache or owner getter, and creates no new symbol.
use native_application_abi::{fields::{ComponentPayloadKind, ComponentPayloadSource},
    ActivityCallbackArgument, Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
#[repr(C)]
#[derive(Clone)]
/// This constructor-issued Activity's inward source and same-allocation field projection.
pub struct Source {
    /// Resident weak metadata of this exact constructor-owned base allocation.
    pub(crate) object: SharedReference,
    /// Promotes only its already-paired complete Activity capability. Null CF
    /// initializes output; nonnull transfers the original failure unchanged.
    pub(crate) root:unsafe extern "C" fn(*const c_void,bool,*mut bool,*mut Reference)->*mut c_void,
    /// Same base/paired callback's resident inward field projection. Retaining
    /// this metadata does not itself keep the Activity alive or touch APP Rc.
    pub(crate) field_source: SharedReference,
    /// Actual ActivityBase allocation identity, independent of metadata leases.
    /// Only compare while the same original component source is live.
    pub(crate) allocation_identity:usize,
}
/// Completed SAME Activity capability for a captured inward field/container
/// transfer. It is MAIN-local and never stored back in the Activity's fields.
pub struct FieldStoreRoot {
    source: Reference,
    _main: std::marker::PhantomData<std::rc::Rc<()>>,
}
impl FieldStoreRoot {
    /// Retains the same completed Activity from its original lifecycle callback.
    pub fn from_completed_activity(activity: &ActivityCallbackArgument) -> Self {
        Self { source: activity.as_reference().clone(), _main: std::marker::PhantomData }
    }
    /// Same original Component reference for this operation's error transport.
    pub fn as_reference(&self) -> &Reference { &self.source }
}
impl Source {
    /// Same original Activity identity while its enclosing source is live.
    pub fn allocation_identity(&self) -> usize { self.allocation_identity }


    /// Acquire the original Component root at the real inward-store operation.
    /// # Safety
    /// Original MAIN owner; keep it through temporary storage, field commit or
    /// complete error/temporary retirement. This is not a generally callable UI
    /// source or a root that may be retained by the Component's own fields.
    pub unsafe fn field_store_root(&self) -> Result<FieldStoreRoot, CallbackFailure> {
        Ok(FieldStoreRoot { source: self.rooted()?, _main: std::marker::PhantomData })
    }
    /// The original Activity's inward capture for a listener registration.
    pub fn listener_capture(&self) -> ComponentPayloadSource {
        unsafe { ComponentPayloadSource::from_owner(ComponentPayloadKind::Activity, self.object.clone()) }
    }

    /// Inward component token for listener descriptors' enclosing_activity.
    pub fn field_source(&self)->&Reference { self.field_source.as_reference() }
    /// Resident-only promotion is safe on MODEL/MAIN. No APP Rc, virtual method
    /// or main-local payload is borrowed; the returned source roots the same
    /// original Activity/image through callback and final release RETURN.
    pub fn rooted(&self) -> Result<Reference, CallbackFailure> {
        self.rooted_shared().map(SharedReference::into_reference)
    }
    /// Holds the completed Activity for a worker callback. Use of UI members
    /// still follows the original MAIN owner contract.
    pub fn rooted_shared(&self) -> Result<SharedReference, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut present = false;
        let failure = unsafe { (self.root)(self.object.as_ptr(), true, &mut present, output.as_mut_ptr()) };
        if failure.is_null() {
            assert!(present, "required original component root");
            Ok(unsafe { SharedReference::from_owned(output.assume_init()) })
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Actual WeakReference.get on this same Activity allocation. Only actual
    /// retirement returns None; failed field-root admission retains its CF.
    pub fn try_rooted(&self)->Result<Option<Reference>,CallbackFailure>{
        let mut output=MaybeUninit::uninit();let mut present=false;
        let failure=unsafe{(self.root)(self.object.as_ptr(),false,&mut present,output.as_mut_ptr())};
        if failure.is_null(){Ok(present.then(||unsafe{output.assume_init()}))}
        else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
}

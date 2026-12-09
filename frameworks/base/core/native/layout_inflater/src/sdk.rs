// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/LayoutInflater.java
// Copyright (C) 2007 The Android Open Source Project

//! Public LayoutInflater resource overload on its same original object and cursor.
use crate::native_layout_inflater::{LayoutInflaterReference, LayoutInflaterResidentReference};
use crate::native_view::object_abi::{Object, TransferredView};
use crate::native_view::{object_owner, ViewReference};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

// API: M:android.view.LayoutInflater#inflate(int,android.view.ViewGroup)
pub(super) unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<LayoutInflaterReference>());
}
// API: M:android.view.LayoutInflater#inflate(int,android.view.ViewGroup)
pub(super) unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<LayoutInflaterReference>()));
}

// API: M:android.view.LayoutInflater#from(android.content.Context)
pub(super) unsafe extern "C" fn retain_resident(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<LayoutInflaterResidentReference>());
}
// API: M:android.view.LayoutInflater#from(android.content.Context)
pub(super) unsafe extern "C" fn release_resident(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<LayoutInflaterResidentReference>()));
}

/// Original mContext, not the attached base substituted for its outer object.
/// The SDK uses this real getter to root the same outward inflater projection.
/// # Safety
/// The live receiver is issued by this same owner and output is exclusively
/// writable uninitialized storage. Failure leaves that output untouched.
// API: M:android.view.LayoutInflater#getContext()
#[no_mangle]
pub unsafe extern "C" fn native_layout_inflater_sdk_context(reference: *const Reference,
    output: *mut Reference,constructor:*mut crate::native_view::object_abi::ConstructorContext) -> *mut c_void {
    let result = (|| {
        let reference = reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (context,object)=if let Some(inflater) = LayoutInflaterResidentReference::from_borrowed_reference(reference) {
            let context=inflater.inflater.context.rooted()?;
            let root=context.retained_context()?;
            (context,root)
        } else {
            let inflater=LayoutInflaterReference::from_borrowed_reference(reference)
                .ok_or_else(|| CallbackFailure::new(InvalidInflaterReceiver))?;
            (inflater.context,inflater.context_object)
        };
        if !constructor.is_null(){constructor.write(crate::native_view::constructor_context::for_inflation(context,object.clone()));}
        Ok::<_,CallbackFailure>(object.into_reference())
    })();
    match result {
        Ok(context) => { if !output.is_null(){output.write(context);} std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}

/// Original inflate(resource, root), including the original root!=null default
/// attachToRoot, same parser finally, constructors and Factory2 dispatch.
/// # Safety
/// Both borrowed objects are valid same-version SDK objects on their original
/// serialized inflation owner. Output receives one owned View lease only on success.
// API: M:android.view.LayoutInflater#inflate(int,android.view.ViewGroup)
#[no_mangle]
pub unsafe extern "C" fn native_layout_inflater_sdk_inflate(inflater: *const Reference,
    resource: u32, root: *const Reference, output: *mut Object) -> *mut c_void {
    match inflate(inflater, resource, root, !root.is_null(), None) {
        Ok(view) => { output.write(object_owner::result(view)); std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

/// Explicit original attachToRoot overload, preserving a detached result with
/// the SAME parent's generated LayoutParams when attachToRoot is false.
/// # Safety
/// `output` is exclusive when `detached_owner` is null. For a handoff, the owner
/// points to the recipient ThreadId, `transferred` is exclusive, and `root`,
/// when present, borrows a View lease with shared retirement.
// API: M:android.view.LayoutInflater#inflate(int,android.view.ViewGroup,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_layout_inflater_sdk_inflate_attach(inflater: *const Reference,
    resource: u32, root: *const Reference, attach: bool,
    detached_owner: *const c_void,
    output: *mut Object, transferred: *mut TransferredView) -> *mut c_void {
    let owner = detached_owner.cast::<std::thread::ThreadId>().as_ref().copied();
    let result = inflate(inflater, resource, root, attach, owner).and_then(|view| {
        if let Some(owner) = owner {
            let parent = root.as_ref().map(|root| SharedReference::from_owned(root.clone()));
            transferred.write(object_owner::hand_off_inflated_view(view, owner, parent)?);
        } else {
            output.write(object_owner::result(view));
        }
        Ok(())
    });
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

unsafe fn inflate(inflater: *const Reference, resource: u32, root: *const Reference,
    attach_to_root: bool, detached_owner: Option<std::thread::ThreadId>) -> Result<ViewReference, CallbackFailure> {
    if attach_to_root && detached_owner.is_some() {
        return Err(CallbackFailure::new(InvalidInflaterRoot));
    }
    let reference = inflater.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let inflater = if let Some(resident) = LayoutInflaterResidentReference::from_borrowed_reference(reference) {
        resident.inflater.reference()?
    } else {
        LayoutInflaterReference::from_borrowed_reference(reference)
            .ok_or_else(|| CallbackFailure::new(InvalidInflaterReceiver))?
    };
    let root = root.as_ref().map(|root| {
        ViewReference::acquire_from_reference(root)?
            .ok_or_else(|| CallbackFailure::new(InvalidInflaterRoot))
    }).transpose()?;
    let inflate = || inflater.inflate(resource, root.clone(), attach_to_root,
        &crate::native_view::ConstructorResources::framework());
    if detached_owner.is_some_and(|owner| owner != std::thread::current().id()) {
        object_owner::during_detached_construction(inflate)
    } else {
        inflate()
    }
}

/// LayoutInflater.from uses the supplied Context's original cached service.
/// The extra same-object projection is constructor/factory argument metadata,
/// not another Context, lookup table, or a Rust-owner ABI exposed to the APP.
/// # Safety
/// Same current Factory2/constructor Context, on its actual synchronous owner;
/// output is initialized only on success.
// API: M:android.view.LayoutInflater#from(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_layout_inflater_sdk_from(
    context: *const crate::native_view::object_abi::ConstructorContext,
    resident:bool,output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let context = context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let arguments = crate::native_view::constructor_context::arguments(context)?;
        let reference=arguments.context.layout_inflater_reference()?;
        if resident{
            let inflater=LayoutInflaterReference::from_borrowed_reference(&reference)
                .ok_or_else(||CallbackFailure::new(InvalidInflaterReceiver))?;
            Ok::<_,CallbackFailure>(inflater.view_resident_reference())
        }else{Ok(reference)}
    })();
    match result {
        Ok(inflater) => { output.write(inflater); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}

/// Original cloneInContext, preserving copied factories and the new Context.
/// # Safety
/// Same actual inflater/source and target Context. Return is an outward API
/// value; its independent roots retire only after all invocation/release RETURN.
// API: M:android.view.LayoutInflater#cloneInContext(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_layout_inflater_sdk_clone(reference:*const Reference,
    context:*const crate::native_view::object_abi::ConstructorContext,output:*mut Reference)->*mut c_void{
    let result=(||{
        let arguments=crate::native_view::constructor_context::arguments(&*context)?;
        let input=reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let original=if let Some(resident)=LayoutInflaterResidentReference::from_borrowed_reference(input){
            resident.inflater.reference()?
        }else{LayoutInflaterReference::from_borrowed_reference(input).ok_or_else(||CallbackFailure::new(InvalidInflaterReceiver))?};
        let value=original.inflater.clone_in_context(&arguments.context)?;
        Ok::<_,CallbackFailure>(value.reference()?.as_reference())
    })();
    match result{Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}

#[derive(Debug)]
struct InvalidInflaterReceiver;
impl std::fmt::Display for InvalidInflaterReceiver {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("LayoutInflater API receiver is not its original owner-issued SDK object")
    }
}
impl std::error::Error for InvalidInflaterReceiver {}
#[derive(Debug)]
struct InvalidInflaterRoot;
impl std::fmt::Display for InvalidInflaterRoot {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("LayoutInflater root is not its original owner-issued View SDK object")
    }
}
impl std::error::Error for InvalidInflaterRoot {}

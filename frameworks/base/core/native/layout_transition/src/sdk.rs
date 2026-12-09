// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/animation/LayoutTransition.java
// Copyright (C) 2010 The Android Open Source Project

//! Canonical LayoutTransition API references. ViewGroup stores its inward same
//! owner; a public API reference holds the same transition and its listeners.
use crate::native_layout_transition::LayoutTransition;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
struct Lease{owner:Arc<LayoutTransition>}
// API: C:android.animation.LayoutTransition#<init>()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Lease>());}
// API: C:android.animation.LayoutTransition#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Lease>()));}
// API: C:android.animation.LayoutTransition#<init>()
unsafe extern "C" fn retain_member(data:*const c_void){Arc::increment_strong_count(data.cast::<LayoutTransition>());}
// API: C:android.animation.LayoutTransition#<init>()
unsafe extern "C" fn release_member(data:*const c_void){drop(Arc::from_raw(data.cast::<LayoutTransition>()));}
fn member(owner:&Arc<LayoutTransition>)->Reference{
    unsafe { Reference::from_class_parts(Arc::into_raw(owner.clone()).cast(),retain_member,release_member, MEMBER_REFERENCE_CLASS.identity()) }
}
/// Same original object, not a new transition or fixed listener snapshot.
fn reference(owner:Arc<LayoutTransition>)->Reference{
    unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(Lease{owner})).cast(),retain,release, REFERENCE_CLASS.identity()) }
}
/// Typed same-issuer adoption, only while the original public input stays rooted.
/// # Safety
/// Live canonical input; returned Arc is an inward Framework member, not an outward API root.
unsafe fn acquire(value:&Reference)->Result<Arc<LayoutTransition>,CallbackFailure>{
    if value.has_class(MEMBER_REFERENCE_CLASS.identity()){
        Arc::increment_strong_count(value.as_ptr().cast::<LayoutTransition>());
        return Ok(Arc::from_raw(value.as_ptr().cast::<LayoutTransition>()));
    }
    if !value.has_class(REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "LayoutTransition argument has an unpaired allocating issuer")));}
    Ok((*value.as_ptr().cast::<Lease>()).owner.clone())
}
fn result(value:Result<(),CallbackFailure>)->*mut c_void{value.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)}
unsafe fn owner(value:*const Reference)->Result<Arc<LayoutTransition>,CallbackFailure>{
    acquire(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
}
/// Original constructor, including real shared default animators.
/// # Safety
/// Writable exclusive output, only read on success. `member` is true for an
/// APP field store (the field holds the transition), false for a public escape.
// API: C:android.animation.LayoutTransition#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_layout_transition_sdk_new(
    member:bool,output:*mut Reference)->*mut c_void{
    result((||{
        let transition=LayoutTransition::new()?;
        // A declaring APP field stores the same strong member; otherwise this
        // is a public escape with its own outward reference.
        let value=if member{self::member(&transition)}else{reference(transition)};
        output.write(value);Ok(())
    })())
}
/// Original enabled-type field update; unknown type is ignored.
/// # Safety
/// Same canonical retained object on its serialized owner.
// API: M:android.animation.LayoutTransition#enableTransitionType(int)
#[no_mangle]
pub unsafe extern "C" fn native_layout_transition_sdk_enable(value:*const Reference,kind:i32)->*mut c_void{
    result(owner(value).map(|owner|owner.enable_transition_type(kind)))
}
/// Original disabled-type field update.
/// # Safety
/// Same original retained object/owner.
// API: M:android.animation.LayoutTransition#disableTransitionType(int)
#[no_mangle]
pub unsafe extern "C" fn native_layout_transition_sdk_disable(value:*const Reference,kind:i32)->*mut c_void{
    result(owner(value).map(|owner|owner.disable_transition_type(kind)))
}
/// Same original instance field; does not mutate the shared default templates.
/// # Safety
/// Canonical object and null or existing original interpolator API handle.
// API: M:android.animation.LayoutTransition#setInterpolator(int,android.animation.TimeInterpolator)
#[no_mangle]
pub unsafe extern "C" fn native_layout_transition_sdk_interpolator(value:*const Reference,kind:i32,curve:*const c_void)->*mut c_void{
    result((||{
        let owner=owner(value)?;
        let curve=(!curve.is_null()).then(|| native_interpolator_client::Interpolator::from_borrowed_handle(curve));
        owner.set_interpolator(kind,curve);Ok(())
    })())
}
/// Original isRunning reads the three actual running maps.
/// # Safety
/// Same retained object and writable output.
// API: M:android.animation.LayoutTransition#isRunning()
#[no_mangle]
pub unsafe extern "C" fn native_layout_transition_sdk_running(value:*const Reference,output:*mut bool)->*mut c_void{
    result(owner(value).map(|owner|output.write(owner.is_running())))
}
/// Original ViewGroup setter, including previous cancel/remove and new listener.
/// # Safety
/// Actual complete ViewGroup and nullable canonical LayoutTransition.
// API: M:android.view.ViewGroup#setLayoutTransition(android.animation.LayoutTransition)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_set_layout_transition(view:*const Reference,value:*const Reference)->*mut c_void{
    result((||{let view=crate::native_view::acquire_view_reference(view)?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        let allocation=view.allocation()?;
        let group=allocation.inherited_group().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value=value.as_ref().map(|value|acquire(value)).transpose()?;
        group.set_layout_transition(value)
    })())
}
/// Original nullable getter, issuing the SAME owner's outward API root.
/// # Safety
/// Complete original ViewGroup and writable present/output storage.
// API: M:android.view.ViewGroup#getLayoutTransition()
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_get_layout_transition(view:*const Reference,present:*mut bool,output:*mut Reference)->*mut c_void{
    result((||{let view=crate::native_view::acquire_view_reference(view)?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        let allocation=view.allocation()?;
        let group=allocation.inherited_group().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let transition=group.layout_transition();
        if let Some(transition)=transition{output.write(reference(transition));present.write(true);}
        else{present.write(false);}Ok(())
    })())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static MEMBER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

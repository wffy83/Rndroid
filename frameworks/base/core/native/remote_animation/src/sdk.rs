// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RemoteAnimation API values stay in this one Framework owner.
//! SDK envelopes retain the same values; no APP Rust layout is inspected.
use super::{RemoteAnimationAdapter, RemoteAnimationDefinition};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

// API: C:android.view.RemoteAnimationDefinition#<init>()
unsafe extern "C" fn definition_retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<RemoteAnimationDefinition>());
}
// API: C:android.view.RemoteAnimationDefinition#<init>()
unsafe extern "C" fn definition_release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<RemoteAnimationDefinition>()));
}
// API: C:android.view.RemoteAnimationAdapter#<init>(android.view.IRemoteAnimationRunner,long,long)
unsafe extern "C" fn adapter_retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<RemoteAnimationAdapter>());
}
// API: C:android.view.RemoteAnimationAdapter#<init>(android.view.IRemoteAnimationRunner,long,long)
unsafe extern "C" fn adapter_release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<RemoteAnimationAdapter>()));
}

#[derive(Debug)]
struct InvalidRemoteAnimationReference;
impl std::fmt::Display for InvalidRemoteAnimationReference {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("RemoteAnimation API reference does not belong to its Framework owner")
    }
}
impl std::error::Error for InvalidRemoteAnimationReference {}

/// Internal same-owner projection used by Activity's actual API implementation.
/// Null preserves the original nullable argument until ACC's permission/null ordering.
/// No getter, deserialization, package lookup or second map is performed.
/// # Safety
/// Non-null borrows the paired SDK value throughout this synchronous call.
pub unsafe fn definition_from_sdk_reference(reference: *const Reference)
    -> Result<Option<Arc<RemoteAnimationDefinition>>, CallbackFailure> {
    let Some(reference) = reference.as_ref() else { return Ok(None); };
    if !reference.has_class(DEFINITION_REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(InvalidRemoteAnimationReference));
    }
    definition_retain(reference.as_ptr());
    Ok(Some(Arc::from_raw(reference.as_ptr().cast())))
}

/// Retains the original SDK adapter in a same-Framework operation.
/// # Safety
/// The nullable reference is live throughout this borrow.
pub unsafe fn adapter_from_sdk_reference(reference: *const Reference)
    -> Result<Option<Arc<RemoteAnimationAdapter>>, CallbackFailure> {
    let Some(reference) = reference.as_ref() else { return Ok(None); };
    if !reference.has_class(ADAPTER_REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(InvalidRemoteAnimationReference));
    }
    adapter_retain(reference.as_ptr());
    Ok(Some(Arc::from_raw(reference.as_ptr().cast())))
}

/// Original empty Definition constructor; this is not a registration operation.
/// # Safety
/// output is exclusively writable, and success transfers one actual value reference.
// API: C:android.view.RemoteAnimationDefinition#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_remote_animation_definition_new(output: *mut Reference)
    -> *mut c_void {
    match RemoteAnimationDefinition::new(){
        Ok(value)=>{output.write(unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(),definition_retain,definition_release, DEFINITION_REFERENCE_CLASS.identity()) });std::ptr::null_mut()},
        Err(error)=>error.into_owned_handle(),
    }
}

/// Original Adapter constructor. The native Binder pointer is borrowed, including null.
/// # Safety
/// runner is null or a live Binder API object; output adopts the one constructor value.
/// logical is null or the original Binder owner’s thread-safe logical holder.
// API: C:android.view.RemoteAnimationAdapter#<init>(android.view.IRemoteAnimationRunner,long,long)
#[no_mangle]
pub unsafe extern "C" fn native_remote_animation_adapter_new(runner: *mut c_void,
    duration: i64, delay: i64, snapshot: bool, output: *mut Reference,
    logical:*const Reference) -> *mut c_void {
    let runner = if let Some(logical) = logical.as_ref() {
        Some(super::Runner::Logical(SharedReference::from_owned(logical.clone())))
    } else {
        if !runner.is_null(){
            extern "C"{fn AIBinder_incStrong(value:*mut binder::unstable_api::AIBinder);}
            AIBinder_incStrong(runner.cast());
        }
        binder::unstable_api::new_spibinder(runner.cast()).map(super::Runner::Native)
    };
    output.write(unsafe { Reference::from_class_parts( Arc::into_raw(RemoteAnimationAdapter::with_runner(
        runner, duration, delay, snapshot,None)).cast(), adapter_retain, adapter_release, ADAPTER_REFERENCE_CLASS.identity()) });
    std::ptr::null_mut()
}

/// Original addRemoteAnimation. A null Adapter remains a null field, not a default runner.
/// # Safety
/// Both argument envelopes are borrowed paired SDK values through this synchronous call.
// API: M:android.view.RemoteAnimationDefinition#addRemoteAnimation(int,int,android.view.RemoteAnimationAdapter)
#[no_mangle]
pub unsafe extern "C" fn native_remote_animation_definition_add(definition: *const Reference,
    transition: i32, activity_type: i32, value: *const Reference) -> *mut c_void {
    let result = (|| {
        let definition = definition_from_sdk_reference(definition)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value = adapter_from_sdk_reference(value)?;
        definition.add_remote_animation(transition, activity_type, value)?;
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static ADAPTER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static DEFINITION_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

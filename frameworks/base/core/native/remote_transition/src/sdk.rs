// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/window/RemoteTransition.java
// Copyright (C) 2021 The Android Open Source Project

//! Actual constructor/field API boundary over the original Frame values.
use super::*;
use binder::binder_impl::BorrowedParcel;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
type Result<T>=std::result::Result<T,CallbackFailure>;
// API: C:android.window.RemoteTransition#<init>(android.window.IRemoteTransition,android.app.IApplicationThread,String)
unsafe extern "C" fn retain_remote(data:*const c_void){Arc::<RemoteTransition>::increment_strong_count(data.cast());}
// API: C:android.window.RemoteTransition#<init>(android.window.IRemoteTransition,android.app.IApplicationThread,String)
unsafe extern "C" fn release_remote(data:*const c_void){drop(Arc::<RemoteTransition>::from_raw(data.cast()));}
// API: C:android.window.TransitionFilter#<init>()
unsafe extern "C" fn retain_filter(data:*const c_void){Arc::<Mutex<TransitionFilter>>::increment_strong_count(data.cast());}
// API: C:android.window.TransitionFilter#<init>()
unsafe extern "C" fn release_filter(data:*const c_void){drop(Arc::<Mutex<TransitionFilter>>::from_raw(data.cast()));}
// API: C:android.window.TransitionFilter.Requirement#<init>()
unsafe extern "C" fn retain_requirement(data:*const c_void){Arc::<Mutex<Requirement>>::increment_strong_count(data.cast());}
// API: C:android.window.TransitionFilter.Requirement#<init>()
unsafe extern "C" fn release_requirement(data:*const c_void){drop(Arc::<Mutex<Requirement>>::from_raw(data.cast()));}
unsafe fn binder(value:*mut binder::unstable_api::AIBinder)->Option<SpIBinder>{
    extern "C"{fn AIBinder_incStrong(value:*mut binder::unstable_api::AIBinder);}
    if value.is_null(){None}else{AIBinder_incStrong(value);binder::unstable_api::new_spibinder(value)}
}
fn finish(result:Result<()>)->*mut c_void{result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)}
/// Retains the same filter for an original Framework consumer.
/// # Safety
/// The producer's opaque filter reference is live across this retain.
pub unsafe fn retain_transition_filter(value:*const Reference)->Result<Arc<Mutex<TransitionFilter>>>{
    let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(FILTER_REFERENCE_CLASS.identity()){
        return Err(native_throwable_sdk::class_cast_message(None));}
    Arc::<Mutex<TransitionFilter>>::increment_strong_count(value.as_ptr().cast());Ok(Arc::from_raw(value.as_ptr().cast()))
}
unsafe fn remote(value: &Reference) -> Result<&RemoteTransition> {
    if !value.has_class(REMOTE_REFERENCE_CLASS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Ok(&*value.as_ptr().cast())
}

/// Retains the same RemoteTransition allocation handed out by this owner.
/// # Safety
/// The nullable reference is live throughout the borrow.
pub unsafe fn retain_remote_transition(value: *const Reference) -> Result<Option<Arc<RemoteTransition>>> {
    let Some(value) = value.as_ref() else { return Ok(None); };
    remote(value)?;
    retain_remote(value.as_ptr());
    Ok(Some(Arc::from_raw(value.as_ptr().cast())))
}

impl RemoteTransition {
    /// Same original allocating object for a reached Framework getter.
    pub fn sdk_values(self: &Arc<Self>) -> (Reference, u64, i32) {
        let identity = Arc::as_ptr(self) as usize;
        let reference = unsafe { Reference::from_class_parts( Arc::into_raw(self.clone()).cast(), retain_remote,
            release_remote, REMOTE_REFERENCE_CLASS.identity()) };
        (reference, identity as u64, identity as u32 as i32)
    }
}

unsafe fn write_remote_result(value: RemoteTransition, output: *mut Reference,
    identity: *mut u64, hash: *mut i32) {
    let (reference, object_identity, object_hash) = Arc::new(value).sdk_values();
    identity.write(object_identity);
    hash.write(object_hash);
    output.write(reference);
}

/// # Safety
/// Same retained RemoteTransition and writable Parcel loans for this call.
// API: M:android.window.RemoteTransition#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_remote_transition_sdk_write(value: *const Reference,
    parcel: *mut c_void) -> *mut c_void {
    finish((|| {
        let mut parcel = BorrowedParcel::from_raw(parcel.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        remote(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?.write(&mut parcel)
    })())
}

/// # Safety
/// The Parcel is readable and the output slots are exclusively writable.
// API: F:android.window.RemoteTransition#CREATOR
#[no_mangle]
pub unsafe extern "C" fn native_remote_transition_sdk_read(parcel: *const c_void,
    output: *mut Reference, identity: *mut u64, hash: *mut i32) -> *mut c_void {
    finish((|| {
        let parcel = BorrowedParcel::from_raw(parcel.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        write_remote_result(RemoteTransition::read(&parcel)?, output, identity, hash);
        Ok(())
    })())
}

/// # Safety
/// Same retained RemoteTransition and exclusive owned Binder output.
// API: M:android.window.RemoteTransition#asBinder()
#[no_mangle]
pub unsafe extern "C" fn native_remote_transition_sdk_binder(value: *const Reference,
    output: *mut *mut binder::unstable_api::AIBinder) -> *mut c_void {
    finish((|| {
        let peer = remote(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?.binder()?;
        output.write(peer.as_raw());
        std::mem::forget(peer);
        Ok(())
    })())
}

/// # Safety
/// Same retained TransitionFilter and writable Parcel.
// API: M:android.window.TransitionFilter#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_transition_filter_sdk_write(value: *const Reference,
    parcel: *mut c_void) -> *mut c_void {
    finish((|| {
        let mut parcel = BorrowedParcel::from_raw(parcel.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value = retain_transition_filter(value)?;
        let fields = value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.write(&mut parcel)
    })())
}

/// # Safety
/// Readable Parcel and exclusive output for the one reconstructed filter.
// API: F:android.window.TransitionFilter#CREATOR
#[no_mangle]
pub unsafe extern "C" fn native_transition_filter_sdk_read(parcel: *const c_void,
    output: *mut Reference) -> *mut c_void {
    finish((|| {
        let parcel = BorrowedParcel::from_raw(parcel.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value = TransitionFilter::read(&parcel)?;
        output.write(unsafe { Reference::from_class_parts( Arc::into_raw(Arc::new(Mutex::new(value))).cast(),
            retain_filter, release_filter, FILTER_REFERENCE_CLASS.identity()) });
        Ok(())
    })())
}
unsafe fn requirement(value:*const Reference)->Result<Arc<Mutex<Requirement>>>{
    let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REQUIREMENT_REFERENCE_CLASS.identity()){
        return Err(native_throwable_sdk::class_cast_message(None));}
    Arc::<Mutex<Requirement>>::increment_strong_count(value.as_ptr().cast());Ok(Arc::from_raw(value.as_ptr().cast()))
}
/// # Safety
/// Borrowed Binder/String arguments; all outputs are initialized only on success.
// API: C:android.window.RemoteTransition#<init>(android.window.IRemoteTransition,android.app.IApplicationThread,String)
#[no_mangle]
pub unsafe extern "C" fn native_remote_transition_sdk_new(remote:*mut binder::unstable_api::AIBinder,
    thread:*mut binder::unstable_api::AIBinder,name:*const u16,length:usize,present:bool,
    output:*mut Reference,identity:*mut u64,hash:*mut i32,logical:*const SharedReference)->*mut c_void{
    finish((||{
        let remote=if let Some(logical)=logical.as_ref(){RemoteEndpoint::Logical(logical.clone())}else{
            RemoteEndpoint::Native(binder(remote).ok_or_else(native_throwable_sdk::null_pointer_failure)?)};
        let app_thread=binder(thread);
        let debug_name=if present{let text=if length==0{&[]}else{std::slice::from_raw_parts(name,length)};
            let mut value=Vec::new();value.try_reserve_exact(length).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            value.extend_from_slice(text);Some(value)}else{None};
        write_remote_result(RemoteTransition { remote, app_thread, debug_name }, output, identity, hash);
        Ok(())
    })())
}
/// # Safety
/// Exclusive writable output for the original empty constructor.
// API: C:android.window.TransitionFilter#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_transition_filter_sdk_new(output:*mut Reference){
    output.write(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(Mutex::new(TransitionFilter::default()))).cast(),
        retain_filter,release_filter, FILTER_REFERENCE_CLASS.identity()) });
}
/// # Safety
/// Exclusive writable output; default mMustBeIndependent is true, not false.
// API: C:android.window.TransitionFilter.Requirement#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_transition_requirement_sdk_new(output:*mut Reference){
    output.write(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(Mutex::new(Requirement::default()))).cast(),
        retain_requirement,release_requirement, REQUIREMENT_REFERENCE_CLASS.identity()) });
}
/// # Safety
/// Same original object and primitive field value.
// API: F:android.window.TransitionFilter#mNotFlags
#[no_mangle]
pub unsafe extern "C" fn native_transition_filter_sdk_not_flags(value:*const Reference,flags:i32)->*mut c_void{
    finish((||{retain_transition_filter(value)?.lock().unwrap_or_else(std::sync::PoisonError::into_inner).not_flags=flags;Ok(())})())
}
/// # Safety
/// Same original nullable array and nullable Requirement object references.
// API: F:android.window.TransitionFilter#mRequirements
#[no_mangle]
pub unsafe extern "C" fn native_transition_filter_sdk_requirements(value:*const Reference,
    input:*const *const Reference,count:usize,present:bool,
    construct:Option<unsafe extern "C" fn(*mut c_void,usize,*mut Reference)->*mut c_void>,context:*mut c_void)->*mut c_void{
    finish((||{
        let value=retain_transition_filter(value)?;
        let incoming=if !present{None}else{
            let mut elements=Vec::new();elements.try_reserve_exact(count).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            if let Some(construct)=construct{
                for index in 0..count{let mut out=std::mem::MaybeUninit::uninit();
                    let error=construct(context,index,out.as_mut_ptr());
                    if !error.is_null(){return Err(CallbackFailure::from_owned_handle(error));}
                    let out=out.assume_init();elements.push(Some(requirement(&out)?));}
            }else{let refs=if count==0{&[]}else{std::slice::from_raw_parts(input,count)};
                for item in refs{elements.push(if item.is_null(){None}else{Some(requirement(*item)?)});}}
            Some(Arc::new(elements))};
        let old={let mut fields=value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut fields.requirements,incoming)};drop(old);Ok(())
    })())
}
/// # Safety
/// Same Requirement and selected real public int field, with no callback.
// API: F:android.window.TransitionFilter.Requirement#mActivityType, F:android.window.TransitionFilter.Requirement#mOrder
#[no_mangle]
pub unsafe extern "C" fn native_transition_requirement_sdk_int(value:*const Reference,field:u32,input:i32)->*mut c_void{
    finish((||{
        let value=requirement(value)?;let mut fields=value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match field{0=>fields.activity_type=input,1=>fields.order=input,_=>return Err(native_throwable_sdk::illegal_argument_message(None))};Ok(())
    })())
}
/// # Safety
/// Same nullable ComponentName field loan, retained before this API returns.
// API: F:android.window.TransitionFilter.Requirement#mTopActivity
#[no_mangle]
pub unsafe extern "C" fn native_transition_requirement_sdk_top(value:*const Reference,input:*const Reference)->*mut c_void{
    finish((||{let value=requirement(value)?;
        let incoming=input.as_ref().map(|input|ComponentReference::from_borrowed_reference(input)).transpose()?;
        let old={let mut fields=value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut fields.top_activity,incoming)};drop(old);Ok(())})())
}
/// # Safety
/// Same original nullable int[] assignment; length zero is not null.
// API: F:android.window.TransitionFilter.Requirement#mModes
#[no_mangle]
pub unsafe extern "C" fn native_transition_requirement_sdk_modes(value:*const Reference,
    input:*const i32,count:usize,present:bool)->*mut c_void{
    finish((||{let value=requirement(value)?;
        let incoming=if !present{None}else{let input=if count==0{&[]}else{std::slice::from_raw_parts(input,count)};
            let mut values=Vec::new();values.try_reserve_exact(count).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            values.extend_from_slice(input);Some(Arc::new(values))};
        let old={let mut fields=value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut fields.modes,incoming)};drop(old);Ok(())})())
}

static FILTER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static REMOTE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static REQUIREMENT_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

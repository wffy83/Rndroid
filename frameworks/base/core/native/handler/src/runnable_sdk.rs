// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Handler.java
// Copyright (C) 2006 The Android Open Source Project

//! Handler's original public-Message post/send compilation fragment.
//! It folds into the same Framework as Message/Runtime; no second pool/queue/DSO.
pub use native_handler_runtime::runnable_abi;
use runnable_abi::Runnable;
use native_application_abi::{Reference, SharedReference, SourceLease};
use native_handler_runtime::{CallbackFailure,CallbackToken};
use crate::native_handler_runtime_owner::OwnerLocalValue;
use crate::native_message::RustMessageCallback;
use std::{ffi::c_void,sync::Arc};

unsafe fn capture_object(input:&runnable_abi::Object,source:&Reference)
    ->Result<Arc<dyn crate::native_message::RustMessageObject>,CallbackFailure>{
    crate::native_message::capture_original_object(input,source)
}
struct LocalRunnable {
    instance:Reference,
    run:unsafe extern "C" fn(*const c_void)->*mut c_void,
}
struct PostedRunnable {
    token:CallbackToken,
    class_name:Option<Vec<u16>>,
    instance:RunnableInstance,
    // Actual full enclosing Activity, not a View or just its image.
    source:SharedReference,
}
enum RunnableInstance {
    Local(OwnerLocalValue<LocalRunnable>),
    Shared {
        instance: SharedReference,
        run: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    },
}
impl RustMessageCallback for PostedRunnable {
    fn identity(&self)->CallbackToken{self.token}
    fn class_name_utf16(&self)->Option<Vec<u16>>{self.class_name.clone()}
    unsafe fn run(&self)->Result<(),CallbackFailure>{
        let failure = match &self.instance {
            RunnableInstance::Local(local) => local.with(|value| {
                (value.run)(value.instance.as_ptr())
            }).map_err(CallbackFailure::new)?,
            RunnableInstance::Shared { instance, run } => run(instance.as_ptr()),
        };
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    }
}

unsafe fn capture(input:&Runnable,source:&Reference)->Result<Arc<dyn RustMessageCallback>,CallbackFailure>{
    if input.instance.as_ptr().is_null()||input.callback_token==0{
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
            "NativeBoundary: Runnable lacks its original instance/identity")));
    }
    let instance = if input.owner_local {
        let value = LocalRunnable { instance: input.instance.clone(), run: input.run };
        let source = SourceLease::from_reference(source.clone());
        RunnableInstance::Local(OwnerLocalValue::bind(value, Some(source))
            .map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?)
    } else {
        RunnableInstance::Shared {
            instance: SharedReference::from_owned(input.instance.clone()),
            run: input.run,
        }
    };
    Ok(Arc::new(PostedRunnable{token:CallbackToken::from_raw(input.callback_token),
        class_name:if input.class_name_length==0{None}else{
            Some(std::slice::from_raw_parts(input.class_name,input.class_name_length).to_vec())},
        instance,source:SharedReference::from_owned(source.clone())}))
}

/// Original Handler.post(Runnable), using the same public Message pool/fields
/// as postAtFront. A null Runnable is a real null mCallback, not a no-op lambda.
/// # Safety
/// Same live public Handler/full source; descriptor's declared transport must
/// match its actual instance operations and original owner. Output is writable.
// API: M:android.os.Handler#post(Runnable)
#[no_mangle]
pub unsafe extern "C" fn native_handler_sdk_post(handler:*const c_void,
    runnable:*const Runnable,source:*const Reference,accepted:*mut bool)->*mut c_void{
    let result=(||{
        let handler = native_handler_runtime::Handler::from_owned_native_handle(owned_handler(handler));
        accepted.write(post_runnable(handler, runnable.as_ref(), &*source)?);
        Ok(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original Handler.post with its ordinary Message pool and callback source.
///
/// # Safety
/// The Runnable and enclosing source use their original owner-issued lifetime
/// operations. Local callbacks must be admitted on their original Looper.
pub unsafe fn post_runnable(handler: native_handler_runtime::Handler, runnable: Option<&Runnable>,
    source: &Reference) -> Result<bool, CallbackFailure>
{
    let callback = runnable.map(|input| capture(input, source)).transpose()?;
    let handler = crate::native_handler_runtime_owner::handler_with_source_lease(
        handler.into_owned_native_handle(), SourceLease::from_reference(source.clone()));
    post_message_delayed(handler, callback, 0)
}

/// Original Handler.postDelayed, sharing Message.obtain/mCallback, delay clamp,
/// same runtime clock, rejection and recycle with the normal public post path.
/// # Safety
/// Same live public Handler, original Runnable and complete independent source.
// API: M:android.os.Handler#postDelayed(Runnable,long)
#[no_mangle]
pub unsafe extern "C" fn native_handler_sdk_post_delayed(handler:*const c_void,
    runnable:*const Runnable,delay:i64,source:*const Reference,accepted:*mut bool)->*mut c_void{
    let result=(||{
        let source=&*source;
        let callback=runnable.as_ref().map(|input|capture(input,source)).transpose()?;
        let handler=crate::native_handler_runtime_owner::handler_with_source_lease(owned_handler(handler),
            SourceLease::from_reference(source.clone()));
        accepted.write(post_message_delayed(handler,callback,delay)?);Ok(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original getPostMessage(Runnable,Object): obtain -> obj -> callback, then
/// sendMessageAtTime at the caller's unchanged absolute uptime. This is not
/// just queue matching metadata: the SAME Object is held in Message.obj and
/// read by its original identity/toString/Parcel check and recycle machinery.
/// # Safety
/// Live same public Handler/full source; actual Send Object and local/shared
/// Runnable operations, with independently resident code through release RETURN.
// API: M:android.os.Handler#postAtTime(Runnable,Object,long)
#[no_mangle]
pub unsafe extern "C" fn native_handler_sdk_post_at_time(handler:*const c_void,
    runnable:*const Runnable,object:*const runnable_abi::Object,uptime:u64,
    source:*const Reference,accepted:*mut bool)->*mut c_void{
    let result=(||{
        let message=crate::native_message::obtain_with_callback(None);
        let source=&*source;
        let object=object.as_ref().map(|input|capture_object(input,source)).transpose()?;
        message.set_rust_object(object);
        let callback=runnable.as_ref().map(|input|capture(input,source)).transpose()?;
        message.set_callback(callback);
        let handler=crate::native_handler_runtime_owner::handler_with_source_lease(owned_handler(handler),SourceLease::from_reference(source.clone()));
        let sent=crate::native_message::send_to_handler_at_time(message.as_raw(),handler,uptime)
            .map_err(|failure|CallbackFailure::from_owned_handle(failure))?;
        accepted.write(sent);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Same getPostMessage(Runnable) and sendMessageDelayed original component pair.
/// Null is the original null Message.callback, not an artificial no-op Runnable.
/// # Safety
/// Handler transfers one canonical owned public SDK handle. Actual callback
/// access stays on its original owner and retains its independent code/source.
pub unsafe fn post_message_delayed(owned_handler:*const c_void,
    callback:Option<Arc<dyn RustMessageCallback>>,delay:i64)->Result<bool,CallbackFailure>{
    let message=crate::native_message::obtain_with_callback(callback);
    crate::native_message::send_to_handler_delayed(message.as_raw(),owned_handler,delay)
        .map_err(|failure|CallbackFailure::from_owned_handle(failure))
}
/// Same getPostMessage and sendMessageAtFrontOfQueue, with the original zero
/// sentinel and public Message in-use/field/pool/observer/recycle lifecycle.
/// # Safety
/// Same ownership/callback contract as post_message_delayed.
pub unsafe fn post_message_at_front(owned_handler:*const c_void,
    callback:Option<Arc<dyn RustMessageCallback>>)->Result<bool,CallbackFailure>{
    let message=crate::native_message::obtain_with_callback(callback);
    crate::native_message::send_to_handler_at_front(message.as_raw(),owned_handler)
        .map_err(|failure|CallbackFailure::from_owned_handle(failure))
}
unsafe fn owned_handler(handler:*const c_void)->*const c_void{
    Arc::increment_strong_count(handler.cast::<crate::native_handler_runtime_owner::Handler>());
    handler
}

/// Same Message.obtain(Handler,Runnable): original POOL first, target second,
/// callback third. This compilation fragment only breaks the existing crate
/// construction cycle; Message still owns all fields, roots and recycling.
/// # Safety
/// Transfers one nullable canonical public Handler handle. Callback/source are
/// paired borrowed inputs with their truthful original Looper/shared contract.
// API: M:android.os.Message#obtain(android.os.Handler,Runnable)
#[no_mangle]
pub unsafe extern "C" fn native_message_sdk_obtain_with_runnable(owned_target:*const c_void,
    runnable:*const Runnable,source:*const Reference,output:*mut *const c_void)->*mut c_void{
    let result=(||{
        let message=crate::native_message::obtain_with_callback(None);
        let source=&*source;
        let target = if owned_target.is_null() {
            None
        } else {
            Some(native_handler_runtime::Handler::from_owned_native_handle(
                crate::native_handler_runtime_owner::handler_with_source_lease(
                    owned_target, SourceLease::from_reference(source.clone()))))
        };
        message.set_owned_target(target);
        let callback = runnable.as_ref().map(|input| capture(input, source)).transpose()?;
        message.set_callback(callback);
        output.write(message.into_raw());
        Ok::<_, CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original sendEmptyMessageAtTime: obtain from the SAME public pool, set what,
/// then send that Message at the caller's unchanged absolute uptime.
/// # Safety
/// Transfers one canonical public Handler, including its original source.
pub unsafe fn send_empty_message_at_time(owned_handler:*const c_void,what:i32,
    uptime:u64)->Result<bool,CallbackFailure>{
    let message=crate::native_message::obtain_with_callback(None);
    message.set_what(what);
    crate::native_message::send_to_handler_at_time(message.as_raw(),owned_handler,uptime)
        .map_err(|failure|CallbackFailure::from_owned_handle(failure))
}

/// Original sendEmptyMessage -> sendEmptyMessageDelayed(0): same pool/what/
/// target admission and recycle, with its actual escaping enclosing source.
/// # Safety
/// Handler and source borrow the original allocations through this call; source
/// independently covers callback invocation and final callback release RETURN.
// API: M:android.os.Handler#sendEmptyMessage(int)
#[no_mangle]
pub unsafe extern "C" fn native_handler_sdk_send_empty_message(handler:*const c_void,what:i32,
    source:*const Reference,accepted:*mut bool)->*mut c_void{
    let result=(||{
        let message=crate::native_message::obtain_with_callback(None);
        message.set_what(what);
        let target=crate::native_handler_runtime_owner::handler_with_source_lease(owned_handler(handler),
            SourceLease::from_reference((*source).clone()));
        let target = native_handler_runtime::Handler::from_owned_native_handle(target);
        let sent = message.send_delayed(target, 0)?;
        accepted.write(sent);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Live original Handler and complete enclosing source, with writable output.
/// An owner-local descriptor is borrowed on the Handler's Looper. The call
/// retains its descriptor data before returning.
// API: M:android.os.Handler#postAtFrontOfQueue(Runnable)
#[no_mangle]
pub unsafe extern "C" fn native_handler_sdk_post_at_front(handler:*const c_void,
    runnable:*const Runnable,source:*const Reference,accepted:*mut bool)->*mut c_void{
    let result=(||{
        let source=&*source;
        let callback=runnable.as_ref().map(|input|capture(input,source)).transpose()?;
        let handler=crate::native_handler_runtime_owner::handler_with_source_lease(owned_handler(handler),
            SourceLease::from_reference(source.clone()));
        accepted.write(post_message_at_front(handler,callback)?);Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// SDK Message.send_to_handler calls this actual Handler API, rather than
/// reconstructing incomplete options/lifecycle in every stateless sender.
/// # Safety
/// Both arguments are same resident public objects, borrowed for this call;
/// Message obeys original send/no-later-mutation rules and bool output is writable.
// API: M:android.os.Handler#sendMessage(android.os.Message)
#[no_mangle]
pub unsafe extern "C" fn native_handler_sdk_send_message(handler:*const c_void,
    message:*const c_void,source:*const Reference,accepted:*mut bool)->*mut c_void{
    let handler=match source.as_ref() {
        Some(source)=>crate::native_handler_runtime_owner::handler_with_source_lease(owned_handler(handler),
            SourceLease::from_reference(source.clone())),
        None=>owned_handler(handler),
    };
    match crate::native_message::send_to_handler_delayed(message,handler,0){
        Ok(value)=>{accepted.write(value);std::ptr::null_mut()},
        Err(original)=>original,
    }
}

/// Sends the caller's live original Message through its original delayed queue path.
/// # Safety
/// Handler and Message are live canonical SDK owner objects. The output is writable.
// API: M:android.os.Handler#sendMessageDelayed(android.os.Message,long)
#[no_mangle]
pub unsafe extern "C" fn native_handler_sdk_send_message_delayed(handler: *const c_void,
    message: *const c_void, delay: i64, accepted: *mut bool) -> *mut c_void {
    match crate::native_message::send_to_handler_delayed(message, owned_handler(handler), delay) {
        Ok(value) => { accepted.write(value); std::ptr::null_mut() }
        Err(failure) => failure,
    }
}

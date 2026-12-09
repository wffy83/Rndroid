// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Message.java
// Copyright (C) 2006 The Android Open Source Project

//! Same Message.obj descriptor for public Message fields and Handler.post tokens.
//! Object identity and the original allocation are never replaced by this lease.
use super::*;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::runnable_abi::Object;

/// instance / member / original object allocation / final Message.obj or outward object release.
/// to_string / borrowed operation / instance's original method / source's final release return.
/// source / outward loan / complete supplying owner and code / after instance release returns.
/// _object_source / outward loan / original descriptor's independent owner / same boundary.
struct OriginalObject {
    instance:SharedReference,
    to_string:unsafe extern "C" fn(*const c_void,*mut c_void,
        unsafe extern "C" fn(*mut c_void,*const u16,usize))->*mut c_void,
    identity:native_handler_runtime::ObjectToken,
    source:SharedReference,
    _object_source:SharedReference,
}
impl RustMessageObject for OriginalObject {
    fn as_any(&self)->&dyn Any{self}
    fn identity(&self)->native_handler_runtime::ObjectToken{self.identity}
    unsafe fn to_string_utf16(&self)->Result<Option<Vec<u16>>,CallbackFailure>{
        struct Output{value:Option<Vec<u16>>,allocation_failed:bool}
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn emit(context:*mut c_void,text:*const u16,length:usize){
            let output=&mut *context.cast::<Output>();let mut value=Vec::new();
            if value.try_reserve_exact(length).is_err(){output.allocation_failed=true;return;}
            if length!=0{value.extend_from_slice(std::slice::from_raw_parts(text,length));}
            output.value=Some(value);
        }
        let mut output=Output{value:None,allocation_failed:false};
        let failure=(self.to_string)(self.instance.as_ptr(),(&mut output as *mut Output).cast(),emit);
        if !failure.is_null(){return Err(CallbackFailure::from_owned_handle(failure));}
        if output.allocation_failed{return Err(native_throwable_sdk::out_of_memory_failure());}
        Ok(output.value)
    }
}
/// # Safety
/// Original resident object/identity and independent code/source remain live
/// through invocation and foreign release RETURN. No MAIN Rc may be erased.
pub unsafe fn capture_original_object(input:&Object,source:&Reference)
    ->Result<Arc<dyn RustMessageObject>,CallbackFailure>{
    if input.instance.as_ptr().is_null()||input.identity==0{return Err(CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::InvalidInput,
            "NativeBoundary: Handler Object lacks its original instance/identity")));}
    Ok(Arc::new(OriginalObject {
        instance: SharedReference::from_owned(input.instance.clone()),
        to_string: input.to_string,
        identity: native_handler_runtime::ObjectToken::from_raw(input.identity),
        source: SharedReference::from_owned(source.clone()),
        _object_source: SharedReference::from_owned(input.source.clone()),
    }))
}
// API: F:android.os.Message#obj
unsafe extern "C" fn retain_source(data:*const c_void){Arc::increment_strong_count(data.cast::<Arc<dyn RustMessageObject>>());}
// API: F:android.os.Message#obj
unsafe extern "C" fn release_source(data:*const c_void){drop(Arc::from_raw(data.cast::<Arc<dyn RustMessageObject>>()));}
/// # Safety
/// Same public Message and actual nullable original object, before send.
// API: F:android.os.Message#obj
#[no_mangle]
pub unsafe extern "C" fn native_message_sdk_set_original_object(raw:*const c_void,input:*const Object)->*mut c_void{
    let result=(||{
        let value=input.as_ref().map(|input|capture_original_object(input,&input.source)).transpose()?;
        set_rust_object(raw,value);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same live Message, uninitialized output only written for present=true.
// API: F:android.os.Message#obj
#[no_mangle]
pub unsafe extern "C" fn native_message_sdk_original_object(raw:*const c_void,present:*mut bool,output:*mut Object)->*mut c_void{
    let result=(||{
        let object=message(raw).fields.lock().unwrap().object.clone();
        let Some(object)=object else{present.write(false);return Ok(());};
        let MessageObject::Rust{value,..}=object.as_ref() else{return Err(invalid());};
        let original=value.as_any().downcast_ref::<OriginalObject>().ok_or_else(invalid)?;
        // This separate Frame-owned lease retains the complete old source AND
        // code after the Message is recycled or its obj replaced. It retires
        // only after the returned descriptor's instance release has RETURNed.
        let source=unsafe { Reference::from_raw_parts(Arc::into_raw(Arc::new(value.clone())).cast(),
            retain_source,release_source) };
        output.write(Object{instance:original.instance.clone().into_reference(),identity:original.identity.as_raw(),
            to_string:original.to_string,source});
        present.write(true);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
fn invalid()->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
    "Unpaired: Message.obj is not this original resident object descriptor"))}

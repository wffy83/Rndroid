// Copyright (C) 2015 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/os/ServiceSpecificException.java.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use native_handler_runtime::CallbackFailure;
use native_throwable_print_abi::{self as p,BorrowedException,LocalExceptionReadout};
use native_throwable_sdk::{ConstructorResult,ThrowableReference};
use native_core_oj::native_throwable_text::platform_constructors::exception_fields;
use std::{ffi::c_void,sync::Arc};
/// Holding table: object / member / this same concrete exception / final drop.
pub struct ServiceSpecificException{object:Arc<Object>}
/// Holding table: base / member / original shared RuntimeException fields / drop.
struct Object{base:CallbackFailure,code:i32}
impl ServiceSpecificException{
    /// Original errorCode-only constructor; detailMessage is null.
    pub fn new(code:i32)->Result<Self,CallbackFailure>{Self::with_message(code,None)}
    /// Original code,String constructor; code belongs to this Framework class.
    pub fn with_message(code:i32,message:Option<&[u16]>)->Result<Self,CallbackFailure>{
        Self::new_fields(code,message).map_err(|failure|unsafe{native_throwable_sdk::constructor_failure(failure)})
    }
    /// Original immutable public errorCode field.
    pub fn error_code(&self)->i32{self.object.code}
    /// Original most-derived toString, preserving every UTF-16 code unit.
    pub fn to_string_native(&self)->Result<Vec<u16>,CallbackFailure>{
        native_throwable_sdk::callback_failure_to_string(&self.failure())
    }
    /// Acquires an independent escape of this SAME exception object.
    pub fn failure(&self)->CallbackFailure{Self{object:self.object.clone()}.into_failure()}
    /// Transfers this SAME exception object without another Throwable capture.
    pub fn into_failure(self)->CallbackFailure{unsafe{native_throwable_sdk::constructor_failure(self.into_result())}}
    fn into_result(self)->ConstructorResult{
        let data=Arc::into_raw(self.object).cast_mut().cast();
        ConstructorResult{reference:ThrowableReference{data,retain,release,
            readout:BorrowedException{context:data,operations:OPERATIONS}},failure:std::ptr::null_mut()}
    }
    fn new_fields(code:i32,message:Option<&[u16]>)->Result<Self,ConstructorResult>{
        let result=unsafe{exception_fields(super::declaration("android.os.ServiceSpecificException",true,-8,false),
            super::ExceptionMessage::Direct(message),None,true,true)};
        if !result.failure.is_null(){return Err(result)}
        let base=unsafe{native_throwable_sdk::constructor_failure(result)};
        Ok(Self{object:Arc::new(Object{base,code})})
    }
}
// API: C:android.os.ServiceSpecificException#<init>(int,String)
unsafe extern "C" fn retain(raw:*mut c_void){Arc::increment_strong_count(raw.cast::<Object>())}
// API: C:android.os.ServiceSpecificException#<init>(int,String)
unsafe extern "C" fn release(raw:*mut c_void){drop(Arc::from_raw(raw.cast::<Object>()))}
// API: M:java.lang.Throwable#getMessage()
unsafe extern "C" fn view(raw:*const c_void)->p::leaf::View{
    let object=&*raw.cast::<Object>();
    let readout=native_throwable_sdk::borrowed_readout(&object.base)
        .expect("constructor published only a complete shared Throwable");
    let mut view=readout.root().expect("CoreOj constructor owns original Throwable fields");
    view.format_receiver=raw;view.to_string=Some(format);view
}
// API: M:java.lang.Throwable#printStackTrace()
unsafe extern "C" fn print(raw:*const c_void,target:*const p::PrintStreamOrWriter)->p::CallResult{
    p::native_throwable_print_exception(BorrowedException{context:raw,operations:OPERATIONS},target)
}
// API: M:java.lang.Object#toString()
unsafe extern "C" fn release_string(context:*mut c_void){drop(Box::from_raw(context.cast::<Vec<u16>>()))}
// API: M:java.lang.Object#toString()
unsafe extern "C" fn format(raw:*const c_void)->p::Formatted{
    let object=&*raw.cast::<Object>();
    let root=view(raw);
    let text=(*root.description).text();
    if text.code!=0{return p::formatted_text(text)}
    let mut out=Vec::new();
    let mut decimal=[0u16;11];let mut cursor=decimal.len();let mut magnitude=object.code.unsigned_abs();
    loop{cursor-=1;decimal[cursor]=u16::from(b'0')+(magnitude%10)as u16;
        magnitude/=10;if magnitude==0{break}}
    if object.code<0{cursor-=1;decimal[cursor]=u16::from(b'-')}
    let allocated=out.try_reserve_exact(text.length+8+decimal.len()-cursor).is_ok();
    if allocated{
        if text.length!=0{out.extend_from_slice(std::slice::from_raw_parts(text.units,text.length))}
        out.extend(" (code ".encode_utf16());out.extend_from_slice(&decimal[cursor..]);out.push(41);
    }
    native_throwable_text_abi::native_throwable_text_release(text);
    if !allocated{return p::formatted_text(native_throwable_text_abi::TextResult::failed(2))}
    let text=p::Text{units:out.as_ptr(),length:out.len(),context:Box::into_raw(Box::new(out)).cast(),release:Some(release_string)};
    p::Formatted{text,failure:p::Failure::success(),code:p::FormatCode::Complete}
}
static OPERATIONS:LocalExceptionReadout=LocalExceptionReadout{ print_no_args: None,
    describe:None,print_stack:Some(print),leaf_view:Some(view),root_view:None,get_cause:None,
    unknown_host:false,dead_system:false,thread_death:false,runtime_exception:true,java_error:false,
};
/// Reads only this original producer's code, including transparent lease wrappers.
/// # Safety
/// The borrowed original Throwable remains retained through the read.
pub unsafe fn code_from_readout(original:BorrowedException)->Option<i32>{
    let view=original.root()?;
    if view.to_string.map(|value|value as usize)!=Some(format as usize){return None}
    Some((*view.format_receiver.cast::<Object>()).code)
}
/// # Safety
/// Nullable message is valid for length UTF-16 units; transfers one constructor result.
// API: C:android.os.ServiceSpecificException#<init>(int,String)
#[no_mangle]
pub unsafe extern "C" fn native_service_specific_exception_sdk_new_message(code:i32,message:*const u16,length:usize)->ConstructorResult{
    let message=if message.is_null(){None}else{Some(std::slice::from_raw_parts(message,length))};
    match ServiceSpecificException::new_fields(code,message){Ok(value)=>value.into_result(),Err(original)=>original}
}
/// # Safety
/// Transfers the same code-only constructor result as the original overload.
// API: C:android.os.ServiceSpecificException#<init>(int)
#[no_mangle]
pub unsafe extern "C" fn native_service_specific_exception_sdk_new(code:i32)->ConstructorResult{
    native_service_specific_exception_sdk_new_message(code,std::ptr::null(),0)
}
/// # Safety
/// Original Throwable is retained through this call; output is exclusive. False
/// means its actual producer is not ServiceSpecificException, without a guessed
/// code/class, and is used only at the caller's original instanceof boundary.
// API: F:android.os.ServiceSpecificException#errorCode
#[no_mangle]
pub unsafe extern "C" fn native_service_specific_exception_sdk_error_code(original:BorrowedException,output:*mut i32)->bool{
    match code_from_readout(original){Some(code)=>{output.write(code);true},None=>false}
}

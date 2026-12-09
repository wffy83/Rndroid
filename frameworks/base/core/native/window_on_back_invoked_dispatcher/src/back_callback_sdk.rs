// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original generated Frame Stub; its Android Binder protocol stays in Frame.
#[path="back_callback_abi.rs"]mod abi;
use native_application_abi::Reference;
use native_binder_constructor_abi::{Bytes,Implementation,Method};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
fn bytes(value:&str)->Bytes{Bytes{data:value.as_ptr(),length:value.len()}}
// API: C:android.window.IOnBackInvokedCallback.Stub#<init>()
unsafe extern "C" fn release(data:*mut c_void){drop(Box::from_raw(data.cast::<abi::Override>()));}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn dispatch(data:*mut c_void,code:u32,input:*const c_void,
    _reply:*mut c_void,status:*mut i32)->*mut c_void{
    if !(1..=4).contains(&code){status.write(binder::StatusCode::UNKNOWN_TRANSACTION as i32);return std::ptr::null_mut();}
    let same=&*data.cast::<abi::Override>();
    let result=(||{
        if code==1||code==2{return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "BackMotionEvent positive gesture dispatch is outside cold registration")));}
        let parcel=binder::binder_impl::BorrowedParcel::from_raw(input.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_parcel_owner::enforce_no_data_avail(&parcel)?;
        let failure=(same.invoke)(&same.declaration.object,code);
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    })();
    result.err().map_or(std::ptr::null_mut(),|error|error
        .into_owned_handle())
}
/// # Safety
/// Original constructor-issued callback fields/weak-outer metadata and code.
// API: C:android.window.IOnBackInvokedCallback.Stub#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_back_callback_sdk_new(input:*const abi::Override,class_name:Bytes,
    out:*mut Reference)->*mut c_void{
    let Some(input)=input.as_ref()else{return native_throwable_sdk::null_pointer_failure().into_owned_handle();};
    let names=["onBackStarted","onBackProgressed","onBackCancelled","onBackInvoked"];
    let traces=names.iter().map(|name|format!("AIDL::java::IOnBackInvokedCallback::{name}::server")).collect::<Vec<_>>();
    let methods=names.iter().zip(&traces).enumerate().map(|(index,(name,trace))|
        Method{code:index as u32+1,name:bytes(name),trace:bytes(trace)}).collect::<Vec<_>>();
    let implementation=Implementation{context:Box::into_raw(Box::new(input.clone())).cast(),release,on_transact:dispatch};
    let class=if class_name.length==0{&[]}else{std::slice::from_raw_parts(class_name.data,class_name.length)};
    out.write(crate::native_framework_binder::new_attached_logical(implementation,None,
        b"android.window.IOnBackInvokedCallback",class,&methods,false,Some(&input.declaration)));
    std::ptr::null_mut()
}

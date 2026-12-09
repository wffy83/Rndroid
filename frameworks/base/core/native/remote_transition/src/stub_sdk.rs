// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original generated IRemoteTransition.Stub, separate from its APP/static
//! library overrides and from the one native Binder holder.
use native_application_abi::Reference;
use native_binder_constructor_abi::{Bytes,Declaration,Implementation,Method};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
fn bytes(value:&str)->Bytes{Bytes{data:value.as_ptr(),length:value.len()}}
// API: C:android.window.IRemoteTransition.Stub#<init>()
unsafe extern "C" fn release(data:*mut c_void){drop(Box::from_raw(data.cast::<Declaration>()));}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn transact(_data:*mut c_void,code:u32,_input:*const c_void,
    _reply:*mut c_void,status:*mut i32)->*mut c_void{
    if code!=1&&code!=2{status.write(binder::StatusCode::UNKNOWN_TRANSACTION as i32);return std::ptr::null_mut();}
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        "IRemoteTransition positive start/merge animation is not paired in cold registration")).into_owned_handle()
}
/// # Safety
/// Original local subclass fields/code and correctly paired root callback.
// API: C:android.window.IRemoteTransition.Stub#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_remote_transition_stub_sdk_new(declaration:*const Declaration,
    class_name:Bytes,out:*mut Reference)->*mut c_void{
    let Some(declaration)=declaration.as_ref()else{return native_throwable_sdk::null_pointer_failure().into_owned_handle();};
    let methods=[Method{code:1,name:bytes("startAnimation"),trace:bytes("AIDL::java::IRemoteTransition::startAnimation::server")},
        Method{code:2,name:bytes("mergeAnimation"),trace:bytes("AIDL::java::IRemoteTransition::mergeAnimation::server")}];
    let implementation=Implementation{context:Box::into_raw(Box::new(declaration.clone())).cast(),release,on_transact:transact};
    let class=if class_name.length==0{&[]}else{std::slice::from_raw_parts(class_name.data,class_name.length)};
    out.write(crate::native_framework_binder::new_attached_logical(implementation,None,
        b"android.window.IRemoteTransition",class,&methods,false,Some(declaration)));
    std::ptr::null_mut()
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Frame's generated Stub dispatch. APP supplies only the original override;
//! no Parcel interpretation or generated Binder protocol moves to the APP.
#[path="runner_abi.rs"]mod abi;
use native_application_abi::Reference;
use native_binder_constructor_abi::{Bytes,Implementation,Method};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
fn span(value:&str)->Bytes{Bytes{data:value.as_ptr(),length:value.len()}}
// API: C:android.view.IRemoteAnimationRunner.Stub#<init>()
unsafe extern "C" fn release(data:*mut c_void){drop(Box::from_raw(data.cast::<abi::Override>()));}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn dispatch(data:*mut c_void,code:u32,input:*const c_void,
    _reply:*mut c_void,status:*mut i32)->*mut c_void{
    if code!=1&&code!=2{status.write(binder::StatusCode::UNKNOWN_TRANSACTION as i32);return std::ptr::null_mut();}
    let original=&*data.cast::<abi::Override>();
    let result=(||{
        let parcel=binder::binder_impl::BorrowedParcel::from_raw(input.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if code==1{
            // Real target/animation dispatch is outside this cold registration
            // batch. It is never decoded as an empty array or completed falsely.
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "IRemoteAnimationRunner positive target animation is not paired")));
        }
        crate::native_parcel_owner::enforce_no_data_avail(&parcel)?;
        let failure=(original.cancelled)(&original.declaration.object);
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    })();
    result.err().map_or(std::ptr::null_mut(),|error|error
        .into_owned_handle())
}
/// # Safety
/// Same subclass object/code and correctly paired weak-outer root metadata;
/// writable output receives the one logical Frame Binder, not a native peer.
// API: C:android.view.IRemoteAnimationRunner.Stub#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_remote_animation_runner_sdk_new(input:*const abi::Override,
    class_name:Bytes,out:*mut Reference)->*mut c_void{
    let Some(input)=input.as_ref()else{return native_throwable_sdk::null_pointer_failure().into_owned_handle();};
    let names=[("onAnimationStart","AIDL::java::IRemoteAnimationRunner::onAnimationStart::server"),
        ("onAnimationCancelled","AIDL::java::IRemoteAnimationRunner::onAnimationCancelled::server")];
    let methods=names.iter().enumerate().map(|(index,(name,trace))|Method{
        code:index as u32+1,name:span(name),trace:span(trace)}).collect::<Vec<_>>();
    let implementation=Implementation{context:Box::into_raw(Box::new(input.clone())).cast(),release,on_transact:dispatch};
    out.write(crate::native_framework_binder::new_attached_logical(implementation,None,
        b"android.view.IRemoteAnimationRunner",if class_name.length==0{&[]}else{std::slice::from_raw_parts(class_name.data,class_name.length)},
        &methods,false,Some(&input.declaration)));
    std::ptr::null_mut()
}

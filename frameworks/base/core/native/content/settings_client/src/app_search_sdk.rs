// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Settings.Global.getString on the real Context resolver.
use native_content_resolver_sdk::ContentResolverClient;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C"{
    fn native_settings_global_get_string(resolver:*const native_content_resolver_abi::Resolver,
        name:native_content_resolver_abi::Bytes,output:*mut c_void,
        receive:unsafe extern "C" fn(*mut c_void,bool,*const u8,usize)->*mut c_void)->*mut c_void;
}
/// Reads the one shared Global cache; no APP cache or guessed Context user.
pub fn global_string(resolver:&ContentResolverClient,name:&str)->Result<Option<Vec<u16>>,CallbackFailure>{
    let resolver=resolver.as_c_reference();let mut output=None;
    let failure=unsafe{native_settings_global_get_string(&resolver,native_content_resolver_abi::Bytes{
        data:name.as_ptr(),len:name.len()},(&mut output as *mut Option<Vec<u16>>).cast(),receive)};
    if failure.is_null(){Ok(output)}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
// API: M:android.provider.Settings.Global#getString(android.content.ContentResolver,String)
unsafe extern "C" fn receive(output:*mut c_void,present:bool,bytes:*const u8,length:usize)->*mut c_void{
    if !present{return std::ptr::null_mut();}
    let value=std::str::from_utf8_unchecked(if length==0{&[]}else{std::slice::from_raw_parts(bytes,length)});
    let mut units=Vec::new();
    if units.try_reserve_exact(value.encode_utf16().count()).is_err(){
        return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
    }
    units.extend(value.encode_utf16());*output.cast::<Option<Vec<u16>>>()=Some(units);std::ptr::null_mut()
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Global.getString with the supplied resolver's own user.
use super::NativeAppContextSettingsClient;
use crate::native_content_runtime::ContentResolverClient;
use std::ffi::c_void;
/// # Safety
/// Same live resolver/name, synchronous receiver, and owned failure transfer.
// API: M:android.provider.Settings.Global#getString(android.content.ContentResolver,String)
#[cfg(target_os="android")]
#[no_mangle]
pub unsafe extern "C" fn native_settings_global_get_string(
    resolver:*const native_content_resolver_abi::Resolver,
    name:native_content_resolver_abi::Bytes,output:*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,bool,*const u8,usize)->*mut c_void)->*mut c_void{
    let result=(||{
        let resolver=*resolver;
        (resolver.retain)(resolver.data);
        let resolver=ContentResolverClient::from_owned(resolver);
        let user_id=resolver.context_user_id().map_err(|error|error.into_callback_failure())?;
        let bytes=if name.len==0{&[]}else{std::slice::from_raw_parts(name.data,name.len)};
        let name=std::str::from_utf8_unchecked(bytes);
        let value=NativeAppContextSettingsClient{resolver,user_id}.global_string(name)
            .map_err(|error|error.into_callback_failure())?;
        let failure=receive(output,value.is_some(),value.as_ref().map_or(std::ptr::null(),|value|value.as_ptr()),
            value.as_ref().map_or(0,String::len));
        if failure.is_null(){Ok(())}else{Err(native_handler_runtime::CallbackFailure::from_owned_handle(failure))}
    })();
    result.err().map_or(std::ptr::null_mut(),native_handler_runtime::CallbackFailure::into_owned_handle)
}

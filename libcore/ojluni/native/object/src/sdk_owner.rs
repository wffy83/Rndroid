// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Object.toString API boundary. The concrete original receiver
//! supplies its actual binary class name and virtual hashCode result; this
//! module never invents object identity or owns a class/object registry.
use std::ffi::c_void;
use native_handler_runtime::CallbackFailure;
use std::sync::atomic::AtomicI32;

/// Executes Object's original identity hash body on its actual instance slot.
/// # Safety
/// slot is the aligned, live zero-initialized AtomicI32 field of this real
/// receiver, shared by all aliases and written only by the CoreOj hash issuer.
/// Its owner remains retained throughout this synchronous call.
// API: M:java.lang.Object#hashCode()
#[no_mangle]
pub unsafe extern "C" fn native_object_sdk_hash_code(slot:*mut i32)->i32{
    super::identity_hash_code(AtomicI32::from_ptr(slot))
}

/// Executes the shared Object default body after the receiver's hash override.
/// # Safety
/// Class bytes and the synchronous UTF-16 result sink remain borrowed to return.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_object_sdk_default_to_string(class:*const u8,length:usize,
    hash:i32,output:*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,*const u16,usize)->*mut c_void)->*mut c_void{
    let result=(||{
        let class=if length==0{""}else{
            std::str::from_utf8(std::slice::from_raw_parts(class,length))
                .map_err(CallbackFailure::new)?
        };
        let text=super::default_to_string(class,hash)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        let failure=receive(output,text.as_ptr(),text.len());
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

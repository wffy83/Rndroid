// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/SizedInputStream.java
//   Copyright (C) 2014 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/util/SizedInputStream.java.
//! The existing Core input capability owns the real input, its native Read
//! mechanism and close/error behavior. This wrapper owns only the byte limit.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc,Mutex};

/// Same original InputStream operations, supplied by its existing Core owner.
/// No Java stream compatibility layer, cursor or descriptor is introduced here.
pub use native_core_oj::native_buffered_input_stream::InputStream;

/// Original single-byte override on the actual receiver. A Native subclass's
/// bulk read is invoked through the same input capability, never bypassed by
/// a call to this wrapper's concrete base body.
pub trait SizedInput:InputStream{
    /// Original Streams.readSingleByte(this), including the virtual bulk call.
    unsafe fn read_one(&self)->Result<i32,CallbackFailure>{
        native_core_libart::native_streams::read_single_byte(|buffer|{
            <Self as InputStream>::read_array(self,Some(buffer),0,1)
        })
    }
}

/// - wrapped / owned nullable original input / virtual read and explicit close /
///   final wrapper drop; close does not remove this same input reference.
/// - length / original mLength / unread limit / final wrapper drop.
/// Short Native state locks never span an original input call or error creation.
/// Original caller serialization is unchanged; reentrant reads see the live limit.
pub struct SizedInputStream{
    wrapped:Option<Arc<dyn InputStream>>,
    length:Mutex<i64>,
}
impl SizedInputStream{
    /// Original constructor: accepts null and every signed length without I/O.
    pub fn new(wrapped:Option<Arc<dyn InputStream>>,length:i64)->Self{
        Self{wrapped,length:Mutex::new(length)}
    }
    fn remaining(&self)->i64{*self.length.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
    /// Original super.close() is empty; then call the same wrapped stream even
    /// after an earlier close. No wrapper-level closed state or rollback exists.
    pub fn close(&self)->Result<(),CallbackFailure>{
        self.wrapped.as_ref().ok_or_else(||null_input("void java.io.InputStream.close()"))?.close()
    }
    /// Original Streams.readSingleByte(this), including its virtual bulk call.
    pub unsafe fn read_one(&self)->Result<i32,CallbackFailure>{
        <Self as SizedInput>::read_one(self)
    }
    /// Original read(byte[],off,len). Exhaustion precedes nullable/range checks;
    /// all other validation remains in the actual wrapped virtual operation.
    /// # Safety
    /// Non-null bytes describe the original writable fixed array of length.
    /// The input and array/code remain live through its whole read completion;
    /// neither pointer nor mutable array loan may outlive that original call.
    pub unsafe fn read_region(&self,bytes:*mut u8,length:usize,offset:i32,count:i32)
        ->Result<i32,CallbackFailure>{
        self.read_with(count,|input,count|input.read(bytes,length,offset,count))
    }
    fn read_with(&self,mut count:i32,read:impl FnOnce(&dyn InputStream,i32)->Result<i32,CallbackFailure>)
        ->Result<i32,CallbackFailure>{
        if self.remaining()<=0{return Ok(-1);}
        else if i64::from(count)>self.remaining(){count=self.remaining()as i32;}
        let input=self.wrapped.as_ref().ok_or_else(||null_input(
            "int java.io.InputStream.read(byte[], int, int)"))?;
        let read=read(input.as_ref(),count)?;
        if read == -1{
            if self.remaining()>0{
                let amount=native_core_oj::native_long_sdk_owner::decimal_string(self.remaining())?;
                let prefix="Unexpected EOF; expected ";let suffix=" more bytes";
                let mut message=Vec::new();
                message.try_reserve_exact(prefix.len()+amount.len()+suffix.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
                message.extend(prefix.encode_utf16());message.extend(amount);message.extend(suffix.encode_utf16());
                return Err(native_throwable_sdk::io_message(Some(&message)));
            }
        }else{
            let mut remaining=self.length.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            *remaining=remaining.wrapping_sub(i64::from(read));
        }
        Ok(read)
    }
}
impl SizedInput for SizedInputStream{}
impl InputStream for SizedInputStream{
    unsafe fn read(&self,bytes:*mut u8,length:usize,offset:i32,count:i32)->Result<i32,CallbackFailure>{
        self.read_region(bytes,length,offset,count)
    }
    unsafe fn read_one(&self)->Result<i32,CallbackFailure>{<Self as SizedInput>::read_one(self)}
    unsafe fn read_array(&self,bytes:Option<&native_core_oj::native_buffered_input_stream::ByteArray>,
        offset:i32,count:i32)->Result<i32,CallbackFailure>{
        self.read_with(count,|input,count|input.read_array(bytes,offset,count))
    }
    // Original inherited InputStream.available() body, independent of mLength.
    fn available(&self)->Result<i32,CallbackFailure>{Ok(0)}
    fn close(&self)->Result<(),CallbackFailure>{SizedInputStream::close(self)}
}
fn null_input(method:&str)->CallbackFailure{
    native_throwable_sdk::null_pointer_message(Some(&format!(
        "Attempt to invoke virtual method '{method}' on a null object reference").encode_utf16().collect::<Vec<_>>()))
}

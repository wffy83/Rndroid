// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/UserHandle.java
// Copyright (C) 2011 The Android Open Source Project

//! Original UserHandle.formatUid overloads on their actual Core receivers.
#[cfg(native_framework_libcore)]
use crate::native_user_handle;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use native_core_oj::native_string_builder::{StringBuilder,Error};
use native_handler_runtime::CallbackFailure;
use native_user_handle::UidFormatter;
use super::is_isolated;

fn failure(error:Error)->CallbackFailure{
    match error{
        Error::Allocation(message)=>native_throwable_sdk::out_of_memory_message(
            message.as_ref().map(|text|text.encode_utf16().collect::<Vec<_>>()).as_deref()),
        Error::StringBounds(message)=>native_throwable_sdk::string_index_out_of_bounds_message(
            Some(&message.encode_utf16().collect::<Vec<_>>())),
        Error::Bounds(message)=>native_throwable_sdk::index_out_of_bounds_message(
            Some(&message.encode_utf16().collect::<Vec<_>>())),
        Error::NegativeSize(size)=>native_throwable_sdk::negative_array_size_message(
            Some(&size.to_string().encode_utf16().collect::<Vec<_>>())),
        Error::ArrayBounds{length,index}=>native_throwable_sdk::array_index_out_of_bounds_message(
            Some(&format!("length={length}; index={index}").encode_utf16().collect::<Vec<_>>())),
    }
}
fn null_receiver(message:&str)->CallbackFailure{
    native_throwable_sdk::null_pointer_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}
struct Builder<'a>(Option<&'a StringBuilder>);
impl UidFormatter for Builder<'_>{
    type Error=CallbackFailure;
    fn integer(&mut self,value:i32)->Result<(),Self::Error>{
        let builder=self.0.ok_or_else(||null_receiver("Attempt to invoke virtual method 'java.lang.StringBuilder java.lang.StringBuilder.append(int)' on a null object reference"))?;
        // Same original primitive getChars body on a bounded stack buffer. It
        // cannot add a String allocation/OOME before append's ensureCapacity.
        let mut buffer=[0u16;20];
        let text=native_core_oj::native_long_sdk_owner::decimal_chars(i64::from(value),&mut buffer);
        builder.append_utf16(Some(text)).map_err(failure)
    }
    fn character(&mut self,value:u16)->Result<(),Self::Error>{
        self.0.ok_or_else(||null_receiver("Attempt to invoke virtual method 'java.lang.StringBuilder java.lang.StringBuilder.append(char)' on a null object reference"))?
            .append_char(value).map_err(failure)
    }
    fn text(&mut self,value:&[u16])->Result<(),Self::Error>{
        self.0.ok_or_else(||null_receiver("Attempt to invoke virtual method 'java.lang.StringBuilder java.lang.StringBuilder.append(java.lang.String)' on a null object reference"))?
            .append_utf16(Some(value)).map_err(failure)
    }
}
/// Original formatUid(StringBuilder,int), retaining the supplied SAME builder
/// and each committed prefix on an original append/allocation failure.
pub fn format_uid_builder(builder:Option<&StringBuilder>,uid:i32)->Result<(),CallbackFailure>{
    super::initialize_statics()?;
    native_user_handle::format_uid_into(&mut Builder(builder),uid,is_isolated)
}
/// Original formatUid(int): new StringBuilder, same overload, then its actual
/// UTF-16 value snapshot; no language object or identity is constructed.
pub fn format_uid_string(uid:i32)->Result<std::sync::Arc<Vec<u16>>,CallbackFailure>{
    super::initialize_statics()?;
    let builder=StringBuilder::new().map_err(failure)?;
    format_uid_builder(Some(&builder),uid)?;
    builder.string_value().map_err(failure)
}
struct Printer<'a>(Option<&'a dyn native_core_oj::native_print_writer::PrintWriterReceiver>);
impl UidFormatter for Printer<'_>{
    type Error=CallbackFailure;
    fn integer(&mut self,value:i32)->Result<(),Self::Error>{
        self.0.ok_or_else(||null_receiver("Attempt to invoke virtual method 'void java.io.PrintWriter.print(int)' on a null object reference"))?.print_int(value)
    }
    fn character(&mut self,value:u16)->Result<(),Self::Error>{
        self.0.ok_or_else(||null_receiver("Attempt to invoke virtual method 'void java.io.PrintWriter.print(char)' on a null object reference"))?.print_char(value)
    }
    fn text(&mut self,value:&[u16])->Result<(),Self::Error>{
        self.0.ok_or_else(||null_receiver("Attempt to invoke virtual method 'void java.io.PrintWriter.print(java.lang.String)' on a null object reference"))?.print_string(Some(value))
    }
}
/// Original formatUid(PrintWriter,int). Each actual virtual print runs at its
/// original point with no writer/storage loan across reentry; errors are CFs.
pub fn format_uid_print_writer(writer:Option<&dyn native_core_oj::native_print_writer::PrintWriterReceiver>,
    uid:i32)->Result<(),CallbackFailure>{
    super::initialize_statics()?;
    native_user_handle::format_uid_into(&mut Printer(writer),uid,is_isolated)
}

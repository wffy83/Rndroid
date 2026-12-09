// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/FileUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless FileUtils.copy(File,File) API projection into the original Framework owner.
use native_file_path_client::FilePath;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Original copy(InputStream,OutputStream), retaining the caller's same streams.
pub fn copy_input_to_byte_array(input:&native_file_input_stream_sdk::FileInputStream,
    output:&native_byte_array_output_stream_client::ByteArrayOutputStream)->Result<i64,CallbackFailure>{
    extern "C"{fn native_file_utils_copy_input_to_byte_array(input:*const native_file_input_stream_sdk::Reference,
        output:*const native_application_abi::Reference,count:*mut i64)->*mut c_void;}
    let mut count=0;
    copied(unsafe{native_file_utils_copy_input_to_byte_array(input.as_reference(),output.as_reference(),&mut count)})?;
    Ok(count)
}
/// Original copy on the Resources API's same AssetInputStream and actual FOS.
pub fn copy_asset_to_output(input:&native_system_resources_client::RawResourceStream,
    output:&native_file_output_stream_sdk::FileOutputStream)->Result<i64,CallbackFailure>{
    extern "C"{fn native_file_utils_copy_asset_to_output(input:*const native_application_abi::Reference,
        output:*const native_file_output_stream_sdk::Reference,count:*mut i64)->*mut c_void;}
    let mut count=0;
    copied(unsafe{native_file_utils_copy_asset_to_output(input.as_reference(),output.as_reference(),&mut count)})?;
    Ok(count)
}
fn copied(error:*mut c_void)->Result<(),CallbackFailure>{
    if error.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}
}

extern "C" {
    fn native_file_utils_copy(
        from: *const native_file_path_client::FileReference,
        to: *const native_file_path_client::FileReference,
        count: *mut i64,
    ) -> *mut c_void;
}

/// Copy the original source File to the original target File, returning its byte count.
/// The same producer Throwable, cause/suppressed graph and unknown failures remain retained.
pub fn copy_file(from: &FilePath, to: &FilePath) -> Result<i64, CallbackFailure> {
    let mut count = 0;
    let error =
        unsafe { native_file_utils_copy(from.as_reference(), to.as_reference(), &mut count) };
    if error.is_null() {
        Ok(count)
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}

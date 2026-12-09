// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless Color API. The algorithm stays in the original shared HWUI owner.
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C"{
    fn native_color_sdk_color_to_hsv(color:i32,hsv:*mut f32,length:usize,present:bool)->*mut c_void;
}
/// Original nullable float[] output, preserving the same array and untouched
/// tail; null/short-array errors come from the original shared Color producer.
pub fn color_to_hsv(color:i32,hsv:Option<&mut[f32]>)->Result<(),CallbackFailure>{
    let length=hsv.as_ref().map_or(0,|hsv|hsv.len());let present=hsv.is_some();
    let pointer=hsv.map_or(std::ptr::null_mut(),<[f32]>::as_mut_ptr);
    let error=unsafe{native_color_sdk_color_to_hsv(color,pointer,length,present)};
    if error.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}
}
/// Original Color.luminance(int).
pub fn luminance(color: i32) -> f32 {
    extern "C" { fn native_color_sdk_luminance(color: i32) -> f32; }
    unsafe { native_color_sdk_luminance(color) }
}

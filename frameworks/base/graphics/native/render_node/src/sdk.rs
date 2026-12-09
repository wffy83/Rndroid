// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/RenderNode.java
// Copyright (C) 2010 The Android Open Source Project

//! Original public RenderNode constructor; same HWUI allocation and fields.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};
// API: C:android.graphics.RenderNode#<init>(String)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<crate::native_render_node::RenderNode>());
}
// API: C:android.graphics.RenderNode#<init>(String)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<crate::native_render_node::RenderNode>()));
}
/// # Safety
/// Borrowed nullable UTF16 name through the synchronous constructor; writable
/// owned result. The public constructor creates no View AnimationHost edge.
// API: C:android.graphics.RenderNode#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_render_node_sdk_new(
    name: *const u16,
    length: usize,
    present: bool,
    output: *mut Reference,
) -> *mut c_void {
    let result = (|| {
        let name = present.then(|| {
            if length == 0 {
                &[][..]
            } else {
                std::slice::from_raw_parts(name, length)
            }
        });
        let node = crate::native_render_node::RenderNode::new(name)?;
        output.write(unsafe { Reference::from_class_parts(
            Arc::into_raw(Arc::new(node)).cast(),
            retain,
            release, REFERENCE_CLASS.identity()) });
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

unsafe fn receiver<'a>(value:*const Reference)->Result<&'a crate::native_render_node::RenderNode,CallbackFailure>{
    let value=value.as_ref().filter(|value|!value.as_ptr().is_null()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,"RenderNode SDK reference has a foreign issuer")));
    }
    Ok(&*value.as_ptr().cast::<crate::native_render_node::RenderNode>())
}
/// # Safety
/// Original retained node and writable Canvas capability on its serialized staging owner.
// API: M:android.graphics.RenderNode#beginRecording(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_render_node_sdk_begin(value:*const Reference,width:i32,height:i32,out:*mut native_canvas_sdk_abi::Canvas)->*mut c_void{
    let result=receiver(value).and_then(|value|value.begin_recording(width,height)).map(|canvas|out.write(canvas.api_view()));
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original retained node and serialized recording owner through error/retirement RETURN.
// API: M:android.graphics.RenderNode#endRecording()
#[no_mangle]
pub unsafe extern "C" fn native_render_node_sdk_end(value:*const Reference)->*mut c_void{
    receiver(value).and_then(|value|value.end_recording()).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

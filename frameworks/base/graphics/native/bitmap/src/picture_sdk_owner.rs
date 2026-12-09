// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Bitmap.java
// Copyright (C) 2006 The Android Open Source Project

//! Bitmap's original Picture overload and publication of HWUI readback peers.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use super::{Bitmap, NativeCreation};
use crate::native_render_node::RenderNode;
use std::ffi::c_void;
extern "C" {
    // ABI-INTEROP: android_view_ThreadedRenderer_createHardwareBitmapFromRenderNode
    fn native_hwui_hardware_bitmap_from_render_node(node:*mut c_void,width:i32,height:i32)
        ->NativeCreation;
}
impl Bitmap {
    /// Publishes the original HardwareRenderer.createHardwareBitmap result.
    /// # Safety
    /// The actual node has finished recording and stays live through GPU readback.
    pub unsafe fn from_recorded_node(node: &RenderNode, width: i32, height: i32)
        -> Result<Option<std::sync::Arc<Self>>, native_handler_runtime::CallbackFailure> {
        let result = native_hwui_hardware_bitmap_from_render_node(node.borrowed_native_handle(), width, height);
        Self::adopt(result, None)
    }
}
/// Original Bitmap.createBitmap(Picture), selecting the original HARDWARE
/// overload after source.getWidth/getHeight in left-to-right argument order.
/// # Safety
/// source is an original live graphics-serialized Picture API reference;
/// present/output are exclusively writable for synchronous SDK completion.
// API: M:android.graphics.Bitmap#createBitmap(android.graphics.Picture)
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_create_from_picture(source:*const Reference,
    present:*mut bool,output:*mut Reference)->*mut c_void {
    let result=(||{
        let source=source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source=crate::native_picture::sdk_owner::from_reference(source)?;
        let width=source.width()?;
        let height=source.height()?;
        if width<=0||height<=0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"width & height must be > 0".to_utf16_vec())));
        }
        source.end_recording()?;
        // Config.HARDWARE short-circuits the software/readback branch. There is
        // no new StrictMode call or fallback to a mutable software bitmap.
        let node=RenderNode::create(Some(&"BitmapTemporary".to_utf16_vec()),None)?;
        node.set_bounds(0,0,width,height);
        node.set_clip_to_bounds(false);
        node.set_force_dark_allowed(false);
        let canvas=node.begin_recording(width,height)?;
        if source.width()?!=width||source.height()?!=height {
            canvas.scale(width as f32/source.width()? as f32,height as f32/source.height()? as f32);
        }
        canvas.draw_picture(Some(source.as_ref()))?;
        node.end_recording()?;
        Bitmap::from_recorded_node(&node, width, height)
    })();
    match result {
        Ok(bitmap)=>{
            present.write(bitmap.is_some());
            if let Some(bitmap)=bitmap {output.write(bitmap.as_reference());}
            std::ptr::null_mut()
        },
        Err(failure)=>failure.into_owned_handle(),
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Canvas.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Canvas APIs over the Framework bitmap, geometry and drawing owners.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Original final pivot scale, using the actual Canvas dispatch and native peer.
/// # Safety
/// Canvas remains retained and graphics-serialized through the whole sequence.
// API: M:android.graphics.Canvas#scale(float,float,float,float)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_scale_pivot(canvas:*const Reference,
    x:f32,y:f32,px:f32,py:f32)->*mut c_void{
    let result=(||{
        let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        canvas.borrowed().scale_pivot(x,y,px,py);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original setBitmap on the same Canvas, including Recording/Picture overrides.
/// # Safety
/// Original Canvas/Bitmap and graphics serialization survive callback/failure return.
// API: M:android.graphics.Canvas#setBitmap(android.graphics.Bitmap)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_set_bitmap(canvas:*const Reference,
    bitmap:*const Reference)->*mut c_void{
    let result=(||{
        let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        match canvas{
            crate::native_render_node::canvas::DrawingCanvasLease::Raster(canvas)=>{
                let bitmap=bitmap.as_ref().map(|bitmap|
                    crate::native_bitmap::Bitmap::from_borrowed_reference(bitmap)).transpose()?;
                canvas.set_bitmap(bitmap)
            },
            crate::native_render_node::canvas::DrawingCanvasLease::Recording(_)=>Err(
                native_throwable_sdk::runtime_exception_message(Some(&
                    "Can't set a bitmap device on a HW accelerated canvas".to_utf16_vec()))),
        }
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original Path draw over the same actual Path/Paint/Canvas allocations.
/// # Safety
/// Same original serialized graphics owner keeps every object alive through draw.
// API: M:android.graphics.Canvas#drawPath(android.graphics.Path,android.graphics.Paint)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_draw_path(canvas:*const Reference,path:*const Reference,
    paint:*const c_void)->*mut c_void{
    let result=(||{
        let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let path=path.as_ref().map(|path|crate::native_graphics_path_sdk_owner::acquire(path)).transpose()?;
        let mut path=path.as_ref().map(|path|path.lock().unwrap());
        let peer=path.as_mut().map_or(std::ptr::null_mut(),|path|path.as_native_handle());
        canvas.borrowed().draw_path_with_native_path(peer,paint)
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original restore on this same concrete Canvas/save stack.
/// # Safety
/// Original Canvas/source and graphics serialization survive failure return.
// API: M:android.graphics.Canvas#restore()
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_restore(canvas:*const Reference)->*mut c_void{
    let result=(||{
        let canvas=canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas)?;
        canvas.borrowed().restore()
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original rounded rectangle using the same caller-owned Paint.
/// # Safety
/// Nullable RectF coordinates and actual Paint/Canvas remain live and graphics-serialized.
// API: M:android.graphics.Canvas#drawRoundRect(android.graphics.RectF,float,float,android.graphics.Paint)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_draw_round_rect(canvas:*const Reference,bounds:*const[f32;4],
    rx:f32,ry:f32,paint:*const c_void)->*mut c_void{
    let result=(||{
        let canvas=canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas)?;
        canvas.borrowed().draw_round_rect_with_owner_paint(bounds.as_ref().copied(),rx,ry,paint)
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original circle on raster or actual hardware RecordingCanvas.
/// # Safety
/// Actual Canvas/Paint and original graphics serialization survive draw/failure return.
// API: M:android.graphics.Canvas#drawCircle(float,float,float,android.graphics.Paint)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_draw_circle(canvas:*const Reference,x:f32,y:f32,
    radius:f32,paint:*const c_void)->*mut c_void{
    let result=(||{
        let canvas=canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas)?;
        canvas.borrowed().draw_circle_with_owner_paint(x,y,radius,paint)
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original Bitmap position overload; preserves nullable Paint/density semantics.
/// # Safety
/// API objects and source remain retained and serialized through the complete native draw.
// API: M:android.graphics.Canvas#drawBitmap(android.graphics.Bitmap,float,float,android.graphics.Paint)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_draw_bitmap(canvas:*const Reference,bitmap:*const Reference,
    x:f32,y:f32,paint:*const c_void)->*mut c_void{
    let result=(||{
        let canvas=canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas)?;
        let bitmap=bitmap.as_ref().map(|bitmap|crate::native_bitmap::Bitmap::from_borrowed_reference(bitmap)).transpose()?;
        canvas.borrowed().draw_bitmap_with_owner_paint(bitmap.as_ref(),x,y,paint)
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original drawBitmap(Bitmap, Matrix, Paint) on the same Canvas.
/// # Safety
/// Canvas, Bitmap, Matrix and nullable Paint remain live through synchronous completion.
// API: M:android.graphics.Canvas#drawBitmap(android.graphics.Bitmap,android.graphics.Matrix,android.graphics.Paint)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_draw_bitmap_matrix(canvas:*const Reference,bitmap:*const Reference,
    matrix:*const Reference,paint:*const c_void)->*mut c_void{
    let result=(||{
        let canvas=canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas)?;
        let bitmap=bitmap.as_ref().map(|bitmap|crate::native_bitmap::Bitmap::from_borrowed_reference(bitmap)).transpose()?;
        let matrix=crate::native_graphics_matrix_client::sdk::acquire(matrix.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let mut matrix=matrix.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let handle=matrix.native_handle_for_render_node();
        canvas.borrowed().draw_bitmap_matrix_with_owner_paint(bitmap.as_ref(),handle,paint)
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original actual clip bounds, not dimensions inferred in the APP.
/// # Safety
/// Canvas and four writable result coordinates remain live through synchronous completion.
// API: M:android.graphics.Canvas#getClipBounds(android.graphics.Rect)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_get_clip_bounds(canvas:*const Reference,
    bounds:*mut[i32;4],nonempty:*mut bool)->*mut c_void{
    let result=(||{
        let canvas=canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas)?;
        let mut values=[0;4];let value=canvas.borrowed().get_clip_bounds(&mut values)?;
        bounds.write(values);nonempty.write(value);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Exact same Bitmap argument and Canvas construction, not a new raster wrapper.
/// # Safety
/// Borrowed Bitmap is issued by the original Bitmap owner. Output is exclusive,
/// and drawing/Bitmap mutation follow their original caller serialization.
// API: C:android.graphics.Canvas#<init>(android.graphics.Bitmap)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_new_bitmap(bitmap:*const Reference,
    output:*mut native_canvas_sdk_abi::Canvas)->*mut c_void {
    let result=(|| {
        let bitmap=bitmap.as_ref().map(|reference|
            crate::native_bitmap::Bitmap::from_borrowed_reference(reference)).transpose()?;
        let canvas=crate::native_canvas::Canvas::new_with_bitmap(bitmap)?;
        output.write(canvas.api_view()?);
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original Canvas.drawRect using the same caller-owned Paint, not a native peer.
/// # Safety
/// Original serialized Canvas and Paint remain retained throughout the call.
// API: M:android.graphics.Canvas#drawRect(float,float,float,float,android.graphics.Paint)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_draw_rect(canvas:*const Reference,
    left:f32,top:f32,right:f32,bottom:f32,paint:*const c_void)->*mut c_void {
    let result=(|| {
        let canvas=canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas)?;
        canvas.borrowed().draw_rect_with_owner_paint(left,top,right,bottom,paint)
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// The actual Canvas, Paint and text units remain serialized and live through draw.
// API: M:android.graphics.Canvas#drawText(String,float,float,android.graphics.Paint)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_draw_string(canvas: *const Reference,
    text: *const u16, length: usize, x: f32, y: f32, paint: *const c_void) -> *mut c_void {
    let result = (|| {
        let canvas = canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let canvas = crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas)?;
        let text = std::slice::from_raw_parts(text, length);
        canvas.borrowed().draw_text_with_owner_paint(text, x, y, paint)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The original Canvas is serialized by its caller. Width is written before return.
// API: M:android.graphics.Canvas#getWidth()
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_width(canvas: *const Reference, output: *mut i32)
    -> *mut c_void {
    use crate::native_render_node::canvas::{DrawingCanvas, DrawingCanvasLease};
    let result = (|| {
        let canvas = DrawingCanvasLease::from_sdk_reference(
            canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(match canvas.borrowed() {
            DrawingCanvas::Raster(canvas) => canvas.width(),
            DrawingCanvas::Recording(canvas) => canvas.width(),
        });
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original Canvas.drawPaint on its real raster or recording target.
/// # Safety
/// The same live Canvas and Paint owner are borrowed only through this call.
// API: M:android.graphics.Canvas#drawPaint(android.graphics.Paint)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_draw_paint(canvas: *const Reference,
    paint: *const c_void) -> *mut c_void {
    let result = (|| {
        let canvas = canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let canvas = crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas)?;
        canvas.borrowed().draw_paint_with_owner(paint)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original nullable Bitmap/src/dst/Paint arguments of Canvas.drawBitmap.
/// # Safety
/// Coordinates, Bitmap, Canvas and Paint borrow their original objects for the
/// synchronous draw; no pointers escape to a different owner or APP storage.
// API: M:android.graphics.Canvas#drawBitmap(android.graphics.Bitmap,android.graphics.Rect,android.graphics.RectF,android.graphics.Paint)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_draw_bitmap_rect(canvas:*const Reference,
    bitmap:*const Reference,source:*const [f32;4],destination:*const [f32;4],
    paint:*const c_void)->*mut c_void {
    let result=(|| {
        let canvas=canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas)?;
        // Destination-null precedes Bitmap's Java dereference/field validation.
        let destination=destination.as_ref().copied()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bitmap=bitmap.as_ref().map(|bitmap|
            crate::native_bitmap::Bitmap::from_borrowed_reference(bitmap)).transpose()?;
        canvas.borrowed().draw_bitmap_rect_with_owner_paint(
            bitmap.as_ref(),
            source.as_ref().copied(),Some(destination),paint)
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original integer INTERSECT overload on the actual raster/recording Canvas.
/// # Safety
/// Same live serialized Canvas/source and a valid exclusive scalar output.
// API: M:android.graphics.Canvas#clipRect(int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_clip_rect(canvas:*const Reference,
    left:i32,top:i32,right:i32,bottom:i32,output:*mut bool)->*mut c_void{
    let result=(||{
        let reference=canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(reference)?;
        let borrowed=canvas.borrowed();
        let nonempty=borrowed.clip_rect(left as f32,top as f32,right as f32,bottom as f32);
        output.write(nonempty);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original null-bounds/null-paint Canvas.saveLayer on the same native stack.
/// # Safety
/// Original serialized Canvas and exclusive result slot through return.
// API: M:android.graphics.Canvas#saveLayer(android.graphics.RectF,android.graphics.Paint)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_save_empty_layer(canvas: *const Reference, output: *mut i32)
    -> *mut c_void {
    let result = (|| {
        let canvas = crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(
            canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(canvas.borrowed().save_empty_layer()?);
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same retained Canvas, Path and serialized graphics owner; output is exclusive.
// API: M:android.graphics.Canvas#clipPath(android.graphics.Path), M:android.graphics.Canvas#clipOutPath(android.graphics.Path)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_clip_path(canvas: *const Reference,
    path: *const Reference, difference: bool, output: *mut bool) -> *mut c_void {
    let result = (|| {
        let canvas = crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(
            canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let path = crate::native_graphics_path_sdk_owner::acquire(
            path.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(canvas.borrowed().clip_path(&mut path.lock().unwrap(), difference)?);
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same live serialized Canvas/source and exclusive output.
// API: M:android.graphics.Canvas#clipRect(float,float,float,float)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_clip_rect_f32(canvas: *const Reference,
    bounds: *const [f32; 4], output: *mut bool) -> *mut c_void {
    let result = (|| {
        let canvas = crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(
            canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let [left, top, right, bottom] = *bounds;
        output.write(canvas.borrowed().clip_rect(left, top, right, bottom));
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original Canvas.rotate on the same subtype and matrix stack.
/// # Safety
/// Retained original Canvas on its serialized graphics owner.
// API: M:android.graphics.Canvas#rotate(float)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_rotate(canvas:*const Reference,degrees:f32)->*mut c_void{
    let result=(||{let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(
        canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        canvas.borrowed().rotate(degrees);Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original final pivot rotation, with its original translate/rotate/translate sequence.
/// # Safety
/// Retained original Canvas on its serialized graphics owner.
// API: M:android.graphics.Canvas#rotate(float,float,float)
#[no_mangle]
pub unsafe extern "C" fn native_canvas_sdk_rotate_pivot(canvas:*const Reference,degrees:f32,x:f32,y:f32)->*mut c_void{
    let result=(||{let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(
        canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        canvas.borrowed().rotate_pivot(degrees,x,y);Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

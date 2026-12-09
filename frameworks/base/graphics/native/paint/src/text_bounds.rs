// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original String getTextBounds branch, with the mature Minikin bounds path.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{lock_paint, CallbackFailure};
use std::ffi::c_void;
extern "C" {
    // ABI-INTEROP: PaintGlue::getStringBounds
    fn native_hwui_paint_text_bounds(paint: *const c_void, text: *const u16,
        count: i32, bidi: i32, output: *mut i32);
}
/// Paint.getTextBounds(String,int,int,Rect), retaining its range-before-Rect
/// failure order. This reads mNativePaint directly, without a Shader refresh.
/// # Safety
/// Same serialized live Paint API handle and actual output Rect loan.
pub unsafe fn text_bounds(paint: *const c_void, text: Option<&[u16]>, range: [i32; 2],
    bounds: Option<&mut crate::native_rect::Rect>) -> Result<(), CallbackFailure> {
    let text = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let [start, end] = range;
    if (start | end | end.wrapping_sub(start) | (text.len() as i32).wrapping_sub(end)) < 0 {
        return Err(native_throwable_sdk::index_out_of_bounds_failure());
    }
    let bounds = bounds.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
        &"need bounds Rect".to_utf16_vec())))?;
    let output = native_bounds(paint, text, start, end.wrapping_sub(start));
    bounds.left = output[0];
    bounds.top = output[1];
    bounds.right = output[2];
    bounds.bottom = output[3];
    Ok(())
}

/// # Safety
/// The original Paint and the UTF-16 argument are serialized through the bounds read.
// API: M:android.graphics.Paint#getTextBounds(String,int,int,android.graphics.Rect)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_paint_string_bounds(paint: *const c_void,
    text: *const u16, length: usize, output: *mut [i32; 4]) -> *mut c_void {
    let text = std::slice::from_raw_parts(text, length);
    let mut rect = crate::native_rect::Rect::default();
    match text_bounds(paint, Some(text), [0, length as i32], Some(&mut rect)) {
        Ok(()) => {
            output.write([rect.left, rect.top, rect.right, rect.bottom]);
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}

// Both original JNI bounds overloads call doTextBounds with these same mature
// Paint/typeface/bidi/Minikin/roundOut operations. No Shader refresh is added.
pub(super) unsafe fn native_bounds(paint: *const c_void, text: &[u16],
    index: i32, count: i32) -> [i32; 4] {
    let paint = lock_paint(paint);
    let mut output = [0_i32; 4];
    native_hwui_paint_text_bounds(paint.native.0.as_ptr(),
        text.as_ptr().wrapping_offset(index as isize), count,
        paint.bidi_flags, output.as_mut_ptr());
    output
}

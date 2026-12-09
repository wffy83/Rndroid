// Copyright (C) 2006 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original NinePatch fields and Res_png_9patch allocation, not a new lattice renderer.

#[cfg(not(native_framework_libcore))]
extern crate self as native_nine_patch;
#[cfg(not(native_framework_libcore))]
extern crate native_canvas;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_paint;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_canvas::{BaseCanvas, CanvasBitmap, CanvasNinePatch};
use crate::native_graphics_paint::Paint;
use crate::native_graphics_region_client::Region;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    ptr::NonNull,
    sync::{Arc, Mutex},
};
extern "C" {
    // ABI-INTEROP: SkNinePatchGlue::isNinePatchChunk
    fn native_hwui_nine_patch_is_chunk(bytes: *const u8, length: usize) -> bool;
    // ABI-INTEROP: SkNinePatchGlue::validateNinePatchChunk
    fn native_hwui_nine_patch_create(bytes: *const u8, length: usize) -> *mut c_void;
    // ABI-INTEROP: SkNinePatchGlue::finalize
    fn native_hwui_nine_patch_release(chunk: *mut c_void);
    // ABI-INTEROP: SkNinePatchGlue::getTransparentRegion
    fn native_hwui_nine_patch_transparent_region(
        bitmap: *mut c_void,
        chunk: *mut c_void,
        bounds: *const i32,
    ) -> *mut c_void;
}
struct Chunk(NonNull<c_void>);
unsafe impl Send for Chunk {}
unsafe impl Sync for Chunk {}
impl Drop for Chunk {
    fn drop(&mut self) {
        unsafe {
            native_hwui_nine_patch_release(self.0.as_ptr());
        }
    }
}
/// Same original NinePatch, including nullable Bitmap, Paint and immutable source-name.
pub struct NinePatch {
    bitmap: Option<CanvasBitmap>,
    source_name: Option<Arc<[u16]>>,
    chunk: Chunk,
    paint: Mutex<Option<Arc<Mutex<Paint>>>>,
}
impl NinePatch {
    /// Original constructor does not dereference Bitmap; validation follows field assignments.
    pub fn new(
        bitmap: Option<CanvasBitmap>,
        bytes: Option<&[u8]>,
        source_name: Option<Arc<[u16]>>,
    ) -> Result<Self, CallbackFailure> {
        let (raw, length) =
            bytes.map_or((std::ptr::null(), 0), |bytes| (bytes.as_ptr(), bytes.len()));
        let chunk = unsafe { native_hwui_nine_patch_create(raw, length) };
        let chunk = NonNull::new(chunk).ok_or_else(|| {
            native_throwable_sdk::runtime_exception_message(Some(
                &"Array too small for chunk."
                    .to_utf16_vec(),
            ))
        })?;
        Ok(Self {
            bitmap,
            source_name,
            chunk: Chunk(chunk),
            paint: Mutex::new(None),
        })
    }
    /// Original chunk predicate: null/undersize false, actual wasDeserialized byte otherwise.
    pub fn is_nine_patch_chunk(bytes: Option<&[u8]>) -> bool {
        let (raw, length) =
            bytes.map_or((std::ptr::null(), 0), |bytes| (bytes.as_ptr(), bytes.len()));
        unsafe { native_hwui_nine_patch_is_chunk(raw, length) }
    }
    /// Same nullable source name; no path or display-name substitution.
    pub fn name(&self) -> Option<Arc<[u16]>> {
        self.source_name.clone()
    }
    /// Same nullable Paint allocation; never copied when read or assigned.
    pub fn paint(&self) -> Option<Arc<Mutex<Paint>>> {
        self.paint
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
    /// Original setPaint only assigns the nullable same object.
    pub fn set_paint(&self, paint: Option<Arc<Mutex<Paint>>>) {
        let old = std::mem::replace(
            &mut *self
                .paint
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            paint,
        );
        drop(old);
    }
    /// Same nullable Bitmap, with its existing native allocation and density state.
    pub fn bitmap(&self) -> Option<CanvasBitmap> {
        self.bitmap.clone()
    }
    fn required_bitmap(&self) -> Result<&CanvasBitmap, CallbackFailure> {
        self.bitmap
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original Bitmap width query on the same object.
    pub fn width(&self) -> Result<i32, CallbackFailure> {
        Ok(self.required_bitmap()?.width())
    }
    /// Original Bitmap height query on the same object.
    pub fn height(&self) -> Result<i32, CallbackFailure> {
        Ok(self.required_bitmap()?.height())
    }
    /// Original same-Bitmap alpha query, including its errors/warnings.
    pub fn has_alpha(&self) -> Result<bool, CallbackFailure> {
        self.required_bitmap()?.has_alpha()
    }
    /// Original direct Bitmap density field read.
    pub fn density(&self) -> Result<i32, CallbackFailure> {
        Ok(self.required_bitmap()?.density())
    }
    /// Original integer/float location draw with mPaint, on the actual Canvas.
    /// # Safety
    /// Same original drawing-thread Canvas/Bitmap/Chunk/Paint and enclosing leases.
    pub unsafe fn draw(
        &self,
        canvas: Option<&dyn BaseCanvas>,
        bounds: Option<[f32; 4]>,
    ) -> Result<(), CallbackFailure> {
        let paint = self.paint();
        let mut paint = paint.as_ref().map(|paint| {
            paint
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        });
        self.draw_with_paint(canvas, bounds, paint.as_deref_mut())
    }
    /// Original explicit-Paint overload ignores mPaint, retaining same actual input.
    /// # Safety
    /// Actual serialized Canvas/Patch/Paint; no mature native borrow escapes.
    pub unsafe fn draw_with_paint(
        &self,
        canvas: Option<&dyn BaseCanvas>,
        bounds: Option<[f32; 4]>,
        paint: Option<&mut Paint>,
    ) -> Result<(), CallbackFailure> {
        let canvas = canvas.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        canvas.draw_patch(Some(self), bounds, paint)
    }
    /// Original mature transparent-lattice Region result; zero is legal null.
    /// # Safety
    /// Same Bitmap native borrow and Chunk, actual immutable bounds until return.
    pub unsafe fn transparent_region(
        &self,
        bounds: Option<[i32; 4]>,
    ) -> Result<Option<Region>, CallbackFailure> {
        let bitmap = self.required_bitmap()?;
        let mut region = None;
        bitmap.with_canvas_peer(&mut |peer| {
            let raw = native_hwui_nine_patch_transparent_region(
                peer,
                self.chunk.0.as_ptr(),
                bounds
                    .as_ref()
                    .map_or(std::ptr::null(), |bounds| bounds.as_ptr()),
            );
            region = Some(if bounds.is_some() {
                Ok(Region::from_native_owned(raw))
            } else {
                Err(native_throwable_sdk::null_pointer_failure())
            });
        })?;
        region.expect("original Bitmap native peer loan calls once")
    }
}
impl CanvasNinePatch for NinePatch {
    fn bitmap(&self) -> Option<&CanvasBitmap> {
        self.bitmap.as_ref()
    }
    unsafe fn native_chunk(&self) -> *mut c_void {
        self.chunk.0.as_ptr()
    }
    fn density(&self) -> Result<i32, CallbackFailure> {
        self.density()
    }
}
/// Original immutable decoded NinePatch inset fields, with original Rect scale/ceil rules.
pub struct InsetStruct {
    /// Optical Rect coordinates from the original Rect.scale operation.
    pub optical_rect: crate::native_rect::Rect,
    /// Outline Rect coordinates, rounded toward its interior with ceil.
    pub outline_rect: crate::native_rect::Rect,
    /// Original radius multiplied by decodeScale.
    pub outline_radius: f32,
    /// Original unsigned outlineAlpha divided by 255.
    pub outline_alpha: f32,
}
impl InsetStruct {
    /// Original InsetsStruct constructor; no clamp or forced scale=1.
    pub fn new(optical: [i32; 4], outline: [i32; 4], radius: f32, alpha: i32, scale: f32) -> Self {
        let mut optical_rect = crate::native_rect::Rect {
            left: optical[0],
            top: optical[1],
            right: optical[2],
            bottom: optical[3],
        };
        optical_rect.scale(scale);
        Self {
            optical_rect,
            outline_rect: Self::scale_insets(outline, scale),
            outline_radius: radius * scale,
            outline_alpha: alpha as f32 / 255.0,
        }
    }
    /// Original Math.ceil(float product) converted to Java int, including saturation/NaN.
    pub fn scale_insets(insets: [i32; 4], scale: f32) -> crate::native_rect::Rect {
        let values = if scale == 1.0 {
            insets
        } else {
            insets.map(|v| (v as f32 * scale).ceil() as i32)
        };
        crate::native_rect::Rect {
            left: values[0],
            top: values[1],
            right: values[2],
            bottom: values[3],
        }
    }
}

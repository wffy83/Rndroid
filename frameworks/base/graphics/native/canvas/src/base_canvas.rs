// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseCanvas Bitmap argument and validation; no pixel or field mirror.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Original RenderNode parameter to Canvas's existing drawRenderNode method.
/// Its allocating owner retains all node/source state and supplies this one borrow.
pub trait CanvasRenderNode{
    /// Original RenderNode.mNativeRenderNode, not a renderer/adapter address.
    /// # Safety
    /// Same actual node and its source remain retained through native capture.
    unsafe fn native_render_node(&self)->*mut c_void;
}

/// Original TextureLayer parameter to RecordingCanvas. Only the actual layer
/// owner implements this synchronous projection; its strong original Renderer
/// remains in that owner, avoiding an artificial Canvas/Renderer crate cycle.
pub trait CanvasTextureLayer {
    /// Original TextureLayer.getLayerHandle, including its live validity check.
    /// # Safety
    /// The caller retains the same actual layer and Renderer for the entire
    /// synchronous mature HWUI draw, and neither stores nor releases this handle.
    unsafe fn native_layer_handle(&self) -> Result<*mut c_void, CallbackFailure>;
}

/// Original Mesh drawing parameter; the allocating Mesh owner retains its
/// actual wrapper/uniform builder through a synchronous BaseCanvas borrow.
pub trait CanvasMesh {
    /// Original Mesh.getNativeWrapperInstance.
    /// # Safety
    /// Same Mesh survives mature draw and return; the pointer never escapes.
    unsafe fn native_mesh_wrapper(&self) -> *mut c_void;
}

/// Original MeasuredText drawing argument, not a re-created layout or font.
pub trait CanvasMeasuredText {
    /// Borrows the same measured paragraph's fixed array for synchronous draw.
    fn with_characters(&self,
        draw: &mut dyn FnMut(&[u16]) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure>;
    /// Original same minikin MeasuredText allocation.
    /// # Safety
    /// The actual MeasuredText remains alive throughout synchronous native draw.
    unsafe fn native_measured_text(&self) -> *mut c_void;
}


/// The original NinePatch argument. Native chunk and Bitmap stay in their
/// original allocating owners; Canvas synchronously borrows both.
pub trait CanvasNinePatch {
    /// Actual original NinePatch.mBitmap (nullable object is not fake pixels).
    fn bitmap(&self) -> Option<&CanvasBitmap>;
    /// Borrows the original validated serialized native chunk.
    /// # Safety
    /// The actual NinePatch owner retains this allocation for the whole draw.
    unsafe fn native_chunk(&self) -> *mut c_void;
    /// Original NinePatch.getDensity through its same Bitmap object.
    fn density(&self) -> Result<i32, CallbackFailure>;
}

/// Only the existing PictureCanvas/Surface.CompatibleCanvas overrides. This is
/// the original Canvas inheritance boundary, not an object registry or bridge.
pub trait CanvasSubclass: Send + Sync {
    /// Same original enclosing object of an actual outward Canvas API argument.
    /// The resident superclass's reverse edge stays weak; only the returned
    /// active/escaping lease owns this root, until Canvas release returns.
    /// This is lifetime metadata, not a callback, pool, field copy or new authority.
    fn retained_enclosing_object(&self)
        -> Result<std::sync::Arc<dyn std::any::Any + Send + Sync>, CallbackFailure>;
    /// Identity of the active lock for a subclass that reuses its Canvas.
    fn drawing_sequence(&self) -> Option<u64> { None }
    /// Admits the issued drawing interval on the active drawing thread.
    fn check_drawing_owner(&self, sequence: Option<u64>) -> Result<(), CallbackFailure>;
    /// Keeps a Picture recorder live through an admitted draw and any reentrant callbacks.
    #[cfg(native_framework_libcore)]
    fn begin_drawing(&self, sequence: Option<u64>)
        -> Result<Option<crate::native_picture::PictureDraw<'_>>, CallbackFailure> {
        self.check_drawing_owner(sequence)?;
        Ok(None)
    }
    /// Retains the mutable image inputs recorded by a PictureCanvas.
    #[cfg(native_framework_libcore)]
    fn retain_bitmap_inputs(&self, _inputs: &[CanvasBitmap]) {}
    /// Original PictureCanvas overrides setBitmap before any base validation.
    fn before_set_bitmap(&self) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original PictureCanvas forbids drawing its own enclosing Picture.
    #[cfg(native_framework_libcore)]
    fn before_draw_picture(&self, _picture: &crate::native_picture::Picture) -> Result<(), CallbackFailure> { Ok(()) }
    /// Default uses BaseCanvas's actual opt-in field; PictureCanvas records its flag.
    fn on_hw_feature_in_sw_mode(&self, default: bool) -> Result<bool, CallbackFailure> { Ok(default) }
    /// Original CompatibleCanvas override; defaults delegate directly to superclass.
    /// # Safety
    /// Actual same Canvas and exclusive Matrix, with original enclosing root retained.
    unsafe fn set_matrix(&self, canvas: &super::Canvas, matrix: Option<&mut crate::native_graphics_matrix_client::Matrix>)
        -> Result<(), CallbackFailure> { canvas.set_matrix_super(matrix) }
    /// Original CompatibleCanvas getMatrix override.
    /// # Safety
    /// Actual same Canvas and exclusive Matrix output, enclosing root retained.
    unsafe fn get_matrix(&self, canvas: &super::Canvas, matrix: Option<&mut crate::native_graphics_matrix_client::Matrix>)
        -> Result<(), CallbackFailure> { canvas.get_matrix_into_super(matrix) }
}

/// The original Bitmap retained by the Canvas and NinePatch owners.
#[cfg(native_framework_libcore)]
pub type CanvasBitmap = std::sync::Arc<crate::native_bitmap::Bitmap>;
/// The original Bitmap retained by the standalone graphics owners.
#[cfg(not(native_framework_libcore))]
pub type CanvasBitmap = std::sync::Arc<dyn CanvasBitmapPeer>;

/// Bitmap operations for the separately built graphics owners.
///
/// # Safety
/// Every method observes the same original Bitmap allocation. The native peer
/// borrow keeps that object's existing peer lock through the complete call,
/// invokes its receiver exactly once, and never transfers or saves the pointer.
#[cfg(not(native_framework_libcore))]
pub unsafe trait CanvasBitmapPeer: Send + Sync {
    /// Original Bitmap.isRecycled field.
    fn is_recycled(&self) -> bool;
    /// Original Object.toString of the complete Bitmap, including allocation failure.
    fn object_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// Original Bitmap.isPremultiplied warning and same peer query.
    fn is_premultiplied(&self) -> Result<bool, CallbackFailure>;
    /// Original nullable Bitmap.Config nativeToConfig result.
    fn config(&self) -> Result<Option<i32>, CallbackFailure>;
    /// Original Bitmap.hasAlpha warning and same peer query.
    fn has_alpha(&self) -> Result<bool, CallbackFailure>;
    /// Original getByteCount warning, zero-on-recycle and wrapping product.
    fn byte_count(&self) -> Result<i32, CallbackFailure>;
    /// Original Bitmap.isMutable field.
    fn is_mutable(&self) -> bool;
    /// Original Bitmap.setDensity field update.
    fn set_density(&self, density: i32);
    /// Original Bitmap width field.
    fn width(&self) -> i32;
    /// Original Bitmap height field.
    fn height(&self) -> i32;
    /// Original Bitmap density field.
    fn density(&self) -> i32;
    /// Holds the allocating Bitmap's pixel lock while the raster device uses
    /// its retained storage. The Canvas can still hold pixels after recycle.
    /// # Safety
    /// `draw` calls the mature drawing leaf without reentering the Bitmap.
    unsafe fn with_pixels(&self, draw: &mut dyn FnMut());
    /// Borrows only the same locked HWUI peer for synchronous Canvas drawing.
    /// # Safety
    /// The receiver neither saves/returns the pointer nor reenters/recycles the
    /// Bitmap. The caller retains this original Bitmap throughout return.
    unsafe fn with_canvas_peer(&self, receiver: &mut dyn FnMut(*mut c_void))
        -> Result<(), CallbackFailure>;
}

/// Original BaseCanvas's recycled/premultiplication prefix; its derived class
/// applies the actual hardware mode and RecordingCanvas size suffix itself.
pub fn throw_if_cannot_draw(bitmap: &CanvasBitmap) -> Result<(), CallbackFailure> {
    if bitmap.is_recycled() {
        let mut message: Vec<u16> = "Canvas: trying to use a recycled bitmap ".to_utf16_vec();
        message.extend(bitmap.object_to_string_utf16()?);
        return Err(native_throwable_sdk::runtime_exception_message(Some(&message)));
    }
    if !bitmap.is_premultiplied()? && bitmap.config()? == Some(5) && bitmap.has_alpha()? {
        let mut message: Vec<u16> = "Canvas: trying to use a non-premultiplied bitmap ".to_utf16_vec();
        message.extend(bitmap.object_to_string_utf16()?);
        return Err(native_throwable_sdk::runtime_exception_message(Some(&message)));
    }
    Ok(())
}



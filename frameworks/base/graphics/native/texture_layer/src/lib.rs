// Copyright (C) 2011 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original TextureLayer over the SAME HardwareRenderer and DeferredLayerUpdater.
//! No RenderProxy, update queue, SurfaceTexture or Bitmap is copied here.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_canvas::{CanvasBitmap, CanvasTextureLayer};
use native_handler_runtime::CallbackFailure;
use crate::native_hardware_renderer::TextureLayerRenderer;
use crate::native_surface_texture::SurfaceTexture;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex, MutexGuard},
};

extern "C" {
    // ABI-INTEROP: DeferredLayerUpdater
    fn native_hwui_texture_layer_acquire(layer: *mut c_void);
    // ABI-INTEROP: DeferredLayerUpdater
    fn native_hwui_texture_layer_release(layer: *mut c_void);
    // ABI-INTEROP: DeferredLayerUpdater
    fn native_hwui_texture_layer_prepare(
        layer: *mut c_void,
        width: i32,
        height: i32,
        opaque: bool,
    ) -> bool;
    // ABI-INTEROP: DeferredLayerUpdater
    fn native_hwui_texture_layer_set_paint(layer: *mut c_void, paint: *const c_void);
    // ABI-INTEROP: DeferredLayerUpdater
    fn native_hwui_texture_layer_set_transform(layer: *mut c_void, matrix: *const c_void);
    // ABI-INTEROP: DeferredLayerUpdater
    fn native_hwui_texture_layer_set_surface_texture(layer: *mut c_void, surface: *mut c_void);
    // ABI-INTEROP: DeferredLayerUpdater
    fn native_hwui_texture_layer_update_surface_texture(layer: *mut c_void);
}

struct NativeLayer(Mutex<usize>);
impl NativeLayer {
    unsafe fn adopt(raw: *mut c_void) -> Arc<Self> {
        native_hwui_texture_layer_acquire(raw);
        Arc::new(Self(Mutex::new(raw as usize)))
    }
    fn handle(&self) -> *mut c_void {
        *lock(&self.0) as *mut c_void
    }
    unsafe fn release(&self) {
        let raw = std::mem::replace(&mut *lock(&self.0), 0) as *mut c_void;
        if !raw.is_null() {
            native_hwui_texture_layer_release(raw);
        }
    }
}
impl Drop for NativeLayer {
    fn drop(&mut self) {
        unsafe {
            self.release();
        }
    }
}
struct Fields {
    renderer: Option<Arc<dyn TextureLayerRenderer>>,
    // Original mFinalizer remains present while its release zeroes the pointer;
    // field-null assignment follows that native release, not an early commit.
    finalizer: Option<Arc<NativeLayer>>,
}

/// Same original TextureLayer allocation, retaining its actual renderer.
pub struct TextureLayer {
    fields: Mutex<Fields>,
}
impl TextureLayer {
    /// Original renderer factory followed by TextureLayer.adoptTextureLayer.
    /// # Safety
    /// The original renderer's call owner and its mature context remain live.
    pub unsafe fn create(
        renderer: Arc<dyn TextureLayerRenderer>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let native = renderer.create_texture_layer_native()?;
        Self::adopt(Some(renderer), native)
    }
    /// Original private constructor validates both arguments before retaining
    /// the original VirtualLightRefBase. `native` is the original new-layer result.
    /// # Safety
    /// A nonzero native pointer belongs to this actual renderer's factory and
    /// has not yet acquired its original VirtualRefBasePtr strong reference.
    pub unsafe fn adopt(
        renderer: Option<Arc<dyn TextureLayerRenderer>>,
        native: *mut c_void,
    ) -> Result<Arc<Self>, CallbackFailure> {
        if renderer.is_none() || native.is_null() {
            let mut text = "Either hardware renderer: "
                .to_utf16_vec();
            if let Some(renderer) = renderer.as_ref() {
                text.extend(renderer.object_to_string_utf16()?);
            } else {
                text.extend("null".encode_utf16());
            }
            text.extend(
                format!(" or deferredUpdater: {} is invalid", native as usize as i64)
                    .encode_utf16(),
            );
            return Err(native_throwable_sdk::illegal_argument_message(Some(&text)));
        }
        let finalizer = NativeLayer::adopt(native);
        Ok(Arc::new(Self {
            fields: Mutex::new(Fields {
                renderer,
                finalizer: Some(finalizer),
            }),
        }))
    }
    fn finalizer(&self) -> Result<Arc<NativeLayer>, CallbackFailure> {
        lock(&self.fields)
            .finalizer
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn renderer(&self) -> Result<Arc<dyn TextureLayerRenderer>, CallbackFailure> {
        lock(&self.fields)
            .renderer
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original getLayerHandle/getDeferredLayerUpdater; no native pointer substitute.
    /// # Safety
    /// This layer/renderer is retained and serialized until the native consumer returns.
    pub unsafe fn native_handle(&self) -> Result<*mut c_void, CallbackFailure> {
        Ok(self.finalizer()?.handle())
    }
    /// Original close: valid guard, renderer cancellation, renderer-null,
    /// VirtualRefBasePtr.release, then finalizer-null. No queue/thread is created.
    /// # Safety
    /// Same original serialized layer and renderer callback owner.
    pub unsafe fn close(&self) -> Result<(), CallbackFailure> {
        let finalizer = lock(&self.fields).finalizer.clone();
        let Some(finalizer) = finalizer else { return Ok(()); };
        if finalizer.handle().is_null() {
            return Ok(());
        }
        self.renderer()?.cancel_layer_update(finalizer.handle())?;
        let old_renderer = lock(&self.fields).renderer.take();
        drop(old_renderer);
        finalizer.release();
        let old_finalizer = lock(&self.fields).finalizer.take();
        drop(old_finalizer);
        Ok(())
    }
    /// Original setLayerPaint then pushLayerUpdate on the same renderer.
    /// # Safety
    /// Same serialized layer and optional actual Paint throughout the native call.
    pub unsafe fn set_layer_paint(
        &self,
        paint: Option<&mut crate::native_graphics_paint::Paint>,
    ) -> Result<(), CallbackFailure> {
        let raw = self.native_handle()?;
        {
            let paint = crate::native_graphics_paint::borrow_native(
                paint.map_or(std::ptr::null(), |paint| paint.as_borrowed_native_handle()))?;
            native_hwui_texture_layer_set_paint(raw, paint.as_ptr());
        }
        self.renderer()?.push_layer_update(self.native_handle()?)
    }
    /// Original native setSize OR setBlend; both execute even when size changes.
    /// # Safety
    /// Same live serialized DeferredLayerUpdater.
    pub unsafe fn prepare(
        &self,
        width: i32,
        height: i32,
        opaque: bool,
    ) -> Result<bool, CallbackFailure> {
        Ok(native_hwui_texture_layer_prepare(
            self.native_handle()?,
            width,
            height,
            opaque,
        ))
    }
    /// Original transform setter, then original renderer update scheduling.
    /// # Safety
    /// Same serialized layer and actual matrix receiver retained through call.
    pub unsafe fn set_transform(
        &self,
        matrix: Option<&mut crate::native_graphics_matrix_client::Matrix>,
    ) -> Result<(), CallbackFailure> {
        let raw = self.native_handle()?;
        let matrix = matrix.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_hwui_texture_layer_set_transform(
            raw,
            matrix.native_handle_for_render_node() as *const c_void,
        );
        self.renderer()?.push_layer_update(self.native_handle()?)
    }
    /// Original copyLayerInto uses the same actual Bitmap, not another pixel buffer.
    /// # Safety
    /// Same serialized layer/renderer/Bitmap until the native copy returns.
    pub unsafe fn copy_into(
        &self,
        bitmap: Option<&CanvasBitmap>,
    ) -> Result<bool, CallbackFailure> {
        let renderer = self.renderer()?;
        let raw = self.native_handle()?;
        let bitmap = bitmap.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        renderer.copy_layer_into(raw, bitmap)
    }
    /// Original renderer detachSurfaceTexture; keeps the same updater allocation.
    /// # Safety
    /// Same original renderer/layer serialized through native detachment.
    pub unsafe fn detach_surface_texture(&self) -> Result<(), CallbackFailure> {
        self.renderer()?
            .detach_surface_texture(self.native_handle()?)
    }
    /// Original setSurfaceTexture borrows the actual native SurfaceTexture,
    /// then the renderer schedules this SAME DeferredLayerUpdater.
    /// # Safety
    /// Same live serialized layer, renderer and SurfaceTexture through native handoff.
    pub unsafe fn set_surface_texture(
        &self,
        surface: Option<&SurfaceTexture>,
    ) -> Result<(), CallbackFailure> {
        let raw = self.native_handle()?;
        // @NonNull is not a Java check here: original NDK extraction accepts
        // null and hands an empty AutoTextureRelease to the SAME updater.
        let surface = surface.map_or(std::ptr::null_mut(), |surface| {
            surface.acquire_ndk_surface_texture()
        });
        native_hwui_texture_layer_set_surface_texture(raw, surface);
        self.renderer()?.push_layer_update(self.native_handle()?)
    }
    /// Original updateTexImage on the mature updater followed by pushLayerUpdate.
    /// # Safety
    /// Same original serialized layer/renderer and current graphics context.
    pub unsafe fn update_surface_texture(&self) -> Result<(), CallbackFailure> {
        native_hwui_texture_layer_update_surface_texture(self.native_handle()?);
        self.renderer()?.push_layer_update(self.native_handle()?)
    }
}
impl CanvasTextureLayer for TextureLayer {
    unsafe fn native_layer_handle(&self) -> Result<*mut c_void, CallbackFailure> {
        self.native_handle()
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

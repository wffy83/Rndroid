// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.graphics.RecordingCanvas. Its own shared pool and per-Canvas
//! node/dimensions stay here, not in Root/Renderer or a second rendering authority.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{RenderNode, RenderNodeBinding, RenderNodeReference};
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::{ffi::c_void, sync::{Arc, Mutex, Weak}};

pub use crate::native_canvas::CanvasBitmap;

struct Pool { max_bitmap_size: i32, values: Mutex<Vec<Arc<RecordingCanvas>>> }
static POOL: OnceCell<Pool> = OnceCell::new();
fn pool() -> Result<&'static Pool, CallbackFailure> {
    POOL.get_or_try_init(|| {
        // Original MAX_BITMAP_SIZE initializer precedes the SynchronizedPool.
        let value = native_system_properties::get_int("ro.hwui.max_texture_allocation_size", 100 * 1024 * 1024)
            .map_err(CallbackFailure::new)?;
        Ok(Pool { max_bitmap_size: value.max(100 * 1024 * 1024), values: Mutex::new(Vec::with_capacity(25)) })
    })
}
pub(super) struct Fields {
    node: Option<RenderNodeBinding>, outward: Weak<Mutex<Option<NodeLease>>>, width: i32, height: i32,
    recording_thread: Option<std::thread::ThreadId>,
    active_draws: usize,
    // BaseCanvas.mScreenDensity starts at DENSITY_NONE; pool reuse does not reset it.
    screen_density: i32,
    pub(super) filter: Option<Arc<crate::native_canvas::DrawFilter>>,
    #[cfg(native_framework_libcore)]
    bitmap_inputs: Vec<CanvasBitmap>,
}
struct NodeLease { _node: RenderNode, _source: RenderNodeReference }
/// Same original pooled hardware Canvas and its current recording-node lease.
pub struct RecordingCanvas {
    self_reference: Weak<RecordingCanvas>,
    native: std::sync::atomic::AtomicPtr<c_void>, pub(super) fields: Mutex<Fields>,
    // BaseCanvas opt-in field, not reset by the original pooled Canvas reuse.
    allow_hardware_features_in_software: std::sync::atomic::AtomicBool,
}
/// The original pooled Canvas and the node lease for this recording interval.
/// Recycle clears the interval's node and its View/component roots. A reused
/// Canvas issues a separate lease for the next recording.
#[derive(Clone)]
pub struct RecordingCanvasReference {
    canvas: Arc<RecordingCanvas>,
    source: Arc<Mutex<Option<NodeLease>>>,
}
impl RecordingCanvasReference {
    pub(super) fn resident(&self) -> Arc<RecordingCanvas> { self.canvas.clone() }
    /// Same recording interval, even when the pool reuses the Canvas allocation.
    pub fn same_recording(&self, other: &Self) -> bool { Arc::ptr_eq(&self.source, &other.source) }

    /// Checks the original thread and that this particular recording is active.
    pub fn check_drawing_owner(&self) -> Result<(), CallbackFailure> {
        let fields = self.canvas.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.check_interval(&fields)
    }

    fn check_interval(&self, fields: &Fields) -> Result<(), CallbackFailure> {
        let current = std::ptr::eq(fields.outward.as_ptr(), Arc::as_ptr(&self.source));
        match fields.recording_thread.filter(|_| current) {
            Some(thread) if thread == std::thread::current().id() => Ok(()),
            Some(_) => Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread)),
            None => Err(native_throwable_sdk::illegal_state_message(Some(
                &"RecordingCanvas recording has ended".to_utf16_vec()))),
        }
    }
    pub(super) fn begin_drawing(self) -> Result<RecordingDraw, CallbackFailure> {
        {
            let mut fields = self.canvas.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            self.check_interval(&fields)?;
            fields.active_draws += 1;
        }
        Ok(RecordingDraw(self))
    }

    /// Original Canvas argument capability. It owns this SAME pooled object and
    /// its live-node alias cell; endRecording/recycle still clears that cell.
    pub fn as_sdk_reference(&self) -> native_application_abi::Reference {
        unsafe { native_application_abi::Reference::from_class_parts( Arc::into_raw(Arc::new(self.clone())).cast(),
            retain_sdk_canvas, release_sdk_canvas, SDK_CANVAS_REFERENCE_CLASS.identity()) }
    }
    /// Same original hardware Canvas receiver and concrete original API methods.
    pub fn api_view(&self) -> native_canvas_sdk_abi::Canvas {
        unsafe { native_canvas_sdk_abi::Canvas::from_owner_parts(
            self.as_sdk_reference(), &RECORDING_OPERATIONS) }
    }
    /// Same-owner interpretation at an original Canvas API implementation.
    /// No APP layout or mature HWUI pointer is accepted as an object.
    /// # Safety
    /// reference is borrowed live for this synchronous call.
    pub unsafe fn from_borrowed_sdk_reference(reference: &native_application_abi::Reference)
        -> Option<Self> {
        if !reference.has_class(SDK_CANVAS_REFERENCE_CLASS.identity()) { return None; }
        Some((*reference.as_ptr().cast::<RecordingCanvasReference>()).clone())
    }
}

/// A live recording interval through a synchronous SDK draw and its callbacks.
pub struct RecordingDraw(RecordingCanvasReference);

impl std::ops::Deref for RecordingDraw {
    type Target = RecordingCanvas;
    fn deref(&self) -> &RecordingCanvas { &self.0 }
}

impl Drop for RecordingDraw {
    fn drop(&mut self) {
        self.0.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).active_draws -= 1;
    }
}

// API: M:android.view.View#onDraw(android.graphics.Canvas)
unsafe extern "C" fn retain_sdk_canvas(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<RecordingCanvasReference>());
}
// API: M:android.view.View#onDraw(android.graphics.Canvas)
unsafe extern "C" fn release_sdk_canvas(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<RecordingCanvasReference>()));
}
impl std::ops::Deref for RecordingCanvasReference {
    type Target = RecordingCanvas;
    fn deref(&self) -> &RecordingCanvas { &self.canvas }
}
// Only its original pool/native lifetime crosses threads. All recording methods
// require the actual serialized staging owner; this does not authorize cross-thread drawing.
unsafe impl Send for RecordingCanvas {}
unsafe impl Sync for RecordingCanvas {}
impl Drop for RecordingCanvas {
    fn drop(&mut self) {
        unsafe {
            let result = self.release();
            if result.is_err() {
                // The native peer and all its recorded children already retired.
                // End this actual Canvas's remaining field owners before fatal;
                // no fields/alias guard spans either a release or diagnostic.
                let fields = self.fields.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner);
                let node = fields.node.take();
                let filter = fields.filter.take();
                drop(node);
                drop(filter);
            }
            super::finish_final_retirement(result);
        }
    }
}
impl RecordingCanvas {
    /// Strong projection of the original borrowed draw argument. The caller's
    /// actual beginRecording/SDK reference is still live throughout this borrow;
    /// no native peer, node, source cell or Canvas state is copied or re-created.
    pub fn reference(&self) -> Result<RecordingCanvasReference, CallbackFailure> {
        let canvas = self.self_reference.upgrade().ok_or_else(|| CallbackFailure::new(
            RecordingCanvasArgumentLost))?;
        let source = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .outward.upgrade().ok_or_else(|| CallbackFailure::new(RecordingCanvasArgumentLost))?;
        Ok(RecordingCanvasReference { canvas, source })
    }
    /// Inherited Canvas.release clears mNativeCanvasWrapper before running the
    /// original owned finalizer. Pool ownership is not an alternate finalizer;
    /// explicit release and final Drop retire the same native peer exactly once.
    /// # Safety
    /// The original owner serializes release with all calls on this Canvas.
    pub unsafe fn release(&self) -> Result<(), CallbackFailure> {
        let retired_bitmaps = self.end_recording();
        let peer = self.native.swap(std::ptr::null_mut(), std::sync::atomic::Ordering::Relaxed);
        if !peer.is_null() {
            let failure = native_recording_canvas_release(peer);
            drop(retired_bitmaps);
            if !failure.is_null() {
                return super::clean_finalizer_failure(CallbackFailure::from_owned_handle(failure));
            }
        }
        Ok(())
    }
    pub(super) unsafe fn obtain(node: &RenderNode, source: RenderNodeReference, width: i32, height: i32)
        -> Result<RecordingCanvasReference, CallbackFailure> {
        let pool = pool()?;
        let canvas = pool.values.lock().unwrap_or_else(|e| e.into_inner()).pop();
        let canvas = match canvas {
            Some(canvas) => {
                native_recording_canvas_reset(canvas.native_handle(), node.borrowed_native_handle(), width, height);
                canvas
            }
            None => {
                // Original mature native Canvas creation is a bionic-aborting allocation.
                let native = std::ptr::NonNull::new(native_recording_canvas_create(node.borrowed_native_handle(), width, height))
                    .expect("original HWUI RecordingCanvas creation");
                // Original super(nonzero nativeCanvas) reads Bitmap's default
                // density before RecordingCanvas then sets its own density to 0.
                crate::native_bitmap_density::get_default_density();
                Arc::new_cyclic(|self_reference| Self { self_reference: self_reference.clone(),
                native: std::sync::atomic::AtomicPtr::new(native.as_ptr()),
                fields: Mutex::new(Fields { node: None, outward: Weak::new(), width: 0, height: 0,
                    recording_thread: None, active_draws: 0, screen_density: 0, filter:None,
                    #[cfg(native_framework_libcore)]
                    bitmap_inputs: Vec::new() }),
                allow_hardware_features_in_software: std::sync::atomic::AtomicBool::new(false),
                })
            },
        };
        let outward = Arc::new(Mutex::new(Some(NodeLease { _node: node.clone(), _source: source })));
        let retired = {
            let mut fields = canvas.fields.lock().unwrap_or_else(|e| e.into_inner());
            let retired = fields.node.replace(node.inward_binding());
            fields.outward = Arc::downgrade(&outward);
            fields.width = width;
            fields.height = height;
            fields.recording_thread = Some(std::thread::current().id());
            retired
        };
        drop(retired);
        Ok(RecordingCanvasReference { canvas, source: outward })
    }
    pub(super) fn check_can_end_recording(&self) -> Result<(), CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.active_draws != 0 {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Cannot end recording from an active RecordingCanvas draw".to_utf16_vec())));
        }
        Ok(())
    }

    fn end_recording(&self) -> Vec<CanvasBitmap> {
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.recording_thread = None;
        #[cfg(native_framework_libcore)]
        return std::mem::take(&mut fields.bitmap_inputs);
        #[cfg(not(native_framework_libcore))]
        Vec::new()
    }

    pub(super) unsafe fn finish_recording(&self, node: &RenderNode) -> Result<(), CallbackFailure> {
        let bitmaps = self.end_recording();
        #[cfg(native_framework_libcore)]
        let peers: Vec<_> = bitmaps.iter().map(|bitmap| bitmap.peer_for_recording()).collect();
        #[cfg(not(native_framework_libcore))]
        let peers: [*mut c_void; 0] = { drop(bitmaps); [] };
        super::original_operation_result(native_recording_canvas_finish(
            self.native_handle(), node.borrowed_native_handle(), peers.as_ptr(), peers.len()))
    }
    pub(super) fn recycle(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let (retired, outward) = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.node.take(), std::mem::take(&mut fields.outward).upgrade())
        };
        // Original mNode=null also retires the same-node roots shared by every
        // escaping alias of the finished recording.
        let retired_source = outward.as_ref().and_then(|outward|
            outward.lock().unwrap_or_else(|e| e.into_inner()).take());
        // Releasing an enclosing View/component may execute its owner code.
        // Neither Canvas fields nor the alias cell lock spans that retirement.
        drop(retired);
        drop(retired_source);
        let pool = pool()?;
        let mut values = pool.values.lock().unwrap_or_else(|e| e.into_inner());
        if values.iter().any(|canvas| Arc::ptr_eq(canvas, self)) {
            drop(values);
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Already in the pool!".to_utf16_vec())));
        }
        if values.len() < 25 { values.push(self.clone()); }
        Ok(())
    }
    /// Original recording viewport width, not RenderNode bounds.
    pub fn width(&self) -> i32 { self.fields.lock().unwrap_or_else(|e| e.into_inner()).width }
    /// Original RecordingCanvas override silently drops setDensity.
    pub fn set_density(&self, _density:i32) {}
    /// Actual inherited BaseCanvas field remains zero on every RecordingCanvas.
    pub fn density(&self) -> i32 { 0 }
    /// Original hardware override, independent of actual target opacity.
    pub fn is_opaque(&self) -> bool { false }
    /// Original hardware class identity.
    pub fn is_hardware_accelerated(&self) -> bool { true }
    /// Original RecordingCanvas.setBitmap rejects before dereferencing Bitmap.
    pub fn set_bitmap(&self,_bitmap:Option<CanvasBitmap>) -> Result<(),CallbackFailure> {
        Err(native_throwable_sdk::unsupported_operation_message(None))
    }
    /// Original RenderProxy maximum, not raster 32766 or a fixed device value.
    pub fn maximum_bitmap_width(&self) -> i32 { unsafe { native_graphics_canvas_max_texture_size() } }
    /// Original same RenderProxy maximum texture-size query.
    pub fn maximum_bitmap_height(&self) -> i32 { unsafe { native_graphics_canvas_max_texture_size() } }
    /// Original inherited opt-in field, even though Recording draws are hardware.
    pub fn set_hw_features_in_sw_mode_enabled(&self, enabled:bool) {
        self.allow_hardware_features_in_software.store(enabled,std::sync::atomic::Ordering::Relaxed);
    }
    /// Original inherited opt-in field value; pooled reuse does not reset it.
    pub fn is_hw_features_in_sw_mode_enabled(&self) -> bool {
        self.allow_hardware_features_in_software.load(std::sync::atomic::Ordering::Relaxed)
    }
    /// Original recording viewport height.
    pub fn height(&self) -> i32 { self.fields.lock().unwrap_or_else(|e| e.into_inner()).height }
    /// Original class-initialized MAX_BITMAP_SIZE.
    pub fn max_bitmap_size() -> Result<i32, CallbackFailure> { Ok(pool()?.max_bitmap_size) }
    /// Same original current mNode; null after recycle.
    pub fn node(&self) -> Option<RenderNode> {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).node.as_ref().and_then(RenderNodeBinding::rooted)
    }
    /// # Safety
    /// This Canvas is between its actual begin/endRecording on the original staging owner.
    pub unsafe fn save(&self) -> i32 { native_recording_canvas_save(self.native_handle(), 3) }
    /// Original inherited Canvas.drawPicture: endRecording, save, actual
    /// hardware Picture.draw, then normal-only restore on this SAME canvas.
    /// # Safety
    /// Canvas/Picture and their original staging/enclosing roots remain live.
    #[cfg(native_framework_libcore)]
    pub(crate) unsafe fn draw_picture(&self, picture: Option<&crate::native_picture::Picture>)
        -> Result<(),CallbackFailure> {
        let picture=picture.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        picture.end_recording()?;
        let saved=self.save();
        picture.draw_to(self)?;
        self.restore_to_count(saved)?;
        Ok(())
    }
    /// Original removed save(CLIP_SAVE_FLAG) overload used by ViewGroup itself.
    /// # Safety
    /// Same original active Canvas and serialized staging owner.
    pub unsafe fn save_clip(&self) -> i32 { native_recording_canvas_save(self.native_handle(), 2) }
    /// Original Canvas.restore, with the original hardware compatibility gate.
    /// # Safety
    /// Same active recording Canvas and source through native/error return.
    pub unsafe fn restore(&self) -> Result<(), CallbackFailure> {
        let result = native_recording_canvas_restore(self.native_handle());
        if !result && !super::canvas::compatibility_restore() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Underflow in restore - more restores than saves".to_utf16_vec())));
        }
        Ok(())
    }
    /// Original Canvas.getClipBounds Rect rounding, including zero Rect on false.
    /// # Safety
    /// Same actual Canvas/source and original serialized recording caller.
    pub unsafe fn get_clip_bounds(&self, output: &mut [i32; 4]) -> Result<bool, CallbackFailure> {
        let result = native_recording_canvas_get_clip_bounds(self.native_handle(), output.as_mut_ptr());
        Ok(result)
    }
    /// # Safety
    /// Same original recording interval, source and staging caller.
    pub unsafe fn restore_to_count(&self, mut count: i32) -> Result<(), CallbackFailure> {
        if count < 1 {
            if !super::canvas::compatibility_restore() {
                return Err(native_throwable_sdk::illegal_argument_message(Some(
                    &"Underflow in restoreToCount - more restores than saves".to_utf16_vec())));
            }
            count = 1;
        }
        native_recording_canvas_restore_to_count(self.native_handle(), count);
        Ok(())
    }
    /// # Safety
    /// Same original recording interval/source and serialized staging caller.
    pub unsafe fn translate(&self, dx: f32, dy: f32) { native_recording_canvas_translate(self.native_handle(), dx, dy); }
    /// # Safety
    /// Same original active Canvas and serialized staging owner.
    pub unsafe fn scale(&self, sx: f32, sy: f32) { native_recording_canvas_scale(self.native_handle(), sx, sy); }
    /// Original Canvas clipRect overload always intersects.
    /// # Safety
    /// Same actual active recording interval/source and staging caller.
    pub unsafe fn clip_rect(&self, left: f32, top: f32, right: f32, bottom: f32) -> bool {
        native_recording_canvas_clip_rect(self.native_handle(), left, top, right, bottom)
    }
    /// Original conservative mature Canvas rejection, not local geometry clipping.
    /// # Safety
    /// Same active recording interval/source and serialized staging caller.
    pub unsafe fn quick_reject(&self, left: f32, top: f32, right: f32, bottom: f32) -> bool {
        native_recording_canvas_quick_reject(self.native_handle(), left, top, right, bottom)
    }
    /// Original Canvas.drawColor(int) SRC_OVER operation.
    /// # Safety
    /// Same actual Canvas and original staging caller through the completed mature call.
    pub unsafe fn draw_color(&self, color: u32) -> Result<(), CallbackFailure> {
        native_recording_canvas_draw_color(self.native_handle(), color);
        Ok(())
    }
    /// Original native Canvas rectangle operation, with a borrowed mature Paint.
    /// # Safety
    /// The original recording interval remains live throughout the Paint borrow.
    pub unsafe fn draw_rect_with_native_paint(&self, left: f32, top: f32, right: f32, bottom: f32,
        paint: &crate::native_graphics_paint::NativePaintBorrow<'_>) -> Result<(), CallbackFailure> {
        crate::native_canvas::BaseCanvas::with_paint_pixels(self, paint, &mut || {
            native_recording_canvas_draw_rect(self.native_handle(), left, top, right, bottom, paint.as_ptr());
        })
    }
    /// Original Canvas.setScreenDensity on this same pooled Canvas object.
    /// # Safety
    /// Its original staging caller serializes this inherited field and draws.
    pub unsafe fn set_screen_density(&self, density: i32) {
        self.fields.lock().unwrap().screen_density = density;
    }
    /// Original drawBitmap(Bitmap,Rect,Rect,null Paint), as called by ImageWallpaper.
    /// BaseCanvas and RecordingCanvas validation precede borrowing the same peer.
    /// # Safety
    /// Same active recording caller; actual Bitmap/Rects stay rooted through the
    /// synchronous mature Canvas draw and original pending failure transfer.
    pub unsafe fn draw_bitmap_rect_no_paint(&self, bitmap: Option<&CanvasBitmap>,
        source: Option<&crate::native_rect::Rect>, destination: Option<&crate::native_rect::Rect>)
        -> Result<(), CallbackFailure> {
        let destination = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bitmap = bitmap.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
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
        // Hardware RecordingCanvas permits hardware Bitmap; null Paint has no
        // hardware-only feature to reject via the software-only Paint check.
        let bytes = bitmap.byte_count()?;
        if bytes > pool()?.max_bitmap_size {
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &format!("Canvas: trying to draw too large({bytes}bytes) bitmap.")
                    .to_utf16_vec())));
        }
        let source = source.copied().unwrap_or_else(|| crate::native_rect::Rect {
            left: 0, top: 0, right: bitmap.width(), bottom: bitmap.height() });
        let screen_density = self.fields.lock().unwrap().screen_density;
        let density = bitmap.density();
        crate::native_canvas::BaseCanvas::with_bitmap_pixels(self, bitmap, &mut |peer|
            native_recording_canvas_draw_bitmap_rect(
            self.native_handle(), peer,
            source.left as f32, source.top as f32, source.right as f32, source.bottom as f32,
            destination.left as f32, destination.top as f32, destination.right as f32, destination.bottom as f32,
            screen_density, density))
    }
    /// Original BaseCanvas.drawText's full String range over mature Canvas/Minikin.
    /// # Safety
    /// Same active Canvas and rooted serialized C++ Paint/TextPaint. Text remains
    /// borrowed through the complete synchronous native/error call.
    pub unsafe fn draw_text_with_native_paint(&self, text: &[u16], x: f32, y: f32,
        bidi_flags: i32, paint: &crate::native_graphics_paint::NativePaintBorrow<'_>) -> Result<(), CallbackFailure> {
        crate::native_canvas::BaseCanvas::with_paint_pixels(self, paint, &mut || {
            native_recording_canvas_draw_text(self.native_handle(), text.as_ptr(), text.len(), x, y,
                bidi_flags, paint.as_ptr());
        })
    }
    /// # Safety
    /// Same original recording interval/source and serialized staging caller.
    pub unsafe fn enable_z(&self, enabled: bool) { native_recording_canvas_enable_z(self.native_handle(), enabled); }
    /// # Safety
    /// Same original recording interval and both actual Canvas/node sources alive.
    pub unsafe fn draw_render_node(&self, node: Option<&RenderNode>) -> Result<(), CallbackFailure> {
        let node = node.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_recording_canvas_draw_render_node(self.native_handle(), node.borrowed_native_handle());
        Ok(())
    }
    /// Original integer functor consumer. The existing HWUI functor producer and
    /// lifetime remain in HWUI; this does not construct or load WebView.
    /// # Safety
    /// Actual valid original functor ID and Canvas source survive native capture.
    pub unsafe fn draw_webview_functor(&self,functor:i32) -> Result<(),CallbackFailure> {
        native_graphics_canvas_draw_webview_functor(self.native_handle(),functor);
        Ok(())
    }
    /// Original same-layer borrowed handle, preserving its strong Renderer owner.
    /// # Safety
    /// Same Canvas/layer/renderer remain rooted until native capture returns.
    pub unsafe fn draw_texture_layer(&self,layer:Option<&dyn crate::native_canvas::CanvasTextureLayer>)
        -> Result<(),CallbackFailure> {
        let layer=layer.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_layer_handle()?;
        native_graphics_canvas_draw_texture_layer(self.native_handle(),layer);
        Ok(())
    }
    /// Original property-circle evaluation order x→y→radius→Paint.
    /// # Safety
    /// Actual property containers and Canvas live through native strong capture.
    pub unsafe fn draw_circle_properties(&self,x:Option<&crate::native_canvas_property::FloatProperty>,
        y:Option<&crate::native_canvas_property::FloatProperty>,radius:Option<&crate::native_canvas_property::FloatProperty>,
        paint:Option<&crate::native_canvas_property::PaintProperty>) -> Result<(),CallbackFailure> {
        let x=x.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_handle();
        let y=y.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_handle();
        let radius=radius.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_handle();
        let paint = paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_graphics_canvas_draw_circle_properties(self.native_handle(), x, y, radius,
            paint.native_handle());
        #[cfg(native_framework_libcore)]
        crate::native_canvas::BaseCanvas::retain_bitmap_inputs(self, paint.bitmap_inputs());
        Ok(())
    }
    /// Original property-round-rect reads actual containers in argument order.
    /// bounds retain [left,top,right,bottom] property objects; radii [rx,ry].
    /// # Safety
    /// All actual property containers/Canvas survive the mature strong capture.
    pub unsafe fn draw_round_rect_properties(&self,bounds:[Option<&crate::native_canvas_property::FloatProperty>;4],
        radii:[Option<&crate::native_canvas_property::FloatProperty>;2],paint:Option<&crate::native_canvas_property::PaintProperty>)
        -> Result<(),CallbackFailure> {
        let [left,top,right,bottom]=bounds; let [x,y]=radii;
        let left=left.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_handle();
        let top=top.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_handle();
        let right=right.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_handle();
        let bottom=bottom.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_handle();
        let x=x.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_handle();
        let y=y.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_handle();
        let paint = paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_graphics_canvas_draw_round_rect_properties(self.native_handle(), left, top, right,
            bottom, x, y, paint.native_handle());
        #[cfg(native_framework_libcore)]
        crate::native_canvas::BaseCanvas::retain_bitmap_inputs(self, paint.bitmap_inputs());
        Ok(())
    }
    /// Original property-ripple: x/y/radius/Paint/progress/phase then actual
    /// RuntimeShader builder. Mature HWUI captures its original effect/values.
    /// center is [x,y], animation [progress,phase], all SAME property objects.
    /// # Safety
    /// Same original containers, Shader and Canvas are retained through capture.
    pub unsafe fn draw_ripple_properties(&self,center:[Option<&crate::native_canvas_property::FloatProperty>;2],
        radius:Option<&crate::native_canvas_property::FloatProperty>,paint:Option<&crate::native_canvas_property::PaintProperty>,
        animation:[Option<&crate::native_canvas_property::FloatProperty>;2],color:u32,shader:Option<&dyn crate::native_canvas::CanvasRuntimeShader>)
        -> Result<(),CallbackFailure> {
        let [x,y]=center; let [progress,phase]=animation;
        let x=x.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_handle();
        let y=y.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_handle();
        let radius=radius.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_handle();
        let paint = paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let progress=progress.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_handle();
        let phase=phase.ok_or_else(native_throwable_sdk::null_pointer_failure)?.native_handle();
        let shader = shader.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let record = |builder| native_graphics_canvas_draw_ripple_properties(
            self.native_handle(), x, y, radius, paint.native_handle(), progress, phase, color, builder);
        #[cfg(native_framework_libcore)]
        shader.with_native_shader_builder(&mut |builder, inputs| {
            record(builder);
            crate::native_canvas::BaseCanvas::retain_bitmap_inputs(self, inputs);
            crate::native_canvas::BaseCanvas::retain_bitmap_inputs(self, paint.bitmap_inputs());
        });
        #[cfg(not(native_framework_libcore))]
        shader.with_native_shader_builder(&mut { record });
        Ok(())
    }
    /// Internal mature Canvas pointer, borrowed through this original recording lease.
    pub fn native_handle(&self) -> *mut c_void { self.native.load(std::sync::atomic::Ordering::Relaxed) }

}

#[derive(Debug)]
struct RecordingCanvasArgumentLost;
impl std::fmt::Display for RecordingCanvasArgumentLost {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("original draw argument lost its still-live RecordingCanvas reference")
    }
}
impl std::error::Error for RecordingCanvasArgumentLost {}

static RECORDING_OPERATIONS: native_canvas_sdk_abi::Operations = native_canvas_sdk_abi::Operations {
    save: sdk_save, restore_to_count: sdk_restore_to_count, translate: sdk_translate,
    scale: sdk_scale, draw_color: sdk_draw_color, hardware: sdk_hardware,
    set_draw_filter: sdk_set_draw_filter,
};
unsafe fn sdk_receiver(reference: *const native_application_abi::Reference)
    -> Result<RecordingCanvasReference, CallbackFailure> {
    reference.as_ref().and_then(|reference| RecordingCanvasReference::from_borrowed_sdk_reference(reference))
        .ok_or_else(|| CallbackFailure::new(RecordingCanvasArgumentLost))
}
unsafe fn sdk_drawing_receiver(reference: *const native_application_abi::Reference)
    -> Result<RecordingCanvasReference, CallbackFailure> {
    let canvas = sdk_receiver(reference)?;
    canvas.check_drawing_owner()?;
    Ok(canvas)
}
fn sdk_finish(body: Result<(), CallbackFailure>) -> *mut c_void {
    body.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: M:android.graphics.Canvas#save()
unsafe extern "C" fn sdk_save(reference: *const native_application_abi::Reference,
    output: *mut i32) -> *mut c_void {
    sdk_finish(sdk_drawing_receiver(reference).map(|canvas| output.write(canvas.save())))
}
// API: M:android.graphics.Canvas#restoreToCount(int)
unsafe extern "C" fn sdk_restore_to_count(reference: *const native_application_abi::Reference,
    count: i32) -> *mut c_void {
    sdk_finish(sdk_drawing_receiver(reference).and_then(|canvas| canvas.restore_to_count(count)))
}
// API: M:android.graphics.Canvas#translate(float,float)
unsafe extern "C" fn sdk_translate(reference: *const native_application_abi::Reference,
    x: f32, y: f32) -> *mut c_void {
    sdk_finish(sdk_drawing_receiver(reference).map(|canvas| canvas.translate(x, y)))
}
// API: M:android.graphics.Canvas#scale(float,float)
unsafe extern "C" fn sdk_scale(reference: *const native_application_abi::Reference,
    x: f32, y: f32) -> *mut c_void {
    sdk_finish(sdk_drawing_receiver(reference).map(|canvas| canvas.scale(x, y)))
}
// API: M:android.graphics.Canvas#drawColor(int)
unsafe extern "C" fn sdk_draw_color(reference: *const native_application_abi::Reference,
    color: u32) -> *mut c_void {
    sdk_finish(sdk_drawing_receiver(reference).and_then(|canvas| canvas.draw_color(color)))
}
// API: M:android.graphics.Canvas#isHardwareAccelerated()
unsafe extern "C" fn sdk_hardware(reference: *const native_application_abi::Reference,
    output: *mut bool) -> *mut c_void {
    sdk_finish(sdk_receiver(reference).map(|canvas| output.write(canvas.is_hardware_accelerated())))
}
// API: M:android.graphics.Canvas#setDrawFilter(android.graphics.DrawFilter)
unsafe extern "C" fn sdk_set_draw_filter(reference: *const native_application_abi::Reference,
    filter: *const native_application_abi::Reference) -> *mut c_void {
    sdk_finish((|| {
        let canvas = sdk_drawing_receiver(reference)?;
        let filter = filter.as_ref().map(|filter|
            crate::native_canvas::sdk_owner::filter_from_sdk(filter)).transpose()?;
        canvas.set_draw_filter(filter);
        Ok(())
    })())
}

impl crate::native_canvas::BaseCanvas for RecordingCanvas {
    #[cfg(native_framework_libcore)]
    fn retain_bitmap_inputs(&self, inputs: &[CanvasBitmap]) {
        if inputs.is_empty() { return; }
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        for input in inputs {
            if !fields.bitmap_inputs.iter().any(|bitmap| Arc::ptr_eq(bitmap, input)) {
                fields.bitmap_inputs.push(input.clone());
            }
        }
    }

    fn native_canvas(&self) -> *mut c_void { self.native_handle() }
    fn hardware_accelerated(&self) -> bool { true }
    fn canvas_density(&self) -> i32 { 0 }
    fn canvas_screen_density(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).screen_density
    }
    fn on_hardware_feature_in_software(&self) -> Result<bool, CallbackFailure> {
        // Never consumed by a HW-guarded BaseCanvas software-only check.
        Ok(!self.allow_hardware_features_in_software.load(std::sync::atomic::Ordering::Relaxed))
    }
    fn cannot_draw_bitmap(&self, bitmap:&CanvasBitmap) -> Result<(),CallbackFailure> {
        crate::native_canvas::validate_bitmap_pixels(bitmap)?;
        let bytes = bitmap.byte_count()?;
        if bytes > pool()?.max_bitmap_size {
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &format!("Canvas: trying to draw too large({bytes}bytes) bitmap.").to_utf16_vec())));
        }
        Ok(())
    }
}

/// Reads RecordingCanvas's same class initializer/pool and original field.
/// # Safety
/// `output` is writable for one i32. An initialization failure does not write it.
// API: F:android.graphics.RecordingCanvas#MAX_BITMAP_SIZE
#[no_mangle]
pub unsafe extern "C" fn native_recording_canvas_sdk_max_bitmap_size(output: *mut i32)
    -> *mut c_void {
    match RecordingCanvas::max_bitmap_size() {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
extern "C" {
    fn native_recording_canvas_create(node: *mut c_void, width: i32, height: i32) -> *mut c_void;
    fn native_recording_canvas_reset(canvas: *mut c_void, node: *mut c_void, width: i32, height: i32);
    fn native_recording_canvas_release(canvas: *mut c_void) -> *mut c_void;
    fn native_recording_canvas_finish(canvas: *mut c_void, node: *mut c_void,
        bitmaps: *const *mut c_void, count: usize) -> *mut c_void;
    fn native_recording_canvas_save(canvas: *mut c_void, flags: i32) -> i32;
    fn native_recording_canvas_restore(canvas: *mut c_void) -> bool;
    fn native_recording_canvas_get_clip_bounds(canvas: *mut c_void, output: *mut i32) -> bool;
    fn native_recording_canvas_restore_to_count(canvas: *mut c_void, count: i32);
    fn native_recording_canvas_translate(canvas: *mut c_void, dx: f32, dy: f32);
    fn native_recording_canvas_scale(canvas: *mut c_void, sx: f32, sy: f32);
    fn native_recording_canvas_clip_rect(canvas: *mut c_void, left: f32, top: f32, right: f32, bottom: f32) -> bool;
    fn native_recording_canvas_quick_reject(canvas: *mut c_void, left: f32, top: f32, right: f32, bottom: f32) -> bool;
    fn native_recording_canvas_draw_color(canvas: *mut c_void, color: u32);
    fn native_recording_canvas_draw_rect(canvas: *mut c_void, left: f32, top: f32, right: f32, bottom: f32, paint: *const c_void);
    fn native_recording_canvas_draw_bitmap_rect(canvas: *mut c_void, bitmap_peer: *mut c_void,
        src_left: f32, src_top: f32, src_right: f32, src_bottom: f32,
        dst_left: f32, dst_top: f32, dst_right: f32, dst_bottom: f32,
        screen_density: i32, bitmap_density: i32);
    fn native_recording_canvas_draw_text(canvas: *mut c_void, text: *const u16, length: usize,
        x: f32, y: f32, bidi_flags: i32, paint: *const c_void);
    fn native_recording_canvas_enable_z(canvas: *mut c_void, enabled: bool);
    fn native_recording_canvas_draw_render_node(canvas: *mut c_void, node: *mut c_void);
    // ABI-INTEROP: android_view_DisplayListCanvas_getMaxTextureSize
    fn native_graphics_canvas_max_texture_size()->i32;
    // ABI-INTEROP: android_view_DisplayListCanvas_drawWebViewFunctor
    fn native_graphics_canvas_draw_webview_functor(canvas:*mut c_void,functor:i32);
    // ABI-INTEROP: android_view_DisplayListCanvas_drawTextureLayer
    fn native_graphics_canvas_draw_texture_layer(canvas:*mut c_void,layer:*mut c_void);
    // ABI-INTEROP: android_view_DisplayListCanvas_drawCircleProps
    fn native_graphics_canvas_draw_circle_properties(canvas:*mut c_void,x:*mut c_void,y:*mut c_void,radius:*mut c_void,paint:*mut c_void);
    // ABI-INTEROP: android_view_DisplayListCanvas_drawRoundRectProps
    fn native_graphics_canvas_draw_round_rect_properties(canvas:*mut c_void,left:*mut c_void,top:*mut c_void,right:*mut c_void,
        bottom:*mut c_void,x:*mut c_void,y:*mut c_void,paint:*mut c_void);
    // ABI-INTEROP: android_view_DisplayListCanvas_drawRippleProps
    fn native_graphics_canvas_draw_ripple_properties(canvas:*mut c_void,x:*mut c_void,y:*mut c_void,radius:*mut c_void,
        paint:*mut c_void,progress:*mut c_void,phase:*mut c_void,color:u32,shader:*mut c_void);
}

static SDK_CANVAS_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

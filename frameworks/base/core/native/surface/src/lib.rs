// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original android.view.Surface native-window value and its own HwuiContext.
//! Recording uses the shared RenderNode/HardwareRenderer and mature libgui Surface;
//! this class does not duplicate their rendering or native-window authorities.

#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;
#[cfg(native_framework_libcore)]
use crate::native_system;
#[cfg(not(native_framework_libcore))]
use native_system_sdk as native_system;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_core_libart::native_close_guard as guard;
use native_handler_runtime::CallbackFailure;
use crate::native_graphics_matrix_client::Matrix;
use native_monitor_client::Monitor;
use crate::native_hardware_renderer::{HardwareRenderer, RendererSurface};
use crate::native_render_node::{canvas::DrawingCanvas, RecordingCanvasReference, RenderNode};
use std::{ffi::c_void, ptr::NonNull, sync::{Arc, Mutex, Weak}};
mod software;
pub use software::SurfaceCanvasReference;

/// Original Surface rotation constants (system/window.h).
pub const ROTATION_0: i32 = 0;
/// Original ninety-degree Surface rotation.
pub const ROTATION_90: i32 = 1;
/// Original one-hundred-eighty-degree Surface rotation.
pub const ROTATION_180: i32 = 2;
/// Original two-hundred-seventy-degree Surface rotation.
pub const ROTATION_270: i32 = 3;
/// Original frozen buffer scaling mode.
pub const SCALING_MODE_FREEZE: i32 = 0;
/// Original scale-to-window buffer mode.
pub const SCALING_MODE_SCALE_TO_WINDOW: i32 = 1;
/// Original scale-and-crop buffer mode.
pub const SCALING_MODE_SCALE_CROP: i32 = 2;
/// Original no-scale crop buffer mode.
pub const SCALING_MODE_NO_SCALE_CROP: i32 = 3;
/// Original unrestricted frame-rate compatibility.
pub const FRAME_RATE_COMPATIBILITY_DEFAULT: i32 = 0;
/// Original fixed-source frame-rate compatibility.
pub const FRAME_RATE_COMPATIBILITY_FIXED_SOURCE: i32 = 1;
/// Original platform exact frame-rate compatibility.
pub const FRAME_RATE_COMPATIBILITY_EXACT: i32 = 100;
/// Original platform no-vote frame-rate compatibility.
pub const FRAME_RATE_COMPATIBILITY_NO_VOTE: i32 = 101;
/// Original platform minimum frame-rate compatibility.
pub const FRAME_RATE_COMPATIBILITY_MIN: i32 = 102;
/// Original seamless-only frame-rate strategy.
pub const CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS: i32 = 0;
/// Original unrestricted frame-rate-switch strategy.
pub const CHANGE_FRAME_RATE_ALWAYS: i32 = 1;

/// Original BLASTBufferQueue parameter; only that actual allocating owner
/// supplies its mNativeObject with one same native borrow through the callback.
pub trait SurfaceBlastQueue {
    /// # Safety
    /// Queue/native source survives return; pointer is not saved or consumed.
    unsafe fn with_native_queue(&self,callback:&mut dyn FnMut(*mut c_void));
}

struct NativeWindow(NonNull<c_void>);
// Original mLockedObject is cleared/released only by unlock's finally, not
// Surface.release/finalize. Dropping a field must not synthesize a post/release.
struct LockedWindow {
    native: NonNull<c_void>,
    drawing_thread: std::thread::ThreadId,
    drawing_sequence: u64,
}
unsafe impl Send for LockedWindow {}
// The original ANativeWindow strong reference is transferable; Surface's mLock orders access.
unsafe impl Send for NativeWindow {}
/// Original ANativeWindow_fromSurface result: one same native-window strong.
/// This local transfer is not another Surface or its CloseGuard/generation state.
pub struct NativeWindowLease(NonNull<c_void>);
impl NativeWindowLease {
    /// Borrows this Surface's same native allocation; the pointer does not transfer ownership.
    pub fn as_raw(&self) -> *mut c_void { self.0.as_ptr() }
}
impl Drop for NativeWindowLease {
    fn drop(&mut self) { unsafe { ANativeWindow_release(self.0.as_ptr()); } }
}
struct State { native: Option<NativeWindow>, generation: i32, name: Option<Arc<Vec<u16>>> }
/// One Surface object and its original mLock/nativeObject/generation/CloseGuard fields.
pub struct Surface {
    close_guard: guard::CloseGuard,
    monitor: Monitor,
    state: Mutex<State>,
    // Original mCompatibleMatrix, independent of the native-object mLock.
    compatible_matrix: Mutex<Option<Matrix>>,
    // The original per-Surface HwuiContext. HardwareRenderer retains only the
    // native window, never this enclosing Surface (which would form a cycle).
    hwui: Mutex<Option<Arc<HwuiContext>>>,
    canvas: Arc<crate::native_canvas::Canvas>,
    locked: Mutex<Option<LockedWindow>>,
    next_canvas_sequence: std::sync::atomic::AtomicU64,
    self_weak: Weak<Surface>,
    single_buffered: std::sync::atomic::AtomicBool,
    shared_buffer_mode: std::sync::atomic::AtomicBool,
    auto_refresh: std::sync::atomic::AtomicBool,
}
struct HwuiContext {
    render_node: RenderNode,
    renderer: HardwareRenderer,
    canvas: Mutex<Option<RecordingCanvasReference>>,
    wide_color: bool,
}

pub(crate) struct SurfaceRecording {
    context: Weak<HwuiContext>,
    canvas: RecordingCanvasReference,
}

impl HwuiContext {
    unsafe fn new(surface: &Surface, wide_color: bool) -> Result<Arc<Self>, CallbackFailure> {
        let render_node = RenderNode::create(Some(&"HwuiCanvas".to_utf16_vec()), None)?;
        render_node.set_clip_to_bounds(false);
        render_node.set_force_dark_allowed(false);
        let renderer = HardwareRenderer::new()?;
        renderer.set_content_root(Some(&render_node))?;
        renderer.set_surface_with_discard(Some(surface), true)?;
        renderer.set_color_mode(i32::from(wide_color));
        renderer.set_light_source_alpha(0.0, 0.0)?;
        renderer.set_light_source_geometry(0.0, 0.0, 0.0, 0.0)?;
        Ok(Arc::new(Self { render_node, renderer, canvas: Mutex::new(None), wide_color }))
    }
    unsafe fn lock_canvas(&self, width: i32, height: i32) -> Result<RecordingCanvasReference, CallbackFailure> {
        if self.canvas.lock().unwrap().is_some() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Surface was already locked!".to_utf16_vec())));
        }
        let canvas = self.render_node.begin_recording(width, height)?;
        let old = self.canvas.lock().unwrap().replace(canvas.clone());
        drop(old);
        Ok(canvas)
    }
    unsafe fn unlock_and_post(&self, canvas: Option<&DrawingCanvas<'_>>) -> Result<(), CallbackFailure> {
        let current = self.canvas.lock().unwrap().clone();
        let same = match (canvas, current.as_ref()) {
            (Some(DrawingCanvas::Recording(canvas)), Some(current)) => std::ptr::eq(*canvas, &**current),
            (None, None) => true,
            _ => false,
        };
        if !same {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"canvas object must be the same instance that was previously returned by lockCanvas"
                    .to_utf16_vec())));
        }
        self.render_node.end_recording()?;
        let retired = self.canvas.lock().unwrap().take();
        drop(retired);
        // createRenderRequest reads/resets the original animation timestamp first;
        // System.nanoTime is evaluated afterwards by the chained setVsyncTime.
        let request = self.renderer.create_render_request();
        request.set_vsync_time(native_system_time::nano_time()).sync_and_draw()?;
        Ok(())
    }
    unsafe fn update_surface(&self, surface: &Surface) -> Result<(), CallbackFailure> {
        self.renderer.set_surface_with_discard(Some(surface), true)
    }
    unsafe fn destroy(&self) -> Result<(), CallbackFailure> { self.renderer.destroy() }
}
impl RendererSurface for Surface {
    fn is_valid(&self) -> bool { Surface::is_valid(self) }
    fn with_native_window(&self, handoff: &mut dyn FnMut(*mut c_void)) {
        let window = self.native_window();
        handoff(window.as_ref().map_or(std::ptr::null_mut(), NativeWindowLease::as_raw));
        // The same ANativeWindow strong survives the complete RenderProxy handoff.
        drop(window);
    }
}
impl Surface {
    /// Same Surface mLock and mature Surface::isValid query.
    pub fn is_valid(&self) -> bool {
        let _surface = self.monitor.enter();
        let native = self.state.lock().unwrap().native.as_ref().map(|value| value.0);
        let Some(native) = native else { return false; };
        unsafe { native_surface_is_valid(native.as_ptr()) }
    }
    /// Promotes the same native object for the original renderer language boundary.
    pub fn native_window(&self) -> Option<NativeWindowLease> {
        let _surface = self.monitor.enter();
        let native = self.state.lock().unwrap().native.as_ref().map(|value| value.0)?;
        unsafe { ANativeWindow_acquire(native.as_ptr()); }
        Some(NativeWindowLease(native))
    }
    /// Original new Surface(): one unopened CloseGuard, empty native object and generation zero.
    pub fn new() -> Arc<Self> {
        Arc::new_cyclic(|source| {
            let close_guard = guard::CloseGuard::get();
            let monitor = Monitor::new();
            // Original nInitRaster(0) creates a nonnull peer using ordinary new.
            // The original eager CompatibleCanvas is never deferred until lock.
            let canvas = crate::native_canvas::Canvas::new_with_subclass(Arc::new(
                software::CompatibleCanvas { surface: source.clone(), original_matrix: Mutex::new(None) }))
                .unwrap_or_else(|_| panic!("original HWUI empty raster constructor returned null"));
            Self { close_guard, monitor, state: Mutex::new(State { native: None, generation: 0, name:None }),
                compatible_matrix: Mutex::new(None), hwui: Mutex::new(None),
                canvas, locked: Mutex::new(None),
                next_canvas_sequence: std::sync::atomic::AtomicU64::new(0), self_weak: source.clone(),
                single_buffered:std::sync::atomic::AtomicBool::new(false),
                shared_buffer_mode:std::sync::atomic::AtomicBool::new(false),
                auto_refresh:std::sync::atomic::AtomicBool::new(false) }
        })
    }
    /// Original Surface.setCompatibilityTranslator used by the actual Root.
    /// A null argument does not clear an earlier matrix. A non-null argument
    /// allocates and publishes a fresh Matrix before scaling that same object.
    /// This does not retain the Translator or alter native-window ownership.
    pub fn set_compatibility_translator(
        &self, translator: Option<&crate::native_compatibility_info_translator::Translator>) {
        if let Some(translator) = translator {
            let scale = translator.application_scale();
            let old = {
                let mut matrix = self.compatible_matrix.lock().unwrap();
                matrix.replace(Matrix::new())
            };
            drop(old);
            self.compatible_matrix.lock().unwrap().as_mut()
                .expect("Surface compatible Matrix just published").set_scale(scale, scale);
        }
    }
    /// Original Surface(long) construction, BEFORE the native caller acquires its strong.
    /// # Safety
    /// The caller holds the actual ANativeWindow's native strong through this call. On success
    /// it must acquire the existing ANativeWindow strong before exposing/dropping this value;
    /// on failure this value never owns a native strong and the caller must not acquire one.
    pub unsafe fn from_native_window_before_acquire(window: NonNull<c_void>)
        -> Result<Arc<Self>, CallbackFailure> {
        let surface = Self::new();
        {
            let _surface = surface.monitor.enter();
            surface.set_native(Some(NativeWindow(window)), None)?;
        }
        Ok(surface)
    }
    // Original setNativeObjectLocked: CloseGuard transition precedes pointer/generation writes.
    // Caller holds mLock; no mutable storage guard spans the original CloseGuard owner.
    fn set_native(&self, native: Option<NativeWindow>, adopted: Option<&mut bool>)
        -> Result<(), CallbackFailure> {
        let old = self.state.lock().unwrap().native.as_ref().map(|window| window.0);
        let new = native.as_ref().map(|window| window.0);
        if old == new { return Ok(()); }
        if old.is_none() && new.is_some() {
            if let Err(code) = self.close_guard.open_literal(
                guard::Closer::SurfaceRelease, None,
            ) {
                // NativeCapture.cpp: a valid out-pointer fails ONLY with -ENOMEM. Other
                // completions retain their actual Native diagnostic, never an inferred OOME.
                return Err(if code == -12 { native_throwable_sdk::out_of_memory_failure() }
                    else { CallbackFailure::new(std::io::Error::from_raw_os_error(-code)) });
            }
        } else if old.is_some() && new.is_none() {
            self.close_guard.close();
        }
        let mut state = self.state.lock().unwrap();
        state.native = native;
        state.generation = state.generation.wrapping_add(1);
        // Record ownership at the actual field commit, BEFORE updateSurface.
        // That call can throw with the new nativeObject/generation still published.
        if let Some(adopted) = adopted { *adopted = true; }
        drop(state);
        let hwui = self.hwui.lock().unwrap().clone();
        if let Some(hwui) = hwui { unsafe { hwui.update_surface(self)?; } }
        Ok(())
    }
    /// Original transferFrom, including its nullable argument and original IAE before locks.
    /// Take/clear source under its mLock, then lock the destination. No paired lock/new strong.
    pub fn transfer_from(&self, other: Option<&Surface>) -> Result<(), CallbackFailure> {
        let other = other.ok_or_else(|| native_throwable_sdk::illegal_argument_message(
            Some(&"other must not be null".to_utf16_vec())))?;
        if std::ptr::eq(self, other) { return Ok(()); }
        let native = {
            let _source = other.monitor.enter();
            let native = other.state.lock().unwrap().native.as_ref().map(|window| NativeWindow(window.0));
            // Same source setNativeObjectLocked(0), including CloseGuard,
            // generation and its existing HwuiContext callback under source mLock.
            // If it throws, the original destination branch is not entered.
            other.set_native(None, None)?;
            native
        };
        let _destination = self.monitor.enter();
        self.release_native();
        self.set_native(native, None)
    }
    /// Original Surface.copyFrom(SurfaceControl), including the distinct IAE
    /// and native-zero NPE before nativeGetFromSurfaceControl. Identical IGBP
    /// preserves the actual Surface pointer and generation.
    pub fn copy_from_surface_control(&self,
        other: Option<&crate::native_surface_control_client::SurfaceControl>) -> Result<(), CallbackFailure> {
        let other = other.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"other must not be null".to_utf16_vec())))?;
        let control = other.native_lease().ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
            &"null SurfaceControl native object. Are you using a released SurfaceControl?"
                .to_utf16_vec())))?;
        let old = self.native_window();
        let pointer = unsafe { native_surface_get_from_surface_control(
            old.as_ref().map_or(std::ptr::null_mut(), NativeWindowLease::as_raw),
            control.borrowed_native_handle()) };
        let _surface = self.monitor.enter();
        let current = self.state.lock().unwrap().native.as_ref().map_or(
            std::ptr::null_mut(), |native| native.0.as_ptr());
        if current == pointer { return Ok(()); }
        self.release_native();
        let mut adopted = false;
        let result = self.set_native(NonNull::new(pointer).map(NativeWindow), Some(&mut adopted));
        if result.is_err() && !adopted && !pointer.is_null() {
            // An opening CloseGuard failure has not adopted the returned native
            // strong into this field. Its temporary owner still must release it.
            unsafe { ANativeWindow_release(pointer); }
        }
        result
    }
    // Keep nativeObject visible through nativeRelease, without a field guard spanning libgui.
    // The original logical mLock remains held by the caller.
    fn release_native(&self) {
        let native = self.state.lock().unwrap().native.as_ref().map(|window| window.0);
        if let Some(native) = native { unsafe { ANativeWindow_release(native.as_ptr()); } }
    }
    /// Original release for this native-window-only Surface; repeated release is harmless.
    pub fn release(&self) -> Result<(), CallbackFailure> {
        let _surface = self.monitor.enter();
        self.destroy_hwui_locked()?;
        self.release_native();
        // This transition only closes the existing guard, never opens/captures/throws.
        self.set_native(None, None).expect("Surface native-to-zero CloseGuard.close");
        Ok(())
    }
    /// Original getGenerationId under the same Surface mLock.
    pub fn generation_id(&self) -> i32 {
        let _surface = self.monitor.enter();
        self.state.lock().unwrap().generation
    }
    /// Original Surface(SurfaceControl) reuses copyFrom; no fabricated name.
    pub fn from_surface_control(other:Option<&crate::native_surface_control_client::SurfaceControl>)
        -> Result<Arc<Self>,CallbackFailure> {
        let surface=Self::new();
        surface.copy_from_surface_control(other)?;
        Ok(surface)
    }
    /// Original Surface(SurfaceTexture): single-buffer field first, same mLock,
    /// actual toString, producer lookup and owned native Surface commit. The
    /// Surface does not retain the SurfaceTexture object after constructor.
    /// # Safety
    /// Same original ST fields are serialized through its producer handoff.
    pub unsafe fn from_surface_texture(texture:Option<&crate::native_surface_texture::SurfaceTexture>)
        -> Result<Arc<Self>,CallbackFailure> {
        let surface=Self::new();
        let texture=texture.ok_or_else(||argument("surfaceTexture must not be null"))?;
        surface.single_buffered.store(texture.is_single_buffered(),std::sync::atomic::Ordering::Relaxed);
        let _monitor=surface.monitor.enter();
        let name=texture.object_to_string_utf16()?;
        surface.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).name=Some(Arc::new(name));
        let mut status=0;
        let pointer=texture.with_producer(|producer|native_surface_create_from_producer(producer,&mut status));
        if status==1 { return Err(argument("SurfaceTexture has already been released")); }
        if status==2 { return Err(crate::native_surface_exception::out_of_resources(None)); }
        let mut adopted=false;
        let result=surface.set_native(NonNull::new(pointer).map(NativeWindow),Some(&mut adopted));
        if result.is_err() && !adopted && !pointer.is_null() { ANativeWindow_release(pointer); }
        result?;
        drop(_monitor);
        Ok(surface)
    }
    /// Original getNextFrameNumber holds mLock and checks nativeObject first.
    pub fn next_frame_number(&self)->Result<i64,CallbackFailure> {
        let _monitor=self.monitor.enter(); self.check_not_released()?;
        Ok(unsafe { native_surface_next_frame(self.raw_window()) })
    }
    /// Original consumer-running-behind invalid Surface IAE and ignored query
    /// status, without readiness checks or a queue-local substitute.
    pub fn is_consumer_running_behind(&self)->Result<bool,CallbackFailure> {
        let _monitor=self.monitor.enter(); self.check_not_released()?;
        let mut value=0;
        if !unsafe { native_surface_consumer_behind(self.raw_window(),&mut value) } {
            return Err(native_throwable_sdk::illegal_argument_message(None)); }
        Ok(value!=0)
    }
    /// Original Point(width,height) queries in order, from the same consumer.
    pub fn default_size(&self)->Result<[i32;2],CallbackFailure> {
        let _monitor=self.monitor.enter(); self.check_not_released()?;
        let native=self.raw_window();
        Ok(unsafe { [native_surface_get_width(native),native_surface_get_height(native)] })
    }
    /// Original removed unlockCanvas always throws, without consuming argument.
    pub fn unlock_canvas(&self,_canvas:Option<&DrawingCanvas<'_>>)->Result<(),CallbackFailure> {
        Err(native_throwable_sdk::unsupported_operation_message(None))
    }
    /// Original destroy native state then reentrant release under the same mLock.
    pub fn destroy(&self) -> Result<(), CallbackFailure> {
        let _monitor=self.monitor.enter();
        let native=self.raw_window();
        if !native.is_null() { unsafe { native_surface_destroy(native); } }
        self.release()
    }
    /// Original allocateBuffers after nativeObject check; no synthetic dequeues.
    pub fn allocate_buffers(&self)->Result<(),CallbackFailure> {
        let _monitor=self.monitor.enter(); self.check_not_released()?;
        unsafe { native_surface_allocate_buffers(self.raw_window()); }
        Ok(())
    }
    /// Original scaling-mode native status and original IAE message.
    pub fn set_scaling_mode(&self,mode:i32)->Result<(),CallbackFailure> {
        let _monitor=self.monitor.enter(); self.check_not_released()?;
        if unsafe { native_surface_set_scaling_mode(self.raw_window(),mode) }!=0 {
            return Err(argument(&format!("Invalid scaling mode: {mode}"))); }
        Ok(())
    }
    /// Original disconnect(-1,AllLocal), not queue release or per-process reset.
    pub fn force_scoped_disconnect(&self)->Result<(),CallbackFailure> {
        let _monitor=self.monitor.enter(); self.check_not_released()?;
        if unsafe { native_surface_scoped_disconnect(self.raw_window()) }!=0 {
            return Err(runtime("Failed to disconnect Surface instance (bad object?)")); }
        Ok(())
    }
    /// Original nullable ColorSpace default lookup precedes native buffer access.
    /// Mature Surface/GraphicBuffer carries ownership into its real queue.
    /// # Safety
    /// Same original Surface/buffer and serialized actual native queue operation.
    pub unsafe fn attach_and_queue_buffer(&self,buffer:Option<&crate::native_hardware_buffer::HardwareBuffer>,
        space:Option<&crate::native_color_space::HeaderColor>)->Result<(),CallbackFailure> {
        let _monitor=self.monitor.enter(); self.check_not_released()?;
        let default_space;
        let space=match space { Some(space)=>space,None=>{ default_space=crate::native_color_space::color_space_for_id(0)?; &default_space } };
        let id=space.id();
        let window=self.raw_window();
        let result=match buffer {
            Some(buffer)=>buffer.with_ahardware_buffer(|buffer|native_surface_attach_buffer(window,buffer,id))?,
            None=>native_surface_attach_buffer(window,std::ptr::null_mut(),id),
        };
        if result!=0 { return Err(runtime(&format!("Failed to attach and queue buffer to Surface (bad object?), native error: {result}"))); }
        Ok(())
    }
    /// Original unsynchronized simple field read, not inferred from producer type.
    pub fn is_single_buffered(&self)->bool { self.single_buffered.load(std::sync::atomic::Ordering::Relaxed) }
    /// Original shared-mode setter deliberately has no mLock/released precheck;
    /// Java field commits ONLY after the actual native operation succeeds.
    /// # Safety
    /// Original caller serializes nativeObject changes with this native call.
    pub unsafe fn set_shared_buffer_mode_enabled(&self,enabled:bool)->Result<(),CallbackFailure> {
        if self.shared_buffer_mode.load(std::sync::atomic::Ordering::Relaxed)!=enabled {
            if native_surface_shared_buffer_mode(self.raw_window(),enabled)!=0 {
                return Err(runtime("Failed to set shared buffer mode on Surface (bad object?)")); }
            self.shared_buffer_mode.store(enabled,std::sync::atomic::Ordering::Relaxed);
        }
        Ok(())
    }
    /// Original mode field, independent of the auto-refresh field.
    pub fn is_shared_buffer_mode_enabled(&self)->bool { self.shared_buffer_mode.load(std::sync::atomic::Ordering::Relaxed) }
    /// Original auto-refresh native operation then successful field commit.
    /// # Safety
    /// Original caller serializes nativeObject changes with this native call.
    pub unsafe fn set_auto_refresh_enabled(&self,enabled:bool)->Result<(),CallbackFailure> {
        if self.auto_refresh.load(std::sync::atomic::Ordering::Relaxed)!=enabled {
            if native_surface_auto_refresh(self.raw_window(),enabled)!=0 {
                return Err(runtime("Failed to set auto refresh on Surface (bad object?)")); }
            self.auto_refresh.store(enabled,std::sync::atomic::Ordering::Relaxed);
        }
        Ok(())
    }
    /// Original independently stored auto-refresh state.
    pub fn is_auto_refresh_enabled(&self)->bool { self.auto_refresh.load(std::sync::atomic::Ordering::Relaxed) }
    /// Original native validation, -EINVAL IAE, other nonzero RuntimeException.
    pub fn set_frame_rate(&self,rate:f32,compatibility:i32,strategy:i32)->Result<(),CallbackFailure> {
        let _monitor=self.monitor.enter(); self.check_not_released()?;
        let result=unsafe { native_surface_frame_rate(self.raw_window(),rate,compatibility,strategy) };
        if result==-22 { return Err(argument("Invalid argument to Surface.setFrameRate()")); }
        if result!=0 { return Err(runtime(&format!("Failed to set frame rate on Surface. Native error: {result}"))); }
        Ok(())
    }
    /// Original clearFrameRate has RuntimeException for every nonzero error.
    pub fn clear_frame_rate(&self)->Result<(),CallbackFailure> {
        let _monitor=self.monitor.enter(); self.check_not_released()?;
        let result=unsafe { native_surface_frame_rate(self.raw_window(),0.,0,0) };
        if result!=0 { return Err(runtime(&format!("Failed to clear the frame rate on Surface. Native error: {result}"))); }
        Ok(())
    }
    /// Original describeContents has no file-descriptor flag.
    pub fn describe_contents(&self)->i32 { 0 }
    /// Original two-argument overload supplies the seamless-only strategy,
    /// then enters the exact same three-argument monitor/check/native path.
    pub fn set_frame_rate_with_compatibility(&self, rate: f32, compatibility: i32)
        -> Result<(), CallbackFailure> {
        self.set_frame_rate(rate, compatibility, CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS)
    }
    /// Original createFrom(SurfaceControl) always creates via createSurface,
    /// rather than getSurface/IGBP equality, before taking this Surface mLock.
    pub fn create_from_surface_control(&self,other:Option<&crate::native_surface_control_client::SurfaceControl>)
        -> Result<(),CallbackFailure> {
        let other=other.ok_or_else(||argument("other must not be null"))?;
        let control=other.native_lease().ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"null SurfaceControl native object. Are you using a released SurfaceControl?".to_utf16_vec())))?;
        let pointer=unsafe { native_surface_create_from_surface_control(control.borrowed_native_handle()) };
        let _monitor=self.monitor.enter();
        self.release_native();
        self.adopt_returned(pointer)
    }
    /// Original BLAST copy's native-zero check before producer lookup. This
    /// preserves same-IGBP pointer/generation, not displayId or queue identity.
    /// # Safety
    /// Same original queue/Surface fields are serialized by their real caller.
    pub unsafe fn copy_from_blast_queue(&self,queue:Option<&dyn SurfaceBlastQueue>)
        -> Result<(),CallbackFailure> {
        let queue=queue.ok_or_else(||argument("queue must not be null"))?;
        let old=self.native_window();
        let mut result=None;
        queue.with_native_queue(&mut |queue| {
            result=Some(if queue.is_null() { Err(native_throwable_sdk::null_pointer_message(Some(
                &"Null BLASTBufferQueue native object".to_utf16_vec()))) }
            else { Ok(native_surface_get_from_blast(old.as_ref().map_or(std::ptr::null_mut(),NativeWindowLease::as_raw),queue)) });
        });
        let pointer=result.expect("same original queue invokes once")?;
        let _monitor=self.monitor.enter();
        if pointer==self.raw_window() { return Ok(()); }
        self.release_native();
        self.adopt_returned(pointer)
    }
    fn adopt_returned(&self,pointer:*mut c_void)->Result<(),CallbackFailure> {
        let mut adopted=false;
        let result=self.set_native(NonNull::new(pointer).map(NativeWindow),Some(&mut adopted));
        if result.is_err() && !adopted && !pointer.is_null() { unsafe { ANativeWindow_release(pointer); } }
        result
    }
    /// Original readFromParcel name→single flag→native shim→same field commit.
    /// Native read itself handles the old native strong; no duplicate release.
    pub fn read_from_parcel(&self,source:Option<&binder::binder_impl::BorrowedParcel<'_>>)
        -> Result<(),CallbackFailure> {
        use binder::unstable_api::AsNative;
        let source=source.ok_or_else(||argument("source must not be null"))?;
        let _monitor=self.monitor.enter();
        let name=native_binder_death::proxy::read_string16_original(source)?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).name=name.map(Arc::new);
        let single=native_binder_death::proxy::read_int(source)!=0;
        self.single_buffered.store(single,std::sync::atomic::Ordering::Relaxed);
        let pointer=unsafe { native_surface_read_parcel(self.raw_window(),source.as_native().cast()) };
        self.adopt_returned(pointer)
    }
    /// Original Parcelable.Creator creates the actual Surface before read,
    /// catches Exception only, logs the SAME Throwable, and returns legal null.
    /// Error/ThreadDeath/opaque Native failures and logging failures escape.
    pub fn create_from_parcel(source: Option<&binder::binder_impl::BorrowedParcel<'_>>)
        -> Result<Option<Arc<Self>>, CallbackFailure> {
        let surface = Self::new();
        match surface.read_from_parcel(source) {
            Ok(()) => Ok(Some(surface)),
            Err(failure) => {
                if !native_throwable_sdk::is_exception(&failure) {
                    return Err(failure);
                }
                let readout = native_throwable_sdk::borrowed_readout(&failure)
                    .expect("positive original Exception producer readout");
                unsafe {
                    crate::native_log_output::write_exception_utf16(0, 6,
                        &[83, 117, 114, 102, 97, 99, 101],
                        &"Exception creating surface from parcel".to_utf16_vec(),
                        readout).map_err(native_throwable_sdk::callback_failure_from_print_completion)?;
                }
                // No rollback of prefix name/single/native writes. This
                // unpublished object retains its own ordinary finalizer.
                Ok(None)
            }
        }
    }
    /// Original write name→single→native shim under mLock, then successful-only
    /// RETURN_VALUE release outside the lock. Original native shim status is
    /// intentionally ignored, as in nativeWriteToParcel; prefix writers throw.
    pub fn write_to_parcel(&self,destination:Option<&mut binder::binder_impl::BorrowedParcel<'_>>,flags:i32)
        -> Result<(),CallbackFailure> {
        use binder::unstable_api::AsNative;
        let destination=destination.ok_or_else(||argument("dest must not be null"))?;
        {
            let _monitor=self.monitor.enter();
            let name=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).name.clone();
            native_binder_death::proxy::write_string16(destination,name.as_ref().map(|name|name.as_slice()))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_death::proxy::write_int(destination,i32::from(self.is_single_buffered()))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            unsafe { native_surface_write_parcel(self.raw_window(),destination.as_native_mut().cast()); }
        }
        if flags&1!=0 { self.release()?; }
        Ok(())
    }
    /// Original Surface Object.toString under mLock, using this complete
    /// allocating object's identity rather than its ANativeWindow pointer.
    pub fn object_to_string_utf16(&self)->Result<Vec<u16>,CallbackFailure> {
        let _monitor=self.monitor.enter();
        let state=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let name=state.name.as_ref().map(|name|name.as_slice()).unwrap_or(&[110,117,108,108]);
        let mut result=Vec::new();
        result.try_reserve_exact(name.len().saturating_add(28)).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        result.extend("Surface(name=".encode_utf16()); result.extend_from_slice(name); result.extend(")/@0x".encode_utf16());
        let mut value=self as *const Self as usize as u32;
        let mut digits=[0;8]; let mut index=8;
        loop { index-=1; digits[index]=u16::from(b"0123456789abcdef"[(value&15) as usize]);
            value>>=4; if value==0 { break; } }
        result.extend_from_slice(&digits[index..]);
        Ok(result)
    }
    /// Original rotation symbolic names, unknown values use decimal spelling.
    pub fn rotation_to_string(rotation:i32)->String {
        match rotation { 0=>"ROTATION_0".into(),1=>"ROTATION_90".into(),2=>"ROTATION_180".into(),
            3=>"ROTATION_270".into(),_=>rotation.to_string() }
    }
    fn raw_window(&self)->*mut c_void {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).native.as_ref()
            .map_or(std::ptr::null_mut(),|native|native.0.as_ptr())
    }
    fn check_not_released(&self) -> Result<(), CallbackFailure> {
        if self.state.lock().unwrap().native.is_none() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Surface has already been released.".to_utf16_vec())));
        }
        Ok(())
    }
    /// Original lockHardwareCanvas and wide-color overload on this same Surface.
    /// Wide-color replaces a non-wide context; a later non-wide request keeps it.
    /// The result identifies this recording and its exact renderer context.
    pub(crate) fn lock_hardware_canvas(&self, wide_color: bool)
        -> Result<SurfaceRecording, CallbackFailure> {
        let _surface = self.monitor.enter();
        self.check_not_released()?;
        let existing = self.hwui.lock().unwrap().clone();
        if let Some(existing) = existing.as_ref() {
            if wide_color && !existing.wide_color {
                unsafe { existing.destroy()?; }
                let retired = self.hwui.lock().unwrap().take();
                drop(retired);
            }
        }
        drop(existing);
        let captured = self.hwui.lock().unwrap().clone();
        let hwui = match captured {
            Some(hwui) => hwui,
            None => {
                let hwui = unsafe { HwuiContext::new(self, wide_color)? };
                let retired = self.hwui.lock().unwrap().replace(hwui.clone());
                drop(retired);
                hwui
            }
        };
        let native = self.state.lock().unwrap().native.as_ref().unwrap().0;
        let width = unsafe { native_surface_get_width(native.as_ptr()) };
        let height = unsafe { native_surface_get_height(native.as_ptr()) };
        let canvas = unsafe { hwui.lock_canvas(width, height)? };
        Ok(SurfaceRecording { context: Arc::downgrade(&hwui), canvas })
    }

    fn with_hardware_recording<T>(&self, recording: &SurfaceRecording,
        operation: impl FnOnce(&HwuiContext, &RecordingCanvasReference) -> Result<T, CallbackFailure>,
    ) -> Result<T, CallbackFailure> {
        let _surface = self.monitor.enter();
        self.check_not_released()?;
        let context = self.hwui.lock().unwrap().clone();
        let context = context.filter(|context| {
            std::ptr::eq(Arc::as_ptr(context), recording.context.as_ptr())
                && context.canvas.lock().unwrap().as_ref()
                    .is_some_and(|active| active.same_recording(&recording.canvas))
        }).ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"canvas object must be the same instance that was previously returned by lockCanvas"
                .to_utf16_vec(),
        )))?;
        recording.canvas.check_drawing_owner()?;
        operation(&context, &recording.canvas)
    }

    /// Draws the actual Bitmap while this recording is still active on its Surface.
    pub(crate) fn draw_hardware_bitmap(&self, recording: &SurfaceRecording,
        bitmap: &crate::native_canvas::CanvasBitmap, destination: &crate::native_rect::Rect,
    ) -> Result<(), CallbackFailure> {
        self.with_hardware_recording(recording, |_, canvas| unsafe {
            canvas.draw_bitmap_rect_no_paint(Some(bitmap), None, Some(destination))
        })
    }

    /// Original hardware-Canvas branch of unlockCanvasAndPost, including the
    /// same object-identity check and clear-before-render-request ordering.
    pub(crate) fn unlock_hardware_canvas_and_post(&self, recording: &SurfaceRecording)
        -> Result<(), CallbackFailure> {
        self.with_hardware_recording(recording, |context, canvas| unsafe {
            context.unlock_and_post(Some(&DrawingCanvas::Recording(canvas)))
        })
    }

    /// Original hwuiDestroy is independent of Surface.release and its native object.
    pub(crate) fn hwui_destroy(&self) -> Result<(), CallbackFailure> {
        let _surface = self.monitor.enter();
        self.destroy_hwui_locked()
    }

    fn destroy_hwui_locked(&self) -> Result<(), CallbackFailure> {
        let hwui = self.hwui.lock().unwrap().clone();
        if let Some(hwui) = hwui {
            unsafe { hwui.destroy()?; }
            let retired = self.hwui.lock().unwrap().take();
            drop(retired);
        }
        Ok(())
    }
    /// Original finalize: warn first; reporter failure skips explicit release.
    /// The captured original failure/code remains owned through disposal.
    pub fn finalize(&self) -> Result<(), CallbackFailure> {
        let failure = self.close_guard.warn_if_open().err()
            .map_or_else(guard::Failure::success, guard::ReportFailure::into_abi);
        if !failure.payload.is_null() {
            return Err(reporter_failure(failure));
        }
        self.release()
    }
}
extern "C" {
    fn native_surface_is_valid(window: *mut c_void) -> bool;
    fn native_surface_get_from_surface_control(window: *mut c_void, control: *mut c_void) -> *mut c_void;
    fn native_surface_get_width(window: *mut c_void) -> i32;
    fn native_surface_get_height(window: *mut c_void) -> i32;
    // ABI-INTEROP: nativeCreateFromSurfaceTexture
    fn native_surface_create_from_producer(producer:*mut c_void,status:*mut i32)->*mut c_void;
    // ABI-INTEROP: nativeGetNextFrameNumber
    fn native_surface_next_frame(window:*mut c_void)->i64;
    // ABI-INTEROP: nativeIsConsumerRunningBehind
    fn native_surface_consumer_behind(window:*mut c_void,value:*mut i32)->bool;
    // ABI-INTEROP: nativeDestroy
    fn native_surface_destroy(window:*mut c_void);
    // ABI-INTEROP: nativeAllocateBuffers
    fn native_surface_allocate_buffers(window:*mut c_void);
    // ABI-INTEROP: nativeSetScalingMode
    fn native_surface_set_scaling_mode(window:*mut c_void,mode:i32)->i32;
    // ABI-INTEROP: nativeForceScopedDisconnect
    fn native_surface_scoped_disconnect(window:*mut c_void)->i32;
    // ABI-INTEROP: nativeAttachAndQueueBufferWithColorSpace
    fn native_surface_attach_buffer(window:*mut c_void,buffer:*mut c_void,color_space:i32)->i32;
    // ABI-INTEROP: nativeSetSharedBufferModeEnabled
    fn native_surface_shared_buffer_mode(window:*mut c_void,enabled:bool)->i32;
    // ABI-INTEROP: nativeSetAutoRefreshEnabled
    fn native_surface_auto_refresh(window:*mut c_void,enabled:bool)->i32;
    // ABI-INTEROP: nativeSetFrameRate
    fn native_surface_frame_rate(window:*mut c_void,rate:f32,compatibility:i32,strategy:i32)->i32;
    // ABI-INTEROP: nativeCreateFromSurfaceControl
    fn native_surface_create_from_surface_control(control:*mut c_void)->*mut c_void;
    // ABI-INTEROP: nativeGetFromBlastBufferQueue
    fn native_surface_get_from_blast(window:*mut c_void,queue:*mut c_void)->*mut c_void;
    // ABI-INTEROP: nativeReadFromParcel
    fn native_surface_read_parcel(window:*mut c_void,source:*const c_void)->*mut c_void;
    // ABI-INTEROP: nativeWriteToParcel
    fn native_surface_write_parcel(window:*mut c_void,destination:*mut c_void);
}
fn argument(message:&str)->CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
}
fn runtime(message:&str)->CallbackFailure {
    native_throwable_sdk::runtime_exception_message(Some(&message.to_utf16_vec()))
}
impl Drop for Surface {
    fn drop(&mut self) {
        let finalized = self.finalize();
        // Limited Native lifetime difference: Java warn/hwuiDestroy failure
        // skipped nativeRelease even when this finalizer could never be retried.
        // At this LAST Surface owner only, retire that remaining owned strong.
        // Explicit release/finalize retain their original failure prefix/fields.
        // A successful nativeRelease always reaches close-only set_native(None),
        // so a remaining Some still owns exactly the unreleased reference.
        let remaining = self.state.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner)
            .native.take();
        if let Some(window) = remaining {
            // No state/Surface/alias lock spans libgui. LockedWindow's separate
            // mLockedObject obligation is untouched: no fake post or unlock.
            // A distinct BLAST error remains with its existing pending owner;
            // this catch neither drains/replaces it nor loses the local primary.
            unsafe { ANativeWindow_release(window.0.as_ptr()); }
        }
        if let Err(failure) = finalized {
            // Original Daemons finalizer boundary, not an invented release
            // finally: the same Throwable preserves cause/suppressed/stack.
            let message: Vec<u16> = "Uncaught exception thrown by finalizer".to_utf16_vec();
            if let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) {
                let _ = unsafe { native_system::log_error_with_exception(&message, readout) };
            } else {
                let mut message = message;
                message.extend(": ".encode_utf16());
                message.extend(failure.to_string().encode_utf16());
                native_system::log_error_record(&message);
            }
        }
        // The original guard reference is released by its field after the finalize prefix.
    }
}
struct ReporterFailure(guard::Failure);
unsafe impl Send for ReporterFailure {}
unsafe impl Sync for ReporterFailure {}
impl std::fmt::Debug for ReporterFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}
impl std::fmt::Display for ReporterFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(describe) = self.0.describe {
            let length = unsafe { describe(self.0.payload, std::ptr::null_mut(), 0) };
            let mut bytes = vec![0; length];
            unsafe { describe(self.0.payload, bytes.as_mut_ptr(), length); }
            f.write_str(&String::from_utf8_lossy(&bytes))
        } else {
            f.write_str("Original CloseGuard reporter failure")
        }
    }
}
impl std::error::Error for ReporterFailure {}
impl Drop for ReporterFailure {
    fn drop(&mut self) {
        unsafe { (self.0.destroy.expect("original reporter release"))(self.0.payload); }
    }
}
fn reporter_failure(failure: guard::Failure) -> CallbackFailure {
    let owner = ReporterFailure(failure);
    if owner.0.callback_failure.is_null() { return CallbackFailure::new(owner); }
    // Reporter payload owns a borrowed original CF. Retain it BEFORE reporter
    // release returns; never rebuild an exception from describe text.
    let failure = unsafe { CallbackFailure::from_borrowed_handle(owner.0.callback_failure) };
    drop(owner);
    failure
}
extern "C" {
    fn ANativeWindow_acquire(window: *mut c_void);
    fn ANativeWindow_release(window: *mut c_void);
}

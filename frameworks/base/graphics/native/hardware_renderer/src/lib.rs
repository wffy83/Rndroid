// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/HardwareRenderer.java
// Copyright (C) 2018 The Android Open Source Project

//! Same HardwareRenderer and its original HWUI RootRenderNode/RenderProxy.
//! Construction/registration/explicit destroy and final proxy deletion are
//! separate operations. This constructor does not issue syncAndDraw.

#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_sdk;
#[cfg(native_framework_libcore)]
use crate::native_animation_utils;
#[cfg(not(native_framework_libcore))]
use native_animation_utils_client as native_animation_utils;

#[cfg(not(native_framework_libcore))]
extern crate self as native_hardware_renderer;
#[cfg(not(native_framework_libcore))]
extern crate native_activity_manager_framework;
#[cfg(not(native_framework_libcore))]
extern crate native_activity_manager_framework_client;
#[cfg(not(native_framework_libcore))]
extern crate native_activity_manager_platform_client;
#[cfg(not(native_framework_libcore))]
extern crate native_canvas;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_stats;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_stats_callback;
#[cfg(not(native_framework_libcore))]
extern crate native_handler_runtime_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_render_node;
#[cfg(not(native_framework_libcore))]
extern crate native_surface_control_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;

extern "C" {
    // These five original JNI entries only create/queue/remove a native updater,
    // detach its ASurfaceTexture, or return Readback's CopyResult. They have no
    // synchronous Rust callback failure producer. Surface listeners are queued
    // separately and execute at their Handler/Looper completion boundary.
    // ABI-INTEROP: android_view_ThreadedRenderer_createTextureLayer
    fn native_hwui_hardware_renderer_create_texture_layer(proxy: *mut c_void) -> *mut c_void;
    // ABI-INTEROP: android_view_ThreadedRenderer_pushLayerUpdate
    fn native_hwui_hardware_renderer_push_layer_update(proxy: *mut c_void, layer: *mut c_void);
    // ABI-INTEROP: android_view_ThreadedRenderer_cancelLayerUpdate
    fn native_hwui_hardware_renderer_cancel_layer_update(proxy: *mut c_void, layer: *mut c_void);
    // ABI-INTEROP: android_view_ThreadedRenderer_detachSurfaceTexture
    fn native_hwui_hardware_renderer_detach_surface_texture(proxy: *mut c_void, layer: *mut c_void);
    // ABI-INTEROP: android_view_ThreadedRenderer_copyLayerInto
    fn native_hwui_hardware_renderer_copy_layer_into(proxy: *mut c_void, layer: *mut c_void, peer: *mut c_void) -> bool;
}

use crate::native_render_node::{NativeInstance, RenderNode};
use crate::native_surface_control_client as native_surface_control;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering}};
mod process_initializer;
mod frame_callbacks;
mod overlay_callbacks;
pub use overlay_callbacks::{PrepareSurfaceControlForWebviewCallback, ASurfaceTransactionCallback};
pub use frame_callbacks::{FrameDrawingCallback, FrameCommitCallback};
use process_initializer::ProcessInitializer;

/// Stateless original RootRenderNode error construction and operation-result disposal.
/// It owns no VM/image source; callback code is resident and the owned error holds its data.
#[repr(C)]
struct NativeErrorHandlerReference {
    on_error: unsafe extern "C" fn(*const u16, usize) -> *mut c_void,
    discard_error: unsafe extern "C" fn(*mut c_void),
    release_error: unsafe extern "C" fn(*mut c_void),
    report_error: unsafe extern "C" fn(*mut c_void),
}
struct RootErrorReporter;
impl RootErrorReporter {

    // ABI-INTEROP: android_view_ThreadedRenderer_createRootRenderNode
    unsafe extern "C" fn release_error(owned: *mut c_void) {
        drop(CallbackFailure::from_owned_handle(owned));
    }
    // ABI-INTEROP: android_view_ThreadedRenderer_createRootRenderNode
    unsafe extern "C" fn report_error(owned: *mut c_void) {
        native_thread_client::report_uncaught(CallbackFailure::from_owned_handle(owned).into_uncaught());
    }
    fn reference() -> NativeErrorHandlerReference {
        // API: C:android.graphics.HardwareRenderer#<init>()
        unsafe extern "C" fn on_error(units: *const u16, length: usize) -> *mut c_void {
            let message = if length == 0 { &[] } else { std::slice::from_raw_parts(units, length) };
            native_throwable_sdk::illegal_state_message(Some(message)).into_owned_handle()
        }
        // ABI-INTEROP: android_view_ThreadedRenderer_createRootRenderNode
        unsafe extern "C" fn discard_error(owned: *mut c_void) {
            if !owned.is_null() {
                let previous = CallbackFailure::from_owned_handle(owned);
                let mut message = b"Discarding pending exception (".to_vec();
                message.extend_from_slice(previous.to_string().as_bytes());
                message.extend_from_slice(b") to throw java/lang/IllegalStateException\0");
                __android_log_write(5, b"JNIHelp\0".as_ptr().cast(), message.as_ptr().cast());
                // The operation already removed its previous value. Keep that same error
                // alive through warning, then release it before replacement construction.
                drop(previous);
            }
        }
        NativeErrorHandlerReference { on_error, discard_error,
            release_error: Self::release_error, report_error: Self::report_error }
    }
}

// The borrowed root pointer is protected by HardwareRenderer.root_node until
// this earlier field releases the proxy. A deferred native retirement packet
// takes its own same RootNode strong before that wrapper lease can drop.
struct NativeProxy(NonNull<c_void>, *mut c_void);
// Only the original native lifetime crosses threads. All original caller-owned
// field/staging operations remain unsafe below; no thread ownership is asserted
// for an APP View/Root/Rc by this opaque HWUI reference.
unsafe impl Send for NativeProxy {}
unsafe impl Sync for NativeProxy {}
impl Drop for NativeProxy {
    fn drop(&mut self) { unsafe { native_hwui_hardware_renderer_delete_proxy(self.0.as_ptr(), self.1); } }
}

/// Original per-renderer request field. Its actual FrameInfo starts at twelve
/// zero longs; the future createRenderRequest/reset/draw consumer is separate.
struct FrameRenderRequest {
    frame_info: crate::native_frame_info::FrameInfo,
    wait_for_present: bool,
}

/// Same-platform borrowed Surface contract. The implementing Surface owns its
/// native-object lock and ANativeWindow strong; this renderer owns neither.
/// This separates the two original classes' crate dependencies, not their state.
pub trait RendererSurface {
    /// Original Surface.isValid, before the independent native-window borrow.
    fn is_valid(&self) -> bool;
    /// Runs the native renderer handoff while this Surface's same window is leased.
    fn with_native_window(&self, handoff: &mut dyn FnMut(*mut c_void));
}

/// Borrow of HardwareRenderer's same reusable FrameRenderRequest field.
pub struct RenderRequest<'a> { renderer: &'a HardwareRenderer }
impl RenderRequest<'_> {
    /// Original setVsyncTime writes the same twelve-long FrameInfo.
    pub fn set_vsync_time(self, time: i64) -> Self {
        let mut request = self.renderer.render_request.lock().unwrap();
        request.frame_info.set_vsync(time, time, -1, i64::MAX, time, -1);
        request.frame_info.add_flags(1 << 2);
        drop(request);
        self
    }
    /// Original syncAndDraw followed by its conditional wait-for-present fence.
    /// # Safety
    /// This same renderer/request is serialized by its original staging caller.
    pub unsafe fn sync_and_draw(self) -> Result<i32, CallbackFailure> {
        let (frame, wait) = {
            let request = self.renderer.render_request.lock().unwrap();
            (crate::native_frame_info::FrameInfo { frame_info: request.frame_info.frame_info }, request.wait_for_present)
        };
        let result = self.renderer.sync_and_draw_frame(&frame)?;
        if wait && result & 8 == 0 { self.renderer.fence(); }
        Ok(result)
    }
}

/// Original HardwareRenderer superclass facet retained by TextureLayer. Both
/// concrete classes preserve their actual whole allocating object and proxy.
pub trait TextureLayerRenderer: Send + Sync {
    /// Original Object.toString, used only by the actual allocation-failure branch.
    fn object_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// # Safety
    /// Same original serialized renderer and retained allocation.
    unsafe fn create_texture_layer_native(&self) -> Result<*mut c_void, CallbackFailure>;
    /// # Safety
    /// Layer is the same actual DeferredLayerUpdater, retained through this call.
    unsafe fn push_layer_update(&self, layer: *mut c_void) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Same layer and renderer/source survive native cancellation and return.
    unsafe fn cancel_layer_update(&self, layer: *mut c_void) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Same original layer/current renderer and native producer.
    unsafe fn detach_surface_texture(&self, layer: *mut c_void) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Same layer and exclusively serialized actual Bitmap peer through return.
    unsafe fn copy_layer_into(&self, layer: *mut c_void, bitmap: &crate::native_canvas::CanvasBitmap)
        -> Result<bool, CallbackFailure>;
}
/// Original Object.toString representation for a known concrete renderer's SAME
/// allocation. The caller supplies its own class, never a proxy/adapter address.
pub fn renderer_object_to_string(class: &'static str, identity: usize)
    -> Result<Vec<u16>, CallbackFailure> {
    let mut result = Vec::new();
    result.try_reserve_exact(class.len() + 9)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    result.extend(class.encode_utf16());
    result.push(u16::from(b'@'));
    let value = identity as u32;
    let mut digits = [0_u16;8];
    let mut index = 8;
    let mut remaining = value;
    loop {
        index -= 1;
        digits[index] = u16::from(b"0123456789abcdef"[(remaining & 15) as usize]);
        remaining >>= 4;
        if remaining == 0 { break; }
    }
    result.extend_from_slice(&digits[index..]);
    Ok(result)
}
impl TextureLayerRenderer for HardwareRenderer {
    fn object_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        renderer_object_to_string("android.graphics.HardwareRenderer", self as *const Self as usize)
    }
    unsafe fn create_texture_layer_native(&self) -> Result<*mut c_void, CallbackFailure> {
        HardwareRenderer::create_texture_layer_native(self)
    }
    unsafe fn push_layer_update(&self, layer: *mut c_void) -> Result<(), CallbackFailure> {
        HardwareRenderer::push_layer_update(self, layer)
    }
    unsafe fn cancel_layer_update(&self, layer: *mut c_void) -> Result<(), CallbackFailure> {
        HardwareRenderer::cancel_layer_update(self, layer)
    }
    unsafe fn detach_surface_texture(&self, layer: *mut c_void) -> Result<(), CallbackFailure> {
        HardwareRenderer::detach_surface_texture(self, layer)
    }
    unsafe fn copy_layer_into(&self, layer: *mut c_void, bitmap: &crate::native_canvas::CanvasBitmap)
        -> Result<bool, CallbackFailure> {
        HardwareRenderer::copy_layer_into(self, layer, bitmap)
    }
}
/// Original HardwareRenderer instance, retaining its native RootRenderNode and RenderProxy.
pub struct HardwareRenderer {
    // Original Cleaner deleteProxy runs before releasing the last Java RootNode
    // lease. It does not substitute destroy() or delete the shared RenderThread.
    proxy: NativeProxy,
    root_node: Arc<RenderNode>,
    opaque: AtomicBool,
    force_dark: AtomicBool,
    color_mode: AtomicI32,
    desired_sdr_hdr_ratio: AtomicU32,
    render_request: Mutex<FrameRenderRequest>,
}
impl HardwareRenderer {
    /// Original constructor sequence. The completed proxy gets its deletion
    /// obligation before ProcessInitializer.init; failure releases completed
    /// local allocations but never undoes the initializer's committed state.
    /// # Safety
    /// Original constructor/main caller retains its Context/component while
    /// ProcessInitializer's virtual getters and all native callbacks execute.
    pub unsafe fn new() -> Result<Self, CallbackFailure> {
        let render_request = FrameRenderRequest {
            frame_info: crate::native_frame_info::FrameInfo::default(), wait_for_present: false,
        };
        let initializer = ProcessInitializer::instance();
        #[cfg(all(native_framework_libcore, target_os = "android"))]
        initializer.init_using_context()?;
        let error_reporter = RootErrorReporter::reference();
        let root_node = Arc::new(RenderNode::adopt(
            native_hwui_hardware_renderer_create_root_render_node(&error_reporter)));
        root_node.set_clip_to_bounds(false);
        let proxy = native_hwui_hardware_renderer_create_proxy(false, root_node.borrowed_native_handle());
        let proxy = NonNull::new(proxy).ok_or_else(|| native_throwable_sdk::out_of_memory_message(
            Some(&"Unable to create hardware renderer".to_utf16_vec())))?;
        let renderer = Self { proxy: NativeProxy(proxy, root_node.borrowed_native_handle()), root_node,
            opaque: AtomicBool::new(true), force_dark: AtomicBool::new(false),
            color_mode: AtomicI32::new(0), desired_sdr_hdr_ratio: AtomicU32::new(1.0_f32.to_bits()),
            render_request: Mutex::new(render_request) };
        initializer.init(renderer.proxy.0.as_ptr())?;
        Ok(renderer)
    }

    /// Original ProcessInitializer package setter, before its initialized cutoff.
    pub fn set_package_name(name: Option<Vec<u16>>) {
        ProcessInitializer::instance().set_package_name(name);
    }
    /// Original ProcessInitializer isolated setter; it does not fabricate a Context/display.
    #[cfg(all(native_framework_libcore, target_os = "android"))]
    pub fn set_isolated_process(isolated: bool) {
        ProcessInitializer::instance().set_isolated(isolated);
    }
    /// Original setupDiskCache filenames and the same EGL/Skia disk-cache owners.
    /// ContextImpl supplies its actual device-protected cache directory at bind time.
    pub fn setup_disk_cache(directory: &std::path::Path) -> Result<(), CallbackFailure> {
        use std::os::unix::ffi::OsStrExt;
        let egl = std::ffi::CString::new(directory.join("com.android.opengl.shaders_cache")
            .as_os_str().as_bytes()).map_err(CallbackFailure::new)?;
        let skia = std::ffi::CString::new(directory.join("com.android.skia.shaders_cache")
            .as_os_str().as_bytes()).map_err(CallbackFailure::new)?;
        extern "C" {
            fn native_hwui_hardware_renderer_setup_shader_disk_cache(
                egl: *const std::ffi::c_char, skia: *const std::ffi::c_char);
        }
        unsafe { native_hwui_hardware_renderer_setup_shader_disk_cache(egl.as_ptr(), skia.as_ptr()); }
        Ok(())
    }
    /// Retains the original SystemContext until successful initialization clears it.
    #[cfg(all(native_framework_libcore, target_os = "android"))]
    pub(crate) fn set_context_for_init(context: Option<crate::native_context_impl::NativeApplicationContext>) {
        ProcessInitializer::instance().set_context(context);
    }
    /// Same original nullable JNI-name input; the native receiver preserves its
    /// null/native failure behavior and Android-14 modified UTF-8 conversion.
    /// # Safety
    /// Same original renderer caller/serialization, with this proxy retained.
    pub unsafe fn set_name(&self, name: Option<&[u16]>) {
        let (pointer, length, present) = name.map_or((std::ptr::null(), 0, false),
            |name| (name.as_ptr(), name.len(), true));
        native_hwui_hardware_renderer_set_name(self.proxy.0.as_ptr(), pointer, length, present);
    }
    /// # Safety
    /// Same original serialized renderer caller; no guard spans HWUI work.
    pub unsafe fn set_opaque(&self, opaque: bool) {
        if self.opaque.load(Ordering::Relaxed) != opaque {
            self.opaque.store(opaque, Ordering::Relaxed);
            native_hwui_hardware_renderer_set_opaque(self.proxy.0.as_ptr(), opaque);
        }
    }
    /// Reads this same instance's original opaque field.
    pub fn is_opaque(&self) -> bool { self.opaque.load(Ordering::Relaxed) }
    /// # Safety
    /// Same original main renderer caller with its actual proxy retained.
    pub unsafe fn set_force_dark(&self, enabled: bool) -> bool {
        if self.force_dark.load(Ordering::Relaxed) == enabled { return false; }
        self.force_dark.store(enabled, Ordering::Relaxed);
        native_hwui_hardware_renderer_set_force_dark(self.proxy.0.as_ptr(), enabled);
        true
    }
    /// Original setColorMode: commit the mode before HWUI and only then publish
    /// that same proxy's desired ratio. An unchanged mode returns the live field.
    /// # Safety
    /// This actual renderer is retained and calls are serialized by its original owner.
    pub unsafe fn set_color_mode(&self, mode: i32) -> f32 {
        if self.color_mode.load(Ordering::Relaxed) != mode {
            self.color_mode.store(mode, Ordering::Relaxed);
            let ratio = native_hwui_hardware_renderer_set_color_mode(self.proxy.0.as_ptr(), mode);
            self.desired_sdr_hdr_ratio.store(ratio.to_bits(), Ordering::Relaxed);
        }
        f32::from_bits(self.desired_sdr_hdr_ratio.load(Ordering::Relaxed))
    }
    /// Original four ordered range comparisons, including NaN rejection.
    /// # Safety
    /// Same serialized original renderer caller and retained HWUI proxy.
    pub unsafe fn set_light_source_alpha(&self, ambient: f32, spot: f32) -> Result<(), CallbackFailure> {
        for (value, name) in [(ambient, "ambientShadowAlpha"), (spot, "spotShadowAlpha")] {
            if !(0.0..=1.0).contains(&value) {
                let message = format!("{name} must be a valid alpha, {} is not in the range of 0.0f to 1.0f",
                    native_float_sdk::to_string(value)).to_utf16_vec();
                return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
            }
        }
        native_hwui_hardware_renderer_set_light_alpha(self.proxy.0.as_ptr(), ambient, spot);
        Ok(())
    }
    /// Original setLightSourceGeometry validates four arguments before its HWUI call.
    /// Signed zero is accepted and non-finite/negative values fail in argument order.
    /// # Safety
    /// Same original renderer staging owner retains this actual proxy through the call.
    pub unsafe fn set_light_source_geometry(&self, x: f32, y: f32, z: f32, radius: f32)
        -> Result<(), CallbackFailure> {
        for (value, name, positive) in [(x, "lightX", false), (y, "lightY", false),
            (z, "lightZ", true), (radius, "lightRadius", true)] {
            if !value.is_finite() || (positive && value < 0.0) {
                let requirement = if positive { "a finite positive" } else { "finite" };
                let message = format!("{name} must be {requirement}, given={}",
                    native_float_sdk::to_string(value)).to_utf16_vec();
                return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
            }
        }
        native_hwui_hardware_renderer_set_light_geometry(self.proxy.0.as_ptr(), x, y, z, radius);
        Ok(())
    }
    /// # Safety
    /// Original serialized renderer caller, including Root's properties Runnable.
    pub unsafe fn load_system_properties(&self) -> bool {
        native_hwui_hardware_renderer_load_system_properties(self.proxy.0.as_ptr())
    }
    /// # Safety
    /// Same original renderer/main caller; this does not issue a draw.
    pub unsafe fn notify_frame_pending(&self) {
        native_hwui_hardware_renderer_notify_frame_pending(self.proxy.0.as_ptr());
    }
    /// Original notifyExpensiveFrame on this same native RenderProxy.
    /// # Safety
    /// Same serialized renderer caller and retained proxy through notification.
    /// Queued work and final proxy destruction keep the original RT ordering.
    pub unsafe fn notify_expensive_frame(&self) {
        native_hwui_hardware_renderer_notify_expensive_frame(self.proxy.0.as_ptr());
    }
    /// Original notifyCallbackPending; same original renderer owner.
    /// # Safety
    /// Invoke on this renderer's original caller with its actual RenderProxy
    /// retained through the synchronous native notification.
    pub unsafe fn notify_callback_pending(&self) {
        native_hwui_hardware_renderer_notify_callback_pending(self.proxy.0.as_ptr());
    }
    /// Same native frame-callback slot. The selected Native callable takes
    /// its outward roots at original DrawFrameTask's pre-unblock snapshot.
    /// # Safety
    /// Use the original serialized renderer caller and keep this same native proxy
    /// live through the call. Escaping callbacks retain their whole sources through
    /// replacement, invocation and release. A reentrant RT callback does not gain
    /// permission to synchronously fence or destroy its current proxy.
    pub unsafe fn set_frame_callback(&self, callback: Option<Arc<dyn FrameDrawingCallback>>) {
        frame_callbacks::set_frame_callback(self.proxy.0.as_ptr(), callback);
    }
    /// # Safety
    /// Same original renderer caller; optional is the actual native SurfaceControl
    /// object, retained by its caller through the native receiver's own handoff.
    pub unsafe fn set_surface_control(&self, control: Option<&native_surface_control::SurfaceControl>) {
        let native = control.and_then(native_surface_control::SurfaceControl::native_lease);
        native_hwui_hardware_renderer_set_surface_control(self.proxy.0.as_ptr(),
            native.as_ref().map_or(std::ptr::null_mut(),
                native_surface_control::SurfaceControlNativeLease::borrowed_native_handle));
    }
    /// Original addObserver passes this same observer's native VirtualRefBasePtr.
    /// # Safety
    /// Same serialized renderer caller; both leases cover HWUI's asynchronous strong handoff.
    pub unsafe fn add_observer(&self, observer: &crate::native_hardware_renderer_observer::HardwareRendererObserver) {
        native_hwui_hardware_renderer_add_observer(self.proxy.0.as_ptr(), observer.borrowed_native_handle());
    }
    /// Original removeObserver; it does not erase the Java observer field or cancel its posts.
    /// # Safety
    /// Same serialized renderer caller and retained original observer.
    pub unsafe fn remove_observer(&self, observer: &crate::native_hardware_renderer_observer::HardwareRendererObserver) {
        native_hwui_hardware_renderer_remove_observer(self.proxy.0.as_ptr(), observer.borrowed_native_handle());
    }
    /// Original explicit destroy, independent of the final Cleaner obligation.
    /// # Safety
    /// Same original serialized renderer caller with both proxy and root alive.
    pub unsafe fn destroy(&self) -> Result<(), CallbackFailure> {
        let failure = native_hwui_hardware_renderer_destroy(
            self.proxy.0.as_ptr(), self.root_node.borrowed_native_handle());
        if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
    }
    /// # Safety
    /// Original same renderer caller; this releases resources, not the proxy.
    pub unsafe fn clear_content(&self) {
        native_hwui_hardware_renderer_destroy_hardware_resources(self.proxy.0.as_ptr());
    }

    /// Original nCreateTextureLayer uses this same RenderProxy.
    /// # Safety
    /// Same serialized Renderer/source; returned updater keeps its original RefBase contract.
    pub unsafe fn create_texture_layer_native(&self) -> Result<*mut c_void, CallbackFailure> {
        Ok(native_hwui_hardware_renderer_create_texture_layer(self.proxy.0.as_ptr()))
    }
    /// Original queued layer update retains the mature updater in RenderProxy.
    /// # Safety
    /// Same original Renderer and live actual DeferredLayerUpdater through handoff.
    pub unsafe fn push_layer_update(&self, layer: *mut c_void) -> Result<(), CallbackFailure> {
        native_hwui_hardware_renderer_push_layer_update(self.proxy.0.as_ptr(), layer);
        Ok(())
    }
    /// Original onLayerDestroyed cancels only that same updater's queue entry.
    /// # Safety
    /// Same original Renderer and live actual DeferredLayerUpdater through handoff.
    pub unsafe fn cancel_layer_update(&self, layer: *mut c_void) -> Result<(), CallbackFailure> {
        native_hwui_hardware_renderer_cancel_layer_update(self.proxy.0.as_ptr(), layer);
        Ok(())
    }
    /// Original detachSurfaceTexture delegates to the same RenderProxy.
    /// # Safety
    /// Same original Renderer and live actual DeferredLayerUpdater.
    pub unsafe fn detach_surface_texture(&self, layer: *mut c_void) -> Result<(), CallbackFailure> {
        native_hwui_hardware_renderer_detach_surface_texture(self.proxy.0.as_ptr(), layer);
        Ok(())
    }
    /// Original copyLayerInto uses the same Bitmap peer, not a new pixel owner.
    /// # Safety
    /// Actual Renderer/updater/Bitmap remain rooted through the synchronous original copy.
    pub unsafe fn copy_layer_into(&self, layer: *mut c_void, bitmap: &crate::native_canvas::CanvasBitmap)
        -> Result<bool, CallbackFailure> {
        let mut result = false;
        bitmap.with_canvas_peer(&mut |peer| {
            result = native_hwui_hardware_renderer_copy_layer_into(self.proxy.0.as_ptr(), layer, peer);
        })?;
        Ok(result)
    }

    /// Original setSurface(surface,false), borrowing an owned same native window
    /// throughout RenderProxy's handoff and releasing it on every completion.
    /// # Safety
    /// Same serialized original renderer caller; Surface and proxy remain rooted.
    pub unsafe fn set_surface(&self, surface: Option<&dyn RendererSurface>) -> Result<(), CallbackFailure> {
        self.set_surface_with_discard(surface, false)
    }
    /// Original setSurface(surface,discardBuffer) overload, including validation
    /// before the same Surface's independent native-window borrow.
    /// # Safety
    /// Same original staging caller, actual Surface and renderer retained.
    pub unsafe fn set_surface_with_discard(&self, surface: Option<&dyn RendererSurface>,
        discard_buffer: bool) -> Result<(), CallbackFailure> {
        if surface.map_or(false, |surface| !surface.is_valid()) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Surface is invalid. surface.isValid() == false.".to_utf16_vec())));
        }
        let mut handoff = |window| native_hwui_hardware_renderer_set_surface(
            self.proxy.0.as_ptr(), window, discard_buffer);
        match surface {
            Some(surface) => surface.with_native_window(&mut handoff),
            None => handoff(std::ptr::null_mut()),
        }
        Ok(())
    }
    /// Original setContentRoot records into the same renderer RootRenderNode.
    /// endRecording is normal-only here, not a new finally on a draw failure.
    /// # Safety
    /// Same original serialized staging caller and supplied content node.
    pub unsafe fn set_content_root(&self, content: Option<&RenderNode>) -> Result<(), CallbackFailure> {
        let canvas = self.root_node.begin_recording_default()?;
        if let Some(content) = content { canvas.draw_render_node(Some(content))?; }
        self.root_node.end_recording()
    }
    /// Original createRenderRequest resets the same field and reads the actual
    /// animation clock even if the caller next overrides its vsync timestamp.
    pub fn create_render_request(&self) -> RenderRequest<'_> {
        self.render_request.lock().unwrap().wait_for_present = false;
        let time = native_animation_utils::current_animation_time_millis().wrapping_mul(1_000_000);
        RenderRequest { renderer: self }.set_vsync_time(time)
    }
    /// Original nAllocateBuffers on this same proxy.
    /// # Safety
    /// The original renderer caller serializes staging and keeps its proxy alive.
    pub unsafe fn allocate_buffers(&self) { native_hwui_hardware_renderer_allocate_buffers(self.proxy.0.as_ptr()); }
    /// # Safety
    /// Same original renderer caller and actual proxy retained across RT work.
    pub unsafe fn set_stopped(&self, stopped: bool) {
        native_hwui_hardware_renderer_set_stopped(self.proxy.0.as_ptr(), stopped);
    }
    /// Original pause on this same proxy; no replacement queue or final-release privilege.
    /// # Safety
    /// Use the original serialized renderer caller and keep this same native proxy
    /// live through the call. Escaping callbacks retain their whole sources through
    /// replacement, invocation and release. A reentrant RT callback does not gain
    /// permission to synchronously fence or destroy its current proxy.
    pub unsafe fn pause(&self) -> bool {
        native_hwui_hardware_renderer_pause(self.proxy.0.as_ptr())
    }
    /// Original process-wide mature Properties query, including its real writer.
    pub fn is_drawing_enabled() -> bool {
        unsafe { native_hwui_hardware_renderer_is_drawing_enabled() }
    }
    /// Original native fence, not the final-retirement special path.
    /// # Safety
    /// Invoke on the original rendering caller, never from its own RT callback.
    pub unsafe fn fence(&self) { native_hwui_hardware_renderer_fence(self.proxy.0.as_ptr()); }
    /// Original staging operations used by ViewRootImpl.draw. Both use the
    /// same proxy; the ratio normalization belongs to HardwareRenderer.
    /// # Safety
    /// Use the original serialized renderer caller and keep this same native proxy
    /// live through the call. Escaping callbacks retain their whole sources through
    /// replacement, invocation and release. A reentrant RT callback does not gain
    /// permission to synchronously fence or destroy its current proxy.
    pub unsafe fn set_target_hdr_sdr_ratio(&self, mut ratio: f32) {
        if ratio < 1.0 || !ratio.is_finite() { ratio = 1.0; }
        native_hwui_hardware_renderer_set_target_hdr_sdr_ratio(self.proxy.0.as_ptr(), ratio);
    }
    /// Requests the same mature RenderProxy's original next forced draw.
    /// # Safety
    /// Use the original serialized renderer caller and keep this same native proxy
    /// live through the call. Escaping callbacks retain their whole sources through
    /// replacement, invocation and release. A reentrant RT callback does not gain
    /// permission to synchronously fence or destroy its current proxy.
    pub unsafe fn force_draw_next_frame(&self) {
        native_hwui_hardware_renderer_force_draw_next_frame(self.proxy.0.as_ptr());
    }
    /// Original twelve-long FrameInfo transfer followed by mature syncAndDrawFrame.
    /// # Safety
    /// Same serialized UI renderer caller, with the actual tree and callback sources rooted.
    pub unsafe fn sync_and_draw_frame(&self, frame: &crate::native_frame_info::FrameInfo) -> Result<i32, CallbackFailure> {
        let result = native_hwui_hardware_renderer_sync_and_draw_frame(self.proxy.0.as_ptr(),
            frame.frame_info.as_ptr(), frame.frame_info.len());
        // The UI call receives only the original sync flags. Root and frame
        // callbacks run on RenderThread: DrawFrameTask carries their operation result
        // past its TreeInfo/trace/one-shot cleanup and UI unblock before reporting it.
        // An unrelated per-thread mailbox is neither this call's result nor its source.
        Ok(result)
    }
    /// Original root-node animation registration into the mature HWUI owner.
    /// # Safety
    /// Same UI staging owner and both actual node allocations retained through call.
    pub unsafe fn register_animating_render_node(&self, node: &RenderNode) {
        native_hwui_hardware_renderer_register_animating_node(self.root_node.borrowed_native_handle(),
            node.borrowed_native_handle());
    }
    /// Original nRegisterVectorDrawableAnimator into the same RootRenderNode.
    /// # Safety
    /// Actual mature PropertyValuesAnimatorSet remains live until native takes its sp.
    pub unsafe fn register_vector_drawable_animator(&self, animator: *mut c_void) {
        native_hwui_hardware_renderer_register_vector_drawable_animator(
            self.root_node.borrowed_native_handle(), animator);
    }
    /// Borrows the same original RootRenderNode allocation.
    pub fn root_node(&self) -> &Arc<RenderNode> { &self.root_node }
}

/// Original static query of the shared HWUI Properties field.
pub fn is_webview_overlays_enabled() -> bool {
    unsafe { native_hwui_hardware_renderer_is_webview_overlays_enabled() }
}

/// Original process-shared RT-animation gate, including class initialization.
pub fn set_rt_animations_enabled(enabled: bool) {
    unsafe { native_hwui_set_rt_animations_enabled(enabled); }
}

/// Original HardwareRenderer.setContextPriority, including this class's same
/// initialization before its nSetContextPriority call. It starts no new thread.
// API: M:android.graphics.HardwareRenderer#setContextPriority(int)
#[no_mangle]
pub extern "C" fn native_hardware_renderer_sdk_set_context_priority(priority: i32) {
    unsafe { native_hwui_set_context_priority(priority); }
}

/// Original ThreadedRenderer.trimMemory. RenderProxy posts only to an existing
/// RenderThread; cache budgets, submission and context retirement stay in HWUI.
pub fn trim_memory(level: i32) {
    unsafe { native_hwui_hardware_renderer_trim_memory(level); }
}

/// Original static HardwareRenderer.preload on the same initialized HWUI owner.
/// The mature RenderProxy starts/queues its existing RenderThread; no Root is created.
pub fn preload() {
    unsafe { native_hwui_hardware_renderer_preload(); }
}
extern "C" {
    // ABI-INTEROP: original HardwareRenderer nSetContextPriority.
    fn native_hwui_set_context_priority(priority: i32);
    // ABI-INTEROP: android_view_ThreadedRenderer_setRtAnimationsEnabled
    fn native_hwui_set_rt_animations_enabled(enabled: bool);
    fn native_hwui_hardware_renderer_preload();
    fn native_hwui_hardware_renderer_trim_memory(level: i32);
    fn native_hwui_hardware_renderer_register_vector_drawable_animator(root: *mut c_void, animator: *mut c_void);
    fn native_hwui_hardware_renderer_register_animating_node(root: *mut c_void, node: *mut c_void);
    fn native_hwui_hardware_renderer_set_surface(proxy: *mut c_void, window: *mut c_void, discard_buffer: bool);
    fn native_hwui_hardware_renderer_allocate_buffers(proxy: *mut c_void);
    fn native_hwui_hardware_renderer_set_stopped(proxy: *mut c_void, stopped: bool);
    fn native_hwui_hardware_renderer_pause(proxy: *mut c_void) -> bool;
    fn native_hwui_hardware_renderer_is_drawing_enabled() -> bool;
    fn native_hwui_hardware_renderer_fence(proxy: *mut c_void);
    fn native_hwui_hardware_renderer_set_target_hdr_sdr_ratio(proxy: *mut c_void, ratio: f32);
    fn native_hwui_hardware_renderer_force_draw_next_frame(proxy: *mut c_void);
    fn native_hwui_hardware_renderer_sync_and_draw_frame(proxy: *mut c_void, frame: *const i64, length: usize) -> i32;
    fn native_hwui_hardware_renderer_create_root_render_node(callback: *const NativeErrorHandlerReference) -> NativeInstance;
    fn native_hwui_hardware_renderer_create_proxy(translucent: bool, root: *mut c_void) -> *mut c_void;
    fn native_hwui_hardware_renderer_delete_proxy(proxy: *mut c_void, root: *mut c_void);
    fn native_hwui_hardware_renderer_set_name(proxy: *mut c_void, name: *const u16, length: usize, present: bool);
    fn native_hwui_hardware_renderer_set_opaque(proxy: *mut c_void, opaque: bool);
    fn native_hwui_hardware_renderer_set_light_alpha(proxy: *mut c_void, ambient: f32, spot: f32);
    fn native_hwui_hardware_renderer_set_light_geometry(proxy: *mut c_void,
        x: f32, y: f32, z: f32, radius: f32);
    fn native_hwui_hardware_renderer_set_force_dark(proxy: *mut c_void, enabled: bool);
    fn native_hwui_hardware_renderer_set_color_mode(proxy: *mut c_void, mode: i32) -> f32;
    fn native_hwui_hardware_renderer_load_system_properties(proxy: *mut c_void) -> bool;
    fn native_hwui_hardware_renderer_is_webview_overlays_enabled() -> bool;
    fn native_hwui_hardware_renderer_notify_frame_pending(proxy: *mut c_void);
    // ABI-INTEROP: android_view_ThreadedRenderer_notifyExpensiveFrame
    fn native_hwui_hardware_renderer_notify_expensive_frame(proxy: *mut c_void);
    fn native_hwui_hardware_renderer_notify_callback_pending(proxy: *mut c_void);
    fn native_hwui_hardware_renderer_set_surface_control(proxy: *mut c_void, control: *mut c_void);
    fn native_hwui_hardware_renderer_add_observer(proxy: *mut c_void, observer: *mut c_void);
    fn native_hwui_hardware_renderer_remove_observer(proxy: *mut c_void, observer: *mut c_void);
    fn native_hwui_hardware_renderer_destroy(proxy: *mut c_void, root: *mut c_void) -> *mut c_void;
    fn native_hwui_hardware_renderer_destroy_hardware_resources(proxy: *mut c_void);
    fn native_hwui_hardware_renderer_set_high_contrast_text(enabled: bool);
    fn native_hwui_hardware_renderer_set_debugging_enabled(enabled: bool);
    fn native_hwui_hardware_renderer_set_is_system_or_persistent(enabled: bool);
    fn __android_log_write(priority: i32, tag: *const std::ffi::c_char,
        message: *const std::ffi::c_char) -> i32;
}

/// HardwareRenderer.setHighContrastText changes the same original HWUI global
/// Properties field immediately on this caller; no private cache or RT/UI post.
pub fn set_high_contrast_text(enabled: bool) {
    unsafe { native_hwui_hardware_renderer_set_high_contrast_text(enabled); }
}

/// Original static nSetDebuggingEnabled, no Rust shadow of HWUI Properties.
pub fn set_debugging_enabled(enabled: bool) {
    unsafe { native_hwui_hardware_renderer_set_debugging_enabled(enabled); }
}
/// Original static setter always passes true to the same HWUI memory policy.
pub fn set_is_system_or_persistent() {
    unsafe { native_hwui_hardware_renderer_set_is_system_or_persistent(true); }
}

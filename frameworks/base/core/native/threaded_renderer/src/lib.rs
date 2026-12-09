// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ThreadedRenderer.java
// Copyright (C) 2013 The Android Open Source Project

//! Original ThreadedRenderer construction and its same HardwareRenderer.
//! Surface setup and real tree/root recording use that same mature HWUI proxy.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[cfg(native_framework_libcore)]
use crate::native_display_metrics_value;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_hardware_renderer::HardwareRenderer;
use native_monitor_client::Monitor;
use crate::native_surface_control_client::{SurfaceControl, Transaction};
use crate::native_threaded_renderer_reference::ThreadedRendererReference;
use crate::native_view::ViewContext;
use once_cell::sync::Lazy;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};

// Original process class field. No per-Root value or assumed product low-RAM
// default substitutes the real initForSystemProcess writer.
static RENDERER_ENABLED: AtomicBool = AtomicBool::new(true);
static OVERLAYS_ENABLED: Lazy<bool> = Lazy::new(crate::native_hardware_renderer::is_webview_overlays_enabled);

struct WebViewOverlayFields {
    has_overlays: bool,
    blast: Option<Arc<crate::native_blast_buffer_queue::BLASTBufferQueue>>,
    surface_control: Option<Arc<SurfaceControl>>,
}
struct WebViewOverlayProvider {
    monitor: Monitor,
    fields: Mutex<WebViewOverlayFields>,
    // Same original per-provider libgui Transaction, not a Root-owned copy.
    transaction: Mutex<Transaction>,
}
impl WebViewOverlayProvider {
    fn new() -> Self {
        Lazy::force(&OVERLAYS_ENABLED);
        let transaction = Transaction::new();
        Self { monitor: Monitor::new(), fields: Mutex::new(WebViewOverlayFields {
            has_overlays: false, blast: None, surface_control: None }),
            transaction: Mutex::new(transaction) }
    }
    fn set_surface_control(&self, control: Option<Arc<SurfaceControl>>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let (previous, update_opaque) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let previous = std::mem::replace(&mut fields.surface_control, control);
            let update = fields.surface_control.clone().filter(|_| fields.has_overlays);
            (previous, update)
        };
        drop(previous);
        if let Some(control) = update_opaque {
            self.transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .set_opaque(&control, false)?.apply();
        }
        Ok(())
    }
    fn set_blast(&self, blast: Option<Arc<crate::native_blast_buffer_queue::BLASTBufferQueue>>) {
        let _monitor = self.monitor.enter();
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut fields.blast, blast)
        };
        drop(previous);
    }
    fn should_enable(&self) -> bool {
        if !*OVERLAYS_ENABLED { return false; }
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.surface_control.is_some() && fields.blast.is_some()
    }
    fn set_surface_control_opaque(&self, opaque: bool) -> Result<bool, CallbackFailure> {
        let _monitor = self.monitor.enter();
        let control = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.has_overlays { return Ok(false); }
            fields.surface_control.clone()
        }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .set_opaque(&control, opaque)?.apply();
        Ok(opaque)
    }
}
impl crate::native_hardware_renderer::PrepareSurfaceControlForWebviewCallback for WebViewOverlayProvider {
    unsafe fn prepare(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let control = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.has_overlays = true;
            fields.surface_control.clone()
        };
        if let Some(control) = control {
            self.transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .set_opaque(&control, false)?.apply();
        }
        Ok(())
    }
}
impl crate::native_hardware_renderer::ASurfaceTransactionCallback for WebViewOverlayProvider {
    unsafe fn on_merge_transaction(&self, transaction: *mut c_void, _surface_control: *mut c_void,
        frame: i64) -> Result<bool, CallbackFailure> {
        let _monitor = self.monitor.enter();
        let blast = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).blast.clone();
        match blast {
            None => Ok(false),
            Some(blast) => { blast.merge_with_next_native_transaction(transaction, frame); Ok(true) },
        }
    }
}

impl crate::native_hardware_renderer::TextureLayerRenderer for ThreadedRenderer {
    fn object_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        crate::native_hardware_renderer::renderer_object_to_string("android.view.ThreadedRenderer",
            self as *const Self as usize)
    }
    unsafe fn create_texture_layer_native(&self) -> Result<*mut std::ffi::c_void, CallbackFailure> {
        self.hardware.create_texture_layer_native()
    }
    unsafe fn push_layer_update(&self, layer: *mut std::ffi::c_void) -> Result<(), CallbackFailure> {
        self.hardware.push_layer_update(layer)
    }
    unsafe fn cancel_layer_update(&self, layer: *mut std::ffi::c_void) -> Result<(), CallbackFailure> {
        self.hardware.cancel_layer_update(layer)
    }
    unsafe fn detach_surface_texture(&self, layer: *mut std::ffi::c_void) -> Result<(), CallbackFailure> {
        self.hardware.detach_surface_texture(layer)
    }
    unsafe fn copy_layer_into(&self, layer: *mut std::ffi::c_void, bitmap: &crate::native_render_node::CanvasBitmap)
        -> Result<bool, CallbackFailure> {
        self.hardware.copy_layer_into(layer, bitmap)
    }
}
/// Same original ThreadedRenderer, HardwareRenderer and independent overlay provider.
pub struct ThreadedRenderer {
    // Release callback-provider leases/its Transaction before final base proxy
    // deletion. Callback wrappers must retain the independent same provider,
    // not this whole renderer, when the future draw group installs them.
    overlay_provider: Arc<WebViewOverlayProvider>,
    hardware: HardwareRenderer,
    _light_y: f32,
    _light_z: f32,
    _light_radius: f32,
    initialized: AtomicBool,
    enabled: AtomicBool,
    requested: AtomicBool,
    root_node_needs_update: AtomicBool,
    webview_overlays_enabled: AtomicBool,
    next_rt_frame_callbacks: Mutex<Option<Vec<Arc<dyn crate::native_hardware_renderer::FrameDrawingCallback>>>>,
    geometry: Mutex<Geometry>,
}
#[derive(Clone, Copy, Default)]
struct Geometry { width: i32, height: i32, surface_width: i32, surface_height: i32,
    inset_left: i32, inset_top: i32 }
/// Original ThreadedRenderer.DrawCallbacks, supplied by the actual retained Root.
/// No renderer-local callback registry or successful default draw is provided.
pub trait DrawCallbacks {
    /// # Safety
    /// Same actual main Root/component and active recording Canvas.
    unsafe fn on_pre_draw(&self, canvas: &crate::native_render_node::RecordingCanvas) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Same actual Root/hierarchy/component and active recording Canvas.
    unsafe fn on_post_draw(&self, canvas: &crate::native_render_node::RecordingCanvas) -> Result<(), CallbackFailure>;
}
impl ThreadedRenderer {
    /// Original create -> actual constructor, never null/no-op for supported HWUI.
    /// # Safety
    /// Original main/renderer caller roots this Context and APP image through
    /// all virtual resource calls, and serializes the actual staging operations.
    pub unsafe fn create(context: Option<&dyn ViewContext>, translucent: bool,
        name: Option<&[u16]>) -> Result<Arc<Self>, CallbackFailure> {
        let hardware = HardwareRenderer::new()?;
        let overlay_provider = Arc::new(WebViewOverlayProvider::new());
        hardware.set_name(name);
        hardware.set_opaque(!translucent);
        let context = context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        use native_system_resources_client::styleables as r;
        let mut array = theme.obtain_styled_attributes_null_classified(&r::LIGHTING, 0, 0)?;
        let light_y = array.get_dimension_classified(r::LIGHTING_LIGHTY, 0.0)?;
        let light_z = array.get_dimension_classified(r::LIGHTING_LIGHTZ, 0.0)?;
        let light_radius = array.get_dimension_classified(r::LIGHTING_LIGHTRADIUS, 0.0)?;
        let ambient = array.get_float_classified(r::LIGHTING_AMBIENTSHADOWALPHA, 0.0)?;
        let spot = array.get_float_classified(r::LIGHTING_SPOTSHADOWALPHA, 0.0)?;
        // Original normal-only recycle; the five failing read prefixes are not
        // moved into finally and do not overwrite the original failure.
        array.recycle_classified()?;
        hardware.set_light_source_alpha(ambient, spot)?;
        Ok(Arc::new(Self { overlay_provider, hardware, _light_y: light_y,
            _light_z: light_z, _light_radius: light_radius,
            initialized: AtomicBool::new(false), enabled: AtomicBool::new(false),
            requested: AtomicBool::new(true), root_node_needs_update: AtomicBool::new(false),
            webview_overlays_enabled: AtomicBool::new(false),
            next_rt_frame_callbacks: Mutex::new(None), geometry: Mutex::new(Geometry::default()) }))
    }
    /// Retains this same complete renderer allocation in its original typed reference.
    pub fn reference(self: &Arc<Self>) -> ThreadedRendererReference {
        unsafe { ThreadedRendererReference::from_original(self.clone()) }
    }
    /// Promotes the same renderer allocation carried by the original reference.
    pub fn from_reference(reference: &ThreadedRendererReference) -> Arc<Self> {
        reference.original_instance().clone().downcast::<Self>()
            .unwrap_or_else(|_| panic!("same original ThreadedRenderer field reference"))
    }
    /// Reads the original process-shared renderer enable flag.
    pub fn class_renderer_enabled() -> bool { RENDERER_ENABLED.load(Ordering::Relaxed) }
    /// Reads this renderer's original enabled state.
    pub fn is_enabled(&self) -> bool { self.enabled.load(Ordering::Relaxed) }
    /// Reads the same HardwareRenderer's opacity.
    pub fn is_opaque(&self) -> bool { self.hardware.is_opaque() }
    /// Tests the original overlay provider's live SurfaceControl/BLAST state.
    pub fn renderer_owns_surface_control_opacity(&self) -> bool {
        self.overlay_provider.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .surface_control.is_some()
    }
    /// Uses the original provider's same Transaction to update opacity when permitted.
    pub fn set_surface_control_opaque(&self, opaque: bool) -> Result<bool, CallbackFailure> {
        self.overlay_provider.set_surface_control_opaque(opaque)
    }
    /// Original inherited HardwareRenderer registration on this same root node.
    /// # Safety
    /// Actual mature animator remains retained through the original staging call.
    pub unsafe fn register_vector_drawable_animator(&self, animator: *mut c_void) {
        self.hardware.register_vector_drawable_animator(animator);
    }
    /// Writes this renderer's original enabled state.
    pub fn set_enabled(&self, enabled: bool) { self.enabled.store(enabled, Ordering::Relaxed); }
    /// Reads this renderer's original requested state.
    pub fn is_requested(&self) -> bool { self.requested.load(Ordering::Relaxed) }
    /// Writes this renderer's original requested state.
    pub fn set_requested(&self, requested: bool) { self.requested.store(requested, Ordering::Relaxed); }

    /// Original inherited HardwareRenderer method, on this same native proxy.
    /// # Safety
    /// Same original serialized main renderer caller and retained instance.
    pub unsafe fn set_force_dark(&self, enabled: bool) -> bool { self.hardware.set_force_dark(enabled) }
    /// Original inherited color-mode method; no independent ThreadedRenderer cache.
    /// # Safety
    /// Same original serialized renderer caller through the HWUI invocation.
    pub unsafe fn set_color_mode(&self, mode: i32) -> f32 { self.hardware.set_color_mode(mode) }

    /// Original inherited observer registration on this same HardwareRenderer proxy.
    /// # Safety
    /// Same serialized main renderer caller retains this renderer and observer.
    pub unsafe fn add_observer(&self, observer: &crate::native_hardware_renderer_observer::HardwareRendererObserver) {
        self.hardware.add_observer(observer);
    }
    /// Original inherited unregistration, independent of pending listener Runnables.
    /// # Safety
    /// Same serialized main renderer caller retains both original instances.
    pub unsafe fn remove_observer(&self, observer: &crate::native_hardware_renderer_observer::HardwareRendererObserver) {
        self.hardware.remove_observer(observer);
    }

    /// Original setLightCenter reads the same AttachInfo Display, then its live window offsets.
    /// No Root/display-position snapshot is cached in the renderer.
    /// # Safety
    /// Original serialized main renderer caller retains the whole AttachInfo/Root/image.
    pub unsafe fn set_light_center(&self, attach: &crate::native_view::AttachInfo)
        -> Result<(), CallbackFailure> {
        let mut metrics = native_display_metrics_value::DisplayMetrics::default();
        let display = attach.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let display = display.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_display_manager_global::display_real_metrics(&display, &mut metrics)?;
        let left = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window_left;
        let x = metrics.width_pixels as f32 / 2.0 - left as f32;
        let top = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window_top;
        let y = self._light_y - top as f32;
        let ratio = metrics.width_pixels.min(metrics.height_pixels) as f32
            / (450.0 * metrics.density);
        let weighted = (ratio + 2.0) / 3.0;
        self.hardware.set_light_source_geometry(x, y, self._light_z * weighted, self._light_radius)
    }

    /// Original destroy commits initialized=false and updateEnabledState(null)
    /// before its super destroy. Final proxy deletion is still a separate Drop.
    /// # Safety
    /// Original same renderer owner; no concurrent staging/explicit destroy.
    pub unsafe fn destroy(&self) -> Result<(), CallbackFailure> {
        self.initialized.store(false, Ordering::Relaxed);
        self.set_enabled(false);
        self.hardware.destroy()
    }

    fn update_enabled_state(&self, surface: Option<&crate::native_surface::Surface>) {
        if surface.map_or(true, |surface| !surface.is_valid()) { self.set_enabled(false); }
        else { self.set_enabled(self.initialized.load(Ordering::Relaxed)); }
    }
    /// Original initialize commits mInitialized before enable/surface calls.
    /// # Safety
    /// Same original renderer/UI owner, holding the same Surface and context roots.
    pub unsafe fn initialize(&self, surface: Option<&crate::native_surface::Surface>) -> Result<bool, CallbackFailure> {
        let status = !self.initialized.load(Ordering::Relaxed);
        self.initialized.store(true, Ordering::Relaxed);
        self.update_enabled_state(surface);
        self.set_surface(surface)?;
        Ok(status)
    }
    /// # Safety
    /// Same original renderer/UI caller and Surface, without a data guard across HWUI.
    pub unsafe fn update_surface(&self, surface: Option<&crate::native_surface::Surface>) -> Result<(), CallbackFailure> {
        self.update_enabled_state(surface);
        self.set_surface(surface)
    }
    /// Inherited original HardwareRenderer.pause on this same renderer/proxy.
    /// # Safety
    /// Use the original serialized UI renderer caller and retain this same renderer
    /// and native proxy through the call. Callback registrations must keep their
    /// actual enclosing sources through native replacement, execution and release;
    /// an RT callback does not gain permission to synchronously fence this proxy.
    pub unsafe fn pause(&self) -> bool { self.hardware.pause() }
    /// Original requested/enabled/initialize short-circuit and normal setup.
    /// # Safety
    /// Same UI renderer caller and actual Surface/AttachInfo leases.
    pub unsafe fn initialize_if_needed(&self, width: i32, height: i32,
        attach: &crate::native_view::AttachInfo, surface: Option<&crate::native_surface::Surface>,
        insets: Option<&crate::native_rect::Rect>) -> Result<bool, CallbackFailure> {
        if self.is_requested() && !self.is_enabled() && self.initialize(surface)? {
            self.setup(width, height, attach, insets)?;
            return Ok(true);
        }
        Ok(false)
    }
    /// Original conservative override filters invalid Surface before super's
    /// independent validation, without changing that Surface's actual fields.
    /// # Safety
    /// Same renderer/UI owner and full proxy/Surface leases through native handoff.
    pub unsafe fn set_surface(&self, surface: Option<&crate::native_surface::Surface>) -> Result<(), CallbackFailure> {
        if let Some(surface) = surface.filter(|surface| surface.is_valid()) {
            self.hardware.set_surface(Some(surface))
        } else { self.hardware.set_surface(None) }
    }
    /// Reads the original renderer geometry width.
    pub fn width(&self) -> i32 { self.geometry.lock().unwrap_or_else(std::sync::PoisonError::into_inner).width }
    /// Reads the original renderer geometry height.
    pub fn height(&self) -> i32 { self.geometry.lock().unwrap_or_else(std::sync::PoisonError::into_inner).height }
    /// Original width/height and insets commit before RootNode bounds/light.
    /// # Safety
    /// Same serialized renderer staging caller and shared AttachInfo/Display roots.
    pub unsafe fn setup(&self, width: i32, height: i32, attach: &crate::native_view::AttachInfo,
        insets: Option<&crate::native_rect::Rect>) -> Result<(), CallbackFailure> {
        {
            let mut geometry = self.geometry.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            geometry.width = width;
            geometry.height = height;
        }
        let has_insets = insets.map_or(false, |rect|
            rect.left != 0 || rect.right != 0 || rect.top != 0 || rect.bottom != 0);
        let geometry = {
            let mut geometry = self.geometry.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if has_insets {
                let insets = insets.unwrap();
                geometry.inset_left = insets.left;
                geometry.inset_top = insets.top;
                geometry.surface_width = width.wrapping_add(insets.left).wrapping_add(insets.right);
                geometry.surface_height = height.wrapping_add(insets.top).wrapping_add(insets.bottom);
            } else {
                geometry.inset_left = 0;
                geometry.inset_top = 0;
                geometry.surface_width = width;
                geometry.surface_height = height;
            }
            *geometry
        };
        if has_insets { self.hardware.set_opaque(false); }
        self.hardware.root_node().set_bounds(geometry.inset_left.wrapping_neg(),
            geometry.inset_top.wrapping_neg(), geometry.surface_width, geometry.surface_height);
        self.set_light_center(attach)
    }
    /// # Safety
    /// Same original UI renderer caller, retaining this renderer through native work.
    pub unsafe fn allocate_buffers(&self) { self.hardware.allocate_buffers(); }
    /// # Safety
    /// Same serialized renderer/UI owner; this is not RT retirement.
    pub unsafe fn set_stopped(&self, stopped: bool) { self.hardware.set_stopped(stopped); }
    /// # Safety
    /// Original UI rendering owner, not a reentrant RT callback.
    pub unsafe fn fence(&self) { self.hardware.fence(); }
    /// Sets the same HardwareRenderer's original target HDR/SDR ratio.
    /// # Safety
    /// Use the original serialized UI renderer caller and retain this same renderer
    /// and native proxy through the call. Callback registrations must keep their
    /// actual enclosing sources through native replacement, execution and release;
    /// an RT callback does not gain permission to synchronously fence this proxy.
    pub unsafe fn set_target_hdr_sdr_ratio(&self, ratio: f32) {
        self.hardware.set_target_hdr_sdr_ratio(ratio);
    }
    /// Requests the original proxy's next forced draw.
    /// # Safety
    /// Use the original serialized UI renderer caller and retain this same renderer
    /// and native proxy through the call. Callback registrations must keep their
    /// actual enclosing sources through native replacement, execution and release;
    /// an RT callback does not gain permission to synchronously fence this proxy.
    pub unsafe fn force_draw_next_frame(&self) { self.hardware.force_draw_next_frame(); }
    /// # Safety
    /// Same original main renderer caller, not merely an Arc-safe reference.
    pub unsafe fn load_system_properties(&self) -> bool {
        let changed = self.hardware.load_system_properties();
        if changed { self.invalidate_root(); }
        changed
    }
    /// Marks the original root display list for update.
    pub fn invalidate_root(&self) { self.root_node_needs_update.store(true, Ordering::Relaxed); }
    /// # Safety
    /// Same serialized original main caller; no draw is issued here.
    pub unsafe fn notify_frame_pending(&self) { self.hardware.notify_frame_pending(); }
    /// Original notifyExpensiveFrame override, gated by this renderer's enabled state.
    /// # Safety
    /// Same serialized hierarchy/UI renderer caller, retaining this renderer
    /// and its original proxy through the native queue notification.
    pub unsafe fn notify_expensive_frame(&self) {
        if self.is_enabled() { self.hardware.notify_expensive_frame(); }
    }
    /// Original override only calls super for this renderer's live enabled field.
    /// # Safety
    /// Use the original serialized UI renderer caller and retain this same renderer
    /// and native proxy through the call. Callback registrations must keep their
    /// actual enclosing sources through native replacement, execution and release;
    /// an RT callback does not gain permission to synchronously fence this proxy.
    pub unsafe fn notify_callback_pending(&self) {
        if self.is_enabled() { self.hardware.notify_callback_pending(); }
    }

    /// Appends the same callback to the original next-frame list for draw-time consumption.
    pub fn register_rt_frame_callback(&self, callback: Arc<dyn crate::native_hardware_renderer::FrameDrawingCallback>) {
        self.next_rt_frame_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(Vec::new).push(callback);
    }
    /// Installs the original frame callback in the same HardwareRenderer slot.
    /// # Safety
    /// Use the original serialized UI renderer caller and retain this same renderer
    /// and native proxy through the call. Callback registrations must keep their
    /// actual enclosing sources through native replacement, execution and release;
    /// an RT callback does not gain permission to synchronously fence this proxy.
    pub unsafe fn set_frame_callback(&self, callback: Option<Arc<dyn crate::native_hardware_renderer::FrameDrawingCallback>>) {
        self.hardware.set_frame_callback(callback);
    }
    /// Original updateRootDisplayList's consume point: after the actual
    /// View.updateDisplayListIfDirty and before onPostDraw. Registration does
    /// not eagerly install or consume a frame callback.
    unsafe fn consume_next_rt_frame_callbacks(&self) {
        let callbacks = self.next_rt_frame_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some(callbacks) = callbacks {
            self.hardware.set_frame_callback(Some(Arc::new(FrameCallbacks { callbacks })));
        }
    }

    unsafe fn update_root_display_list(&self, view: &crate::native_view::ViewReference, callbacks: &dyn DrawCallbacks)
        -> Result<(), CallbackFailure> {
        native_trace_client::trace_begin(1 << 3, Some("Record View#draw()"));
        view.view().prepare_tree_display_list();
        view.with_read(|read| read.update_display_list())?;
        view.view().finish_tree_display_list();
        self.consume_next_rt_frame_callbacks();
        let node = self.hardware.root_node();
        if self.root_node_needs_update.load(Ordering::Relaxed) || !node.has_display_list() {
            let geometry = *self.geometry.lock().unwrap_or_else(|e| e.into_inner());
            let canvas = node.begin_recording(geometry.surface_width, geometry.surface_height)?;
            let body = (|| {
                let save_count = canvas.save();
                canvas.translate(geometry.inset_left as f32, geometry.inset_top as f32);
                callbacks.on_pre_draw(&canvas)?;
                canvas.enable_z(true);
                let node = view.with_read(|read| read.update_display_list())?;
                canvas.draw_render_node(Some(&node))?;
                canvas.enable_z(false);
                callbacks.on_post_draw(&canvas)?;
                canvas.restore_to_count(save_count)?;
                self.root_node_needs_update.store(false, Ordering::Relaxed);
                Ok(())
            })();
            self.hardware.root_node().end_recording()?;
            body?;
        }
        // Original Trace end is normal-only, not added to a failure finally.
        native_trace_client::trace_end(1 << 3);
        Ok(())
    }
    /// Original draw: mark the actual Root, record its concrete hierarchy,
    /// register pending nodes, populate the same Choreographer frame and draw.
    /// # Safety
    /// Original UI renderer owner retains this whole View/Root/image and all
    /// escaping RT/BLAST callback sources through sync and failure propagation.
    pub unsafe fn draw(&self, view: Option<&crate::native_view::ViewReference>, attach: &crate::native_view::AttachInfo,
        callbacks: &dyn DrawCallbacks) -> Result<(), CallbackFailure> {
        let root = attach.view_root()?.ok_or_else(|| CallbackFailure::new(
            PendingOverlayOperation("released actual Root during renderer draw")))?;
        let result = (|| {
        root.mark_draw_start();
        let view = view.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.update_root_display_list(view, callbacks)?;
        let count = attach.fields.lock().unwrap_or_else(|e| e.into_inner()).pending_animating_render_nodes.as_ref()
            .map(Vec::len);
        if let Some(count) = count {
            for index in 0..count {
                let node = attach.fields.lock().unwrap_or_else(|e| e.into_inner()).pending_animating_render_nodes.as_ref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?[index].clone();
                self.hardware.register_animating_render_node(&node);
            }
            let retired = {
                let mut fields = attach.fields.lock().unwrap_or_else(|e| e.into_inner());
                // Original clear before null; retire every same node outside storage lock.
                let retired = fields.pending_animating_render_nodes.as_mut()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.drain(..).collect::<Vec<_>>();
                fields.pending_animating_render_nodes = None;
                retired
            };
            drop(retired);
        }
        let frame = root.updated_frame_info();
        // Original JNI copies the same array before sync. No field guard spans
        // the native operation or its real callbacks/final source release.
        let frame = crate::native_frame_info::FrameInfo { frame_info: frame.lock().unwrap_or_else(|e| e.into_inner()).frame_info };
        let result = self.hardware.sync_and_draw_frame(&frame)?;
        if result & 2 != 0 {
            let _written = native_log_println::println(5, &"OpenGLRenderer".to_utf16_vec(),
                &"Surface lost, forcing relayout".to_utf16_vec());
            root.force_relayout_after_surface_loss()?;
        }
        if result & 1 != 0 { root.invalidate_after_draw()?; }
        Ok(())
        })();
        // Preserve this exact AttachInfo Root pair across callback failure,
        // independently of a later View/AttachInfo field replacement.
        result
    }

    /// Original hierarchy virtual destruction before HardwareRenderer.clearContent.
    /// # Safety
    /// The original main caller retains the full hierarchy/component/image.
    pub unsafe fn destroy_hardware_resources(&self, view: Option<&crate::native_view::ViewReference>)
        -> Result<(), CallbackFailure> {
        let view = view.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        view.allocation()?.destroy_hardware_resources()?;
        self.hardware.clear_content();
        Ok(())
    }

    /// Original super -> provider.control -> provider.queue -> callback update.
    /// # Safety
    /// Original renderer owner retains both objects through the native handoff.
    pub unsafe fn set_surface_control(&self, control: Option<Arc<SurfaceControl>>,
        blast: Option<Arc<crate::native_blast_buffer_queue::BLASTBufferQueue>>)
        -> Result<(), CallbackFailure> {
        self.hardware.set_surface_control(control.as_deref());
        self.overlay_provider.set_surface_control(control)?;
        self.overlay_provider.set_blast(blast);
        let should_enable = self.overlay_provider.should_enable();
        if should_enable != self.webview_overlays_enabled.load(Ordering::Relaxed) {
            self.webview_overlays_enabled.store(should_enable, Ordering::Relaxed);
            if should_enable {
                self.hardware.set_a_surface_transaction_callback(Some(self.overlay_provider.clone()));
                self.hardware.set_prepare_surface_control_for_webview_callback(Some(self.overlay_provider.clone()));
            } else {
                self.hardware.set_a_surface_transaction_callback(None);
                self.hardware.set_prepare_surface_control_for_webview_callback(None);
            }
        }
        Ok(())
    }
}

struct FrameCallbacks { callbacks: Vec<Arc<dyn crate::native_hardware_renderer::FrameDrawingCallback>> }
impl crate::native_hardware_renderer::FrameDrawingCallback for FrameCallbacks {
    unsafe fn on_frame_draw(&self, result: i32, frame: i64)
        -> Result<Option<Arc<dyn crate::native_hardware_renderer::FrameCommitCallback>>, CallbackFailure> {
        let mut commits = Vec::new();
        for callback in &self.callbacks {
            if let Some(commit) = callback.on_frame_draw(result, frame)? { commits.push(commit); }
        }
        if commits.is_empty() { Ok(None) } else { Ok(Some(Arc::new(FrameCommits { callbacks: commits }))) }
    }
    fn source_roots(&self) -> Result<Vec<native_application_abi::SourceLease>, CallbackFailure> {
        let mut sources = Vec::new();
        for callback in &self.callbacks {
            match callback.source_roots() {
                Ok(roots) => sources.extend(roots),
                Err(error) => return Err(error.clone()),
            }
        }
        Ok(sources)
    }
}
struct FrameCommits { callbacks: Vec<Arc<dyn crate::native_hardware_renderer::FrameCommitCallback>> }
impl crate::native_hardware_renderer::FrameCommitCallback for FrameCommits {
    unsafe fn on_frame_commit(&self, produced: bool) -> Result<(), CallbackFailure> {
        for callback in &self.callbacks { callback.on_frame_commit(produced)?; }
        Ok(())
    }
    fn source_roots(&self) -> Result<Vec<native_application_abi::SourceLease>, CallbackFailure> {
        let mut sources = Vec::new();
        for callback in &self.callbacks {
            match callback.source_roots() {
                Ok(roots) => sources.extend(roots),
                Err(error) => return Err(error.clone()),
            }
        }
        Ok(sources)
    }
}

#[derive(Debug)]
struct PendingOverlayOperation(&'static str);
impl std::fmt::Display for PendingOverlayOperation {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Native ThreadedRenderer future overlay operation not paired: {}", self.0)
    }
}
impl std::error::Error for PendingOverlayOperation {}

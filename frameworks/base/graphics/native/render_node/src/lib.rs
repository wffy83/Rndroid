// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! RenderNode's original constructor and AnimationHost field. HWUI owns the native object;
//! this Framework value never copies RenderNode/RenderThread state or creates a renderer.
#![deny(missing_docs)]

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_render_node;
#[cfg(not(native_framework_libcore))]
extern crate native_canvas;
#[cfg(not(native_framework_libcore))]
extern crate native_canvas_property;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_outline;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_paint;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::SourceLease;
use native_handler_runtime::CallbackFailure;
use std::sync::Mutex;
mod sdk;
mod recording_canvas;
mod recording_state;
mod position_listener;
pub use position_listener::{PositionUpdateListener, StretchUpdate};
pub mod canvas;
pub use crate::native_canvas::CanvasBitmap;
pub use recording_canvas::{RecordingCanvas, RecordingCanvasReference};
impl crate::native_canvas::CanvasRenderNode for RenderNode{
    unsafe fn native_render_node(&self)->*mut c_void{self.borrowed_native_handle()}
}
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{Arc, Weak};

#[repr(C)]
/// One original HWUI constructor result, transferred at the same-platform Rust/C++ boundary.
pub struct NativeInstance {
    /// Same original HWUI RenderNode with one transferred incStrong(0) obligation.
    pub data: *mut c_void,
    /// Resident HWUI finalizer of that obligation. If `retire_fields` is true,
    /// it completes this same node's explicit tree retirement before decStrong;
    /// a non-null result transfers its one owned callback failure to the caller.
    pub release: unsafe extern "C" fn(*mut c_void, bool) -> *mut c_void,
    /// Binds this same freshly constructed native node to its private Weak field handle.
    /// Only adopt/create may call it, before any native holder can be published.
    pub bind_data: unsafe extern "C" fn(*mut c_void, *const c_void, *const c_void),
}
extern "C" {
    fn native_render_node_set_layer_type(node: *mut c_void, layer_type: i32) -> bool;
    fn native_render_node_set_layer_paint(node: *mut c_void, paint: *const c_void) -> bool;
    fn native_render_node_get_translation_x(node: *mut c_void) -> f32;
    fn native_render_node_get_translation_y(node: *mut c_void) -> f32;
    fn native_render_node_set_translation_z(node: *mut c_void, value: f32) -> bool;
    fn native_render_node_get_rotation(node: *mut c_void) -> f32;
    fn native_render_node_set_rotation(node: *mut c_void, value: f32) -> bool;
    fn native_render_node_get_rotation_x(node: *mut c_void) -> f32;
    fn native_render_node_set_rotation_x(node: *mut c_void, value: f32) -> bool;
    fn native_render_node_get_rotation_y(node: *mut c_void) -> f32;
    fn native_render_node_set_rotation_y(node: *mut c_void, value: f32) -> bool;
    fn native_render_node_get_scale_x(node: *mut c_void) -> f32;
    fn native_render_node_set_scale_x(node: *mut c_void, value: f32) -> bool;
    fn native_render_node_get_scale_y(node: *mut c_void) -> f32;
    fn native_render_node_set_scale_y(node: *mut c_void, value: f32) -> bool;
    fn native_render_node_get_pivot_x(node: *mut c_void) -> f32;
    fn native_render_node_set_pivot_x(node: *mut c_void, value: f32) -> bool;
    fn native_render_node_get_pivot_y(node: *mut c_void) -> f32;
    fn native_render_node_set_pivot_y(node: *mut c_void, value: f32) -> bool;
    fn native_render_node_is_pivot_explicitly_set(node: *mut c_void) -> bool;
    fn native_render_node_set_spot_shadow_color(node: *mut c_void, color: i32) -> bool;
    fn native_render_node_set_ambient_shadow_color(node: *mut c_void, color: i32) -> bool;
    fn native_render_node_new(name: *const u16, length: usize, present: bool) -> NativeInstance;
    fn native_render_node_get_elevation(node: *mut c_void) -> f32;
    fn native_render_node_get_translation_z(node: *mut c_void) -> f32;
    fn native_render_node_set_elevation(node: *mut c_void, elevation: f32) -> bool;
    fn native_render_node_get_clip_to_outline(node: *mut c_void) -> bool;
    fn native_render_node_set_clip_to_outline(node: *mut c_void, clip: bool) -> bool;
    fn native_render_node_set_alpha(node: *mut c_void, alpha: f32) -> bool;
    fn native_render_node_set_clip_to_bounds(node: *mut c_void, clip: bool) -> bool;
    // ABI-INTEROP: android_view_RenderNode_setClipBounds, android_view_RenderNode_setClipBoundsEmpty
    fn native_render_node_set_clip_rect(node:*mut c_void,present:bool,left:i32,top:i32,right:i32,bottom:i32)->bool;
    fn native_render_node_set_bounds(node: *mut c_void, left: i32, top: i32, right: i32, bottom: i32) -> bool;
    fn native_render_node_offset_top_bottom(node:*mut c_void,offset:i32)->bool;
    fn native_render_node_offset_left_right(node:*mut c_void,offset:i32)->bool;
    fn native_render_node_set_force_dark_allowed(node: *mut c_void, allow: bool) -> bool;
    fn native_render_node_get_width(node: *mut c_void) -> i32;
    fn native_render_node_get_left(node: *mut c_void) -> i32;
    fn native_render_node_get_top(node: *mut c_void) -> i32;
    fn native_render_node_stretch(node: *mut c_void, x: f32, y: f32, width: f32, height: f32) -> bool;
    fn native_render_node_get_height(node: *mut c_void) -> i32;
    fn native_render_node_set_outline_none(node: *mut c_void) -> bool;
    fn native_render_node_set_outline_empty(node: *mut c_void) -> bool;
    // ABI-INTEROP: android_view_RenderNode_setOutlinePath
    fn native_render_node_set_outline_path(node:*mut c_void,path:*mut c_void,alpha:f32)->bool;
    fn native_render_node_set_outline_round_rect(node: *mut c_void,
        left: i32, top: i32, right: i32, bottom: i32, radius: f32, alpha: f32) -> bool;
    fn native_render_node_discard_display_list(node: *mut c_void) -> *mut c_void;
    fn native_render_node_force_end_animators(node: *mut c_void);
    fn native_render_node_has_display_list(node: *mut c_void) -> bool;
    fn native_render_node_clear_stretch(node: *mut c_void) -> bool;
    fn native_render_node_set_overlapping(node: *mut c_void, value: bool) -> bool;
    fn native_render_node_has_identity_matrix(node: *mut c_void) -> bool;
    fn native_render_node_clear_animation_matrix(node: *mut c_void) -> bool;
    fn native_render_node_map_points(node: *mut c_void, points: *mut f32, count: usize);
    fn native_render_node_map_rect(node: *mut c_void, rectangle: *mut f32);
    // ABI-INTEROP: android_view_RenderNode_getTransformMatrix
    fn native_render_node_get_matrix(node: *mut c_void, matrix: usize);
    fn native_render_node_get_inverse_matrix(node: *mut c_void, matrix: usize);
    fn native_render_node_set_usage_hint(node: *mut c_void, hint: i32);
    fn native_render_node_set_project_backwards(node: *mut c_void, project: bool) -> bool;
    fn native_render_node_set_projection_receiver(node: *mut c_void, receive: bool) -> bool;
    fn native_render_node_set_translation_x(node: *mut c_void, value: f32) -> bool;
    fn native_render_node_set_translation_y(node: *mut c_void, value: f32) -> bool;
}
struct NativeNode {
    data: NonNull<c_void>,
    release: unsafe extern "C" fn(*mut c_void, bool) -> *mut c_void,
    fields: std::mem::ManuallyDrop<Arc<NativeNodeData>>,
}
// The node's existing listener-data allocation, separated from its native strong.
// It contains neither a native-node lease nor an AnimationHost/View/recording root.
// A native holder can retain these same fields without introducing a back-edge
// from this allocation to its physical C++ RenderNode.
struct NativeNodeData {
    position_listener: Mutex<Option<Arc<position_listener::Composite>>>,
}
type RetireNativeData = unsafe extern "C" fn(*mut c_void, *mut c_void);
#[repr(C)]
struct NativeNodeDataOps {
    release_weak: unsafe extern "C" fn(*const c_void),
    acquire: unsafe extern "C" fn(*const c_void) -> *const c_void,
    release: unsafe extern "C" fn(*const c_void, *mut c_void, *mut c_void, RetireNativeData),
}
static NATIVE_NODE_DATA_OPS: NativeNodeDataOps = NativeNodeDataOps {
    release_weak: release_native_data_weak,
    acquire: acquire_native_data,
    release: release_native_data,
};
// ABI-INTEROP: RenderNode::~RenderNode
unsafe extern "C" fn release_native_data_weak(raw: *const c_void) {
    drop(Weak::from_raw(raw.cast::<NativeNodeData>()));
}
// ABI-INTEROP: RenderNodeDrawable::RenderNodeDrawable
unsafe extern "C" fn acquire_native_data(raw: *const c_void) -> *const c_void {
    let weak = std::mem::ManuallyDrop::new(Weak::from_raw(raw.cast::<NativeNodeData>()));
    weak.upgrade().map_or(std::ptr::null(), |data| Arc::into_raw(data).cast())
}
// ABI-INTEROP: RenderNode::~RenderNode, CanvasContext::~CanvasContext
unsafe extern "C" fn release_native_data(raw: *const c_void, node: *mut c_void,
    result: *mut c_void, retire: RetireNativeData) {
    let data = Arc::from_raw(raw.cast::<NativeNodeData>());
    if let Some(data) = Arc::into_inner(data) {
        // The actual C++ holder still owns its original native strong. Keep these
        // fields alive through child-parent/lost callbacks and their result RETURN.
        // No extra native strong, error slot, graph walk or owning View is acquired.
        retire(node, result);
        drop(data);
    }
}
impl NativeNode {
    unsafe fn from_instance(instance: NativeInstance) -> Arc<Self> {
        let data = NonNull::new(instance.data).expect("original HWUI RenderNode constructor");
        let fields = Arc::new(NativeNodeData { position_listener: Mutex::new(None) });
        (instance.bind_data)(data.as_ptr(), Weak::into_raw(Arc::downgrade(&fields)).cast(),
            (&NATIVE_NODE_DATA_OPS as *const NativeNodeDataOps).cast());
        Arc::new(Self { data, release: instance.release, fields: std::mem::ManuallyDrop::new(fields) })
    }
}
// Only a strong-reference lease crosses threads. Staging-property operations below are unsafe
// and preserve the original caller's serialization; this lease does not add a second state/lock.
unsafe impl Send for NativeNode {}
unsafe impl Sync for NativeNode {}
impl Drop for NativeNode {
    fn drop(&mut self) {
        unsafe {
            // Every actual C++ long holder owns the SAME fields beside its sp.
            // into_inner arbitrates only their actual data ownership, never C++
            // refcounts. A unique value stays alive through the native finalizer.
            let fields = std::mem::ManuallyDrop::take(&mut self.fields);
            let fields = Arc::into_inner(fields);
            let failure = (self.release)(self.data.as_ptr(), fields.is_some());
            drop(fields);
            if !failure.is_null() {
                finish_final_retirement(clean_finalizer_failure(
                    CallbackFailure::from_owned_handle(failure)));
            }
        }
    }
}

unsafe fn original_operation_result(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
}

// The NAR finalizers of RenderNode and RecordingCanvas originally ran under
// Cleaner.clean. A primary callback failure first follows that same owner:
// capture/Description -> same cause -> whole print -> successful exit(1).
// The returned error is ONLY failure of that diagnostic, never the primary.
unsafe fn clean_finalizer_failure(failure: CallbackFailure) -> Result<(), CallbackFailure> {
    match native_core_oj::native_sun_misc_cleaner::failed_native(failure.into_uncaught()) {
        Some(secondary) => Err(CallbackFailure::from_uncaught(secondary)),
        None => Ok(()),
    }
}

// Limited Native lifetime difference for the TWO actual nonreturning RAII
// finalizers below (NativeNode::drop and RecordingCanvas::drop). A Java daemon
// could rethrow a secondary Cleaner diagnostic failure after logE; an arbitrary
// Native/APP Reference.release has no Result and may retain an outer owner lock.
// Explicit Canvas.release propagates the same secondary error. UI/RT operations
// never use this disposition: they return/report their own completed result.
// Here all native/data retirement has returned, the secondary owned payload is
// released once, then the existing Rust process fatal terminates on this SAME
// thread. No business uncaught/AM callback, output retry, TLS slot or RT hop runs.
unsafe fn finish_final_retirement(result: Result<(), CallbackFailure>) {
    if let Err(secondary) = result {
        drop(secondary);
        std::process::abort();
    }
}

/// Original ViewAnimationHostBridge identity, stored by the hidden create constructor.
/// These reached lifetime/isAttached capabilities do not imply that either animation
/// registration method or any renderer operation has been implemented.
pub trait AnimationHost: Send + Sync {
    /// Retains the same physical View and its Context/component release code for a node lease.
    /// RenderNode does not consume or recursively retain the View's unrelated field graph.
    /// A dead internal Weak is an original-object loss, not a successful detached View.
    fn retain_view_root(&self) -> Result<SourceLease, CallbackFailure>;
    /// Reads the actual View.mAttachInfo state; the constructor never invokes this callback.
    fn is_attached(&self) -> Result<bool, CallbackFailure>;
    /// Original ViewAnimationHostBridge forwarding to this same attached Root.
    /// # Safety
    /// Animator borrows a live mature HWUI PropertyValuesAnimatorSet; caller
    /// retains its original AVD and the host's physical View pin through registration
    /// on the UI staging owner.
    unsafe fn register_vector_drawable_animator(&self, animator: *mut c_void)
        -> Result<(), CallbackFailure>;
}

/// The single original AnimationHost field, not a new callback registry.
#[derive(Clone)]
pub struct AnimationHostReference(Arc<dyn AnimationHost>);
impl AnimationHostReference {
    /// Retains the caller's same bridge. Its internal View link must not create a strong cycle.
    pub fn new(host: Arc<dyn AnimationHost>) -> Self { Self(host) }
}

/// Original RenderNode value, with one native strong-reference obligation and its own host.
/// Cloning retains that same native allocation/host edge, never copies staging state.
#[derive(Clone)]
pub struct RenderNode {
    native: Arc<NativeNode>,
    animation_host: Option<AnimationHostReference>,
    current_recording_canvas: Arc<Mutex<Option<Arc<RecordingCanvas>>>>,
}
// The original Canvas.mNode inward identity. An active/escaping Canvas carries
// its independent same-node lease; its resident field must not root its own
// RenderNode.currentRecordingCanvas slot into an uncollectable Native cycle.
#[derive(Clone)]
struct RenderNodeBinding {
    native: Weak<NativeNode>,
    animation_host: Option<AnimationHostReference>,
    current: Weak<Mutex<Option<Arc<RecordingCanvas>>>>,
}
/// Original WeakReference to the same RenderNode allocation, without a new object.
#[derive(Clone)]
pub struct RenderNodeWeak(Option<RenderNodeBinding>);
impl std::fmt::Debug for RenderNodeWeak {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_tuple("RenderNodeWeak").field(&self.0.as_ref().map(|node| node.native.as_ptr())).finish()
    }
}
impl RenderNodeWeak {
    /// Original non-null WeakReference wrapper holding a null referent.
    pub fn null() -> Self { Self(None) }
    /// Promotes the same allocation when the original node owner remains alive.
    pub fn upgrade(&self) -> Option<RenderNode> { self.0.as_ref().and_then(RenderNodeBinding::rooted) }
}
impl RenderNodeBinding {
    fn rooted(&self) -> Option<RenderNode> {
        Some(RenderNode { native: self.native.upgrade()?, animation_host: self.animation_host.clone(),
            current_recording_canvas: self.current.upgrade()? })
    }
}
impl RenderNode {
    /// Original RenderNode.setLayerType on this same HWUI staging object.
    /// # Safety
    /// Same serialized staging owner; caller validated the original LayerType range.
    pub unsafe fn set_layer_type(&self, layer_type: i32) -> bool {
        native_render_node_set_layer_type(self.native.data.as_ptr(), layer_type)
    }
    /// Original nullable setLayerPaint, refreshing that same Paint before native value capture.
    /// # Safety
    /// Same serialized RenderNode/Paint owner and retained actual Paint.
    pub unsafe fn set_layer_paint(&self,paint:Option<&crate::native_graphics_paint::SharedPaint>)
        ->Result<bool,native_handler_runtime::CallbackFailure> {
        let paint = paint.map(|paint| paint.borrow_native()).transpose()?;
        let peer = paint.as_ref().map_or(std::ptr::null(), |paint| paint.as_ptr());
        Ok(native_render_node_set_layer_paint(self.native.data.as_ptr(),peer))
    }
    /// Original RenderNode TranslationX getter on the same mature staging object.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn get_translation_x(&self) -> f32 { native_render_node_get_translation_x(self.native.data.as_ptr()) }
    /// Original RenderNode TranslationY getter on the same mature staging object.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn get_translation_y(&self) -> f32 { native_render_node_get_translation_y(self.native.data.as_ptr()) }
    /// Original RenderNode TranslationZ setter, preserving its changed-only dirty bits.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn set_translation_z(&self, value: f32) -> bool { native_render_node_set_translation_z(self.native.data.as_ptr(), value) }
    /// Original RenderNode Rotation getter on the same mature staging object.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn get_rotation(&self) -> f32 { native_render_node_get_rotation(self.native.data.as_ptr()) }
    /// Original RenderNode Rotation setter, preserving its changed-only dirty bits.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn set_rotation(&self, value: f32) -> bool { native_render_node_set_rotation(self.native.data.as_ptr(), value) }
    /// Original RenderNode RotationX getter on the same mature staging object.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn get_rotation_x(&self) -> f32 { native_render_node_get_rotation_x(self.native.data.as_ptr()) }
    /// Original RenderNode RotationX setter, preserving its changed-only dirty bits.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn set_rotation_x(&self, value: f32) -> bool { native_render_node_set_rotation_x(self.native.data.as_ptr(), value) }
    /// Original RenderNode RotationY getter on the same mature staging object.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn get_rotation_y(&self) -> f32 { native_render_node_get_rotation_y(self.native.data.as_ptr()) }
    /// Original RenderNode RotationY setter, preserving its changed-only dirty bits.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn set_rotation_y(&self, value: f32) -> bool { native_render_node_set_rotation_y(self.native.data.as_ptr(), value) }
    /// Original RenderNode ScaleX getter on the same mature staging object.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn get_scale_x(&self) -> f32 { native_render_node_get_scale_x(self.native.data.as_ptr()) }
    /// Original RenderNode ScaleX setter, preserving its changed-only dirty bits.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn set_scale_x(&self, value: f32) -> bool { native_render_node_set_scale_x(self.native.data.as_ptr(), value) }
    /// Original RenderNode ScaleY getter on the same mature staging object.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn get_scale_y(&self) -> f32 { native_render_node_get_scale_y(self.native.data.as_ptr()) }
    /// Original RenderNode ScaleY setter, preserving its changed-only dirty bits.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn set_scale_y(&self, value: f32) -> bool { native_render_node_set_scale_y(self.native.data.as_ptr(), value) }
    /// Original RenderNode PivotX getter on the same mature staging object.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn get_pivot_x(&self) -> f32 { native_render_node_get_pivot_x(self.native.data.as_ptr()) }
    /// Original RenderNode PivotX setter, preserving its changed-only dirty bits.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn set_pivot_x(&self, value: f32) -> bool { native_render_node_set_pivot_x(self.native.data.as_ptr(), value) }
    /// Original RenderNode PivotY getter on the same mature staging object.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn get_pivot_y(&self) -> f32 { native_render_node_get_pivot_y(self.native.data.as_ptr()) }
    /// Original RenderNode PivotY setter, preserving its changed-only dirty bits.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn set_pivot_y(&self, value: f32) -> bool { native_render_node_set_pivot_y(self.native.data.as_ptr(), value) }
    /// Original RenderNode explicit-pivot flag, not a coordinate-value heuristic.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn is_pivot_explicitly_set(&self) -> bool { native_render_node_is_pivot_explicitly_set(self.native.data.as_ptr()) }
    /// Original RenderNode spot shadow color on this same HWUI object.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn set_spot_shadow_color(&self, color: i32) -> bool { native_render_node_set_spot_shadow_color(self.native.data.as_ptr(), color) }
    /// Original RenderNode ambient shadow color on this same HWUI object.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn set_ambient_shadow_color(&self, color: i32) -> bool { native_render_node_set_ambient_shadow_color(self.native.data.as_ptr(), color) }
    /// Retains the original weak node identity used by the AVD's last-seen target.
    pub fn downgrade(&self) -> RenderNodeWeak { RenderNodeWeak(Some(self.inward_binding())) }
    /// Original background usage hint, on this same mature node.
    /// # Safety
    /// Same original serialized staging owner.
    pub unsafe fn set_background_usage(&self) {
        native_render_node_set_usage_hint(self.native.data.as_ptr(), 1);
    }
    /// Original projection staging flag and changed-only GENERIC dirty bit.
    /// # Safety
    /// Same original serialized staging owner.
    pub unsafe fn set_project_backwards(&self, value: bool) -> bool {
        native_render_node_set_project_backwards(self.native.data.as_ptr(), value)
    }
    /// Original projection-receiver staging flag.
    /// # Safety
    /// Same original serialized staging owner.
    pub unsafe fn set_projection_receiver(&self, value: bool) -> bool {
        native_render_node_set_projection_receiver(self.native.data.as_ptr(), value)
    }
    /// Original X translation and changed-only TRANSLATION_X/X dirty bits.
    /// # Safety
    /// Same original serialized staging owner.
    pub unsafe fn set_translation_x(&self, value: f32) -> bool {
        native_render_node_set_translation_x(self.native.data.as_ptr(), value)
    }
    /// Original Y translation and changed-only TRANSLATION_Y/Y dirty bits.
    /// # Safety
    /// Same original serialized staging owner.
    pub unsafe fn set_translation_y(&self, value: f32) -> bool {
        native_render_node_set_translation_y(self.native.data.as_ptr(), value)
    }
    /// Original matrix query first updates the same staging matrix.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn has_identity_matrix(&self) -> bool {
        native_render_node_has_identity_matrix(self.native.data.as_ptr())
    }
    /// Original getTransformMatrix writes the same caller-owned Matrix object.
    /// # Safety
    /// Same serialized View/node staging owner; matrix is mutably borrowed for the call.
    pub unsafe fn get_matrix(&self, matrix: &mut crate::native_graphics_matrix_client::Matrix) {
        native_render_node_get_matrix(self.native.data.as_ptr(), matrix.native_handle_for_render_node());
    }
    /// Original getInverseMatrix uses the same staging transform, with identity on singular input.
    /// # Safety
    /// Same serialized RenderNode/Matrix owner; neither native handle escapes.
    pub unsafe fn get_inverse_matrix(&self, matrix: &mut crate::native_graphics_matrix_client::Matrix) {
        native_render_node_get_inverse_matrix(self.native.data.as_ptr(), matrix.native_handle_for_render_node());
    }

    /// Original current staging getMatrix/mapPoints on the same mature SkMatrix.
    /// # Safety
    /// Same retained View/node staging owner; points contains complete x/y pairs.
    pub unsafe fn map_points_for_view(&self, points: &mut [[f32; 2]]) {
        native_render_node_map_points(self.native.data.as_ptr(), points.as_mut_ptr().cast(), points.len());
    }
    /// Original current staging getMatrix/mapRect, mapping all four corners.
    /// # Safety
    /// Same retained View/node staging owner and four writable rectangle coordinates.
    pub unsafe fn map_rect_for_view(&self, rectangle: &mut [f32; 4]) {
        native_render_node_map_rect(self.native.data.as_ptr(), rectangle.as_mut_ptr());
    }
    /// Original null animation-matrix assignment on the same staging properties.
    /// # Safety
    /// Same original serialized View/node staging owner.
    pub unsafe fn clear_animation_matrix(&self) -> bool {
        native_render_node_clear_animation_matrix(self.native.data.as_ptr())
    }
    /// Original same-node stretch reset before each recording, not a local flag.
    /// # Safety
    /// Same original serialized node staging owner.
    pub unsafe fn clear_stretch(&self) -> bool { native_render_node_clear_stretch(self.native.data.as_ptr()) }
    /// Original staging left position.
    /// # Safety
    /// Same serialized staging owner and retained native node.
    pub unsafe fn left(&self) -> i32 { native_render_node_get_left(self.native.data.as_ptr()) }
    /// Original staging top position.
    /// # Safety
    /// Same serialized staging owner and retained native node.
    pub unsafe fn top(&self) -> i32 { native_render_node_get_top(self.native.data.as_ptr()) }
    /// Original stretch merge and GENERIC dirtiness, on the same HWUI node.
    /// # Safety
    /// Same serialized staging owner and retained native node.
    pub unsafe fn stretch(&self, x: f32, y: f32, width: f32, height: f32) -> bool {
        native_render_node_stretch(self.native.data.as_ptr(), x, y, width, height)
    }

    /// Original staging overlap property and changed-only GENERIC dirty bit.
    /// # Safety
    /// Same original serialized node staging owner and actual node retained.
    pub unsafe fn set_has_overlapping_rendering(&self, value: bool) -> bool {
        native_render_node_set_overlapping(self.native.data.as_ptr(), value)
    }
    fn inward_binding(&self) -> RenderNodeBinding {
        RenderNodeBinding { native: Arc::downgrade(&self.native), animation_host: self.animation_host.clone(),
            current: Arc::downgrade(&self.current_recording_canvas) }
    }
    /// Original staging display-list release, separate from final node release.
    /// # Safety
    /// Same serialized original View/node staging owner with its component retained.
    pub unsafe fn discard_display_list(&self) -> Result<(), CallbackFailure> {
        original_operation_result(native_render_node_discard_display_list(self.native.data.as_ptr()))
    }
    /// Original AnimatorManager force-end operation on this same node.
    /// # Safety
    /// Same original serialized View staging caller and all actual callback roots.
    pub unsafe fn force_end_animators(&self) {
        native_render_node_force_end_animators(self.native.data.as_ptr());
    }
    /// Original RenderNode.setOutline nullable and mode dispatch. HWUI copies
    /// the supplied rectangle into this same node's staging properties.
    /// # Safety
    /// The same node remains retained on its original serialized staging owner.
    pub unsafe fn set_outline(&self, outline: Option<&crate::native_graphics_outline::Outline>)
        -> Result<bool, CallbackFailure> {
        let node = self.native.data.as_ptr();
        let Some(outline) = outline else { return Ok(native_render_node_set_outline_none(node)); };
        // Read only after the provider returned. This is the original value
        // copy into HWUI, not a second Outline/cache or a callback-spanning loan.
        outline.with_render_node_state(|outline,path|match outline.mode {
            0 => Ok(native_render_node_set_outline_empty(node)),
            1 => Ok(native_render_node_set_outline_round_rect(node, outline.rect.left,
                outline.rect.top, outline.rect.right, outline.rect.bottom,
                outline.radius, outline.alpha)),
            2 => Ok(native_render_node_set_outline_path(node,path
                .expect("MODE_PATH retains original Outline.mPath").as_native_handle(),outline.alpha)),
            _ => Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Unrecognized outline?".to_utf16_vec()))),
        })
    }
    /// Original RenderNode.adopt(nativePtr), used by HardwareRenderer's root-node constructor.
    /// No second native strong reference or AnimationHost is created by adopting the result.
    /// # Safety
    /// `native` is the fresh, not-yet-bound original HWUI constructor result,
    /// with exactly one constructor strong transferred here. Both resident
    /// functions belong to that SAME allocation; bind_data consumes its Weak
    /// once before publication, and release follows the documented fields/tree
    /// retirement and owned-failure contract through the complete RETURN.
    /// Component code is resident; this retains only the actual node data.
    pub unsafe fn adopt(native: NativeInstance) -> Self {
        Self {
            native: NativeNode::from_instance(native),
            animation_host: None,
            current_recording_canvas: Arc::new(Mutex::new(None)),
        }
    }

    /// Original mNativeRenderNode, borrowed only while this same node remains strongly retained.
    pub fn borrowed_native_handle(&self) -> *mut c_void { self.native.data.as_ptr() }

    /// Original public RenderNode(String); nullable names preserve the mature HWUI behavior.
    pub fn new(name: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        Self::create(name, None)
    }

    /// Original hidden create(name, same AnimationHost), sharing the public constructor body.
    /// Native construction/registration precedes the host assignment and never calls the host.
    pub fn create(name: Option<&[u16]>, host: Option<AnimationHostReference>)
        -> Result<Self, CallbackFailure> {
        let (data, length, present) = name.map_or((std::ptr::null(), 0, false),
            |name| (name.as_ptr(), name.len(), true));
        let native = unsafe { native_render_node_new(data, length, present) };
        // Original HWUI new/GetStringUTFChars are bionic-aborting allocations, not nullable
        // exception results. Do not invent OOME from a null/errno or a synthetic Status.
        let native = unsafe { NativeNode::from_instance(native) };
        Ok(Self { native, animation_host: host, current_recording_canvas: Arc::new(Mutex::new(None)) })
    }

    /// An outward native-node lease roots the original View/image only when a host exists.
    /// Acquire that root before publishing the lease; failure does not return a partial object.
    pub fn reference(&self) -> Result<RenderNodeReference, CallbackFailure> {
        let host_root = match &self.animation_host {
            Some(host) => Some(host.0.retain_view_root()?),
            None => None,
        };
        Ok(RenderNodeReference { native: self.native.clone(), _host_root: host_root })
    }

    /// Original isAttached field callback for a hidden-create node, retaining its View on call.
    /// A node constructed with the public constructor has no AnimationHost and is not attached.
    pub fn is_attached(&self) -> Result<bool, CallbackFailure> {
        match &self.animation_host {
            Some(host) => {
                let _root = host.0.retain_view_root()?;
                host.0.is_attached()
            }
            None => Ok(false),
        }
    }

    /// Original hidden registerVectorDrawableAnimator, including detached failure.
    /// # Safety
    /// Animator is the actual mature HWUI allocation, retained through this call.
    pub unsafe fn register_vector_drawable_animator(&self, animator: *mut c_void)
        -> Result<(), CallbackFailure> {
        if !self.is_attached()? {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Cannot start this animator on a detached view!".to_utf16_vec())));
        }
        let host = self.animation_host.as_ref().expect("attached RenderNode has AnimationHost");
        let _source = host.0.retain_view_root()?;
        host.0.register_vector_drawable_animator(animator)
    }

    /// Original RenderNode.getElevation, reading the same HWUI staging property.
    /// # Safety
    /// The caller must serialize staging-property access according to its original View thread.
    pub unsafe fn get_elevation(&self) -> f32 {
        native_render_node_get_elevation(self.native.data.as_ptr())
    }
    /// Original staging-properties translation Z, not a default/value copy in View.
    /// # Safety
    /// Original serialized RenderNode staging caller retains this same HWUI node.
    pub unsafe fn get_translation_z(&self) -> f32 {
        native_render_node_get_translation_z(self.native.data.as_ptr())
    }

    /// Original RenderNode.setElevation; marks Z dirty only when the native value changes.
    /// # Safety
    /// The caller must serialize staging-property access according to its original View thread.
    pub unsafe fn set_elevation(&self, elevation: f32) -> bool {
        native_render_node_set_elevation(self.native.data.as_ptr(), elevation)
    }

    /// Original RenderNode.getClipToOutline, reading the same staging outline flag.
    /// # Safety
    /// The caller must serialize staging-property access according to its original View thread.
    pub unsafe fn get_clip_to_outline(&self) -> bool {
        native_render_node_get_clip_to_outline(self.native.data.as_ptr())
    }

    /// Original setClipToOutline always marks GENERIC dirty and returns true.
    /// # Safety
    /// The caller must serialize staging-property access according to its original View thread.
    pub unsafe fn set_clip_to_outline(&self, clip: bool) -> bool {
        native_render_node_set_clip_to_outline(self.native.data.as_ptr(), clip)
    }

    /// Original RenderNode.setAlpha, including HWUI's clamp and changed-only ALPHA dirty flag.
    /// # Safety
    /// The caller must serialize staging-property access according to its original View thread.
    pub unsafe fn set_alpha(&self, alpha: f32) -> bool {
        native_render_node_set_alpha(self.native.data.as_ptr(), alpha)
    }

    /// Original setClipToBounds; marks GENERIC dirty only when HWUI changes the staging value.
    /// # Safety
    /// The caller must serialize staging-property access according to the original View thread.
    pub unsafe fn set_clip_to_bounds(&self, clip: bool) -> bool {
        native_render_node_set_clip_to_bounds(self.native.data.as_ptr(), clip)
    }
    /// Original nullable RenderNode.setClipRect, copying the same staging clip.
    /// # Safety
    /// Original same node staging caller, retained through synchronous HWUI.
    pub unsafe fn set_clip_rect(&self,clip:Option<crate::native_rect::Rect>)->bool{
        let bounds=clip.unwrap_or_default();
        native_render_node_set_clip_rect(self.native.data.as_ptr(),clip.is_some(),
            bounds.left,bounds.top,bounds.right,bounds.bottom)
    }
    /// Original setLeftTopRightBottom, with the same X|Y staging dirty bits.
    /// # Safety
    /// This same RenderNode remains on its serialized original staging owner.
    pub unsafe fn set_bounds(&self, left: i32, top: i32, right: i32, bottom: i32) -> bool {
        native_render_node_set_bounds(self.native.data.as_ptr(), left, top, right, bottom)
    }
    /// Original offsetTopAndBottom on the same staging properties.
    /// # Safety
    /// Same serialized View/RenderNode staging owner.
    pub unsafe fn offset_top_and_bottom(&self,offset:i32)->bool{
        native_render_node_offset_top_bottom(self.native.data.as_ptr(),offset)
    }
    /// Original offsetLeftAndRight on the same staging properties.
    /// # Safety
    /// Same serialized View/RenderNode staging owner.
    pub unsafe fn offset_left_and_right(&self,offset:i32)->bool{
        native_render_node_offset_left_right(self.native.data.as_ptr(),offset)
    }
    /// Original force-dark staging property, with the same changed-only dirty bit.
    /// # Safety
    /// Same original serialized RenderNode staging owner.
    pub unsafe fn set_force_dark_allowed(&self, allow: bool) -> bool {
        native_render_node_set_force_dark_allowed(self.native.data.as_ptr(), allow)
    }
    /// Original no-argument beginRecording reads width and height independently
    /// from this same node before entering the existing recording operation.
    /// # Safety
    /// Same original serialized staging caller and recording-source roots.
    pub unsafe fn begin_recording_default(&self) -> Result<RecordingCanvasReference, CallbackFailure> {
        let width = native_render_node_get_width(self.native.data.as_ptr());
        let height = native_render_node_get_height(self.native.data.as_ptr());
        self.begin_recording(width, height)
    }
    /// Original nIsValid is the staging display-list validity, not a local readiness bit.
    /// # Safety
    /// Same serialized original staging caller and native node retained.
    pub unsafe fn has_display_list(&self) -> bool {
        native_render_node_has_display_list(self.native.data.as_ptr())
    }
    /// Original beginRecording validates current, obtains the original pooled Canvas,
    /// then assigns current only on normal completion.
    /// # Safety
    /// Original serialized staging owner and whole node/View/component stay rooted.
    pub unsafe fn begin_recording(&self, width: i32, height: i32) -> Result<RecordingCanvasReference, CallbackFailure> {
        if self.current_recording_canvas.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Recording currently in progress - missing #endRecording() call?".to_utf16_vec())));
        }
        let source = self.reference()?;
        let canvas = RecordingCanvas::obtain(self, source, width, height)?;
        let old = self.current_recording_canvas.lock().unwrap_or_else(|e| e.into_inner()).replace(canvas.resident());
        drop(old);
        Ok(canvas)
    }
    /// Original clear-current precedes finish; recycle is normal-only, not finally.
    /// # Safety
    /// Same original staging caller and every recording source alive until completion.
    pub unsafe fn end_recording(&self) -> Result<(), CallbackFailure> {
        let canvas = {
            let mut current = self.current_recording_canvas.lock().unwrap_or_else(|e| e.into_inner());
            current.as_ref().ok_or_else(|| native_throwable_sdk::illegal_state_message(Some(
                &"No recording in progress, forgot to call #beginRecording()?".to_utf16_vec())))?
                .check_can_end_recording()?;
            current.take().expect("checked active Canvas")
        };
        canvas.finish_recording(self)?;
        canvas.recycle()
    }
}

/// A same-platform native RenderNode lease, with the original View/image retained if needed.
/// Cloning the Java-object-equivalent lease does not add a second HWUI incStrong obligation.
#[derive(Clone)]
pub struct RenderNodeReference {
    native: Arc<NativeNode>,
    _host_root: Option<SourceLease>,
}
impl RenderNodeReference {
    /// Synchronous borrowed HWUI object; retain this lease throughout the actual native call.
    /// This is an internal Rust projection, not a new C getter or an APP Rust ABI.
    pub fn borrowed_native_handle(&self) -> *mut c_void { self.native.data.as_ptr() }
}

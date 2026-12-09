// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/View.java
//   Copyright (C) 2006 The Android Open Source Project

//! The actual ViewRootImpl allocation. The class/configuration projection stays
//! in its original leaf crate so View never depends back on this concrete owner.
//! Original main-owner operations are unsafe; storage synchronization does not
//! make APP View/Context callbacks callable from Binder or arbitrary threads.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
#[cfg(native_framework_libcore)]
use crate::native_count_down_latch::CountDownLatch;
#[cfg(not(native_framework_libcore))]
use native_count_down_latch_client::CountDownLatch;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::{Reference, SharedReference, SourceLease};
use native_handler_runtime::{CallbackFailure, Handler, MessageOptions, SyncBarrierToken,
    TypedEventDispatcher};
use crate::native_view::{AttachInfo, ViewBinding, ViewContext, ViewReference};
use crate::native_view_root_impl::{ActivityConfigCallbackReference, ConfigurationRoot,
    ViewRootReference, ViewRootPin, ViewRootWindow};
use crate::native_window_manager_layout_params::{WindowAttributes, WindowAttributesReference};
use crate::native_window_session_client::WindowSession;
use crate::native_surface_control_client as native_surface_control;
use once_cell::sync::OnceCell;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, Weak, atomic::{AtomicBool, Ordering}};

#[path = "high_contrast.rs"]
mod high_contrast;
use high_contrast::{HighContrastRoot, HighContrastTextManager};
#[path = "renderer.rs"]
mod renderer;
#[path = "input.rs"]
mod input;
#[path = "input_queue.rs"]
mod input_queue;
#[path = "input_stage.rs"]
mod input_stage;
mod input_process;
mod key_dispatch;
mod root_support;
mod synthetic;
mod rect_tracker;
mod gesture_exclusion;
mod accessibility_focus;
mod accessibility_events;
mod accessibility_connection;
mod surface_sync;
mod frame_callbacks;
mod insets_surface;
mod invalidate_message;
mod invalidate_animation;
mod draw_callbacks;
mod draw;
mod pan;
mod measurement;
mod layout;
mod relayout;
mod traversal;
mod traversal_finish;
mod traversal_surfaces;
mod window_focus;
#[path = "insets_dispatch.rs"]
mod insets_dispatch;
#[path = "window_frames.rs"]
mod window_frames;
#[path = "attributes.rs"]
mod attributes;
#[path = "resize_dispatch.rs"]
mod resize_dispatch;
#[path = "configuration_dispatch.rs"]
mod configuration_dispatch;
#[path = "parent.rs"]
mod parent;
#[path = "set_view.rs"]
mod set_view;
#[path = "drag_resize.rs"]
mod drag_resize;
#[path = "display_listener.rs"]
mod display_listener;
#[path = "registration.rs"]
mod registration;
    #[path = "lifecycle.rs"]
mod lifecycle;

// Original process-shared compatibility fields are in the same class owner,
// rather than in each Root or the APP SDK client.
static COMPATIBILITY_DONE: AtomicBool = AtomicBool::new(false);
static ALWAYS_ASSIGN_FOCUS: AtomicBool = AtomicBool::new(false);
// Original sSyncProgressLock/sNumSyncsInProgress, shared by every live Root.
static SYNC_PROGRESS: once_cell::sync::Lazy<(native_monitor_client::Monitor, Mutex<i32>)> =
    once_cell::sync::Lazy::new(|| (native_monitor_client::Monitor::new(), Mutex::new(0)));

/// One concrete original Root. No unsafe Send/Sync assertion covers its fields:
/// every resident handle supports permitted final release, and APP operations
/// enter through the original ViewRootHandler's Looper.
pub struct ViewRootImpl {
    same: Weak<Self>,
    monitor: native_monitor_client::Monitor,
    previous_sync_safeguard_lock: native_monitor_client::Monitor,
    previous_sync_safeguard: Mutex<Option<Arc<crate::native_surface_sync_group::SurfaceSyncGroup>>>,
    simple_executor: Arc<surface_sync::SimpleExecutor>,
    window_attributes: WindowAttributesReference,
    pending_transaction: crate::native_surface_sync_group::TransactionReference,
    surface: Arc<crate::native_surface::Surface>,
    surface_control: Arc<native_surface_control::SurfaceControl>,
    // Original constructed resource remains owned through Root final release;
    // the positive bounds-layer Builder consumer is still explicitly unpaired.
    #[allow(dead_code)]
    surface_session: Mutex<crate::native_surface_session_client::SurfaceSession>,
    transaction: crate::native_surface_sync_group::TransactionReference,
    tmp_frames: Mutex<crate::native_client_window_frames::ClientWindowFrames>,
    last_configuration_from_resources: crate::native_configuration::ConfigurationReference,
    last_reported_merged_configuration: crate::native_configuration::MergedConfiguration,
    pending_merged_configuration: crate::native_configuration::MergedConfiguration,
    relayout_bundle: crate::native_bundle_object::BundleReference,
    temp_window_configuration: Arc<Mutex<crate::native_window_configuration::WindowConfiguration>>,
    temp_insets: Arc<Mutex<crate::native_insets_state::InsetsState>>,
    temp_controls: crate::native_insets_source_control::Array,
    last_given_insets: crate::native_view_tree_observer::InternalInsetsInfo,
    handler: Handler,
    window_session: Option<WindowSession>,
    window_layout: Mutex<crate::native_window_layout::WindowLayout>,
    display: Mutex<Option<native_display_client::Display>>,
    display_listener: Arc<display_listener::DisplayListenerBinding>,
    accessibility_connection_manager: Arc<registration::AccessibilityConnectionManager>,
    accessibility_interaction_handler: OnceCell<Handler>,
    #[allow(dead_code)]
    input_event_consistency_verifier: Option<crate::native_input_event_consistency_verifier::InputEventConsistencyVerifier>,
    unhandled_key_manager: Mutex<key_dispatch::UnhandledKeyManager>,
    gesture_exclusion_tracker: rect_tracker::ViewRootRectTracker,
    keep_clear_rects_tracker: rect_tracker::ViewRootRectTracker,
    unrestricted_keep_clear_rects_tracker: rect_tracker::ViewRootRectTracker,
    base_package_name: OnceCell<Option<Vec<u16>>>,
    // Original final mTmpValue, reused by measureHierarchy.getValue. Resource
    // calls receive the object, never a Root storage loan across their work.
    tmp_value: Mutex<crate::native_typed_value_owner::TypedValue>,
    thread: OnceCell<native_thread_client::Thread>,
    location: OnceCell<CallbackFailure>,
    window: OnceCell<ViewRootWindow>,
    leash_token: OnceCell<binder::SpIBinder>,
    target_sdk: OnceCell<i32>,
    transparent_region: OnceCell<Mutex<crate::native_graphics_region_client::Region>>,
    previous_transparent_region: OnceCell<Mutex<crate::native_graphics_region_client::Region>>,
    attach_info: OnceCell<Arc<AttachInfo>>,
    accessibility: OnceCell<native_accessibility_manager_client::AccessibilityManager>,
    high_contrast: OnceCell<Arc<HighContrastTextManager>>,
    view_configuration: OnceCell<Arc<crate::native_view_configuration::ViewConfiguration>>,
    fallback_event_handler: OnceCell<crate::native_phone_fallback_event_handler::PhoneFallbackEventHandler>,
    choreographer: OnceCell<Arc<crate::native_choreographer::Choreographer>>,
    traversal_runnable: crate::native_choreographer::RunnableCallback,
    invalidate_animation_runnable: crate::native_choreographer::RunnableCallback,
    invalidate_animation: Mutex<invalidate_animation::Invalidation>,
    consume_batched_runnable: crate::native_choreographer::RunnableCallback,
    // Same immediate Runnable identity; the future unbuffered input producer
    // has not been paired. Keep its state and complete queued implementation.
    #[allow(dead_code)]
    consume_batched_immediate_token: native_handler_runtime::CallbackToken,
    view_frame_info: Mutex<crate::native_view_frame_info::ViewFrameInfo>,
    input_event_assigner: crate::native_input_event_assigner::InputEventAssigner,
    insets_controller: OnceCell<Arc<crate::native_insets_controller::InsetsController>>,
    handwriting_initiator: OnceCell<crate::native_handwriting_initiator::HandwritingInitiator>,
    input_compat_processor: OnceCell<Option<crate::native_input_event_compat_processor::InputEventCompatProcessor>>,
    ime_focus_controller: OnceCell<crate::native_ime_focus_controller::ImeFocusController>,
    on_back_invoked_dispatcher: OnceCell<Arc<crate::native_window_on_back_invoked_dispatcher::WindowOnBackInvokedDispatcher>>,
    fields: Mutex<Fields>,
    // Own the same mAttachInfo.mRootView target outside AttachInfo: Views share
    // AttachInfo, so its inward pointer must not close View -> AttachInfo -> View.
    // This is solely the original alias's retention, cleared at its own write.
    attached_root_view: Mutex<Option<ViewBinding>>,
    attach_scroll_containers: Arc<crate::native_view::AttachInfoScrollContainers>,
    owned_source: Mutex<Weak<RootLifetimeOwner>>,
    context: Arc<dyn ViewContext>,
    context_payload: OnceCell<Option<crate::native_view::ContextPayloadPin>>,
}

impl Drop for ViewRootImpl {
    fn drop(&mut self) {
        // Same opt-in lifecycle log, emitted by actual final destruction. No
        // diagnostic holder, callback or weak registry extends Root lifetime.
        // Member destruction follows this entry; do not label it all-resources-released.
        self.window_diag("allocation.drop.enter", format_args!(""), None);
    }
}

// Outward owning values only. The resident Root stores a Weak to this complete
// pair, never its Context support or Observer's capture graph. Root and its
// observers retire before the actual Context/Window payload and original code.
struct RootLifetime {
    root: Arc<ViewRootImpl>,
    observer: OnceCell<crate::native_view_tree_observer::ViewTreeObserverLease>,
}
struct ComponentRootLifetime {
    lifetime: RootLifetime,
    _window: Option<crate::native_view::ContextOwnerPayloadPin>,
    _payload: crate::native_view::ContextPayloadPin,
}
enum RootLifetimeOwner {
    // Other Context implementations retain their own declared source. Absence
    // of the paired physical contract is not expiry of a required Window.
    Direct { lifetime: RootLifetime, _context: SharedReference },
    Component(crate::native_view::ContextSupported<ComponentRootLifetime>),
}
impl std::ops::Deref for RootLifetimeOwner {
    type Target = RootLifetime;
    fn deref(&self) -> &Self::Target {
        match self { Self::Direct { lifetime, .. } => lifetime, Self::Component(value) => &value.lifetime }
    }
}
/// Same Root, actual Context/Window ownership and final Observer captures. Clones share
/// this accepted lease; no generic field publisher or Root selection is issued.
#[derive(Clone)]
pub struct RootOwned(Arc<RootLifetimeOwner>);
impl std::ops::Deref for RootOwned {
    type Target = Arc<ViewRootImpl>;
    fn deref(&self) -> &Self::Target { &self.0.root }
}
impl RootOwned {
    pub(in crate::native_view_root_impl_instance) fn source(&self) -> SourceLease { SourceLease::Rust(self.0.clone()) }
    pub(in crate::native_view_root_impl_instance) fn outward_handler(&self) -> Handler {
        let resident = self.handler.clone();
        unsafe { Handler::from_owned_native_handle(crate::native_handler_runtime_owner::handler_with_source_lease(
            resident.into_owned_native_handle(), self.source())) }
    }
    /// Same Root and completed source for the original WMG table acceptance.
    pub(crate) fn window_root_lease(&self, attached_component: Option<SourceLease>)
        -> crate::native_window_manager_global_registry::WindowRootLease {
        let root: Arc<dyn crate::native_window_manager_global_registry::WindowRoot> = self.0.root.clone();
        unsafe { crate::native_window_manager_global_registry::WindowRootLease::new(root, self.source(), attached_component) }
    }
}

struct Fields {
    tag: Vec<u16>,
    // Same original callback, also allocated on the IME skip path. Its resident
    // reverse edge is weak; outward uses retain the complete same Root source.
    compat_on_back_invoked_callback: Option<Arc<dyn crate::native_window_on_back_invoked_dispatcher::BackCallback>>,
    translator: Option<Arc<crate::native_compatibility_info_translator::Translator>>,
    view: Option<ViewBinding>,
    accessibility_focused_host: Option<ViewBinding>,
    accessibility_focused_virtual_view: Option<Arc<dyn std::any::Any + Send + Sync>>,
    accessibility_window_attributes: Option<Box<crate::native_accessibility_manager::WindowAttributes>>,
    has_pending_keep_clear_area_change: bool,
    keep_clear_accessibility_focus_rect: Option<Arc<Mutex<crate::native_rect::Rect>>>,
    surface_holder_callback: Option<crate::native_view::SurfaceTakerCallbackReference>,
    // The actual original objects, not callback-presence booleans. This batch
    // has no positive takeSurface/takeInputQueue producer; their construction
    // and callback operations remain explicit unpaired paths.
    surface_holder: Option<crate::native_handler_runtime_owner::LooperLocalLease<Reference>>,
    input_queue_callback: Option<crate::native_view::InputQueueCallbackReference>,
    input_queue: Option<crate::native_handler_runtime_owner::LooperLocalLease<Reference>>,
    has_pending_transactions: bool,
    active_surface_sync_group: Option<Arc<crate::native_surface_sync_group::SurfaceSyncGroup>>,
    wms_request_sync_group: Option<Arc<crate::native_surface_sync_group::SurfaceSyncGroup>>,
    wms_request_sync_group_state: i32,
    num_paused_for_sync: i32,
    sync_buffer: bool,
    window_draw_count_down: Option<Arc<CountDownLatch>>,
    last_perform_draw_skipped_reason: Option<Vec<u16>>,
    content_capture_enabled: i32,
    // Same nullable content-change Runnable and source, allocated on first use.
    send_window_content_changed_callback: Option<Box<accessibility_events::WindowContentChanged>>,
    view_layout_direction_initial: i32,
    soft_input_mode: i32,
    original_window_type: i32,
    last_in_compat_mode: bool,
    use_blast_adapter: bool,
    force_disable_blast: bool,
    added_touch_mode: bool,
    width: i32,
    height: i32,
    measured_width: i32,
    measured_height: i32,
    view_measure_deferred: bool,
    dirty: Arc<Mutex<crate::native_rect::Rect>>,
    win_frame: crate::native_rect::Rect,
    win_frame_in_screen: crate::native_rect::Rect,
    surface_size: [i32; 2],
    last_surface_size: [i32; 2],
    last_transform_hint: i32,
    previous_transform_hint: i32,
    last_layout_frame: crate::native_rect::Rect,
    pending_backdrop_frame: crate::native_rect::Rect,
    override_insets_frame: Option<Arc<Mutex<crate::native_rect::Rect>>>,
    pending_drag_resizing: bool,
    inv_compat_scale: f32,
    client_window_layout_flags: i32,
    window_attributes_changed: bool,
    types_hidden_by_flags: i32,
    drag_resizing: bool,
    use_mt_renderer: bool,
    desired_hdr_sdr_ratio: f32,
    render_hdr_sdr_ratio: f32,
    update_hdr_sdr_ratio_info: bool,
    hdr_sdr_ratio_listener: Option<Arc<dyn native_display_client::HdrSdrRatioListener>>,
    force_next_window_relayout: bool,
    force_next_configuration_update: bool,
    pending_always_consume_system_bars: bool,
    sync_seq_id: i32,
    last_sync_seq_id: i32,
    relayout_seq: i32,
    relayout_requested: bool,
    report_next_draw: bool,
    last_report_next_draw_reason: Option<Vec<u16>>,
    update_surface_needed: bool,
    view_visibility: i32,
    app_visible: bool,
    force_decor_view_visibility: bool,
    first: bool,
    perform_content_capture: bool,
    added: bool,
    stopped: bool,
    is_ambient_mode: bool,
    paused_for_transition: bool,
    removed: bool,
    app_visibility_changed: bool,
    compatible_visibility: SystemUiVisibilityInfo,
    dispatched_system_ui_visibility: i32,
    new_surface_needed: bool,
    full_redraw_needed: bool,
    last_perform_traversals_skip_draw_reason: Option<Vec<u16>>,
    last_system_ui_visibility: i32,
    dispatched_system_bar_appearance: i32,
    drew_once_for_sync: bool,
    check_if_can_draw: bool,
    surface_sequence_id: i32,
    child_bounding_insets_changed: bool,
    display_decoration_cached: bool,
    is_surface_opaque: bool,
    surface_changed_callbacks: Vec<Option<Arc<dyn crate::native_view_root_impl::SurfaceChangedCallback>>>,
    pending_transitions: Option<Vec<crate::native_handler_runtime_owner::LooperLocalLease<Reference>>>,
    touchable_region: Option<Arc<Mutex<crate::native_graphics_region_client::Region>>>,
    previous_touchable_region: Option<Arc<Mutex<crate::native_graphics_region_client::Region>>>,
    layout_requested: bool,
    handling_layout_in_layout_request: bool,
    in_layout: bool,
    scroll_may_change: bool,
    layout_requesters: Vec<ViewReference>,
    traversal_scheduled: bool,
    traversal_barrier: Option<SyncBarrierToken>,
    density: i32,
    noncompat_density: i32,
    view_bounds_sandboxing_enabled: bool,
    stylus_pointer_icon_enabled: bool,
    profile_rendering: bool,
    render_profiling_enabled: bool,
    render_profiler: Option<Arc<crate::native_choreographer::FrameCallback>>,
    will_draw_soon: bool,
    is_animating: bool,
    cur_scroll_y: i32,
    scroll_y: i32,
    last_scrolled_focus: Option<crate::native_view::ViewWeakBinding>,
    pan_scroll: Option<pan::PanScroll>,
    canvas_offset_x: i32,
    canvas_offset_y: i32,
    invalidate_root_requested: bool,
    hardware_x_offset: i32,
    hardware_y_offset: i32,
    apply_insets_requested: bool,
    in_traversal: bool,
    is_drawing: bool,
    needs_renderer_setup: bool,
    bounds_layer: Option<Arc<native_surface_control::SurfaceControl>>,
    scroll_capture_request_timeout_millis: i64,
    activity_config_callback: Option<ActivityConfigCallbackReference>,
    last_window_insets: Option<Arc<crate::native_window_insets::WindowInsets>>,
    input_receiver: Option<Arc<input::WindowInputEventReceiver>>,
    hardware_renderer_observer: Option<Arc<crate::native_hardware_renderer_observer::HardwareRendererObserver>>,
    blast_buffer_queue: Option<Arc<crate::native_blast_buffer_queue::BLASTBufferQueue>>,
    consume_batched_scheduled: bool,
    consume_batched_immediately_scheduled: bool,
    unbuffered_input_dispatch: bool,
    unbuffered_input_source: i32,
    window_focus_changed: bool,
    upcoming_window_focus: bool,
    upcoming_in_touch_mode: bool,
    pointer_capture: bool,
    last_click_tool_type: i32,
    last_touch_point: [f32; 2],
    last_touch_source: i32,
    pointer_icon_type: Option<i32>,
    queued_input_event_pool: Option<Arc<input_queue::QueuedInputEvent>>,
    queued_input_event_pool_size: i32,
    pending_input_event_head: Option<Arc<input_queue::QueuedInputEvent>>,
    pending_input_event_tail: Option<Arc<input_queue::QueuedInputEvent>>,
    pending_input_event_count: i32,
    process_input_events_scheduled: bool,
    pending_input_event_counter_name: Vec<u16>,
    first_input_stage: Option<Arc<input_stage::InputStage>>,
    first_post_ime_input_stage: Option<Arc<input_stage::InputStage>>,
    audio_manager: Option<Arc<dyn crate::native_audio_manager_client::AudioManagerForView>>,
    fast_scroll_sound_effects_enabled: bool,
    synthetic_input_stage: Option<Arc<input_stage::InputStage>>,
    window_callbacks: Vec<Option<Arc<dyn crate::native_view_root_impl::WindowCallbacks>>>,
    transform_hint_listeners: Vec<Arc<dyn relayout::TransformHintChangedListener>>,
}

#[derive(Default)]
struct SystemUiVisibilityInfo { global_visibility: i32, local_value: i32, local_changes: i32 }

impl ViewRootImpl {
    /// The original four-argument constructor, with the real already-selected
    /// Session and Display. Native ownership acquisition is supplied by the
    /// caller, not an extra virtual Context getter before field initialization.
    /// # Safety
    /// Construct on the View hierarchy's prepared Looper. The source roots
    /// that exact Context, component and APP image through every callback and
    /// final release; no projection of another allocation is accepted.
    pub(crate) unsafe fn create_owned(context: Arc<dyn ViewContext>, context_source: SharedReference,
        display: native_display_client::Display, session: Option<WindowSession>,
        window_layout: crate::native_window_layout::WindowLayout)
        -> Result<RootOwned, CallbackFailure> {
        crate::native_view_root_impl::initialize_class()?;
        // Java field initializer declaration order. In particular the pending
        // transaction precedes Surface/SurfaceControl and SurfaceSession.
        let tmp_value = Mutex::new(crate::native_typed_value_owner::TypedValue::default());
        let window_attributes = WindowAttributesReference::from_attributes(
            Arc::new(WindowAttributes::default()));
        let pending_transaction = native_surface_control::Transaction::new();
        let surface = crate::native_surface::Surface::new();
        let surface_control = native_surface_control::SurfaceControl::new_uninitialized();
        let surface_session = crate::native_surface_session_client::SurfaceSession::new();
        let transaction = native_surface_control::Transaction::new();
        let tmp_frames = crate::native_client_window_frames::ClientWindowFrames::default();
        let temp_insets = crate::native_insets_state::InsetsState::new();
        let temp_controls = crate::native_insets_source_control::Array::default();
        let last_given_insets = crate::native_view_tree_observer::InternalInsetsInfo::new();
        // Original verifier field initializer precedes the later-declared H.
        let instrumentation = crate::native_input_event_consistency_verifier::InputEventConsistencyVerifier
            ::is_instrumentation_enabled()?;
        let gesture_exclusion_tracker = rect_tracker::ViewRootRectTracker::new(
            rect_tracker::Collector::SystemGestureExclusion);
        let keep_clear_rects_tracker = rect_tracker::ViewRootRectTracker::new(rect_tracker::Collector::KeepClear);
        let unrestricted_keep_clear_rects_tracker = rect_tracker::ViewRootRectTracker::new(
            rect_tracker::Collector::UnrestrictedKeepClear);
        let handler_binding = Arc::new(RootHandlerBinding { root: OnceCell::new() });
        let dispatch: Arc<dyn crate::native_handler_runtime_owner::RustMessageDispatcher> = handler_binding.clone();
        let handler = match crate::native_handler_runtime_owner::new_current_rust_message_handler(false, Some(dispatch)) {
            Ok(handler) => Handler::from_owned_native_handle(handler),
            Err(failure) => return Err(CallbackFailure::from_owned_handle(failure)),
        };
        // The weak binding belongs to this same allocation. Arc::new_cyclic
        // executes no original callback and does not publish a copied Root.
        let root = Arc::new_cyclic(|same: &Weak<Self>| {
            let traversal_root = same.clone();
            let invalidate_animation_root = same.clone();
            let consume_batched_root = same.clone();
            Self { same: same.clone(), monitor: native_monitor_client::Monitor::new(),
                previous_sync_safeguard_lock: native_monitor_client::Monitor::new(),
                previous_sync_safeguard: Mutex::new(None), simple_executor: Arc::new(surface_sync::SimpleExecutor),
                window_attributes,
                pending_transaction: Arc::new(Mutex::new(pending_transaction)), surface, surface_control,
                surface_session: Mutex::new(surface_session), transaction: Arc::new(Mutex::new(transaction)),
                tmp_frames: Mutex::new(tmp_frames),
                last_configuration_from_resources: crate::native_configuration::ConfigurationReference::new(),
                last_reported_merged_configuration: crate::native_configuration::MergedConfiguration::empty(),
                pending_merged_configuration: crate::native_configuration::MergedConfiguration::empty(),
                relayout_bundle: crate::native_bundle_object::BundleReference::new(),
                temp_window_configuration: Arc::new(Mutex::new(crate::native_window_configuration::WindowConfiguration::default())),
                temp_insets: Arc::new(Mutex::new(temp_insets)),
                temp_controls, last_given_insets,
                handler, window_session: session, window_layout: Mutex::new(window_layout),
                display: Mutex::new(Some(display)),
                display_listener: Arc::new(display_listener::DisplayListenerBinding { root: same.clone() }),
                accessibility_connection_manager: Arc::new(
                    registration::AccessibilityConnectionManager::new(same.clone())),
                accessibility_interaction_handler: OnceCell::new(),
                input_event_consistency_verifier: if instrumentation {
                    let caller: Weak<dyn std::any::Any + Send + Sync> = same.clone();
                    Some(crate::native_input_event_consistency_verifier::InputEventConsistencyVerifier
                        ::new(caller, 0, None))
                } else { None },
                unhandled_key_manager: Mutex::new(key_dispatch::UnhandledKeyManager::new()),
                gesture_exclusion_tracker, keep_clear_rects_tracker, unrestricted_keep_clear_rects_tracker,
                base_package_name: OnceCell::new(), tmp_value,
                thread: OnceCell::new(), location: OnceCell::new(), window: OnceCell::new(),
                leash_token: OnceCell::new(), target_sdk: OnceCell::new(),
                transparent_region: OnceCell::new(), previous_transparent_region: OnceCell::new(),
                attach_info: OnceCell::new(), accessibility: OnceCell::new(),
                high_contrast: OnceCell::new(), view_configuration: OnceCell::new(),
                fallback_event_handler: OnceCell::new(), choreographer: OnceCell::new(),
                traversal_runnable: crate::native_choreographer::RunnableCallback::new(move || {
                    let root = traversal_root.upgrade().expect("queued traversal whole Root source");
                    // Each queued record has an independent same-Root source lease.
                    unsafe { root.do_traversal() }
                }),
                invalidate_animation_runnable: crate::native_choreographer::RunnableCallback::new(move || {
                    let root = invalidate_animation_root.upgrade()
                        .expect("queued invalidate animation whole Root source");
                    unsafe { root.run_invalidate_on_animation() }
                }),
                invalidate_animation: Mutex::new(invalidate_animation::Invalidation::default()),
                consume_batched_runnable: crate::native_choreographer::RunnableCallback::new(move || {
                    let root = consume_batched_root.upgrade().expect("queued input Runnable Root source");
                    unsafe { root.run_consume_batched_input() }
                }),
                consume_batched_immediate_token: native_handler_runtime::CallbackToken::new(),
                view_frame_info: Mutex::new(crate::native_view_frame_info::ViewFrameInfo::default()),
                input_event_assigner: crate::native_input_event_assigner::InputEventAssigner::default(),
                insets_controller: OnceCell::new(), handwriting_initiator: OnceCell::new(),
                input_compat_processor: OnceCell::new(), ime_focus_controller: OnceCell::new(),
                on_back_invoked_dispatcher: OnceCell::new(),
                fields: Mutex::new(Fields { tag: "ViewRootImpl".to_utf16_vec(),
                    compat_on_back_invoked_callback: None,
                    translator: None, view: None,
                    surface_holder_callback: None, surface_holder: None,
                    accessibility_focused_host: None, accessibility_focused_virtual_view: None,
                    accessibility_window_attributes: None,
                    has_pending_keep_clear_area_change: false, keep_clear_accessibility_focus_rect: None,
                    input_queue_callback: None, input_queue: None, has_pending_transactions: false,
                    active_surface_sync_group: None, wms_request_sync_group: None,
                    wms_request_sync_group_state: 0, num_paused_for_sync: 0, sync_buffer: false,
                    window_draw_count_down: None, last_perform_draw_skipped_reason: None,
                    content_capture_enabled: 0,
                    send_window_content_changed_callback: None,
                    view_layout_direction_initial: 2,
                    soft_input_mode: 0, original_window_type: 0, last_in_compat_mode: false,
                    use_blast_adapter: false, force_disable_blast: false, added_touch_mode: false,
                    width: 0, height: 0,
                    measured_width: 0, measured_height: 0, view_measure_deferred: false,
                    dirty: Arc::new(Mutex::new(crate::native_rect::Rect::default())), win_frame: crate::native_rect::Rect::default(),
                    win_frame_in_screen: crate::native_rect::Rect::default(), surface_size: [0, 0],
                    last_surface_size: [0, 0], last_transform_hint: i32::MIN, previous_transform_hint: 0,
                    last_layout_frame: crate::native_rect::Rect::default(),
                    pending_backdrop_frame: crate::native_rect::Rect::default(), override_insets_frame: None,
                    pending_drag_resizing: false, inv_compat_scale: 1.0,
                    client_window_layout_flags: 0, window_attributes_changed: false,
                    types_hidden_by_flags: 0, view_visibility: 0,
                    drag_resizing: false, use_mt_renderer: false,
                    desired_hdr_sdr_ratio: 1.0, render_hdr_sdr_ratio: 1.0,
                    update_hdr_sdr_ratio_info: false, hdr_sdr_ratio_listener: None,
                    force_next_window_relayout: false, force_next_configuration_update: false,
                    pending_always_consume_system_bars: false, sync_seq_id: 0,
                    last_sync_seq_id: 0, relayout_seq: 0, relayout_requested: false,
                    report_next_draw: false, last_report_next_draw_reason: None,
                    update_surface_needed: false,
                    app_visible: true, force_decor_view_visibility: false, first: false,
                    perform_content_capture: false, added: false, removed: false,
                    stopped: false, is_ambient_mode: false, paused_for_transition: false,
                    app_visibility_changed: false, new_surface_needed: false,
                    compatible_visibility: SystemUiVisibilityInfo::default(),
                    dispatched_system_ui_visibility: 0,
                    full_redraw_needed: false, last_perform_traversals_skip_draw_reason: None,
                    last_system_ui_visibility: 0, dispatched_system_bar_appearance: 0,
                    drew_once_for_sync: false, check_if_can_draw: false, surface_sequence_id: 0,
                    child_bounding_insets_changed: false, display_decoration_cached: false,
                    is_surface_opaque: false, surface_changed_callbacks: Vec::new(),
                    pending_transitions: None, touchable_region: None, previous_touchable_region: None,
                    layout_requested: false,
                    handling_layout_in_layout_request: false, in_layout: false, scroll_may_change: false,
                    layout_requesters: Vec::new(), traversal_scheduled: false,
                    traversal_barrier: None, density: 0, noncompat_density: 0,
                    view_bounds_sandboxing_enabled: false, stylus_pointer_icon_enabled: false,
                    profile_rendering: false, render_profiling_enabled: false,
                    render_profiler: None, will_draw_soon: false, is_animating: false, cur_scroll_y: 0,
                    scroll_y: 0, last_scrolled_focus: None, pan_scroll: None, canvas_offset_x: 0, canvas_offset_y: 0,
                    invalidate_root_requested: false,
                    hardware_x_offset: 0, hardware_y_offset: 0,
                    apply_insets_requested: false, in_traversal: false,
                    is_drawing: false, needs_renderer_setup: false, bounds_layer: None,
                    scroll_capture_request_timeout_millis: 0,
                    activity_config_callback: None, last_window_insets: None,
                    input_receiver: None, hardware_renderer_observer: None, blast_buffer_queue: None,
                    consume_batched_scheduled: false,
                    consume_batched_immediately_scheduled: false,
                    unbuffered_input_dispatch: false, unbuffered_input_source: 0,
                    window_focus_changed: false, upcoming_window_focus: false,
                    upcoming_in_touch_mode: false,
                    pointer_capture: false,
                    last_click_tool_type: 0, last_touch_point: [0.0, 0.0], last_touch_source: 0,
                    pointer_icon_type: None,
                    queued_input_event_pool: None, queued_input_event_pool_size: 0,
                    pending_input_event_head: None, pending_input_event_tail: None,
                    pending_input_event_count: 0, process_input_events_scheduled: false,
                    pending_input_event_counter_name: "pq".to_utf16_vec(),
                    first_input_stage: None, first_post_ime_input_stage: None,
                    audio_manager: None, fast_scroll_sound_effects_enabled: false,
                    synthetic_input_stage: None, window_callbacks: Vec::new(),
                    transform_hint_listeners: Vec::new() }),
                attached_root_view: Mutex::new(None),
                attach_scroll_containers: Arc::new(crate::native_view::AttachInfoScrollContainers::default()),
                owned_source: Mutex::new(Weak::new()), context, context_payload: OnceCell::new() }
        });
        // Accept the caller's actual Context before original callbacks/posts can
        // escape. The same physical payload remains Root's final mContext pin.
        let payload = root.context.context_payload_pin()?;
        assert!(root.context_payload.set(payload).is_ok());
        let owned = root.own_context(Some(&context_source))?;
        let result = (|| {
        assert!(handler_binding.root.set(Arc::downgrade(&root)).is_ok());
        // Body assignment/getter order is the original 1003--1098 sequence.
        put(&root.base_package_name, root.context.base_package_name()?);
        put(&root.thread, native_thread_client::Thread::current());
        put(&root.location, root.capture_window_leaked_location()?);
        {
            let mut fields = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.width = -1;
            fields.height = -1;
            *fields.dirty.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = crate::native_rect::Rect::default();
            fields.win_frame = crate::native_rect::Rect::default();
            fields.last_layout_frame = crate::native_rect::Rect::default();
        }
        let reference = root.reference();
        put(&root.window, ViewRootWindow::new(&reference, &root.handler, root.window_session.clone()));
        put(&root.leash_token, native_framework_binder_client::new_binder_token()
            .map_err(|status| native_binder_failure_sdk::status_to_callback_failure(status.into()))?);
        let target_sdk = root.context.application_target_sdk()?;
        put(&root.target_sdk, target_sdk);
        root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_visibility = 8;
        put(&root.transparent_region, Mutex::new(crate::native_graphics_region_client::Region::new()));
        put(&root.previous_transparent_region, Mutex::new(crate::native_graphics_region_client::Region::new()));
        {
            let mut fields = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.first = true;
            fields.perform_content_capture = true;
            fields.added = false;
        }
        let display = root.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let display = display.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let attach_info = AttachInfo::new(root.window_session.clone(),
            root.window.get().expect("original W assigned").clone(), display,
            &reference, root.handler.clone(), root.context.as_ref(),
            &root.attach_scroll_containers)?;
        put(&root.attach_info, attach_info);
        let observer = &root.attach_info.get().expect("original AttachInfo assigned").tree_observer;
        let observer = crate::native_view_tree_observer::ViewTreeObserver::escaping(observer.clone())?;
        assert!(owned.0.observer.set(observer).is_ok());
        let accessibility_context = root.context.accessibility_constructor_context()?;
        let accessibility = crate::native_view::context_accessibility_manager(
            root.context.as_ref(), accessibility_context)?;
        put(&root.accessibility, accessibility);
        let high_root: Arc<dyn HighContrastRoot> = root.clone();
        put(&root.high_contrast, HighContrastTextManager::new(Arc::downgrade(&high_root),
            root.accessibility.get().expect("original AccessibilityManager assigned"))?);
        put(&root.view_configuration, crate::native_view_configuration::ViewConfiguration::get(
            root.context.as_ref(), &crate::native_view::ConstructorResources::framework().configuration)?);
        // Two independent virtual Context.getResources calls, not one snapshot.
        let resources = root.context.view_resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let density = crate::native_system_resources::reference_display_metrics(resources.borrowed_handle())
            .map_err(resource_failure)?.density_dpi;
        root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).density = density;
        let resources = root.context.view_resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let noncompat_density = crate::native_system_resources::reference_display_metrics(resources.borrowed_handle())
            .map_err(resource_failure)?.noncompat.2;
        root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).noncompat_density = noncompat_density;
        put(&root.fallback_event_handler,
            crate::native_phone_fallback_event_handler::PhoneFallbackEventHandler::new(root.context.clone()));

        put(&root.choreographer, crate::native_choreographer::Choreographer::get_instance()?);
        let host: Arc<dyn crate::native_insets_controller::Host> = Arc::new(RootInsetsHost {
            root: Arc::downgrade(&root), applier: Mutex::new(None) });
        put(&root.insets_controller, crate::native_insets_controller::InsetsController::new(&host)?);
        let imm = root.context.input_method_manager()?.as_ref()
            .map(crate::native_input_method_manager::InputMethodManager::from_reference);
        put(&root.handwriting_initiator, crate::native_handwriting_initiator::HandwritingInitiator::new(
            root.view_configuration.get().expect("original ViewConfiguration assigned"), imm,
            crate::native_view_configuration::ViewConfiguration::long_press_timeout)?);
        let sandbox = root.get_view_bounds_sandboxing_enabled()?;
        root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .view_bounds_sandboxing_enabled = sandbox;
        let stylus = crate::native_input_settings::is_stylus_pointer_icon_enabled(root.context.as_ref())?;
        root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .stylus_pointer_icon_enabled = stylus;
        let resources = root.context.view_resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let override_name = resources.string(native_system_resources_client::styleables
            ::CONFIG_INPUTEVENTCOMPATPROCESSOROVERRIDECLASSNAME).map_err(resource_failure)?;
        let processor = if override_name.is_empty() {
            Some(crate::native_input_event_compat_processor::InputEventCompatProcessor::new(root.context.clone())?)
        } else {
            root.construct_input_compat_override(&override_name)?
        };
        put(&root.input_compat_processor, processor);
        if !COMPATIBILITY_DONE.load(Ordering::Relaxed) {
            ALWAYS_ASSIGN_FOCUS.store(target_sdk < 28, Ordering::Relaxed);
            COMPATIBILITY_DONE.store(true, Ordering::Relaxed);
        }
        // Original post may escape this partial Root. Failure of the following
        // constructors neither cancels it nor rolls back already-created fields.
        root.load_system_properties()?;
        let focus_root: Arc<dyn crate::native_ime_focus_controller::FocusRoot> = root.clone();
        put(&root.ime_focus_controller,
            crate::native_ime_focus_controller::ImeFocusController::new(Arc::downgrade(&focus_root)));
        root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .scroll_capture_request_timeout_millis = 1000;
        put(&root.on_back_invoked_dispatcher,
            crate::native_window_on_back_invoked_dispatcher::WindowOnBackInvokedDispatcher::new(&root.context)?);
        Ok::<_, CallbackFailure>(()) })();
        match result {
            Ok(()) => Ok(owned),
            Err(failure) => Err(failure),
        }
    }

    /// Same-allocation physical Root pin, never a proxy allocation.
    /// # Safety
    /// The actual same Root is retained on its original owner while obtaining this
    /// outward lease; the lease is not permission to run main-local virtual methods
    /// on an arbitrary thread or after their enclosing component/code is released.
    pub unsafe fn reference(self: &Arc<Self>) -> ViewRootPin {
        ViewRootPin::from_main_root(self.clone())
    }

    fn rooted(&self) -> Arc<Self> {
        self.same.upgrade().expect("active same Root consumer retains complete source")
    }

    fn outward_handler(&self) -> Result<Handler, CallbackFailure> {
        // Keep the same resident H until Root support is complete. A source
        // failure must not leak or publish an already-transferred native handle.
        let resident = self.handler.clone();
        let source = self.rooted().source_reference()?;
        Ok(unsafe { Handler::from_owned_native_handle(
            crate::native_handler_runtime_owner::handler_with_source_lease(resident.into_owned_native_handle(), source)) })
    }

    fn host_visibility(&self) -> i32 {
        let (view, visible) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.view.clone(), fields.app_visible || fields.force_decor_view_visibility)
        };
        if visible { view.map_or(8, |view| view.inherited_view().visibility()) } else { 8 }
    }

    unsafe fn request_layout(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .handling_layout_in_layout_request { return Ok(()); }
        self.check_thread()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .layout_requested = true;
        self.schedule_traversals()
    }

    /// Original requestFitSystemWindows, including its check before the field
    /// commit. Traversal failure does not undo mApplyInsetsRequested.
    unsafe fn request_fit_system_windows(&self) -> Result<(), CallbackFailure> {
        self.check_thread()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .apply_insets_requested = true;
        self.schedule_traversals()
    }

    unsafe fn app_visibility_changed(&self, visible: bool) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .app_visible == visible { return Ok(()); }
        let previous_visible = self.host_visibility() == 0;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .app_visible = visible;
        let current_visible = self.host_visibility() == 0;
        if previous_visible != current_visible {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .app_visibility_changed = true;
            self.schedule_traversals()?;
        }
        let (removed, app_visible) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.removed, fields.app_visible)
        };
        if !removed || !app_visible { self.request_animators_enabled(app_visible)?; }
        Ok(())
    }

    unsafe fn get_new_surface(&self) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.new_surface_needed = true;
            fields.full_redraw_needed = true;
        }
        self.schedule_traversals()
    }

    /// Original getWindowInsets: the cached reference is published immediately
    /// after calculateInsets, before the three legacy AttachInfo Rect updates.
    /// No Root/AttachInfo guard spans the actual Context resource call.
    unsafe fn window_insets(&self, force_construct: bool)
        -> Result<Arc<crate::native_window_insets::WindowInsets>, CallbackFailure> {
        let cached = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_window_insets.clone();
        if !force_construct {
            if let Some(insets) = cached { return Ok(insets); }
        }
        // Same getConfiguration(), rather than mLastConfiguration or a new
        // Context/base-resource snapshot; this may execute APP code on main.
        let resources = self.context.view_resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = crate::native_system_resources::reference_configuration(
            resources.borrowed_handle()).map_err(resource_failure)?;
        let info = self.attach_info.get().expect("original AttachInfo assigned");
        let always_consume = info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .always_consume_system_bars;
        let attrs = self.window_attributes.attributes();
        let controller = self.insets_controller.get().expect("original InsetsController assigned");
        let insets = controller.calculate_insets(crate::native_insets_state::WindowInsetsCalculation {
            is_screen_round: configuration.screen_layout & 0x300 == 0x200,
            always_consume_system_bars: always_consume,
            window_type: attrs.window_type.load(Ordering::Relaxed),
            windowing_mode: configuration.window.windowing_mode,
            legacy_soft_input_mode: attrs.soft_input_mode.load(Ordering::Relaxed),
            legacy_window_flags: attrs.flags.load(Ordering::Relaxed),
            legacy_system_ui_flags: attrs.system_ui_visibility.load(Ordering::Relaxed)
                | attrs.subtree_system_ui_visibility.load(Ordering::Relaxed),
        })?;
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).last_window_insets,
            Some(insets.clone()));
        drop(previous);
        let content = insets.system_window_insets().to_rect();
        info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .content_insets = content;
        let stable = insets.stable_insets().to_rect();
        info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .stable_insets = stable;
        let visible = controller.calculate_visible_insets(
            attrs.window_type.load(Ordering::Relaxed), configuration.window.windowing_mode,
            attrs.soft_input_mode.load(Ordering::Relaxed), attrs.flags.load(Ordering::Relaxed))
            .to_rect();
        info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .visible_insets = visible;
        Ok(insets)
    }

    unsafe fn notify_root_insets_changed(&self) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .apply_insets_requested = true;
        self.request_layout()?;
        if crate::native_view::View::force_layout_when_insets_changed() {
            let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .view.clone();
            if let Some(view) = view {
                if self.window_attributes.attributes().soft_input_mode.load(Ordering::Relaxed)
                    & 0xf0 == 0x10 {
                    Self::force_layout_tree(view.rooted()?.allocation()?)?;
                }
            }
        }
        if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_traversal {
            self.schedule_traversals()?;
        }
        Ok(())
    }

    unsafe fn force_layout_tree(view: Arc<dyn crate::native_view::ViewObject>)
        -> Result<(), CallbackFailure> {
        view.force_layout();
        if let Some(group) = view.inherited_group() {
            let count = group.child_count();
            for index in 0..count {
                group.with_child_at(index, |child| Self::force_layout_tree(
                    child.ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone()))?;
            }
        }
        Ok(())
    }

    unsafe fn update_compat_system_ui_visibility(&self, visible: i32, requested: i32,
        controllable: i32) -> Result<(), CallbackFailure> {
        let visible = (requested & controllable) | (visible & !controllable);
        // Original status then navigation order. Each iteration rereads the
        // same AttachInfo field; this is not server Policy visibility state.
        for (flag, kind) in [(4, 1), (2, 2)] {
            let was_invisible = self.attach_info.get().expect("original AttachInfo assigned")
                .system_ui_visibility.load(Ordering::Relaxed) & flag != 0;
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let info = &mut fields.compatible_visibility;
            if visible & kind != 0 {
                info.global_visibility &= !flag;
                if controllable & kind != 0 && was_invisible { info.local_changes |= flag; }
            } else {
                info.global_visibility |= flag;
                info.local_changes &= !flag;
            }
        }
        let dispatch = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.dispatched_system_ui_visibility != fields.compatible_visibility.global_visibility
        };
        if dispatch {
            self.handler.remove_messages(17);
            // The original non-Runnable Message targets this same H; its target
            // lease carries the complete Root through rejection/cancel/dispatch.
            let message = native_message_client::Message::obtain();
            message.set_what(17);
            let _posted = message.send_to_handler(&self.outward_handler()?)?;
        }
        Ok(())
    }

    unsafe fn handle_system_ui_visibility_changed(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.is_none() {
            return Ok(());
        }
        let (value, changes) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.compatible_visibility.local_value, fields.compatible_visibility.local_changes)
        };
        if changes != 0 {
            let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .view.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            view.rooted()?.allocation()?.update_local_system_ui_visibility(value, changes)?;
            // Normal-only reset after the virtual call. A failed/reentrant View
            // operation does not roll back earlier changes or run this tail.
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .compatible_visibility.local_changes = 0;
        }
        let dispatch = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let visibility = fields.compatible_visibility.global_visibility & 7;
            if visibility == fields.dispatched_system_ui_visibility { None }
            else { fields.dispatched_system_ui_visibility = visibility; Some(visibility) }
        };
        if let Some(visibility) = dispatch {
            let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .view.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let source = view.rooted()?;
            source.with_read(|read| source.allocation()?.dispatch_system_ui_visibility_changed(visibility, read))?;
        }
        Ok(())
    }

    unsafe fn handle_message(&self, message: &native_message_client::Message)
        -> Result<(), CallbackFailure> {
        let scalars = message.scalars();
        self.trace_handler_message(scalars.what, || match scalars.what {
            // Handler.getPostMessage(null) reaches the original switch's default
            // with what=0; it is not a Runnable callback or another dispatcher.
            0 => Ok(()),
            1 => self.handle_invalidate_message(message),
            3 => self.do_die(),
            6 => self.handle_window_focus_changed(),
            8 => self.app_visibility_changed(scalars.arg1 != 0),
            9 => self.get_new_surface(),
            7 => self.handle_dispatched_input_event(message),
            11 => self.handle_key_from_ime(message),
            13 => self.ime_focus_controller.get().expect("original focus controller assigned")
                .on_scheduled_check_focus(),
            17 => self.handle_system_ui_visibility_changed(),
            19 => { 
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .process_input_events_scheduled = false;
                self.do_process_input_events()
            },
            21 => self.set_accessibility_focus(None, None),
            22 => self.handle_invalidate_world(),
            30 => self.system_gesture_exclusion_changed(),
            34 => self.handle_window_touch_mode_changed(),
            35 => self.keep_clear_rects_changed(scalars.arg1 == 1),
            36 => self.report_keep_clear_areas_changed(),
            37 => self.paused_for_sync_timeout(),
            // Remaining selected typed body decoders belong to this same H and
            // same Root, not a sender-specific queue or callback registration.
            _ => Err(window_focus::unpaired("Root selected message body/typed payload is not yet paired")),
        })
    }

    unsafe fn trace_handler_message(&self, what: i32,
        body: impl FnOnce() -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        let _source = self.rooted().source_reference()?;
        const TRACE_TAG_VIEW: u64 = 1 << 3;
        if native_trace_client::is_tag_enabled(TRACE_TAG_VIEW) {
            let name = match what {
                8 => "MSG_DISPATCH_APP_VISIBILITY".to_owned(),
                9 => "MSG_DISPATCH_GET_NEW_SURFACE".to_owned(),
                13 => "MSG_CHECK_FOCUS".to_owned(),
                _ => self.handler_message_name(what),
            };
            native_trace_client::trace_begin(TRACE_TAG_VIEW, Some(&name));
        }
        let result = body();
        // Original finally always invokes traceEnd, with its own live tag
        // check, even if the pre-body check was disabled or the body failed.
        native_trace_client::trace_end(TRACE_TAG_VIEW);
        result
    }

    fn handler_message_name(&self, what: i32) -> String {
        let name = match what {
            1 => "MSG_INVALIDATE", 2 => "MSG_INVALIDATE_RECT", 3 => "MSG_DIE",
            4 => "MSG_RESIZED", 5 => "MSG_RESIZED_REPORT", 6 => "MSG_WINDOW_FOCUS_CHANGED",
            7 => "MSG_DISPATCH_INPUT_EVENT", 8 => "MSG_DISPATCH_APP_VISIBILITY",
            9 => "MSG_DISPATCH_GET_NEW_SURFACE", 11 => "MSG_DISPATCH_KEY_FROM_IME",
            12 => "MSG_DISPATCH_KEY_FROM_AUTOFILL", 13 => "MSG_CHECK_FOCUS",
            14 => "MSG_CLOSE_SYSTEM_DIALOGS", 15 => "MSG_DISPATCH_DRAG_EVENT",
            16 => "MSG_DISPATCH_DRAG_LOCATION_EVENT", 17 => "MSG_DISPATCH_SYSTEM_UI_VISIBILITY",
            18 => "MSG_UPDATE_CONFIGURATION", 19 => "MSG_PROCESS_INPUT_EVENTS",
            21 => "MSG_CLEAR_ACCESSIBILITY_FOCUS_HOST", 23 => "MSG_WINDOW_MOVED",
            24 => "MSG_SYNTHESIZE_INPUT_EVENT", 25 => "MSG_DISPATCH_WINDOW_SHOWN",
            27 => "MSG_UPDATE_POINTER_ICON", 28 => "MSG_POINTER_CAPTURE_CHANGED",
            29 => "MSG_INSETS_CONTROL_CHANGED", 30 => "MSG_SYSTEM_GESTURE_EXCLUSION_CHANGED",
            31 => "MSG_SHOW_INSETS", 32 => "MSG_HIDE_INSETS", 34 => "MSG_WINDOW_TOUCH_MODE_CHANGED",
            35 => "MSG_KEEP_CLEAR_RECTS_CHANGED",
            36 => "MSG_REPORT_KEEP_CLEAR_RECTS",
            // These unlisted codes intentionally use original Handler's base
            // hex spelling, including MSG_INVALIDATE_WORLD (22).
            _ => return format!("0x{:x}", what as u32),
        };
        name.to_owned()
    }

    fn own_context(self: &Arc<Self>, constructor: Option<&SharedReference>) -> Result<RootOwned, CallbackFailure> {
        let payload = self.context_payload.get().and_then(Option::as_ref);
        let component = payload.and_then(crate::native_view::ContextPayloadPin::component_pin);
        let lifetime = RootLifetime { root: self.clone(), observer: OnceCell::new() };
        let lifetime = match component {
            Some(owner) => {
                // Pure same-owner captures, without Context getters or field
                // expansion. A required expired Window remains an error.
                let window = self.context.capture_context_owner().map_err(|status| {
                    let failure = match status {
                        native_application_abi::fields::PayloadCaptureStatus::OutOfMemory => native_throwable_sdk::out_of_memory_failure(),
                        _ => window_focus::unpaired("Root Context lost its original physical Window contract"),
                    };
                    failure
                })?;
                let value = ComponentRootLifetime { lifetime, _window: window,
                    _payload: payload.expect("same paired Context").clone() };
                RootLifetimeOwner::Component(unsafe { owner.pair_outward(value) })
            },
            None => {
                let context = match constructor {
                    Some(source) => source.clone(),
                    None => self.context.retained_context()?,
                };
                RootLifetimeOwner::Direct { lifetime, _context: context }
            },
        };
        let owned = RootOwned(Arc::new(lifetime));
        if let Some(attach) = self.attach_info.get() {
            let observer = crate::native_view_tree_observer::ViewTreeObserver::escaping(attach.tree_observer.clone())?;
            assert!(owned.0.observer.set(observer).is_ok());
        }
        *self.owned_source.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::downgrade(&owned.0);
        Ok(owned)
    }
    pub(in crate::native_view_root_impl_instance) fn owned(self: &Arc<Self>) -> Result<RootOwned, CallbackFailure> {
        let existing = self.owned_source.lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade();
        match existing {
            Some(lifetime) => Ok(RootOwned(lifetime)),
            None => self.own_context(None),
        }
    }
    fn source_reference(self: &Arc<Self>) -> Result<SourceLease, CallbackFailure> { Ok(self.owned()?.source()) }

    /// Original scheduleTraversals. State commits precede barrier/post; failure
    /// does not synthesize a rollback of earlier Java assignments.
    unsafe fn schedule_traversals(&self) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.traversal_scheduled { return Ok(()); }
            fields.traversal_scheduled = true;
        }
        let barrier = self.handler.queue().post_sync_barrier().map_err(CallbackFailure::new)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .traversal_barrier = Some(barrier);
        let root = self.rooted();
        let source = root.source_reference()?;
        self.choreographer.get().expect("original Choreographer assigned")
            .post_callback_with_source(3, &self.traversal_runnable, &source)?;
        self.notify_renderer_frame_pending()?;
        self.poke_draw_lock_if_needed()
    }

    unsafe fn unschedule_traversals(&self) -> Result<(), CallbackFailure> {
        let barrier = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.traversal_scheduled { return Ok(()); }
            fields.traversal_scheduled = false;
            fields.traversal_barrier.expect("scheduled original sync barrier")
        };
        self.handler.queue().remove_sync_barrier(barrier).map_err(CallbackFailure::new)?;
        self.choreographer.get().expect("original Choreographer assigned")
            .remove_callbacks(3, &self.traversal_runnable)?;
        Ok(())
    }

    // Observe only current scalar state, with storage loans ended before logging.
    // The pointer names this real process-local Root, never a cross-process Binder ID.
    fn window_diag(&self, phase: &str, detail: std::fmt::Arguments<'_>, failure: Option<&CallbackFailure>) {
        // The fixed-device first-frame observer uses just these first-window milestones.
        let milestone = matches!(phase, "first.attach_insets.enter" | "first.attach_insets.return"
            | "first.finish_layout_draw.enter" | "first.finish_layout_draw.return");
        if !milestone && failure.is_none() && !crate::native_log_output::is_debug_loggable(c"NativeWindowDiag") {
            return;
        }
        let (first, added, removed, stopped, scheduled, traversing, drawing, report, visibility) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.first, fields.added, fields.removed, fields.stopped, fields.traversal_scheduled,
                fields.in_traversal, fields.is_drawing, fields.report_next_draw, fields.view_visibility)
        };
        let attrs = self.window_attributes.attributes();
        let token_present = attrs.token.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        let error = failure.map(|failure| {
            let readout = unsafe { crate::native_handler_runtime_owner::borrowed_failure_exception_readout(
                failure.borrowed_native_handle()) };
            format!("CF readout_available={} unknown_host={} runtime_exception={} java_error={} dead_system={} thread_death={} class=UNKNOWN",
                !readout.context.is_null(), readout.operations.unknown_host,
                readout.operations.runtime_exception, readout.operations.java_error,
                readout.operations.dead_system, readout.operations.thread_death)
        });
        crate::native_log_output::info_record(crate::native_log_output::MAIN, "NativeWindowDiag",
            &format!("DIAG client=ViewRootImpl phase={phase} root={:p} type={} display=UNKNOWN token_present={token_present} first={first} added={added} removed={removed} stopped={stopped} scheduled={scheduled} in_traversal={traversing} drawing={drawing} report_next={report} visibility={visibility} {detail} failure={} payload=REDACTED",
                self, attrs.window_type.load(Ordering::Relaxed), error.as_deref().unwrap_or("none")));
    }

    unsafe fn do_traversal(&self) -> Result<(), CallbackFailure> {
        let owned = self.rooted().owned()?;
        self.window_diag("doTraversal.enter", format_args!(""), None);
        let result = (|| {
        let (barrier, diagnostic_first) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.traversal_scheduled { return Ok(()); }
            fields.traversal_scheduled = false;
            (fields.traversal_barrier.expect("scheduled original sync barrier"), fields.first)
        };
        if diagnostic_first { self.window_diag("first.barrier.enter", format_args!(""), None); }
        self.handler.queue().remove_sync_barrier(barrier).map_err(CallbackFailure::new)?;
        if diagnostic_first { self.window_diag("first.barrier.return", format_args!(""), None); }
        self.perform_traversals(&owned, diagnostic_first)
        })();
        self.window_diag("doTraversal.return", format_args!("ok={}", result.is_ok()), result.as_ref().err());
        result
    }

    /// Original fresh Runnable post. The H is unchanged, and the accepted
    /// message holds the complete same Root through dispatch/rejection/cancel.
    unsafe fn load_system_properties(&self) -> Result<(), CallbackFailure> {
        struct LoadProperties(Arc<ViewRootImpl>);
        struct Dispatch;
        impl TypedEventDispatcher<LoadProperties> for Dispatch {
            fn dispatch(&self, event: LoadProperties) {
                self.try_dispatch(event).expect("direct original property Runnable");
            }
            fn try_dispatch(&self, event: LoadProperties) -> Result<(), CallbackFailure> {
                unsafe { event.0.run_load_system_properties() }
            }
        }
        let callback_token = Some(native_handler_runtime::CallbackToken::new());
        match self.outward_handler()?.typed(Arc::new(Dispatch)).send(LoadProperties(self.rooted()),
            MessageOptions { callback_token, ..MessageOptions::default() }) {
            Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_handler_runtime::HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    unsafe fn run_load_system_properties(&self) -> Result<(), CallbackFailure> {
        let profile = native_system_properties::get_boolean("viewroot.profile_rendering", false)
            .map_err(CallbackFailure::new)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .profile_rendering = profile;
        let focus = self.attach_info.get().expect("original AttachInfo assigned")
            .has_window_focus.load(Ordering::Relaxed);
        self.profile_rendering(focus)?;
        // The live nullable AttachInfo renderer is reread at execution, not a
        // constructor-time null snapshot before setView can create it.
        if self.load_renderer_system_properties()? { self.invalidate_root()?; }
        let raw_layout = native_system_properties::get("debug.layout").map_err(CallbackFailure::new)?;
        let layout = raw_layout == "1" || raw_layout.eq_ignore_ascii_case("true");
        let attach_info = self.attach_info.get().expect("original AttachInfo assigned");
        let changed = {
            let mut fields = attach_info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if layout == fields.debug_layout { false }
            else { fields.debug_layout = layout; true }
        };
        if changed && !self.handler.has_messages(22, None) {
            self.post_invalidate_world_delayed(200)?;
        }
        Ok(())
    }

    unsafe fn profile_rendering(&self, enabled: bool) -> Result<(), CallbackFailure> {
        let old_profiler = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.profile_rendering { return Ok(()); }
            fields.render_profiling_enabled = enabled;
            fields.render_profiler.clone()
        };
        let choreographer = self.choreographer.get().expect("original Choreographer assigned");
        if let Some(profiler) = &old_profiler { choreographer.remove_frame_callback(profiler)?; }
        if enabled {
            let profiler = match old_profiler {
                Some(profiler) => profiler,
                None => {
                    let weak = self.same.clone();
                    let profiler = Arc::new(crate::native_choreographer::FrameCallback::new(move |_| {
                        let root = weak.upgrade().expect("queued profiler holds complete Root source");
                        unsafe { root.run_render_profiler() }
                    }));
                    let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .render_profiler.replace(profiler.clone());
                    drop(old);
                    profiler
                },
            };
            choreographer.post_frame_callback_with_source(&profiler, &self.rooted().source_reference()?)?;
        } else {
            let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .render_profiler.take();
            drop(old);
        }
        Ok(())
    }

    unsafe fn run_render_profiler(&self) -> Result<(), CallbackFailure> {
        {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            *fields.dirty.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = crate::native_rect::Rect { left: 0, top: 0,
                right: fields.width, bottom: fields.height };
        }
        self.schedule_traversals()?;
        let profiler = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.render_profiling_enabled { fields.render_profiler.clone() } else { None }
        };
        if let Some(profiler) = profiler {
            self.choreographer.get().expect("original Choreographer assigned")
                .post_frame_callback_with_source(&profiler, &self.rooted().source_reference()?)?;
        }
        Ok(())
    }

    unsafe fn invalidate_root(&self) -> Result<(), CallbackFailure> {
        let will_draw_soon = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            *fields.dirty.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = crate::native_rect::Rect { left: 0, top: 0,
                right: fields.width, bottom: fields.height };
            fields.will_draw_soon
        };
        if !will_draw_soon { self.schedule_traversals()?; }
        Ok(())
    }

    unsafe fn check_thread(&self) -> Result<(), CallbackFailure> {
        let current = native_thread_client::Thread::current();
        let expected = self.thread.get().expect("original creating Thread assigned");
        if current.as_ptr() == expected.as_ptr() { return Ok(()); }
        let expected_name = expected.identity().expect("original creating Thread identity").1;
        let current_name = current.identity().expect("original current Thread identity").1;
        let mut message: Vec<u16> =
            "Only the original thread that created a view hierarchy can touch its views. Expected: "
                .to_utf16_vec();
        message.extend(expected_name);
        message.extend(" Calling: ".encode_utf16());
        message.extend(current_name);
        Err(framework_exception("android.view.ViewRootImpl$CalledFromWrongThreadException",
            Some(&message), None))
    }

    fn capture_window_leaked_location(&self) -> Result<CallbackFailure, CallbackFailure> {
        // AOSP immediately replaces the constructor's unpublished stack.
        // Capture the same WindowLeaked description once at its registration site.
        Ok(crate::native_view_root_impl::window_leaked(None))
    }

    fn get_view_bounds_sandboxing_enabled(&self) -> Result<bool, CallbackFailure> {
        if crate::native_activity_thread_package_manager::is_system()
            || !native_compatibility_client::is_change_enabled(237531167) {
            return Ok(false);
        }
        let query = || -> Result<bool, CallbackFailure> {
            let manager = self.context.package_manager()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let name: Vec<u16> = "android.window.PROPERTY_COMPAT_ALLOW_SANDBOXING_VIEW_BOUNDS_APIS"
                .to_utf16_vec();
            let properties = crate::native_package_manager_context::query_application_property_from_reference(
                &manager, &name)?;
            Ok(!properties.first().map_or(false, |property| !property.boolean()))
        };
        match query() {
            Ok(enabled) => Ok(enabled),
            Err(failure) if native_throwable_sdk::borrowed_readout(&failure)
                .map_or(false, |readout| readout.operations.runtime_exception) => Ok(true),
            Err(failure) => Err(failure),
        }
    }
}

fn put<T>(field: &OnceCell<T>, value: T) {
    assert!(field.set(value).is_ok(), "original constructor assigns member once");
}
fn resource_failure(mut error: native_system_resources_client::ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}

// Original Framework exception declaration with shared core-oj Throwable
// fields/trace. This creates no producer-private exception storage/readout.
fn framework_exception(class: &'static str, message: Option<&[u16]>,
    membership: Option<native_throwable_text_abi::CatchMembership>) -> CallbackFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    let mut description = native_throwable_text_abi::Description::utf16(class, message);
    if let Some(membership) = membership { description = description.with_catch_membership(membership); }
    // Thread names in the original wrong-thread message are arbitrary UTF-16;
    // the existing UTF-8-only leaf describer is not a valid capability here.
    let describe = None;
    let trace = unsafe { native_stack_trace_capture() };
    let root = unsafe { leaf::native_throwable_leaf_create(description, trace) };
    unsafe { CallbackFailure::from_uncaught(native_thread_client::UncaughtFailure {
        error: native_thread_client::Failure { payload: root,
            destroy: Some(leaf::native_throwable_leaf_release), describe },
        thread_death: false, print_stack: Some(leaf::native_throwable_leaf_print),
        readout: BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
            describe, print_stack: Some(leaf::native_throwable_leaf_print),
            leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None,
            get_cause: None, unknown_host: false, dead_system: false,
            thread_death: false, runtime_exception: true, java_error: false,
        } },
    }) }
}

// Original H subclass binding is resident and inward. Window/typed and Runnable
// message producers supply their own complete same-Root leases before enqueue.
struct RootHandlerBinding { root: OnceCell<Weak<ViewRootImpl>> }
impl crate::native_handler_runtime_owner::RustMessageDispatcher for RootHandlerBinding {
    fn class_name(&self) -> &'static str { "android.view.ViewRootImpl$ViewRootHandler" }
    unsafe fn handle_message(&self, borrowed_message: *const c_void)
        -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
        let root = self.root.get().expect("original H bound to actual Root")
            .upgrade().expect("original queued H retains whole Root");
        let message = native_message_client::Message::from_borrowed(borrowed_message);
        root.handle_message(&message).map_err(|failure|
            crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
                failure.into_owned_handle()))
    }
}

struct RootInsetsHost {
    root: Weak<ViewRootImpl>,
    applier: Mutex<Option<Arc<crate::native_sync_rt_surface_transaction_applier::SyncRtSurfaceTransactionApplier>>>,
}
impl RootInsetsHost {
    fn root(&self) -> Arc<ViewRootImpl> {
        self.root.upgrade().expect("active original InsetsController retains whole Root source")
    }
}

impl ConfigurationRoot for ViewRootImpl {
    unsafe fn ensure_touch_mode(&self, touch: bool) -> Result<bool, CallbackFailure> {
        unsafe { ViewRootImpl::ensure_touch_mode(self, touch) }
    }
    fn has_layout_request(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).layout_requested
    }

    fn lifetime_source(&self) -> Result<SourceLease, CallbackFailure> {
        self.rooted().source_reference()
    }

    unsafe fn play_sound_effect(&self, effect: i32) -> Result<(), CallbackFailure> {
        self.play_root_sound_effect(effect)
    }
    fn perform_haptic_feedback(&self, effect: i32, always: bool) -> Result<bool, CallbackFailure> {
        const FLAG_TOUCH_FEEDBACK_DISABLED: i32 = 1 << 10;
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if display.flags() & FLAG_TOUCH_FEEDBACK_DISABLED != 0 {
            return Ok(false);
        }
        let session = self.window_session.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match session.perform_haptic_feedback_async(effect, always) {
            Ok(()) => Ok(true),
            Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => Ok(false),
            Err(error) => Err(native_binder_failure_sdk::status_to_callback_failure(error)),
        }
    }
    unsafe fn dispatch_unhandled_key_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        self.dispatch_root_unhandled_key(event)
    }
    fn dispatch_key_from_ime(&self, event: Option<Arc<crate::native_key_event::KeyEvent>>)
        -> Result<(), CallbackFailure> {
        self.post_key_from_ime(event)
    }
    unsafe fn notify_touch_mode_changed(&self, mode: bool) -> Result<(), CallbackFailure> {
        self.touch_mode_changed(mode)
    }
    fn window_insets_controller_reference(&self)->Result<Reference,CallbackFailure>{
        let controller=self.insets_controller.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_insets_controller::sdk::reference(controller)
    }
    fn display_id(&self) -> Result<i32, CallbackFailure> {
        let display_id = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map(native_display_client::Display::id);
        display_id.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn context_input_method_manager(&self)
        -> Result<Option<crate::native_input_method_manager_reference::InputMethodManagerReference>, CallbackFailure> {
        self.context.input_method_manager()
    }
    unsafe fn apply_view_location_sandboxing(&self, location: &mut [i32]) -> Result<(), CallbackFailure> {
        let enabled = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .view_bounds_sandboxing_enabled;
        if enabled {
            let resources = self.context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let configuration = crate::native_system_resources::reference_configuration(resources.borrowed_handle())
                .map_err(resource_failure)?;
            let bounds = configuration.window.bounds;
            location[0] = location[0].wrapping_sub(bounds.left);
            location[1] = location[1].wrapping_sub(bounds.top);
        }
        Ok(())
    }
    unsafe fn window_display_frame(&self, visible: bool) -> Result<crate::native_rect::Rect, CallbackFailure> {
        let mut frame = self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner).display_frame;
        if visible {
            let attach = self.attach_info.get().expect("original AttachInfo assigned");
            let insets = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible_insets;
            frame.inset([insets.left, insets.top, insets.right, insets.bottom]);
        }
        let mut offset = [0, 0];
        unsafe { self.apply_view_location_sandboxing(&mut offset)? };
        frame.offset(offset[0], offset[1]);
        Ok(frame)
    }
    fn choreographer(&self) -> Arc<crate::native_choreographer::Choreographer> {
        self.choreographer.get().expect("original Choreographer assigned").clone()
    }
    fn surface_control(&self) -> Arc<native_surface_control::SurfaceControl> {
        self.surface_control.clone()
    }
    fn frame_metrics_renderer(&self) -> Option<crate::native_threaded_renderer_reference::ThreadedRendererReference> {
        self.attach_info.get().expect("original AttachInfo assigned")
            .fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .threaded_renderer.clone()
    }
    fn add_surface_changed_callback(&self, callback: Arc<dyn crate::native_view_root_impl::SurfaceChangedCallback>) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .surface_changed_callbacks.push(Some(callback));
    }
    fn remove_surface_changed_callback(&self, callback: &Arc<dyn crate::native_view_root_impl::SurfaceChangedCallback>) {
        let removed = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let callbacks = &mut fields.surface_changed_callbacks;
            callbacks.iter().position(|entry| entry.as_ref().is_some_and(|entry| Arc::ptr_eq(entry, callback)))
                .map(|index| callbacks.remove(index))
        };
        drop(removed);
    }
    unsafe fn apply_transaction_on_draw(&self,
        transaction:&native_surface_control::sdk_transaction::TransactionObject)->Result<bool,CallbackFailure>{
        self.apply_transaction_on_draw_api(transaction)
    }
    unsafe fn register_rt_frame_callback(&self,
        callback: Arc<dyn crate::native_hardware_renderer::FrameDrawingCallback>) {
        self.register_root_rt_frame_callback(callback);
    }
    unsafe fn merge_surface_transaction(&self,
        transaction: &mut native_surface_control::Transaction, frame: i64) {
        self.merge_surface_transaction_inner(transaction, frame);
    }
    unsafe fn invalidate_view(&self) -> Result<(), CallbackFailure> {
        self.live_view()?.allocation()?.invalidate()
    }
    unsafe fn accessibility_focused_view(&self) -> Result<Option<ViewReference>, CallbackFailure> {
        self.accessibility_focused_host().map(|host| host.rooted()).transpose()
    }
    unsafe fn set_accessibility_focus_host(&self, view: &ViewReference) -> Result<(), CallbackFailure> {
        self.set_accessibility_focus(Some(view), None)
    }
    fn is_accessibility_focused_host(&self, view_identity: usize) -> bool {
        self.has_accessibility_focus_host(view_identity)
    }
    unsafe fn clear_accessibility_focus_host_in_descendants(&self, ancestor_identity: usize)
        -> Result<(), CallbackFailure> {
        self.clear_descendant_accessibility_focus_host(ancestor_identity)
    }
    unsafe fn clear_accessibility_focus_if_descendant(&self, ancestor_identity: usize)
        -> Result<(), CallbackFailure> {
        self.clear_accessibility_focus_for_ancestor(ancestor_identity)
    }
    fn has_ime_focus(&self) -> bool {
        self.ime_focus_controller.get().expect("original ImeFocusController assigned").has_ime_focus()
    }
    unsafe fn dispatch_check_focus(&self) -> Result<(), CallbackFailure> {
        if !self.handler.has_messages(13, None) {
            let message = native_message_client::Message::obtain();
            message.set_what(13);
            let _accepted = crate::native_message::send_to_handler_delayed(message.as_raw(),
                self.outward_handler()?.into_owned_native_handle(), 0)
                .map_err(|failure| CallbackFailure::from_owned_handle(failure))?;
        }
        Ok(())
    }
    unsafe fn request_invalidate_root_render_node(&self) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).invalidate_root_requested = true;
    }
    fn is_in_layout(&self) -> bool { self.fields.lock().unwrap_or_else(|e| e.into_inner()).in_layout }
    unsafe fn request_layout_during_layout(&self, view: &Reference) -> Result<bool, CallbackFailure> {
        self.record_layout_request(view)
    }
    unsafe fn mark_draw_start(&self) {
        self.view_frame_info.lock().unwrap_or_else(|e| e.into_inner()).mark_draw_start();
    }
    unsafe fn notify_renderer_of_expensive_frame(&self) {
        // current_renderer clones the SAME live AttachInfo field under its
        // short lock. No Root/AttachInfo field guard crosses the native call.
        if let Some(renderer) = self.current_renderer() { renderer.notify_expensive_frame(); }
    }
    unsafe fn updated_frame_info(&self) -> Arc<Mutex<crate::native_frame_info::FrameInfo>> {
        self.get_updated_frame_info()
    }
    unsafe fn force_relayout_after_surface_loss(&self) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).force_next_window_relayout = true;
        self.request_layout()
    }
    unsafe fn invalidate_after_draw(&self) -> Result<(), CallbackFailure> { self.invalidate_root() }
    unsafe fn register_vector_drawable_animator(&self, animator: *mut c_void)
        -> Result<(), CallbackFailure> {
        let renderer = self.attach_info.get().expect("actual AttachInfo assigned").fields.lock().unwrap_or_else(|e| e.into_inner())
            .threaded_renderer.clone();
        if let Some(renderer) = renderer {
            crate::native_threaded_renderer::ThreadedRenderer::from_reference(&renderer)
                .register_vector_drawable_animator(animator);
        }
        Ok(())
    }
    fn prepare_window_resize(&self, mut report: crate::native_view_root_impl::WindowResizeReport)
        -> Result<crate::native_view_root_impl::WindowResizeReport, CallbackFailure> {
        let same_process = native_binder_process::calling_pid() == std::process::id() as i32;
        if same_process {
            let state = report.state.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let copy = crate::native_insets_state::InsetsState::copy_of(&state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), true);
            report.state = Some(Arc::new(Mutex::new(copy)));
        }
        let translator = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .translator.clone();
        if let Some(translator) = translator {
            let state = report.state.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            translator.translate_insets_state_in_screen_to_app_window(Some(&mut state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)))?;
        }
        // Unlike dispatchInsetsControlChanged, dispatchResized unconditionally
        // dereferences insetsState before obtaining/tracing the IMM.
        let visible = report.state.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_source_or_default_visible(crate::native_insets_source_client::ID_IME, 8);
        if visible {
            let tracing = crate::native_ime_tracing::get_instance()?;
            self.trigger_insets_client_dump(&tracing,
                &"ViewRootImpl#dispatchResized".to_utf16_vec())?;
        }
        // Same-process frame/cfg copies are AFTER State translation and tracing,
        // just as the three consecutive args.arg1/arg2/arg3 assignments.
        if same_process {
            let frames = report.frames.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            report.frames = Some(Arc::new(Mutex::new(frames)));
            if let Some(merged) = report.merged.as_ref() {
                report.merged = Some(Arc::new(crate::native_configuration::MergedConfiguration::copy_of(
                    merged, crate::native_activity_thread_package_manager::is_system())?));
            }
        }
        Ok(report)
    }
    fn prepare_window_move(&self, mut x: i32, mut y: i32) -> (i32, i32) {
        let translator = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .translator.clone();
        if let Some(translator) = translator {
            let mut point = [x as f32, y as f32];
            translator.translate_point_in_screen_to_app_window(&mut point);
            // The Java literal is double. Rust as preserves Java NaN/overflow
            // narrowing, whereas round(), an f32 +0.5 or clamp would differ.
            x = (f64::from(point[0]) + 0.5) as i32;
            y = (f64::from(point[1]) + 0.5) as i32;
        }
        (x, y)
    }
    unsafe fn handle_window_resized(&self, report: crate::native_view_root_impl::WindowResizeReport)
        -> Result<(), CallbackFailure> {
        self.trace_handler_message(if report.report_draw { 5 } else { 4 }, || {
            self.insets_controller.get().expect("original InsetsController assigned")
                .on_state_changed_reference(report.state.as_ref())?;
            self.window_resized(report)
        })
    }
    unsafe fn handle_window_moved(&self, x: i32, y: i32) -> Result<(), CallbackFailure> {
        self.trace_handler_message(23, || self.window_moved(x, y))
    }
    fn prepare_insets_control_changed(&self,
        state: Option<Arc<Mutex<crate::native_insets_state::InsetsState>>>,
        controls: Option<Arc<crate::native_insets_source_control::ControlList>>)
        -> Result<(Option<Arc<Mutex<crate::native_insets_state::InsetsState>>>,
            Option<Arc<crate::native_insets_source_control::ControlList>>), CallbackFailure> {
        self.prepare_control_change(state, controls)
    }
    fn trigger_insets_client_dump(&self, tracing: &crate::native_ime_tracing::ImeTracing,
        where_: &[u16]) -> Result<(), CallbackFailure> {
        self.trigger_control_client_dump(tracing, where_)
    }
    unsafe fn handle_insets_control_changed(&self,
        state: Option<Arc<Mutex<crate::native_insets_state::InsetsState>>>,
        controls: Option<Arc<crate::native_insets_source_control::ControlList>>)
        -> Result<(), CallbackFailure> {
        self.trace_handler_message(29, || self.control_change_on_handler(state, controls))
    }
    unsafe fn handle_insets_request(&self, show: bool, types: i32, from_ime: bool,
        token: Option<Arc<crate::native_ime_tracker_token::Token>>) -> Result<(), CallbackFailure> {
        self.trace_handler_message(if show { 31 } else { 32 }, ||
            self.request_insets_on_handler(show, types, from_ime, token))
    }
    unsafe fn set_on_content_apply_window_insets_listener(&self,
        listener: Option<Arc<dyn crate::native_window_content_insets::OnContentApplyWindowInsetsListener>>)
        -> Result<(), CallbackFailure> {
        let previous = std::mem::replace(&mut self.attach_info.get()
            .expect("original AttachInfo assigned").fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .content_on_apply_window_insets_listener, listener);
        drop(previous);
        if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).first {
            self.request_fit_system_windows()?;
        }
        Ok(())
    }
    fn rooted_handler(&self) -> Result<Handler, CallbackFailure> { self.outward_handler() }
    unsafe fn get_window_insets(&self, force_construct: bool)
        -> Result<Arc<crate::native_window_insets::WindowInsets>, CallbackFailure> {
        self.window_insets(force_construct)
    }
    unsafe fn on_moved_to_display(&self, display_id: i32,
        configuration: Option<&crate::native_configuration::ConfigurationReference>)
        -> Result<(), CallbackFailure> {
        self.move_to_display(display_id, configuration)
    }
    unsafe fn update_configuration(&self, display_id: i32) -> Result<(), CallbackFailure> {
        self.update_root_configuration(display_id)
    }
    unsafe fn notify_child_rebuilt(&self) -> Result<(), CallbackFailure> {
        self.rebind_rebuilt_child()
    }
    unsafe fn window_attributes(&self) -> WindowAttributesReference {
        self.window_attributes.clone()
    }
    unsafe fn set_activity_config_callback(&self, callback: Option<ActivityConfigCallbackReference>) {
        let replaced = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).activity_config_callback, callback);
        drop(replaced);
    }
    fn on_back_invoked_dispatcher(&self)
        -> Option<Arc<crate::native_window_on_back_invoked_dispatcher::WindowOnBackInvokedDispatcher>> {
        self.on_back_invoked_dispatcher.get().cloned()
    }
    unsafe fn add_window_callbacks(&self, callback: Option<Arc<dyn crate::native_view_root_impl::WindowCallbacks>>) {
        ViewRootImpl::add_window_callbacks(self, callback);
    }
    unsafe fn report_draw_finish(&self) {
        let latch = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_draw_count_down.clone();
        if let Some(latch) = latch { latch.count_down(); }
    }
    unsafe fn remove_window_callbacks(&self, callback: Option<&Arc<dyn crate::native_view_root_impl::WindowCallbacks>>) {
        ViewRootImpl::remove_window_callbacks(self, callback);
    }
    unsafe fn on_view_detached_from_window(&self, view: &Reference) -> Result<(), CallbackFailure> {
        let view = crate::native_view::ViewReference::from_borrowed_reference(view)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.ime_focus_controller.get().expect("original focus controller assigned")
            .on_view_detached_from_window(&view)
    }
    unsafe fn on_view_focus_changed(&self, view: Option<&Reference>, focused: bool)
        -> Result<(), CallbackFailure> {
        let view = view.map(|view| ViewReference::from_borrowed_reference(view)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)).transpose()?;
        let result = self.ime_focus_controller.get().expect("original focus controller assigned")
            .on_view_focus_changed(view.as_ref(), focused);
        result
    }
    unsafe fn on_delegate_view_focused(&self, view: &Reference) -> Result<(), CallbackFailure> {
        let view = ViewReference::from_borrowed_reference(view)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let result = self.handwriting_initiator.get().expect("original final initiator assigned")
            .on_delegate_view_focused(&view);
        result
    }
    unsafe fn cancel_invalidate(&self, token: native_handler_runtime::ObjectToken) -> Result<(), CallbackFailure> {
        for what in [1, 2] {
            self.handler.remove_messages_with_token(what, Some(token)).map_err(|error| match error {
                native_handler_runtime::HandlerError::CallbackFailed(failure) => failure,
                other => CallbackFailure::new(other),
            })?;
        }
        self.remove_invalidate_on_animation(token)
    }
    fn dispatch_invalidate_delayed(&self, view: &Reference, delay_millis: i64)
        -> Result<(), CallbackFailure> {
        self.send_invalidate_delayed(view, delay_millis)
    }
    fn dispatch_invalidate_on_animation(&self, view: &Reference)
        -> Result<(), CallbackFailure> {
        self.add_invalidate_on_animation(view)
    }
    unsafe fn update_gesture_exclusion_for_view(&self, view: &Reference) -> Result<(), CallbackFailure> {
        let view = ViewReference::from_borrowed_reference(view)
            .ok_or_else(|| window_focus::unpaired("foreign View reference in original Root tracker"))?;
        self.gesture_exclusion_tracker.update_rects_for_view(&view);
        let message = native_message_client::Message::obtain(); message.set_what(30);
        let _posted = message.send_to_handler(&self.outward_handler()?)?;
        Ok(())
    }
    unsafe fn update_keep_clear_for_view(&self, view: &Reference) -> Result<(), CallbackFailure> {
        let view = ViewReference::from_borrowed_reference(view)
            .ok_or_else(|| window_focus::unpaired("foreign View reference in original Root tracker"))?;
        self.keep_clear_rects_tracker.update_rects_for_view(&view);
        self.unrestricted_keep_clear_rects_tracker.update_rects_for_view(&view);
        let message = native_message_client::Message::obtain(); message.set_what(35);
        let _posted = message.send_to_handler(&self.outward_handler()?)?;
        Ok(())
    }
    unsafe fn update_handwriting_for_view(&self, view: &Reference) -> Result<(), CallbackFailure> {
        let view = ViewReference::from_borrowed_reference(view)
            .ok_or_else(|| window_focus::unpaired("foreign View reference in original handwriting tracker"))?;
        self.handwriting_initiator.get().expect("original final initiator assigned")
            .update_handwriting_areas_for_view(&view);
        Ok(())
    }
    unsafe fn input_connection_closed(&self, view: &Reference) -> Result<(), CallbackFailure> {
        let view = ViewReference::from_borrowed_reference(view)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.handwriting_initiator.get().expect("original final initiator assigned")
            .on_input_connection_closed(&view);
        Ok(())
    }
    unsafe fn input_connection_created(&self, view: &Reference) -> Result<(), CallbackFailure> {
        let view = ViewReference::from_borrowed_reference(view)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.handwriting_initiator.get().expect("original final initiator assigned")
            .on_input_connection_created(&view)
    }
    unsafe fn dispatch_compat_fake_focus(&self) -> Result<(), CallbackFailure> {
        self.dispatch_fake_focus()
    }
    unsafe fn handle_app_visibility(&self, visible: bool) -> Result<(), CallbackFailure> {
        self.trace_handler_message(8, || self.app_visibility_changed(visible))
    }
    unsafe fn handle_close_system_dialogs(&self, reason: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.trace_handler_message(14, || {
            let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .view.clone();
            if let Some(view) = view {
                let view = view.rooted()?;
                view.allocation()?.on_close_system_dialogs(reason)?;
            }
            Ok(())
        })
    }
    unsafe fn handle_get_new_surface(&self) -> Result<(), CallbackFailure> {
        self.trace_handler_message(9, || self.get_new_surface())
    }
    unsafe fn handle_window_shown(&self) -> Result<(), CallbackFailure> {
        let owned = self.rooted().owned()?;
        self.trace_handler_message(25, || self.with_observer_read(&owned,
            |observer| observer.dispatch_on_window_shown()))
    }
    unsafe fn handle_update_pointer_icon(&self, event: &crate::native_motion_event::MotionEvent)
        -> Result<(), CallbackFailure> {
        self.trace_handler_message(27, || self.reset_pointer_icon(event))
    }
}

impl HighContrastRoot for ViewRootImpl {
    unsafe fn destroy_hardware_resources(&self) -> Result<(), CallbackFailure> {
        self.destroy_root_hardware_resources()
    }
    unsafe fn invalidate(&self) -> Result<(), CallbackFailure> { self.invalidate_root() }
}

impl crate::native_ime_focus_controller::FocusRoot for ViewRootImpl {
    unsafe fn input_method_manager(&self)
        -> Result<Option<Arc<crate::native_input_method_manager::InputMethodManager>>, CallbackFailure> {
        Ok(self.context.input_method_manager()?.as_ref()
            .map(crate::native_input_method_manager::InputMethodManager::from_reference))
    }
    fn root_view(&self) -> Result<Option<ViewReference>, CallbackFailure> {
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .view.clone();
        view.map(|view| view.rooted()).transpose()
    }
    fn input_method_root(&self) -> Result<Arc<dyn crate::native_input_method_manager::InputMethodRoot>, CallbackFailure> {
        let owned = self.rooted().owned()?;
        let reference = unsafe { ViewRootReference::from_owned_source(owned.reference(), owned.source()) };
        Ok(Arc::new(RootInputMethod { owned, reference }))
    }
}

// The IMM's original external current-root field owns this complete carrier.
// Its root reference is a shallow clone of that issued pair, never a raw pin.
struct RootInputMethod { owned: RootOwned, reference: ViewRootReference }
impl crate::native_input_method_manager::InputMethodRoot for RootInputMethod {
    fn root_reference(&self) -> crate::native_view_root_impl::ViewRootReference {
        self.reference.clone()
    }
    fn root_view(&self) -> Result<Option<ViewReference>, CallbackFailure> {
        crate::native_ime_focus_controller::FocusRoot::root_view(&**self.owned)
    }
    fn window_token(&self) -> binder::SpIBinder {
        self.owned.attach_info.get().expect("original final AttachInfo assigned")
            .window.as_binder()
    }
    unsafe fn application_target_sdk(&self) -> Result<i32, CallbackFailure> {
        self.owned.context.application_target_sdk()
    }
    fn last_click_tool_type(&self) -> i32 {
        self.owned.fields.lock().unwrap_or_else(|e| e.into_inner()).last_click_tool_type
    }
}
impl crate::native_ime_on_back_invoked_dispatcher::RootDispatcher for RootInputMethod {
    unsafe fn on_back_invoked_dispatcher(&self)
        -> Result<Option<Arc<dyn crate::native_ime_on_back_invoked_dispatcher::WindowDispatcher>>, CallbackFailure> {
        self.owned.rooted_back_dispatcher()
    }
}
impl crate::native_ime_on_back_invoked_dispatcher::RootDispatcher for ViewRootImpl {
    unsafe fn on_back_invoked_dispatcher(&self)
        -> Result<Option<Arc<dyn crate::native_ime_on_back_invoked_dispatcher::WindowDispatcher>>,
            CallbackFailure> {
        // The actual same dispatcher, including its original nullable partial
        // constructor field. An outward dispatcher also roots its enclosing Root.
        self.rooted_back_dispatcher()
    }
}

// Only the outward IMM reference carries an enclosing Root lease; the Root's
// resident dispatcher field is still the one concrete original allocation.
struct RootedBackDispatcher {
    dispatcher: Arc<crate::native_window_on_back_invoked_dispatcher::WindowOnBackInvokedDispatcher>,
    _root: RootOwned,
}
impl crate::native_ime_on_back_invoked_dispatcher::WindowDispatcher for RootedBackDispatcher {
    fn register_received_callback(&self,
        callback: Arc<crate::native_ime_on_back_invoked_dispatcher::ImeCallback>, priority: i32)
        -> Result<(), CallbackFailure> {
        crate::native_ime_on_back_invoked_dispatcher::WindowDispatcher::register_received_callback(
            self.dispatcher.as_ref(), callback, priority)
    }
    fn unregister_received_callback(&self,
        callback: &Arc<crate::native_ime_on_back_invoked_dispatcher::ImeCallback>)
        -> Result<(), CallbackFailure> {
        crate::native_ime_on_back_invoked_dispatcher::WindowDispatcher::unregister_received_callback(
            self.dispatcher.as_ref(), callback)
    }
}
impl ViewRootImpl {
    fn rooted_back_dispatcher(&self)
        -> Result<Option<Arc<dyn crate::native_ime_on_back_invoked_dispatcher::WindowDispatcher>>, CallbackFailure> {
        self.on_back_invoked_dispatcher.get().map(|dispatcher| {
            Ok(Arc::new(RootedBackDispatcher { dispatcher: dispatcher.clone(), _root: self.rooted().owned()? })
                as Arc<dyn crate::native_ime_on_back_invoked_dispatcher::WindowDispatcher>)
        }).transpose()
    }
}

impl crate::native_insets_controller::Host for RootInsetsHost {
    unsafe fn apply_surface_params(&self,
        params: Vec<crate::native_sync_rt_surface_transaction_applier::SurfaceParams>) -> Result<(), CallbackFailure> {
        self.apply_surface_parameters(params)
    }
    unsafe fn release_surface_control_from_rt(&self,
        surface: &native_surface_control::SurfaceControl) -> Result<(), CallbackFailure> {
        self.release_surface_from_rt(surface)
    }
    fn is_system_bars_appearance_controlled(&self) -> bool {
        self.root().window_attributes.attributes().private_flags.load(Ordering::Relaxed) & (1 << 26) != 0
    }
    fn system_bars_appearance(&self) -> i32 {
        self.root().window_attributes.attributes().insets_flags.appearance.load(Ordering::Relaxed)
    }
    fn is_system_bars_behavior_controlled(&self) -> bool {
        self.root().window_attributes.attributes().private_flags.load(Ordering::Relaxed) & (1 << 27) != 0
    }
    unsafe fn set_system_bars_appearance(&self, appearance: i32, mask: i32)
        -> Result<(), CallbackFailure> {
        let root = self.root();
        let params = root.window_attributes.attributes();
        params.private_flags.fetch_or(1 << 26, Ordering::Relaxed);
        let requested = (params.insets_flags.appearance.load(Ordering::Relaxed) & !mask)
            | (appearance & mask);
        if params.insets_flags.appearance.load(Ordering::Relaxed) != requested {
            params.insets_flags.appearance.store(requested, Ordering::Relaxed);
            root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .window_attributes_changed = true;
            root.schedule_traversals()?;
        }
        Ok(())
    }
    unsafe fn set_system_bars_behavior(&self, behavior: i32) -> Result<(), CallbackFailure> {
        let root = self.root();
        let params = root.window_attributes.attributes();
        params.private_flags.fetch_or(1 << 27, Ordering::Relaxed);
        if params.insets_flags.behavior.load(Ordering::Relaxed) != behavior {
            params.insets_flags.behavior.store(behavior, Ordering::Relaxed);
            root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .window_attributes_changed = true;
            root.schedule_traversals()?;
        }
        Ok(())
    }
    fn system_bars_behavior(&self) -> i32 {
        self.root().window_attributes.attributes().insets_flags.behavior.load(Ordering::Relaxed)
    }
    fn root_view_context(&self) -> Option<Arc<dyn ViewContext>> { Some(self.root().context.clone()) }
    unsafe fn dip_to_px(&self, dips: i32) -> Result<i32, CallbackFailure> {
        let root = self.root();
        let resources = root.context.view_resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let density = crate::native_system_resources::reference_display_metrics(resources.borrowed_handle())
            .map_err(resource_failure)?.density;
        Ok((density * dips as f32 + 0.5_f32) as i32)
    }
    fn translator(&self) -> Option<Arc<crate::native_compatibility_info_translator::Translator>> {
        self.root().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).translator.clone()
    }
    fn source_reference(&self) -> Result<SourceLease, CallbackFailure> {
        self.root.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .source_reference()
    }
    fn handler(&self) -> Handler {
        // Controller's resident scheduling field is inward, not a new permanent
        // Root -> Controller -> H -> Root ownership cycle. Escaping operations
        // retain the entire same Root at their original producer/queue points.
        self.root().handler.clone()
    }
    unsafe fn notify_insets_changed(&self) -> Result<(), CallbackFailure> {
        self.root().notify_root_insets_changed()
    }
    unsafe fn update_compat_sys_ui_visibility(&self, visible: i32, requested: i32,
        controllable: i32) -> Result<(), CallbackFailure> {
        self.root().update_compat_system_ui_visibility(visible, requested, controllable)
    }
    unsafe fn update_requested_visible_types(&self, types: i32) -> Result<(), CallbackFailure> {
        let root = self.root();
        if !root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added {
            return Ok(());
        }
        let session = root.window_session.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let window = root.window.get().expect("original W assigned").as_binder();
        match session.update_requested_visible_types_status(Some(&window), types) {
            Ok(()) => Ok(()),
            Err(status) => {
                let failure = native_binder_failure_sdk::status_to_callback_failure(status);
                if !native_binder_death::is_remote_callback_failure(&failure) { return Err(failure); }
                let readout = native_throwable_sdk::borrowed_readout(&failure)
                    .expect("positive original RemoteException readout");
                crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
                    &"VRInsetsControllerHost".to_utf16_vec(),
                    &"Failed to call insetsModified".to_utf16_vec(), readout)
                    .map(|_| ()).map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
            }
        }
    }
    fn input_method_manager(&self)
        -> Result<Option<Arc<crate::native_input_method_manager::InputMethodManager>>, CallbackFailure> {
        let root = self.root();
        Ok(root.context.input_method_manager()?.as_ref()
            .map(crate::native_input_method_manager::InputMethodManager::from_reference))
    }
    fn window_token(&self) -> Option<binder::SpIBinder> {
        // Original Host reads the live root View's AttachInfo token. W already
        // exists in the constructor, but does not mean that View is attached.
        let root = self.root();
        let view = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .view.clone();
        view.and_then(|view| view.inherited_view().window_token())
    }
    unsafe fn add_on_pre_draw_runnable(&self,
        runnable: Arc<dyn crate::native_insets_controller::PreDrawRunnable>)
        -> Result<(), CallbackFailure> {
        let root = self.root();
        if root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.is_none() {
            return Ok(());
        }
        let view = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        let view = view.ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
        let listener = Arc::new_cyclic(|same| RootPreDrawListener {
            root: root.same.clone(), same: same.clone(), runnable,
            class_name: "android.view.ViewRootInsetsControllerHost$1".to_utf16_vec(),
        });
        view.with_read(|read| view.view().observer_in_read(read)?.add_on_pre_draw_listener(Some(listener)))?;
        // Original re-read after registration, not the earlier View snapshot.
        let view = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        view.ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?.view().invalidate()
    }
    unsafe fn dispatch_animation_prepare(&self,
        animation: &Arc<crate::native_window_insets_animation::WindowInsetsAnimation>)
        -> Result<(), CallbackFailure> {
        let root = self.root();
        let view = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        if let Some(view) = view {
            view.rooted()?.allocation()?.dispatch_window_insets_animation_prepare(animation)?;
        }
        Ok(())
    }
    unsafe fn dispatch_animation_start(&self,
        animation: &Arc<crate::native_window_insets_animation::WindowInsetsAnimation>,
        bounds: Option<Arc<crate::native_window_insets_animation::Bounds>>)
        -> Result<Option<Arc<crate::native_window_insets_animation::Bounds>>, CallbackFailure> {
        let root = self.root();
        let view = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        match view {
            Some(view) => view.rooted()?.allocation()?
                .dispatch_window_insets_animation_start(animation, bounds),
            None => Ok(None),
        }
    }
    unsafe fn dispatch_animation_progress(&self,
        insets: Option<Arc<crate::native_window_insets::WindowInsets>>,
        running: &Arc<Vec<Arc<crate::native_window_insets_animation::WindowInsetsAnimation>>>)
        -> Result<Option<Arc<crate::native_window_insets::WindowInsets>>, CallbackFailure> {
        let root = self.root();
        let view = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        match view {
            Some(view) => view.rooted()?.allocation()?
                .dispatch_window_insets_animation_progress(insets, running),
            None => Ok(None),
        }
    }
    unsafe fn dispatch_animation_end(&self,
        animation: &Arc<crate::native_window_insets_animation::WindowInsetsAnimation>)
        -> Result<(), CallbackFailure> {
        let root = self.root();
        let view = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        if let Some(view) = view {
            view.rooted()?.allocation()?.dispatch_window_insets_animation_end(animation)?;
        }
        Ok(())
    }
    unsafe fn post_insets_animation_callback(&self, callback: &crate::native_choreographer::RunnableCallback)
        -> Result<(), CallbackFailure> {
        let root = self.root();
        root.choreographer.get().expect("original Choreographer assigned")
            .post_callback_with_source(2, callback, &root.source_reference()?)
    }
    unsafe fn has_animation_callbacks(&self) -> Result<bool, CallbackFailure> {
        let root = self.root();
        let view = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        match view {
            Some(view) => view.rooted()?.allocation()?.has_window_insets_animation_callback(),
            None => Ok(false),
        }
    }
}

/// Original anonymous one-shot listener. The containing Root owns its observer,
/// so this private reverse edge is inward, not a permanent Root->listener->Root
/// cycle. The original traversal / outward View lease supplies the active root.
struct RootPreDrawListener {
    root: Weak<ViewRootImpl>,
    same: Weak<Self>,
    runnable: Arc<dyn crate::native_insets_controller::PreDrawRunnable>,
    class_name: Vec<u16>,
}
impl crate::native_view_tree_observer::OnPreDrawListener for RootPreDrawListener {
    fn class_name(&self) -> &[u16] { &self.class_name }
    fn capture_callback(&self)
        -> Result<Option<native_application_abi::fields::CallbackSource>, CallbackFailure> {
        let root = self.root.upgrade().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported, "original pre-draw Root source retired")))?;
        root.source_reference().map(|source| Some(unsafe {
            native_application_abi::fields::CallbackSource::new(source, Vec::new())
        }))
    }
    unsafe fn on_pre_draw(&self) -> Result<bool, CallbackFailure> {
        let root = self.root.upgrade().expect("active same hierarchy Root traversal/lease");
        let _source = root.source_reference()?;
        let view = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        let view = view.ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
        let same: Arc<dyn crate::native_view_tree_observer::OnPreDrawListener> = self.same.upgrade()
            .expect("active original pre-draw listener");
        // Remove this exact listener BEFORE executing the Runnable. A throw
        // therefore leaves it removed, with CopyOnWriteArray.end in finally.
        view.with_read(|read| view.view().observer_in_read(read)?.remove_on_pre_draw_listener(Some(&same)))?;
        self.runnable.run()?;
        Ok(true)
    }
}

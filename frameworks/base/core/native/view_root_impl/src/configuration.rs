// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original View.mAttachInfo.mViewRootImpl reference and its two configuration calls.
//! This projection supplies neither a ViewRoot constructor nor an attached-window substitute.
use crate::native_configuration::ConfigurationReference;
use native_handler_runtime::{CallbackFailure, ObjectToken};
use std::sync::{Arc, Mutex, Weak};

use crate::native_surface_sync_group::TransactionReference;
/// Original ViewRootImpl SurfaceChangedCallback on the window's Handler.
pub trait SurfaceChangedCallback: Send + Sync {
    /// # Safety
    /// Invoke on the original Root traversal owner, retaining the concrete callback
    /// and whole component/code through invocation and failure release. Any supplied
    /// Transaction is the actual live original transaction for this synchronous call.
    unsafe fn surface_created(&self, transaction: &TransactionReference) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Invoke on the original Root traversal owner, retaining the concrete callback
    /// and whole component/code through invocation and failure release. Any supplied
    /// Transaction is the actual live original transaction for this synchronous call.
    unsafe fn surface_replaced(&self, transaction: &TransactionReference) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Invoke on the original Root traversal owner, retaining the concrete callback
    /// and whole component/code through invocation and failure release. Any supplied
    /// Transaction is the actual live original transaction for this synchronous call.
    unsafe fn surface_destroyed(&self) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Invoke on the original Root traversal owner, retaining the concrete callback
    /// and whole component/code through invocation and failure release. Any supplied
    /// Transaction is the actual live original transaction for this synchronous call.
    unsafe fn vri_draw_started(&self, _wm_sync: bool) -> Result<(), CallbackFailure> { Ok(()) }
}

/// Original ViewRootImpl.ConfigChangedCallback. The real ActivityThread attach
/// registers its callback once; this interface owns no resources/configuration.
pub trait ConfigChangedCallback: Send + Sync {
    /// # Safety
    /// Run on the original main caller, retaining the concrete callback/code and
    /// same mutable global Configuration through callback and failure release.
    unsafe fn on_configuration_changed(&self, global: &ConfigurationReference)
        -> Result<(), CallbackFailure>;
}

static CONFIG_CALLBACKS_MONITOR: once_cell::sync::Lazy<native_monitor_client::Monitor> =
    once_cell::sync::Lazy::new(native_monitor_client::Monitor::new);
static CONFIG_CALLBACKS: Mutex<Vec<Arc<dyn ConfigChangedCallback>>> = Mutex::new(Vec::new());

/// Original addConfigCallback, with whole-class initialization before entry.
/// The same ArrayList monitor is also retained during actual callback dispatch.
pub fn add_config_callback(callback: Arc<dyn ConfigChangedCallback>) -> Result<(), CallbackFailure> {
    crate::native_view_root_impl::initialize_class()?;
    let _monitor = CONFIG_CALLBACKS_MONITOR.enter();
    CONFIG_CALLBACKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(callback);
    Ok(())
}

/// Original reverse, live sConfigCallbacks loop. A short Rust field guard does
/// not cover callbacks; the original reentrant object monitor does.
/// # Safety
/// Caller is the actual retained Root on its original main owner. Every entry
/// owns its concrete callback/component/code through call and final release.
pub unsafe fn dispatch_configuration_changed(global: &ConfigurationReference)
    -> Result<(), CallbackFailure> {
    let _monitor = CONFIG_CALLBACKS_MONITOR.enter();
    let count = CONFIG_CALLBACKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
    for index in (0..count).rev() {
        let callback = CONFIG_CALLBACKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            [index].clone();
        callback.on_configuration_changed(global)?;
    }
    Ok(())
}

/// Original dispatchResized SomeArgs, retaining the same IN objects. The
/// Binder-caller prefix makes the AOSP same-process copies before H receives it.
pub struct WindowResizeReport {
    /// Original nullable ClientWindowFrames.
    pub frames: Option<Arc<Mutex<crate::native_client_window_frames::ClientWindowFrames>>>,
    /// Selects original H5 rather than H4.
    pub report_draw: bool,
    /// Same nullable three-Configuration object.
    pub merged: Option<Arc<crate::native_configuration::MergedConfiguration>>,
    /// Same nullable server State, translated before enqueue.
    pub state: Option<Arc<Mutex<crate::native_insets_state::InsetsState>>>,
    /// Original args.argi1.
    pub force_layout: bool,
    /// Original args.argi2.
    pub always_consume_system_bars: bool,
    /// Original args.argi3.
    pub display_id: i32,
    /// Original args.argi4.
    pub sync_seq_id: i32,
    /// Original args.argi5.
    pub drag_resizing: bool,
}

/// Required methods of the actual ViewRoot allocation. No default implementation
/// converts an absent producer or unimplemented Root operation into success.
pub trait ConfigurationRoot: Send + Sync {
    /// Original Root, Context/code and Observer captures accepted as one outward
    /// lease. Resident Root bindings hold no copy of this owning source.
    fn lifetime_source(&self) -> Result<native_application_abi::SourceLease, CallbackFailure>;
    /// Reads this ViewRootImpl's pending layout flag.
    fn has_layout_request(&self) -> bool;
    unsafe fn ensure_touch_mode(&self, touch: bool) -> Result<bool, CallbackFailure>;
    /// Original RootCallbacks.playSoundEffect on this same actual Root.
    /// # Safety
    /// Same retained UI Root/hierarchy/component through query and callback.
    unsafe fn play_sound_effect(&self, effect: i32) -> Result<(), CallbackFailure>;
    /// Original RootCallbacks.performHapticFeedback, using this Root's Session.
    fn perform_haptic_feedback(&self, effect: i32, always: bool) -> Result<bool, CallbackFailure>;
    /// Same Root's original UnhandledKeyManager, shared with its InputStages.
    /// # Safety
    /// Same UI Root, key event and complete target/source through callbacks/CF release.
    unsafe fn dispatch_unhandled_key_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure>;
    /// Posts the original asynchronous H message carrying a key from the IME.
    fn dispatch_key_from_ime(&self, event: Option<Arc<crate::native_key_event::KeyEvent>>)
        -> Result<(), CallbackFailure>;
    /// Posts this Root's original touch-mode change to its existing Handler.
    unsafe fn notify_touch_mode_changed(&self, mode: bool) -> Result<(), CallbackFailure>;
    /// Same Root's original final InsetsController and complete outward source.
    fn window_insets_controller_reference(&self)->Result<native_application_abi::Reference,CallbackFailure>;
    /// Original getDisplayId from this Root's actual mDisplay, not View Context.
    fn display_id(&self) -> Result<i32, CallbackFailure>;
    /// Same Root.mContext.getSystemService(InputMethodManager.class).
    fn context_input_method_manager(&self)
        -> Result<Option<crate::native_input_method_manager_reference::InputMethodManagerReference>, CallbackFailure>;
    /// Original getLocationOnScreen compatibility offset on this same Root.
    /// # Safety
    /// Complete actual Root/hierarchy source and at least two writable integers.
    unsafe fn apply_view_location_sandboxing(&self, location: &mut [i32]) -> Result<(), CallbackFailure>;
    /// Current real window display frame, optionally inset by the live visible insets.
    /// # Safety
    /// Keep the attached Root and its Context source on their owner through the read.
    unsafe fn window_display_frame(&self, visible: bool) -> Result<crate::native_rect::Rect, CallbackFailure>;
    /// Same original final mChoreographer, not a caller-thread getInstance lookup.
    fn choreographer(&self) -> Arc<crate::native_choreographer::Choreographer>;
    /// Original getSurfaceControl returns the same final wrapper, even when invalid.
    fn surface_control(&self) -> Arc<crate::native_surface_control_client::SurfaceControl>;
    /// Returns this Root's current AttachInfo renderer for FrameTracker.
    fn frame_metrics_renderer(&self) -> Option<crate::native_threaded_renderer_reference::ThreadedRendererReference>;
    /// Registers a Surface callback in the same Root list used by traversal.
    fn add_surface_changed_callback(&self, callback: Arc<dyn SurfaceChangedCallback>);
    /// Removes the original callback by allocation identity on the Root thread.
    fn remove_surface_changed_callback(&self, callback: &Arc<dyn SurfaceChangedCallback>);
    /// Same AttachedSurfaceControl original merge/apply path, on UI.
    /// # Safety
    /// Invoke on this actual Root's original UI/Looper owner. Retain the complete
    /// Root/View/component/code and the same allocating TransactionObject through
    /// its synchronous native borrow, traversal scheduling and failure release
    /// RETURN; queued traversal keeps the Root's original outward source.
    unsafe fn apply_transaction_on_draw(&self,
        transaction:&crate::native_surface_control_client::sdk_transaction::TransactionObject)->Result<bool,CallbackFailure>;
    /// Original next-frame registration, including null-renderer and Exception logging.
    /// # Safety
    /// Same retained Root/main owner. The callback supplies its whole outward
    /// sources before UI unblock and supports original RT invocation/release.
    unsafe fn register_rt_frame_callback(&self,
        callback: Arc<dyn crate::native_hardware_renderer::FrameDrawingCallback>);
    /// Original mergeWithNextTransaction, on the actual RT callback owner.
    /// # Safety
    /// Retain the same Root and transaction through native merge/apply and release.
    unsafe fn merge_surface_transaction(&self,
        transaction: &mut crate::native_surface_control_client::Transaction, frame: i64);
    /// Original getView().invalidate(), including null getView's NPE.
    /// # Safety
    /// Same actual Root/main owner and complete View/component/image lease.
    unsafe fn invalidate_view(&self) -> Result<(), CallbackFailure>;
    /// Original getAccessibilityFocusedHost() == the same live base View.
    /// The identity is compared synchronously, never stored or dereferenced.
    fn is_accessibility_focused_host(&self, view_identity: usize) -> bool;
    /// Original same Root's nullable getAccessibilityFocusedHost; no second state owner.
    /// # Safety
    /// The caller uses the host on the original Root's UI thread.
    unsafe fn accessibility_focused_view(&self) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure>;
    /// Installs the actual View as the nonvirtual accessibility focus host.
    unsafe fn set_accessibility_focus_host(&self, view: &crate::native_view::ViewReference)
        -> Result<(), CallbackFailure>;
    /// Original findAccessibilityFocusHost(true)'s live host/descendant query,
    /// followed by that captured host's clearAccessibilityFocus, not merely a
    /// setAccessibilityFocus(null, null). This stays with the concrete Root
    /// only to avoid the original View/Root crate dependency cycle.
    /// # Safety
    /// Same original main owner, retaining the live ancestor View and complete
    /// Root/component/code through the host call. The
    /// ancestor identity is used only for equality, never dereferenced/stored.
    unsafe fn clear_accessibility_focus_host_in_descendants(&self, ancestor_identity: usize)
        -> Result<(), CallbackFailure>;
    /// View.clearAccessibilityFocus's original getFocusedHost ->
    /// isViewDescendantOf -> setAccessibilityFocus(null, null) sequence on this
    /// same Root. Kept together only to avoid the View/Root crate type cycle.
    /// # Safety
    /// On the original main owner, retain the actual ancestor View and this
    /// complete Root/component/code throughout. ancestor_identity is exactly
    /// that live base View's address, used only for synchronous equality: never
    /// dereferenced, queued, stored or resolved through a registry.
    unsafe fn clear_accessibility_focus_if_descendant(&self, ancestor_identity: usize)
        -> Result<(), CallbackFailure>;
    /// Original same ImeFocusController query reached by View.hasImeFocus.
    fn has_ime_focus(&self) -> bool;
    /// Original same H13 deduplication and dispatch from IMM.
    /// # Safety
    /// Use this same complete Root on its original UI/hierarchy owner. Retain the
    /// actual View, callback and component/code sources through synchronous work
    /// and failure release; queued uses keep their original outward sources.
    unsafe fn dispatch_check_focus(&self) -> Result<(), CallbackFailure>;
    /// Original renderer timing writes on this actual Root, not a new frame cache.
    /// # Safety
    /// Use this same complete Root on its original UI/hierarchy owner. Retain the
    /// actual View, callback and component/code sources through synchronous work
    /// and failure release; queued uses keep their original outward sources.
    unsafe fn mark_draw_start(&self);
    /// Original nullable AttachInfo renderer notification before inflation.
    /// # Safety
    /// Same retained Root and serialized hierarchy/renderer caller. Native work
    /// is posted to this renderer's existing RT queue before its final release.
    unsafe fn notify_renderer_of_expensive_frame(&self);
    /// Original same Choreographer FrameInfo, populated/reset before input notification.
    /// # Safety
    /// Use this same complete Root on its original UI/hierarchy owner. Retain the
    /// actual View, callback and component/code sources through synchronous work
    /// and failure release; queued uses keep their original outward sources.
    unsafe fn updated_frame_info(&self) -> Arc<Mutex<crate::native_frame_info::FrameInfo>>;
    /// Original lost-surface recovery commits forceRelayout before requestLayout.
    /// # Safety
    /// Use this same complete Root on its original UI/hierarchy owner. Retain the
    /// actual View, callback and component/code sources through synchronous work
    /// and failure release; queued uses keep their original outward sources.
    unsafe fn force_relayout_after_surface_loss(&self) -> Result<(), CallbackFailure>;
    /// Original Root.invalidate reached by SYNC_REDRAW_REQUESTED.
    /// # Safety
    /// Use this same complete Root on its original UI/hierarchy owner. Retain the
    /// actual View, callback and component/code sources through synchronous work
    /// and failure release; queued uses keep their original outward sources.
    unsafe fn invalidate_after_draw(&self) -> Result<(), CallbackFailure>;
    /// Original same attached renderer registration; null renderer remains a no-op.
    /// # Safety
    /// Caller retains the actual mature animator and View/Root until return.
    unsafe fn register_vector_drawable_animator(&self, animator: *mut std::ffi::c_void)
        -> Result<(), CallbackFailure>;
    /// Original dispatchResized immediate caller prefix, not a main-queue hop.
    fn prepare_window_resize(&self, report: WindowResizeReport)
        -> Result<WindowResizeReport, CallbackFailure>;
    /// Original dispatchMoved translation and Java double-to-int narrowing.
    fn prepare_window_move(&self, x: i32, y: i32) -> (i32, i32);
    /// H4/H5 deliver onStateChanged before handleResized, including !mAdded.
    /// # Safety
    /// Same original H/main owner and complete Root/APP code lease.
    unsafe fn handle_window_resized(&self, report: WindowResizeReport) -> Result<(), CallbackFailure>;
    /// Original H23 setFrame and maybeHandleWindowMove when mAdded is true.
    /// # Safety
    /// Same actual H/main owner and complete Root/APP code lease.
    unsafe fn handle_window_moved(&self, x: i32, y: i32) -> Result<(), CallbackFailure>;
    /// Original Binder-caller prefix: same-pid copies, optional translator,
    /// then IME tracing. This is not an H/main-local View operation.
    fn prepare_insets_control_changed(&self,
        state: Option<Arc<Mutex<crate::native_insets_state::InsetsState>>>,
        controls: Option<Arc<crate::native_insets_source_control::ControlList>>)
        -> Result<(Option<Arc<Mutex<crate::native_insets_state::InsetsState>>>,
            Option<Arc<crate::native_insets_source_control::ControlList>>), CallbackFailure>;
    /// Original W immediate tracing on its calling Binder/local thread.
    /// The actual Context getter preserves its own shared fields and virtual
    /// Resources callback contract; it must not borrow a main-only Rc façade.
    fn trigger_insets_client_dump(&self, tracing: &crate::native_ime_tracing::ImeTracing,
        where_: &[u16]) -> Result<(), CallbackFailure>;
    /// MSG_INSETS_CONTROL_CHANGED delivers state before testing mAdded/controls.
    /// # Safety
    /// The same actual H/main owner and full Root/image are retained through return.
    unsafe fn handle_insets_control_changed(&self,
        state: Option<Arc<Mutex<crate::native_insets_state::InsetsState>>>,
        controls: Option<Arc<crate::native_insets_source_control::ControlList>>)
        -> Result<(), CallbackFailure>;
    /// Original MSG_SHOW_INSETS/MSG_HIDE_INSETS, with the same nullable token.
    /// # Safety
    /// Same original H/main owner and complete component/image lease.
    unsafe fn handle_insets_request(&self, show: bool, types: i32, from_ime: bool,
        token: Option<Arc<crate::native_ime_tracker_token::Token>>) -> Result<(), CallbackFailure>;
    /// Same original AttachInfo.mContentOnApplyWindowInsetsListener assignment.
    /// # Safety
    /// Actual Root/main owner and complete original listener/component/code lease.
    unsafe fn set_on_content_apply_window_insets_listener(&self,
        listener: Option<Arc<dyn crate::native_window_content_insets::OnContentApplyWindowInsetsListener>>)
        -> Result<(), CallbackFailure>;
    /// Original inner H escaping through an attached View.getHandler. This is
    /// the same Handler identity, with the complete enclosing Root retained by
    /// the returned public reference; no main-local virtual operation runs.
    fn rooted_handler(&self) -> Result<native_handler_runtime::Handler, CallbackFailure>;
    /// Original View.getRootWindowInsets reads this same Root's cached value,
    /// reconstructing it from the current resources and InsetsController only
    /// when required. The value owner does not retain a second Root/Context.
    /// # Safety
    /// Run on the retained actual Root's original main owner and APP image.
    unsafe fn get_window_insets(&self, force_construct: bool)
        -> Result<Arc<crate::native_window_insets::WindowInsets>, CallbackFailure>;
    /// ViewRootImpl.onMovedToDisplay receives the original nullable report object.
    /// # Safety
    /// Run on this actual Root's original main owner with its complete lease.
    unsafe fn on_moved_to_display(&self, display_id: i32,
        configuration: Option<&ConfigurationReference>) -> Result<(), CallbackFailure>;
    /// ViewRootImpl.updateConfiguration follows the moved-display call.
    /// # Safety
    /// Same actual main owner and whole component/image as the preceding call.
    unsafe fn update_configuration(&self, display_id: i32) -> Result<(), CallbackFailure>;
    /// Original preserved-window callback rebinding on this same attached Root.
    /// # Safety
    /// Root/View virtual callbacks stay on this retained Root's main owner.
    unsafe fn notify_child_rebuilt(&self) -> Result<(), CallbackFailure>;
    /// Same Root-owned mWindowAttributes, not the pending Window/addView argument.
    /// # Safety
    /// Read this same retained Root on its original main owner.
    unsafe fn window_attributes(&self)
        -> crate::native_window_manager_layout_params::WindowAttributesReference;
    /// # Safety
    /// Use this same complete Root on its original UI/hierarchy owner. Retain the
    /// actual View, callback and component/code sources through synchronous work
    /// and failure release; queued uses keep their original outward sources.
    unsafe fn request_invalidate_root_render_node(&self);
    /// Original nullable ActivityConfigCallback setter used before immediate removal.
    /// # Safety
    /// Assign on this actual Root's main owner; retire the replaced lease safely.
    unsafe fn set_activity_config_callback(&self, callback: Option<crate::native_view_root_impl::ActivityConfigCallbackReference>);
    /// Same Root-owned dispatcher allocation; a partial constructor may still be null.
    fn on_back_invoked_dispatcher(&self)
        -> Option<Arc<crate::native_window_on_back_invoked_dispatcher::WindowOnBackInvokedDispatcher>>;
    /// Original same live WindowCallbacks list, not a second callback registry.
    /// # Safety
    /// Use this same complete Root on its original UI/hierarchy owner. Retain the
    /// actual View, callback and component/code sources through synchronous work
    /// and failure release; queued uses keep their original outward sources.
    unsafe fn add_window_callbacks(&self, callback: Option<Arc<dyn crate::native_view_root_impl::WindowCallbacks>>);
    /// Original reportDrawFinish reads and decrements only this Root's latch.
    /// # Safety
    /// Use this same complete Root on its original UI/hierarchy owner. Retain the
    /// actual View, callback and component/code sources through synchronous work
    /// and failure release; queued uses keep their original outward sources.
    unsafe fn report_draw_finish(&self);
    /// Original Root mInLayout query, not inferred traversal readiness.
    fn is_in_layout(&self) -> bool;
    /// Original requestLayoutDuringLayout, retaining the same actual View in
    /// this Root's requester list before returning the first/second-pass gate.
    /// # Safety
    /// Same main hierarchy owner and complete requester/Root through RETURN.
    unsafe fn request_layout_during_layout(&self, view: &native_application_abi::Reference)
        -> Result<bool, CallbackFailure>;
    /// Original selected Decor/Object identity removal from that same list.
    /// # Safety
    /// Use this same complete Root on its original UI/hierarchy owner. Retain the
    /// actual View, callback and component/code sources through synchronous work
    /// and failure release; queued uses keep their original outward sources.
    unsafe fn remove_window_callbacks(&self, callback: Option<&Arc<dyn crate::native_view_root_impl::WindowCallbacks>>);
    /// Original ImeFocusController callback at View's detach dispatch point.
    /// # Safety
    /// Call on this same Root's original UI owner during its actual View detach.
    /// view borrows the original whole View allocation/reference, not a foreign
    /// erased object; retain Root, View and component/code through virtual work
    /// and original failure release, with no extra storage guard across calls.
    unsafe fn on_view_detached_from_window(&self, view: &native_application_abi::Reference)
        -> Result<(), CallbackFailure>;
    /// Same Root's ImeFocusController notification from an actual View callback.
    /// # Safety
    /// Original UI owner; nullable view is the actual whole View Reference,
    /// retained with this Root and component/code throughout virtual work.
    unsafe fn on_view_focus_changed(&self, view: Option<&native_application_abi::Reference>,
        focused: bool) -> Result<(), CallbackFailure>;
    /// Same Root's HandwritingInitiator callback after a delegate gains focus.
    /// # Safety
    /// Original UI owner and actual View/Root/component sources.
    unsafe fn on_delegate_view_focused(&self, view: &native_application_abi::Reference)
        -> Result<(), CallbackFailure>;
    /// Original View.cleanupDraw cancellation, using this same View object identity.
    /// # Safety
    /// Call on the same Root's UI owner. The token is this actual complete View's
    /// existing object_token(), not a root/window token or a recreated identity.
    /// Caller retains that SAME whole View/component/code through synchronous
    /// cancellation and final release of queued roots. No dereference or escape
    /// of the identity, nor storage guard over callbacks/final release, is allowed.
    unsafe fn cancel_invalidate(&self, view: ObjectToken)
        -> Result<(), CallbackFailure>;
    /// Original asynchronous View.postInvalidateDelayed producer on its calling
    /// thread, with the same Root Handler and actual View object source.
    fn dispatch_invalidate_delayed(&self, view: &native_application_abi::Reference, delay_millis: i64)
        -> Result<(), CallbackFailure>;
    /// Original no-rectangle postInvalidateOnAnimation admission on its calling
    /// thread. Queued records retain the SAME whole View and Root sources.
    fn dispatch_invalidate_on_animation(&self, view: &native_application_abi::Reference)
        -> Result<(), CallbackFailure>;
    /// Original View Runnable gesture tracker update followed by H30.
    /// # Safety
    /// view is the same resident View reference; Root/component/image stay retained on main.
    unsafe fn update_gesture_exclusion_for_view(&self, view: &native_application_abi::Reference)
        -> Result<(), CallbackFailure>;
    /// Original same two KeepClear trackers followed by H35.
    /// # Safety
    /// Same original main caller and retained whole View/Root.
    unsafe fn update_keep_clear_for_view(&self, view: &native_application_abi::Reference)
        -> Result<(), CallbackFailure>;
    /// Original getHandwritingInitiator().updateHandwritingAreasForView.
    /// # Safety
    /// Same serialized Root/main owner and whole View/component/image.
    unsafe fn update_handwriting_for_view(&self, view: &native_application_abi::Reference)
        -> Result<(), CallbackFailure>;
    /// Original notification to this same Root's HandwritingInitiator.
    /// # Safety
    /// The Root and View are live original references through the connection callback.
    unsafe fn input_connection_closed(&self, view: &native_application_abi::Reference)
        -> Result<(), CallbackFailure>;
    /// Notifies this Root's HandwritingInitiator about the accepted InputConnection.
    /// # Safety
    /// Retain the original View and Root on their main owner through the callback.
    unsafe fn input_connection_created(&self, view: &native_application_abi::Reference)
        -> Result<(), CallbackFailure>;
    /// Original compat fake focus, on the actual attached Root rather than its View flag.
    /// # Safety
    /// The actual View/component/image remains on its original main queue.
    unsafe fn dispatch_compat_fake_focus(&self) -> Result<(), CallbackFailure>;
    /// ViewRootHandler.MSG_DISPATCH_APP_VISIBILITY calls this actual Root on its
    /// original owner. W never interprets Root's main-local state on a Binder thread.
    /// # Safety
    /// The original H runs this message on its retained actual Root's main owner.
    unsafe fn handle_app_visibility(&self, visible: bool) -> Result<(), CallbackFailure>;
    /// Handles MSG_CLOSE_SYSTEM_DIALOGS on this ViewRoot's existing Handler.
    ///
    /// # Safety
    /// The caller runs on the attached ViewRoot's owning thread.
    unsafe fn handle_close_system_dialogs(&self, reason: Option<&[u16]>) -> Result<(), CallbackFailure>;
    /// Original MSG_DISPATCH_GET_NEW_SURFACE: commit newSurface/fullRedraw then traversal.
    /// # Safety
    /// Same actual H/main owner and whole Root/component/image as visibility.
    unsafe fn handle_get_new_surface(&self) -> Result<(), CallbackFailure>;
    /// Original W/H25 callback. This is not used by Activity WindowState's
    /// onExitAnimationDone; wallpaper's BaseIWindow receiver is separately empty.
    /// # Safety
    /// The same retained Root's original H/main owner executes the message.
    unsafe fn handle_window_shown(&self) -> Result<(), CallbackFailure>;
    /// Original queued MSG_UPDATE_POINTER_ICON on the ViewRoot's own Looper.
    /// # Safety
    /// The original W/H receiver and its retained MotionEvent stay live through return.
    unsafe fn handle_update_pointer_icon(&self, event: &crate::native_motion_event::MotionEvent)
        -> Result<(), CallbackFailure>;
}

/// Non-owning inward edge from the Root-owned View hierarchy back to that same Root.
#[derive(Clone)]
pub struct ViewRootBinding(pub(super) Weak<dyn ConfigurationRoot>);
impl ViewRootBinding {
    /// Promotes the same live allocation for an active caller; expiration is not null.
    pub fn rooted(&self) -> Option<ViewRootPin> {
        self.0.upgrade().map(ViewRootPin)
    }
}

/// Pure same-allocation pin. It has no whole support/API or UI-call promise.
/// Original field readers may capture it under a storage lock, then issue a
/// complete or explicitly scoped carrier outside that lock.
#[derive(Clone)]
pub struct ViewRootPin(pub(super) Arc<dyn ConfigurationRoot>);
impl ViewRootPin {
    /// Pin the actual Root allocation without granting a complete carrier.
    /// # Safety
    /// `root` is the original allocation; its actual caller holds the required
    /// owner support for physical access. UI methods retain their original thread contract.
    pub unsafe fn from_main_root(root: Arc<dyn ConfigurationRoot>) -> Self { Self(root) }
    /// Non-owning reverse binding to this same Root allocation.
    pub fn inward_binding(&self) -> ViewRootBinding { ViewRootBinding(Arc::downgrade(&self.0)) }
    /// Physical allocation identity, independent of API support wrappers.
    pub fn allocation_identity(&self) -> usize { Arc::as_ptr(&self.0).cast::<()>() as usize }
    /// Complete an independent same-Root holder before an outward acceptance.
    pub fn into_owned(&self) -> Result<ViewRootReference, CallbackFailure> {
        let support = self.0.lifetime_source()?;
        Ok(ViewRootReference(self.0.clone(), support))
    }
    /// Accept the original owning lease for this same physical Root.
    pub fn support(&self) -> Result<native_application_abi::SourceLease, CallbackFailure> {
        self.0.lifetime_source()
    }
}
/// Complete same-Root API/independent holder. Cloning retains this issued pair;
/// no resident Root/Parent field stores it back into that same Root.
#[derive(Clone)]
pub struct ViewRootReference(pub(super) Arc<dyn ConfigurationRoot>, pub(super) native_application_abi::SourceLease);
impl ViewRootReference {
    /// Pair the original independent issuer's physical pin and owning source.
    /// # Safety
    /// source holds this SAME Root, its actual Context/code and Observer captures
    /// through callback, failure and final release RETURN. No field selection is
    /// needed: each original Observer operation selects its own current snapshot.
    pub unsafe fn from_owned_source(pin: ViewRootPin, source: native_application_abi::SourceLease) -> Self {
        Self(pin.0, source)
    }
    /// Shallow clone of this reference's already-completed support.
    pub fn source(&self) -> native_application_abi::SourceLease { self.1.clone() }
    /// Same physical Root without copying this reference's support promise.
    pub fn physical_pin(&self) -> ViewRootPin { ViewRootPin(self.0.clone()) }
    /// Original ViewRootImpl.isLayoutRequested on this retained root.
    pub(crate) fn is_layout_requested(&self) -> bool { self.0.has_layout_request() }
    /// # Safety
    /// The original root is accessed on its hierarchy Looper.
    pub(crate) unsafe fn ensure_touch_mode(&self, touch: bool) -> Result<bool, CallbackFailure> {
        unsafe { self.0.ensure_touch_mode(touch) }
    }
    /// Original sound callback on this same Root, preserving its owned failure.
    /// # Safety
    /// Same original UI Root/hierarchy and source through callback/release RETURN.
    pub unsafe fn play_sound_effect(&self, effect: i32) -> Result<(), CallbackFailure> {
        self.0.play_sound_effect(effect)
    }
    /// Original feedback callback, including its display and Session gates.
    pub fn perform_haptic_feedback(&self, effect: i32, always: bool) -> Result<bool, CallbackFailure> {
        self.0.perform_haptic_feedback(effect, always)
    }
    /// Original unhandled-key dispatch on this same Root and manager instance.
    /// # Safety
    /// Same original UI Root, event and complete source through callback/CF release.
    pub unsafe fn dispatch_unhandled_key_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        self.0.dispatch_unhandled_key_event(event)
    }
    /// Queues a key from the IME on this Root's original Handler.
    pub fn dispatch_key_from_ime(&self, event: Option<Arc<crate::native_key_event::KeyEvent>>)
        -> Result<(), CallbackFailure> {
        self.0.dispatch_key_from_ime(event)
    }
    /// Queues the original ViewRoot touch-mode message on this same Root.
    /// # Safety
    /// Keep the original Root, Context and Handler live through the synchronous enqueue.
    pub unsafe fn notify_touch_mode_changed(&self, mode: bool) -> Result<(), CallbackFailure> {
        self.0.notify_touch_mode_changed(mode)
    }
    /// Returns this same Root's final InsetsController with its complete outward
    /// source; an absent controller preserves the original null-pointer failure.
    pub fn window_insets_controller_reference(&self)->Result<native_application_abi::Reference,CallbackFailure>{
        self.0.window_insets_controller_reference()
    }
    /// Reads this Root's actual mDisplay ID, preserving a missing display's
    /// null-pointer failure rather than substituting the View Context's display.
    pub fn display_id(&self) -> Result<i32, CallbackFailure> { self.0.display_id() }
    /// Queries this Root's same Context for its InputMethodManager, preserving
    /// both the nullable service result and the original getter failure.
    pub fn input_method_manager(&self)
        -> Result<Option<crate::native_input_method_manager_reference::InputMethodManagerReference>, CallbackFailure> {
        self.0.context_input_method_manager()
    }
    /// # Safety
    /// Same complete original Root/hierarchy source and at least two integers.
    pub unsafe fn apply_view_location_sandboxing(&self, location: &mut [i32]) -> Result<(), CallbackFailure> {
        self.0.apply_view_location_sandboxing(location)
    }
    /// Original attached View window display-frame query on the same Root.
    /// # Safety
    /// Keep the attached Root and its Context source on their owner through the read.
    pub(crate) unsafe fn window_display_frame(&self, visible: bool) -> Result<crate::native_rect::Rect, CallbackFailure> {
        unsafe { self.0.window_display_frame(visible) }
    }
    /// Same attached Root's original final Choreographer allocation.
    pub fn choreographer(&self) -> Arc<crate::native_choreographer::Choreographer> {
        self.0.choreographer()
    }
    /// Returns the same final SurfaceControl wrapper, without constructing a surface.
    pub fn surface_control(&self) -> Arc<crate::native_surface_control_client::SurfaceControl> {
        self.0.surface_control()
    }
    /// Returns the original renderer associated with this retained Root.
    pub fn frame_metrics_renderer(&self) -> Option<crate::native_threaded_renderer_reference::ThreadedRendererReference> {
        self.0.frame_metrics_renderer()
    }
    /// Attaches a Surface listener to this Root on its original Handler thread.
    pub fn add_surface_changed_callback(&self, callback: Arc<dyn SurfaceChangedCallback>) {
        self.0.add_surface_changed_callback(callback);
    }
    /// Detaches the same listener on this Root's original Handler thread.
    pub fn remove_surface_changed_callback(&self, callback: &Arc<dyn SurfaceChangedCallback>) {
        self.0.remove_surface_changed_callback(callback);
    }
    /// # Safety
    /// Same Root/transaction on this hierarchy's original UI thread.
    pub unsafe fn apply_transaction_on_draw(&self,
        transaction:&crate::native_surface_control_client::sdk_transaction::TransactionObject)->Result<bool,CallbackFailure>{
        self.0.apply_transaction_on_draw(transaction)
    }
    /// Original registerRtFrameCallback on this retained Root.
    /// # Safety
    /// Same Root/main owner; callback roots and RT release meet the trait contract.
    pub unsafe fn register_rt_frame_callback(&self,
        callback: Arc<dyn crate::native_hardware_renderer::FrameDrawingCallback>) {
        self.0.register_rt_frame_callback(callback);
    }
    /// Same original Root/transaction merge or immediate apply.
    /// # Safety
    /// Actual RT callback retains this whole Root and supplied transaction.
    pub unsafe fn merge_surface_transaction(&self,
        transaction: &mut crate::native_surface_control_client::Transaction, frame: i64) {
        self.0.merge_surface_transaction(transaction, frame);
    }
    /// Original getView().invalidate().
    /// # Safety
    /// Actual main caller retains the complete Root/View/component/image.
    pub unsafe fn invalidate_view(&self) -> Result<(), CallbackFailure> {
        self.0.invalidate_view()
    }
    /// Compares this same Root's live accessibility host with a base View.
    pub fn is_accessibility_focused_host(&self, view_identity: usize) -> bool {
        self.0.is_accessibility_focused_host(view_identity)
    }
    /// Same original nullable host object, retained by its actual View issuer.
    /// # Safety
    /// Same Root/UI source and original callback owner.
    pub(crate) unsafe fn accessibility_focused_view(&self) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure> {
        self.0.accessibility_focused_view()
    }
    /// Assigns the real accessibility host from its issuing View owner.
    /// # Safety
    /// This Root and the original host are rooted on the housing UI thread.
    pub(crate) unsafe fn set_accessibility_focus_host(&self, view: &crate::native_view::ViewReference)
        -> Result<(), CallbackFailure> {
        self.0.set_accessibility_focus_host(view)
    }
    /// Same Root's captured descendant host receives its original View clear.
    /// # Safety
    /// Same live View/Root/main-owner identity contract as ConfigurationRoot.
    pub unsafe fn clear_accessibility_focus_host_in_descendants(&self, ancestor_identity: usize)
        -> Result<(), CallbackFailure> {
        self.0.clear_accessibility_focus_host_in_descendants(ancestor_identity)
    }
    /// Same actual Root's host query, original parent walk and conditional clear.
    /// # Safety
    /// Same live View/Root/main-owner identity contract as ConfigurationRoot.
    pub unsafe fn clear_accessibility_focus_if_descendant(&self, ancestor_identity: usize)
        -> Result<(), CallbackFailure> {
        self.0.clear_accessibility_focus_if_descendant(ancestor_identity)
    }
    /// Reads the same Root's original ImeFocusController state.
    pub fn has_ime_focus(&self) -> bool { self.0.has_ime_focus() }
    /// # Safety
    /// Same actual Root and original hierarchy owner through message enqueue.
    pub unsafe fn dispatch_check_focus(&self) -> Result<(), CallbackFailure> { self.0.dispatch_check_focus() }
    /// # Safety
    /// Actual retained Root's original renderer/UI owner.
    pub unsafe fn mark_draw_start(&self) { self.0.mark_draw_start(); }
    /// Notifies the same Root's current nullable renderer about upcoming work.
    /// # Safety
    /// Same original hierarchy/renderer caller and complete Root/source through
    /// the notification. The renderer keeps its existing native queue lifetime.
    pub unsafe fn notify_renderer_of_expensive_frame(&self) {
        self.0.notify_renderer_of_expensive_frame();
    }
    /// # Safety
    /// Same original renderer caller and Choreographer singleton.
    pub unsafe fn updated_frame_info(&self) -> Arc<Mutex<crate::native_frame_info::FrameInfo>> {
        self.0.updated_frame_info()
    }
    /// # Safety
    /// Same retained Root and original rendering/relayout caller.
    pub unsafe fn force_relayout_after_surface_loss(&self) -> Result<(), CallbackFailure> {
        self.0.force_relayout_after_surface_loss()
    }
    /// # Safety
    /// Same original Root main owner and all callback roots retained.
    pub unsafe fn invalidate_after_draw(&self) -> Result<(), CallbackFailure> { self.0.invalidate_after_draw() }
    /// Same Root registration reached by its actual ViewAnimationHostBridge.
    /// # Safety
    /// Same original animator allocation is retained through this synchronous call.
    pub unsafe fn register_vector_drawable_animator(&self, animator: *mut std::ffi::c_void)
        -> Result<(), CallbackFailure> { self.0.register_vector_drawable_animator(animator) }
    pub(in crate::native_view_root_impl) fn prepare_window_resize(&self, report: WindowResizeReport)
        -> Result<WindowResizeReport, CallbackFailure> { self.0.prepare_window_resize(report) }
    pub(in crate::native_view_root_impl) fn prepare_window_move(&self, x: i32, y: i32) -> (i32, i32) {
        self.0.prepare_window_move(x, y)
    }
    /// # Safety
    /// Same original H/main owner, with this whole Root lease retained.
    pub(in crate::native_view_root_impl) unsafe fn handle_window_resized(&self, report: WindowResizeReport)
        -> Result<(), CallbackFailure> { self.0.handle_window_resized(report) }
    /// # Safety
    /// Same original H/main owner, with this whole Root lease retained.
    pub(in crate::native_view_root_impl) unsafe fn handle_window_moved(&self, x: i32, y: i32)
        -> Result<(), CallbackFailure> { self.0.handle_window_moved(x, y) }
    pub(in crate::native_view_root_impl) fn prepare_insets_control_changed(&self,
        state: Option<Arc<Mutex<crate::native_insets_state::InsetsState>>>,
        controls: Option<Arc<crate::native_insets_source_control::ControlList>>)
        -> Result<(Option<Arc<Mutex<crate::native_insets_state::InsetsState>>>,
            Option<Arc<crate::native_insets_source_control::ControlList>>), CallbackFailure> {
        self.0.prepare_insets_control_changed(state, controls)
    }
    pub(in crate::native_view_root_impl) fn trigger_insets_client_dump(&self, tracing: &crate::native_ime_tracing::ImeTracing,
        where_: &[u16]) -> Result<(), CallbackFailure> {
        self.0.trigger_insets_client_dump(tracing, where_)
    }
    /// # Safety
    /// Original same H/main owner, with this whole Root lease still live.
    pub(in crate::native_view_root_impl) unsafe fn handle_insets_control_changed(&self,
        state: Option<Arc<Mutex<crate::native_insets_state::InsetsState>>>,
        controls: Option<Arc<crate::native_insets_source_control::ControlList>>)
        -> Result<(), CallbackFailure> {
        self.0.handle_insets_control_changed(state, controls)
    }
    /// # Safety
    /// Original same H/main owner, with this whole Root lease still live.
    pub(in crate::native_view_root_impl) unsafe fn handle_insets_request(&self, show: bool, types: i32, from_ime: bool,
        token: Option<Arc<crate::native_ime_tracker_token::Token>>) -> Result<(), CallbackFailure> {
        self.0.handle_insets_request(show, types, from_ime, token)
    }
    /// # Safety
    /// The real main-owner Root and original callback image stay live through assignment.
    pub unsafe fn set_on_content_apply_window_insets_listener(&self,
        listener: Option<Arc<dyn crate::native_window_content_insets::OnContentApplyWindowInsetsListener>>)
        -> Result<(), CallbackFailure> {
        self.0.set_on_content_apply_window_insets_listener(listener)
    }
    /// Returns that same original H, retaining this complete Root for an
    /// independent Handler/Message.target consumer rather than only a member.
    pub fn handler(&self) -> Result<native_handler_runtime::Handler, CallbackFailure> {
        self.0.rooted_handler()
    }
    /// Original same Root field queried by View.requestLayout.
    pub fn is_in_layout(&self) -> bool { self.0.is_in_layout() }
    /// # Safety
    /// Same serialized hierarchy, complete requester and original Root source.
    pub unsafe fn request_layout_during_layout(&self, view: &native_application_abi::Reference)
        -> Result<bool, CallbackFailure> {
        self.0.request_layout_during_layout(view)
    }
    /// # Safety
    /// The complete same Root and its Context/image are retained on main for
    /// all virtual resource reads and insets construction in this call.
    pub unsafe fn get_window_insets(&self, force_construct: bool)
        -> Result<Arc<crate::native_window_insets::WindowInsets>, CallbackFailure> {
        self.0.get_window_insets(force_construct)
    }
    /// Original Root-owner handoff; this never creates an Android Root or another queue.
    /// Stores only the original hierarchy's inward reverse edge.
    pub fn inward_binding(&self) -> ViewRootBinding { ViewRootBinding(Arc::downgrade(&self.0)) }
    /// Identity of the actual Root allocation, independent of this lease wrapper.
    pub fn same_instance(&self, other: &Self) -> bool {
        std::ptr::eq(Arc::as_ptr(&self.0).cast::<()>(), Arc::as_ptr(&other.0).cast::<()>())
    }
    /// # Safety
    /// The actual configuration receiver is running on this Root's main owner, with
    /// this independent strong lease live across the complete synchronous operation.
    pub unsafe fn on_moved_to_display(&self, display_id: i32,
        configuration: Option<&ConfigurationReference>) -> Result<(), CallbackFailure> {
        self.0.on_moved_to_display(display_id, configuration)
    }
    /// # Safety
    /// Same actual main owner and retained Root allocation as on_moved_to_display.
    pub unsafe fn update_configuration(&self, display_id: i32) -> Result<(), CallbackFailure> {
        self.0.update_configuration(display_id)
    }
    /// # Safety
    /// Retain this same Root on its actual main owner through the synchronous call.
    pub unsafe fn notify_child_rebuilt(&self) -> Result<(), CallbackFailure> {
        self.0.notify_child_rebuilt()
    }
    /// # Safety
    /// Read only on this retained actual Root's main owner. The returned lease roots
    /// its original mutable LayoutParams object independently of the Root borrow.
    pub unsafe fn window_attributes(&self)
        -> crate::native_window_manager_layout_params::WindowAttributesReference {
        self.0.window_attributes()
    }
    /// # Safety
    /// Use this same complete Root on its original UI/hierarchy owner. Retain the
    /// actual View, callback and component/code sources through synchronous work
    /// and failure release; queued uses keep their original outward sources.
    pub unsafe fn request_invalidate_root_render_node(&self) {
        self.0.request_invalidate_root_render_node();
    }
    /// # Safety
    /// The same actual Root's main owner performs this original nullable assignment.
    /// Its implementation must release an overwritten Record lease outside field guards.
    pub unsafe fn set_activity_config_callback(&self,
        callback: Option<crate::native_view_root_impl::ActivityConfigCallbackReference>) {
        self.0.set_activity_config_callback(callback);
    }
    /// Returns the same Root's original nullable WindowOnBackInvokedDispatcher.
    pub fn on_back_invoked_dispatcher(&self)
        -> Option<Arc<crate::native_window_on_back_invoked_dispatcher::WindowOnBackInvokedDispatcher>> {
        self.0.on_back_invoked_dispatcher()
    }
    /// # Safety
    /// Same actual Root/Decor main owner and complete source throughout registration.
    pub unsafe fn add_window_callbacks(&self, callback: Option<Arc<dyn crate::native_view_root_impl::WindowCallbacks>>) {
        self.0.add_window_callbacks(callback);
    }
    /// Original WindowCallbacks completion on this same Root.
    /// # Safety
    /// Same original callback owner and live Root allocation.
    pub unsafe fn report_draw_finish(&self) { self.0.report_draw_finish(); }
    /// # Safety
    /// Same actual Root/Decor main owner and callback allocation retained through release.
    pub unsafe fn remove_window_callbacks(&self, callback: Option<&Arc<dyn crate::native_view_root_impl::WindowCallbacks>>) {
        self.0.remove_window_callbacks(callback);
    }
    /// # Safety
    /// view is the real same resident View lease, on this retained Root's main owner.
    pub unsafe fn on_view_detached_from_window(&self, view: &native_application_abi::Reference)
        -> Result<(), CallbackFailure> { self.0.on_view_detached_from_window(view) }
    /// # Safety
    /// Same Root's UI owner and whole View/component leases through the call.
    pub unsafe fn on_view_focus_changed(&self, view: Option<&native_application_abi::Reference>,
        focused: bool) -> Result<(), CallbackFailure> {
        self.0.on_view_focus_changed(view, focused)
    }
    /// # Safety
    /// Same Root's UI owner and original delegate View/component source.
    pub unsafe fn on_delegate_view_focused(&self, view: &native_application_abi::Reference)
        -> Result<(), CallbackFailure> { self.0.on_delegate_view_focused(view) }
    /// # Safety
    /// view is the actual complete View's object_token(); caller retains that
    /// whole View/source and this Root on their main owner through cancellation.
    pub unsafe fn cancel_invalidate(&self, view: ObjectToken)
        -> Result<(), CallbackFailure> { self.0.cancel_invalidate(view) }
    /// Same original queue producer; this performs no synchronous View virtual call.
    pub fn dispatch_invalidate_delayed(&self, view: &native_application_abi::Reference, delay_millis: i64)
        -> Result<(), CallbackFailure> { self.0.dispatch_invalidate_delayed(view, delay_millis) }
    /// Same original animation queue and Runnable identity, without a new H.
    pub fn dispatch_invalidate_on_animation(&self, view: &native_application_abi::Reference)
        -> Result<(), CallbackFailure> { self.0.dispatch_invalidate_on_animation(view) }
    /// # Safety
    /// Same retained resident View and main Root owner as the required method.
    pub unsafe fn update_gesture_exclusion_for_view(&self, view: &native_application_abi::Reference)
        -> Result<(), CallbackFailure> { self.0.update_gesture_exclusion_for_view(view) }
    /// # Safety
    /// Same original main Root and whole resident View reference.
    pub unsafe fn update_keep_clear_for_view(&self, view: &native_application_abi::Reference)
        -> Result<(), CallbackFailure> { self.0.update_keep_clear_for_view(view) }
    /// # Safety
    /// Same original Root/main owner and whole resident View reference.
    pub unsafe fn update_handwriting_for_view(&self, view: &native_application_abi::Reference)
        -> Result<(), CallbackFailure> { self.0.update_handwriting_for_view(view) }
    /// Original notification to this same Root's HandwritingInitiator.
    /// # Safety
    /// The Root and View are live original references through the connection callback.
    pub unsafe fn input_connection_closed(&self, view: &native_application_abi::Reference)
        -> Result<(), CallbackFailure> { self.0.input_connection_closed(view) }
    /// # Safety
    /// Retain the original View and Root on their main owner through the callback.
    pub unsafe fn input_connection_created(&self, view: &native_application_abi::Reference)
        -> Result<(), CallbackFailure> { self.0.input_connection_created(view) }
    /// # Safety
    /// This synchronous input callback runs only on its retained actual Root's main owner.
    pub unsafe fn dispatch_compat_fake_focus(&self) -> Result<(), CallbackFailure> {
        self.0.dispatch_compat_fake_focus()
    }
    /// # Safety
    /// This Root's original Handler is executing the queued message on its owner,
    /// with the whole same Root retained through the callback.
    pub(in crate::native_view_root_impl) unsafe fn handle_app_visibility(&self, visible: bool)
        -> Result<(), CallbackFailure> {
        self.0.handle_app_visibility(visible)
    }
    pub(in crate::native_view_root_impl) unsafe fn handle_close_system_dialogs(&self, reason: Option<&[u16]>)
        -> Result<(), CallbackFailure> {
        self.0.handle_close_system_dialogs(reason)
    }
    /// # Safety
    /// This same Root's original H is dispatching on its owner, with the complete
    /// Root/component/image retained through every update.
    pub(in crate::native_view_root_impl) unsafe fn handle_get_new_surface(&self) -> Result<(), CallbackFailure> {
        self.0.handle_get_new_surface()
    }
    /// # Safety
    /// Same original main H and whole Root/component/image lease.
    pub(in crate::native_view_root_impl) unsafe fn handle_window_shown(&self) -> Result<(), CallbackFailure> {
        self.0.handle_window_shown()
    }
    pub(in crate::native_view_root_impl) unsafe fn handle_update_pointer_icon(&self,
        event: &crate::native_motion_event::MotionEvent) -> Result<(), CallbackFailure> {
        self.0.handle_update_pointer_icon(event)
    }
}

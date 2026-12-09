// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InsetsController.java
// Copyright (C) 2018 The Android Open Source Project

//! Original InsetsController, its local/server states and source-consumer identities.
//! The concrete ViewRoot Host supplies the same Root and Handler. There is no
//! server policy, secondary Insets authority or default Host implementation here.
use native_handler_runtime::{CallbackFailure, Handler};
use crate::native_insets_source_client::InsetsSource;
use crate::native_insets_source_control::{InsetsSourceControl, ControlList};
use crate::native_insets_state::InsetsState;
use crate::native_rect::Rect;
use std::sync::{Arc, Mutex};
use once_cell::sync::OnceCell;
mod source_consumer;
mod ime_source_consumer;
mod animation;
mod resize;
mod control;
mod thread_runner;
mod visibility;
pub use animation::{ControllableInsetsChangedListener, ControllerReference, ControlLoggingListenerReference};
pub mod sdk;
use source_consumer::InsetsSourceConsumer;
use ime_source_consumer::ImeInsetsSourceConsumer;

pub(in crate::native_insets_controller) const ANIMATION_TYPE_NONE: i32 = -1;
pub(in crate::native_insets_controller) const ANIMATION_TYPE_USER: i32 = 2;
const IME: i32 = 8;
const CAPTION: i32 = 4;
const DEFAULT_VISIBLE: i32 = !IME;

/// Original private Runnable submitted to Host.addOnPreDrawRunnable. This
/// resident callback uses inward links to its containing Controller/Root; the
/// actual hierarchy traversal independently retains the whole Root while run.
pub trait PreDrawRunnable: Send + Sync {
    /// # Safety
    /// Same published main owner and enclosing Root/component/image as its Host.
    unsafe fn run(&self) -> Result<(), CallbackFailure>;
}

/// Original Host, implemented by this exact Root's ViewRootInsetsControllerHost.
/// Controller retains this actual Host object. Its reverse Root edge is inward;
/// active/queued/outward Controller calls independently root the complete Root.
pub trait Host: Send + Sync {
    /// Native strong lease of this same original Host's complete enclosing
    /// Root/component/image for a real escaping listener or IMM consumer.
    /// Resident Controller/consumer fields never retain it permanently.
    /// Completes the pair before publication; failures keep same-target partial support.
    fn source_reference(&self) -> Result<native_application_abi::SourceLease, CallbackFailure>;
    /// Reads the original Root-owned Handler, not a new queue or Handler.getMain substitute.
    fn handler(&self) -> Handler;
    /// Original Host.notifyInsetsChanged -> same Root.requestLayout.
    /// # Safety
    /// Invoke on the same actual main owner with the complete Root/component/image retained.
    unsafe fn notify_insets_changed(&self) -> Result<(), CallbackFailure>;
    /// Original Host.updateCompatSysUiVisibility, after the controller clears its stale flag.
    /// # Safety
    /// Same original main owner and complete Root lease as notify_insets_changed.
    unsafe fn update_compat_sys_ui_visibility(&self, visible: i32, requested: i32,
        controllable: i32) -> Result<(), CallbackFailure>;
    /// Original same Session/IWindow requested-visible-types notification.
    /// # Safety
    /// Same original main owner and complete Root lease; preserves RemoteException-only catch.
    unsafe fn update_requested_visible_types(&self, types: i32) -> Result<(), CallbackFailure>;
    /// Original one-shot OnPreDrawListener installation on the live root View.
    /// # Safety
    /// Same actual main owner/complete Root; no traversal or callback is run inline.
    unsafe fn add_on_pre_draw_runnable(&self, runnable: Arc<dyn PreDrawRunnable>)
        -> Result<(), CallbackFailure>;
    /// Original nullable-view dispatches, to that live hierarchy's virtual methods.
    /// # Safety
    /// Same main owner and complete Root/View/listener/image lease.
    unsafe fn dispatch_animation_prepare(&self,
        animation: &Arc<crate::native_window_insets_animation::WindowInsetsAnimation>)
        -> Result<(), CallbackFailure>;
    /// # Safety
    /// Same actual hierarchy/main owner through the complete synchronous callback.
    unsafe fn dispatch_animation_start(&self,
        animation: &Arc<crate::native_window_insets_animation::WindowInsetsAnimation>,
        bounds: Option<Arc<crate::native_window_insets_animation::Bounds>>)
        -> Result<Option<Arc<crate::native_window_insets_animation::Bounds>>, CallbackFailure>;
    /// # Safety
    /// Same actual hierarchy/main owner and read-only running list source.
    unsafe fn dispatch_animation_progress(&self,
        insets: Option<Arc<crate::native_window_insets::WindowInsets>>,
        running: &Arc<Vec<Arc<crate::native_window_insets_animation::WindowInsetsAnimation>>>)
        -> Result<Option<Arc<crate::native_window_insets::WindowInsets>>, CallbackFailure>;
    /// # Safety
    /// Same actual hierarchy/main owner through every callback and final release.
    unsafe fn dispatch_animation_end(&self,
        animation: &Arc<crate::native_window_insets_animation::WindowInsetsAnimation>)
        -> Result<(), CallbackFailure>;
    /// Original Choreographer.CALLBACK_INSETS_ANIMATION, same Runnable identity.
    /// # Safety
    /// Call on the actual Host/main owner; the queue retains its enclosing Root.
    unsafe fn post_insets_animation_callback(&self, callback: &crate::native_choreographer::RunnableCallback)
        -> Result<(), CallbackFailure>;
    /// # Safety
    /// Same original main hierarchy for the virtual callback query.
    unsafe fn has_animation_callbacks(&self) -> Result<bool, CallbackFailure>;
    /// Original Context service read; neither a cached replacement nor a manufactured IMM.
    /// W also evaluates this on its original Binder calling thread. The same
    /// outer Context Resources virtual getter supports that thread contract;
    /// the actual whole component/image remains retained through the call.
    fn input_method_manager(&self)
        -> Result<Option<Arc<crate::native_input_method_manager::InputMethodManager>>, CallbackFailure>;
    /// Same live mView.getWindowToken() AttachInfo read; an absent/unattached
    /// View returns null, never mWindow.asBinder or attrs' application token.
    fn window_token(&self) -> Option<binder::SpIBinder>;
    /// Original nullable Host.getTranslator. Native keeps this same per-Root
    /// CompatibilityInfo.Translator object, not a scale-derived substitute.
    fn translator(&self) -> Option<Arc<crate::native_compatibility_info_translator::Translator>>;
    /// Original live LayoutParams.insetsFlags.behavior, not a Controller copy.
    fn system_bars_behavior(&self) -> i32;
    /// Original explicit-appearance private flag, not the implied legacy flags.
    fn is_system_bars_appearance_controlled(&self) -> bool;
    /// Same live LayoutParams.insetsFlags.appearance.
    fn system_bars_appearance(&self) -> i32;
    /// Original explicit-behavior private flag.
    fn is_system_bars_behavior_controlled(&self) -> bool;
    /// Original Host setter commits flags/value before scheduling traversal.
    /// # Safety
    /// Same Root/main owner and complete component/image through any callbacks.
    unsafe fn set_system_bars_appearance(&self, appearance: i32, mask: i32)
        -> Result<(), CallbackFailure>;
    /// # Safety
    /// Same published Root/main owner and retained whole component/image.
    unsafe fn set_system_bars_behavior(&self, behavior: i32) -> Result<(), CallbackFailure>;
    /// Original Root.mContext, not mView.getContext or an application substitute.
    fn root_view_context(&self) -> Option<Arc<dyn crate::native_view::ViewContext>>;
    /// Original Context resource read and float-space dip conversion.
    /// # Safety
    /// Same original main owner/component and actual virtual Resources getter.
    unsafe fn dip_to_px(&self, dips: i32) -> Result<i32, CallbackFailure>;
    /// Original Host applies this exact parameter array. In the ViewRoot Host,
    /// hardware/visible paths schedule on RT; the other path applies immediately.
    /// # Safety
    /// Same actual Root/main owner and complete hierarchy/component/image lease.
    unsafe fn apply_surface_params(&self,
        params: Vec<crate::native_sync_rt_surface_transaction_applier::SurfaceParams>)
        -> Result<(), CallbackFailure>;
    /// Original RT-ordered release, using the same SurfaceControl object.
    /// # Safety
    /// Same main owner; queued RT work retains this object's original Root/source.
    unsafe fn release_surface_control_from_rt(&self,
        surface: &crate::native_surface_control_client::SurfaceControl) -> Result<(), CallbackFailure>;
}

pub(in crate::native_insets_controller) enum Consumer {
    Source(InsetsSourceConsumer),
    Ime(ImeInsetsSourceConsumer),
}
impl Consumer {
    pub(in crate::native_insets_controller) fn base(&self) -> &InsetsSourceConsumer {
        match self { Self::Source(consumer) => consumer, Self::Ime(consumer) => &consumer.base }
    }
    pub(in crate::native_insets_controller) fn id(&self) -> i32 { self.base().id() }
    pub(in crate::native_insets_controller) fn source_type(&self) -> i32 { self.base().source_type }
    pub(in crate::native_insets_controller) fn control(&self) -> Option<Arc<InsetsSourceControl>> { self.base().control() }
    pub(in crate::native_insets_controller) fn is_requested_visible_awaiting_control(&self) -> bool {
        match self { Self::Source(consumer) => consumer.is_show_requested(),
            Self::Ime(consumer) => consumer.is_requested_visible_awaiting_control() }
    }
    pub(in crate::native_insets_controller) fn set_control(&self, control: Option<Arc<InsetsSourceControl>>,
        show: &mut i32, hide: &mut i32) -> Result<bool, CallbackFailure> {
        match self { Self::Source(consumer) => consumer.set_control(self, control, show, hide),
            Self::Ime(consumer) => consumer.set_control(self, control, show, hide) }
    }
    pub(in crate::native_insets_controller) fn apply_local_visibility_override(&self) -> Result<bool, CallbackFailure> {
        match self { Self::Source(consumer) => Ok(consumer.apply_local_visibility_override()),
            Self::Ime(consumer) => consumer.apply_local_visibility_override() }
    }
    pub(in crate::native_insets_controller) fn on_animation_state_changed(&self, running: bool)
        -> Result<bool, CallbackFailure> {
        match self {
            Self::Source(consumer) => consumer.on_animation_state_changed(self, running),
            Self::Ime(consumer) => consumer.on_animation_state_changed(self, running),
        }
    }
    pub(in crate::native_insets_controller) fn request_show(&self, from_ime: bool, token: Option<&Arc<crate::native_ime_tracker::Token>>)
        -> Result<i32, CallbackFailure> {
        match self {
            // The original base requestShow returns SHOW_IMMEDIATELY and does
            // not touch its state or token. This is not an IME availability default.
            Self::Source(_) => Ok(0),
            Self::Ime(consumer) => consumer.request_show(from_ime, token),
        }
    }
    pub(in crate::native_insets_controller) fn request_hide(&self, from_ime: bool, token: Option<&Arc<crate::native_ime_tracker::Token>>)
        -> Result<(), CallbackFailure> {
        match self {
            Self::Source(_) => Ok(()), // Original base requestHide is empty.
            Self::Ime(consumer) => consumer.request_hide(from_ime, token),
        }
    }
    pub(in crate::native_insets_controller) fn remove_surface(&self) -> Result<(), CallbackFailure> {
        match self { Self::Source(_) => Ok(()), // Original base removeSurface is empty.
            Self::Ime(consumer) => consumer.remove_surface() }
    }
    pub(in crate::native_insets_controller) fn on_perceptible(&self, perceptible: bool) -> Result<(), CallbackFailure> {
        match self { Self::Source(_) => Ok(()), // Original base onPerceptible is empty.
            Self::Ime(consumer) => consumer.on_perceptible(perceptible) }
    }
}

struct Fields {
    frame: Rect,
    source_consumers: Vec<(i32, Arc<Consumer>)>,
    tmp_controls: Vec<(i32, Arc<InsetsSourceControl>)>,
    caption_insets_height: i32,
    compat_sys_ui_visibility_stale: bool,
    existing_types: i32,
    visible_types: i32,
    requested_visible_types: i32,
    reported_requested_visible_types: i32,
    controllable_types: i32,
    disabled_user_animation_types: i32,
    running_animations: Vec<animation::RunningAnimation>,
    last_insets: Option<Arc<crate::native_window_insets::WindowInsets>>,
    window_type: i32,
    last_windowing_mode: i32,
    last_legacy_soft_input_mode: i32,
    last_legacy_window_flags: i32,
    last_legacy_system_ui_flags: i32,
}

/// Original controller allocation. Its two State objects and consumer map are
/// not aliases of the Session's mutable out parameters or the server's State.
pub struct InsetsController {
    host: Arc<dyn Host>,
    handler: Handler,
    state: Mutex<InsetsState>,
    last_dispatched_state: Mutex<InsetsState>,
    ime_source_consumer: OnceCell<Arc<Consumer>>,
    fields: Mutex<Fields>,
    animations: animation::ControllerAnimations,
}
impl InsetsController {
    /// Original WindowInsetsController appearance setter, delegated to this Host.
    /// # Safety
    /// Same original Root/main owner and complete component/image retained.
    pub unsafe fn set_system_bars_appearance(&self, appearance: i32, mask: i32)
        -> Result<(), CallbackFailure> {
        self.host.set_system_bars_appearance(appearance, mask)
    }
    /// Only explicitly requested appearance is returned; implied legacy appearance is hidden.
    pub fn system_bars_appearance(&self) -> i32 {
        if !self.host.is_system_bars_appearance_controlled() { return 0; }
        self.host.system_bars_appearance()
    }
    /// Original behavior setter on the same Host and LayoutParams.
    /// # Safety
    /// Same original Root/main owner and complete component/image retained.
    pub unsafe fn set_system_bars_behavior(&self, behavior: i32) -> Result<(), CallbackFailure> {
        self.host.set_system_bars_behavior(behavior)
    }
    /// Only explicitly requested behavior is returned, not the implied legacy policy.
    pub fn system_bars_behavior(&self) -> i32 {
        if !self.host.is_system_bars_behavior_controlled() { return 0; }
        self.host.system_bars_behavior()
    }
    /// Original controller field; pending replay writes this same animation state.
    pub fn set_animations_disabled(&self, disabled: bool) {
        self.animations.set_animations_disabled(disabled);
    }

    /// Original cancelExistingAnimations over this same controller's runners.
    /// # Safety
    /// Called on the original Host main owner with its complete source retained.
    pub unsafe fn cancel_existing_animations(&self) -> Result<(), CallbackFailure> {
        self.animations.cancel_existing_animations()
    }
    /// Original same mLoggingListener field. Its previous listener releases after
    /// the field guard, not while executing a foreign component final release.
    pub fn set_system_driven_insets_animation_logging_listener(&self,
        listener: Option<ControlLoggingListenerReference>) {
        self.animations.set_logging_listener(listener);
    }
    /// Caption remains an original source in the same state when shell caption is disabled.
    /// # Safety
    /// Same Root/main owner and whole component/image through notifyInsetsChanged.
    pub unsafe fn set_caption_insets_height(&self, height: i32) -> Result<(), CallbackFailure> {
        if crate::native_view_root_impl::caption_on_shell()? { return Ok(()); }
        let changed = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.caption_insets_height == height { false }
            else { fields.caption_insets_height = height; true }
        };
        if changed {
            const CAPTION_ID: i32 = 2; // InsetsSource.createId(null, 0, captionBar()).
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .caption_insets_height != 0 {
                let source = {
                    let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    match state.peek_source(CAPTION_ID) {
                        Some(source) => source.clone(),
                        None => {
                            let source = InsetsSource::new(CAPTION_ID, CAPTION);
                            state.add_source(source.clone());
                            source
                        },
                    }
                };
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                source.set_frame(fields.frame.left, fields.frame.top, fields.frame.right,
                    fields.frame.top.wrapping_add(fields.caption_insets_height));
            } else {
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove_source(CAPTION_ID);
            }
            self.host.notify_insets_changed()?;
        }
        Ok(())
    }
    /// Same immediate callback and partial registration as the original API.
    /// # Safety
    /// Same actual Root/main owner; listener code/image is retained through release.
    pub unsafe fn add_on_controllable_insets_changed_listener(&self,
        listener: Option<Arc<dyn ControllableInsetsChangedListener>>) -> Result<(), CallbackFailure> {
        self.animations.add_controllable_listener(listener)
    }
    /// # Safety
    /// Same actual Root/main owner; equality is the real argument's synchronous callback.
    pub unsafe fn remove_on_controllable_insets_changed_listener(&self,
        listener: Option<&dyn ControllableInsetsChangedListener>) -> Result<(), CallbackFailure> {
        self.animations.remove_controllable_listener(listener)
    }
    /// Original constructor on the actual Host/Root main owner. The owner retains
    /// the Root across constructor callbacks; this creates no extra Handler/queue.
    /// # Safety
    /// Host is that exact live ViewRootInsetsControllerHost; its main component
    /// and image remain rooted through construction and every subsequent active call.
    pub unsafe fn new(host: &Arc<dyn Host>) -> Result<Arc<Self>, CallbackFailure> {
        // Original class static curves are initialized before instance fields,
        // not lazily manufactured once per received control or resize runner.
        animation::initialize_class()?;
        let handler = host.handler();
        // Java field initializers create these two independent states before body
        // assignments. No initial source/control is manufactured by either state.
        let state = InsetsState::new();
        let last_dispatched_state = InsetsState::new();
        let controller = Arc::new_cyclic(|same| Self {
            host: host.clone(), handler,
            state: Mutex::new(state), last_dispatched_state: Mutex::new(last_dispatched_state),
            ime_source_consumer: OnceCell::new(),
            fields: Mutex::new(Fields { frame: Rect::default(), source_consumers: Vec::new(),
                tmp_controls: Vec::new(), caption_insets_height: 0,
                compat_sys_ui_visibility_stale: false, existing_types: 0,
                visible_types: DEFAULT_VISIBLE, requested_visible_types: DEFAULT_VISIBLE,
                reported_requested_visible_types: DEFAULT_VISIBLE, controllable_types: 0,
                disabled_user_animation_types: 0, running_animations: Vec::new(),
                last_insets: None, window_type: 0, last_windowing_mode: 0,
                last_legacy_soft_input_mode: 0, last_legacy_window_flags: 0,
                last_legacy_system_ui_flags: 0 }),
            animations: animation::ControllerAnimations::new(same.clone()),
        });
        let ime = controller.source_consumer(crate::native_insets_source_client::ID_IME, IME);
        assert!(controller.ime_source_consumer.set(ime).is_ok(), "original final IME consumer");
        Ok(controller)
    }
    fn host(&self) -> Arc<dyn Host> {
        self.host.clone()
    }
    fn rooted_ime_consumer(self: &Arc<Self>)
        -> Result<Arc<dyn crate::native_input_method_manager::ImeConsumer>, CallbackFailure> {
        let consumer = self.ime_source_consumer.get().expect("original IME consumer assigned").clone();
        let source = match self.host.source_reference() {
            Ok(source) => source,
            Err(error) => return Err(error.clone()),
        };
        Ok(Arc::new(ime_source_consumer::RootedImeConsumer::new(consumer, self.clone(), source)))
    }
    pub(in crate::native_insets_controller) fn report_perceptible(&self, types: i32, perceptible: bool)
        -> Result<(), CallbackFailure> {
        let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .source_consumers.len();
        for index in 0..count {
            let consumer = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .source_consumers[index].1.clone();
            if consumer.source_type() & types != 0 { consumer.on_perceptible(perceptible)?; }
        }
        Ok(())
    }

    /// Original onWindowFocusGained only invokes the one original IME consumer.
    /// # Safety
    /// This same whole Root is live on its published main owner.
    pub unsafe fn on_window_focus_gained(self: &Arc<Self>, has_view_focus: bool)
        -> Result<(), CallbackFailure> {
        let consumer = self.ime_source_consumer.get().expect("original IME consumer assigned");
        let Consumer::Ime(ime) = consumer.as_ref() else { unreachable!("original IME field class") };
        ime.base.on_window_focus_gained(has_view_focus);
        ime.on_window_focus_gained(self, has_view_focus)
    }

    /// Same original onWindowFocusLost, including matching IMM unregister and
    /// pending-control assignment only after that real synchronous call.
    /// # Safety
    /// Same actual main owner and full enclosing Root/component lease.
    pub unsafe fn on_window_focus_lost(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let consumer = self.ime_source_consumer.get().expect("original IME consumer assigned");
        let Consumer::Ime(ime) = consumer.as_ref() else { unreachable!("original IME field class") };
        ime.base.on_window_focus_lost();
        ime.on_window_focus_lost(self)
    }
    pub(in crate::native_insets_controller) fn source(&self, id: i32) -> Option<InsetsSource> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .peek_source(id).cloned()
    }
    pub(in crate::native_insets_controller) fn last_dispatched_source(&self, id: i32) -> Option<InsetsSource> {
        self.last_dispatched_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .peek_source(id).cloned()
    }
    pub(in crate::native_insets_controller) fn add_source(&self, source: InsetsSource) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).add_source(source);
    }
    /// Reads this same controller's current requested mask, not server visibility.
    pub fn requested_visible_types(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).requested_visible_types
    }

    /// Original getState returns this controller's same mutable State, not a
    /// copy of the Session output. The caller's short field borrow must end
    /// before invoking a Host/View callback or reentering this controller.
    pub fn state(&self) -> &Mutex<InsetsState> { &self.state }

    /// Original full calculateInsets commits legacy scalars BEFORE calculating
    /// and assigns mLastInsets only after success. Its geometry/state are the
    /// controller's same live objects, not the Session's mutable out state.
    pub fn calculate_insets(&self, calculation: crate::native_insets_state::WindowInsetsCalculation)
        -> Result<Arc<crate::native_window_insets::WindowInsets>, CallbackFailure> {
        let frame = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.window_type = calculation.window_type;
            fields.last_windowing_mode = calculation.windowing_mode;
            fields.last_legacy_soft_input_mode = calculation.legacy_soft_input_mode;
            fields.last_legacy_window_flags = calculation.legacy_window_flags;
            fields.last_legacy_system_ui_flags = calculation.legacy_system_ui_flags;
            fields.frame
        };
        let insets = Arc::new(self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .calculate_window_insets(frame, None, calculation, None)?);
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).last_insets, Some(insets.clone()));
        drop(previous);
        Ok(insets)
    }
    /// Calculates visible insets from this controller's same original InsetsState.
    pub fn calculate_visible_insets(&self, window_type: i32, windowing_mode: i32,
        soft_input_mode: i32, window_flags: i32) -> Arc<crate::native_graphics_insets::Insets> {
        let frame = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frame;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .calculate_visible_insets(frame, window_type, windowing_mode, soft_input_mode, window_flags)
    }
    pub(in crate::native_insets_controller) fn set_requested_visible_types(&self, visible: i32, mask: i32) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let requested = (fields.requested_visible_types & !mask) | (visible & mask);
        if requested != fields.requested_visible_types { fields.requested_visible_types = requested; }
    }

    /// Original onFrameChanged notifies before assigning the new Rect values.
    /// # Safety
    /// The whole same Root/component is retained on its original main owner.
    pub unsafe fn on_frame_changed(&self, frame: impl Fn() -> Rect) -> Result<(), CallbackFailure> {
        self.on_frame_changed_with(&frame)
    }
    #[inline(never)]
    unsafe fn on_frame_changed_with(&self, frame: &dyn Fn() -> Rect) -> Result<(), CallbackFailure> {
        // This getter is a short borrow of the caller's same mutable Rect, not a
        // virtual Android operation or a value frozen before notify's reentry.
        let current = frame();
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frame == current {
            return Ok(());
        }
        self.host().notify_insets_changed()?;
        let current = frame();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frame = current;
        Ok(())
    }

    /// Root's Session-return state dispatch, before controls dispatch and frame computation.
    /// # Safety
    /// The complete Root/component/image is live on its original main owner.
    pub unsafe fn on_state_changed(self: &Arc<Self>, state: &InsetsState)
        -> Result<bool, CallbackFailure> {
        let Some(last_state) = self.state_change_prefix(state)? else { return Ok(false); };
        self.state_change_suffix(last_state)?;
        Ok(true)
    }
    /// Same nullable mutable Binder/H argument. Its private field borrow ends
    /// before the first Host/IME/APP callback; the actual object stays retained
    /// throughout this original call rather than being replaced by a snapshot.
    /// # Safety
    /// Same Root/main owner and complete component/image as on_state_changed.
    pub unsafe fn on_state_changed_reference(self: &Arc<Self>, state: Option<&Arc<Mutex<InsetsState>>>)
        -> Result<bool, CallbackFailure> {
        // Class-field evaluation precedes the original null State dereference.
        crate::native_view_root_impl::caption_on_shell()?;
        let state = state.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let last_state = {
            let state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            self.state_change_prefix(&state)?
        };
        let Some(last_state) = last_state else { return Ok(false); };
        self.state_change_suffix(last_state)?;
        Ok(true)
    }
    fn state_change_prefix(self: &Arc<Self>, state: &InsetsState)
        -> Result<Option<InsetsState>, CallbackFailure> {
        let caption_on_shell = crate::native_view_root_impl::caption_on_shell()?;
        let state_changed = if !caption_on_shell {
            let equal = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .equals_excluding(state, true, false)?;
            !equal || self.caption_insets_changed()
        } else {
            !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .equals_excluding(state, false, false)?
        };
        if !state_changed && self.last_dispatched_state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).equals(state)? {
            return Ok(None);
        }
        self.last_dispatched_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .set(state, true);
        let last_state = InsetsState::copy_of(&self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), true);
        self.update_state(state, caption_on_shell)?;
        Ok(Some(last_state))
    }
    // Called only by on_state_changed/on_state_changed_reference, whose
    // original hierarchy-thread and whole Root/code leases cover Host calls.
    unsafe fn state_change_suffix(self: &Arc<Self>, last_state: InsetsState)
        -> Result<(), CallbackFailure> {
        let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_consumers.len();
        for index in (0..count).rev() {
            let consumer = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .source_consumers[index].1.clone();
            consumer.apply_local_visibility_override()?;
        }
        self.update_compat_sys_ui_visibility()?;
        if !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .equals_excluding(&last_state, false, true)? {
            self.host().notify_insets_changed()?;
            if last_state.display_frame() == self.state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).display_frame() {
                self.animations.start_resizing_animation_if_needed(last_state)?;
            }
        }
        Ok(())
    }
    fn caption_insets_changed(&self) -> bool {
        // Same ID from InsetsSource.createId(null, 0, captionBar()) = type index 2.
        let source = self.source(2);
        let height = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).caption_insets_height;
        if source.is_none() && height == 0 { return false; }
        if let Some(source) = source {
            let frame = unsafe { crate::native_insets_source::source_frame(source.as_handle()) };
            if height == frame[3].wrapping_sub(frame[1]) { return false; }
        }
        true
    }
    fn update_state(self: &Arc<Self>, new_state: &InsetsState, caption_on_shell: bool)
        -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .set_for_types(new_state, 0);
        let (mut existing_types, mut visible_types, mut disabled_types, mut cancelled_types) = (0, 0, 0, 0);
        for index in 0..new_state.source_size() {
            let source = new_state.source_at(index);
            let source_type = source.source_type();
            let mut animation_type = self.animation_type(source_type);
            if !unsafe { crate::native_insets_source::source_is_user_controllable(source.as_handle()) } {
                disabled_types |= source_type;
                if animation_type == ANIMATION_TYPE_USER {
                    animation_type = ANIMATION_TYPE_NONE;
                    cancelled_types |= source_type;
                }
            }
            let id = unsafe { crate::native_insets_source::source_id(source.as_handle()) };
            let consumer = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .source_consumers.iter().find(|(key, _)| *key == id).map(|(_, consumer)| consumer.clone());
            if let Some(consumer) = consumer { consumer.base().update_source(source.clone(), animation_type); }
            else { self.add_source(source.clone()); }
            existing_types |= source_type;
            if unsafe { crate::native_insets_source::source_is_visible(source.as_handle()) } { visible_types |= source_type; }
        }
        visible_types |= DEFAULT_VISIBLE & !existing_types;
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.visible_types != visible_types {
                if (fields.visible_types ^ visible_types) & 3 != 0 { fields.compat_sys_ui_visibility_stale = true; }
                fields.visible_types = visible_types;
            }
            if fields.existing_types != existing_types {
                if (fields.existing_types ^ existing_types) & 3 != 0 { fields.compat_sys_ui_visibility_stale = true; }
                fields.existing_types = existing_types;
            }
        }
        {
            // Original traversal records missing indexes without removing until onFinish.
            // There is no foreign callback in this selected matching/removal traversal.
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut missing_indexes = Vec::new();
            for index in 0..state.source_size() {
                let source = state.source_at(index);
                if !caption_on_shell && source.source_type() == CAPTION { continue; }
                let id = unsafe { crate::native_insets_source::source_id(source.as_handle()) };
                if new_state.peek_source(id).is_none() { missing_indexes.push(index); }
            }
            for index in missing_indexes.into_iter().rev() { state.remove_source_at(index); }
        }
        let diff = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .disabled_user_animation_types ^ disabled_types;
        if diff != 0 {
            let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_consumers.len();
            for index in (0..count).rev() {
                let consumer = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .source_consumers[index].1.clone();
                if consumer.control().is_some() && consumer.source_type() & diff != 0 {
                    self.animations.repost_controllable_insets_changed_listeners()?;
                    break;
                }
            }
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .disabled_user_animation_types = disabled_types;
        }
        if cancelled_types != 0 { self.animations.post_show(cancelled_types)?; }
        Ok(())
    }
    fn source_consumer(self: &Arc<Self>, id: i32, source_type: i32) -> Arc<Consumer> {
        if let Some(consumer) = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .source_consumers.iter().find(|(key, _)| *key == id).map(|(_, value)| value.clone()) {
            return consumer;
        }
        let consumer = if source_type == IME {
            match self.ime_source_consumer.get() {
                Some(ime) => {
                    let old_id = ime.id();
                    let removed = {
                        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        fields.source_consumers.binary_search_by_key(&old_id, |(id, _)| *id)
                            .ok().map(|index| fields.source_consumers.remove(index))
                    };
                    drop(removed);
                    ime.base().set_id(id);
                    ime.clone()
                }
                None => Arc::new(Consumer::Ime(ImeInsetsSourceConsumer::new(id, Arc::downgrade(self)))),
            }
        } else { Arc::new(Consumer::Source(InsetsSourceConsumer::new(id, source_type, Arc::downgrade(self)))) };
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match fields.source_consumers.binary_search_by_key(&id, |(id, _)| *id) {
                Ok(index) => Some(std::mem::replace(&mut fields.source_consumers[index].1, consumer.clone())),
                Err(index) => { fields.source_consumers.insert(index, (id, consumer.clone())); None },
            }
        };
        drop(previous);
        consumer
    }
    pub(in crate::native_insets_controller) fn animation_type(&self, source_type: i32) -> i32 {
        let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).running_animations.len();
        for index in (0..count).rev() {
            let running = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .running_animations[index].clone();
            if running.runner.types() & source_type != 0 { return running.animation_type; }
        }
        ANIMATION_TYPE_NONE
    }
    pub(in crate::native_insets_controller) fn notify_visibility_changed(&self) -> Result<(), CallbackFailure> {
        unsafe { self.host().notify_insets_changed() }
    }
    pub(in crate::native_insets_controller) fn notify_control_revoked(&self, consumer: &Consumer) -> Result<(), CallbackFailure> {
        let source_type = consumer.source_type();
        let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).running_animations.len();
        for index in (0..count).rev() {
            let running = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .running_animations[index].clone();
            running.runner.notify_control_revoked(source_type)?;
            if running.runner.controlling_types() == 0 { self.animations.cancel_animation(&running.runner, true)?; }
        }
        if source_type == IME { self.animations.abort_pending_ime_control_request()?; }
        if consumer.source_type() != IME {
            let id = consumer.id();
            let removed = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.source_consumers.binary_search_by_key(&id, |(id, _)| *id)
                    .ok().map(|index| fields.source_consumers.remove(index))
            };
            drop(removed);
        }
        Ok(())
    }
    fn update_compat_sys_ui_visibility(&self) -> Result<(), CallbackFailure> {
        let values = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.compat_sys_ui_visibility_stale { return Ok(()); }
            fields.compat_sys_ui_visibility_stale = false;
            (fields.visible_types, fields.requested_visible_types,
                fields.controllable_types | !fields.existing_types)
        };
        unsafe { self.host().update_compat_sys_ui_visibility(values.0, values.1, values.2) }
    }
    fn report_requested_visible_types(&self) -> Result<(), CallbackFailure> {
        let update = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.reported_requested_visible_types == fields.requested_visible_types { None }
            else {
                if (fields.requested_visible_types ^ fields.reported_requested_visible_types) & 3 != 0 {
                    fields.compat_sys_ui_visibility_stale = true;
                }
                fields.reported_requested_visible_types = fields.requested_visible_types;
                Some(fields.reported_requested_visible_types)
            }
        };
        if let Some(types) = update { unsafe { self.host().update_requested_visible_types(types)?; } }
        self.update_compat_sys_ui_visibility()
    }
    /// Session's same returned array, preserving null elements and ascending sparse IDs.
    /// # Safety
    /// The complete Root and component/image are retained on their original main owner.
    pub unsafe fn on_controls_changed(self: &Arc<Self>,
        active: Option<&ControlList>) -> Result<(), CallbackFailure> {
        if let Some(active) = active {
            for index in 0..active.len() {
                let Some(control) = active.get(index) else { continue; };
                let previous = {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let id = control.id();
                    match fields.tmp_controls.binary_search_by_key(&id, |(id, _)| *id) {
                        Ok(index) => Some(std::mem::replace(&mut fields.tmp_controls[index].1, control.clone())),
                        Err(index) => { fields.tmp_controls.insert(index, (id, control.clone())); None },
                    }
                };
                drop(previous);
            }
        }
        let mut controllable_types = 0;
        let mut consumed_controls = 0;
        let (mut show_types, mut hide_types) = (0, 0);
        let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_consumers.len();
        for index in (0..count).rev() {
            let consumer = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .source_consumers[index].1.clone();
            let id = consumer.id();
            let control = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .tmp_controls.iter().find(|(key, _)| *key == id).map(|(_, control)| control.clone());
            if let Some(control) = &control {
                controllable_types |= control.source_type();
                consumed_controls += 1;
            }
            consumer.set_control(control, &mut show_types, &mut hide_types)?;
        }
        let control_count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tmp_controls.len();
        if consumed_controls != control_count {
            for index in (0..control_count).rev() {
                let control = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .tmp_controls[index].1.clone();
                self.source_consumer(control.id(), control.source_type())
                    .set_control(Some(control), &mut show_types, &mut hide_types)?;
            }
        }
        if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tmp_controls.is_empty() {
            let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).running_animations.len();
            for index in (0..count).rev() {
                let runner = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .running_animations[index].runner.clone();
                // The runner receives this same live tmp SparseArray read interval.
                runner.update_surface_position(self)?;
            }
        }
        let previous = std::mem::take(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).tmp_controls);
        drop(previous);
        let animating_types = self.animations.invoke_controllable_insets_changed_listeners()?;
        show_types &= !animating_types;
        hide_types &= !animating_types;
        if show_types != 0 { self.animations.apply_animation(show_types, true, false, None)?; }
        if hide_types != 0 { self.animations.apply_animation(hide_types, false, false, None)?; }
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.controllable_types != controllable_types {
                if (fields.controllable_types ^ controllable_types) & 3 != 0 {
                    fields.compat_sys_ui_visibility_stale = true;
                }
                fields.controllable_types = controllable_types;
            }
        }
        self.report_requested_visible_types()
    }
}

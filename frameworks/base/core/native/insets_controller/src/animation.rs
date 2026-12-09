// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InsetsController animation bookkeeping and frame/pre-draw callbacks.
//! These remain fields/methods of that same Controller; there is no additional
//! animation authority, queue, timer, or source visibility copy.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_insets_controller::{InsetsController, PreDrawRunnable, resize::InsetsResizeAnimationRunner};
use crate::native_choreographer::RunnableCallback;
use native_handler_runtime::CallbackFailure;
use crate::native_insets_state::{InsetsState, WindowInsetsCalculation};
use crate::native_rect::Rect;
use crate::native_window_insets_animation::{Bounds, WindowInsetsAnimation};
use std::sync::{Arc, Mutex, Weak};
use native_interpolator_client::Interpolator;
use native_handler_runtime::{CallbackToken, Handler, HandlerError, MessageOptions, TypedEventDispatcher};
use native_application_abi::{Reference, SourceLease};
#[path = "control_flow.rs"]
mod control_flow;
#[path = "default_listener.rs"]
mod default_listener;

/// Escaping reference of the SAME Controller, paired with its enclosing Root.
/// It neither copies Controller state nor makes main-owner methods thread-safe.
#[derive(Clone)]
pub struct ControllerReference {
    controller: ControllerKind,
    _source: SourceLease,
}
#[derive(Clone)]
enum ControllerKind {
    Active(Arc<InsetsController>),
    Pending(crate::native_pending_insets_controller_reference::PendingInsetsControllerReference),
}
impl ControllerReference {
    /// Same existing active-controller carrier and its independent whole Root source.
    pub(in crate::native_insets_controller) fn from_active(controller:Arc<InsetsController>)->Result<Self,CallbackFailure>{
        let source=match controller.host.source_reference(){
            Ok(source)=>source,
            Err(error)=>return Err(error.clone()),
        };
        Ok(Self{controller:ControllerKind::Active(controller),_source:source})
    }
    /// Same original WindowInsetsController object identity, including a pending instance.
    pub fn is_same_controller(&self, other: &Self) -> bool {
        match (&self.controller, &other.controller) {
            (ControllerKind::Active(left), ControllerKind::Active(right)) => Arc::ptr_eq(left, right),
            (ControllerKind::Pending(left), ControllerKind::Pending(right)) => left.is_same_instance(right),
            _ => false,
        }
    }
    /// # Safety
    /// Use on this actual Root's published main owner, while this reference lives.
    /// The caller has established this is an InsetsController, not PendingInsetsController.
    pub unsafe fn controller(&self) -> &Arc<InsetsController> {
        match &self.controller {
            ControllerKind::Active(controller) => controller,
            ControllerKind::Pending(_) => unreachable!("caller established actual controller class"),
        }
    }
    /// Original pending-instance projection; no active Root is manufactured before attachment.
    pub fn pending_controller(&self)
        -> Option<&crate::native_pending_insets_controller_reference::PendingInsetsControllerReference> {
        match &self.controller { ControllerKind::Pending(controller) => Some(controller), _ => None }
    }
    /// Same interface reference passed by PendingInsetsController to its listener.
    /// # Safety
    /// `source` retains the actual caller's entire component/image through callback,
    /// escape and final release. Invocation is on that original main owner.
    pub unsafe fn from_pending(controller:
        crate::native_pending_insets_controller_reference::PendingInsetsControllerReference,
        source: Reference) -> Self {
        Self { controller: ControllerKind::Pending(controller), _source: SourceLease::from_reference(source) }
    }
}
/// Original WindowInsetsController.OnControllableInsetsChangedListener.
/// A producer keeps its callback/component/image live through virtual call and
/// final release; the supplied reference may escape without losing its Root.
pub trait ControllableInsetsChangedListener: Send + Sync {
    /// Original ArrayList.remove calls the argument's equals method. SDK/object
    /// producers implement their real equality; there is no forced pointer-only rule.
    fn equals(&self, other: &dyn ControllableInsetsChangedListener) -> Result<bool, CallbackFailure>;
    /// # Safety
    /// Called synchronously on the same actual main owner, not automatically posted.
    unsafe fn on_controllable_insets_changed(&self, controller: &ControllerReference, types: i32)
        -> Result<(), CallbackFailure>;
}

// Same original PendingControlRequest. The selected system-animation caller
// passes a literal null CancellationSignal; public user-control registration is
// not claimed by this private producer. Every other retained parameter is here,
// not reconstructed from the Controller's next request when IME becomes ready.
pub(in crate::native_insets_controller) struct PendingControlRequest {
    pub(in crate::native_insets_controller) types: Mutex<i32>,
    pub(in crate::native_insets_controller) listener: Arc<dyn ControlListener>,
    pub(in crate::native_insets_controller) duration: i64,
    pub(in crate::native_insets_controller) interpolator: Option<Interpolator>,
    pub(in crate::native_insets_controller) animation_type: i32,
    pub(in crate::native_insets_controller) layout: i32,
    pub(in crate::native_insets_controller) use_animation_thread: bool,
}
enum EventKind { InvokeControllable, PendingTimeout, Show(i32) }
struct Event {
    kind: EventKind,
    // The queue, rejection, cancellation, callback and escaped failure all retain
    // the complete actual Root/component, independent of this inward Handler.
    source: SourceLease,
}
struct EventDispatcher(Weak<InsetsController>);
impl TypedEventDispatcher<Event> for EventDispatcher {
    fn dispatch(&self, event: Event) {
        self.try_dispatch(event).expect("original Insets Runnable unchecked failure");
    }
    fn try_dispatch(&self, event: Event) -> Result<(), CallbackFailure> {
        let controller = self.0.upgrade().expect("posted Runnable retains same whole Root");
        let result = match event.kind {
            EventKind::InvokeControllable => controller.animations
                .invoke_controllable_insets_changed_listeners().map(|_| ()),
            EventKind::PendingTimeout => controller.animations.abort_pending_ime_control_request(),
            EventKind::Show(types) => unsafe { controller.show(types, false, None) },
        };
        // The capture and SourceLease destructor live in Framework, not APP code.
        result
    }
}

// The original static class fields retain one instance of each curve. In
// particular every Resize runner exposes the SAME RESIZE_INTERPOLATOR object.
pub(in crate::native_insets_controller) struct ClassInterpolators {
    pub(in crate::native_insets_controller) system_bars_insets: Interpolator,
    pub(in crate::native_insets_controller) system_bars_alpha: Interpolator,
    pub(in crate::native_insets_controller) system_bars_dim: Interpolator,
    pub(in crate::native_insets_controller) sync_ime: Interpolator,
    pub(in crate::native_insets_controller) linear_out_slow_in: Interpolator,
    pub(in crate::native_insets_controller) fast_out_linear_in: Interpolator,
    pub(in crate::native_insets_controller) resize: Interpolator,
}
static CLASS: once_cell::sync::OnceCell<ClassInterpolators> = once_cell::sync::OnceCell::new();
pub(in crate::native_insets_controller) fn initialize_class() -> Result<&'static ClassInterpolators, CallbackFailure> {
    CLASS.get_or_try_init(|| {
        let system_bars_insets = cubic(0.4, 0.0, 0.2, 1.0)?;
        let system_bars_alpha = cubic(0.3, 0.0, 1.0, 1.0)?;
        let alpha = system_bars_alpha.clone();
        let system_bars_dim = crate::native_interpolator_owner::functional(move |alpha_fraction| {
            let fraction = 1.0 - alpha_fraction;
            let fraction_delay = 500.0_f32 / 1500.0_f32;
            if fraction <= fraction_delay { 1.0 } else {
                let inner = (fraction - fraction_delay) / (1.0 - fraction_delay);
                1.0 - alpha.get_interpolation(inner)
            }
        });
        Ok(ClassInterpolators { system_bars_insets, system_bars_alpha, system_bars_dim,
        sync_ime: cubic(0.2, 0.0, 0.0, 1.0)?,
        linear_out_slow_in: cubic(0.0, 0.0, 0.2, 1.0)?,
        fast_out_linear_in: cubic(0.4, 0.0, 1.0, 1.0)?,
        resize: crate::native_interpolator_owner::linear(),
    }) })
}
fn cubic(x1: f32, y1: f32, x2: f32, y2: f32) -> Result<Interpolator, CallbackFailure> {
    Interpolator::cubic(x1, y1, x2, y2).map_err(|error| match error.0 {
        4 => native_throwable_sdk::out_of_memory_failure(),
        _ => native_throwable_sdk::illegal_argument_message(
            Some(&error.to_string().to_utf16_vec())),
    })
}

/// Original WindowInsetsAnimationControllerImpl interface on its real runner.
pub(in crate::native_insets_controller) trait InternalAnimationController: Send + Sync {
    /// Insets when the controlled sources are hidden.
    fn hidden_state_insets(&self) -> Arc<crate::native_graphics_insets::Insets>;
    /// Insets when the controlled sources are shown.
    fn shown_state_insets(&self) -> Arc<crate::native_graphics_insets::Insets>;
    /// Same current inset value, without a new clamp or copy.
    fn current_insets(&self) -> Arc<crate::native_graphics_insets::Insets>;
    /// Original raw progress fraction.
    fn current_fraction(&self) -> f32;
    /// Original raw alpha value.
    fn current_alpha(&self) -> f32;
    /// Same runner's original zero-insets IME classification.
    fn has_zero_insets_ime(&self) -> bool;
    /// Original finish state.
    fn is_finished(&self) -> bool;
    /// Original same-object inset/alpha/fraction update and scheduling.
    fn set_insets_and_alpha(&self, insets: Option<Arc<crate::native_graphics_insets::Insets>>,
        alpha: f32, fraction: f32) -> Result<(), CallbackFailure>;
    /// Original completion and requested visibility update.
    fn finish(&self, shown: bool) -> Result<(), CallbackFailure>;
    /// Original onReady-dispatched field.
    fn set_ready_dispatched(&self, dispatched: bool);
    /// Apply the actual runner's pending state to that same InsetsState.
    fn apply_change_insets(&self, state: &mut InsetsState) -> Result<bool, CallbackFailure>;
}
/// Original InsetsAnimationControlRunner, not a replacement animation authority.
pub(in crate::native_insets_controller) trait AnimationRunner: Send + Sync {
    /// Original requested types.
    fn types(&self) -> i32;
    /// Original current controlled types.
    fn controlling_types(&self) -> i32;
    /// Same WindowInsetsAnimation object.
    fn animation(&self) -> Arc<WindowInsetsAnimation>;
    /// Original show/hide/user/resize classification.
    fn animation_type(&self) -> i32;
    /// Actual cancellation field.
    fn is_cancelled(&self) -> bool;
    /// Original nullable ImeTracker token.
    fn stats_token(&self) -> Option<Arc<crate::native_ime_tracker::Token>>;
    // Original instanceof WindowInsetsAnimationController, not a fabricated
    // generic success return from an RT-only runner.
    /// Actual WindowInsetsAnimationController class projection, absent for RT-only runners.
    fn internal_controller(&self) -> Option<&dyn InternalAnimationController>;
    /// Cancel the same runner and release its original resources.
    fn cancel(&self) -> Result<(), CallbackFailure>;
    /// Original control revocation.
    fn notify_control_revoked(&self, types: i32) -> Result<(), CallbackFailure>;
    /// Same Controller/source positions, read at the original point.
    fn update_surface_position(&self, controller: &InsetsController) -> Result<(), CallbackFailure>;
}
/// Original WindowInsetsAnimationControlListener callback object/image.
pub(in crate::native_insets_controller) trait ControlListener: Send + Sync {
    /// Original synchronous onReady with the actual runner.
    fn on_ready(&self, runner: &Arc<dyn AnimationRunner>, types: i32)
        -> Result<(), CallbackFailure>;
    /// Original nullable-controller cancellation callback.
    fn on_cancelled(&self, runner: Option<&Arc<dyn AnimationRunner>>)
        -> Result<(), CallbackFailure>;
    /// Original synchronous finish callback.
    fn on_finished(&self, runner: &Arc<dyn AnimationRunner>) -> Result<(), CallbackFailure>;
}
/// Retains the same original logging listener. PendingInsetsController stores
/// and forwards this reference; it never projects a runner or copies callback state.
#[derive(Clone)]
pub struct ControlLoggingListenerReference(Arc<dyn ControlListener>);
impl ControlLoggingListenerReference {
    /// Original pending-controller cancellation passes literal null.
    /// # Safety
    /// Invoke on the original main owner with the actual callback/component/image
    /// retained through synchronous callback and all releases.
    pub unsafe fn on_cancelled_before_attachment(&self) -> Result<(), CallbackFailure> {
        self.0.on_cancelled(None)
    }
}
impl ControlListener for InsetsResizeAnimationRunner {
    fn on_ready(&self, _runner: &Arc<dyn AnimationRunner>, _types: i32)
        -> Result<(), CallbackFailure> { self.on_ready() }
    // Original Resize implements onCancelled with an empty body.
    fn on_cancelled(&self, _runner: Option<&Arc<dyn AnimationRunner>>)
        -> Result<(), CallbackFailure> { Ok(()) }
    // Original Resize's onFinished is empty, not a generic listener default.
    fn on_finished(&self, _runner: &Arc<dyn AnimationRunner>)
        -> Result<(), CallbackFailure> { Ok(()) }
}
#[derive(Clone)]
pub(in crate::native_insets_controller) struct RunningAnimation {
    pub(in crate::native_insets_controller) runner: Arc<dyn AnimationRunner>,
    pub(in crate::native_insets_controller) animation_type: i32,
    pub(in crate::native_insets_controller) start_dispatched: bool,
}
struct Fields {
    callback_scheduled: bool,
    starting_animation: bool,
    types_being_cancelled: i32,
    pending_ime_control_request: Option<Arc<PendingControlRequest>>,
    controllable_insets_changed_listeners: Vec<Arc<dyn ControllableInsetsChangedListener>>,
    last_started_animation_types: i32,
    animations_disabled: bool,
    logging_listener: Option<Arc<dyn ControlListener>>,
}
// The original resident mStartResizingAnimationIfNeeded OnTraverseCallbacks
// object has these two fields. Nested onStateChanged traversals reset and
// mutate this SAME object, including during cancelExistingControllers.
struct ResizeTraversalFields {
    types: i32,
    to_state: Option<Arc<Mutex<InsetsState>>>,
}
pub(in crate::native_insets_controller) struct ControllerAnimations {
    controller: Weak<InsetsController>,
    callback: RunnableCallback,
    fields: Mutex<Fields>,
    invoke_controllable: CallbackToken,
    pending_control_timeout: CallbackToken,
    resize_traversal: Mutex<ResizeTraversalFields>,
    jank_context: Arc<default_listener::ControllerJankContext>,
}
impl ControllerAnimations {
    pub(in crate::native_insets_controller) fn set_animations_disabled(&self, disabled: bool) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animations_disabled = disabled;
    }
    pub(in crate::native_insets_controller) fn set_logging_listener(&self, listener: Option<ControlLoggingListenerReference>) {
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).logging_listener,
            listener.map(|listener| listener.0));
        drop(previous);
    }
    pub(in crate::native_insets_controller) fn new(controller: Weak<InsetsController>) -> Self {
        let callback_controller = controller.clone();
        let jank_context = default_listener::ControllerJankContext::new(controller.clone());
        Self { controller, jank_context, callback: RunnableCallback::new(move || {
            let controller = callback_controller.upgrade()
                .expect("queued Insets callback retains the same whole Root");
            controller.animations.apply_change_insets()
        }), fields: Mutex::new(Fields { callback_scheduled: false,
            starting_animation: false, types_being_cancelled: 0,
            pending_ime_control_request: None, controllable_insets_changed_listeners: Vec::new(),
            last_started_animation_types: 0, animations_disabled: false, logging_listener: None }),
            invoke_controllable: CallbackToken::new(), pending_control_timeout: CallbackToken::new(),
            resize_traversal: Mutex::new(ResizeTraversalFields { types: 0, to_state: None }) }
    }
    fn controller(&self) -> Arc<InsetsController> {
        self.controller.upgrade().expect("active original Controller/whole Root source")
    }
    fn post(&self, kind: EventKind, token: CallbackToken) -> Result<(), CallbackFailure> {
        let event = Event { kind, source: self.controller().host.source_reference()? };
        // The original Runnable's H also belongs to this complete Root. Bind
        // that source only for this outward/queued H reference, not in a
        // permanent Controller -> cached typed H -> Root strong cycle. Runtime
        // keeps it through the full Looper observer/failure/cleanup interval.
        let resident = self.controller().handler.clone().into_owned_native_handle();
        let handler = unsafe { Handler::from_owned_native_handle(
            crate::native_handler_runtime_owner::handler_with_source_lease(resident, event.source.clone())) };
        let handler = handler.typed(Arc::new(EventDispatcher(self.controller.clone())));
        let result = match handler.send(event, MessageOptions {
            callback_token: Some(token), ..MessageOptions::default()
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Original Handler.post false ignored.
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        };
        result
    }
    pub(in crate::native_insets_controller) fn post_show(&self, types: i32) -> Result<(), CallbackFailure> {
        // Original fresh lambda; it is not the persistent listener/timeout Runnable.
        self.post(EventKind::Show(types), CallbackToken::new())
    }
    pub(in crate::native_insets_controller) fn repost_controllable_insets_changed_listeners(&self) -> Result<(), CallbackFailure> {
        self.controller().handler.remove_callbacks(self.invoke_controllable, None);
        self.post(EventKind::InvokeControllable, self.invoke_controllable)
    }
    pub(in crate::native_insets_controller) fn abort_pending_ime_control_request(&self) -> Result<(), CallbackFailure> {
        let pending = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_ime_control_request.clone();
        if let Some(pending) = pending {
            pending.listener.on_cancelled(None)?;
            // Not finally: if onCancelled throws, the original pending field and
            // timeout remain. Reentrant replacement is cleared by this same assignment.
            let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .pending_ime_control_request.take();
            drop(retired);
            self.controller().handler.remove_callbacks(self.pending_control_timeout, None);
        }
        Ok(())
    }
    fn calculate_controllable_types(&self) -> i32 {
        let controller = self.controller();
        let count = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .source_consumers.len();
        let mut result = 0;
        for index in (0..count).rev() {
            let consumer = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .source_consumers[index].1.clone();
            // Original source lookup precedes getControl, not the opposite.
            let source = controller.source(consumer.id());
            if consumer.control().is_some() && source.as_ref().map_or(false, |source| unsafe {
                crate::native_insets_source::source_is_user_controllable(source.as_handle())
            }) { result |= consumer.source_type(); }
        }
        let frame = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frame;
        let uncontrollable = controller.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .calculate_uncontrollable_insets_from_frame(frame);
        result & !uncontrollable
    }
    pub(in crate::native_insets_controller) fn invoke_controllable_insets_changed_listeners(&self) -> Result<i32, CallbackFailure> {
        let controller = self.controller();
        controller.handler.remove_callbacks(self.invoke_controllable, None);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_started_animation_types = 0;
        let types = self.calculate_controllable_types();
        let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .controllable_insets_changed_listeners.len();
        for index in 0..count {
            let (listener, length) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.controllable_insets_changed_listeners.get(index).cloned(),
                    fields.controllable_insets_changed_listeners.len())
            };
            let listener = listener.ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(
                Some(&format!("Index {index} out of bounds for length {length}")
                    .to_utf16_vec())))?;
            let reference = ControllerReference::from_active(controller.clone())?;
            unsafe { listener.on_controllable_insets_changed(&reference, types)?; }
        }
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_started_animation_types)
    }
    pub(in crate::native_insets_controller) unsafe fn add_controllable_listener(&self,
        listener: Option<Arc<dyn ControllableInsetsChangedListener>>) -> Result<(), CallbackFailure> {
        let listener = listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .controllable_insets_changed_listeners.push(listener.clone());
        let controller = self.controller();
        let reference = ControllerReference::from_active(controller)?;
        listener.on_controllable_insets_changed(&reference, self.calculate_controllable_types())
    }
    pub(in crate::native_insets_controller) unsafe fn remove_controllable_listener(&self,
        listener: Option<&dyn ControllableInsetsChangedListener>) -> Result<(), CallbackFailure> {
        let listener = listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // ArrayList.remove traverses the live list and calls the argument's equals
        // outside our short field guard. Reentrant callback changes are not snapshotted.
        let mut index = 0;
        loop {
            let current = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .controllable_insets_changed_listeners.get(index).cloned();
            let Some(current) = current else { return Ok(()); };
            if listener.equals(current.as_ref())? {
                let removed = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .controllable_insets_changed_listeners.remove(index);
                drop(removed);
                return Ok(());
            }
            index += 1;
        }
    }
    fn running_at(controller: &InsetsController, index: usize)
        -> Result<RunningAnimation, CallbackFailure> {
        let (entry, length) = {
            let fields = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.running_animations.get(index).cloned(), fields.running_animations.len())
        };
        entry.ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(Some(
            &format!("Index {index} out of bounds for length {length}").to_utf16_vec())))
    }
    pub(in crate::native_insets_controller) fn start_resizing_animation_if_needed(&self, from: InsetsState)
        -> Result<(), CallbackFailure> {
        let controller = self.controller();
        // Original callback.onStart: assign mTypes, then mToState, before
        // visiting any source. Release the displaced State outside the guard.
        let previous = {
            let mut fields = self.resize_traversal.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.types = 0;
            fields.to_state.take()
        };
        drop(previous);
        for index in 0..from.source_size() {
            let first = from.source_at(index);
            let id = unsafe { crate::native_insets_source::source_id(first.as_handle()) };
            let Some(second) = controller.source(id) else { continue; };
            let kind = first.source_type();
            if kind & 519 == 0
                || !unsafe { crate::native_insets_source::source_is_visible(first.as_handle()) }
                || !unsafe { crate::native_insets_source::source_is_visible(second.as_handle()) } {
                continue;
            }
            let first_frame = rect(unsafe { crate::native_insets_source::source_frame(first.as_handle()) });
            let second_frame = rect(unsafe { crate::native_insets_source::source_frame(second.as_handle()) });
            if first_frame == second_frame { continue; }
            let frame = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frame;
            if !Rect::intersects(frame, first_frame) && !Rect::intersects(frame, second_frame) {
                continue;
            }
            self.resize_traversal.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .types |= kind;
            let to_state = {
                let mut fields = self.resize_traversal.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.to_state.get_or_insert_with(|| Arc::new(Mutex::new(InsetsState::new())))
                    .clone()
            };
            // Java evaluates mToState as the receiver before new InsetsSource.
            let source = second.copy();
            to_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).add_source(source);
        }
        if self.resize_traversal.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .types == 0 { return Ok(()); }
        let cancelled_types = self.resize_traversal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).types;
        self.cancel_existing_controllers(cancelled_types)?;
        // Original constructor argument order AFTER cancellation callbacks:
        // mFrame, state1, mToState, static curve/duration, then mTypes. A nested
        // traversal may have replaced mToState with null or reset mTypes to 0.
        // Do not snapshot, restore or guard against that original reentrancy.
        let frame = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frame;
        let to_state = self.resize_traversal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).to_state.clone();
        let types = self.resize_traversal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).types;
        let runner: Arc<dyn AnimationRunner> = InsetsResizeAnimationRunner::new(frame, from,
            to_state, types, &controller)?;
        let animation_type = runner.animation_type();
        controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .running_animations.push(RunningAnimation { runner, animation_type, start_dispatched: false });
        Ok(())
    }
    pub(in crate::native_insets_controller) fn start_animation(&self, runner: Arc<dyn AnimationRunner>,
        listener: Arc<dyn ControlListener>, types: i32, animation: Arc<WindowInsetsAnimation>,
        bounds: Arc<Bounds>) -> Result<(), CallbackFailure> {
        let controller = self.controller();
        unsafe { controller.host.dispatch_animation_prepare(&animation)?; }
        let runnable = Arc::new(AnimationStart { controller: self.controller.clone(),
            runner, listener, types, animation, bounds });
        unsafe { controller.host.add_on_pre_draw_runnable(runnable) }
    }
    pub(in crate::native_insets_controller) fn schedule_apply_change_insets(&self, runner: &Arc<dyn AnimationRunner>)
        -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).starting_animation
            || runner.animation_type() == 2 {
            self.apply_change_insets()?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).callback_scheduled = false;
            return Ok(());
        }
        if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).callback_scheduled {
            // The original scheduling flag changes only after post returns.
            unsafe { self.controller().host.post_insets_animation_callback(&self.callback)?; }
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).callback_scheduled = true;
        }
        Ok(())
    }
    fn apply_change_insets(&self) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).callback_scheduled = false;
        let controller = self.controller();
        if controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .running_animations.is_empty() { return Ok(()); }
        let mut running_animations = Vec::new();
        let mut finished_animations = Vec::new();
        let mut state = InsetsState::copy_of(&controller.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), true);
        let count = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .running_animations.len();
        for index in (0..count).rev() {
            let running = Self::running_at(&controller, index)?;
            if let Some(internal) = running.runner.internal_controller() {
                if running.start_dispatched { running_animations.push(running.runner.animation()); }
                if internal.apply_change_insets(&mut state)? {
                    finished_animations.push(running.runner.animation());
                }
            }
        }
        let (frame, last, soft, flags, system_ui_flags, window_type, windowing_mode) = {
            let fields = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.frame, fields.last_insets.clone(), fields.last_legacy_soft_input_mode,
                fields.last_legacy_window_flags, fields.last_legacy_system_ui_flags,
                fields.window_type, fields.last_windowing_mode)
        };
        let last = last.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let insets = Arc::new(state.calculate_window_insets(frame, Some(&controller.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)), WindowInsetsCalculation {
                is_screen_round: last.is_round(), always_consume_system_bars: last.should_always_consume_system_bars(),
                legacy_soft_input_mode: soft, legacy_window_flags: flags,
                legacy_system_ui_flags: system_ui_flags, window_type, windowing_mode,
            }, None)?);
        // Read-only view of the one freshly collected original ArrayList. A
        // callback may retain it; no list clone or filtering changes its identity.
        let running = Arc::new(running_animations);
        unsafe { controller.host.dispatch_animation_progress(Some(insets), &running)?; }
        for animation in finished_animations.iter().rev() { self.dispatch_animation_end(animation)?; }
        Ok(())
    }
    fn dispatch_animation_end(&self, animation: &Arc<WindowInsetsAnimation>)
        -> Result<(), CallbackFailure> {
        native_trace_client::async_trace_end(1 << 3,
            Some(&format!("InsetsAnimation: {}", crate::native_window_insets::types_to_string(animation.type_mask()))),
            animation.type_mask());
        unsafe { self.controller().host.dispatch_animation_end(animation) }
    }
    /// Original cancelExistingAnimations: cancel all inset types on this same
    /// controller; cancellation/reentrant callbacks retain the original owner.
    /// # Safety
    /// The original Host main owner and its complete component source are held.
    pub unsafe fn cancel_existing_animations(&self) -> Result<(), CallbackFailure> {
        self.cancel_existing_controllers(-1)
    }

    fn cancel_existing_controllers(&self, types: i32) -> Result<(), CallbackFailure> {
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let previous = fields.types_being_cancelled;
            fields.types_being_cancelled |= types;
            previous
        };
        let result = (|| {
            let controller = self.controller();
            let count = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .running_animations.len();
            for index in (0..count).rev() {
                let runner = Self::running_at(&controller, index)?.runner;
                if runner.types() & types != 0 { self.cancel_animation(&runner, true)?; }
            }
            if types & 8 != 0 { self.abort_pending_ime_control_request()?; }
            Ok(())
        })();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).types_being_cancelled = previous;
        result
    }
    pub(in crate::native_insets_controller) fn cancel_animation(&self, runner: &Arc<dyn AnimationRunner>, invoke_callback: bool)
        -> Result<(), CallbackFailure> {
        if invoke_callback {
            crate::native_ime_tracker::for_logging()?.on_cancelled(runner.stats_token().as_deref(), 40)?;
            runner.cancel()?;
        } else {
            crate::native_ime_tracker::for_logging()?.on_progress(runner.stats_token().as_deref(), 40)?;
        }
        let controller = self.controller();
        let mut removed_types = 0;
        let count = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .running_animations.len();
        for index in (0..count).rev() {
            let running = Self::running_at(&controller, index)?;
            if std::ptr::eq(Arc::as_ptr(&running.runner).cast::<()>(), Arc::as_ptr(runner).cast::<()>()) {
                let retired = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .running_animations.remove(index);
                removed_types = runner.types();
                if invoke_callback { self.dispatch_animation_end(&running.runner.animation())?; }
                drop(retired);
                break;
            }
        }
        self.on_animation_state_changed(removed_types, false)
    }
    pub(in crate::native_insets_controller) fn notify_finished(&self, runner: &Arc<dyn AnimationRunner>, shown: bool)
        -> Result<(), CallbackFailure> {
        let controller = self.controller();
        controller.set_requested_visible_types(if shown { runner.types() } else { 0 }, runner.types());
        self.cancel_animation(runner, false)?;
        if runner.animation_type() == 3 { return Ok(()); }
        let tracker = crate::native_ime_tracker::for_logging()?;
        let token = runner.stats_token();
        tracker.on_progress(token.as_deref(), if shown { 41 } else { 42 })?;
        if shown { tracker.on_shown(token.as_deref())?; } else { tracker.on_hidden(token.as_deref())?; }
        controller.report_requested_visible_types()
    }
    fn on_animation_state_changed(&self, types: i32, running: bool) -> Result<(), CallbackFailure> {
        let controller = self.controller();
        let count = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .source_consumers.len();
        let mut changed = false;
        for index in (0..count).rev() {
            let consumer = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .source_consumers[index].1.clone();
            if consumer.source_type() & types != 0 {
                changed |= consumer.on_animation_state_changed(running)?;
            }
        }
        if changed { controller.notify_visibility_changed()?; }
        Ok(())
    }
}
struct AnimationStart {
    controller: Weak<InsetsController>,
    runner: Arc<dyn AnimationRunner>,
    listener: Arc<dyn ControlListener>,
    types: i32,
    animation: Arc<WindowInsetsAnimation>,
    bounds: Arc<Bounds>,
}
impl PreDrawRunnable for AnimationStart {
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        let controller = self.controller.upgrade().expect("active original pre-draw whole Root source");
        if self.runner.is_cancelled() { return Ok(()); } // Original WARN is false.
        native_trace_client::async_trace_begin(1 << 3,
            Some(&format!("InsetsAnimation: {}", crate::native_window_insets::types_to_string(self.types))), self.types);
        let count = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .running_animations.len();
        for index in (0..count).rev() {
            let running = ControllerAnimations::running_at(&controller, index)?;
            if std::ptr::eq(Arc::as_ptr(&running.runner).cast::<()>(), Arc::as_ptr(&self.runner).cast::<()>()) {
                controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .running_animations[index].start_dispatched = true;
            }
        }
        native_trace_client::async_trace_end(1 << 3, Some("IC.pendingAnim"), 0);
        controller.host.dispatch_animation_start(&self.animation, Some(self.bounds.clone()))?;
        controller.animations.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .starting_animation = true;
        self.runner.internal_controller().expect("startAnimation original Internal controller")
            .set_ready_dispatched(true);
        self.listener.on_ready(&self.runner, self.types)?;
        // Not finally: an onReady failure keeps mStartingAnimation true.
        controller.animations.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .starting_animation = false;
        Ok(())
    }
}
fn rect(frame: [i32; 4]) -> Rect {
    Rect { left: frame[0], top: frame[1], right: frame[2], bottom: frame[3] }
}

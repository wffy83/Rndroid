// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InputEventReceiver.java
// Copyright (C) 2011 The Android Open Source Project

//! Original Frame InputEventReceiver API projection. The SDK never duplicates
//! the base sequence map, native peer, channel or Looper/queue.
use super::{InputEventReceiver, InputEventReceiverCallbacks};
use native_application_abi::{Reference, SharedReference, SourceBinding, SourceLease};
use crate::native_choreographer::{Choreographer, RunnableCallback};
use crate::native_framework_input_channel::InputChannel;
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions, MessageQueue,
    TypedEventDispatcher, TypedHandler};
use crate::native_input_event::InputEventReference;
use crate::native_input_event_receiver_sdk::{Callbacks, EventLoan};
use std::{
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{Arc, Mutex, OnceLock, Weak},
};

struct Subclass {
    callbacks: Callbacks,
    batching: Option<Batching>,
    instance: OnceLock<Weak<Instance>>,
    _source: SourceBinding,
}
struct Instance {
    base: Arc<InputEventReceiver>,
    subclass: Arc<Subclass>,
}
// The APP-issued receiver root's release callback returns BEFORE the resident
// SourceBinding releases its independent image lease. Keeping only source as a
// field inside the APP root would allow unloading while its release is on-stack.
struct CallbackSourceLast {
    _receiver: SharedReference,
    _code_binding: SourceBinding,
}

const CALLBACK_INPUT: i32 = 0;

struct Batching {
    choreographer: Arc<Choreographer>,
    frame: RunnableCallback,
    base: std::sync::OnceLock<Weak<InputEventReceiver>>,
    state: Mutex<BatchState>,
    drain: TypedHandler<()>,
}

struct BatchState { scheduled: bool, enabled: bool }
struct Drain(Weak<Subclass>);

impl TypedEventDispatcher<()> for Drain {
    fn dispatch(&self, event: ()) { self.try_dispatch(event).expect("Batched input drain failed"); }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        let Some(owner) = self.0.upgrade() else { return Ok(()); };
        let Some(batch) = &owner.batching else { return Ok(()); };
        batch.consume(-1).map(drop)
    }
}

impl Batching {
    fn new(choreographer: Arc<Choreographer>, handler: Handler, owner: Weak<Subclass>) -> Self {
        let drain = handler.typed(Arc::new(Drain(owner.clone())));
        let frame = RunnableCallback::new(move || {
            let Some(owner) = owner.upgrade() else { return Ok(()); };
            owner.batching.as_ref().expect("batched receiver").consume_frame()
        });
        Self { choreographer, frame, base: std::sync::OnceLock::new(), drain,
            state: Mutex::new(BatchState { scheduled: false, enabled: true }) }
    }

    fn set_scheduled(&self, scheduled: bool) -> bool {
        let mut current = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::replace(&mut current.scheduled, scheduled)
    }

    fn on_pending(&self) -> Result<(), CallbackFailure> {
        let enabled = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).enabled;
        if enabled { self.schedule() } else { self.consume(-1).map(drop) }
    }

    fn set_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.enabled == enabled { return Ok(()); }
            state.enabled = enabled;
        }
        self.drain.handler().remove_messages(0);
        if !enabled {
            self.unschedule()?;
            self.drain.send((), MessageOptions::default()).map_err(|error| match error {
                HandlerError::CallbackFailed(failure) => failure,
                error => CallbackFailure::new(error),
            })?;
        }
        Ok(())
    }

    fn schedule(&self) -> Result<(), CallbackFailure> {
        if self.set_scheduled(true) { return Ok(()); }
        let posted = self.choreographer.post_callback(CALLBACK_INPUT, &self.frame);
        if posted.is_err() { self.set_scheduled(false); }
        posted
    }

    fn unschedule(&self) -> Result<(), CallbackFailure> {
        if self.set_scheduled(false) {
            self.choreographer.remove_callbacks(CALLBACK_INPUT, &self.frame)?;
        }
        Ok(())
    }

    fn consume_frame(&self) -> Result<(), CallbackFailure> {
        let frame_time = self.choreographer.frame_time_nanos()?;
        if !self.set_scheduled(false) { return Ok(()); }
        if self.consume(frame_time)? && frame_time != -1 {
            self.schedule()?;
        }
        Ok(())
    }

    fn consume(&self, frame_time: i64) -> Result<bool, CallbackFailure> {
        let Some(base) = self.base.get().and_then(Weak::upgrade) else { return Ok(false); };
        unsafe { base.consume_batched_input_events(frame_time) }
    }
}

/// Same actual InputChannel object issued by the original InputMonitor getter.
/// This typed in-Frame facet does not create a channel or external/internal RPC.
pub fn input_channel_reference(channel: Arc<InputChannel>) -> Reference {
    unsafe { Reference::from_class_parts(
        Arc::into_raw(channel).cast(),
        retain_channel,
        release_channel, CHANNEL_REFERENCE_CLASS.identity()) }
}
// API: M:android.view.InputMonitor#getInputChannel()
unsafe extern "C" fn retain_channel(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<InputChannel>());
}
// API: M:android.view.InputMonitor#getInputChannel()
unsafe extern "C" fn release_channel(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<InputChannel>()));
}
unsafe fn channel(reference: &Reference) -> Result<Arc<InputChannel>, CallbackFailure> {
    if !reference.has_class(CHANNEL_REFERENCE_CLASS.identity())
    {
        return Err(unpaired("InputChannel is not this same Frame API issuer"));
    }
    Arc::increment_strong_count(reference.as_ptr().cast::<InputChannel>());
    Ok(Arc::from_raw(reference.as_ptr().cast::<InputChannel>()))
}
fn instance_reference(instance: Arc<Instance>) -> Reference {
    unsafe { Reference::from_class_parts(
        Arc::into_raw(instance).cast(),
        retain_instance,
        release_instance, INSTANCE_REFERENCE_CLASS.identity()) }
}
// API: C:android.view.InputEventReceiver#<init>(android.view.InputChannel,android.os.Looper)
unsafe extern "C" fn retain_instance(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Instance>());
}
// API: C:android.view.InputEventReceiver#<init>(android.view.InputChannel,android.os.Looper)
unsafe extern "C" fn release_instance(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Instance>()));
}
unsafe fn instance(reference: &Reference) -> Result<&Instance, CallbackFailure> {
    if !reference.has_class(INSTANCE_REFERENCE_CLASS.identity()) {
        return Err(unpaired("receiver is not its original Frame SDK allocation"));
    }
    Ok(&*reference.as_ptr().cast::<Instance>())
}
// API: M:android.view.InputEventReceiver#onInputEvent(android.view.InputEvent)
unsafe extern "C" fn retain_event(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<InputEventReference>());
}
// API: M:android.view.InputEventReceiver#onInputEvent(android.view.InputEvent)
unsafe extern "C" fn release_event(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<InputEventReference>()));
}
unsafe fn event(reference: &Reference) -> Result<InputEventReference, CallbackFailure> {
    if !reference.has_class(EVENT_REFERENCE_CLASS.identity())
    {
        return Err(unpaired(
            "InputEvent is not the actual Frame onInputEvent argument",
        ));
    }
    Ok((*reference.as_ptr().cast::<InputEventReference>()).clone())
}
impl InputEventReceiverCallbacks for Subclass {
    fn callback_source(&self) -> Result<Option<SourceLease>, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        unsafe {
            take_failure((self.callbacks.root)(self.callbacks.object.as_ptr(), &mut present, output.as_mut_ptr()))?;
            if present {
                Ok(Some(SourceLease::Rust(Arc::new(CallbackSourceLast {
                    _receiver: output.assume_init(),
                    _code_binding: self._source.clone(),
                }))))
            } else {
                Ok(None)
            }
        }
    }
    unsafe fn on_input_event(
        &self,
        base: &Arc<InputEventReceiver>,
        value: InputEventReference,
    ) -> Result<(), CallbackFailure> {
        // The callback may invoke a subclass method on its receiver, such as
        // setBatchingEnabled. Keep the same constructor-issued instance through the call.
        let Some(instance) = self.instance.get().and_then(Weak::upgrade) else {
            // A dispatch already holding the base can race the last SDK lease release.
            return base.finish_input_event(Some(&value), false);
        };
        let motion_event = value
            .event()
            .as_any()
            .downcast_ref::<crate::native_motion_event::MotionEvent>();
        let motion = motion_event.map_or(std::ptr::null(), |motion| motion.borrowed_native_for_dispatch());
        let motion_event = motion_event.map_or(std::ptr::null(), |motion| (motion as *const crate::native_motion_event::MotionEvent).cast());
        let value = unsafe { Reference::from_class_parts(
            Arc::into_raw(Arc::new(value)).cast(),
            retain_event,
            release_event, EVENT_REFERENCE_CLASS.identity()) };
        let receiver = instance_reference(instance);
        // The actual Frame owned InputEvent, not the native transport event,
        // remains live for the full callback and is recycled only by finish.
        let loan = EventLoan {
            event: &value,
            motion,
            motion_event,
        };
        take_failure((self.callbacks.input_event)(
            self.callbacks.object.as_ptr(),
            &receiver,
            &loan,
        ))
    }
    unsafe fn on_focus_event(&self, _: bool) -> Result<(), CallbackFailure> {
        Ok(())
    }
    unsafe fn on_pointer_capture_event(&self, _: bool) -> Result<(), CallbackFailure> {
        Ok(())
    }
    unsafe fn on_drag_event(&self, _: bool, _: f32, _: f32) -> Result<(), CallbackFailure> {
        Ok(())
    }
    unsafe fn on_touch_mode_changed(&self, _: bool) -> Result<(), CallbackFailure> {
        Ok(())
    }
    unsafe fn on_batched_input_event_pending(
        &self,
        receiver: &Arc<InputEventReceiver>,
        _: i32,
    ) -> Result<(), CallbackFailure> {
        match &self.batching {
            Some(batching) => batching.on_pending(),
            None => receiver.consume_batched_input_events(-1).map(drop),
        }
    }
}
/// Original constructor API, adopting its transferred real Runtime queue.
/// # Safety
/// Pointers are live exact SDK loans; output is exclusively writable and the
/// supplied source/callbacks represent the actual receiver subclass.
// API: C:android.view.InputEventReceiver#<init>(android.view.InputChannel,android.os.Looper)
#[no_mangle]
pub(crate) unsafe extern "C" fn native_input_event_receiver_sdk_new(
    channel_value: *const Reference,
    owned_queue: *const c_void,
    callbacks: *const Callbacks,
    source: *const SourceBinding,
    output: *mut SharedReference,
) -> *mut c_void {
    create(channel_value, owned_queue, std::ptr::null(), callbacks, source, output)
}

/// Original constructor with its Choreographer on the receiver's Looper.
/// # Safety
/// The Channel, queue, Choreographer, subclass callbacks and output are live original SDK leases.
// API: C:android.view.BatchedInputEventReceiver#<init>(android.view.InputChannel,android.os.Looper,android.view.Choreographer)
#[no_mangle]
pub(crate) unsafe extern "C" fn native_batched_input_event_receiver_sdk_new(
    channel_value: *const Reference,
    owned_queue: *const c_void,
    choreographer: *const Reference,
    callbacks: *const Callbacks,
    source: *const SourceBinding,
    output: *mut SharedReference,
) -> *mut c_void {
    create(channel_value, owned_queue, choreographer, callbacks, source, output)
}

unsafe fn create(
    channel_value: *const Reference,
    owned_queue: *const c_void,
    choreographer: *const Reference,
    callbacks: *const Callbacks,
    source: *const SourceBinding,
    output: *mut SharedReference,
) -> *mut c_void {
    // Always adopt the SDK's queue lease before any original argument check.
    // This releases its transferred handle on channel/ABI/ctor failure too.
    let queue = if owned_queue.is_null() {
        None
    } else {
        Some(MessageQueue::from_owned_native_handle(owned_queue))
    };
    boundary(|| {
        let callbacks = callbacks
            .as_ref()
            .ok_or_else(|| unpaired("missing original subclass callbacks"))?;
        let source = source
            .as_ref()
            .ok_or_else(|| unpaired("missing original source binding"))?;
        if output.is_null() {
            return Err(unpaired("missing ctor output"));
        }
        let channel = channel_value
            .as_ref()
            .map(|value| channel(value))
            .transpose()?;
        let batching = choreographer.as_ref().map(|value| {
            let choreographer = Choreographer::from_reference(value)?;
            let handler = Handler::new_on_queue(queue.as_ref())?;
            if !queue.as_ref().is_some_and(|queue| choreographer.is_bound_to(queue)) {
                return Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread));
            }
            Ok::<_, CallbackFailure>((choreographer, handler))
        }).transpose()?;
        let subclass = Arc::new_cyclic(|owner| Subclass {
            callbacks: callbacks.clone(),
            batching: batching.map(|(choreographer, handler)| Batching::new(choreographer, handler, owner.clone())),
            instance: OnceLock::new(),
            _source: source.clone(),
        });
        let virtuals: Arc<dyn InputEventReceiverCallbacks> = subclass.clone();
        let base = InputEventReceiver::new(channel, queue, &virtuals)?;
        if let Some(batching) = &subclass.batching {
            assert!(batching.base.set(Arc::downgrade(&base)).is_ok());
        }
        let instance = Arc::new(Instance { base, subclass });
        assert!(instance.subclass.instance.set(Arc::downgrade(&instance)).is_ok());
        // The shared Instance owns the synchronized native receiver and original callback lease.
        output.write(SharedReference::from_owned(instance_reference(instance)));
        Ok(())
    })
}
/// Original BatchedInputEventReceiver batching toggle on the same Looper.
/// # Safety
/// The supplied value is a live original BatchedInputEventReceiver.
// API: M:android.view.BatchedInputEventReceiver#setBatchingEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_batched_input_event_receiver_sdk_set_enabled(
    value: *const Reference, enabled: bool,
) -> *mut c_void {
    boundary(|| {
        let instance = instance(value.as_ref().ok_or_else(|| unpaired("missing batched receiver"))?)?;
        let batching = instance.subclass.batching.as_ref()
            .ok_or_else(|| unpaired("this receiver has no Choreographer batching"))?;
        instance.base.require_receiver_thread()?;
        batching.set_enabled(enabled)
    })
}
/// Original dispose API, without inventing a thread hop or sticky native state.
/// # Safety
/// Same live SDK receiver and its original serialized Looper contract.
// API: M:android.view.InputEventReceiver#dispose()
#[no_mangle]
pub unsafe extern "C" fn native_input_event_receiver_sdk_dispose(
    value: *const Reference,
) -> *mut c_void {
    boundary(|| {
        let instance = instance(value.as_ref().ok_or_else(|| unpaired("missing receiver allocation"))?)?;
        if let Some(batching) = &instance.subclass.batching {
            instance.base.require_receiver_thread()?;
            batching.drain.handler().remove_messages(0);
            batching.unschedule()?;
            instance.base.consume_batched_input_events(-1)?;
        }
        instance.base.dispose();
        Ok(())
    })
}
/// Original finishInputEvent API on the same Frame event and sequence mapping.
/// # Safety
/// Runs on the receiver's original Looper; event/native motion borrows have ended.
// API: M:android.view.InputEventReceiver#finishInputEvent(android.view.InputEvent,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_input_event_receiver_sdk_finish(
    value: *const Reference,
    argument: *const Reference,
    handled: bool,
) -> *mut c_void {
    boundary(|| {
        let instance = instance(
            value
                .as_ref()
                .ok_or_else(|| unpaired("missing receiver allocation"))?,
        )?;
        let event = argument
            .as_ref()
            .map(|argument| event(argument))
            .transpose()?;
        instance.base.finish_input_event(event.as_ref(), handled)
    })
}
/// Original MotionEvent.getX() evaluated at the reached selected receiver call.
/// # Safety
/// Event/output are live exact SDK loans and no mutation/recycle overlaps.
// API: M:android.view.MotionEvent#getX()
#[no_mangle]
pub unsafe extern "C" fn native_input_event_receiver_sdk_motion_x(value: *const Reference,
    output: *mut f32) -> *mut c_void {
    motion_coordinate(value, output, |point| point.x)
}
/// Original MotionEvent.getY(), preserving the same owner/index failure.
/// # Safety
/// Same callback event/serialized receiver contract as the original getter.
// API: M:android.view.MotionEvent#getY()
#[no_mangle]
pub unsafe extern "C" fn native_input_event_receiver_sdk_motion_y(value: *const Reference,
    output: *mut f32) -> *mut c_void {
    motion_coordinate(value, output, |point| point.y)
}
unsafe fn motion_coordinate(value: *const Reference, output: *mut f32,
    coordinate: impl FnOnce(crate::native_motion_event::MotionPoint) -> f32) -> *mut c_void {
    boundary(|| {
        let value = event(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let motion = value.event().as_any().downcast_ref::<crate::native_motion_event::MotionEvent>()
            .ok_or_else(|| unpaired("MotionEvent getter called with a different event class"))?;
        let point = motion.point(0)?;
        output.write(coordinate(point));
        Ok(())
    })
}
fn boundary(body: impl FnOnce() -> Result<(), CallbackFailure>) -> *mut c_void {
    let result = catch_unwind(AssertUnwindSafe(body)).unwrap_or_else(|_| {
        Err(unpaired(
            "SDK boundary panicked; no Android exception class is forged",
        ))
    });
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe fn take_failure(value: *mut c_void) -> Result<(), CallbackFailure> {
    if value.is_null() {
        Ok(())
    } else {
        Err(CallbackFailure::from_owned_handle(value))
    }
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        format!("NativeBoundary: InputEventReceiver {message}"),
    ))
}

static CHANNEL_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static EVENT_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static INSTANCE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

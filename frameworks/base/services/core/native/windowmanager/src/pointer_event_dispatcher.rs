// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WMS's one per-display PointerEventDispatcher on the process UiThread Looper.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_application_abi::SourceLease;
use native_framework::native_framework_input_channel::InputChannel;
use native_framework::native_handler_runtime::{CallbackFailure, Handler};
use native_framework::native_input_event::InputEventReference;
use native_framework::native_input_event_receiver::{InputEventReceiver, InputEventReceiverCallbacks};
use native_framework::native_motion_event::MotionEvent;
use native_framework::native_window_manager_policy_constants::PointerEventListener;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, Weak};

const SOURCE_CLASS_POINTER: i32 = 0x00000002;

// Java ArrayList.contains uses listener object identity here. A dyn trait fat
// pointer's vtable address is not that identity; only the Arc allocation is.
fn same_listener_identity(
    first: &Arc<dyn PointerEventListener>,
    second: &Arc<dyn PointerEventListener>,
) -> bool {
    std::ptr::eq(
        Arc::as_ptr(first) as *const (),
        Arc::as_ptr(second) as *const (),
    )
}

struct ListenerState {
    listeners: Vec<Arc<dyn PointerEventListener>>,
    // Java's mListenersArray starts empty and is invalidated by every add/remove.
    // Capturing it before virtual callbacks keeps same-event listener order.
    cached: Option<Arc<[Arc<dyn PointerEventListener>]>>,
}

/// The original Dispatcher and base Receiver, not a second InputConsumer.
#[allow(dead_code)]
pub(in crate::window_manager) struct PointerEventDispatcher {
    self_reference: Weak<Self>,
    receiver: Mutex<Option<Arc<InputEventReceiver>>>,
    listeners_monitor: Monitor,
    listeners: Mutex<ListenerState>,
}

#[allow(dead_code)]
impl PointerEventDispatcher {
    /// Mirrors `super(inputChannel, UiThread.getHandler().getLooper())`. WMS
    /// constructs this object; the original UiThread performs its callbacks.
    pub(in crate::window_manager) fn new(channel: InputChannel, ui_handler: &Handler)
        -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new_cyclic(|self_reference| Self {
            self_reference: self_reference.clone(),
            receiver: Mutex::new(None),
            listeners_monitor: Monitor::new(),
            listeners: Mutex::new(ListenerState {
                listeners: Vec::new(), cached: Some(Arc::from(Vec::new())),
            }),
        });
        let callbacks: Arc<dyn InputEventReceiverCallbacks> = owner.clone();
        // Same channel wrapper, same supplied queue and actual subclass. There
        // is no copied channel endpoint, callback projection or UiThread hop.
        let receiver = unsafe { InputEventReceiver::new(Some(Arc::new(channel)),
            Some(ui_handler.queue()), &callbacks)? };
        *owner.receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(receiver);
        Ok(owner)
    }

    /// Adds the same listener Arc to the original ordered list. Identity duplicates fail.
    pub(in crate::window_manager) fn register_input_event_listener(
        &self,
        listener: Arc<dyn PointerEventListener>,
    ) -> Result<(), CallbackFailure> {
        let previous_cache = {
            let _monitor = self.listeners_monitor.enter();
            let mut state = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.listeners.iter().any(|item| same_listener_identity(item, &listener)) {
                // Keep the original reentrant monitor, but no storage borrow
                // across Object.toString or Throwable construction.
                drop(state);
                return Err(native_throwable_sdk::illegal_state_message(Some(
                    &format!("registerInputEventListener: trying to register{} twice.",listener.diagnostic_string())
                        .to_utf16_vec())));
            }
            state.listeners.push(listener);
            state.cached.take()
        };
        drop(previous_cache);
        Ok(())
    }

    /// Removes one listener by original object identity; absence is an error.
    pub(in crate::window_manager) fn unregister_input_event_listener(
        &self,
        listener: &Arc<dyn PointerEventListener>,
    ) -> Result<(), CallbackFailure> {
        let (removed, previous_cache) = {
            let _monitor = self.listeners_monitor.enter();
            let mut state = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(index) = state.listeners.iter().position(|item| same_listener_identity(item, listener)) else {
                drop(state);
                return Err(native_throwable_sdk::illegal_state_message(Some(
                    &format!("unregisterInputEventListener: {} not registered.",listener.diagnostic_string())
                        .to_utf16_vec())));
            };
            (state.listeners.remove(index), state.cached.take())
        };
        drop((removed, previous_cache));
        Ok(())
    }

    /// Original super.dispose() precedes clearing the listeners under mListeners.
    /// There is no second channel disposal or separate native Receiver lifetime.
    pub(in crate::window_manager) fn dispose(&self) {
        let receiver = self.receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned();
        if let Some(receiver) = receiver { receiver.dispose(); }
        let (listeners, cached) = {
            let _monitor = self.listeners_monitor.enter();
            let mut state = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (std::mem::take(&mut state.listeners), state.cached.take())
        };
        drop((listeners, cached));
    }

    /// Dispatch the same concrete event and immutable listener-array snapshot.
    /// The original Receiver alone acknowledges/recycles after all callbacks.
    unsafe fn dispatch_motion(&self, event: &InputEventReference) -> Result<(), CallbackFailure> {
        let Some(motion) = event.downcast::<MotionEvent>() else { return Ok(()); };
        if (event.source() & SOURCE_CLASS_POINTER) == 0 { return Ok(()); }
        // Retain the same event; GestureDetector performs only its own original
        // obtain/copy operations. No raw-C++ pointer is recast into a Rust event.
        let listeners = {
            let _monitor = self.listeners_monitor.enter();
            let mut state = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.cached.is_none() { state.cached = Some(Arc::from(state.listeners.clone())); }
            state.cached.as_ref().expect("listener array initialized").clone()
        };
        for listener in listeners.iter() { listener.clone().on_pointer_event(&motion)?; }
        Ok(())
    }
}

impl InputEventReceiverCallbacks for PointerEventDispatcher {
    fn callback_source(&self) -> Result<Option<SourceLease>, CallbackFailure> {
        // Only the upgraded same Dispatcher is kept through native consume and
        // any returned failure. No permanent self cycle or second authority.
        Ok(self.self_reference.upgrade().map(|owner| SourceLease::Rust(owner)))
    }

    unsafe fn on_input_event(&self, receiver: &Arc<InputEventReceiver>, event: InputEventReference)
        -> Result<(), CallbackFailure> {
        let dispatched = self.dispatch_motion(&event);
        // Java finally executes for KEY/non-pointer events too. A thrown finish
        // replaces a listener failure, rather than suppressing it or preserving
        // the first error as the retired native adapter did.
        match receiver.finish_input_event(Some(&event), false) {
            Ok(()) => dispatched,
            Err(failure) => { drop(dispatched); Err(failure) },
        }
    }

    // These are the original empty base virtual methods, not stubbed pointer
    // handlers. The same native base subsequently acknowledges control events.
    unsafe fn on_focus_event(&self, _has_focus: bool) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_pointer_capture_event(&self, _enabled: bool) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_drag_event(&self, _exiting: bool, _x: f32, _y: f32) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_touch_mode_changed(&self, _in_touch_mode: bool) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_batched_input_event_pending(&self, receiver: &Arc<InputEventReceiver>, _source: i32)
        -> Result<(), CallbackFailure> {
        receiver.consume_batched_input_events(-1).map(|_| ())
    }
}

impl Drop for PointerEventDispatcher {
    fn drop(&mut self) {
        // Explicit disposal closes the same base guard. The retained native fd
        // peer's final release is also synchronized with an active callback.
        // This is not a claim that the separate fallible finalizer is routed.
        self.dispose();
    }
}

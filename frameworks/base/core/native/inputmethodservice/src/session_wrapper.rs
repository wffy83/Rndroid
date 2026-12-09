// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IInputMethodSessionWrapper: original HandlerCaller and ImeInputEventReceiver.
//! Session fields, Binder and queued calls retain the same allocation/channel;
//! no session table, copied InputChannel, new Looper or input-routing authority.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_abstract_input_method_service::session::{EventCallback, InputMethodSession};
use binder::{Interface, Strong};
use native_application_abi::SourceLease;
use crate::native_context_theme_wrapper::ApplicationContextReference;
use crate::native_editor_info::extracted_text::ExtractedText;
use crate::native_framework_input_channel::InputChannel;
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher};
use crate::native_input_event::{InputEventKind, InputEventReference};
use crate::native_input_event_receiver::{InputEventReceiver, InputEventReceiverCallbacks};
use crate::native_input_method_session::{BnInputMethodSession, IInputMethodSession};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

fn lost_root(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}

enum Event {
    UpdateExtractedText(i32, Option<Arc<ExtractedText>>),
    UpdateSelection { old: [i32; 2], new: [i32; 2], candidates: [i32; 2] },
    ViewClicked(bool),
    FinishSession,
    RemoveImeSurface,
    FinishInput,
}
impl Event { fn what(&self) -> i32 { match self {
    Self::UpdateExtractedText(..) => 67,
    Self::UpdateSelection { .. } => 90,
    Self::ViewClicked(_) => 115,
    Self::FinishSession => 110, Self::RemoveImeSurface => 130, Self::FinishInput => 140,
} } }

struct Fields {
    handler: Handler,
    session: Mutex<Option<Arc<dyn InputMethodSession>>>,
    channel: Mutex<Option<Arc<InputChannel>>>,
    receiver: Mutex<Option<Arc<ImeInputEventReceiver>>>,
}
impl Fields {
    fn session(&self) -> Option<Arc<dyn InputMethodSession>> {
        self.session.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn execute(self: &Arc<Self>, event: Event) -> Result<(), CallbackFailure> {
        // Original executeMessage first returns for an already-finished session.
        let Some(session) = self.session() else { return Ok(()); };
        match event {
            Event::UpdateExtractedText(token, text) => session.update_extracted_text(token, text),
            Event::UpdateSelection { old, new, candidates } =>
                session.update_selection(old, new, candidates),
            Event::ViewClicked(changed) => session.view_clicked(changed),
            Event::RemoveImeSurface => session.remove_ime_surface(),
            Event::FinishInput => session.finish_input(),
            Event::FinishSession => {
                let retired = self.session.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                drop(retired);
                // Original doFinishSession: session=null, receiver.dispose,
                // receiver=null, channel.dispose, channel=null. No lock spans
                // native disposal; it may release the same callback allocation.
                let receiver = self.receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                if let Some(receiver) = receiver {
                    receiver.base()?.dispose();
                    let retired = self.receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                    drop(retired);
                }
                let channel = self.channel.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                if let Some(channel) = channel {
                    channel.dispose();
                    let retired = self.channel.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                    drop(retired);
                }
                Ok(())
            },
        }
    }
    fn execute_or_send(self: &Arc<Self>, event: Event) -> Result<(), CallbackFailure> {
        // HandlerCaller executes directly on its original main Looper. Its new
        // async Handler is not ActivityThread.mH. Source is independent of the
        // taken event and retains this callback allocation until Message.recycle.
        let handler = unsafe { Handler::from_owned_native_handle(
            crate::native_handler_runtime_owner::handler_with_source_lease(
                self.handler.clone().into_owned_native_handle(), SourceLease::Rust(self.clone()))) };
        let what = event.what();
        match handler.typed(Arc::new(Dispatch { fields: Arc::downgrade(self) }))
            .execute_or_send(event, MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}

struct Dispatch { fields: Weak<Fields> }
impl TypedEventDispatcher<Event> for Dispatch {
    fn dispatch(&self, _: Event) { unreachable!("original fallible HandlerCaller callback") }
    fn try_dispatch(&self, event: Event) -> Result<(), CallbackFailure> {
        let fields = self.fields.upgrade().ok_or_else(|| lost_root("IME session HandlerCaller callback root was lost"))?;
        fields.execute(event)
    }
}

/// Actual original session wrapper class cast target. Only its constructor makes
/// this facet; a proxy/wrong class cannot become it by Binder identity lookup.
pub(crate) struct SessionWrapper { fields: Arc<Fields> }
impl Interface for SessionWrapper {}
impl IInputMethodSession for SessionWrapper {
    fn update_extracted_text(&self, token: i32, text: Option<Arc<ExtractedText>>) -> Result<(), CallbackFailure> {
        self.fields.execute_or_send(Event::UpdateExtractedText(token, text))
    }
    fn update_selection(&self, old: [i32; 2], new: [i32; 2], candidates: [i32; 2])
        -> Result<(), CallbackFailure> {
        self.fields.execute_or_send(Event::UpdateSelection { old, new, candidates })
    }
    fn view_clicked(&self, focus_changed: bool) -> Result<(), CallbackFailure> {
        self.fields.execute_or_send(Event::ViewClicked(focus_changed))
    }
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!("{}@{:x}", std::any::type_name::<Self>(), self as *const Self as usize)
            .to_utf16_vec())
    }
    fn native_class_name(&self) -> &'static str { std::any::type_name::<Self>() }
    fn is_proxy(&self) -> bool { false }
    fn finish_session(&self) -> Result<(), CallbackFailure> {
        self.fields.execute_or_send(Event::FinishSession)
    }
    fn finish_input(&self) -> Result<(), CallbackFailure> {
        self.fields.execute_or_send(Event::FinishInput)
    }
    fn remove_ime_surface(&self) -> Result<(), CallbackFailure> {
        self.fields.execute_or_send(Event::RemoveImeSurface)
    }
}
impl SessionWrapper {
    pub(crate) fn internal_session(&self) -> Option<Arc<dyn InputMethodSession>> { self.fields.session() }
}

/// Original constructor; a nullable channel skips receiver construction only at
/// that original branch. A real channel is registered on Context.getMainLooper.
pub(crate) fn new(context: Option<&ApplicationContextReference>,
    session: Arc<dyn InputMethodSession>, channel: Option<Arc<InputChannel>>)
    -> Result<Strong<dyn IInputMethodSession>, CallbackFailure> {
    let context = context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let queue = context.inherited_base.main_looper_queue()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let fields = Arc::new(Fields { handler: queue.create_handler(true, false),
        session: Mutex::new(Some(session)), channel: Mutex::new(channel.clone()),
        receiver: Mutex::new(None) });
    if let Some(channel) = channel {
        let receiver = Arc::new(ImeInputEventReceiver { fields: Arc::downgrade(&fields),
            base: Mutex::new(None), pending: Mutex::new(BTreeMap::new()) });
        let callbacks: Arc<dyn InputEventReceiverCallbacks> = receiver.clone();
        // SAFETY: same actual inner receiver, channel and main Looper. Its
        // callback_source retains this wrapper/virtual session while native
        // callbacks execute; publication occurs only after base construction.
        let base = unsafe { InputEventReceiver::new(Some(channel), Some(queue), &callbacks) }?;
        *receiver.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(base);
        *fields.receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(receiver);
    }
    Ok(BnInputMethodSession::new_binder(SessionWrapper { fields }, binder::BinderFeatures::default()))
}

struct ImeInputEventReceiver {
    // Original enclosing wrapper, rooted outward for each native/virtual call.
    fields: Weak<Fields>,
    base: Mutex<Option<Arc<InputEventReceiver>>>,
    // SparseArray key order; every row holds the SAME actual event.
    pending: Mutex<BTreeMap<i32, InputEventReference>>,
}
impl ImeInputEventReceiver {
    fn base(&self) -> Result<Arc<InputEventReceiver>, CallbackFailure> {
        self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(|| lost_root("IME InputEventReceiver superclass not assigned"))
    }
}
impl EventCallback for ImeInputEventReceiver {
    unsafe fn finished_event(&self, sequence: i32, handled: bool) -> Result<(), CallbackFailure> {
        let event = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&sequence);
        if let Some(event) = event { self.base()?.finish_input_event(Some(&event), handled)?; }
        Ok(())
    }
}
impl InputEventReceiverCallbacks for ImeInputEventReceiver {
    fn callback_source(&self) -> Result<Option<SourceLease>, CallbackFailure> {
        Ok(self.fields.upgrade().map(|fields| SourceLease::Rust(fields)))
    }
    unsafe fn on_input_event(&self, receiver: &Arc<InputEventReceiver>, event: InputEventReference)
        -> Result<(), CallbackFailure> {
        let fields = self.fields.upgrade().ok_or_else(|| lost_root("IME input receiver enclosing wrapper lost"))?;
        let Some(session) = fields.session() else {
            return receiver.finish_input_event(Some(&event), false);
        };
        let sequence = event.sequence_number();
        self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(sequence, event.clone());
        let callback: Arc<dyn EventCallback> = fields.receiver.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(|| lost_root("IME wrapper original receiver not assigned"))?;
        // Storage guard is gone before virtual dispatch; a synchronous
        // finishedEvent is allowed to remove/ack the just-inserted same row.
        match event.event().kind() {
            InputEventKind::Key => session.dispatch_key_event(sequence, &event, &callback),
            InputEventKind::Motion if event.is_from_source(4) =>
                session.dispatch_trackball_event(sequence, &event, &callback),
            InputEventKind::Motion => session.dispatch_generic_motion_event(sequence, &event, &callback),
        }
    }
    // Original InputEventReceiver control-event inherited defaults are empty.
    unsafe fn on_focus_event(&self, _: bool) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_pointer_capture_event(&self, _: bool) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_drag_event(&self, _: bool, _: f32, _: f32) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_touch_mode_changed(&self, _: bool) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_batched_input_event_pending(&self, receiver: &Arc<InputEventReceiver>, _: i32)
        -> Result<(), CallbackFailure> { receiver.consume_batched_input_events(-1).map(|_| ()) }
}

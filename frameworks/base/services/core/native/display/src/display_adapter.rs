// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayAdapter's original process-wide allocation, shared by every adapter in this server.
use native_framework::native_display_mode::Mode;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;
use crate::display_service::{display_device::DisplayDevice, SyncRoot};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError,
    MessageOptions, TypedEventDispatcher, TypedHandler};

/// Original DISPLAY_DEVICE_EVENT_ADDED.
pub const ADDED: i32 = 1;
/// Original DISPLAY_DEVICE_EVENT_CHANGED.
pub const CHANGED: i32 = 2;
/// Original DISPLAY_DEVICE_EVENT_REMOVED.
pub const REMOVED: i32 = 3;

/// Original DisplayAdapter.Listener; the repository consumes devices, never SF snapshots.
pub trait Listener: Send + Sync + 'static {
    /// Dispatched asynchronously with the same device reference, even after removal.
    fn on_display_device_event(&self, device: Arc<dyn DisplayDevice>, event: i32)
        -> Result<(), CallbackFailure>;
    /// Each request is separately dispatched; the listener decides traversal policy.
    fn on_traversal_requested(&self) -> Result<(), CallbackFailure>;
}
/// Original DisplayAdapter registration dispatch, retained in DMS's ordered adapter list.
pub trait RegisteredAdapter: Send + Sync {
    /// The original base registerLocked has no operations. LocalDisplayAdapter overrides it;
    /// VirtualDisplayAdapter inherits it and creates no display merely by being registered.
    fn register(self: Arc<Self>) -> crate::display_service::display_device_config::Result<()> { Ok(()) }
}
enum Event { Device(Arc<dyn DisplayDevice>, i32), Traversal }
struct Work {
    task: std::sync::Mutex<Option<Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>>>,
    token: CallbackToken,
}
impl native_framework::native_message::RustMessageCallback for Work {
    fn identity(&self) -> CallbackToken { self.token }
    fn class_name_utf16(&self) -> Option<Vec<u16>> { None }
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        let task = self.task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        task.expect("original Runnable executes once")()
    }
}
struct Dispatch(Arc<dyn Listener>);
impl TypedEventDispatcher<Event> for Dispatch {
    fn dispatch(&self, event: Event) {
        if let Err(error) = self.try_dispatch(event) { panic!("{error}"); }
    }
    fn try_dispatch(&self, event: Event) -> Result<(), CallbackFailure> {
        match event {
            Event::Device(device, event) => self.0.on_display_device_event(device, event),
            Event::Traversal => self.0.on_traversal_requested(),
        }
    }
}
/// The original adapter fields. All adapters receive the same DMS SyncRoot and its actual H.
pub struct DisplayAdapter {
    /// The caller's original DMS monitor, not an adapter-local synchronization authority.
    pub sync_root: Arc<SyncRoot>,
    /// The original system Context passed by DMS (not the overlay Context).
    pub context: NativeApplicationContext,
    events: TypedHandler<Event>,
}
impl DisplayAdapter {
    /// Original getHandler().sendMessage(PooledLambda) on this same Handler identity. The
    /// queued closure retains its original device/token; rejected post is the original false.
    pub(in crate::display_service) fn post_work(&self, work: impl FnOnce() -> Result<(), CallbackFailure> + Send + 'static)
        -> Result<(), CallbackFailure> {
        let task = Arc::new(Work { task: std::sync::Mutex::new(Some(Box::new(work))), token: CallbackToken::new() });
        let _ = unsafe { native_framework::native_handler_post_sdk_owner::post_message_delayed(
            self.events.handler().clone().into_owned_native_handle(), Some(task), 0) }?;
        Ok(())
    }
    /// Retains the original constructor's owner references and Handler identity.
    pub fn new(sync_root: Arc<SyncRoot>, context: NativeApplicationContext, handler: &Handler,
        listener: Arc<dyn Listener>) -> Self {
        Self { sync_root, context, events: handler.typed(Arc::new(Dispatch(listener))) }
    }
    fn post(&self, event: Event) {
        // Each Java lambda is a distinct callback. Never merge traversals, invoke inline, or
        // create another Handler. Original post's false result on a dead queue is ignored.
        match self.events.send(event, MessageOptions {
            callback_token: Some(CallbackToken::new()), ..MessageOptions::default()
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => {},
            Err(error) => panic!("unexpected asynchronous DisplayAdapter enqueue: {error}"),
        }
    }
    /// Original sendDisplayDeviceEventLocked; caller holds SyncRoot.
    pub fn send_device_event(&self, device: Arc<dyn DisplayDevice>, event: i32) {
        self.post(Event::Device(device, event));
    }
    /// Original sendTraversalRequestLocked; caller holds SyncRoot.
    pub fn send_traversal_request(&self) { self.post(Event::Traversal); }
    /// Original getHandler().getLooper().getQueue(), with no extra Handler or queue.
    pub fn queue(&self) -> native_framework::native_handler_runtime::MessageQueue { self.events.handler().queue() }
    /// Original getHandler, preserving its same identity for ContentObserver dispatch.
    pub(in crate::display_service) fn handler(&self) -> &Handler { self.events.handler() }
}
static NEXT_DISPLAY_MODE_ID: AtomicI32 = AtomicI32::new(1);
pub(in crate::display_service) fn create_mode(width: i32, height: i32, rate: f32, alternatives: &[f32], hdr: &[i32]) -> Mode {
    Mode::new(NEXT_DISPLAY_MODE_ID.fetch_add(1, Ordering::SeqCst), width, height, rate, alternatives, hdr)
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PermissionController's ServiceLifecycleDispatcher.java, with the original shared Registry.
//! Only the current observer-free startup path is admitted; LiveData/model query consumers
//! require their real registration/removal behavior before they can enter this path.

use native_androidx_lifecycle_client::{Event, Registry};
use native_handler_runtime::{CallbackFailure, CallbackToken, Looper, MessageOptions, TypedEventDispatcher, TypedHandler};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

struct DispatchRunnable {
    registry: Registry,
    event: Event,
    token: CallbackToken,
    executed: AtomicBool,
}
impl DispatchRunnable {
    fn run(&self) -> Result<(), CallbackFailure> {
        if !self.executed.load(Ordering::Acquire) {
            self.registry.handle_event(self.event)?;
            // The original sets mWasExecuted AFTER handleLifecycleEvent: a failed call
            // remains unexecuted, and an already-posted copy stays in the queue as a no-op.
            self.executed.store(true, Ordering::Release);
        }
        Ok(())
    }
}

struct Dispatcher;
impl TypedEventDispatcher<Arc<DispatchRunnable>> for Dispatcher {
    fn dispatch(&self, event: Arc<DispatchRunnable>) {
        event.run().expect("ServiceLifecycleDispatcher callback failed");
    }
    fn try_dispatch(&self, event: Arc<DispatchRunnable>) -> Result<(), CallbackFailure> {
        event.run()
    }
}

pub(super) struct ServiceLifecycleDispatcher {
    registry: Registry,
    handler: TypedHandler<Arc<DispatchRunnable>>,
    last: Option<Arc<DispatchRunnable>>,
}
impl ServiceLifecycleDispatcher {
    pub(super) fn new() -> Result<Self, String> {
        // Original order: new CheckLifecycleRegistry(provider), then new Handler() on the
        // constructing thread's Looper, NOT an unconditional main-Looper substitution.
        let registry = Registry::new();
        let queue = Looper::current_queue()
            .ok_or_else(|| "ServiceLifecycleDispatcher Handler requires Looper.prepare()".to_owned())?;
        let handler = queue.create_handler(false, false).typed(Arc::new(Dispatcher));
        Ok(Self { registry, handler, last: None })
    }

    fn post(&mut self, event: Event) -> Result<(), CallbackFailure> {
        if let Some(last) = self.last.as_ref() { last.run()?; }
        let runnable = Arc::new(DispatchRunnable {
            registry: self.registry.clone(), event, token: CallbackToken::new(),
            executed: AtomicBool::new(false),
        });
        self.last = Some(Arc::clone(&runnable));
        // Handler.postAtFrontOfQueue's boolean is ignored by the AOSP caller. A rejected
        // runnable is still mLastDispatchRunnable and the next pre-super call runs it inline.
        let options = MessageOptions { callback_token: Some(runnable.token), ..MessageOptions::default() };
        let _ = self.handler.send_at_front(runnable, options);
        Ok(())
    }

    pub(super) fn create(&mut self) -> Result<(), CallbackFailure> { self.post(Event::Create) }
    pub(super) fn start(&mut self) -> Result<(), CallbackFailure> { self.post(Event::Start) }
    pub(super) fn rebind(&mut self) -> Result<(), CallbackFailure> {
        self.post(Event::Start)?;
        self.post(Event::Resume)
    }
    pub(super) fn unbind(&mut self) -> Result<(), CallbackFailure> { self.post(Event::Stop) }
    pub(super) fn destroy(&mut self) -> Result<(), CallbackFailure> {
        self.post(Event::Stop)?;
        self.post(Event::Destroy)
    }
}

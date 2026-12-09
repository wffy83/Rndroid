// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original DisplayTrackerImpl display-change registration used by CommandQueue.
//! Brightness subscription and getAllDisplays are not offered by this selected
//! consumer; they are not replaced by empty callbacks or a reconstructed display.
use native_application_abi::{SharedReference, SourceBinding};
use native_context_sdk::{DisplayListener, DisplayManager};
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, Looper, RunnableAction, runnable_abi::SharedRunnable};
use parking_lot::ReentrantMutex;
use std::{cell::RefCell, sync::{Arc, Weak}};

/// Display-indexed state kept in the original SparseArray key order.
pub(crate) struct DisplayValues<T>(Vec<(i32, T)>);

impl<T> DisplayValues<T> {
    pub(crate) fn new() -> Self {
        Self(Vec::new())
    }

    fn index(&self, display: i32) -> Result<usize, usize> {
        self.0.binary_search_by_key(&display, |(id, _)| *id)
    }

    pub(crate) fn get(&self, display: i32) -> Option<&T> {
        self.index(display).ok().map(|index| &self.0[index].1)
    }

    pub(crate) fn insert(&mut self, display: i32, value: T) {
        match self.index(display) {
            Ok(index) => self.0[index].1 = value,
            Err(index) => self.0.insert(index, (display, value)),
        }
    }

    pub(crate) fn get_or_insert_default(&mut self, display: i32) -> &T
    where
        T: Default,
    {
        let index = match self.index(display) {
            Ok(index) => index,
            Err(index) => {
                self.0.insert(index, (display, T::default()));
                index
            }
        };
        &self.0[index].1
    }

    pub(crate) fn remove(&mut self, display: i32) -> Option<T> {
        self.index(display).ok().map(|index| self.0.remove(index).1)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &(i32, T)> {
        self.0.iter()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Clone, Copy)]
pub enum DisplayEvent { Added(i32), Removed(i32), Changed(i32) }
/// Original DisplayTracker.Callback default methods are legitimate no-ops.
pub trait DisplayCallback: Send + Sync + 'static {
    fn on_display_added(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_removed(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_changed(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }
}
/// callback / original weak Runnable capture / same subscriber / run or task retirement;
/// event / value capture / original display callback arguments / same boundary.
struct CallbackWork { callback: Weak<dyn DisplayCallback>, event: DisplayEvent }
impl RunnableAction for CallbackWork {
    fn run(&self) -> Result<(), CallbackFailure> {
        // The Runnable performs the second original WeakReference.get. A
        // callback removed/collected while queued is not kept alive by its task.
        if let Some(callback) = self.callback.upgrade() {
            match self.event {
                DisplayEvent::Added(id) => callback.on_display_added(id),
                DisplayEvent::Removed(id) => callback.on_display_removed(id),
                DisplayEvent::Changed(id) => callback.on_display_changed(id),
            }
        } else { Ok(()) }
    }
}
/// The original HandlerExecutor, retaining precisely CommandQueue's mHandler.
/// It does not construct another Handler/queue or keep a strong Application edge.
/// handler / member / same target identity and Looper / executor retirement;
/// source / inward plus image code / accepted Runnable acquires actual Application /
/// executor retirement; handler_class / static metadata / original rejection text / process end.
pub struct CallbackExecutor {
    handler: Handler,
    source: SourceBinding,
    handler_class: &'static str,
}
impl CallbackExecutor {
    pub fn new(handler: Handler, source: SourceBinding, handler_class: &'static str) -> Arc<Self> {
        Arc::new(Self { handler, source, handler_class })
    }
    fn execute(&self, callback: Weak<dyn DisplayCallback>, event: DisplayEvent)
        -> Result<(), CallbackFailure> {
        let source = rooted(&self.source)?;
        let work = Arc::new(CallbackWork { callback, event });
        // Declaring-class metadata for the original Kotlin notifySubscribers lambda.
        let class_name = "com.android.systemui.settings.DisplayTrackerImpl".encode_utf16().collect::<Vec<_>>();
        let runnable = SharedRunnable::new(work, CallbackToken::new(), &class_name);
        // HandlerExecutor calls post on this SAME H. Framework's actual Message callback
        // takes precedence over H.handleMessage and clears at its normal recycle point.
        // The complete Application root lives outside the Runnable through release RETURN.
        if self.handler.post_shared(&runnable, &source)? { Ok(()) }
        else { Err(self.handler.executor_rejected(self.handler_class)) }
    }
}
#[derive(Clone)]
struct DataItem { callback: Weak<dyn DisplayCallback>, executor: Arc<CallbackExecutor> }
struct ChangedListener { tracker: Weak<DisplayTracker> }
impl ChangedListener {
    fn dispatch(&self, event: DisplayEvent) -> Result<(), CallbackFailure> {
        let tracker = self.tracker.upgrade().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::BrokenPipe,
                "NativeBoundary: accepted DisplayTracker listener lost its source object")))?;
        let list = tracker.callbacks.lock().borrow().clone();
        // Original Assert.isNotMainThread after the synchronized list snapshot.
        // Its production sTestThread is null; no test override is manufactured.
        if Looper::is_current_main_thread() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"should not be called from the main thread.".encode_utf16().collect::<Vec<_>>())));
        }
        for item in list {
            if item.callback.upgrade().is_some() {
                item.executor.execute(item.callback, event)?;
            }
        }
        Ok(())
    }
}
impl DisplayListener for ChangedListener {
    fn on_display_added(&self, id: i32) -> Result<(), CallbackFailure> {
        self.dispatch(DisplayEvent::Added(id))
    }
    fn on_display_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        self.dispatch(DisplayEvent::Changed(id))
    }
    fn on_display_removed(&self, id: i32) -> Result<(), CallbackFailure> {
        self.dispatch(DisplayEvent::Removed(id))
    }
}
/// Same component-singleton DisplayTrackerImpl and its original callback list.
pub struct DisplayTracker {
    manager: DisplayManager,
    background_handler: Handler,
    callbacks: ReentrantMutex<RefCell<Vec<DataItem>>>,
    changed_listener: Arc<ChangedListener>,
    source: SourceBinding,
}
impl DisplayTracker {
    pub fn new(manager: DisplayManager, background_handler: Handler, source: SourceBinding) -> Arc<Self> {
        Arc::new_cyclic(|weak| Self { manager, background_handler,
            callbacks: ReentrantMutex::new(RefCell::new(Vec::new())),
            changed_listener: Arc::new(ChangedListener { tracker: weak.clone() }), source })
    }
    pub fn default_display_id(&self) -> i32 { 0 }
    pub fn all_displays(&self) -> Result<Vec<native_display_client::Display>, CallbackFailure> {
        self.manager.get_displays()
    }
    pub fn display(&self, id: i32) -> Result<Option<native_display_client::Display>, CallbackFailure> {
        self.manager.get_display(id)
    }
    pub fn add_display_change_callback(&self, callback: Arc<dyn DisplayCallback>,
        executor: Arc<CallbackExecutor>) -> Result<(), CallbackFailure> {
        let source = rooted(&self.source)?;
        let monitor = self.callbacks.lock();
        let empty = monitor.borrow().is_empty();
        if empty {
            // Original list monitor spans registration, but no RefCell field
            // borrow does. A synchronous original callback can reenter it.
            self.manager.register_listener(self.changed_listener.clone(),
                Some(&self.background_handler), source.as_reference())?;
        }
        monitor.borrow_mut().push(DataItem { callback: Arc::downgrade(&callback), executor });
        Ok(())
    }
    pub fn remove_callback(&self, callback: &Arc<dyn DisplayCallback>) -> Result<(), CallbackFailure> {
        let monitor = self.callbacks.lock();
        let (retired, empty) = {
            let mut fields = monitor.borrow_mut();
            let mut retired = Vec::new();
            let mut index = 0;
            while index < fields.len() {
                let same_or_empty = fields[index].callback.upgrade().map_or(true, |value|
                    std::ptr::eq(Arc::as_ptr(&value) as *const (), Arc::as_ptr(callback) as *const ()));
                if same_or_empty { retired.push(fields.remove(index)); } else { index += 1; }
            }
            (retired, fields.is_empty())
        };
        let changed = !retired.is_empty();
        drop(retired);
        if changed && empty {
            self.manager.unregister_listener(&self.changed_listener)?;
        }
        Ok(())
    }
}
fn rooted(binding: &SourceBinding) -> Result<SharedReference, CallbackFailure> {
    binding.rooted_shared().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::BrokenPipe, "Native SystemUI DisplayTracker source is retired")))
}

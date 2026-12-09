// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Display listener delivery and error types shared by the platform.

#[cfg(not(native_framework_libcore))]
extern crate native_display_info;

#[cfg(native_framework_libcore)]
pub use crate::native_display_manager_global::DisplayManager;

use crate::native_display_info::DisplayInfo;
use native_display_client::QueryError;
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor, Looper,
    TypedEventDispatcher};
use native_utf16::EncodeUtf16 as _;
use std::sync::{Arc, Mutex, atomic::{AtomicI64, AtomicU64, Ordering}};

/// Constructor failures retain their original query or ColorSpace boundary.
#[derive(Debug)]
pub enum CreationError {
    /// Original Global Binder query failure.
    Query(QueryError),
    /// Actual shared ColorSpace lookup/allocation exception, including its retained capture.
    ColorSpace(native_color_space_client::Error),
}
impl From<QueryError> for CreationError {
    fn from(error: QueryError) -> Self { Self::Query(error) }
}
impl std::fmt::Display for CreationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Query(error) => write!(f, "{error}"),
            Self::ColorSpace(error) => std::fmt::Display::fmt(error, f) }
    }
}
impl std::error::Error for CreationError {}
/// Original DisplayManager.DisplayListener callbacks, delivered on the selected Handler.
pub trait DisplayListener: Send + Sync + 'static {
    /// The original listener object's data identity, independent of an outward
    /// lease wrapper. Ordinary listeners use their allocation; an inner-class
    /// outward projection returns its same resident binding's identity.
    fn identity(&self) -> usize { self as *const Self as *const () as usize }
    /// A display appeared.
    fn on_display_added(&self, id: i32) -> Result<(), CallbackFailure>;
    /// A display's observable information changed.
    fn on_display_changed(&self, id: i32) -> Result<(), CallbackFailure>;
    /// A display was removed.
    fn on_display_removed(&self, id: i32) -> Result<(), CallbackFailure>;
}

struct DisplayEvent { id: i32, event: i32, info: Option<DisplayInfo>, generation: u64 }
struct DisplayDispatch {
    listener: Arc<dyn DisplayListener>,
    generation: AtomicU64, mask: AtomicI64,
    last_info: Mutex<DisplayInfo>,
    // The outward delegate (not Display's inward resident list) retains the
    // original inner-class Display through every queued/cancelled Runnable.
    _source: Option<Arc<dyn std::any::Any + Send + Sync>>,
}
impl DisplayDispatch {
    fn handle_message(&self, event: &DisplayEvent) -> Result<(), CallbackFailure> {
        if event.generation != self.generation.load(Ordering::SeqCst) { return Ok(()); }
        let mask = self.mask.load(Ordering::SeqCst);
        match event.event {
            1 if mask & 1 != 0 => self.listener.on_display_added(event.id),
            2 if mask & 4 != 0 => {
                if let Some(info) = &event.info {
                    let mut last = self.last_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if !info.equals(&last).map_err(CallbackFailure::new)? {
                        *last = info.clone();
                        drop(last);
                        return self.listener.on_display_changed(event.id);
                    }
                }
                Ok(())
            }
            3 if mask & 2 != 0 => self.listener.on_display_removed(event.id),
            4 if mask & 8 != 0 => self.listener.on_display_changed(event.id),
            5 if mask & 16 != 0 => self.listener.on_display_changed(event.id),
            _ => Ok(()),
        }
    }
}

// Original sendDisplayEvent's outer Runnable keeps its delegate alive until
// the Handler Message is recycled. The inner Message is a separate reference:
// successful handle (including generation cancellation) recycles it earlier;
// a thrown listener failure does not run that normal-only recycle statement.
struct PostedDisplayEvent {
    dispatch: Arc<DisplayDispatch>,
    event: Mutex<Option<DisplayEvent>>,
}
struct DisplayRunnable(Arc<PostedDisplayEvent>);
impl TypedEventDispatcher<()> for DisplayRunnable {
    fn dispatch(&self, event: ()) {
        self.try_dispatch(event).expect("original DisplayListener Runnable failure");
    }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        self.run()
    }
}
impl DisplayRunnable {
    fn run(&self) -> Result<(), CallbackFailure> {
        let event = {
            let inner = self.0.event.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let event = inner.as_ref().expect("original posted Display Message dispatched once");
            DisplayEvent { id: event.id, event: event.event,
                info: event.info.clone(), generation: event.generation }
        };
        // No message field guard crosses a virtual listener or unregister.
        self.0.dispatch.handle_message(&event)?;
        drop(event);
        let recycled = self.0.event.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(recycled);
        Ok(())
    }
}
/// Original delegate connected to one listener and one executor.
pub struct DisplayListenerDelegate {
    identity: usize,
    executor: DisplayListenerExecutor,
    dispatch: Arc<DisplayDispatch>,
}

impl DisplayListenerDelegate {
    /// The original listener's identity used for duplicate registration and removal.
    pub fn identity(&self) -> usize { self.identity }

    /// Posts the same display information with the original dispatch generation.
    pub fn send(&self, id: i32, event: i32, info: Option<DisplayInfo>) -> Result<(), CallbackFailure> {
        let event = DisplayEvent { id, event, info,
            generation: self.dispatch.generation.load(Ordering::SeqCst) };
        self.executor.execute(Arc::new(DisplayRunnable(Arc::new(PostedDisplayEvent {
            dispatch: self.dispatch.clone(), event: Mutex::new(Some(event)),
        }))))
    }

    /// Cancels queued events before the original unregister mask update.
    pub fn clear_events(&self) { self.dispatch.generation.fetch_add(1, Ordering::SeqCst); }

    /// Updates the original delegate on duplicate registration.
    pub fn set_mask(&self, mask: i64) { self.dispatch.mask.store(mask, Ordering::SeqCst); }
}

/// The two actual Executor implementations currently supplied to this original
/// delegate. ViewRoot's lambda calls Handler.post and ignores false; it is not
/// a HandlerExecutor and must not acquire its rejection exception.
#[derive(Clone)]
pub enum DisplayListenerExecutor {
    /// Original Handler overload's new HandlerExecutor on its springboard H.
    Handler(HandlerExecutor),
    /// Original ViewRootImpl.mExecutor lambda, retaining that same outward H.
    ViewRootPost(Handler),
}
impl DisplayListenerExecutor {
    fn execute(&self, runnable: Arc<DisplayRunnable>)
        -> Result<(), CallbackFailure> {
        match self {
            Self::Handler(executor) => executor.execute_typed_original(runnable, ()),
            Self::ViewRootPost(handler) => match HandlerExecutor::new(handler).execute_typed(runnable, ()) {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
                Err(HandlerError::CallbackFailed(failure)) => Err(failure),
                Err(error) => Err(CallbackFailure::new(error)),
            },
        }
    }
}
/// Original Global.registerDisplayListener(listener, handler, eventsMask).
/// Handler/Looper selection and springboard construction precede the mask
/// check and Global's identity lookup. A failed registration preserves the
/// original partial list/callback state in Global, not a second subscriber table.
pub fn prepare_display_listener(listener: Arc<dyn DisplayListener>, handler: Option<&Handler>,
    events_mask: i64) -> Result<Arc<DisplayListenerDelegate>, CallbackFailure> {
    let springboard = match handler {
        Some(handler) => handler.create_handler(false, false),
        None => Looper::current_queue().or_else(Looper::main_queue)
            .ok_or_else(|| native_throwable_sdk::runtime_exception_message(Some(
                &"Could not get Looper for the UI thread.".to_utf16_vec())))?
            .create_handler(false, false),
    };
    let executor = DisplayListenerExecutor::Handler(HandlerExecutor::with_original_class_name(
        &springboard, "android.os.Handler"));
    prepare_display_listener_executor(listener, &executor, events_mask, None)
}

/// Original Executor overload, on the exact supplied executor. source retains
/// the original inner-class owner for a real escaped delegate, not a new cache.
pub fn prepare_display_listener_executor(listener: Arc<dyn DisplayListener>,
    executor: &DisplayListenerExecutor, events_mask: i64,
    source: Option<Arc<dyn std::any::Any + Send + Sync>>)
    -> Result<Arc<DisplayListenerDelegate>, CallbackFailure> {
    if events_mask == 0 {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"The set of events to listen to must not be empty.".to_utf16_vec())));
    }
    let identity = listener.identity();
    let dispatch = Arc::new(DisplayDispatch { listener, generation: AtomicU64::new(1),
        mask: AtomicI64::new(events_mask), last_info: Mutex::new(DisplayInfo::default()), _source: source });
    Ok(Arc::new(DisplayListenerDelegate { identity, executor: executor.clone(), dispatch }))
}

/// A Context/resource error remains separate from the original Global query exception.
#[derive(Debug)]
pub enum GetDisplayError<E> {
    /// Original Context selection error, retained in the caller's own image.
    Context(E),
    /// Original DisplayManagerGlobal query or null-Global exception.
    Query(QueryError),
    /// Existing Resources.getConfiguration construction failure; not fabricated Binder status.
    Resources(String),
}
impl<E: std::fmt::Display> std::fmt::Display for GetDisplayError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Context(error) => write!(f, "{error}"),
            Self::Query(error) => write!(f, "{error}"), Self::Resources(error) => write!(f, "{error}") }
    }
}
impl<E: std::fmt::Display + std::fmt::Debug> std::error::Error for GetDisplayError<E> {}

/// Original getDisplays first queries IDs, then selects each Context-compatible Display.
#[derive(Debug)]
pub enum GetDisplaysError<E> {
    /// Global.getDisplayIds failed before any per-display Context/resource lookup.
    Query(QueryError),
    /// Per-display getOrCreateDisplay failed at its original position in the ID sequence.
    Display(GetDisplayError<E>),
}
impl<E: std::fmt::Display> std::fmt::Display for GetDisplaysError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Query(error) => write!(f, "{error}"), Self::Display(error) => write!(f, "{error}") }
    }
}
impl<E: std::fmt::Display + std::fmt::Debug> std::error::Error for GetDisplaysError<E> {}

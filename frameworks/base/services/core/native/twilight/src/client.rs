// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TwilightManager LocalService boundary. State and listener registration stay with
//! TwilightService; the consumer owns its listener and Handler on the original Looper.

#![allow(missing_docs)]

use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor};
use native_framework::native_local_services::{add_service, DuplicateService, LocalService};
use std::{ffi::c_void, sync::Arc};

const NAME: &str = "com.android.server.twilight.TwilightManager";

/// Immutable API-34 TwilightState times, in UTC milliseconds.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TwilightState {
    pub sunrise_time_millis: i64,
    pub sunset_time_millis: i64,
}

/// The original consumer callback; null state is meaningful before a location is known.
pub trait TwilightListener: Send + Sync {
    fn on_twilight_state_changed(&self, state: Option<TwilightState>)
        -> Result<(), CallbackFailure>;
}

struct ListenerContext {
    listener: Arc<dyn TwilightListener>,
    handler: Handler,
}

/// One owned callback reference transferred to the Twilight owner even when registration fails.
#[repr(C)]
pub struct TwilightListenerRegistration {
    identity: usize,
    context: *mut c_void,
    post: unsafe extern "C" fn(*mut c_void, bool, TwilightState) -> *mut c_void,
    release: unsafe extern "C" fn(*mut c_void),
}

/// The provider's retained registration; the consumer code and Handler remain in their image.
pub struct RetainedTwilightListener(TwilightListenerRegistration);
unsafe impl Send for RetainedTwilightListener {}
unsafe impl Sync for RetainedTwilightListener {}
impl RetainedTwilightListener {
    /// Consumes exactly one registration reference.
    /// # Safety
    /// The input must be newly transferred by `TwilightManager::register_listener`.
    pub unsafe fn from_owned(value: TwilightListenerRegistration) -> Self { Self(value) }
    /// Stable identity of the original listener object, not its Handler or callback wrapper.
    pub fn identity(&self) -> usize { self.0.identity }
    /// Executes original `handler.post(() -> listener.onTwilightStateChanged(state))`.
    pub fn post(&self, state: Option<TwilightState>) -> Result<(), CallbackFailure> {
        outcome(unsafe { (self.0.post)(self.0.context, state.is_some(),
            state.unwrap_or_default()) })
    }
}
impl Drop for RetainedTwilightListener {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.context) }; }
}

unsafe extern "C" fn post_listener(context: *mut c_void, present: bool,
    state: TwilightState) -> *mut c_void {
    let retained = &*context.cast::<ListenerContext>();
    let listener = Arc::clone(&retained.listener);
    let state = present.then_some(state);
    // Handler.post returns false on a quit queue; TwilightService ignores that boolean. It
    // does not use HandlerExecutor's rejected-execution contract at this call site.
    match HandlerExecutor::new(&retained.handler)
        .execute_fallible(move || listener.on_twilight_state_changed(state)) {
        Ok(()) | Err(HandlerError::QueueClosed) => std::ptr::null_mut(),
        Err(HandlerError::CallbackFailed(failure)) => failure.into_owned_handle(),
        Err(error @ HandlerError::NullTokenOnSharedHandler) =>
            CallbackFailure::new(error).into_owned_handle(),
    }
}
unsafe extern "C" fn release_listener(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<ListenerContext>()));
}

/// Provider-owned narrow C ABI table under the original LocalServices class key.
#[repr(C)]
pub struct TwilightManagerTable {
    pub register_listener:
        unsafe extern "C" fn(*mut c_void, TwilightListenerRegistration) -> *mut c_void,
    pub unregister_listener: unsafe extern "C" fn(*mut c_void, usize) -> *mut c_void,
    pub get_last_twilight_state:
        unsafe extern "C" fn(*mut c_void, *mut bool, *mut TwilightState) -> *mut c_void,
}

/// Publishes this exact Twilight owner. Registry consumes `context` on duplicate rejection.
/// # Safety
/// The table and context remain paired, thread safe and image-lifetime valid.
pub unsafe fn publish(context: *mut c_void, table: &'static TwilightManagerTable,
    release: unsafe extern "C" fn(*mut c_void)) -> Result<(), DuplicateService> {
    add_service(NAME, context, (table as *const TwilightManagerTable).cast(), release)
}

fn outcome(pointer: *mut c_void) -> Result<(), CallbackFailure> {
    if pointer.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(pointer) }) }
}

/// Nullable LocalServices lookup; no client-side copy of the last twilight state.
pub struct TwilightManager(LocalService);
impl TwilightManager {
    pub fn get() -> Option<Self> { LocalService::get(NAME).map(Self) }

    pub fn register_listener(&self, listener: Arc<dyn TwilightListener>, handler: Handler)
        -> Result<(), CallbackFailure> {
        let identity = Arc::as_ptr(&listener) as *const () as usize;
        let registration = TwilightListenerRegistration {
            identity,
            context: Box::into_raw(Box::new(ListenerContext { listener, handler })).cast(),
            post: post_listener,
            release: release_listener,
        };
        let table = unsafe { self.0.table::<TwilightManagerTable>() };
        outcome(unsafe { (table.register_listener)(self.0.context(), registration) })
    }

    pub fn unregister_listener(&self, listener: &Arc<dyn TwilightListener>)
        -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<TwilightManagerTable>() };
        let identity = Arc::as_ptr(listener) as *const () as usize;
        outcome(unsafe { (table.unregister_listener)(self.0.context(), identity) })
    }

    pub fn get_last_twilight_state(&self)
        -> Result<Option<TwilightState>, CallbackFailure> {
        let table = unsafe { self.0.table::<TwilightManagerTable>() };
        let mut present = false;
        let mut state = TwilightState::default();
        outcome(unsafe { (table.get_last_twilight_state)(
            self.0.context(), &mut present, &mut state) })?;
        Ok(present.then_some(state))
    }
}

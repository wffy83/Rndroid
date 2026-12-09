// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AutoCorker state, using the same property/cork owner and process main Looper.
use super::*;
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, Looper, MessageOptions,
    TypedEventDispatcher, uptime_millis};

struct State { deadline: i64, handler: Option<Handler> }
pub(crate) struct AutoCorker { property: CString, delay: i32, state: Mutex<State> }
struct Dispatch(Arc<AutoCorker>);

impl TypedEventDispatcher<()> for Dispatch {
    fn dispatch(&self, event: ()) {
        // Runtime uses try_dispatch, so failures enter its original uncaught callback boundary.
        self.try_dispatch(event).expect("AutoCorker dispatch failed");
    }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        self.0.handle().map_err(Failure::into_callback_failure)
    }
}

impl AutoCorker {
    pub(crate) fn new(property: &CStr, delay: i32) -> Arc<Self> {
        Arc::new(Self { property: property.to_owned(), delay,
            state: Mutex::new(State { deadline: -1, handler: None }) })
    }
    fn schedule(self: &Arc<Self>, state: &mut State) -> Result<(), Failure> {
        let handler = state.handler.get_or_insert_with(||
            Looper::main_handler().expect("published main Looper cannot disappear"));
        match handler.typed(Arc::new(Dispatch(Arc::clone(self))))
            .send_at_time((), state.deadline as u64, MessageOptions { what: 0, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Original ignores false enqueue.
            Err(error) => Err(Failure::Handler(error)),
        }
    }
    pub(crate) fn auto_cork(self: &Arc<Self>) -> Result<(), Failure> {
        if !Looper::has_main_looper() {
            return invalidate(&self.property).map_err(Failure::Property);
        }
        let mut state = lock(&self.state);
        let queued = state.deadline >= 0;
        state.deadline = (uptime_millis() as i64).wrapping_add(self.delay as i64);
        if queued {
            let mut corks = lock(&CORKS);
            let count = corks.suppressed.entry(self.property.clone()).or_default();
            *count = count.wrapping_add(1);
            Ok(())
        } else {
            self.schedule(&mut state)?;
            cork_original(&self.property).map_err(Failure::Property)
        }
    }
    fn handle(self: &Arc<Self>) -> Result<(), Failure> {
        let mut state = lock(&self.state);
        if state.deadline < 0 { return Ok(()); }
        let now = uptime_millis() as i64;
        if state.deadline > now {
            state.deadline = now.wrapping_add(self.delay as i64);
            return self.schedule(&mut state);
        }
        state.deadline = -1;
        uncork_original(&self.property)
    }
}

/// # Safety
/// Property must be a valid terminated string. Release the returned owned handle once.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_property_auto_corker_create(property: *const c_char, delay: i32)
    -> *const c_void {
    Arc::into_raw(AutoCorker::new(CStr::from_ptr(property), delay)).cast()
}

/// # Safety
/// Handle must remain owned and live throughout this call.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_property_auto_corker_cork(handle: *const c_void) -> i32 {
    let pointer = handle.cast::<AutoCorker>();
    Arc::increment_strong_count(pointer);
    Arc::from_raw(pointer).auto_cork().map_or_else(Failure::legacy_code, |()| 0)
}

/// # Safety
/// Release exactly one owned reference, never during a call using that reference.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_property_auto_corker_release(handle: *const c_void) {
    // Queued messages retain their original AutoCorker/Handler until dispatch or disposal.
    drop(Arc::from_raw(handle.cast::<AutoCorker>()));
}

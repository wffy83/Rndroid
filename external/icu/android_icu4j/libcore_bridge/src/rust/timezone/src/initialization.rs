// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ZoneInfoDb DATA publication and original initialization failure ownership.
//! Same-thread reentry observes unassigned DATA; other threads wait. No callback holds the lock.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_block_guard_abi as guard;
use std::{ffi::c_void, sync::{Arc, Mutex, Condvar}, thread::ThreadId};
use crate::ZoneInfoDb;

/// The original immutable DATA initialization outcome, shared by its existing acquired handles.
pub struct Failure { kind: i32, message: String, policy: guard::Failure }
// BlockGuard's failure ABI requires cross-thread immutable diagnostics and final release.
// The owning policy still allocates/destroys the payload; this owner only retains its reference.
unsafe impl Send for Failure {}
unsafe impl Sync for Failure {}
impl std::fmt::Debug for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_tuple("InitializationFailure").field(&self.message).finish()
    }
}
impl Failure {
    pub(super) fn plain(kind: i32, message: &str) -> Self {
        Self { kind, message: message.to_owned(), policy: guard::Failure::success() }
    }
    pub(super) fn policy(policy: guard::Failure) -> Self {
        Self { kind: 2, message: "ZoneInfoDb initialization: file policy failure".to_owned(), policy }
    }
    #[cfg(target_os = "android")]
    pub(super) fn original(policy: guard::Failure) -> Self {
        Self { kind: 2, message: "ZoneInfoDb initialization: original Android failure".to_owned(), policy }
    }
    #[cfg(target_os = "android")]
    pub(super) fn illegal_size(size: i64) -> Self {
        let message = format!("Unsupported file size={size}");
        let units: Vec<u16> = message.to_utf16_vec();
        let policy = match native_throwable_reference_sdk::illegal_argument_message(Some(&units)) {
            Ok(error) => error.into_original(), Err(error) => error.into_original(),
        };
        Self { kind: 2, message, policy }
    }
    /// Original diagnostic; class and Throwable membership still come only from policy/readout.
    pub fn message(&self) -> &str { &self.message }
}
impl Drop for Failure {
    fn drop(&mut self) {
        if !self.policy.payload.is_null() {
            if let Some(destroy) = self.policy.destroy { unsafe { destroy(self.policy.payload) } }
        }
    }
}
enum State { Empty, Initializing(ThreadId), Ready(Arc<ZoneInfoDb>), Failed(Arc<Failure>) }
static DATA: Mutex<State> = Mutex::new(State::Empty);
static CHANGED: Condvar = Condvar::new();
pub(super) fn get() -> Result<Arc<ZoneInfoDb>, Arc<Failure>> {
    let current = std::thread::current().id();
    let mut state = DATA.lock().unwrap();
    loop {
        match &*state {
            State::Ready(data) => return Ok(Arc::clone(data)),
            State::Failed(error) => return Err(Arc::clone(error)),
            State::Initializing(thread) if *thread == current =>
                return Err(Arc::new(Failure::plain(6, "ZoneInfoDb DATA is not yet assigned"))),
            State::Initializing(_) => state = CHANGED.wait(state).unwrap(),
            State::Empty => break,
        }
    }
    *state = State::Initializing(current);
    drop(state);
    let result = ZoneInfoDb::load_with_fallback().map(Arc::new).map_err(Arc::new);
    let mut state = DATA.lock().unwrap();
    *state = match &result {
        Ok(data) => State::Ready(Arc::clone(data)),
        Err(error) => State::Failed(Arc::clone(error)),
    };
    CHANGED.notify_all();
    result
}

/// # Safety
/// A live initialization-failure handle is borrowed for this call.
#[no_mangle]
pub unsafe extern "C" fn native_zone_info_db_failure_retain(handle: *const c_void) {
    Arc::increment_strong_count(handle.cast::<Failure>());
}
/// # Safety
/// Consumes one acquired failure reference, in the allocating owner.
#[no_mangle]
pub unsafe extern "C" fn native_zone_info_db_failure_release(handle: *const c_void) {
    drop(Arc::from_raw(handle.cast::<Failure>()));
}
/// Original policy payload, borrowed until the failure handle is released; null for other causes.
/// # Safety
/// handle is a live acquired failure; kind is writable.
#[no_mangle]
pub unsafe extern "C" fn native_zone_info_db_failure_view(handle: *const c_void,
    kind: *mut i32) -> *const guard::Failure {
    let error = &*handle.cast::<Failure>();
    *kind = error.kind;
    if error.policy.payload.is_null() { std::ptr::null() } else { &error.policy }
}

/// # Safety
/// handle remains live; callback/context accept the borrowed UTF-8 diagnostic synchronously.
#[no_mangle]
pub unsafe extern "C" fn native_zone_info_db_failure_message(handle: *const c_void,
    context: *mut c_void, text: guard::Text) {
    let message = (&*handle.cast::<Failure>()).message();
    text(context, message.as_ptr(), message.len());
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original VibratorManagerService.NativeWrapper calls and finalizer ownership.
//! HAL algorithms, manager sharing and reconnect behavior stay in the original C++ owner.
use std::{ffi::c_void, ptr::NonNull};

/// One retained original listener reference transferred to the C++ native service.
#[repr(C)]
pub struct Listener {
    /// Non-null owned listener context; normally retains VibrationCompleteListener's weak owner.
    pub context: *mut c_void,
    /// Direct original callback, after the C++ wrapper's shared GetOrAttach entry. The callback
    /// retains original pending-error handling, must not detach an existing thread and may not
    /// substitute a Handler/thread. The creating helper owns thread-exit detach when needed.
    pub complete: unsafe extern "C" fn(*mut c_void, i64),
    /// Releases the listener in its allocating image; no cross-image Rust destructor.
    pub release: unsafe extern "C" fn(*mut c_void),
}
extern "C" {
    fn native_vibrator_manager_create(listener: Listener) -> *mut c_void;
    fn native_vibrator_manager_destroy(service: *mut c_void);
    fn native_vibrator_manager_capabilities(service: *mut c_void) -> i64;
    fn native_vibrator_manager_ids(service: *mut c_void, output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, bool, *const i32, usize));
    fn native_vibrator_manager_cancel_synced(service: *mut c_void);
    fn native_vibrator_manager_prepare_synced(service: *mut c_void, ids: *const i32, count: usize) -> bool;
    fn native_vibrator_manager_trigger_synced(service: *mut c_void, vibration_id: i64) -> bool;
}
/// One original initialized native wrapper; it is not a second HAL authority or cached ID list.
pub struct NativeWrapper(NonNull<c_void>);
// The original manager controller serializes its own HAL access. Listener is Send+Sync by contract.
unsafe impl Send for NativeWrapper {}
unsafe impl Sync for NativeWrapper {}
impl NativeWrapper {
    /// Replaces only NativeAllocationRegistry's VM carrier with explicit ownership.
    /// # Safety
    /// Transfers one live Send+Sync listener obeying its C ABI. Its release/complete functions
    /// must outlive all HAL callbacks, cannot unwind, and release must not reenter manager init.
    pub unsafe fn new(listener: Listener) -> Self {
        Self(NonNull::new(native_vibrator_manager_create(listener))
            .expect("original native manager allocation"))
    }
    /// Original zero-on-HAL-failure result; no caller-invented capabilities.
    pub fn capabilities(&self) -> i64 {
        unsafe { native_vibrator_manager_capabilities(self.0.as_ptr()) }
    }
    /// Original nullable array and HAL-provided order, without sorting or deduplication.
    pub fn vibrator_ids(&self) -> Option<Vec<i32>> {
        unsafe extern "C" fn receive(output: *mut c_void, present: bool, ids: *const i32, count: usize) {
            *output.cast::<Option<Vec<i32>>>() = if !present { None }
                else if count == 0 { Some(Vec::new()) }
                else { Some(std::slice::from_raw_parts(ids, count).to_vec()) };
        }
        let mut result: Option<Vec<i32>> = None;
        unsafe { native_vibrator_manager_ids(self.0.as_ptr(),
            (&mut result as *mut Option<Vec<i32>>).cast(), receive); }
        result
    }
    /// Original startup reset ignores the HAL status, as does NativeWrapper.cancelSynced.
    pub fn cancel_synced(&self) {
        unsafe { native_vibrator_manager_cancel_synced(self.0.as_ptr()) };
    }
    /// Raw NativeWrapper operation, retaining caller order and duplicate IDs. The Service
    /// callback must apply its original mCapabilities check BEFORE calling this method.
    pub fn prepare_synced(&self, ids: &[i32]) -> bool {
        unsafe { native_vibrator_manager_prepare_synced(self.0.as_ptr(), ids.as_ptr(), ids.len()) }
    }
    /// Original HAL trigger and completion listener, without an extra queue or callback owner.
    pub fn trigger_synced(&self, vibration_id: i64) -> bool {
        unsafe { native_vibrator_manager_trigger_synced(self.0.as_ptr(), vibration_id) }
    }
}
impl Drop for NativeWrapper {
    fn drop(&mut self) { unsafe { native_vibrator_manager_destroy(self.0.as_ptr()) }; }
}

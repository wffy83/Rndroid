// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/VelocityTracker.java
// Copyright (C) 2006 The Android Open Source Project

//! Original VelocityTracker wrapper and process-shared two-object pool.
//! Algorithms and computed velocity remain in the original C++ owner/libinput.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_motion_event::MotionEvent;
use std::{ffi::c_void, ptr::NonNull, sync::{Arc, Mutex}};
pub mod sdk;

static POOL: Mutex<Vec<Arc<VelocityTracker>>> = Mutex::new(Vec::new());
const DEFAULT: i32 = -1;
struct Native(NonNull<c_void>);
// All accesses borrow the same original native state through VelocityTracker.native.
unsafe impl Send for Native {}
impl Drop for Native { fn drop(&mut self) { unsafe { native_velocity_tracker_destroy(self.0.as_ptr()); } } }

/// One actual Java-wrapper replacement; ordinary independent references share it.
pub struct VelocityTracker { strategy: i32, native: Mutex<Native> }
impl VelocityTracker {
    /// Original no-argument obtain, using the same process pool.
    pub fn obtain() -> Result<Arc<Self>, CallbackFailure> {
        let cached = POOL.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pop();
        match cached { Some(cached) => Ok(cached), None => Self::obtain_strategy(DEFAULT) }
    }
    /// Original hidden/testing obtain(int) always constructs, even for DEFAULT.
    pub fn obtain_strategy(strategy: i32) -> Result<Arc<Self>, CallbackFailure> {
        let strategy = if strategy == DEFAULT {
            let global = crate::native_input_manager_global_client::InputManagerGlobal::get_instance_original()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            match global.velocity_tracker_strategy() {
                Some(value) if !value.is_empty() => strategy_id(&value),
                _ => strategy,
            }
        } else { strategy };
        let native = Native(NonNull::new(unsafe { native_velocity_tracker_create(strategy) })
            .expect("original nativeInitialize allocates VelocityTrackerState"));
        Ok(Arc::new(Self { strategy, native: Mutex::new(native) }))
    }
    /// Original hidden string overload: null uses the pool; other names construct.
    pub fn obtain_named(strategy: Option<&str>) -> Result<Arc<Self>, CallbackFailure> {
        match strategy { None => Self::obtain(), Some(name) => Self::obtain_strategy(strategy_id(name)) }
    }
    /// Original pool contract: only default strategy clears and enters the pool.
    /// No implicit recycle is performed by Drop; the last actual owner frees C++ state.
    pub fn recycle(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if self.strategy == DEFAULT {
            self.clear();
            let mut pool = POOL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if pool.iter().any(|entry| Arc::ptr_eq(entry, self)) {
                return Err(native_throwable_sdk::illegal_state_message(Some(
                    &"Already in the pool!".to_utf16_vec())));
            }
            if pool.len() < 2 { pool.push(self.clone()); }
        }
        Ok(())
    }
    /// The original selected strategy value, including an unknown explicit int.
    pub fn strategy_id(&self) -> i32 { self.strategy }
    /// Original nativeClear deliberately does not rewrite the computed-result snapshot.
    pub fn clear(&self) { self.with_native(|native| unsafe { native_velocity_tracker_clear_native(native); }); }
    /// Original null-argument error followed by the original native event reader.
    pub fn add_movement(&self, event: Option<&MotionEvent>) -> Result<(), CallbackFailure> {
        let event = event.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"event must not be null".to_utf16_vec())))?;
        self.with_native(|native| unsafe {
            event.with_native_for_read(|motion| native_velocity_tracker_add_native(native, motion));
        });
        Ok(())
    }
    /// Original computeCurrentVelocity; units and limit are passed unchanged.
    pub fn compute_current_velocity(&self, units: i32, maximum: f32) {
        self.with_native(|native| unsafe { native_velocity_tracker_compute_native(native, units, maximum); });
    }
    /// Original active-pointer (-1) and per-axis read of the computed snapshot.
    pub fn axis_velocity(&self, axis: i32, pointer: i32) -> f32 {
        self.with_native(|native| unsafe { native_velocity_tracker_get_native(native, axis, pointer) })
    }
    /// Original libinput axis capability, with no separate Rust support list.
    pub fn is_axis_supported(&self, axis: i32) -> bool { unsafe { native_velocity_tracker_axis_supported_native(axis) } }
    fn with_native<R>(&self, read: impl FnOnce(*mut c_void) -> R) -> R {
        let state = self.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        read(state.0.as_ptr())
    }
}
fn strategy_id(name: &str) -> i32 {
    match name { "impulse" => 0, "lsq1" => 1, "lsq2" => 2, "lsq3" => 3,
        "wlsq2-delta" => 4, "wlsq2-central" => 5, "wlsq2-recent" => 6,
        "int1" => 7, "int2" => 8, "legacy" => 9, _ => DEFAULT }
}
extern "C" {
    fn native_velocity_tracker_create(strategy: i32) -> *mut c_void;
    fn native_velocity_tracker_destroy(state: *mut c_void);
    fn native_velocity_tracker_clear_native(state: *mut c_void);
    fn native_velocity_tracker_add_native(state: *mut c_void, event: *const c_void);
    fn native_velocity_tracker_compute_native(state: *mut c_void, units: i32, maximum: f32);
    fn native_velocity_tracker_get_native(state: *mut c_void, axis: i32, pointer: i32) -> f32;
    fn native_velocity_tracker_axis_supported_native(axis: i32) -> bool;
}

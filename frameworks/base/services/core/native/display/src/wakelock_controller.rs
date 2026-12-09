// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/WakelockController.java
// Copyright (C) 2022 The Android Open Source Project

//! DPC2's WakelockController. Calls run on its existing Handler thread with no data lock held.
use native_framework::native_display_manager_internal::DisplayPowerCallbacksHandle;
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::{Mutex, MutexGuard};

#[derive(Clone, Copy)]
#[repr(usize)]
/// Original five suspend-blocker roles; not Framework application wake locks.
pub enum Wakelock {
    /// Pending positive proximity callback.
    ProximityPositive,
    /// Pending negative proximity callback.
    ProximityNegative,
    /// Sensor reading awaiting debounce.
    ProximityDebounce,
    /// Pending display readiness callback.
    StateChanged,
    /// Incomplete display power transition.
    UnfinishedBusiness,
}
const ALL: [Wakelock; 5] = [Wakelock::ProximityPositive, Wakelock::ProximityNegative,
    Wakelock::ProximityDebounce, Wakelock::StateChanged, Wakelock::UnfinishedBusiness];
/// Per-DPC bookkeeping backed by the SAME PMS display suspend blocker.
pub struct WakelockController {
    callbacks: DisplayPowerCallbacksHandle,
    ids: [String; 5],
    // Only short storage borrows; original fields are Handler-confined, not a new monitor.
    acquired: Mutex<[bool; 5]>,
}
impl WakelockController {
    /// Constructor has no acquire, callback or Handler side effect.
    pub fn new(display_id: i32, callbacks: DisplayPowerCallbacksHandle) -> Self {
        Self { callbacks, acquired: Mutex::new([false; 5]), ids: [
            format!("[{display_id}]prox positive"), format!("[{display_id}]prox negative"),
            format!("[{display_id}]prox debounce"), format!("[{display_id}]on state changed"),
            format!("[{display_id}]unfinished business")] }
    }
    fn state(&self) -> MutexGuard<'_, [bool; 5]> { self.acquired.lock().unwrap_or_else(|e| e.into_inner()) }
    /// Current original pending flag, read on the owning Handler thread.
    pub fn is_acquired(&self, kind: Wakelock) -> bool { self.state()[kind as usize] }
    /// Acquire once; commit the flag only after the original callback returns.
    pub fn acquire(&self, kind: Wakelock) -> Result<bool, CallbackFailure> {
        let index = kind as usize;
        if self.state()[index] { return Ok(false); }
        self.callbacks.acquire_suspend_blocker(&self.ids[index])?;
        self.state()[index] = true;
        Ok(true)
    }
    /// Release once; a failing callback leaves the original acquired flag unchanged.
    pub fn release(&self, kind: Wakelock) -> Result<bool, CallbackFailure> {
        let index = kind as usize;
        if !self.state()[index] { return Ok(false); }
        self.callbacks.release_suspend_blocker(&self.ids[index])?;
        self.state()[index] = false;
        Ok(true)
    }
    /// Release in original type order, stopping at the first callback failure.
    pub fn release_all(&self) -> Result<(), CallbackFailure> {
        for kind in ALL { self.release(kind)?; }
        Ok(())
    }
    // These are the original Runnable bodies. The caller posts them on the original Handler;
    // no automatic repost, finally-release or Drop rollback changes original error ordering.
    /// Body of the original positive-proximity Runnable.
    pub fn on_proximity_positive(&self) -> Result<(), CallbackFailure> {
        self.deliver(Wakelock::ProximityPositive, DisplayPowerCallbacksHandle::on_proximity_positive)
    }
    /// Body of the original negative-proximity Runnable.
    pub fn on_proximity_negative(&self) -> Result<(), CallbackFailure> {
        self.deliver(Wakelock::ProximityNegative, DisplayPowerCallbacksHandle::on_proximity_negative)
    }
    /// Body of the original state-changed Runnable.
    pub fn on_state_changed(&self) -> Result<(), CallbackFailure> {
        self.deliver(Wakelock::StateChanged, DisplayPowerCallbacksHandle::on_state_changed)
    }
    fn deliver(&self, kind: Wakelock, callback: fn(&DisplayPowerCallbacksHandle) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let index = kind as usize;
        {
            let mut state = self.state();
            if !state[index] { return Ok(()); }
            state[index] = false;
        }
        callback(&self.callbacks)?;
        self.callbacks.release_suspend_blocker(&self.ids[index])
    }
}

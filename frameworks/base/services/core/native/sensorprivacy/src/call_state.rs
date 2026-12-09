// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SensorPrivacyService.CallStateHelper's original two callback bodies and state monitor.
//! Registration is a separate, still-unfinished normal phase-500 step through the Context's
//! TelephonyManager. These objects must not be installed in the diagnostic lifecycle as a
//! substitute for that registration, or used to claim the normal constructor completed.
use super::{Result, SensorPrivacyService};
use native_framework::native_binder_process::BinderCallingIdentity;
use native_monitor_client::Monitor;
use crate::native_sensor_privacy_state::Key;
use native_framework::native_telephony_callback::TelephonyCallback;
use std::sync::{Arc, Mutex, atomic::Ordering};

const SOFTWARE: i32 = 1;
const MICROPHONE: i32 = 1;
const OTHER: i32 = 5;

#[derive(Default)]
struct Flags { in_emergency_call: bool, mic_unmuted: bool }
struct CallState {
    owner: Arc<SensorPrivacyService>,
    monitor: Monitor,
    flags: Mutex<Flags>,
}
impl CallState {
    fn on_emergency_call(&self) -> Result<()> {
        let _monitor = self.monitor.enter();
        {
            let mut flags = self.flags.lock().unwrap_or_else(|error| error.into_inner());
            if flags.in_emergency_call { return Ok(()); }
            // Original partial update survives an exception in the following permission/query.
            flags.in_emergency_call = true;
        }
        let unmuted = self.owner.is_toggle_sensor_privacy_enabled(SOFTWARE, MICROPHONE)?;
        if unmuted {
            self.owner.set_toggle_unchecked(self.current_microphone_key(), OTHER, false)?;
        }
        self.flags.lock().unwrap_or_else(|error| error.into_inner()).mic_unmuted = unmuted;
        Ok(())
    }
    fn on_call_state(&self, state: i32) -> Result<()> {
        if state == 0 { return self.on_call_over(); }
        // onCall's second identity scope is original, despite the outer TelephonyCallback
        // scope around executor admission. It restores identity even if the dialog fails.
        let _identity = BinderCallingIdentity::clear();
        let _monitor = self.monitor.enter();
        self.owner.show_sensor_use_dialog(MICROPHONE)
    }
    fn on_call_over(&self) -> Result<()> {
        let _monitor = self.monitor.enter();
        let unmuted = {
            let mut flags = self.flags.lock().unwrap_or_else(|error| error.into_inner());
            if !flags.in_emergency_call { return Ok(()); }
            flags.in_emergency_call = false;
            flags.mic_unmuted
        };
        if unmuted {
            // Resolve current user now, not from the original emergency callback's subId or
            // a remembered starting user. Do not roll flags back if the state change fails.
            self.owner.set_toggle_unchecked(self.current_microphone_key(), OTHER, true)?;
            self.flags.lock().unwrap_or_else(|error| error.into_inner()).mic_unmuted = false;
        }
        Ok(())
    }
    fn current_microphone_key(&self) -> Key {
        Key { toggle_type: SOFTWARE, sensor: MICROPHONE,
            user_id: self.owner.current_user.load(Ordering::Relaxed) }
    }
}

/// Both callback objects are created before the first registration, as in CallStateHelper.
/// Keep this temporary alive during emergency-then-call-state registration. On constructor
/// failure it is dropped WITHOUT unregistering an earlier record; that record's Stub has only
/// a weak callback, while any already-queued Runnable retains its selected callback. It is NOT
/// a successfully constructed/registered lifecycle object yet.
pub struct CallStateHelper {
    state: Arc<CallState>,
    emergency_callback: TelephonyCallback,
    call_state_callback: TelephonyCallback,
}
impl CallStateHelper {
    /// Original constructor body. Normal phase 500 must call this AFTER KeyguardManager
    /// lookup and assign its result only on success; no diagnostic shortcut bypasses it.
    pub fn register(owner: Arc<SensorPrivacyService>) -> Result<Self> {
        // mTelephonyManager was selected by the outer service constructor, not fetched
        // anew from Context at phase 500. Keep it across both original registrations.
        let manager = owner.telephony_manager.clone();
        let helper = Self::unregistered(owner);
        let executor = crate::native_fg_thread::FgThread::process_shared()?.handler();
        let manager = manager.ok_or_else(|| super::exception(binder::ExceptionCode::NULL_POINTER,
            "java.lang.NullPointerException", "SensorPrivacyService.mTelephonyManager is null"))?;
        manager.register_telephony_callback(executor,
            &helper.emergency_callback)?;
        manager.register_telephony_callback(crate::native_fg_thread::FgThread::process_shared()?.handler(),
            &helper.call_state_callback)?;
        Ok(helper)
    }
    pub fn unregistered(owner: Arc<SensorPrivacyService>) -> Self {
        let state = Arc::new(CallState { owner, monitor: Monitor::new(), flags: Mutex::new(Flags::default()) });
        let emergency = state.clone();
        let emergency_callback = TelephonyCallback::outgoing_emergency_call(move |_, _| {
            emergency.on_emergency_call().map_err(super::lifecycle::observer_failure)
        });
        let call = state.clone();
        let call_state_callback = TelephonyCallback::call_state(move |value| {
            call.on_call_state(value).map_err(super::lifecycle::observer_failure)
        });
        Self { state, emergency_callback, call_state_callback }
    }
    pub fn emergency_callback(&self) -> &TelephonyCallback { &self.emergency_callback }
    pub fn call_state_callback(&self) -> &TelephonyCallback { &self.call_state_callback }
    pub fn is_in_emergency_call(&self) -> bool {
        let _monitor = self.state.monitor.enter();
        self.state.flags.lock().unwrap_or_else(|error| error.into_inner()).in_emergency_call
    }
}

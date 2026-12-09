// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/biometrics/sensors/AuthSessionCoordinator.java
// Copyright (C) 2022 The Android Open Source Project

//! Original AuthSessionCoordinator, AuthResultCoordinator and per-user lockout state.
//! Calls retain the original same-Handler discipline; the storage guard is not a
//! worker, dispatcher, authentication substitute or second lockout service.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

const TAG: &str = "AuthSessionCoordinator";
const STRENGTHS: [i32; 3] = [0x000f, 0x00ff, 0x0fff];
const PERMANENT: u8 = 1;
const TIMED: u8 = 2;
const UNLOCKED: u8 = 4;
#[derive(Clone, Copy, Default)]
struct Lockout { permanent: bool, timed: bool }
struct State {
    operations: HashSet<i32>,
    user: i32,
    authenticating: bool,
    result: [u8; 3],
    users: HashMap<i32, [Lockout; 3]>,
    calls: [Option<String>; 100],
    current: usize,
    number: i32,
}
impl State {
    fn add_call(&mut self, value: String) {
        self.calls[self.current] = Some(value);
        self.current = (self.current + 1) % self.calls.len();
        self.number = self.number.wrapping_add(1);
    }
    fn clear_session(&mut self) {
        self.authenticating = false;
        self.operations.clear();
    }
    fn update_result(&mut self, strength: i32, flag: u8) {
        if let Some(index) = STRENGTHS.iter().position(|value| *value == strength) {
            for value in &mut self.result[index..] { *value |= flag; }
        }
    }
    // MultiBiometricLockoutState allocates the user's map before checking strength.
    fn lockouts(&mut self, user: i32, strength: i32, permanent: Option<bool>, timed: Option<bool>) {
        let lockouts = self.users.entry(user).or_default();
        let Some(index) = STRENGTHS.iter().position(|value| *value == strength) else {
            log(6, "MultiBiometricLockoutState",
                &format!("increaseLockoutTime called for invalid strength : {strength}"));
            return;
        };
        for lockout in &mut lockouts[index..] {
            if let Some(permanent) = permanent { lockout.permanent = permanent; }
            if let Some(timed) = timed { lockout.timed = timed; }
        }
    }
    fn end_session(&mut self) {
        // Original convenience -> weak -> strong ordering, not ascending strength.
        for index in (0..STRENGTHS.len()).rev() {
            let flag = self.result[index];
            let strength = STRENGTHS[index];
            if flag & UNLOCKED != 0 {
                self.lockouts(self.user, strength, Some(false), None);
                self.lockouts(self.user, strength, None, Some(false));
            } else if flag & PERMANENT != 0 {
                self.lockouts(self.user, strength, Some(true), None);
            } else if flag & TIMED != 0 {
                self.lockouts(self.user, strength, None, Some(true));
            }
        }
        if self.operations.is_empty() {
            self.add_call(format!("internal : onAuthSessionEnded({})", self.user));
            self.clear_session();
        }
    }
    fn finish(&mut self, user: i32, sensor: i32, description: &str) {
        let mut failed = false;
        if !self.operations.contains(&sensor) {
            log(6, TAG, &format!("Error unable to find auth operation : {description}"));
            failed = true;
        }
        if user != self.user {
            log(6, TAG, &format!("Error mismatched userId, expected={} for {description}", self.user));
            failed = true;
        }
        if failed { return; }
        self.operations.remove(&sensor);
        if self.authenticating { self.end_session(); }
    }
}
/// Same BiometricContext-owned coordinator, shared by its modality providers.
pub struct AuthSessionCoordinator(Mutex<State>);
impl Default for AuthSessionCoordinator {
    fn default() -> Self {
        Self(Mutex::new(State { operations: HashSet::new(), user: 0,
            authenticating: false, result: [0; 3], users: HashMap::new(),
            calls: std::array::from_fn(|_| None), current: 0, number: 0 }))
    }
}
impl AuthSessionCoordinator {
    /// Original authStartedFor, including log insertion before validation.
    pub fn auth_started(&self, user: i32, sensor: i32, request: i64) {
        let mut state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.add_call(format!("authStartedFor(userId={user}, sensorId={sensor}, requestId={request})"));
        if !state.authenticating {
            state.operations.clear();
            state.user = user;
            state.authenticating = true;
            state.result = [0; 3];
            state.add_call(format!("internal : onAuthSessionStarted({user})"));
        }
        if state.operations.contains(&sensor) {
            log(6, TAG, &format!("Error, authStartedFor({sensor}) without being finished"));
            return;
        }
        if state.user != user {
            log(6, TAG, &format!("Error authStartedFor({user}) Incorrect userId, expected{}, ignoring...", state.user));
            return;
        }
        state.operations.insert(sensor);
    }
    /// Original permanent lockout contribution, recorded before finish validation.
    pub fn locked_out(&self, user: i32, strength: i32, sensor: i32, request: i64) {
        let mut state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let description = format!("lockOutFor(userId={user}, biometricStrength={strength}, sensorId={sensor}, requestId={request})");
        state.add_call(description.clone());
        state.update_result(strength, PERMANENT);
        state.finish(user, sensor, &description);
    }
    /// Original timed lockout contribution; time is logged, not a new expiry timer.
    pub fn timed_lockout(&self, user: i32, strength: i32, sensor: i32, time: i64, request: i64) {
        let mut state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let description = format!("lockOutTimedFor(userId={user}, biometricStrength={strength}, sensorId={sensor}time={time}, requestId={request})");
        state.add_call(description.clone());
        state.update_result(strength, TIMED);
        state.finish(user, sensor, &description);
    }
    /// Original authEndedFor: only a successful strong biometric contributes unlock.
    pub fn auth_ended(&self, user: i32, strength: i32, sensor: i32, request: i64, successful: bool) {
        let mut state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let description = format!("authEndedFor(userId={user} ,biometricStrength={strength}, sensorId={sensor}, requestId={request}, wasSuccessful={successful})");
        state.add_call(description.clone());
        if successful && strength == STRENGTHS[0] { state.update_result(strength, UNLOCKED); }
        state.finish(user, sensor, &description);
    }
    /// Original resetLockoutFor, called by real session lockout-clear callbacks.
    /// Non-strong contributions return without clearing the active session or user state.
    pub fn reset_lockout(&self, user: i32, strength: i32, request: i64) {
        let mut state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.add_call(format!("resetLockoutFor(userId={user} ,biometricStrength={strength}, requestId={request})"));
        if strength != STRENGTHS[0] { return; }
        state.clear_session();
        state.lockouts(user, strength, Some(false), None);
        state.lockouts(user, strength, None, Some(false));
    }
    /// Same per-user state. Query allocates the original unlocked map even for an
    /// invalid strength; permanent takes precedence over timed.
    pub fn lockout_state(&self, user: i32, strength: i32) -> i32 {
        let mut state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let lockouts = state.users.entry(user).or_default();
        let Some(index) = STRENGTHS.iter().position(|value| *value == strength) else {
            log(6, "MultiBiometricLockoutState", &format!(
                "Error, getLockoutState for unknown strength: {strength} returning LOCKOUT_NONE"));
            return 0;
        };
        if lockouts[index].permanent { 2 } else if lockouts[index].timed { 1 } else { 0 }
    }
}
fn log(priority: i32, tag: &str, message: &str) {
    native_framework::native_log_println::println_buffer(3, priority,
        &tag.to_utf16_vec(), &message.to_utf16_vec());
}

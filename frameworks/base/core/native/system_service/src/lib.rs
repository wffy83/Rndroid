// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/SystemService.java
//   Copyright (C) 2006 The Android Open Source Project

//! Complete android.os.SystemService: init controls and property-driven state waits.
//!
//! Holding table: PROPERTY_LOCK / class-static root / the original recursive monitor /
//! process exit; Notify / original SystemProperties callback list / same monitor /
//! process exit. Neither holds a service, Thread, timer or private property snapshot.
//! STATES replaces the original four-entry map, initialized by Android's real
//! SystemService$State preload before any APP/system-server consumer. Native keeps
//! those same four immutable entries locally, without a VM class-initialization table.
//! Wait guards borrow that same monitor and release it on every return or failure.

#[cfg(native_framework_libcore)]
use crate::native_system_clock_client;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::{Monitor, WaitError};
use crate::native_system_properties_callbacks::{ChangeRunnable, SystemProperties};
use once_cell::sync::OnceCell;
use std::{fmt, sync::Arc};

static PROPERTY_LOCK: OnceCell<Arc<Monitor>> = OnceCell::new();
static STATES: [State; 4] = [
    State(Value::Running),
    State(Value::Stopping),
    State(Value::Stopped),
    State(Value::Restarting),
];

struct Notify(Arc<Monitor>);
// The original callback can run concurrently/reentrantly; it only acquires the
// same recursive monitor and notifies its original wait set, without a Rust borrow.
unsafe impl ChangeRunnable for Notify {
    fn run(&self) -> Result<(), CallbackFailure> {
        self.0.enter().notify_all();
        Ok(())
    }
}

fn property_lock() -> Result<&'static Arc<Monitor>, CallbackFailure> {
    PROPERTY_LOCK.get_or_try_init(|| {
        let monitor = Arc::new(Monitor::new());
        crate::native_system_properties_callbacks::add_change_runnable(Arc::new(Notify(monitor.clone())))?;
        Ok(monitor)
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Value {
    Running,
    Stopping,
    Stopped,
    Restarting,
}

/// One of the four original canonical State values, present before product consumers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State(Value);
impl State {
    /// Original RUNNING value.
    pub fn running() -> Result<Self, CallbackFailure> {
        Ok(Self::values()?[0])
    }
    /// Original STOPPING value.
    pub fn stopping() -> Result<Self, CallbackFailure> {
        Ok(Self::values()?[1])
    }
    /// Original STOPPED value.
    pub fn stopped() -> Result<Self, CallbackFailure> {
        Ok(Self::values()?[2])
    }
    /// Original RESTARTING value.
    pub fn restarting() -> Result<Self, CallbackFailure> {
        Ok(Self::values()?[3])
    }
    /// Original values(), in declaration order, returning an independent array.
    pub fn values() -> Result<[Self; 4], CallbackFailure> {
        property_lock()?;
        Ok(STATES)
    }
    /// Original enum valueOf, with case-sensitive names and null/error prefixes.
    pub fn value_of(name: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        let states = Self::values()?;
        let name = name.ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(
                &"Name is null".encode_utf16().collect::<Vec<_>>(),
            ))
        })?;
        states
            .into_iter()
            .find(|state| ascii_eq(name, state.name()))
            .ok_or_else(|| {
                let prefix: Vec<_> = "No enum constant android.os.SystemService.State."
                    .encode_utf16()
                    .collect();
                match joined(&[&prefix, name]) {
                    Ok(message) => native_throwable_sdk::illegal_argument_message(Some(&message)),
                    Err(failure) => failure,
                }
            })
    }
    /// Original enum name/toString, which uses uppercase identifiers, not property values.
    pub fn name(self) -> &'static str {
        match self.0 {
            Value::Running => "RUNNING",
            Value::Stopping => "STOPPING",
            Value::Stopped => "STOPPED",
            Value::Restarting => "RESTARTING",
        }
    }
    /// Original enum declaration index.
    pub fn ordinal(self) -> usize {
        self.0 as usize
    }
}
impl fmt::Display for State {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(self.name())
    }
}
fn ascii_eq(value: &[u16], expected: &str) -> bool {
    value.iter().copied().eq(expected.bytes().map(u16::from))
}
fn joined(parts: &[&[u16]]) -> Result<Vec<u16>, CallbackFailure> {
    let length = parts
        .iter()
        .try_fold(0usize, |sum, part| sum.checked_add(part.len()))
        .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    let mut value = Vec::new();
    value
        .try_reserve_exact(length)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for part in parts {
        value.extend_from_slice(part);
    }
    Ok(value)
}
const NULL: &[u16] = &[110, 117, 108, 108];

/// Original instantiable utility class. Instances carry no service or per-instance state.
pub struct SystemService {
    _private: (),
}
impl SystemService {
    /// Original implicit public no-argument constructor, including class initialization.
    pub fn new() -> Result<Self, CallbackFailure> {
        property_lock()?;
        Ok(Self { _private: () })
    }
    /// Original ctl.start write; a null name is passed unchanged to SystemProperties.set.
    pub fn start(name: Option<&[u16]>) -> Result<(), CallbackFailure> {
        control("ctl.start", name)
    }
    /// Original ctl.stop write, with the original property validation/error carrier.
    pub fn stop(name: Option<&[u16]>) -> Result<(), CallbackFailure> {
        control("ctl.stop", name)
    }
    /// Original ctl.restart write, without waiting or synthesizing service readiness.
    pub fn restart(name: Option<&[u16]>) -> Result<(), CallbackFailure> {
        control("ctl.restart", name)
    }
    /// Original live init.svc read. Missing, empty and unrecognized values mean STOPPED.
    /// A null service is concatenated as the literal "null", as Java String concatenation does.
    pub fn get_state(service: Option<&[u16]>) -> Result<State, CallbackFailure> {
        property_lock()?;
        let key = joined(&[
            &"init.svc.".encode_utf16().collect::<Vec<_>>(),
            service.unwrap_or(NULL),
        ])?;
        let raw = SystemProperties::get(Some(&key))?;
        for (name, state) in ["running", "stopping", "stopped", "restarting"]
            .into_iter()
            .zip(&STATES)
        {
            if ascii_eq(&raw, name) {
                return Ok(*state);
            }
        }
        State::stopped()
    }
    /// Original State.STOPPED.equals(getState), including left-operand evaluation order.
    pub fn is_stopped(service: Option<&[u16]>) -> Result<bool, CallbackFailure> {
        let expected = State::stopped()?;
        Ok(expected == Self::get_state(service)?)
    }
    /// Original State.RUNNING.equals(getState), including left-operand evaluation order.
    pub fn is_running(service: Option<&[u16]>) -> Result<bool, CallbackFailure> {
        let expected = State::running()?;
        Ok(expected == Self::get_state(service)?)
    }
    /// Original elapsed-realtime deadline, live read under sPropertyLock and repeated
    /// Object.wait(timeoutMillis). Each wake waits the FULL argument, not the remainder.
    /// Interruptions are swallowed and consumed; state equality precedes timeout checking.
    pub fn wait_for_state(
        service: Option<&[u16]>,
        state: Option<State>,
        timeout_ms: i64,
    ) -> Result<(), CallbackFailure> {
        let monitor = property_lock()?;
        let end = native_system_clock_client::elapsed_realtime().wrapping_add(timeout_ms);
        loop {
            let guard = monitor.enter();
            let current = Self::get_state(service)?;
            let expected = state.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if expected == current {
                return Ok(());
            }
            if native_system_clock_client::elapsed_realtime() >= end {
                let message: Vec<_> =
                    format!(" currently {current}; waited {timeout_ms}ms for {expected}")
                        .encode_utf16()
                        .collect();
                let message = joined(&[
                    &"Service ".encode_utf16().collect::<Vec<_>>(),
                    service.unwrap_or(NULL),
                    &message,
                ])?;
                return Err(
                    match native_throwable_sdk::exception_message(
                        Some(&message),
                        Some("java.util.concurrent.TimeoutException"),
                    ) {
                        Ok(original) => original.into_callback_failure(),
                        Err(failure) => failure,
                    },
                );
            }
            consume_wait(guard.wait(timeout_ms, 0))?;
        }
    }
    /// Original ordered varargs scan and indefinite monitor wait. Empty arrays keep
    /// waiting; a null array throws under the monitor before the first wait.
    pub fn wait_for_any_stopped(
        services: Option<&[Option<&[u16]>]>,
    ) -> Result<(), CallbackFailure> {
        let monitor = property_lock()?;
        loop {
            let guard = monitor.enter();
            let services = services.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for service in services {
                if State::stopped()? == Self::get_state(*service)? {
                    return Ok(());
                }
            }
            consume_wait(guard.wait(0, 0))?;
        }
    }
}
fn control(key: &str, name: Option<&[u16]>) -> Result<(), CallbackFailure> {
    property_lock()?;
    SystemProperties::set(Some(&key.encode_utf16().collect::<Vec<_>>()), name)
}
fn consume_wait(result: Result<(), WaitError>) -> Result<(), CallbackFailure> {
    match result {
        Ok(()) | Err(WaitError::Interrupted) => Ok(()),
        Err(WaitError::InvalidTimeout) => {
            Err(native_throwable_sdk::illegal_argument_message(Some(
                &"timeout value is negative"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            )))
        }
    }
}

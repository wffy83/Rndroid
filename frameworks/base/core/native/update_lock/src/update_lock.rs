// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/UpdateLock.java
//   Copyright (C) 2012 The Android Open Source Project

//! Complete core/java/android/os/UpdateLock.java.
//! Holding table: mToken / owned original Binder / same identity+monitor for all
//! service calls / explicit release leaves token alive, final Drop retires it;
//! mTag / owned nullable immutable UTF-16 value / original service tag / final
//! Drop; token_monitor / instance monitor / acquire/release/isHeld/finalize /
//! instance end; sService / original process-static IUpdateLock / shared local
//! or remote service, never reset on death / process lifetime.
//!
//! Native lifecycle: no GC/finalizer thread is created. Current sole ATMS owner
//! retains this lock for process life. A held lock's final Native retirement
//! must occur outside an inbound Binder/SID context, or after explicit release;
//! this is a Native ownership constraint on future callers, not a SID restore.
//! Mature clear/restoreCallingIdentity restores UID/PID/explicit-identity only:
//! it deliberately cannot restore SID. Unheld Drop never changes caller context.
//! Held Drop uses the original FinalizerDaemon's process UID/PID, LAX policy,
//! zero Binder policy and unset Core/native work sources through System.logE
//! and token retirement, restoring the scoped caller fields afterward. Timing,
//! stack/thread and final retirement become explicit. Normal methods preserve
//! their actual caller context; no complete SID restoration is claimed.
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[cfg(native_framework_libcore)]
use crate::native_system;
#[cfg(not(native_framework_libcore))]
use native_system_sdk as native_system;

use crate::native_update_lock::interface::Interface;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex, OnceLock,
};

type Result<T> = std::result::Result<T, CallbackFailure>;
const _DEBUG: bool = false; // Original DEBUG; javac eliminates its diagnostic branches.
const TAG: &str = "UpdateLock";
const SERVICE_NAME: &str = "updatelock"; // Original Context.UPDATE_LOCK_SERVICE.
static SERVICE: OnceLock<Mutex<Option<Interface>>> = OnceLock::new();
fn service() -> &'static Mutex<Option<Interface>> {
    SERVICE.get_or_init(|| Mutex::new(None))
}
fn check_service() -> Result<()> {
    let absent = service()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_none();
    if absent {
        let found = Interface::as_interface(
            native_framework_service_manager::get_service_original(SERVICE_NAME)?,
        );
        // The original lookup is outside the instance monitor and static data
        // lock. Its nullable result is assigned at the original point, rather
        // than cached as a permanent absence or replaced with another service.
        let retired = {
            let mut current = service()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut *current, found)
        };
        drop(retired);
    }
    Ok(())
}
fn cached_service() -> Option<Interface> {
    service()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}
struct State {
    count: i32,
    held: bool,
}

/// Original per-instance advisory update lock, without an OTA/update authority.
/// Shared mutable count/held use the original token monitor and short data
/// locks. mRefCounted is an unsynchronized Java boolean: relaxed atomic access
/// makes Rust access safe without adding synchronization to its setter.
pub struct UpdateLock {
    token: Option<binder::SpIBinder>,
    tag: Option<Vec<u16>>,
    token_monitor: Monitor,
    state: Mutex<State>,
    ref_counted: AtomicBool,
}
impl UpdateLock {
    /// Original constructor: preserve nullable tag, then construct one real
    /// Binder. Reuse the existing typed constructor's same original failure.
    pub fn new(tag: Option<Vec<u16>>) -> Result<Self> {
        #[cfg(native_framework_libcore)]
        let token = crate::native_framework_binder::new_plain_token()?;
        #[cfg(not(native_framework_libcore))]
        let token = native_binder_constructor_sdk::new_plain_token()?;
        Ok(Self {
            token: Some(token),
            tag,
            token_monitor: Monitor::new(),
            state: Mutex::new(State {
                count: 0,
                held: false,
            }),
            ref_counted: AtomicBool::new(true),
        })
    }
    /// Original sticky-broadcast action; sending remains the service's authority.
    pub const UPDATE_LOCK_CHANGED: &'static str = "android.os.UpdateLock.UPDATE_LOCK_CHANGED";
    /// Original boolean extra key.
    pub const NOW_IS_CONVENIENT: &'static str = "nowisconvenient";
    /// Original wall-clock timestamp extra key.
    pub const TIMESTAMP: &'static str = "timestamp";
    /// Original setter does not enter the token monitor or reset count/held.
    pub fn set_reference_counted(&self, ref_counted: bool) {
        self.ref_counted.store(ref_counted, Ordering::Relaxed);
    }
    /// Original synchronized read of the same mHeld field.
    pub fn is_held(&self) -> bool {
        let _token = self.token_monitor.enter();
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .held
    }
    /// Original lookup precedes synchronized(mToken), including repeated absent-service lookup.
    pub fn acquire(&self) -> Result<()> {
        check_service()?;
        let _token = self.token_monitor.enter();
        self.acquire_locked()
    }
    fn acquire_locked(&self) -> Result<()> {
        let acquire = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !self.ref_counted.load(Ordering::Relaxed) {
                true
            } else {
                let previous = state.count;
                state.count = state.count.wrapping_add(1);
                previous == 0
            }
        };
        if acquire {
            self.call_service(true)?;
            self.state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .held = true;
        }
        Ok(())
    }
    /// Original lookup precedes the same token monitor; decrement and failure prefixes remain.
    pub fn release(&self) -> Result<()> {
        check_service()?;
        let _token = self.token_monitor.enter();
        self.release_locked()
    }
    fn release_locked(&self) -> Result<()> {
        let release = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !self.ref_counted.load(Ordering::Relaxed) {
                true
            } else {
                state.count = state.count.wrapping_sub(1);
                state.count == 0
            }
        };
        if release {
            self.call_service(false)?;
            self.state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .held = false;
        }
        // Re-read after any reentrant service/log call, exactly after the held assignment.
        let count = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .count;
        if count < 0 {
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &"UpdateLock under-locked".encode_utf16().collect::<Vec<_>>(),
            )));
        }
        Ok(())
    }
    fn call_service(&self, acquire: bool) -> Result<()> {
        let available = service()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some();
        if available {
            let current =
                cached_service().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let result = if acquire {
                current.acquire(self.token.as_ref(), self.tag.as_deref())
            } else {
                current.release(self.token.as_ref())
            };
            if let Err(original) = result {
                if !original.remote_exception {
                    return Err(original.failure);
                }
                // Catch only the declared RemoteException. Log.e is evaluated
                // before mHeld is assigned; any original logger failure escapes.
                let message = if acquire {
                    "Unable to contact service to acquire"
                } else {
                    "Unable to contact service to release"
                };
                crate::native_log_output::error_nullable(
                    crate::native_log_output::MAIN,
                    Some(&TAG.encode_utf16().collect::<Vec<_>>()),
                    Some(&message.encode_utf16().collect::<Vec<_>>()),
                )?;
            }
        }
        Ok(())
    }
    fn finalize_original(&self) -> Result<()> {
        let _token = self.token_monitor.enter();
        let held = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .held;
        if held {
            crate::native_log_wtf::wtf_message(
                crate::native_log_wtf::MAIN,
                TAG,
                "UpdateLock finalized while still held",
            )
            .map_err(|failure| failure.into_callback_failure())?;
            // Finalize does not call checkService, clear mHeld or alter mCount.
            let current =
                cached_service().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Err(original) = current.release(self.token.as_ref()) {
                if !original.remote_exception {
                    return Err(original.failure);
                }
                crate::native_log_output::error_nullable(
                    crate::native_log_output::MAIN,
                    Some(&TAG.encode_utf16().collect::<Vec<_>>()),
                    Some(
                        &"Unable to contact service to release"
                            .encode_utf16()
                            .collect::<Vec<_>>(),
                    ),
                )?;
            }
        }
        Ok(())
    }
}
impl Drop for UpdateLock {
    fn drop(&mut self) {
        if !self.is_held() {
            // Original unheld finalize has no logs/RPC. In particular, do not
            // clearCallingIdentity and irreversibly discard an incoming SID.
            drop(self.token.take());
            return;
        }
        // Held retirement follows the no-incoming-SID owner constraint above;
        // clear UID/PID for the original FinalizerDaemon's process context.
        let _context = FinalizerContext::enter();
        if let Err(original) = self.finalize_original() {
            if let Some(readout) = native_throwable_sdk::borrowed_readout(&original) {
                let _ = unsafe {
                    native_system::log_error_with_exception(
                        &"Uncaught exception thrown by finalizer"
                            .encode_utf16()
                            .collect::<Vec<_>>(),
                        readout,
                    )
                };
            } else {
                native_system::log_error_record(
                    &"Native UpdateLock finalizer failure has no original Throwable readout"
                        .encode_utf16()
                        .collect::<Vec<_>>(),
                );
            }
        }
        // The same process-identity scope covers the final native token release.
        drop(self.token.take());
    }
}
// Original FinalizerDaemon starts with BlockGuard's ordinary ThreadLocal LAX
// policy, and has no incoming Binder calling identity. These are scoped uses
// of those same original owners, not a new finalizer thread or persistent TLS.
// policy / acquired original thread-policy lease / temporary LAX / scope end;
// identity / existing thread-bound Binder guard / process UID/PID, NOT SID
// restoration / scope end; thread_work_source / existing Core TLS guard /
// temporary UID_NONE / scope end; native_work_source, binder_policy / original
// IPCThreadState scalar restoration tokens / same temporary clear / scope end.
use crate::native_os_primitives::ThreadPolicyScope;

struct FinalizerContext {
    identity: Option<native_binder_process::BinderCallingIdentity>,
    thread_work_source: Option<native_binder_process::BinderCallingWorkSource>,
    native_work_source: i64,
    binder_policy: i32,
    policy: Option<ThreadPolicyScope>,
}
impl FinalizerContext {
    fn enter() -> Self {
        let policy = ThreadPolicyScope::lax();
        let binder_policy = native_binder_process::thread_strict_mode_policy();
        native_binder_process::set_thread_strict_mode_policy(0);
        let native_work_source = native_binder_process::clear_native_calling_work_source();
        let thread_work_source = native_binder_process::BinderCallingWorkSource::set(
            native_binder_process::UNSET_WORK_SOURCE_UID,
        );
        Self {
            identity: Some(native_binder_process::BinderCallingIdentity::clear()),
            thread_work_source: Some(thread_work_source),
            native_work_source,
            binder_policy,
            policy: Some(policy),
        }
    }
}
impl Drop for FinalizerContext {
    fn drop(&mut self) {
        drop(self.policy.take());
        drop(self.thread_work_source.take());
        native_binder_process::restore_native_calling_work_source(self.native_work_source);
        native_binder_process::set_thread_strict_mode_policy(self.binder_policy);
        drop(self.identity.take());
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/PerformanceHintManager.java
//   Copyright (C) 2021 The Android Open Source Project
// frameworks/base/core/jni/android_os_PerformanceHintManager.cpp
//   Copyright (C) 2021 The Android Open Source Project

//! Complete android/os/PerformanceHintManager.java over its original libandroid ADPF owner.
//! The original C++ manager/session, Binder endpoints, token and sample caches stay there.
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use native_framework_service_manager::ServiceNotFoundException;
use native_handler_runtime::CallbackFailure;
use std::{cell::Cell, ffi::c_void, sync::Arc};
type Result<T> = std::result::Result<T, CallbackFailure>;
extern "C" {
    fn native_performance_hint_acquire() -> *mut c_void;
    fn native_performance_hint_rate(manager: *mut c_void) -> i64;
    fn native_performance_hint_create(
        manager: *mut c_void,
        tids: *const i32,
        count: usize,
        duration: i64,
    ) -> *mut c_void;
    fn native_performance_hint_update(session: *mut c_void, duration: i64);
    fn native_performance_hint_report(session: *mut c_void, duration: i64);
    fn native_performance_hint_close(session: *mut c_void);
    fn native_performance_hint_send(session: *mut c_void, hint: i32);
    fn native_performance_hint_set_threads(session: *mut c_void, tids: *const i32, count: usize);
    fn native_performance_hint_get_threads(
        session: *mut c_void,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const i32, usize) -> bool,
    ) -> bool;
}
/// Original create() catch boundary: only the first variant is ServiceNotFoundException.
#[derive(Debug)]
pub enum CreateError {
    /// Same original ServiceManager exception, not a failed lookup or a fake remote failure.
    NotFound(ServiceNotFoundException),
    /// The original exception constructor itself failed, e.g. with OutOfMemoryError.
    Constructor(CallbackFailure),
}
impl std::fmt::Display for CreateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound(e) => e.fmt(f),
            Self::Constructor(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for CreateError {}
/// Holding table: native / borrowed original NDK manager / one libandroid process singleton /
/// process lifetime; this Java-wrapper replacement does not delete or duplicate that manager.
/// The original manager's fields are immutable; libandroid owns its Binder proxies and token.
pub struct PerformanceHintManager {
    native: usize,
}
impl PerformanceHintManager {
    /// Original static create: native acquisition first, then the exact checked exception.
    pub fn create() -> std::result::Result<Arc<Self>, CreateError> {
        let native = unsafe { native_performance_hint_acquire() };
        if native.is_null() {
            return Err(
                match ServiceNotFoundException::try_new("performance_hint") {
                    Ok(original) => CreateError::NotFound(original),
                    Err(original) => CreateError::Constructor(original),
                },
            );
        }
        Ok(Arc::new(Self {
            native: native as usize,
        }))
    }
    /// Original null/positive validation order. A null native session is supported absence.
    pub fn create_hint_session(
        &self,
        tids: Option<&[i32]>,
        duration: i64,
    ) -> Result<Option<Box<Session>>> {
        let tids = tids.ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(&text("tids cannot be null")))
        })?;
        positive(duration, "the hint target duration should be positive.")?;
        let native = unsafe {
            native_performance_hint_create(
                self.native as *mut c_void,
                tids.as_ptr(),
                tids.len(),
                duration,
            )
        };
        if native.is_null() {
            Ok(None)
        } else {
            Ok(Some(unsafe { Session::from_raw_owned(native) }))
        }
    }
    /// Same NDK manager's preferred rate; no clock, service lookup or policy state is copied.
    pub fn get_preferred_update_rate_nanos(&self) -> i64 {
        unsafe { native_performance_hint_rate(self.native as *mut c_void) }
    }
}
fn text(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn positive(value: i64, message: &str) -> Result<()> {
    if value <= 0 {
        Err(native_throwable_sdk::illegal_argument_message(Some(&text(
            message,
        ))))
    } else {
        Ok(())
    }
}
/// Original Session object. Its Box is the unique native wrapper allocation, distinct from
/// the C++ peer's address. The Cell makes shared unsynchronized access !Sync; exclusive owned
/// transfer between threads remains possible, as permitted by the original caller-sync rule.
/// Holding table: native / unique owned original NDK session / actual ADPF session and Binder
/// state / explicit close or last real wrapper holder; no manager-wrapper back-edge.
///
/// The original class explicitly requires caller serialization. Its raw-long constructor and
/// calls after close can reach C++ invalid-pointer UB. They remain unsafe Native boundaries,
/// not safe methods hiding that UB or newly invented Java exceptions. Every unsafe call holds
/// this whole wrapper until return and excludes concurrent/reentrant use/close of its peer.
/// Java finalize ran on FinalizerDaemon; Native Drop closes on the last holder's thread.
/// Owners must explicitly close at their normal operation boundary, and must not leave final
/// Drop to an incoming Binder identity/policy context. There is no cleanup daemon or context
/// rewriting. Current Native producers are create_hint_session and the original test caller.
pub struct Session {
    native: Cell<usize>,
}
impl Session {
    /// Sudden increase in CPU workload.
    pub const CPU_LOAD_UP: i32 = 0;
    /// Decrease in CPU workload.
    pub const CPU_LOAD_DOWN: i32 = 1;
    /// Reset for a changed/unknown workload.
    pub const CPU_LOAD_RESET: i32 = 2;
    /// Resume the most recent workload.
    pub const CPU_LOAD_RESUME: i32 = 3;
    /// Original public hidden Session(long) constructor.
    /// # Safety
    /// Transfers unique ownership of a real original APerformanceHintSession, or zero. No
    /// other wrapper/raw owner may delete it. A nonzero peer stays valid until this close.
    pub unsafe fn from_raw_owned(native: *mut c_void) -> Box<Self> {
        Box::new(Self {
            native: Cell::new(native as usize),
        })
    }
    /// Original validation followed by the NDK call, whose integer result JNI ignored.
    /// # Safety
    /// If validation reaches Native, the peer is live/nonzero and all same-session calls/close
    /// are serialized until return. A failing validation itself does not access the peer.
    pub unsafe fn update_target_work_duration(&mut self, duration: i64) -> Result<()> {
        positive(duration, "the hint target duration should be positive.")?;
        native_performance_hint_update(self.native.get() as *mut c_void, duration);
        Ok(())
    }
    /// Original positive check, then the original batching/rate-limit owner.
    /// # Safety
    /// Same conditional live/nonzero and non-reentrant serialization contract as update.
    pub unsafe fn report_actual_work_duration(&mut self, duration: i64) -> Result<()> {
        positive(duration, "the actual duration should be positive.")?;
        native_performance_hint_report(self.native.get() as *mut c_void, duration);
        Ok(())
    }
    /// Original close: native deletion precedes zero publication; repeated close does nothing.
    /// # Safety
    /// No concurrent/reentrant call or close uses this same peer until return. The original
    /// session destructor performs its ordinary Binder close on this calling thread.
    pub unsafe fn close(&mut self) {
        let native = self.native.get();
        if native != 0 {
            native_performance_hint_close(native as *mut c_void);
            self.native.set(0);
        }
    }
    /// Original nonnegative check and reachabilityFence: this same whole &mut self stays live
    /// through the call. SOURCE-only Hint annotation adds no upper-bound validation here.
    /// # Safety
    /// If the hint passes validation, the peer is live/nonzero; the same-session serialization
    /// contract holds through return. A negative hint does not access the peer.
    pub unsafe fn send_hint(&mut self, hint: i32) -> Result<()> {
        if hint < 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&text(
                "the hint ID should be at least zero.",
            ))));
        }
        native_performance_hint_send(self.native.get() as *mut c_void, hint);
        Ok(())
    }
    /// Original closed check before tids.length; Native/NDK failures remain ignored by JNI.
    /// # Safety
    /// A nonzero peer is live and all same-session calls/close are serialized until return.
    pub unsafe fn set_threads(&mut self, tids: Option<&[i32]>) -> Result<()> {
        let native = self.native.get();
        if native == 0 {
            return Ok(());
        }
        let tids = tids.ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(&text(
                "Attempt to get length of null array",
            )))
        })?;
        if tids.is_empty() {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&text(
                "Thread id list can't be empty.",
            ))));
        }
        native_performance_hint_set_threads(native as *mut c_void, tids.as_ptr(), tids.len());
        Ok(())
    }
    /// Original test API's two real NDK/Binder reads, then its result-array allocation.
    /// A closed zero peer follows the original native zero-size result, not a fake session.
    /// # Safety
    /// A nonzero peer is live and serialized through both original reads and final return.
    pub unsafe fn get_thread_ids(&mut self) -> Result<Vec<i32>> {
        let mut result: Option<Result<Vec<i32>>> = None;
        let _ = native_performance_hint_get_threads(
            self.native.get() as *mut c_void,
            (&mut result as *mut Option<Result<Vec<i32>>>).cast(),
            receive_ids,
        );
        result.expect("original synchronous result-array allocation callback")
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        // The unique wrapper has no other live safe session view; unsafe raw peers obey the
        // constructor/call contract above. Do not synthesize a Java finalizer thread.
        unsafe {
            self.close();
        }
    }
}
// ABI-INTEROP: nativeGetThreadIds
unsafe extern "C" fn receive_ids(context: *mut c_void, data: *const i32, length: usize) -> bool {
    let mut values = Vec::new();
    let result = if length > i32::MAX as usize {
        Err(native_throwable_sdk::negative_array_size_message(Some(
            &text(&(length as i32).to_string()),
        )))
    } else if values.try_reserve_exact(length).is_err() {
        Err(native_throwable_sdk::out_of_memory_failure())
    } else {
        if length != 0 {
            values.extend_from_slice(std::slice::from_raw_parts(data, length));
        }
        Ok(values)
    };
    let accepted = result.is_ok();
    *context.cast::<Option<Result<Vec<i32>>>>() = Some(result);
    accepted
}

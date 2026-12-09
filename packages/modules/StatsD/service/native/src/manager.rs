// Copyright (C) 2019 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! StatsManagerService's consumed puller registration and statsd-ready cache replay.
//! StatsCompanion owns discovery, readiness and death; this owner never looks up statsd itself.
//! Complete Lifecycle publication/StatsCompanion and the Framework StatsManager client remain
//! required before this is a running service. No other StatsManager surface is claimed.
#![allow(missing_docs)]

mod companion;
mod host;
mod image;

use binder::unstable_api::{new_spibinder, AIBinder, AsNative};
use binder::{BinderFeatures, FromIBinder, Interface, Status, StatusCode, Strong};
use host::StatsHost;
use native_stats_manager_aidl::aidl::android::os::IStatsManagerService::{
    BnStatsManagerService, IStatsManagerService,
};
use native_stats_manager_local_abi::{Complete, StatsManagerServiceTable, StatusView, DESCRIPTOR};
use statsd_aidl::aidl::android::os::{IPullAtomCallback::IPullAtomCallback, IStatsd::IStatsd};
use std::{
    ffi::{c_char, c_void, CStr, CString},
    sync::{Arc, Mutex, MutexGuard, Weak},
};

fn log(priority: i32, message: &str) {
    // Original Log.e/w (not Slog or Log.printlns(Throwable)): one MAIN buffer record.
    let message = CString::new(message).unwrap_or_else(|_| CString::new("invalid log message").unwrap());
    unsafe { __android_log_write(priority, b"StatsManagerService\0".as_ptr().cast(), message.as_ptr()); }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PullerKey {
    uid: i32,
    atom: i32,
}
impl PullerKey {
    fn hash(self) -> i32 {
        // Objects.hash(uid, atom), used by the original ArrayMap iteration order. Replays can
        // stop at a RemoteException, so replacing this with randomized map iteration changes
        // the prefix sent to statsd. No Java boxing/array cache is reproduced.
        31_i32
            .wrapping_add(self.uid)
            .wrapping_mul(31)
            .wrapping_add(self.atom)
    }
}
struct PullerValue {
    cooldown_ms: i64,
    timeout_ms: i64,
    additive_fields: Vec<i32>,
    callback: Strong<dyn IPullAtomCallback>,
}
#[derive(Default)]
struct State {
    statsd: Option<Strong<dyn IStatsd>>,
    // Sorted signed hash; collision entries retain insertion order, as ArrayMap.put does.
    pullers: Vec<(PullerKey, Arc<PullerValue>)>,
}
struct Inner {
    host: StatsHost,
    state: Mutex<State>,
}

extern "C" {
    fn __android_log_write(priority: i32, tag: *const c_char, text: *const c_char) -> i32;
    fn AIBinder_incStrong(binder: *mut AIBinder);
    fn AStatus_getMessage(status: *const c_void) -> *const c_char;
}

unsafe fn complete_local(result: binder::Result<()>, complete: Complete, output: *mut c_void) {
    let error = result.as_ref().err();
    let message = error
        .map(|status| {
            let raw = AStatus_getMessage(status.as_native().cast());
            if raw.is_null() {
                &[][..]
            } else {
                CStr::from_ptr(raw).to_bytes()
            }
        })
        .unwrap_or(&[]);
    let status = StatusView {
        exception: error.map_or(binder::ExceptionCode::NONE, |value| value.exception_code()) as i32,
        transport: error.map_or(StatusCode::OK, |value| value.transaction_error()) as i32,
        service_specific: error.map_or(0, Status::service_specific_error),
        request_size: error
            .and_then(Status::transaction_request_size)
            .unwrap_or(-1),
        message: message.as_ptr(),
        message_length: message.len(),
        local_exception: error.and_then(Status::local_exception)
            .map_or(std::ptr::null(), |value| value),
    };
    complete(output, &status);
}

unsafe fn local_owner(context: *mut c_void) -> binder::Result<StatsManagerService> {
    (*context.cast::<Weak<Inner>>())
        .upgrade()
        .map(StatsManagerService)
        .ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))
}

unsafe fn clone_callback(raw: *mut c_void) -> binder::Result<Strong<dyn IPullAtomCallback>> {
    AIBinder_incStrong(raw.cast());
    let binder =
        new_spibinder(raw.cast()).ok_or_else(|| Status::from(StatusCode::UNEXPECTED_NULL))?;
    <dyn IPullAtomCallback>::try_from(binder).map_err(Status::from)
}

unsafe extern "C" fn local_register(
    context: *mut c_void,
    atom: i32,
    cooldown_ms: i64,
    timeout_ms: i64,
    additive: *const i32,
    count: usize,
    callback: *mut c_void,
    complete: Complete,
    output: *mut c_void,
) {
    let result = (|| -> binder::Result<()> {
        let owner = local_owner(context)?;
        let additive = if count == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(additive, count)
        };
        let callback = if callback.is_null() {
            None
        } else {
            Some(clone_callback(callback)?)
        };
        owner.registerPullAtomCallback(atom, cooldown_ms, timeout_ms, additive, callback.as_ref())
    })();
    complete_local(result, complete, output);
}

unsafe extern "C" fn local_unregister(
    context: *mut c_void,
    atom: i32,
    complete: Complete,
    output: *mut c_void,
) {
    complete_local(
        local_owner(context).and_then(|owner| owner.unregisterPullAtomCallback(atom)),
        complete,
        output,
    );
}

unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Weak<Inner>>()));
}

static LOCAL_TABLE: StatsManagerServiceTable = StatsManagerServiceTable {
    register_pull_atom_callback: local_register,
    unregister_pull_atom_callback: local_unregister,
};

#[derive(Clone)]
pub(crate) struct StatsManagerService(Arc<Inner>);
impl Interface for StatsManagerService {}

impl StatsManagerService {
    /// The returned Binder and lifecycle handle share one original service state. Publish this
    /// Binder once as "statsmanager" in StatsCompanion.Lifecycle, after its companion Binder.
    pub(crate) fn new(host: StatsHost) -> (Self, Strong<dyn IStatsManagerService>) {
        let owner = Self(Arc::new(Inner {
            host,
            state: Mutex::new(State::default()),
        }));
        let binder = BnStatsManagerService::new_binder(owner.clone(), BinderFeatures::default());
        let raw = binder.as_binder();
        let weak = Box::into_raw(Box::new(Arc::downgrade(&owner.0))).cast();
        let attached = unsafe {
            owner.0.host.attach_stats_manager_local_interface(
                &raw,
                DESCRIPTOR,
                weak,
                (&LOCAL_TABLE as *const StatsManagerServiceTable).cast(),
                release_local,
            )
        };
        assert!(
            attached,
            "canonical local StatsManagerService Binder attachment"
        );
        (owner, binder)
    }
    fn enforce_register_permission(&self) -> binder::Result<()> {
        self.0.host.enforce_calling_or_self_permission(
            "android.permission.REGISTER_STATS_PULL_ATOM",
            Some("Need REGISTER_STATS_PULL_ATOM permission."),
        )
    }
    fn statsd_nonblocking(&self) -> Option<Strong<dyn IStatsd>> {
        lock(&self.0.state).statsd.clone()
    }
    /// Called by the original StatsCompanion after alarm cleanup, BEFORE statsCompanionReady.
    /// This is not an alternate lookup or permission/readiness bypass for Framework clients.
    pub(crate) fn statsd_ready(&self, statsd: Option<Strong<dyn IStatsd>>) -> binder::Result<()> {
        let previous = {
            let previous = std::mem::replace(&mut lock(&self.0.state).statsd, statsd.clone());
            previous
        };
        drop(previous);
        let Some(statsd) = statsd else { return Ok(()); };
        let _identity = self.0.host.clear_calling_identity();
        // Snapshot under mLock, perform every IPC outside it. Original companion may replace
        // mStatsd meanwhile; this replay still uses the argument supplied to statsdReady.
        let pullers = {
            lock(&self.0.state).pullers.clone()
        };
        let replay = || -> binder::Result<()> {
            for (key, value) in pullers {
                statsd.registerPullAtomCallback(
                    key.uid,
                    key.atom,
                    value.cooldown_ms,
                    value.timeout_ms,
                    &value.additive_fields,
                    &value.callback,
                )?;
            }
            // Also called for an empty snapshot; never sent after a failed registration.
            statsd.allPullersFromBootRegistered()
        };
        match replay() {
            Err(error) if self.0.host.is_remote_aidl_exception(&error) => {
                log(6, "StatsManager failed to (re-)register data with statsd");
                Ok(())
            }
            result => result,
        }
        // The other original sayHiToStatsd maps have no admitted producer in this surface.
        // Their real registration/replay must be added together when those consumers arrive.
    }
    /// Original companion death handling only clears mStatsd. Registered pullers stay cached.
    pub(crate) fn statsd_not_ready(&self) {
        let previous = {
            lock(&self.0.state).statsd.take()
        };
        drop(previous);
    }
}

#[allow(non_snake_case)]
impl IStatsManagerService for StatsManagerService {
    fn registerPullAtomCallback(
        &self,
        atom: i32,
        cooldown_ms: i64,
        timeout_ms: i64,
        additive_fields: &[i32],
        callback: Option<&Strong<dyn IPullAtomCallback>>,
    ) -> binder::Result<()> {
        self.enforce_register_permission()?;
        let Some(callback) = callback else {
            log(5, &format!("Puller callback is null for atom {atom}"));
            return Ok(());
        };
        let uid = self.0.host.calling_uid();
        let key = PullerKey { uid, atom };
        let value = Arc::new(PullerValue {
            cooldown_ms,
            timeout_ms,
            additive_fields: additive_fields.to_vec(),
            callback: callback.clone(),
        });
        let replaced = {
            let mut state = lock(&self.0.state);
            if let Some((_, old)) = state
                .pullers
                .iter_mut()
                .find(|(candidate, _)| *candidate == key)
            {
                Some(std::mem::replace(old, value))
            } else {
                let index = state
                    .pullers
                    .partition_point(|(candidate, _)| candidate.hash() <= key.hash());
                state.pullers.insert(index, (key, value));
                None
            }
        };
        drop(replaced);
        // Cache mutation and lookup are separate original monitor intervals.
        let Some(statsd) = self.statsd_nonblocking() else { return Ok(()); };
        let _identity = self.0.host.clear_calling_identity();
        match statsd.registerPullAtomCallback(
            uid,
            atom,
            cooldown_ms,
            timeout_ms,
            additive_fields,
            callback,
        ) {
            Err(error) if self.0.host.is_remote_aidl_exception(&error) => {
                log(
                    6,
                    &format!("Failed to access statsd to register puller for atom {atom}"),
                );
                Ok(())
            }
            result => result,
        }
    }
    fn unregisterPullAtomCallback(&self, atom: i32) -> binder::Result<()> {
        self.enforce_register_permission()?;
        let uid = self.0.host.calling_uid();
        let key = PullerKey { uid, atom };
        let removed = {
            let mut state = lock(&self.0.state);
            state
                .pullers
                .iter()
                .position(|(candidate, _)| *candidate == key)
                .map(|index| state.pullers.remove(index))
        };
        drop(removed);
        let Some(statsd) = self.statsd_nonblocking() else { return Ok(()); };
        let _identity = self.0.host.clear_calling_identity();
        match statsd.unregisterPullAtomCallback(uid, atom) {
            Err(error) if self.0.host.is_remote_aidl_exception(&error) => {
                log(
                    6,
                    &format!("Failed to access statsd to unregister puller for atom {atom}"),
                );
                Ok(())
            }
            result => result,
        }
    }
}

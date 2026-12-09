// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! StatsManager.PullAtomCallbackInternal with consumed direct and queued executors.
//! Wrapper and delivery policy remain in the shared StatsManager image, not in APP copies.
use super::abi::{EventView, PullCallback, PullExecutor, PullWork, ScheduleOutcome, StatusRef};
use binder::{BinderFeatures, Interface, Status, Strong};
use native_binder_failure_sdk::is_remote_aidl_exception_status;
use crate::native_binder_process::BinderCallingIdentity;
use native_handler_runtime::{CallbackFailure, HandlerExecutor};
use super::result_types::{Completion, Failure, UncaughtFailure, Value};
use native_throwable_print_abi::{BorrowedException, LocalExceptionReadout};
use statsd_aidl::aidl::android::{os::{
    IPullAtomCallback::{BnPullAtomCallback, IPullAtomCallback},
    IPullAtomResultReceiver::IPullAtomResultReceiver,
}, util::StatsEventParcel::StatsEventParcel};
use native_stats_event::StatsEvent;
use std::{ffi::c_void, sync::Arc};

pub trait StatsPullAtomCallback: Send + Sync + 'static {
    fn on_pull_atom(&self, atom: i32, events: &mut Vec<StatsEvent>) -> binder::Result<i32>;
}

pub trait StatsPullExecutor: Send + Sync + 'static {
    fn execute(&self, work: PullAtomWork) -> ScheduleOutcome;
}

impl StatsPullExecutor for HandlerExecutor {
    fn execute(&self, work: PullAtomWork) -> ScheduleOutcome {
        match self.execute_fallible_original(move || {
            let completion = work.run();
            if completion.is_normal() { Ok(()) }
            else { Err(unsafe { CallbackFailure::from_uncaught(completion.clone_failure()) }) }
        }) {
            Ok(()) => ScheduleOutcome::Accepted,
            Err(error) => match error.uncaught() {
                Some(original) => ScheduleOutcome::Thrown(original),
                None => ScheduleOutcome::Thrown(error.into_future_completion().clone_failure()),
            },
        }
    }
}

enum Provider {
    Platform { callback: Arc<dyn StatsPullAtomCallback>, executor: Option<Arc<dyn StatsPullExecutor>> },
    Foreign(ForeignProvider),
}

struct ForeignProvider {
    callback: PullCallback,
    source: Option<native_application_abi::Reference>,
}
// The external SDK supplies Send+Sync callbacks and leases their original image/resources.
unsafe impl Send for ForeignProvider {}
unsafe impl Sync for ForeignProvider {}
impl Drop for ForeignProvider {
    fn drop(&mut self) {
        // This distinct source survives both callback releases through RETURN.
        let source = self.source.take();
        unsafe { (self.callback.release)(self.callback.context) };
        if let Some(release) = self.callback.executor.release {
            unsafe { release(self.callback.executor.context) };
        }
        drop(source);
    }
}
struct Callback { atom: i32, provider: Arc<Provider> }
impl Interface for Callback {}

unsafe extern "C" fn receive(context: *mut c_void, status: StatusRef,
    code: i32, events: *const EventView, count: usize) {
    let result = status.copy_result().map(|()| {
        let events = if count == 0 { &[] } else { std::slice::from_raw_parts(events, count) };
        let parcels = events.iter().map(|event| {
            let bytes = if event.length == 0 { &[] }
                else { std::slice::from_raw_parts(event.bytes, event.length) };
            StatsEventParcel { buffer: bytes.to_vec() }
        }).collect::<Vec<_>>();
        (code == 0, parcels)
    }); // No pullFinished for an exception thrown by the actual callback body.
    *context.cast::<Option<binder::Result<(bool, Vec<StatsEventParcel>)>>>() = Some(result);
}

fn unknown_oneway(error: &Status) -> bool {
    error.exception_code() == binder::ExceptionCode::TRANSACTION_FAILED
        && error.transaction_error() == binder::StatusCode::UNKNOWN_TRANSACTION
}
fn warn(message: &str) {
    crate::native_log_output::warning(0, "StatsManager", message);
}
fn deliver(registered_atom: i32, atom: i32, provider: &Provider,
    receiver: &Strong<dyn IPullAtomResultReceiver>) -> binder::Result<()> {
        let (success, parcels) = match provider {
            Provider::Platform { callback, .. } => {
                let mut events = Vec::new();
                let code = callback.on_pull_atom(atom, &mut events)?;
                let parcels = events.into_iter()
                    .map(|event| StatsEventParcel { buffer: event.into_bytes() })
                    .collect();
                (code == 0, parcels)
            }
            Provider::Foreign(provider) => {
                let mut result: Option<binder::Result<(bool, Vec<StatsEventParcel>)>> = None;
                unsafe { (provider.callback.invoke)(provider.callback.context, atom, receive,
                    (&mut result as *mut Option<binder::Result<(bool, Vec<StatsEventParcel>)>>).cast()); }
                result.expect("synchronous direct pull result")?
            }
        };
        match receiver.pullFinished(atom, success, &parcels) {
            Ok(()) => Ok(()),
            Err(error) if unknown_oneway(&error) => Ok(()),
            Err(error) if is_remote_aidl_exception_status(&error) => {
                warn(&format!("StatsPullResultReceiver failed for tag {registered_atom} due to TransactionTooLarge. Calling pullFinish with no data"));
                match receiver.pullFinished(atom, false, &[]) {
                    Ok(()) => Ok(()),
                    Err(error) if unknown_oneway(&error) => Ok(()),
                    Err(error) if is_remote_aidl_exception_status(&error) => {
                        warn(&format!("StatsPullResultReceiver failed for tag {registered_atom} with empty payload"));
                        Ok(())
                    }
                    Err(error) => Err(error),
                }
            }
            Err(error) => Err(error),
        }
}

struct Work {
    registered_atom: i32,
    atom: i32,
    provider: Arc<Provider>,
    receiver: Strong<dyn IPullAtomResultReceiver>,
}
unsafe extern "C" fn release_work(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Work>()));
}
fn completion_from_status(status: Status) -> Completion {
    if let Some(local) = status.local_exception().filter(|local| !local.readout().is_null()).cloned() {
        let (object, readout, retain, release) = local.into_raw_parts();
        let operations = unsafe { readout.cast::<LocalExceptionReadout>().as_ref().copied() };
        let borrowed = operations.map_or(BorrowedException::UNAVAILABLE,
            |operations| BorrowedException { context: object.cast(), operations });
        let operations = borrowed.operations;
        return unsafe { Completion::exceptional(UncaughtFailure {
            error: Failure { payload: object, destroy: Some(release),
                describe: operations.describe },
            thread_death: operations.thread_death,
            print_stack: operations.print_stack,
            readout: borrowed,
        }, retain) };
    }
    // No original Throwable readout was supplied. Keep the exact Binder status and any opaque
    // exception lease instead of fabricating a Java class or a successful FutureTask value.
    unsafe extern "C" fn retain(raw: *mut c_void) {
        Arc::increment_strong_count(raw.cast::<Status>());
    }
    unsafe extern "C" fn release(raw: *mut c_void) {
        drop(Arc::from_raw(raw.cast::<Status>()));
    }
    unsafe extern "C" fn describe(raw: *const c_void, output: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
        let message = (*raw.cast::<Status>()).to_string();
        emit(output, message.as_ptr(), message.len());
    }
    let payload = Arc::into_raw(Arc::new(status)).cast_mut().cast();
    unsafe { Completion::exceptional(UncaughtFailure {
        error: Failure { payload, destroy: Some(release), describe: Some(describe) },
        thread_death: false, print_stack: None, readout: BorrowedException::UNAVAILABLE,
    }, retain) }
}
impl Work {
    fn run(&self) -> Completion {
        match deliver(self.registered_atom, self.atom, &self.provider, &self.receiver) {
            Ok(()) => Completion::normal(Value::null()),
            Err(status) => completion_from_status(status),
        }
    }
}

pub struct PullAtomWork(Work);
impl PullAtomWork {
    pub fn run(self) -> Completion { self.0.run() }
}

unsafe extern "C" fn invoke_work(context: *mut c_void) -> Completion {
    (*context.cast::<Work>()).run()
}
impl IPullAtomCallback for Callback {
    fn onPullAtom(&self, atom: i32, receiver: &Strong<dyn IPullAtomResultReceiver>) -> binder::Result<()> {
        let _identity = BinderCallingIdentity::clear();
        let make_work = || Work {
            registered_atom: self.atom, atom,
            provider: Arc::clone(&self.provider), receiver: receiver.clone(),
        };
        let outcome = match self.provider.as_ref() {
            Provider::Platform { executor: Some(executor), .. } =>
                executor.execute(PullAtomWork(make_work())),
            Provider::Foreign(ForeignProvider {
                callback: PullCallback {
                    executor: PullExecutor { execute: Some(execute), context, .. }, ..
                }, ..
            }) => {
                let work = PullWork { context: Box::into_raw(Box::new(make_work())).cast(),
                    invoke: invoke_work, release: release_work };
                unsafe { execute(*context, work) }
            }
            // The direct executor retains cleared identity through delivery and retry.
            _ => return deliver(self.atom, atom, &self.provider, receiver),
        };
        // Queued executors consume the work on every outcome. Identity is restored
        // when this Binder method returns, before normal queued callback delivery.
        match outcome {
            ScheduleOutcome::Accepted => Ok(()),
            ScheduleOutcome::Rejected => Err(Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE,
                Some("StatsManager pull executor rejected task"))),
            ScheduleOutcome::Thrown(failure) => {
                // Executor.execute lies outside the Runnable's RemoteException catch. Carry
                // its original producer operations and lifetime; do not destroy the Throwable
                // here and manufacture a different exception class at the Binder boundary.
                Err(native_binder_failure_sdk::callback_failure_to_status(unsafe {
                    CallbackFailure::from_uncaught(failure)
                }))
            }
        }
    }
}

pub(super) fn new_platform(atom: i32, callback: Arc<dyn StatsPullAtomCallback>,
    executor: Option<Arc<dyn StatsPullExecutor>>) -> Strong<dyn IPullAtomCallback> {
    callback_binder(atom, Provider::Platform { callback, executor })
}

pub(super) fn new_foreign(atom: i32, mut callback: PullCallback) -> Strong<dyn IPullAtomCallback> {
    let source = unsafe { callback.source.as_ref().cloned() };
    callback.source = std::ptr::null();
    callback_binder(atom, Provider::Foreign(ForeignProvider { callback, source }))
}

fn callback_binder(atom: i32, provider: Provider) -> Strong<dyn IPullAtomCallback> {
    BnPullAtomCallback::new_binder(Callback { atom, provider: Arc::new(provider) },
        BinderFeatures::default())
}

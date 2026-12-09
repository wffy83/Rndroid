// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Stateless references to StatsManager's shared owner; Context supplies instance ownership.
//! DIRECT_EXECUTOR and AppHibernation's consumed queued executor keep their original policies.
#![allow(missing_docs)]
use native_future_task_abi as result_types;
use native_context_abi as context_types;
mod abi;
use abi::{Complete, EventView, MakeCallback, Outcome, PullCallback, PullExecutor,
    PullResult, PullWork, StatusRef};
pub use abi::ScheduleOutcome;
pub use native_future_task_abi::Completion;
pub use native_stats_event_sdk::StatsEvent;
use native_binder_failure_sdk::BinderFailure;
mod result;
pub use result::{CallFailure, Error, PullAtomMetadata, Result};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr::NonNull, sync::Arc};

extern "C" {
    fn native_stats_manager_create() -> *const c_void;
    fn native_stats_manager_retain(handle: *const c_void);
    fn native_stats_manager_release(handle: *const c_void);
    fn native_stats_manager_register(handle: *const c_void, atom: i32, cooldown: i64, timeout: i64,
        additive: *const i32, count: usize, make: MakeCallback, factory_context: *mut c_void,
        callback: Complete, context: *mut c_void);
    fn native_stats_manager_unregister(handle: *const c_void, atom: i32,
        callback: Complete, context: *mut c_void);
}
pub trait StatsPullAtomCallback: Send + Sync + 'static {
    fn on_pull_atom(&self, atom: i32, events: &mut Vec<StatsEvent>) -> binder::Result<i32>;
}
unsafe extern "C" fn release_pull(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<dyn StatsPullAtomCallback>>()));
}
unsafe extern "C" fn invoke_pull(context: *mut c_void, atom: i32, deliver: PullResult, output: *mut c_void) {
    let callback = &*context.cast::<Arc<dyn StatsPullAtomCallback>>();
    let mut events = Vec::new();
    let result = callback.on_pull_atom(atom, &mut events);
    let error = result.as_ref().err();
    let status = error.map_or(StatusRef::OK, StatusRef::borrow);
    let views: Vec<_> = if error.is_none() {
        events.iter().map(|event| EventView { bytes: event.bytes().as_ptr(), length: event.bytes().len() }).collect()
    } else { Vec::new() };
    // Keep the message and original exception lease alive until the shared owner copies them.
    deliver(output, status, result.as_ref().map_or(0, |code| *code), views.as_ptr(), views.len());
}
unsafe extern "C" fn make_pull(context: *mut c_void) -> PullCallback {
    let callback = (*context.cast::<Option<Arc<dyn StatsPullAtomCallback>>>()).take()
        .expect("single Framework callback construction");
    PullCallback { context: Box::into_raw(Box::new(callback)).cast(), invoke: invoke_pull,
        release: release_pull, executor: PullExecutor { context: std::ptr::null_mut(),
            execute: None, release: None },source:std::ptr::null() }
}

/// One original StatsManager pull Runnable, retained by its target executor until completion.
/// Dropping an unscheduled work releases its Binder receiver and callback references.
pub struct PullAtomWork(Option<PullWork>);
unsafe impl Send for PullAtomWork {}
impl PullAtomWork {
    /// Executes on the provider's original executor and returns a FutureTask completion.
    pub fn run(mut self) -> Completion {
        let work = self.0.take().expect("single StatsManager pull execution");
        let completion = unsafe { (work.invoke)(work.context) };
        unsafe { (work.release)(work.context); }
        completion
    }
}
impl Drop for PullAtomWork {
    fn drop(&mut self) {
        if let Some(work) = self.0.take() { unsafe { (work.release)(work.context); } }
    }
}

/// The exact queued `Executor.execute` edge supplied by a StatsManager consumer.
pub trait StatsPullExecutor: Send + Sync + 'static {
    /// Transfers one work reference whether accepted, rejected or thrown.
    fn execute(&self, work: PullAtomWork) -> ScheduleOutcome;
}

impl StatsPullExecutor for native_handler_runtime::HandlerExecutor {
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
unsafe extern "C" fn release_executor(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<dyn StatsPullExecutor>>()));
}
unsafe extern "C" fn execute_pull(context: *mut c_void, work: PullWork) -> ScheduleOutcome {
    (*context.cast::<Arc<dyn StatsPullExecutor>>()).execute(PullAtomWork(Some(work)))
}
struct QueuedFactory{
    callback:Option<(Arc<dyn StatsPullAtomCallback>,Arc<dyn StatsPullExecutor>)>,
    source:*const native_application_abi::Reference,
}
unsafe extern "C" fn make_queued_pull(context: *mut c_void) -> PullCallback {
    let factory=&mut *context.cast::<QueuedFactory>();
    let (callback, executor) = factory.callback.take().expect("single queued pull construction");
    PullCallback { context: Box::into_raw(Box::new(callback)).cast(), invoke: invoke_pull,
        release: release_pull, executor: PullExecutor {
            context: Box::into_raw(Box::new(executor)).cast(), execute: Some(execute_pull),
            release: Some(release_executor),
        },source:factory.source }
}
unsafe extern "C" fn receive(context: *mut c_void, outcome: *const Outcome) {
    let value = &*outcome;
    let original = (!value.original_failure.is_null()).then(|| unsafe {
        CallbackFailure::from_owned_handle(value.original_failure)
    });
    let result = match value.kind {
        0 => Ok(()),
        3 => Err(Error::Unregistration), // The original wrapper deliberately drops this cause.
        1 | 2 => {
            let bytes = if value.message_length == 0 { &[] }
                else { std::slice::from_raw_parts(value.message, value.message_length) };
            let cause = CallFailure { status: BinderFailure { exception_code: value.exception,
                transaction_error: value.transport, service_specific_error: value.service_specific,
                message: String::from_utf8_lossy(bytes).into_owned() },
                request_size: (value.request_size >= 0).then_some(value.request_size), original };
            Err(if value.kind == 2 { Error::Registration(cause) } else { Error::Call(cause) })
        }
        _ => unreachable!("invalid StatsManager owner result"),
    };
    *context.cast::<Option<Result<()>>>() = Some(result);
}

pub struct StatsManager(NonNull<c_void>);
// The opaque owner serializes all fields with the original single recursive sLock.
unsafe impl Send for StatsManager {}
unsafe impl Sync for StatsManager {}
impl StatsManager {
    /// Retains the actual Context-selected manager, preserving its original lock/field owner.
    pub fn from_reference(reference: &native_application_abi::Reference) -> Self {
        unsafe { native_stats_manager_retain(reference.as_ptr()); }
        Self(NonNull::new(reference.as_ptr().cast_mut()).expect("non-null original manager"))
    }
    /// One opaque reference to the same API object, not a client-local manager copy.
    pub fn reference(&self) -> native_application_abi::Reference {
        unsafe { native_stats_manager_retain(self.0.as_ptr()); }
        unsafe { native_application_abi::Reference::from_raw_parts( self.0.as_ptr(),
            native_stats_manager_retain, native_stats_manager_release ) }
    }
    /// Original new StatsManager(context) fields. Context retains the instance and outward
    /// views retain Context; this owner has no strong backreference creating a Native cycle.
    pub fn new() -> Self {
        Self(NonNull::new(unsafe { native_stats_manager_create() }.cast_mut())
            .expect("StatsManager allocation"))
    }
    /// Original setPullAtomCallback with ConcurrentUtils.DIRECT_EXECUTOR. Binder wrapper
    /// construction and execution policy belong to the shared owner; providers supply only data.
    pub fn set_pull_atom_callback_direct(&self, atom: i32, metadata: Option<&PullAtomMetadata>,
        callback: Arc<dyn StatsPullAtomCallback>) -> Result<()> {
        let defaults = PullAtomMetadata::default();
        let metadata = metadata.unwrap_or(&defaults);
        let additive = metadata.additive_fields.as_deref().unwrap_or(&[]);
        let mut callback = Some(callback);
        let mut result: Option<Result<()>> = None;
        unsafe { native_stats_manager_register(self.0.as_ptr(), atom, metadata.cooldown_ms,
            metadata.timeout_ms, additive.as_ptr(), additive.len(), make_pull,
            (&mut callback as *mut Option<Arc<dyn StatsPullAtomCallback>>).cast(), receive,
            (&mut result as *mut Option<Result<()>>).cast()); }
        result.expect("synchronous StatsManager registration result")
    }
    /// Original queued `setPullAtomCallback` shape. The owner clears Binder identity only
    /// around `executor.execute`; provider callback and resultReceiver delivery run on that
    /// executor. AppHibernation supplies its existing single-thread scheduled executor.
    pub fn set_pull_atom_callback_queued(&self, atom: i32, metadata: Option<&PullAtomMetadata>,
        executor: Arc<dyn StatsPullExecutor>, callback: Arc<dyn StatsPullAtomCallback>)
        -> Result<()> {
        self.set_pull_atom_callback_queued_internal(atom,metadata,executor,callback,None)
    }
    /// Same original API with the declaring APP's independent complete source.
    /// Provider retains it across queued pulls/clear/rejection and BOTH foreign
    /// release functions' RETURN, not merely until the APP fields start Drop.
    pub fn set_pull_atom_callback_queued_with_source(&self,atom:i32,metadata:Option<&PullAtomMetadata>,
        executor:Arc<dyn StatsPullExecutor>,callback:Arc<dyn StatsPullAtomCallback>,
        source:&native_application_abi::Reference)->Result<()>{
        self.set_pull_atom_callback_queued_internal(atom,metadata,executor,callback,Some(source))
    }
    fn set_pull_atom_callback_queued_internal(&self,atom:i32,metadata:Option<&PullAtomMetadata>,
        executor:Arc<dyn StatsPullExecutor>,callback:Arc<dyn StatsPullAtomCallback>,
        source:Option<&native_application_abi::Reference>)->Result<()>{
        let defaults = PullAtomMetadata::default();
        let metadata = metadata.unwrap_or(&defaults);
        let additive = metadata.additive_fields.as_deref().unwrap_or(&[]);
        let mut factory = QueuedFactory{callback:Some((callback,executor)),
            source:source.map_or(std::ptr::null(),|source|source as *const native_application_abi::Reference)};
        let mut result: Option<Result<()>> = None;
        unsafe { native_stats_manager_register(self.0.as_ptr(), atom, metadata.cooldown_ms,
            metadata.timeout_ms, additive.as_ptr(), additive.len(), make_queued_pull,
            (&mut factory as *mut QueuedFactory).cast(), receive,
            (&mut result as *mut Option<Result<()>>).cast()); }
        result.expect("synchronous queued StatsManager registration result")
    }
    /// Does not cancel an in-flight pull, reset the proxy or clear another instance's fields.
    pub fn clear_pull_atom_callback(&self, atom: i32) -> Result<()> {
        let mut result: Option<Result<()>> = None;
        unsafe { native_stats_manager_unregister(self.0.as_ptr(), atom, receive,
            (&mut result as *mut Option<Result<()>>).cast()); }
        result.expect("synchronous StatsManager unregister result")
    }
}
impl Default for StatsManager { fn default() -> Self { Self::new() } }
impl Clone for StatsManager {
    fn clone(&self) -> Self { unsafe { native_stats_manager_retain(self.0.as_ptr()); } Self(self.0) }
}
impl Drop for StatsManager {
    fn drop(&mut self) { unsafe { native_stats_manager_release(self.0.as_ptr()); } }
}

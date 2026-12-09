// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/infra/ServiceConnector.java
// Copyright (C) 2019 The Android Open Source Project

//! Native form of Android 14's process-shared `ServiceConnector` contract.
//!
//! The connector serializes requests on an injected owner Handler, binds through D03's real
//! component-service authority, tracks Binder death, and uses AndroidFuture's shared request
//! Handler and its own idle-timeout Handler on the process main Looper. It creates no Looper,
//! worker, Binder pool, or
//! service authority of its own.

use native_handler_runtime::Executor;
use native_handler_runtime::{
    CallbackFailure, Handler, HandlerExecutor, MessageOptions, ObjectToken, TypedEventDispatcher, TypedHandler,
};
use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::marker::PhantomData;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// `Context.BIND_AUTO_CREATE`, always added by `ServiceConnector.Impl`.
pub const BIND_AUTO_CREATE: u32 = 0x0000_0001;
/// Android 14 `ServiceConnector.Impl.DEFAULT_DISCONNECT_TIMEOUT_MS`.
pub const DEFAULT_DISCONNECT_TIMEOUT_MILLIS: u64 = 15_000;
/// Android 14 `ServiceConnector.Impl.DEFAULT_REQUEST_TIMEOUT_MS`.
pub const DEFAULT_REQUEST_TIMEOUT_MILLIS: u64 = 30_000;

static NEXT_JOB_ID: AtomicU64 = AtomicU64::new(1);

fn future_main_handler() -> Handler {
    crate::native_android_future::get_main_handler()
        .expect("AndroidFuture requires the process main Looper")
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Stable folded failures observable by a Native connector consumer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ServiceConnectorError {
    /// The injected owner or main Handler rejected a message while its Looper was exiting.
    HandlerExiting,
    /// D03 could not establish the requested service binding.
    BindingFailed(String),
    /// A request arrived after explicit or timeout-driven unbinding had begun.
    ServiceUnbinding,
    /// The AndroidFuture-equivalent request deadline expired.
    RequestTimedOut,
    /// Explicit unbind or caller cancellation removed the queued request.
    Cancelled,
    /// The connected service call threw, panicked, or reported a transport failure.
    JobFailed(String),
}

impl fmt::Display for ServiceConnectorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HandlerExiting => formatter.write_str("service connector Handler is exiting"),
            Self::BindingFailed(message) => write!(formatter, "failed to bind service: {message}"),
            Self::ServiceUnbinding => formatter.write_str("service is unbinding"),
            Self::RequestTimedOut => formatter.write_str("service request timed out"),
            Self::Cancelled => formatter.write_str("service request was cancelled"),
            Self::JobFailed(message) => write!(formatter, "service job failed: {message}"),
        }
    }
}

impl std::error::Error for ServiceConnectorError {}

/// Non-fatal lifecycle diagnostics corresponding to AOSP's connector logging paths.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ServiceConnectorDiagnostic {
    /// A request without a future failed and could only be logged.
    FireAndForgetJobFailed(String),
    /// The connected Binder rejected death-recipient registration.
    LinkToDeathFailed(String),
    /// Context/ActiveServices unbind or Binder death unlink failed.
    UnbindFailed(String),
    /// A consumer-selected completion executor rejected delivery.
    CallbackExecutorRejected(String),
    /// One of the injected Handler queues had already begun quitting.
    EventQueueRejected,
}

type FutureResult<R> = Result<R, ServiceConnectorError>;
type CompletionListener<R> = Box<dyn FnOnce(FutureResult<R>) + Send + 'static>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FutureTerminal {
    Completed,
    Failed,
    Cancelled,
    TimedOut,
}

struct FutureListener<R> {
    executor: Option<Arc<dyn Executor>>,
    callback: CompletionListener<R>,
}

enum FutureState<R> {
    Pending(Vec<FutureListener<R>>),
    Ready(FutureResult<R>),
}

trait TimeoutTarget: Send + Sync {
    fn on_timeout(&self);
}

enum TimeoutEvent {
    Fire(Arc<dyn TimeoutTarget>),
}

struct TimeoutDispatcher;

impl TypedEventDispatcher<TimeoutEvent> for TimeoutDispatcher {
    fn dispatch(&self, event: TimeoutEvent) {
        match event {
            TimeoutEvent::Fire(target) => target.on_timeout(),
        }
    }
}

struct FutureInner<R>
where
    R: Clone + Send + 'static,
{
    state: Mutex<FutureState<R>>,
    timeout_handler: TypedHandler<TimeoutEvent>,
    timeout_token: ObjectToken,
    terminal: Arc<dyn Fn(FutureTerminal) + Send + Sync>,
    cancel_queued: Arc<dyn Fn() -> bool + Send + Sync>,
    diagnostics: Arc<Mutex<Vec<ServiceConnectorDiagnostic>>>,
}

impl<R> FutureInner<R>
where
    R: Clone + Send + 'static,
{
    fn finish(&self, result: FutureResult<R>, terminal: FutureTerminal) -> bool {
        let listeners = {
            let mut state = lock_unpoisoned(&self.state);
            let FutureState::Pending(listeners) = &mut *state else {
                return false;
            };
            let listeners = std::mem::take(listeners);
            *state = FutureState::Ready(result.clone());
            listeners
        };
        let _ = self
            .timeout_handler
            .handler()
            .remove_callbacks_and_messages(Some(self.timeout_token));
        for listener in listeners {
            dispatch_listener(listener, result.clone(), &self.diagnostics);
        }
        (self.terminal)(terminal);
        true
    }

    fn is_pending(&self) -> bool {
        matches!(*lock_unpoisoned(&self.state), FutureState::Pending(_))
    }
}

impl<R> TimeoutTarget for FutureInner<R>
where
    R: Clone + Send + 'static,
{
    fn on_timeout(&self) {
        self.finish(
            Err(ServiceConnectorError::RequestTimedOut),
            FutureTerminal::TimedOut,
        );
    }
}

fn dispatch_listener<R>(
    listener: FutureListener<R>,
    result: FutureResult<R>,
    diagnostics: &Arc<Mutex<Vec<ServiceConnectorDiagnostic>>>,
) where
    R: Clone + Send + 'static,
{
    if let Some(executor) = listener.executor {
        if let Err(error) = executor.execute(Box::new(move || (listener.callback)(result))) {
            lock_unpoisoned(diagnostics).push(
                ServiceConnectorDiagnostic::CallbackExecutorRejected(error.to_string()),
            );
        }
    } else {
        (listener.callback)(result);
    }
}

/// Callback-oriented Native equivalent of the observable `AndroidFuture` used by the connector.
pub struct ServiceFuture<R>
where
    R: Clone + Send + 'static,
{
    inner: Arc<FutureInner<R>>,
}

impl<R> Clone for ServiceFuture<R>
where
    R: Clone + Send + 'static,
{
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<R> ServiceFuture<R>
where
    R: Clone + Send + 'static,
{
    /// Adds one completion listener. A listener added after completion runs immediately.
    pub fn when_complete(
        &self,
        executor: Option<Arc<dyn Executor>>,
        callback: impl FnOnce(FutureResult<R>) + Send + 'static,
    ) {
        let mut callback: Option<CompletionListener<R>> = Some(Box::new(callback));
        let ready = {
            let mut state = lock_unpoisoned(&self.inner.state);
            match &mut *state {
                FutureState::Pending(listeners) => {
                    listeners.push(FutureListener {
                        executor: executor.clone(),
                        callback: callback.take().expect("completion callback missing"),
                    });
                    None
                }
                FutureState::Ready(result) => Some(result.clone()),
            }
        };
        if let Some(result) = ready {
            dispatch_listener(
                FutureListener {
                    executor,
                    callback: callback.expect("ready completion callback missing"),
                },
                result,
                &self.inner.diagnostics,
            );
        }
    }

    /// Cancels a queued operation. Running work is not interrupted, matching AOSP.
    pub fn cancel(&self) -> bool {
        // CompletionAwareJob removes itself before CompletableFuture invokes listeners.
        let removed = (self.inner.cancel_queued)();
        let changed = self.inner.finish(
            Err(ServiceConnectorError::Cancelled),
            FutureTerminal::Cancelled,
        );
        let cancelled = matches!(&*lock_unpoisoned(&self.inner.state),
            FutureState::Ready(Err(ServiceConnectorError::Cancelled)));
        changed || cancelled || removed
    }

    /// Whether this future has reached any terminal state.
    pub fn is_done(&self) -> bool {
        !self.inner.is_pending()
    }
}

/// Completion handle passed to a flattened asynchronous connector job.
pub struct ServicePromise<R>
where
    R: Clone + Send + 'static,
{
    stage: Arc<AsyncStage<R>>,
}

impl<R> Clone for ServicePromise<R>
where
    R: Clone + Send + 'static,
{
    fn clone(&self) -> Self {
        Self {
            stage: self.stage.clone(),
        }
    }
}

impl<R> ServicePromise<R>
where
    R: Clone + Send + 'static,
{
    /// Completes the flattened asynchronous request successfully.
    pub fn complete(&self, result: R) -> bool {
        self.stage.complete(Ok(result))
    }

    /// Completes the flattened request with a remote/job failure.
    pub fn fail(&self, message: impl Into<String>) -> bool {
        self.stage.complete(Err(ServiceConnectorError::JobFailed(message.into())))
    }
}

// The job's returned CompletionStage is distinct from CompletionAwareJob/AndroidFuture.
// A synchronous or racing completion is forwarded only after mUnfinishedJobs.add(task).
enum AsyncStageState<R> {
    Pending,
    Ready(FutureResult<R>),
    Forwarding,
    Complete,
}

struct AsyncStage<R: Clone + Send + 'static> {
    future: ServiceFuture<R>,
    state: Mutex<AsyncStageState<R>>,
}

impl<R: Clone + Send + 'static> AsyncStage<R> {
    fn deliver(&self, result: FutureResult<R>) {
        let terminal = if result.is_ok() { FutureTerminal::Completed } else { FutureTerminal::Failed };
        self.future.inner.finish(result, terminal);
    }

    fn complete(&self, result: FutureResult<R>) -> bool {
        {
            let mut state = lock_unpoisoned(&self.state);
            match &*state {
                AsyncStageState::Pending => {
                    *state = AsyncStageState::Ready(result);
                    return true;
                }
                AsyncStageState::Forwarding => *state = AsyncStageState::Complete,
                _ => return false,
            }
        }
        self.deliver(result);
        true
    }

    fn forward(&self) {
        let result = {
            let mut state = lock_unpoisoned(&self.state);
            match std::mem::replace(&mut *state, AsyncStageState::Forwarding) {
                AsyncStageState::Ready(result) => {
                    *state = AsyncStageState::Complete;
                    Some(result)
                }
                AsyncStageState::Complete => { *state = AsyncStageState::Complete; None }
                _ => None,
            }
        };
        if let Some(result) = result { self.deliver(result); }
    }
}

/// One unlink handle returned after a successful Binder death registration.
pub trait BinderDeathRegistration: Send + 'static {
    /// Unlinks the exact death recipient previously registered for this connection.
    fn unlink(&mut self) -> Result<(), String>;
}

/// Binder death callback owned by the connector.
pub trait BinderDeathRecipient: Send + Sync + 'static {
    /// Called by the platform Binder driver after the connected endpoint dies.
    fn binder_died(&self);
}

/// Binder identity associated with a connected typed service interface.
pub trait ServiceBinder: Send + Sync + 'static {
    /// Registers connector-owned death observation; local Binder endpoints return `Ok(None)`.
    fn link_to_death(
        &self,
        recipient: Arc<dyn BinderDeathRecipient>,
    ) -> Result<Option<Box<dyn BinderDeathRegistration>>, String>;
}

/// Platform libbinder adapter used by D03 after a component publishes its service Binder.
#[cfg(target_os = "android")]
pub mod platform_binder {
    use super::{BinderDeathRecipient, BinderDeathRegistration, ServiceBinder};
    use binder::{DeathRecipient, IBinder, SpIBinder};
    use std::sync::Arc;

    /// One platform Binder endpoint without a second IPC runtime or death registry.
    pub struct PlatformServiceBinder {
        binder: SpIBinder,
    }

    impl PlatformServiceBinder {
        /// Wraps the exact Binder delivered by `IServiceConnection.connected`.
        pub fn new(binder: SpIBinder) -> Self {
            Self { binder }
        }
    }

    struct PlatformDeathRegistration {
        binder: SpIBinder,
        recipient: Option<DeathRecipient>,
    }

    impl BinderDeathRegistration for PlatformDeathRegistration {
        fn unlink(&mut self) -> Result<(), String> {
            let Some(mut recipient) = self.recipient.take() else {
                return Ok(());
            };
            self.binder
                .unlink_to_death(&mut recipient)
                .map_err(|error| format!("unlinkToDeath failed: {error:?}"))
        }
    }

    impl ServiceBinder for PlatformServiceBinder {
        fn link_to_death(
            &self,
            recipient: Arc<dyn BinderDeathRecipient>,
        ) -> Result<Option<Box<dyn BinderDeathRegistration>>, String> {
            if !self.binder.is_remote() {
                return Ok(None);
            }
            let mut binder = self.binder.clone();
            let mut platform_recipient = DeathRecipient::new(move || recipient.binder_died());
            binder
                .link_to_death(&mut platform_recipient)
                .map_err(|error| format!("linkToDeath failed: {error:?}"))?;
            Ok(Some(Box::new(PlatformDeathRegistration {
                binder,
                recipient: Some(platform_recipient),
            })))
        }
    }
}

/// Typed service plus the Binder whose death controls its connection lifetime.
pub struct ConnectedService<I: ?Sized> {
    /// Typed interface decoded from the published Binder.
    pub interface: Arc<I>,
    /// Binder endpoint controlling connection death and unlink behavior.
    pub binder: Arc<dyn ServiceBinder>,
}

impl<I: ?Sized> Clone for ConnectedService<I> {
    fn clone(&self) -> Self {
        Self {
            interface: Arc::clone(&self.interface),
            binder: Arc::clone(&self.binder),
        }
    }
}

/// ServiceConnection callbacks supplied to D03's component-service owner.
pub trait ServiceConnection<I: ?Sized>: Send + Sync + 'static {
    /// Delivers a newly published or republished service Binder.
    fn on_service_connected(&self, service: ConnectedService<I>);
    /// Reports a temporary process/service disconnect for which Context retains the binding.
    fn on_service_disconnected(&self);
    /// Reports permanent loss of the current binding instance.
    fn on_binding_died(&self);
}

/// Narrow Context/ActiveServices binding boundary implemented by D03.
pub trait ServiceBinding<I: ?Sized>: Send + Sync + 'static {
    /// Calls D03 `bindService`, using the supplied Handler executor for connection callbacks.
    fn bind(
        &self,
        binding_flags: u32,
        callback_executor: Arc<dyn Executor>,
        connection: Arc<dyn ServiceConnection<I>>,
    ) -> Result<bool, CallbackFailure>;

    /// Calls D03 `unbindService` for this connector's one ServiceConnection identity.
    fn unbind(&self) -> Result<(), ServiceUnbindError>;
}

/// Context.unbindService only catches IllegalArgumentException in ServiceConnector. Other
/// failures must escape the job through the shared Handler failure channel.
#[derive(Debug)]
pub enum ServiceUnbindError {
    /// The connection was not registered (or was already unbound).
    IllegalArgument(String),
    /// A transport or other runtime error which the original catch does not consume.
    Failed(CallbackFailure),
}

impl fmt::Display for ServiceUnbindError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IllegalArgument(message) => formatter.write_str(message),
            Self::Failed(error) => fmt::Display::fmt(error, formatter),
        }
    }
}

impl std::error::Error for ServiceUnbindError {}

/// AOSP lifecycle callbacks around queue processing and Binder death.
pub trait ServiceLifecycleCallbacks<I: ?Sized>: Send + Sync + 'static {
    /// Runs immediately after death linkage and before queued jobs.
    fn on_connected(&self, _service: Arc<I>) {}
    /// Runs immediately before normal explicit/idle unbinding, or on temporary disconnect.
    fn on_disconnected(&self, _service: Arc<I>) {}
    /// Runs for Binder or binding death without an additional disconnected callback.
    fn on_binder_died(&self) {}
}

/// Connector timeout policy. Non-positive Java values are represented by `None`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServiceConnectorConfig {
    /// Caller-selected Context binding flags; `BIND_AUTO_CREATE` is added automatically.
    pub binding_flags: u32,
    /// Idle interval before automatic unbind, or `None` for a permanent binding.
    pub disconnect_timeout_millis: Option<u64>,
    /// Per-request deadline including connection time, or `None` to disable it.
    pub request_timeout_millis: Option<u64>,
}

impl Default for ServiceConnectorConfig {
    fn default() -> Self {
        Self {
            binding_flags: 0,
            disconnect_timeout_millis: Some(DEFAULT_DISCONNECT_TIMEOUT_MILLIS),
            request_timeout_millis: Some(DEFAULT_REQUEST_TIMEOUT_MILLIS),
        }
    }
}

trait QueuedJob<I: ?Sized>: Send + Sync {
    fn id(&self) -> u64;
    fn execute(&self, service: Arc<I>) -> Option<ServiceConnectorDiagnostic>;
    fn fail(&self, error: ServiceConnectorError) -> Option<ServiceConnectorDiagnostic>;
    fn cancel(&self);
    fn register_async(&self, _register: &mut dyn FnMut()) {}
}

struct VoidJob<I: ?Sized, F>
where
    F: FnOnce(Arc<I>) -> Result<(), String> + Send + 'static,
{
    id: u64,
    body: Mutex<Option<F>>,
    interface: PhantomData<fn(Arc<I>)>,
}

impl<I: ?Sized, F> QueuedJob<I> for VoidJob<I, F>
where
    I: Send + Sync + 'static,
    F: FnOnce(Arc<I>) -> Result<(), String> + Send + 'static,
{
    fn id(&self) -> u64 {
        self.id
    }

    fn execute(&self, service: Arc<I>) -> Option<ServiceConnectorDiagnostic> {
        let Some(body) = lock_unpoisoned(&self.body).take() else {
            return None;
        };
        match catch_unwind(AssertUnwindSafe(|| body(service))) {
            Ok(Ok(())) => None,
            Ok(Err(message)) => Some(ServiceConnectorDiagnostic::FireAndForgetJobFailed(message)),
            Err(_) => Some(ServiceConnectorDiagnostic::FireAndForgetJobFailed(
                "service job panicked".to_owned(),
            )),
        }
    }

    fn fail(&self, error: ServiceConnectorError) -> Option<ServiceConnectorDiagnostic> {
        Some(ServiceConnectorDiagnostic::FireAndForgetJobFailed(
            error.to_string(),
        ))
    }

    fn cancel(&self) {
        lock_unpoisoned(&self.body).take();
    }

}

struct ResultJob<I: ?Sized, R, F>
where
    R: Clone + Send + 'static,
    F: FnOnce(Arc<I>) -> Result<R, String> + Send + 'static,
{
    id: u64,
    body: Mutex<Option<F>>,
    future: ServiceFuture<R>,
    interface: PhantomData<fn(Arc<I>)>,
}

impl<I: ?Sized, R, F> QueuedJob<I> for ResultJob<I, R, F>
where
    I: Send + Sync + 'static,
    R: Clone + Send + 'static,
    F: FnOnce(Arc<I>) -> Result<R, String> + Send + 'static,
{
    fn id(&self) -> u64 {
        self.id
    }

    fn execute(&self, service: Arc<I>) -> Option<ServiceConnectorDiagnostic> {
        let Some(body) = lock_unpoisoned(&self.body).take() else {
            return None;
        };
        match catch_unwind(AssertUnwindSafe(|| body(service))) {
            Ok(Ok(result)) => {
                self.future
                    .inner
                    .finish(Ok(result), FutureTerminal::Completed);
            }
            Ok(Err(message)) => {
                self.future.inner.finish(
                    Err(ServiceConnectorError::JobFailed(message)),
                    FutureTerminal::Failed,
                );
            }
            Err(_) => {
                self.future.inner.finish(
                    Err(ServiceConnectorError::JobFailed(
                        "service job panicked".to_owned(),
                    )),
                    FutureTerminal::Failed,
                );
            }
        }
        None
    }

    fn fail(&self, error: ServiceConnectorError) -> Option<ServiceConnectorDiagnostic> {
        self.future.inner.finish(Err(error), FutureTerminal::Failed);
        None
    }

    fn cancel(&self) {
        self.future.cancel();
    }

}

struct AsyncJob<I: ?Sized, R, F>
where
    R: Clone + Send + 'static,
    F: FnOnce(Arc<I>, ServicePromise<R>) -> Result<(), String> + Send + 'static,
{
    id: u64,
    body: Mutex<Option<F>>,
    future: ServiceFuture<R>,
    stage: Mutex<Option<Arc<AsyncStage<R>>>>,
    interface: PhantomData<fn(Arc<I>)>,
}

impl<I: ?Sized, R, F> QueuedJob<I> for AsyncJob<I, R, F>
where
    I: Send + Sync + 'static,
    R: Clone + Send + 'static,
    F: FnOnce(Arc<I>, ServicePromise<R>) -> Result<(), String> + Send + 'static,
{
    fn id(&self) -> u64 {
        self.id
    }

    fn execute(&self, service: Arc<I>) -> Option<ServiceConnectorDiagnostic> {
        let Some(body) = lock_unpoisoned(&self.body).take() else {
            return None;
        };
        let stage = Arc::new(AsyncStage {
            future: self.future.clone(),
            state: Mutex::new(AsyncStageState::Pending),
        });
        let promise = ServicePromise { stage: Arc::clone(&stage) };
        match catch_unwind(AssertUnwindSafe(|| body(service, promise))) {
            Ok(Ok(())) => *lock_unpoisoned(&self.stage) = Some(stage),
            Ok(Err(message)) => {
                self.future.inner.finish(
                    Err(ServiceConnectorError::JobFailed(message)),
                    FutureTerminal::Failed,
                );
            }
            Err(_) => {
                self.future.inner.finish(
                    Err(ServiceConnectorError::JobFailed(
                        "asynchronous service job panicked".to_owned(),
                    )),
                    FutureTerminal::Failed,
                );
            }
        }
        None
    }

    fn fail(&self, error: ServiceConnectorError) -> Option<ServiceConnectorDiagnostic> {
        self.future.inner.finish(Err(error), FutureTerminal::Failed);
        None
    }

    fn cancel(&self) {
        self.future.cancel();
    }

    fn register_async(&self, register: &mut dyn FnMut()) {
        let stage = lock_unpoisoned(&self.stage).take();
        if let Some(stage) = stage {
            register();
            stage.forward();
        }
    }
}

enum ConnectorEvent<I: ?Sized> {
    Enqueue(Arc<dyn QueuedJob<I>>),
    Unbind,
}

struct ConnectorState<I: ?Sized>
where
    I: Send + Sync + 'static,
{
    queue: VecDeque<Arc<dyn QueuedJob<I>>>,
    unfinished: HashSet<u64>,
    service: Option<ConnectedService<I>>,
    death_registration: Option<Box<dyn BinderDeathRegistration>>,
    binding: bool,
    unbinding: bool,
    connection_future: Option<ServiceFuture<Arc<I>>>,
}

impl<I: ?Sized> Default for ConnectorState<I>
where
    I: Send + Sync + 'static,
{
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            unfinished: HashSet::new(),
            service: None,
            death_registration: None,
            binding: false,
            unbinding: false,
            connection_future: None,
        }
    }
}

struct ConnectorInner<I: ?Sized>
where
    I: Send + Sync + 'static,
{
    binding_backend: Arc<dyn ServiceBinding<I>>,
    config: ServiceConnectorConfig,
    callback_executor: Arc<dyn Executor>,
    connection: Arc<dyn ServiceConnection<I>>,
    events: TypedHandler<ConnectorMessage<I>>,
    timeout_events: TypedHandler<TimeoutEvent>,
    auto_disconnect_token: ObjectToken,
    state: Mutex<ConnectorState<I>>,
    lifecycle_callbacks: Mutex<Option<Arc<dyn ServiceLifecycleCallbacks<I>>>>,
    diagnostics: Arc<Mutex<Vec<ServiceConnectorDiagnostic>>>,
}

// Handler's queued Runnable owns its ServiceConnector until dispatch or queue removal. Keep
// that edge in the message, not in the Handler's dispatcher (which the connector also owns).
struct ConnectorMessage<I: ?Sized>
where
    I: Send + Sync + 'static,
{
    owner: Arc<ConnectorInner<I>>,
    event: ConnectorEvent<I>,
}

struct ConnectorDispatcher;

impl<I: ?Sized> TypedEventDispatcher<ConnectorMessage<I>> for ConnectorDispatcher
where
    I: Send + Sync + 'static,
{
    fn dispatch(&self, message: ConnectorMessage<I>) {
        self.try_dispatch(message).expect("ServiceConnector requires fallible Handler dispatch");
    }

    fn try_dispatch(&self, message: ConnectorMessage<I>) -> Result<(), CallbackFailure> {
        message.owner.handle_event(message.event)
    }
}

struct ConnectorConnection<I: ?Sized>
where
    I: Send + Sync + 'static,
{
    inner: Weak<ConnectorInner<I>>,
}

impl<I: ?Sized> ServiceConnection<I> for ConnectorConnection<I>
where
    I: Send + Sync + 'static,
{
    fn on_service_connected(&self, service: ConnectedService<I>) {
        if let Some(inner) = self.inner.upgrade() {
            inner.connected_on_job_thread(service);
        }
    }

    fn on_service_disconnected(&self) {
        if let Some(inner) = self.inner.upgrade() {
            inner.disconnected_on_job_thread();
        }
    }

    fn on_binding_died(&self) {
        if let Some(inner) = self.inner.upgrade() {
            inner.binder_died();
        }
    }
}

struct ConnectorDeathRecipient<I: ?Sized>
where
    I: Send + Sync + 'static,
{
    inner: Weak<ConnectorInner<I>>,
}

impl<I: ?Sized> BinderDeathRecipient for ConnectorDeathRecipient<I>
where
    I: Send + Sync + 'static,
{
    fn binder_died(&self) {
        if let Some(inner) = self.inner.upgrade() {
            inner.binder_died();
        }
    }
}

struct AutoDisconnect<I: ?Sized>
where
    I: Send + Sync + 'static,
{
    inner: Arc<ConnectorInner<I>>,
}

impl<I: ?Sized> TimeoutTarget for AutoDisconnect<I>
where
    I: Send + Sync + 'static,
{
    fn on_timeout(&self) {
        self.inner.request_unbind();
    }
}

// CompletionAwareJob is an inner object of ServiceConnector. Its queued deadline retains both
// objects; FutureInner does not own this queued target, so cancel/removal releases the edge.
struct RequestTimeout<I: ?Sized, R>
where I: Send + Sync + 'static, R: Clone + Send + 'static {
    _owner: Arc<ConnectorInner<I>>,
    future: Arc<FutureInner<R>>,
}

impl<I: ?Sized, R> TimeoutTarget for RequestTimeout<I, R>
where I: Send + Sync + 'static, R: Clone + Send + 'static {
    fn on_timeout(&self) { self.future.on_timeout(); }
}

impl<I: ?Sized> ConnectorInner<I>
where
    I: Send + Sync + 'static,
{
    fn post_event(self: &Arc<Self>, event: ConnectorEvent<I>) -> bool {
        let accepted = self.events.send(ConnectorMessage {
            owner: Arc::clone(self), event,
        }, MessageOptions::default()).is_ok();
        if !accepted {
            lock_unpoisoned(&self.diagnostics).push(ServiceConnectorDiagnostic::EventQueueRejected);
        }
        accepted
    }

    fn cancel_auto_disconnect(&self) {
        let _ = self
            .timeout_events
            .handler()
            .remove_callbacks_and_messages(Some(self.auto_disconnect_token));
    }

    fn schedule_auto_disconnect(self: &Arc<Self>) {
        let Some(timeout) = self.config.disconnect_timeout_millis else {
            return;
        };
        {
            let state = lock_unpoisoned(&self.state);
            if !state.queue.is_empty() || !state.unfinished.is_empty() {
                return;
            }
        }
        let target: Arc<dyn TimeoutTarget> = Arc::new(AutoDisconnect {
            inner: Arc::clone(self),
        });
        let options = MessageOptions {
            object_token: Some(self.auto_disconnect_token),
            ..MessageOptions::default()
        };
        if self
            .timeout_events
            .send_delayed(TimeoutEvent::Fire(target), timeout, options)
            .is_err()
        {
            lock_unpoisoned(&self.diagnostics).push(ServiceConnectorDiagnostic::EventQueueRejected);
        }
    }

    fn handle_event(self: &Arc<Self>, event: ConnectorEvent<I>) -> Result<(), CallbackFailure> {
        match event {
            ConnectorEvent::Enqueue(job) => self.enqueue_on_job_thread(job),
            ConnectorEvent::Unbind => self.unbind_on_job_thread(),
        }
    }

    fn enqueue_on_job_thread(self: &Arc<Self>, job: Arc<dyn QueuedJob<I>>) -> Result<(), CallbackFailure> {
        self.cancel_auto_disconnect();
        let failure = {
            let mut state = lock_unpoisoned(&self.state);
            if state.unbinding {
                Some(ServiceConnectorError::ServiceUnbinding)
            } else {
                state.queue.push_back(Arc::clone(&job));
                None
            }
        };
        if let Some(error) = failure {
            self.record_optional(job.fail(error));
            return Ok(());
        }

        let (bound, binding) = {
            let state = lock_unpoisoned(&self.state);
            (state.service.is_some(), state.binding)
        };
        if bound {
            self.process_queue();
        } else if !binding {
            let result = self.binding_backend.bind(
                self.config.binding_flags | BIND_AUTO_CREATE,
                Arc::clone(&self.callback_executor),
                Arc::clone(&self.connection),
            );
            match result {
                Ok(true) => lock_unpoisoned(&self.state).binding = true,
                Ok(false) => self.record_optional(job.fail(ServiceConnectorError::BindingFailed(
                    "bindService returned false".to_owned(),
                ))),
                // Android exceptions escape through the Looper/observer failure path. Device
                // Rust uses panic=abort, so a panic would bypass that path at the C boundary.
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn process_queue(self: &Arc<Self>) {
        loop {
            let next = {
                let mut state = lock_unpoisoned(&self.state);
                state.queue.pop_front().map(|job| (job,
                    state.service.as_ref().map(|service| Arc::clone(&service.interface))))
            };
            let Some((job, service)) = next else {
                self.schedule_auto_disconnect();
                return;
            };
            // Original processQueue polls before checking the volatile service reference.
            let Some(service) = service else { return; };
            self.record_optional(job.execute(service));
            job.register_async(&mut || {
                lock_unpoisoned(&self.state).unfinished.insert(job.id());
            });
        }
    }

    fn connected_on_job_thread(self: &Arc<Self>, service: ConnectedService<I>) {
        if lock_unpoisoned(&self.state).unbinding {
            return;
        }
        let previous = {
            let mut state = lock_unpoisoned(&self.state);
            state.binding = false;
            state.service.replace(service.clone())
        };
        drop(previous);
        let recipient: Arc<dyn BinderDeathRecipient> = Arc::new(ConnectorDeathRecipient {
            inner: Arc::downgrade(self),
        });
        match service.binder.link_to_death(recipient) {
            Ok(registration) => {
                let previous = std::mem::replace(
                    &mut lock_unpoisoned(&self.state).death_registration, registration);
                drop(previous);
            }
            Err(message) => lock_unpoisoned(&self.diagnostics)
                .push(ServiceConnectorDiagnostic::LinkToDeathFailed(message)),
        }
        let callbacks = lock_unpoisoned(&self.lifecycle_callbacks).clone();
        if let Some(callbacks) = callbacks {
            callbacks.on_connected(Arc::clone(&service.interface));
        }
        self.process_queue();
    }

    fn disconnected_on_job_thread(&self) {
        let service = {
            let mut state = lock_unpoisoned(&self.state);
            state.binding = true;
            state.service.as_ref().map(|service| Arc::clone(&service.interface))
        };
        let callbacks = lock_unpoisoned(&self.lifecycle_callbacks).clone();
        if let Some(service) = service {
            if let Some(callbacks) = callbacks { callbacks.on_disconnected(service); }
            let previous = lock_unpoisoned(&self.state).service.take();
            drop(previous);
        }
    }

    // AOSP binderDied runs on the incoming Binder thread (or the binding callback Executor),
    // clears mService and invokes lifecycle callbacks there; only unbindJobThread is posted.
    fn binder_died(self: &Arc<Self>) {
        let retired = {
            let mut state = lock_unpoisoned(&self.state);
            (state.service.take(), state.death_registration.take())
        };
        drop(retired);
        self.request_unbind();
        let callbacks = lock_unpoisoned(&self.lifecycle_callbacks).clone();
        if let Some(callbacks) = callbacks {
            callbacks.on_binder_died();
        }
    }

    fn request_unbind(self: &Arc<Self>) {
        lock_unpoisoned(&self.state).unbinding = true;
        self.post_event(ConnectorEvent::Unbind);
    }

    fn unbind_on_job_thread(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.cancel_auto_disconnect();
        let (service, was_binding) = {
            let state = lock_unpoisoned(&self.state);
            (state.service.clone(), state.binding)
        };
        if service.is_some() || was_binding {
            match self.binding_backend.unbind() {
                Ok(()) => {},
                Err(ServiceUnbindError::IllegalArgument(message)) => {
                    lock_unpoisoned(&self.diagnostics)
                        .push(ServiceConnectorDiagnostic::UnbindFailed(message));
                },
                Err(ServiceUnbindError::Failed(error)) => return Err(error),
            }
        }
        if let Some(service) = service {
            let callbacks = lock_unpoisoned(&self.lifecycle_callbacks).clone();
            if let Some(callbacks) = callbacks {
                callbacks.on_disconnected(Arc::clone(&service.interface));
            }
            let mut death_registration = lock_unpoisoned(&self.state).death_registration.take();
            if let Some(registration) = &mut death_registration {
                if let Err(message) = registration.unlink() {
                    lock_unpoisoned(&self.diagnostics)
                        .push(ServiceConnectorDiagnostic::UnbindFailed(message));
                }
            }
            let previous = lock_unpoisoned(&self.state).service.take();
            drop(previous);
        }
        // mUnbinding remains set throughout Context unbind, the lifecycle callback and unlink.
        // Already-running asynchronous jobs remain in mUnfinishedJobs until their completion.
        let connection_future = {
            let mut state = lock_unpoisoned(&self.state);
            state.binding = false;
            state.unbinding = false;
            state.connection_future.take()
        };
        if let Some(future) = connection_future {
            future.cancel();
        }
        loop {
            let job = lock_unpoisoned(&self.state).queue.pop_front();
            let Some(job) = job else { break; };
            job.cancel();
        }
        Ok(())
    }

    fn record_optional(&self, diagnostic: Option<ServiceConnectorDiagnostic>) {
        if let Some(diagnostic) = diagnostic {
            lock_unpoisoned(&self.diagnostics).push(diagnostic);
        }
    }
}

/// Request serialization, binding, reconnect, Binder-death, and idle-unbind owner.
pub struct ServiceConnector<I: ?Sized>
where
    I: Send + Sync + 'static,
{
    inner: Arc<ConnectorInner<I>>,
}

impl<I: ?Sized> Clone for ServiceConnector<I>
where
    I: Send + Sync + 'static,
{
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<I: ?Sized> ServiceConnector<I>
where
    I: Send + Sync + 'static,
{
    /// Constructs on existing AOSP Handlers. `job_handler` is `getJobHandler()`; the connector
    /// creates a distinct Handler on `process_main_handler` for idle timeouts. Request deadlines
    /// use AndroidFuture's original process-shared Handler.
    pub fn new(
        binding_backend: Arc<dyn ServiceBinding<I>>,
        job_handler: &Handler,
        process_main_handler: &Handler,
        config: ServiceConnectorConfig,
    ) -> Self {
        let timeout_handler = process_main_handler.create_handler(false, false);
        let timeout_events = timeout_handler.typed(Arc::new(TimeoutDispatcher));
        let diagnostics = Arc::new(Mutex::new(Vec::new()));
        let events = job_handler.typed(Arc::new(ConnectorDispatcher));
        let inner = Arc::new_cyclic(|weak| ConnectorInner {
            binding_backend,
            config,
            callback_executor: Arc::new(HandlerExecutor::new(job_handler)),
            // ServiceConnector.Impl implements ServiceConnection itself: identity survives
            // failed binds and explicit unbind/rebind, with no strong self-reference cycle.
            connection: Arc::new(ConnectorConnection { inner: weak.clone() }),
            events,
            timeout_events,
            auto_disconnect_token: ObjectToken::new(),
            state: Mutex::new(ConnectorState::default()),
            lifecycle_callbacks: Mutex::new(None),
            diagnostics,
        });
        Self { inner }
    }

    /// Fire-and-forget request. The return value reports only Handler acceptance, like AOSP.
    pub fn run(&self, job: impl FnOnce(Arc<I>) -> Result<(), String> + Send + 'static) -> bool {
        self.inner.cancel_auto_disconnect();
        let queued: Arc<dyn QueuedJob<I>> = Arc::new(VoidJob {
            id: NEXT_JOB_ID.fetch_add(1, Ordering::Relaxed),
            body: Mutex::new(Some(job)),
            interface: PhantomData,
        });
        self.inner.post_event(ConnectorEvent::Enqueue(queued))
    }

    /// Queues a synchronous service call and tracks its result.
    pub fn post_for_result<R>(
        &self,
        job: impl FnOnce(Arc<I>) -> Result<R, String> + Send + 'static,
    ) -> ServiceFuture<R>
    where
        R: Clone + Send + 'static,
    {
        let id = NEXT_JOB_ID.fetch_add(1, Ordering::Relaxed);
        let future = self.new_future(id);
        let queued: Arc<dyn QueuedJob<I>> = Arc::new(ResultJob {
            id,
            body: Mutex::new(Some(job)),
            future: future.clone(),
            interface: PhantomData,
        });
        self.enqueue_future_job(queued, &future);
        future
    }

    /// Queues a callback-completed operation and flattens its completion into one future.
    pub fn post_async<R>(
        &self,
        job: impl FnOnce(Arc<I>, ServicePromise<R>) -> Result<(), String> + Send + 'static,
    ) -> ServiceFuture<R>
    where
        R: Clone + Send + 'static,
    {
        let id = NEXT_JOB_ID.fetch_add(1, Ordering::Relaxed);
        let future = self.new_future(id);
        let queued: Arc<dyn QueuedJob<I>> = Arc::new(AsyncJob {
            id,
            body: Mutex::new(Some(job)),
            future: future.clone(),
            stage: Mutex::new(None),
            interface: PhantomData,
        });
        self.enqueue_future_job(queued, &future);
        future
    }

    /// Requests a connection and caches that future until the next unbind.
    pub fn connect(&self) -> ServiceFuture<Arc<I>> {
        if let Some(cached) = lock_unpoisoned(&self.inner.state).connection_future.clone() {
            return cached;
        }
        let id = NEXT_JOB_ID.fetch_add(1, Ordering::Relaxed);
        let future = self.new_future(id);
        {
            let mut state = lock_unpoisoned(&self.inner.state);
            if let Some(cached) = state.connection_future.clone() {
                return cached;
            }
            state.connection_future = Some(future.clone());
        }
        let queued: Arc<dyn QueuedJob<I>> = Arc::new(ResultJob {
            id,
            body: Mutex::new(Some(Ok)),
            future: future.clone(),
            interface: PhantomData,
        });
        self.enqueue_future_job(queued, &future);
        future
    }

    /// Cancels queued work and unbinds as soon as the owner Handler reaches this event.
    pub fn unbind(&self) {
        self.inner.request_unbind();
    }

    /// Replaces the volatile lifecycle callback used by subsequent connection events.
    pub fn set_service_lifecycle_callbacks(
        &self,
        callbacks: Option<Arc<dyn ServiceLifecycleCallbacks<I>>>,
    ) {
        *lock_unpoisoned(&self.inner.lifecycle_callbacks) = callbacks;
    }

    /// Drains non-fatal failures that AOSP logs rather than returning to a tracked request.
    pub fn drain_diagnostics(&self) -> Vec<ServiceConnectorDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.inner.diagnostics))
    }

    fn enqueue_future_job<R>(&self, job: Arc<dyn QueuedJob<I>>, future: &ServiceFuture<R>)
    where
        R: Clone + Send + 'static,
    {
        self.inner.cancel_auto_disconnect();
        if !self.inner.post_event(ConnectorEvent::Enqueue(job)) {
            future.inner.finish(
                Err(ServiceConnectorError::HandlerExiting),
                FutureTerminal::Failed,
            );
        }
    }

    fn new_future<R>(&self, id: u64) -> ServiceFuture<R>
    where
        R: Clone + Send + 'static,
    {
        let weak = Arc::downgrade(&self.inner);
        let terminal: Arc<dyn Fn(FutureTerminal) + Send + Sync> = Arc::new(move |_terminal| {
            if let Some(inner) = weak.upgrade() {
                // CompletionAwareJob.onCompleted runs on the completing thread, after its
                // listeners. Only removal from mUnfinishedJobs triggers the idle-timeout check.
                let removed = lock_unpoisoned(&inner.state).unfinished.remove(&id);
                if removed { inner.schedule_auto_disconnect(); }
            }
        });
        let weak = Arc::downgrade(&self.inner);
        let cancel_queued = Arc::new(move || {
            let Some(inner) = weak.upgrade() else { return false; };
            let removed = {
                let mut state = lock_unpoisoned(&inner.state);
                state.queue.iter().position(|job| job.id() == id)
                    .and_then(|index| state.queue.remove(index))
            };
            let was_removed = removed.is_some();
            drop(removed);
            was_removed
        });
        let inner = Arc::new(FutureInner {
            state: Mutex::new(FutureState::Pending(Vec::new())),
            timeout_handler: future_main_handler().typed(Arc::new(TimeoutDispatcher)),
            timeout_token: ObjectToken::new(),
            terminal,
            cancel_queued,
            diagnostics: Arc::clone(&self.inner.diagnostics),
        });
        let future = ServiceFuture {
            inner: Arc::clone(&inner),
        };
        if let Some(timeout) = self.inner.config.request_timeout_millis {
            let target: Arc<dyn TimeoutTarget> = Arc::new(RequestTimeout {
                _owner: Arc::clone(&self.inner), future: inner,
            });
            let options = MessageOptions {
                object_token: Some(future.inner.timeout_token),
                ..MessageOptions::default()
            };
            if future
                .inner
                .timeout_handler
                .send_delayed(TimeoutEvent::Fire(target), timeout, options)
                .is_err()
            {
                future.inner.finish(
                    Err(ServiceConnectorError::HandlerExiting),
                    FutureTerminal::Failed,
                );
            }
        }
        future
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NotificationAssistantService's inherited listener wrapper. Binder callbacks resolve the
//! one-shot SBN Holder synchronously, then post to the original distinct main-Looper Handlers.

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_notification_listener_client::{NativeNotificationRankingUpdate, NotificationHolderClient, RankingValueError};
use binder::binder_impl::{
    Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode, FIRST_CALL_TRANSACTION,
};
use binder::{Interface, SpIBinder, Status, StatusCode};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use native_notification_channel_sdk::NotificationChannel;
use native_notification_value_aidl::aidl::android::app::nativenotification::{
    NativeAdjustmentValue::NativeAdjustmentValue,
    NativeNotificationChannelValue::NativeNotificationChannelValue,
    NativeNotificationStatsValue::NativeNotificationStatsValue,
    NativeRankingUpdate::NativeRankingUpdate,
};
use crate::native_status_bar_notification_sdk::StatusBarNotification;
use native_service_context_client::ServiceContext;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};

const DESCRIPTOR: &str = "android.app.nativenotification.INativeNotificationListener";
const MANAGER_DESCRIPTOR: &str = "android.app.nativenotification.INativeNotificationManager";
const APPLY_ENQUEUED_ADJUSTMENT: u32 = FIRST_CALL_TRANSACTION + 5;
const TAG: &str = "NotificationListenerService";
const MSG_ON_NOTIFICATION_POSTED: i32 = 1;
const MSG_ON_NOTIFICATION_REMOVED: i32 = 2;
const MSG_ON_LISTENER_CONNECTED: i32 = 3;
const MSG_ON_NOTIFICATION_RANKING_UPDATE: i32 = 4;
const MSG_ON_NOTIFICATION_CHANNEL_MODIFIED: i32 = 7;
const MSG_ON_NOTIFICATION_ENQUEUED: i32 = 1; // Assistant's separate MyHandler.
const LAST_TRANSACTION: u32 = FIRST_CALL_TRANSACTION + 5;

fn endpoint(code: u32) -> Option<Endpoint> {
    let (method_name, trace_name) = match code.checked_sub(FIRST_CALL_TRANSACTION)? {
        0 => (
            "onListenerConnected",
            "AIDL::native::INativeNotificationListener::onListenerConnected::server",
        ),
        1 => (
            "onNotificationPosted",
            "AIDL::native::INativeNotificationListener::onNotificationPosted::server",
        ),
        2 => (
            "onNotificationRemoved",
            "AIDL::native::INativeNotificationListener::onNotificationRemoved::server",
        ),
        3 => (
            "onNotificationRankingUpdate",
            "AIDL::native::INativeNotificationListener::onNotificationRankingUpdate::server",
        ),
        4 => (
            "onNotificationEnqueuedWithChannel",
            "AIDL::native::INativeNotificationListener::onNotificationEnqueuedWithChannel::server",
        ),
        5 => (
            "onNotificationChannelModification",
            "AIDL::native::INativeNotificationListener::onNotificationChannelModification::server",
        ),
        _ => return None,
    };
    Some(Endpoint {
        binder_class: "android.service.notification.NotificationAssistantService$NotificationAssistantServiceWrapper",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name),
    })
}

extern "C" fn before_header(
    code: u32,
    _: *const c_void,
    _: *mut c_void,
    flags: u32,
    _: *mut c_void,
) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |endpoint| {
        native_framework_binder_dispatch_client::preopen(endpoint, flags)
    })
}

/// The selected Assistant's real overrides. Inherited connected/disconnected/ranking hooks
/// may be no-op in that concrete APP; posted/removed/enqueued may not default to no-op.
pub trait ListenerServiceCallbacks: Send + Sync + 'static {
    /// Called by Listener MyHandler after connection state and ranking are set.
    fn on_listener_connected(&self) -> Result<(), CallbackFailure>;
    /// Called by Service.onDestroy after the Assistant's SmsHelper.destroy.
    fn on_listener_disconnected(&self) -> Result<(), CallbackFailure>;
    /// Assistant.onNotificationPosted on Listener MyHandler.
    fn on_notification_posted(
        &self,
        sbn: Arc<StatusBarNotification>,
        ranking: Option<Arc<NativeNotificationRankingUpdate>>,
    ) -> Result<(), CallbackFailure>;
    /// Assistant.onNotificationRemoved on Listener MyHandler.
    fn on_notification_removed(
        &self,
        sbn: Arc<StatusBarNotification>,
        ranking: Option<Arc<NativeNotificationRankingUpdate>>,
        stats: Option<NativeNotificationStatsValue>,
        reason: i32,
    ) -> Result<(), CallbackFailure>;
    /// Inherited ranking-only callback after the real mRankingMap assignment.
    fn on_notification_ranking_update(
        &self,
        ranking: Option<Arc<NativeNotificationRankingUpdate>>,
    ) -> Result<(), CallbackFailure>;
    /// Assistant.onNotificationEnqueued on its different main Handler.
    fn on_notification_enqueued(
        &self,
        sbn: Arc<StatusBarNotification>,
        channel: NotificationChannel,
        ranking: Option<Arc<NativeNotificationRankingUpdate>>,
    ) -> Result<(), CallbackFailure>;
    /// NotificationListenerService's original optional channel hook on Listener MyHandler.
    /// ExtServices Assistant inherits this empty implementation; an APP override may return
    /// its original failure, which escapes to the main Looper without a Throwable catch.
    fn on_notification_channel_modified(
        &self,
        _package: Option<String>,
        _user: Option<i32>,
        _channel: Option<NotificationChannel>,
        _modification: i32,
    ) -> Result<(), CallbackFailure> {
        Ok(())
    }
}

enum ListenerEvent {
    Connected,
    Posted(
        Arc<StatusBarNotification>,
        Option<Arc<NativeNotificationRankingUpdate>>,
    ),
    Removed(
        Arc<StatusBarNotification>,
        Option<Arc<NativeNotificationRankingUpdate>>,
        Option<NativeNotificationStatsValue>,
        i32,
    ),
    RankingUpdate(Option<Arc<NativeNotificationRankingUpdate>>),
    // The queued message owns this same decoded channel without cloning its mutable fields.
    // Indirection keeps all Listener messages compact; null stays null and never allocates.
    ChannelModified(
        Option<String>,
        Option<i32>,
        Option<Box<NotificationChannel>>,
        i32,
    ),
}
struct ListenerDispatch {
    connected: Arc<AtomicBool>,
    callbacks: Arc<dyn ListenerServiceCallbacks>,
}
impl TypedEventDispatcher<ListenerEvent> for ListenerDispatch {
    fn dispatch(&self, event: ListenerEvent) {
        self.try_dispatch(event)
            .expect("NotificationListenerService main Handler callback");
    }
    fn try_dispatch(&self, event: ListenerEvent) -> Result<(), CallbackFailure> {
        if !self.connected.load(Ordering::Acquire) {
            return Ok(());
        }
        match event {
            ListenerEvent::Connected => self.callbacks.on_listener_connected(),
            ListenerEvent::Posted(sbn, ranking) => {
                self.callbacks.on_notification_posted(sbn, ranking)
            }
            ListenerEvent::Removed(sbn, ranking, stats, reason) => self
                .callbacks
                .on_notification_removed(sbn, ranking, stats, reason),
            ListenerEvent::RankingUpdate(ranking) => {
                self.callbacks.on_notification_ranking_update(ranking)
            }
            ListenerEvent::ChannelModified(package, user, channel, modification) => {
                self.callbacks.on_notification_channel_modified(
                    package,
                    user,
                    channel.map(|channel| *channel),
                    modification,
                )
            }
        }
    }
}
enum AssistantEvent {
    Enqueued(
        Arc<StatusBarNotification>,
        NotificationChannel,
        Option<Arc<NativeNotificationRankingUpdate>>,
    ),
}
struct AssistantDispatch(Arc<dyn ListenerServiceCallbacks>);
impl TypedEventDispatcher<AssistantEvent> for AssistantDispatch {
    fn dispatch(&self, event: AssistantEvent) {
        self.try_dispatch(event)
            .expect("NotificationAssistantService main Handler callback");
    }
    fn try_dispatch(&self, event: AssistantEvent) -> Result<(), CallbackFailure> {
        match event {
            AssistantEvent::Enqueued(sbn, channel, ranking) => {
                self.0.on_notification_enqueued(sbn, channel, ranking)
            }
        }
    }
}

struct State {
    /// NotificationListenerService.mLock, distinct from NMS.mNotificationLock.
    ranking_map: Mutex<Option<Arc<NativeNotificationRankingUpdate>>>,
    is_connected: Arc<AtomicBool>,
    listener_handler: TypedHandler<ListenerEvent>,
    assistant_handler: Option<TypedHandler<AssistantEvent>>,
    /// The original Service base Context; read its same LoadedApk ApplicationInfo only
    /// at the posted-notification legacy compatibility checks, not during attach.
    context: ListenerContext,
    callbacks: Arc<dyn ListenerServiceCallbacks>,
    /// NotificationListenerService.mNoMan, not NotificationManager.sService. A failed/null
    /// lookup is not cached; every Service instance retains its own first nonnull proxy.
    no_man: Mutex<Option<SpIBinder>>,
    system_source: Option<native_application_abi::SourceBinding>,
}

enum ListenerContext {
    Service(ServiceContext),
    System(native_application_abi::Context),
}

impl ListenerContext {
    fn target_sdk(&self) -> Result<i32, CallbackFailure> {
        match self {
            Self::Service(context) => {
                let context = unsafe { &*context.reference.as_ptr()
                    .cast::<crate::native_context_impl::NativeApplicationContext>() };
                context.application_target_sdk().map_err(|message| CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Unsupported, message)))
            }
            Self::System(context) => native_context_sdk::Context::from_borrowed(context)
                .application_target_sdk().map_err(native_context_sdk::Error::into_callback_failure),
        }
    }
}

impl State {
    fn send_listener(&self, event: ListenerEvent, options: MessageOptions) -> binder::Result<()> {
        if let Some(source) = &self.system_source {
            let root = source.rooted().ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))?;
            enqueue_result(self.listener_handler.send_delayed_with_source(event, 0, options, &root))
        } else {
            enqueue_result(self.listener_handler.send(event, options))
        }
    }
    fn notification_interface(&self) -> Result<SpIBinder, CallbackFailure> {
        if let Some(service) = self
            .no_man
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
        {
            return Ok(service);
        }
        let service = native_framework_service_manager::get_service("notification")
            .map_err(CallbackFailure::new)?
            .ok_or_else(|| {
                native_binder_death::failure::status_to_callback_failure(Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER,
                    Some("NotificationListenerService.mNoMan is null"),
                ))
            })?;
        *self
            .no_man
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(service.clone());
        Ok(service)
    }
    fn decode_update(
        wire: &NativeRankingUpdate,
    ) -> binder::Result<Option<Arc<NativeNotificationRankingUpdate>>> {
        let update = NativeNotificationRankingUpdate::from_native_value(wire)
            .map_err(RankingValueError::into_binder_status)?;
        Ok(update.has_ranking_map().then(|| Arc::new(update)))
    }

    fn assign_update(
        &self,
        current: Option<Arc<NativeNotificationRankingUpdate>>,
    ) -> Option<Arc<NativeNotificationRankingUpdate>> {
        *self
            .ranking_map
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = current.clone();
        current
    }
}

fn enqueue_result(result: Result<(), HandlerError>) -> binder::Result<()> {
    match result {
        // Message.sendToTarget ignores the false result from a quitting MessageQueue.
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(HandlerError::CallbackFailed(failure)) => Err(
            native_binder_death::failure::callback_failure_to_status(failure),
        ),
        Err(HandlerError::NullTokenOnSharedHandler) => {
            Err(Status::from(StatusCode::INVALID_OPERATION))
        }
    }
}

struct RemoteLogLease(native_thread_abi::UncaughtFailure);
impl Drop for RemoteLogLease {
    fn drop(&mut self) { unsafe {
        self.0.error.destroy.expect("caught RemoteException release")(self.0.error.payload);
    } }
}
// The original Log completion and both output-failure leases remain in their Framework
// producer. An APP receives only the shared Runtime's owned failure handle.
struct LogFailure(native_throwable_print_abi::CallResult);
unsafe impl Send for LogFailure {}
unsafe impl Sync for LogFailure {}
impl LogFailure {
    fn readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        use native_throwable_print_abi::CallResult;
        let failure = match &self.0 {
            CallResult::Format(failure) => Some(failure),
            CallResult::Print(result) => Some(&result.primary.output.failure),
            _ => None,
        };
        failure.and_then(|failure| unsafe {
            failure.readout.cast::<native_throwable_print_abi::BorrowedException>().as_ref().copied()
        })
    }
}
impl std::fmt::Debug for LogFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("original Log.v Throwable print failure")
    }
}
impl std::fmt::Display for LogFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self, output)
    }
}
impl std::error::Error for LogFailure {}
impl Drop for LogFailure {
    fn drop(&mut self) {
        use native_throwable_print_abi::CallResult;
        let failures = match std::mem::replace(&mut self.0, CallResult::Complete) {
            CallResult::Format(failure) => [Some(failure), None],
            CallResult::Print(result) => [Some(result.primary.output.failure), Some(result.suppressed.output.failure)],
            _ => [None, None],
        };
        for failure in failures.into_iter().flatten() {
            if !failure.payload.is_null() { unsafe {
                failure.destroy.expect("original Log output failure release")(failure.payload);
            } }
        }
    }
}
// API: M:android.util.Log#v(String,String,Throwable)
unsafe extern "C" fn release_log_failure(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<LogFailure>()));
}
// API: M:android.util.Log#v(String,String,Throwable)
unsafe extern "C" fn describe_log_failure(context: *const c_void, output: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
    let original = (*context.cast::<LogFailure>()).readout().expect("original Log failure readout");
    original.operations.describe.expect("original Log failure describe")(original.context, output, emit);
}
// API: M:android.util.Log#v(String,String,Throwable)
unsafe extern "C" fn print_log_failure(context: *const c_void,
    output: *const native_throwable_print_abi::PrintStreamOrWriter) -> native_throwable_print_abi::CallResult {
    let original = (*context.cast::<LogFailure>()).readout().expect("original Log failure readout");
    original.operations.print_stack.expect("original Log failure print")(original.context, output)
}
fn log_failure(result: native_throwable_print_abi::CallResult) -> CallbackFailure {
    let failure = Box::new(LogFailure(result));
    match failure.readout().filter(|readout| !readout.context.is_null() && readout.operations.print_stack.is_some()) {
        Some(readout) => unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure { payload: Box::into_raw(failure).cast(),
                destroy: Some(release_log_failure), describe: readout.operations.describe.map(|_| describe_log_failure as _) },
            print_stack: readout.operations.print_stack.map(|_| print_log_failure as _),
            thread_death: readout.operations.thread_death, readout,
        }) },
        None => CallbackFailure::from_boxed(failure),
    }
}

/// One Service instance; onBind lazily creates and thereafter returns its same Binder wrapper.
pub struct NotificationListenerServiceEndpoint {
    state: Arc<State>,
    wrapper: Mutex<Option<SpIBinder>>,
}
impl NotificationListenerServiceEndpoint {
    /// The caller constructs two distinct synchronous Handlers on the same main Looper, Listener
    /// first and Assistant second. context is the original attached Service base Context.
    pub fn new(
        listener_handler: Handler,
        assistant_handler: Handler,
        context: ServiceContext,
        callbacks: Arc<dyn ListenerServiceCallbacks>,
    ) -> Self {
        let connected = Arc::new(AtomicBool::new(false));
        let listener = listener_handler.typed(Arc::new(ListenerDispatch {
            connected: connected.clone(),
            callbacks: callbacks.clone(),
        }));
        let assistant = assistant_handler.typed(Arc::new(AssistantDispatch(callbacks.clone())));
        Self {
            state: Arc::new(State {
                ranking_map: Mutex::new(None),
                is_connected: connected,
                listener_handler: listener,
                assistant_handler: Some(assistant),
                context: ListenerContext::Service(context),
                callbacks,
                no_man: Mutex::new(None),
                system_source: None,
            }),
            wrapper: Mutex::new(None),
        }
    }
    /// Constructor portion of registerAsSystemService: one listener Handler, and no AMS Service.
    pub(crate) fn new_system(
        main: Handler,
        context: native_application_abi::Context,
        source: native_application_abi::SourceBinding,
        callbacks: Arc<dyn ListenerServiceCallbacks>,
    ) -> Self {
        let connected = Arc::new(AtomicBool::new(false));
        let listener = main.typed(Arc::new(ListenerDispatch {
            connected: connected.clone(), callbacks: callbacks.clone(),
        }));
        Self {
            state: Arc::new(State {
                ranking_map: Mutex::new(None), is_connected: connected, listener_handler: listener,
                assistant_handler: None, context: ListenerContext::System(context),
                callbacks, no_man: Mutex::new(None), system_source: Some(source),
            }),
            wrapper: Mutex::new(None),
        }
    }

    pub(crate) fn manager(&self) -> Result<crate::native_notification_manager_client::NotificationInterface,
        CallbackFailure> {
        crate::native_notification_manager_client::as_interface(self.state.notification_interface()?)
            .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(Status::from(error)))
    }

    pub(crate) fn current_ranking(&self) -> Option<Arc<NativeNotificationRankingUpdate>> {
        self.state.ranking_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub(crate) fn retire_system_registration(&self) {
        self.state.is_connected.store(false, Ordering::Release);
    }
    /// Final NotificationAssistantService.onBind returns the same inherited wrapper.
    pub fn on_bind(&self) -> SpIBinder {
        let mut wrapper = self
            .wrapper
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        wrapper
            .get_or_insert_with(|| Binder::new(ListenerStub(self.state.clone())).as_binder())
            .clone()
    }
    /// Assistant.onDestroy invokes SmsHelper.destroy before this inherited callback.
    pub fn on_destroy(&self) -> Result<(), CallbackFailure> {
        self.state.callbacks.on_listener_disconnected()
    }
    /// Assistant.adjustNotification: an unbound Service logs and returns; otherwise its
    /// original issuer expression runs before this Service's lazily cached NMI lookup and
    /// synchronous applyEnqueuedAdjustmentFromAssistant call. Only RemoteException is
    /// rethrown-from-system-server. This never uses NotificationManager.sService.
    pub fn adjust_notification(
        &self,
        adjustment: impl FnOnce() -> Result<NativeAdjustmentValue, CallbackFailure>,
        issuer: impl FnOnce() -> Result<String, CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        let token = match self
            .wrapper
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
        {
            Some(token) => token,
            None => {
                crate::native_log_output::warning_record(
                    crate::native_log_output::MAIN,
                    TAG,
                    "Notification listener service not yet bound.",
                );
                return Ok(());
            }
        };
        let issuer = issuer()?;
        let mut adjustment = adjustment()?;
        adjustment.issuer = Some(issuer);
        let service = self.state.notification_interface()?;
        let descriptor: Vec<u16> = MANAGER_DESCRIPTOR.to_utf16_vec();
        let result = native_binder_death::proxy::transact_with_descriptor_typed(
            &service,
            &descriptor,
            APPLY_ENQUEUED_ADJUSTMENT,
            0,
            true,
            |mut parcel| {
                parcel.write(&token).map_err(Status::from)?;
                parcel.write(&adjustment).map_err(Status::from)
            },
        )
        .and_then(|reply| {
            if !reply.handled {
                return Err(Status::from(StatusCode::UNKNOWN_TRANSACTION));
            }
            let parcel = reply
                .parcel
                .ok_or_else(|| Status::from(StatusCode::FAILED_TRANSACTION))?;
            native_binder_death::proxy::read_native_aidl_exception(parcel.borrowed_ref())
        });
        match result {
            Ok(()) => Ok(()),
            Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
                // NAS.java327: Log.v prints this same caught RemoteException before rethrow.
                // A logging failure escapes instead; the caught exception remains leased
                // throughout printing and is never reconstructed from Status text.
                let original = native_binder_failure_sdk::uncaught_exception(&error)
                    .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported, "RemoteException original readout unavailable")))?;
                let original = RemoteLogLease(original);
                unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 2,
                    &"NotificationAssistants".to_utf16_vec(),
                    &"Unable to contact notification manager".to_utf16_vec(),
                    original.0.readout) }.map_err(log_failure)?;
                Err(native_binder_failure_sdk::status_to_callback_failure(
                    native_binder_death::remote_exception::rethrow_from_system_server(error)))
            }
            Err(error) => Err(native_binder_failure_sdk::status_to_callback_failure(error)),
        }
    }
    /// Original isConnected field after connected ingress.
    pub fn is_connected(&self) -> bool {
        self.state.is_connected.load(Ordering::Acquire)
    }
    /// Last actual RankingMap under NotificationListenerService.mLock.
    pub fn ranking_count(&self) -> Option<usize> {
        self.state
            .ranking_map
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .map(|ranking| ranking.ranking_count())
    }
}

struct ListenerStub(Arc<State>);
impl Interface for ListenerStub {}
impl Remotable for ListenerStub {
    fn get_descriptor() -> &'static str {
        DESCRIPTOR
    }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("INativeNotificationListener Binder class") }
    }
    fn on_transact(
        &self,
        code: TransactionCode,
        data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        let Some(endpoint) = endpoint(code) else {
            return Err(if code <= LAST_TRANSACTION { StatusCode::INVALID_OPERATION }
                else { StatusCode::UNKNOWN_TRANSACTION });
        };
        let mut dispatch = Transaction::enter(endpoint)?;
        let _source = match &self.0.system_source {
            Some(source) => Some(source.rooted().ok_or(StatusCode::DEAD_OBJECT)?),
            None => None,
        };
        let result = (|| {
            macro_rules! read {
                ($ty:ty) => {
                    match data.read::<$ty>() {
                        Ok(value) => value,
                        Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
                    }
                };
            }
            match code - FIRST_CALL_TRANSACTION {
                0 => {
                    let wire: NativeRankingUpdate = read!(NativeRankingUpdate);
                    let map = match State::decode_update(&wire) {
                        Ok(map) => map,
                        Err(error) => return dispatch.recover_service_failure(&error, reply),
                    };
                    self.0.assign_update(map);
                    self.0.is_connected.store(true, Ordering::Release);
                    if let Err(error) = self.0.send_listener(
                        ListenerEvent::Connected,
                        MessageOptions {
                            what: MSG_ON_LISTENER_CONNECTED,
                            ..MessageOptions::default()
                        },
                    ) {
                        return dispatch.recover_service_failure(&error, reply);
                    }
                }
                1 => {
                    let holder: SpIBinder = read!(SpIBinder);
                    let wire: NativeRankingUpdate = read!(NativeRankingUpdate);
                    // AIDL materializes all arguments before entering the Java wrapper. Decode
                    // the typed ranking value before the wrapper's synchronous Holder.get().
                    let map = match State::decode_update(&wire) {
                        Ok(map) => map,
                        Err(error) => return dispatch.recover_service_failure(&error, reply),
                    };
                    let Some(sbn) = take_holder(&holder, "onNotificationPosted", &mut dispatch, reply)?
                        else { return Ok(()); };
                    // Read the actual same-Service ApplicationInfo at the original posted
                    // callback position. No platform SDK fallback or PackageManager query.
                    let target_sdk = match self.0.context.target_sdk() {
                        Ok(value) => value,
                        Err(original) => {
                            let error = native_binder_failure_sdk::callback_failure_to_status(
                                original);
                            return dispatch.recover_service_failure(&error, reply);
                        }
                    };
                    // Pre-P legacy Icon/RemoteViews/People mutation remains explicit debt.
                    if target_sdk < 28 {
                        let error = Status::new_exception_str(
                            binder::ExceptionCode::UNSUPPORTED_OPERATION,
                            Some("legacy listener notification mutation is not paired"),
                        );
                        return dispatch.recover_service_failure(&error, reply);
                    }
                    let map = self.0.assign_update(map);
                    if let Err(error) = self.0.send_listener(
                        ListenerEvent::Posted(sbn, map),
                        MessageOptions {
                            what: MSG_ON_NOTIFICATION_POSTED,
                            ..MessageOptions::default()
                        },
                    ) {
                        return dispatch.recover_service_failure(&error, reply);
                    }
                }
                2 => {
                    let holder: SpIBinder = read!(SpIBinder);
                    let wire: NativeRankingUpdate = read!(NativeRankingUpdate);
                    let stats: Option<NativeNotificationStatsValue> =
                        read!(Option<NativeNotificationStatsValue>);
                    let reason: i32 = read!(i32);
                    let map = match State::decode_update(&wire) {
                        Ok(map) => map,
                        Err(error) => return dispatch.recover_service_failure(&error, reply),
                    };
                    let Some(sbn) = take_holder(&holder, "onNotificationRemoved", &mut dispatch, reply)?
                        else { return Ok(()); };
                    let map = self.0.assign_update(map);
                    if let Err(error) = self.0.send_listener(
                        ListenerEvent::Removed(sbn, map, stats, reason),
                        MessageOptions {
                            what: MSG_ON_NOTIFICATION_REMOVED,
                            ..MessageOptions::default()
                        },
                    ) {
                        return dispatch.recover_service_failure(&error, reply);
                    }
                }
                3 => {
                    let wire: NativeRankingUpdate = read!(NativeRankingUpdate);
                    let map = match State::decode_update(&wire) {
                        Ok(map) => map,
                        Err(error) => return dispatch.recover_service_failure(&error, reply),
                    };
                    let map = self.0.assign_update(map);
                    if let Err(error) = self.0.send_listener(
                        ListenerEvent::RankingUpdate(map),
                        MessageOptions {
                            what: MSG_ON_NOTIFICATION_RANKING_UPDATE,
                            ..MessageOptions::default()
                        },
                    ) {
                        return dispatch.recover_service_failure(&error, reply);
                    }
                }
                4 => {
                    let holder: SpIBinder = read!(SpIBinder);
                    let channel: NativeNotificationChannelValue =
                        read!(NativeNotificationChannelValue);
                    let wire: NativeRankingUpdate = read!(NativeRankingUpdate);
                    let Some(assistant_handler) = &self.0.assistant_handler else { return Ok(()) };
                    let channel = match NotificationChannel::from_native_value(&channel) {
                        Ok(channel) => channel,
                        Err(error) => {
                            return dispatch.recover_service_failure(&error, reply)
                        }
                    };
                    let map = match State::decode_update(&wire) {
                        Ok(map) => map,
                        Err(error) => return dispatch.recover_service_failure(&error, reply),
                    };
                    let Some(sbn) = take_holder(&holder, "onNotificationEnqueuedWithChannel", &mut dispatch, reply)?
                        else { return Ok(()); };
                    self.0.assign_update(map);
                    // Assistant wrapper calls getCurrentRanking only after applyUpdateLocked.
                    let current = self
                        .0
                        .ranking_map
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .clone();
                    if let Err(error) = enqueue_result(assistant_handler.send(
                        AssistantEvent::Enqueued(sbn, channel, current),
                        MessageOptions {
                            what: MSG_ON_NOTIFICATION_ENQUEUED,
                            ..MessageOptions::default()
                        },
                    )) {
                        return dispatch.recover_service_failure(&error, reply);
                    }
                }
                5 => {
                    let package: Option<String> = read!(Option<String>);
                    let has_user: bool = read!(bool);
                    let user_id: i32 = read!(i32);
                    let wire: Option<NativeNotificationChannelValue> =
                        read!(Option<NativeNotificationChannelValue>);
                    let modification: i32 = read!(i32);
                    let channel = match wire.as_ref().map(NotificationChannel::from_native_value).transpose() {
                        Ok(channel) => channel,
                        Err(error) => {
                            return dispatch.recover_service_failure(&error, reply);
                        }
                    };
                    // Original API-34 Java Stub enforces EOF for this argument-bearing method
                    // before entering NotificationListenerWrapper, including oneway calls.
                    let unread = data.get_data_size() - data.get_data_position();
                    if unread > 0 {
                        let error = Status::new_exception_str(
                            binder::ExceptionCode::BAD_PARCELABLE,
                            Some(format!("Parcel data not fully consumed, unread size: {unread}")),
                        );
                        return dispatch.recover_service_failure(&error, reply);
                    }
                    // The Binder wrapper does not read isConnected or clear calling identity.
                    // Its original SomeArgs references live until the Listener main Handler
                    // handles MSG7 and checks isConnected, independently of onDestroy.
                    if let Err(error) = self.0.send_listener(
                        ListenerEvent::ChannelModified(
                            package,
                            has_user.then_some(user_id),
                            channel.map(Box::new),
                            modification,
                        ),
                        MessageOptions {
                            what: MSG_ON_NOTIFICATION_CHANNEL_MODIFIED,
                            ..MessageOptions::default()
                        },
                    ) {
                        return dispatch.recover_service_failure(&error, reply);
                    }
                }
                _ => unreachable!(),
            }
            Ok(())
        })();
        dispatch.finish(data, reply);
        result
    }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::INVALID_OPERATION)
    }
}

fn take_holder(
    holder: &SpIBinder,
    method: &str,
    dispatch: &mut Transaction,
    reply: &mut BorrowedParcel<'_>,
) -> Result<Option<Arc<StatusBarNotification>>, StatusCode> {
    match NotificationHolderClient::new(holder.clone()).get() {
        Ok(Some(sbn)) => Ok(Some(Arc::new(sbn))),
        Ok(None) => {
            crate::native_log_output::warning_record(
                crate::native_log_output::MAIN,
                TAG,
                &format!("{method}: Error receiving StatusBarNotification"),
            );
            Ok(None)
        }
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
            crate::native_log_output::warning_record(
                crate::native_log_output::MAIN,
                TAG,
                &format!("{method}: Error receiving StatusBarNotification: {error}"),
            );
            Ok(None)
        }
        Err(error) => dispatch
            .recover_service_failure(&error, reply)
            .map(|_| None),
    }
}

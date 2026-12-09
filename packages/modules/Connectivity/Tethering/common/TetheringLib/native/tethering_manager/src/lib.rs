// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The reached TetheringManager client path: one Context-cached manager, the original
//! connector polling Thread/ordered oneway queue, and Netstats' event callback.
//! Tethering service authority remains in the network stack process.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::unstable_api::{new_spibinder, AIBinder};
mod abi;
mod sdk;
use binder::SpIBinder;
use native_application_abi::{ErrorReceiver, Reference, SharedReference};
use native_binder_failure_sdk as binder_sdk;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_thread_client::{Failure, Run, Thread, UncaughtFailure};
use native_throwable_print_abi::{
    BorrowedException, CallResult, FormatCode, PrintStreamOrWriter,
};
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, Weak};

const CONNECTOR_DESCRIPTOR: &str = "android.net.ITetheringConnector";
const REGISTER: u32 = 7;
const UNREGISTER: u32 = 8;
const FLAG_ONEWAY: u32 = 1;
const POLL_MILLIS: i64 = 200;
const INTERNAL_CALLBACK_CLASS: &str = "android.net.TetheringManager$TetheringCallbackInternal";
const PUBLIC_CALLBACK_CLASS: &str = "android.net.TetheringManager$4";

#[repr(C)]
struct CallbackBridge {
    context: *mut c_void,
    invoke: unsafe extern "C" fn(*mut c_void, i32, bool, i32, i32, bool) -> *mut c_void,
    decode_failure: unsafe extern "C" fn(*mut c_void, u8, i32, *const u16, usize) -> *mut c_void,
    release_failure: unsafe extern "C" fn(*mut c_void),
    report_failure: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool,
    release: unsafe extern "C" fn(*mut c_void),
    class_name: *const u8,
    class_name_length: usize,
}

extern "C" {
    fn native_tethering_event_callback_create(callbacks: CallbackBridge) -> *mut AIBinder;
    fn native_framework_binder_dispatch_platform_report_exception(
        session: *mut c_void,
        original: *const c_void,
        remote_exception: bool,
    ) -> bool;
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// `Network.CREATOR` in API 34 reads precisely one netId; its private DNS bit is not parceled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Network {
    /// Network's identity as written by API-34 Network.writeToParcel.
    pub net_id: i32,
}

/// One actual public TetheringEventCallback object. The retained Arc reference, not an
/// external numeric key or function address, is the registration identity for this path.
pub struct UpstreamCallback {
    on_upstream: Arc<dyn Fn(Option<Network>) -> Result<(), CallbackFailure> + Send + Sync>,
    api_identity: Option<SharedReference>,
}
impl UpstreamCallback {
    /// Construct the one service-owned callback object retained through register/unregister.
    pub fn new<F>(on_upstream: F) -> Self
    where
        F: Fn(Option<Network>) -> Result<(), CallbackFailure> + Send + Sync + 'static,
    {
        Self {
            on_upstream: Arc::new(on_upstream),
            api_identity: None,
        }
    }
}

/// Original Executor Runnable; failures propagate on its executor thread.
pub type UpstreamTask = Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>;
/// Original public Executor.execute. The NetworkStats caller uses Handler.post and ignores
/// only its false (closed-queue) result, unlike HandlerExecutor's rejection policy.
pub type UpstreamExecutor = Arc<dyn Fn(UpstreamTask) -> Result<(), CallbackFailure> + Send + Sync>;

/// The public callback method's original escaping failure and typed catch membership.
/// `is_illegal_state` selects only the actual IllegalStateException source, including the
/// getConnector checked-RemoteException wrapper; no Display-text classification is used.
pub struct TetheringCallbackError {
    failure: CallbackFailure,
    illegal_state: bool,
}
impl TetheringCallbackError {
    fn from_failure(failure: CallbackFailure) -> Self {
        let illegal_state = failure_class_is(&failure, "java.lang.IllegalStateException");
        Self {
            failure,
            illegal_state,
        }
    }
    /// Original shutdown catch membership, not inferred from error text.
    pub fn is_illegal_state(&self) -> bool {
        self.illegal_state
    }
    /// Transfer the unchanged original failure beyond the catch site.
    pub fn into_callback_failure(self) -> CallbackFailure {
        self.failure
    }
}
impl std::fmt::Display for TetheringCallbackError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.failure, output)
    }
}
impl std::fmt::Debug for TetheringCallbackError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&self.failure, output)
    }
}
impl std::error::Error for TetheringCallbackError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.failure)
    }
}

fn failure_class_is(failure: &CallbackFailure, class: &str) -> bool {
    let Some(original) = failure.uncaught() else { return false; };
    let same = unsafe { original.readout.root() }
        .and_then(|root| {
            unsafe { root.description.as_ref() }
                .and_then(|value| value.class_name())
                .map(|name| name == class)
        })
        .unwrap_or(false);
    unsafe {
        original.error.destroy.expect("original failure lease")(original.error.payload);
    }
    same
}

enum RemoteCallback {
    Internal(Weak<TetheringManager>),
    Public {
        executor: UpstreamExecutor,
        callback: Arc<UpstreamCallback>,
    },
}

impl RemoteCallback {
    fn invoke(
        &self,
        event: i32,
        network: Option<Network>,
        error_code: i32,
        payload_present: bool,
    ) -> Result<(), CallbackFailure> {
        match self {
            Self::Internal(manager) => {
                // The constructor's separate internal callback opens its started latch
                // and remembers stop errors. NetworkStats never calls waitForStarted, so
                // configuration/state objects have no reached internal reader here.
                if let Some(manager) = manager.upgrade() {
                    match event {
                        1 => {
                            if !payload_present {
                                return Err(null_started_parcel());
                            }
                            manager.internal_started.store(true, Ordering::Release);
                        }
                        2 => {
                            manager.internal_error.store(error_code, Ordering::Release);
                            manager.internal_started.store(true, Ordering::Release);
                        }
                        _ => {}
                    }
                }
                Ok(())
            }
            Self::Public { executor, callback } => match event {
                1 if !payload_present => executor(Box::new(|| Err(null_started_parcel()))),
                1 | 3 => {
                    let callback = Arc::clone(callback);
                    executor(Box::new(move || (callback.on_upstream)(network)))
                }
                2 => executor(Box::new(move || {
                    match error_code {
                    14 => Err(security_failure("No android.permission.TETHER_PRIVILEGED or android.permission.WRITE_SETTINGS permission")),
                    15 => Err(security_failure("No android.permission.ACCESS_NETWORK_STATE permission")),
                    _ => Ok(()),
                }
                })),
                // This reached service callback overrides only onUpstreamChanged.
                // The original anonymous ITetheringEventCallback still executes its
                // inherited no-op methods on the supplied Executor for each event.
                4..=8 => executor(Box::new(|| Ok(()))),
                _ => Ok(()),
            },
        }
    }
}

unsafe extern "C" fn callback_release(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<RemoteCallback>()));
}
unsafe extern "C" fn callback_invoke(
    context: *mut c_void,
    event: i32,
    present: bool,
    net_id: i32,
    error_code: i32,
    payload_present: bool,
) -> *mut c_void {
    let callback = &*context.cast::<RemoteCallback>();
    match callback.invoke(
        event,
        present.then_some(Network { net_id }),
        error_code,
        payload_present,
    ) {
        Ok(()) => std::ptr::null_mut(),
        Err(failure) => failure.into_owned_handle(),
    }
}
unsafe extern "C" fn callback_report_failure(session: *mut c_void, handle: *mut c_void) -> bool {
    let failure = CallbackFailure::from_owned_handle(handle);
    let status = binder_sdk::callback_failure_to_status(failure);
    let original = status
        .local_exception()
        .map_or(std::ptr::null(), |value| value as *const _ as *const c_void);
    native_framework_binder_dispatch_platform_report_exception(session, original, false)
}
unsafe extern "C" fn callback_decode_failure(
    _: *mut c_void,
    origin: u8,
    status: i32,
    message: *const u16,
    length: usize,
) -> *mut c_void {
    if origin == 4 {
        return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
    }
    // TetheringInterface(Parcel)'s Objects.requireNonNull has no detail message.
    if origin == 5 {
        return native_throwable_sdk::null_pointer_failure().into_owned_handle();
    }
    if origin == 2 && !message.is_null() {
        return native_framework_exception_sdk::bad_parcelable_message(Some(std::slice::from_raw_parts(message, length)))
            .into_owned_handle();
    }
    // Dynamic Parcelable creators/casts and LinkAddress validation are not supplied by
    // this finite SDK seam. Keep an explicit diagnostic failure, not a fabricated Java
    // BadParcelableException reconstructed from a Native status or a successful no-op.
    CallbackFailure::new(DecoderUnsupported(status)).into_owned_handle()
}
// API: C:android.os.BadParcelableException#<init>(String)
unsafe extern "C" fn callback_release_failure(handle: *mut c_void) {
    drop(CallbackFailure::from_owned_handle(handle));
}
fn callback_binder(callback: RemoteCallback) -> SpIBinder {
    let class_name = match &callback {
        RemoteCallback::Internal(_) => INTERNAL_CALLBACK_CLASS,
        RemoteCallback::Public { .. } => PUBLIC_CALLBACK_CLASS,
    };
    let context = Arc::into_raw(Arc::new(callback)).cast_mut().cast();
    let raw = unsafe {
        native_tethering_event_callback_create(CallbackBridge {
            context,
            invoke: callback_invoke,
            decode_failure: callback_decode_failure,
            release_failure: callback_release_failure,
            report_failure: callback_report_failure,
            release: callback_release,
            class_name: class_name.as_ptr(),
            class_name_length: class_name.len(),
        })
    };
    unsafe { new_spibinder(raw) }.expect("Tethering event callback Binder allocation")
}

enum Request {
    Register {
        callback: SpIBinder,
        package: String,
    },
    Unregister {
        callback: SpIBinder,
        package: String,
    },
}
impl Request {
    fn send(&self, connector: &SpIBinder) -> Result<(), binder_sdk::BinderTransactionFailure> {
        let (code, callback, package) = match self {
            Self::Register { callback, package } => (REGISTER, callback, package),
            Self::Unregister { callback, package } => (UNREGISTER, callback, package),
        };
        let descriptor: Vec<u16> = CONNECTOR_DESCRIPTOR.to_utf16_vec();
        // Original Java proxy sends both operations oneway. A transact(false) with no
        // default implementation is not reported as successful service execution: it is
        // the original generated proxy's unversioned no-op at this point.
        binder_sdk::transact_with_descriptor(
            connector,
            &descriptor,
            code,
            FLAG_ONEWAY,
            false,
            |mut parcel| {
                binder_sdk::write_strong_binder(&mut parcel, Some(callback))?;
                let package: Vec<u16> = package.to_utf16_vec();
                binder_sdk::write_string(&mut parcel, Some(&package))
            },
        )
        .map(|_| ())
    }
}

struct ConnectorState {
    connector: Option<SpIBinder>,
    queue: VecDeque<Request>,
}

/// One cached manager owns the same independent internal callback, public callback map,
/// and connector wait queue as the original TetheringManager instance.
pub struct TetheringManager {
    context: Reference,
    op_package_name: unsafe extern "C" fn(*const c_void, *mut c_void, ErrorReceiver) -> *mut c_void,
    connector_supplier: Option<abi::Supplier>,
    internal_callback: Mutex<Option<SpIBinder>>,
    // The original waitForStarted reader is outside the admitted NetworkStats path.
    #[allow(dead_code)]
    internal_started: AtomicBool,
    #[allow(dead_code)]
    internal_error: AtomicI32,
    connector: Mutex<ConnectorState>,
    callback_monitor: Monitor,
    callbacks: Mutex<HashMap<usize, (Arc<UpstreamCallback>, SpIBinder)>>,
}

impl TetheringManager {
    /// Constructor order: capture the Context/internal callback, read op package, make
    /// one nonblocking supplier lookup, start the original polling Thread if absent, then
    /// enqueue or send the distinct internal registration.
    pub fn new(
        context: Reference,
        op_package_name: unsafe extern "C" fn(
            *const c_void,
            *mut c_void,
            ErrorReceiver,
        ) -> *mut c_void,
    ) -> Result<Arc<Self>, CallbackFailure> {
        Self::new_with_supplier(context, op_package_name, None)
    }

    fn new_with_supplier(context: Reference, op_package_name: abi::PackageName,
        connector_supplier: Option<abi::Supplier>) -> Result<Arc<Self>, CallbackFailure> {
        let manager = Arc::new(Self {
            context,
            op_package_name,
            connector_supplier,
            internal_callback: Mutex::new(None),
            internal_started: AtomicBool::new(false),
            internal_error: AtomicI32::new(0),
            connector: Mutex::new(ConnectorState {
                connector: None,
                queue: VecDeque::new(),
            }),
            callback_monitor: Monitor::new(),
            callbacks: Mutex::new(HashMap::new()),
        });
        let internal = callback_binder(RemoteCallback::Internal(Arc::downgrade(&manager)));
        *lock(&manager.internal_callback) = Some(internal.clone());
        let package = manager.package_name()?;
        let connector = manager.supply_connector()?;
        if let Some(connector) = connector {
            lock(&manager.connector).connector = Some(connector);
        } else {
            manager.start_polling()?;
        }
        native_log_output::info(
            native_log_output::MAIN,
            "TetheringManager",
            &format!("registerTetheringEventCallback:{package}"),
        );
        manager
            .get_connector(Request::Register {
                callback: internal,
                package,
            })
            .map_err(TetheringCallbackError::into_callback_failure)?;
        Ok(manager)
    }

    fn package_name(&self) -> Result<String, CallbackFailure> {
        unsafe extern "C" fn receive(context: *mut c_void, text: *const u8, length: usize) {
            *context.cast::<Vec<u8>>() = if length == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(text, length).to_vec()
            };
        }
        let mut bytes = Vec::new();
        let failure = unsafe {
            (self.op_package_name)(
                self.context.as_ptr(),
                (&mut bytes as *mut Vec<u8>).cast(),
                receive,
            )
        };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        String::from_utf8(bytes).map_err(CallbackFailure::new)
    }

    fn supply_connector(&self) -> Result<Option<SpIBinder>, CallbackFailure> {
        let Some(supplier) = &self.connector_supplier else {
            return native_framework_service_manager_client::get_service("tethering")
                .map_err(CallbackFailure::new);
        };
        // API: C:android.net.TetheringManager#<init>(android.content.Context,java.util.function.Supplier<android.os.IBinder>)
        unsafe extern "C" fn receive(output: *mut c_void, raw: *mut AIBinder, failure: *mut c_void) {
            let result = if failure.is_null() {
                extern "C" { fn AIBinder_incStrong(binder: *mut AIBinder); }
                if !raw.is_null() { AIBinder_incStrong(raw); }
                Ok(new_spibinder(raw))
            } else { Err(CallbackFailure::from_owned_handle(failure)) };
            *output.cast::<Option<Result<Option<SpIBinder>, CallbackFailure>>>() = Some(result);
        }
        let mut result = None;
        unsafe { (supplier.get)(supplier.object.as_ptr(), receive,
            (&mut result as *mut Option<Result<Option<SpIBinder>, CallbackFailure>>).cast()); }
        result.expect("original supplier synchronous completion")
    }

    fn get_connector(&self, request: Request) -> Result<(), TetheringCallbackError> {
        let connector = {
            let mut state = lock(&self.connector);
            match &state.connector {
                Some(connector) => connector.clone(),
                None => {
                    state.queue.push_back(request);
                    return Ok(());
                }
            }
        };
        request.send(&connector).map_err(|error| {
            // The direct original getConnector catches only checked RemoteException;
            // its IllegalStateException(Throwable) preserves that same original cause.
            if error.remote_exception {
                let cause = native_throwable_sdk::retained_cause(&error.failure)
                    .expect("Framework checked RemoteException original lease");
                TetheringCallbackError::from_failure(native_throwable_sdk::illegal_state_cause(cause))
            } else {
                TetheringCallbackError::from_failure(error.failure)
            }
        })
    }

    fn on_connected(&self, connector: SpIBinder) -> Result<(), CallbackFailure> {
        loop {
            let pending = {
                let mut state = lock(&self.connector);
                std::mem::take(&mut state.queue)
            };
            for request in pending {
                if let Err(error) = request.send(&connector) {
                    if error.remote_exception {
                        let cause = native_throwable_sdk::retained_cause(&error.failure)
                            .expect("Framework checked RemoteException original lease");
                        unsafe {
                            native_log_wtf::wtf_exception(
                                native_log_output::MAIN,
                                "TetheringManager",
                                "Error processing request for the tethering connector",
                                cause,
                            )
                        }
                        .map_err(native_log_wtf::LogPrintFailure::into_callback_failure)?;
                    } else {
                        return Err(error.failure);
                    }
                }
            }
            let mut state = lock(&self.connector);
            if state.queue.is_empty() {
                state.connector = Some(connector);
                return Ok(());
            }
        }
    }

    fn poll_connector(&self) -> Result<(), CallbackFailure> {
        loop {
            // InterruptedException is consumed and polling continues, exactly as the Java
            // constructor's unnamed Thread does. This is not a new daemon/worker model.
            let _ = native_thread_client::sleep(POLL_MILLIS, 0);
            if let Some(connector) = self.supply_connector()? {
                return self.on_connected(connector);
            }
        }
    }

    fn start_polling(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        unsafe extern "C" fn release(context: *mut c_void) {
            drop(Arc::from_raw(context.cast::<TetheringManager>()));
        }
        unsafe extern "C" fn run(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
            let manager = &*context.cast::<TetheringManager>();
            match manager.poll_connector() {
                Ok(()) => UncaughtFailure::success(),
                Err(failure) => failure_uncaught(failure),
            }
        }
        let body = Run {
            context: Arc::into_raw(Arc::clone(self)).cast_mut().cast(),
            invoke: run,
            release,
        };
        let thread = match unsafe { Thread::create_unnamed(Some(body)) } {
            Ok(thread) => thread,
            Err(error) => {
                unsafe {
                    release(body.context);
                }
                return Err(match error.uncaught() {
                    Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                    None => CallbackFailure::new(ThreadConstruction(error.code())),
                });
            }
        };
        let result = unsafe { thread.start() };
        if result.code != 0 {
            return Err(
                match native_thread_client::start_failure_uncaught(&result) {
                    Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                    None => CallbackFailure::new(ThreadStart(result.code, result.native_error)),
                },
            );
        }
        Ok(())
    }

    /// Register the callback's exact object identity, queueing its Binder if no connector exists.
    pub fn register_upstream_callback(
        &self,
        executor: UpstreamExecutor,
        callback: Arc<UpstreamCallback>,
    ) -> Result<(), TetheringCallbackError> {
        let package = self
            .package_name()
            .map_err(TetheringCallbackError::from_failure)?;
        native_log_output::info(
            native_log_output::MAIN,
            "TetheringManager",
            &format!("registerTetheringEventCallback caller:{package}"),
        );
        let _monitor = self.callback_monitor.enter();
        let key = callback.api_identity.as_ref()
            .map_or(Arc::as_ptr(&callback) as usize, |identity| identity.as_ptr() as usize);
        if lock(&self.callbacks).contains_key(&key) {
            return Err(TetheringCallbackError::from_failure(illegal_argument(
                "callback was already registered.",
            )));
        }
        let remote = callback_binder(RemoteCallback::Public {
            executor,
            callback: callback.clone(),
        });
        self.get_connector(Request::Register {
            callback: remote.clone(),
            package,
        })?;
        lock(&self.callbacks).insert(key, (callback, remote));
        Ok(())
    }

    /// Remove map identity before queuing/sending the original oneway unregister call.
    pub fn unregister_upstream_callback(
        &self,
        callback: &Arc<UpstreamCallback>,
    ) -> Result<(), TetheringCallbackError> {
        let package = self
            .package_name()
            .map_err(TetheringCallbackError::from_failure)?;
        native_log_output::info(
            native_log_output::MAIN,
            "TetheringManager",
            &format!("unregisterTetheringEventCallback caller:{package}"),
        );
        let _monitor = self.callback_monitor.enter();
        let key = callback.api_identity.as_ref()
            .map_or(Arc::as_ptr(callback) as usize, |identity| identity.as_ptr() as usize);
        let (_, remote) = lock(&self.callbacks).remove(&key).ok_or_else(|| {
            TetheringCallbackError::from_failure(illegal_argument("callback was not registered."))
        })?;
        self.get_connector(Request::Unregister {
            callback: remote,
            package,
        })
    }
}

impl Drop for TetheringManager {
    fn drop(&mut self) {
        // Java finalize sends this distinct internal unregister after the polling Thread
        // releases its strong manager reference. Public registrations are not auto-removed.
        let Some(callback) = lock(&self.internal_callback).take() else { return; };
        let package = match self.package_name() {
            Ok(package) => package,
            Err(failure) => {
                // Java's finalizer aborts before unregister on this exception. Rust Drop
                // cannot throw, but failed release must not be silently successful.
                native_log_output::error(
                    native_log_output::MAIN,
                    "TetheringManager",
                    &format!("internal callback finalize package failure: {failure}"),
                );
                return;
            }
        };
        native_log_output::info(
            native_log_output::MAIN,
            "TetheringManager",
            &format!("unregisterTetheringEventCallback:{package}"),
        );
        if lock(&self.connector).connector.is_none() {
            let _ = native_log_wtf::wtf_message(
                native_log_output::MAIN,
                "TetheringManager",
                "null connector in finalize!",
            );
        }
        if let Err(error) = self.get_connector(Request::Unregister { callback, package }) {
            // Rust Drop cannot throw like Object.finalize. Keep failure visible at the
            // finalizer-equivalent release boundary rather than silently treating IPC as ok.
            native_log_output::error(
                native_log_output::MAIN,
                "TetheringManager",
                &format!("internal callback unregister failed: {error}"),
            );
        }
    }
}

fn illegal_argument(message: &'static str) -> CallbackFailure {
    let units: Vec<u16> = message.to_utf16_vec();
    native_throwable_sdk::illegal_argument_message(Some(&units))
}

fn null_started_parcel() -> CallbackFailure {
    native_throwable_sdk::null_pointer_failure()
}

fn security_failure(message: &str) -> CallbackFailure {
    let units: Vec<u16> = message.to_utf16_vec();
    native_throwable_sdk::security_message(Some(&units))
}

#[derive(Debug)]
struct DecoderUnsupported(i32);
impl std::fmt::Display for DecoderUnsupported {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Native Tethering callback Parcelable creator/cast or LinkAddress failure is not implemented (status {})", self.0)
    }
}
impl std::error::Error for DecoderUnsupported {}
#[derive(Debug)]
struct ThreadStart(i32, i32);
#[derive(Debug)]
struct ThreadConstruction(i32);
impl std::fmt::Display for ThreadConstruction {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            output,
            "TetheringManager Thread construction code {}",
            self.0
        )
    }
}
impl std::error::Error for ThreadConstruction {}
impl std::fmt::Display for ThreadStart {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            output,
            "TetheringManager Thread.start code {} native error {}",
            self.0, self.1
        )
    }
}
impl std::error::Error for ThreadStart {}

// An opaque producer stays a failed Thread run with explicitly unavailable Throwable
// printing. It is never turned into a successful polling loop or a fabricated stack.
fn failure_uncaught(failure: CallbackFailure) -> UncaughtFailure {
    if let Some(original) = failure.uncaught() {
        return original;
    }
    unsafe extern "C" fn release(context: *mut c_void) {
        drop(Box::from_raw(context.cast::<CallbackFailure>()));
    }
    unsafe extern "C" fn describe(
        context: *const c_void,
        sink: *mut c_void,
        emit: native_throwable_text_abi::Text,
    ) {
        let message = (*context.cast::<CallbackFailure>()).to_string();
        emit(sink, message.as_ptr(), message.len());
    }
    unsafe extern "C" fn print(_: *const c_void, _: *const PrintStreamOrWriter) -> CallResult {
        CallResult::FormatCode(FormatCode::UnsupportedReadout)
    }
    UncaughtFailure {
        error: Failure {
            payload: Box::into_raw(Box::new(failure)).cast(),
            destroy: Some(release),
            describe: Some(describe),
        },
        thread_death: false,
        print_stack: Some(print),
        readout: BorrowedException::UNAVAILABLE,
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/storage/StorageSessionController.java
// Copyright (C) 2019 The Android Open Source Project

//! Native API-34 `StorageSessionController` session authority.
//!
//! This module owns the per-user session registry, mount-session admission/start, reset teardown
//! and cache release using that same registry. StorageManager owns vold mounting and volume
//! events; AMS owns actual service binding. The attached ExternalStorageService Binder client
//! owns its Binder/death transport. These entries do not imply a connected native mount consumer.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::vold_listener::{
    session_reset_failure, H_RESET,
    StorageSessionControllerResetAdapter, StorageSessionControllerResetHandlerCancellation,
    StorageSessionControllerResetReceipt, StorageSessionControllerResetRequest, StorageVoldCommand,
    VoldBridgeError, VoldObserverBridge,
};
use binder::binder_impl::{
    BorrowedParcel, IBinderInternal, TransactionCode, FIRST_CALL_TRANSACTION, FLAG_CLEAR_BUF,
    FLAG_ONEWAY, FLAG_PRIVATE_LOCAL,
};
use binder::{
    declare_binder_interface, BinderFeatures, DeathRecipient, IBinder, Interface, SpIBinder,
    StatusCode, Strong,
};
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor, HandlerThread, MessageOptions, TypedHandler};
use crate::native_package_service::activity_manager_consumer::{
    PackageExternalStorageServiceFacts, PackageExternalStorageServiceFactsSource,
    PackageExternalStorageServiceQuery,
};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

/// Mount's original call failure, distinct from legacy Native diagnostics with no class facts.
#[derive(Debug)]
pub enum StorageSessionCallFailure {
    Native(String),
    /// Only the actual checked ExternalStorageServiceException producer supplies this arm.
    ExternalStorage(CallbackFailure),
    /// Original constructor/Handler/Parcel completion, classified only at the real catch site.
    Original(CallbackFailure),
}
impl From<String> for StorageSessionCallFailure {
    fn from(error: String) -> Self { Self::Native(error) }
}
impl From<CallbackFailure> for StorageSessionCallFailure {
    fn from(error: CallbackFailure) -> Self { Self::Original(error) }
}
impl std::fmt::Display for StorageSessionCallFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Native(message) => out.write_str(message),
            Self::ExternalStorage(original) | Self::Original(original) => original.fmt(out),
        }
    }
}
impl StorageSessionCallFailure {
    // This runs only on the waiting caller, after its get(timeout) completes.
    fn future_get(self) -> Self {
        match self { Self::Original(original) => Self::Original(future_get_failure(original)), other => other }
    }
}
type MountDescriptor = Arc<native_framework::native_parcel_file_descriptor::ParcelFileDescriptor>;

fn future_get_failure(original: CallbackFailure) -> CallbackFailure {
    let Some(cause) = native_framework::native_throwable_sdk::retained_cause(&original)
        else { return original; };
    // Original thenCompose captures the thrown Throwable; get constructs ExecutionException
    // on its waiting caller. Reuse that exact Core producer, including cause.toString/trace.
    let result = unsafe { native_core_oj::native_throwable_sdk_owner::execution_exception(cause) };
    unsafe { native_framework::native_throwable_sdk::constructor_failure(result) }
}

const IEXTERNAL_STORAGE_SERVICE_DESCRIPTOR: &str =
    "android.service.storage.IExternalStorageService";
const IREMOTE_CALLBACK_DESCRIPTOR: &str = "android.os.IRemoteCallback";
const IEXTERNAL_STORAGE_SERVICE_START_SESSION_TRANSACTION: TransactionCode = FIRST_CALL_TRANSACTION;
const IEXTERNAL_STORAGE_SERVICE_END_SESSION_TRANSACTION: TransactionCode =
    FIRST_CALL_TRANSACTION + 1;
const IEXTERNAL_STORAGE_SERVICE_FREE_CACHE_TRANSACTION: TransactionCode =
    FIRST_CALL_TRANSACTION + 3;
const IREMOTE_CALLBACK_SEND_RESULT_TRANSACTION: TransactionCode = FIRST_CALL_TRANSACTION;
const DEFAULT_REMOTE_TIMEOUT: Duration = Duration::from_secs(20);

const EXTERNAL_STORAGE_SERVICE_EXTRA_ERROR: &str = "android.service.storage.extra.error";

static NEXT_EXTERNAL_STORAGE_SESSION_ATTACHMENT_GENERATION: AtomicU64 = AtomicU64::new(1);

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn bridge_error(operation: &str, error: VoldBridgeError) -> String {
    format!("{operation} failed ({}): {}", error.status, error.message)
}

/// Generation of the attached real ExternalStorageService Binder lease.
///
/// The external Binder owner obtains this only from an actually linked/live service lease.  Zero
/// is invalid and is never a readiness default.  API 34 has one `ActiveConnection` per
/// `StorageUserConnection`, so a lease is deliberately inseparable from its
/// `connection_user_id`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct ExternalStorageServiceResetLease {
    connection_user_id: Option<u32>,
    generation: u64,
}

impl ExternalStorageServiceResetLease {
    /// Compatibility constructor for the earlier single-lease contract.
    ///
    /// It deliberately has no connection user.  The concrete API-34 transport and the native
    /// controller's per-connection reset path require [`Self::for_connection`] instead; an old
    /// global lease cannot be silently reused for another user's ActiveConnection.
    pub fn new(generation: u64) -> Result<Self, String> {
        if generation == 0 {
            return Err(
                "ExternalStorageService Binder lease generation must be non-zero".to_owned(),
            );
        }
        Ok(Self {
            connection_user_id: None,
            generation,
        })
    }

    pub fn for_connection(connection_user_id: u32, generation: u64) -> Result<Self, String> {
        if i32::try_from(connection_user_id).is_err() {
            return Err(
                "ExternalStorageService Binder connection user ID exceeds Android's signed range"
                    .to_owned(),
            );
        }
        if generation == 0 {
            return Err(
                "ExternalStorageService Binder lease generation must be non-zero".to_owned(),
            );
        }
        Ok(Self {
            connection_user_id: Some(connection_user_id),
            generation,
        })
    }

    pub fn connection_user_id(&self) -> Option<u32> {
        self.connection_user_id
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// One actual `IExternalStorageService.endSession` operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExternalStorageServiceEndSessionRequest {
    pub vold_connection_generation: u64,
    pub controller_effects_generation: u64,
    /// None when connectIfNeeded failed before accepting a binding. Used by the original
    /// killApplication recovery, not permission to transact without a connected endpoint.
    pub connection_callback_generation: Option<u64>,
    pub connection_user_id: u32,
    pub session_id: String,
    pub package_name: Option<String>,
    pub package_app_id: i32,
}

/// Proof that the real ExternalStorageService has completed one `endSession` callback.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExternalStorageServiceEndSessionReceipt {
    vold_connection_generation: u64,
    controller_effects_generation: u64,
    external_service_lease_generation: u64,
    connection_callback_generation: u64,
    connection_user_id: u32,
    session_id: String,
}

/// One synchronous API-34 `IExternalStorageService.freeCache` operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExternalStorageServiceFreeCacheRequest {
    connection_user_id: u32,
    external_service_lease_generation: u64,
    session_id: String,
    volume_uuid: Option<String>,
    bytes: i64,
}

/// Owned mount request. The caller's descriptor closes on every return path; Binder transfers
/// a duplicate to the original external service, never to a Storage-local replacement.
pub struct ExternalStorageServiceStartSessionRequest {
    pub connection_user_id: u32,
    pub connection_callback_generation: u64,
    pub session_id: String,
    pub device_fd: MountDescriptor,
    pub upper_path: String,
    pub lower_path: String,
}

/// Original Context.bindServiceAsUser boundary. Storage owns the connection and Handler;
/// AMS owns the actual binding and returns its accepted callback generation.
pub trait ExternalStorageServiceBindingSource: Send + Sync {
    fn bind_connection(
        &self,
        user_id: u32,
        service: &PackageExternalStorageServiceFacts,
        handler: &Handler,
    ) -> Result<Option<u64>, CallbackFailure>;
}

impl ExternalStorageServiceEndSessionReceipt {
    pub fn new(request: &ExternalStorageServiceEndSessionRequest, lease_generation: u64,
        callback_generation: u64) -> Self {
        Self {
            vold_connection_generation: request.vold_connection_generation,
            controller_effects_generation: request.controller_effects_generation,
            external_service_lease_generation: lease_generation,
            connection_callback_generation: callback_generation,
            connection_user_id: request.connection_user_id,
            session_id: request.session_id.clone(),
        }
    }
}

/// One real close/unbind of a reset-time `StorageUserConnection`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExternalStorageServiceCloseConnectionRequest {
    /// The ServiceConnection identity, not a remote Binder lease. A connection that never
    /// bound still executes ActiveConnection.close and quits its own HandlerThread.
    pub connection_callback_generation: Option<u64>,
    pub connection_user_id: u32,
}

/// Proof that the matching ExternalStorageService connection close has completed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExternalStorageServiceCloseConnectionReceipt {
    connection_callback_generation: Option<u64>,
    connection_user_id: u32,
    connection_close_generation: u64,
}

impl ExternalStorageServiceCloseConnectionReceipt {
    /// Compatibility constructor for an already-attached non-native reset source.
    ///
    /// Its currentness remains wholly owned by that source's
    /// `consume_close_connection_receipt` implementation. The concrete native transport uses
    /// its private close-generation constructor below so a Storage-owned receipt cannot be
    /// created before the actual Context/AMS close authority returns.
    pub fn new(request: ExternalStorageServiceCloseConnectionRequest) -> Self {
        Self::with_connection_close_generation(request, 0)
    }

    fn with_connection_close_generation(
        request: ExternalStorageServiceCloseConnectionRequest,
        connection_close_generation: u64,
    ) -> Self {
        Self {
            connection_callback_generation: request.connection_callback_generation,
            connection_user_id: request.connection_user_id,
            connection_close_generation,
        }
    }
}

/// Narrow death/replacement ingress owned by the attached ExternalStorageService Binder client.
/// It posts ActiveConnection.close/resetUserSessions on the same per-user callback Handler.
#[derive(Clone)]
pub struct ExternalStorageServiceResetInvalidationSink {
    controller: Weak<NativeStorageSessionControllerResetAdapter>,
}

impl ExternalStorageServiceResetInvalidationSink {
    pub fn binding_disconnected(
        &self,
        connection_user_id: u32,
        connection_callback_generation: u64,
    ) -> Result<(), CallbackFailure> {
        if connection_callback_generation == 0 {
            return Err(session_reset_failure("ExternalStorageService disconnect has a zero binding generation".to_owned()));
        }
        let Some(controller) = self.controller.upgrade() else {
            return Ok(());
        };
        controller.post_connection_lost(connection_user_id, connection_callback_generation)
    }
}

/// One-time attached transport for the existing ExternalStorageService authority.
///
/// `end_session_and_wait` must return success only after the service's real `endSession` callback
/// has completed; a one-way Binder send is not a receipt.  It must not wait for a callback posted
/// onto StorageManager's blocked Handler.  The client may use the existing Binder process for
/// callbacks, but must create neither a new thread nor a timeout-derived success path.  An end
/// failure is an error, never a substitute successful receipt; API 34's separate
/// `IActivityManager.killApplication` recovery branch remains an explicit cross-owner input.
pub trait ExternalStorageSessionResetBinder: Send + Sync + 'static {
    fn attach_reset_invalidation_sink(
        &self,
        sink: ExternalStorageServiceResetInvalidationSink,
    ) -> Result<(), String>;

    /// The frozen single-lease query from the preceding reset-effects batch.
    ///
    /// It remains available for older generic sources, but the concrete API-34 controller below
    /// never projects it onto a `StorageUserConnection`: doing so would let one user's
    /// ExternalStorageService endpoint tear down another user's session.
    fn current_reset_lease(&self) -> Result<ExternalStorageServiceResetLease, String>;

    /// Returns the exact live endpoint lease for one API-34 `StorageUserConnection`.
    ///
    /// Used by operations that already require a live endpoint, never as an onReset prerequisite.
    /// It cannot reuse another user's MediaProvider Binder.
    fn current_reset_lease_for_connection(
        &self,
        connection_user_id: u32,
    ) -> Result<ExternalStorageServiceResetLease, String> {
        let _ = connection_user_id;
        Err(
            "ExternalStorageService reset source does not expose a per-StorageUserConnection \
             lease"
                .to_owned(),
        )
    }

    fn reset_lease_is_current(
        &self,
        lease: ExternalStorageServiceResetLease,
    ) -> Result<bool, String>;

    fn end_session_and_wait(
        &self,
        request: ExternalStorageServiceEndSessionRequest,
    ) -> Result<ExternalStorageServiceEndSessionReceipt, StorageSessionCallFailure>;

    fn end_session_receipt_is_current(
        &self,
        receipt: &ExternalStorageServiceEndSessionReceipt,
    ) -> Result<bool, String>;

    fn free_cache_and_wait(
        &self,
        request: ExternalStorageServiceFreeCacheRequest,
    ) -> Result<(), StorageSessionCallFailure>;

    fn start_session_and_wait(
        &self,
        request: ExternalStorageServiceStartSessionRequest,
    ) -> Result<(), StorageSessionCallFailure>;

    fn close_user_connection(
        &self,
        request: ExternalStorageServiceCloseConnectionRequest,
    ) -> Result<ExternalStorageServiceCloseConnectionReceipt, CallbackFailure>;

    /// ActiveConnection.close used by onServiceDisconnected/onBindingDied on the original
    /// per-user callback Handler; unlike StorageUserConnection.close this does not quit it.
    fn close_active_connection(&self, connection_user_id: u32,
        callback_generation: Option<u64>) -> Result<(), CallbackFailure>;

    /// Consumes the transient completion proof at onReset's sole validation point. It is not
    /// a long-lived per-user receipt registry or an endpoint readiness query.
    fn consume_close_connection_receipt(
        &self,
        receipt: &ExternalStorageServiceCloseConnectionReceipt,
    ) -> Result<bool, String>;
}

/// The only non-Storage effect needed to close one API-34 `StorageUserConnection`.
///
/// `StorageUserConnection.ActiveConnection.close()` calls `Context.unbindService` for the exact
/// `ServiceConnection` that established its Binder.  Context/AMS owns that operation, so a Native
/// Storage client receives this narrow authority during construction.  It has no permissive
/// default: returning `Ok(())` means the owner actually ran its matching close/unbind branch.
/// `IActivityManager.killApplication` remains a separate recovery branch and is intentionally not
/// folded into this interface.  The closer must complete independently of StorageManager's
/// blocked reset Handler; posting a completion back to that Handler would deadlock the exact
/// synchronous API-34 onReset ordering.
pub trait ExternalStorageServiceConnectionCloser: Send + Sync + 'static {
    fn close_connection(
        &self,
        request: ExternalStorageServiceCloseConnectionRequest,
    ) -> Result<(), CallbackFailure>;
}

/// The independent AMS recovery edge used only after a real `endSession` failure.
///
/// API 34 calls `IActivityManager.killApplication` before closing the matching
/// `StorageUserConnection`.  This authority is deliberately separate from
/// [`ExternalStorageServiceConnectionCloser`]: an ordinary unbind can never stand in for the
/// process kill, and a kill failure does not suppress the following close.  Implementations must
/// enqueue or execute the kill without waiting for StorageManager's blocked Handler.
pub trait ExternalStorageServiceResetFailureKiller: Send + Sync + 'static {
    /// Revalidates that AMS has consumed the exact Storage transport attachment before vold may
    /// connect.  This is an attachment proof only, never a service-binding or readiness fact.
    fn reset_attachment_is_current(
        &self,
        receipt: ExternalStorageSessionResetAttachmentReceipt,
    ) -> Result<bool, String>;

    /// Runs API-34's reset-failure kill for the exact `endSession` request that failed.
    fn kill_after_end_session_failure(
        &self,
        failed_request: &ExternalStorageServiceEndSessionRequest,
    ) -> Result<(), String>;
}

/// One exact `ServiceConnection.onServiceConnected` delivery from the component-binding owner.
///
/// `connection_callback_generation` belongs to that owner and advances for every accepted live
/// connection/replacement for this `connection_user_id`.  Storage rejects zero, replayed, and
/// out-of-order deliveries instead of guessing whether a late Binder is current.  The ID is the
/// actual `StorageSessionController.getConnectionUserIdForVolume` result captured by the lifecycle
/// owner; this transport never derives profile/parent sharing from a mounted volume or user list.
pub struct ExternalStorageServiceConnectionRequest {
    pub connection_user_id: u32,
    pub connection_callback_generation: u64,
    pub endpoint: SpIBinder,
}

/// Storage-owned receipt for one accepted live ExternalStorageService Binder connection.
///
/// The binding owner retains this exact receipt for `onServiceDisconnected`/
/// `onBindingDied`; those callbacks cannot invalidate a newer replacement lease.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExternalStorageServiceConnectionReceipt {
    connection_user_id: u32,
    connection_callback_generation: u64,
    lease: ExternalStorageServiceResetLease,
}

impl ExternalStorageServiceConnectionReceipt {
    pub fn connection_user_id(&self) -> u32 {
        self.connection_user_id
    }

    pub fn connection_callback_generation(&self) -> u64 {
        self.connection_callback_generation
    }

    pub fn lease(&self) -> ExternalStorageServiceResetLease {
        self.lease
    }
}

/// Opaque proof that Storage owns an ExternalStorageService reset transport before IVold starts.
///
/// This proves only the one-time owner attachment.  It is deliberately not a user-zero default,
/// an ExternalStorageService connection, a mounted-volume fact, or a system-application
/// readiness result.  Integration may pair it with the independent Storage app-data projection
/// while retaining all of those real facts' own currentness checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExternalStorageSessionResetAttachmentReceipt {
    generation: u64,
}

impl ExternalStorageSessionResetAttachmentReceipt {
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// Narrow inbound binding edge held by the actual Context/AMS component-binding owner.
///
/// A Binder death callback is handled by the concrete transport directly.  ServiceConnection
/// callbacks may call these methods from their existing callback context; they update only the
/// transport lease table and post close/resetUserSessions to the original per-user Handler.
#[derive(Clone)]
pub struct ExternalStorageServiceConnectionSink {
    inner: Weak<NativeExternalStorageSessionResetBinderInner>,
    attachment_generation: u64,
}

/// Concrete native `IExternalStorageService` transport plus its narrow binding ingress.
///
/// Construct this before queuing the first IVold connection, attach its `binder` exactly once to
/// Storage's reset controller, and route each real Context `ServiceConnection` callback through
/// `connection_sink`.  No second registry, HandlerThread, timeout, or synthetic service endpoint
/// is created here.
pub struct NativeExternalStorageSessionResetAttachment {
    pub binder: Arc<dyn ExternalStorageSessionResetBinder>,
    pub connection_sink: ExternalStorageServiceConnectionSink,
    pub receipt: ExternalStorageSessionResetAttachmentReceipt,
}

/// Storage-owned implementation of the API-34 ExternalStorageService reset transport.
pub struct NativeExternalStorageSessionResetBinder {
    inner: Arc<NativeExternalStorageSessionResetBinderInner>,
}

struct NativeExternalStorageSessionResetBinderInner {
    closer: Arc<dyn ExternalStorageServiceConnectionCloser>,
    state: Mutex<NativeExternalStorageSessionResetBinderState>,
}

struct NativeExternalStorageSessionResetBinderState {
    cancelled_bindings: BTreeMap<u32, u64>,
    deferred_starts: BTreeMap<u64, Arc<PendingExternalStorageStart>>,
    deferred_ends: BTreeMap<u64, Arc<PendingExternalStorageEnd>>,
    completed_closes: BTreeMap<u32, ExternalStorageServiceCloseConnectionReceipt>,
    attachment_generation: u64,
    next_lease_generation: u64,
    next_operation_generation: u64,
    next_close_generation: u64,
    last_connection_callback_generations: BTreeMap<u32, u64>,
    connections: BTreeMap<u32, LiveExternalStorageServiceConnection>,
    invalidation_sink: Option<ExternalStorageServiceResetInvalidationSink>,
}

struct LiveExternalStorageServiceConnection {
    connection_callback_generation: u64,
    lease: ExternalStorageServiceResetLease,
    endpoint: Strong<dyn NativeExternalStorageService>,
    death: Option<DeathRecipient>,
    death_linked: bool,
    close_pending: bool,
    closed: bool,
    pending_end_sessions: BTreeMap<u64, PendingExternalStorageEndSession>,
    pending_free_cache: BTreeMap<u64, PendingExternalStorageFreeCache>,
    pending_start_sessions: BTreeMap<u64, mpsc::SyncSender<Result<(), StorageSessionCallFailure>>>,
}

struct PendingExternalStorageEndSession {
    response: mpsc::SyncSender<Result<(), StorageSessionCallFailure>>,
}

struct PendingExternalStorageFreeCache {
    response: mpsc::SyncSender<Result<(), StorageSessionCallFailure>>,
}

struct PendingExternalStorageStart {
    user_id: u32,
    callback_generation: u64,
    // The SAME immutable request is loaned outside data locks during marshaling; timeout
    // removes only the field root. Its canonical PFD stays live through that writer RETURN.
    payload: Mutex<Option<Arc<ExternalStorageServiceStartSessionRequest>>>,
    response: mpsc::SyncSender<Result<(), StorageSessionCallFailure>>,
    lease_generation: AtomicU64,
}

/// The same ActiveConnection future used by endSession, including a not-yet-connected bind.
/// Clearing payload cancels its continuation; the waiter and callback retain only this operation.
struct PendingExternalStorageEnd {
    user_id: u32,
    callback_generation: u64,
    payload: Mutex<Option<ExternalStorageServiceEndSessionRequest>>,
    response: mpsc::SyncSender<Result<(), StorageSessionCallFailure>>,
    lease_generation: AtomicU64,
}

/// The same actual RemoteCallback result: null error succeeds, a canonical wrapper
/// completes the future exceptionally. Decoding failures never become this result.
pub enum ExternalStorageServiceOperationCallbackResult {
    Completed,
    Failed(CallbackFailure),
}

pub trait NativeExternalStorageService: Interface {}

declare_binder_interface! {
    NativeExternalStorageService[IEXTERNAL_STORAGE_SERVICE_DESCRIPTOR] {
        native: BnNativeExternalStorageService(native_external_storage_service_on_transact),
        proxy: BpNativeExternalStorageService,
    }
}

impl NativeExternalStorageService for BpNativeExternalStorageService {}

impl NativeExternalStorageService for binder::binder_impl::Binder<BnNativeExternalStorageService> {}

fn native_external_storage_service_on_transact(
    _service: &dyn NativeExternalStorageService,
    _code: TransactionCode,
    _data: &BorrowedParcel<'_>,
    _reply: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    // This local stub is never exposed.  It exists only because libbinder-rs needs an interface
    // class to attach the real Java Binder to its exact descriptor before `prepare_transact`.
    Err(StatusCode::UNKNOWN_TRANSACTION)
}

pub trait NativeExternalStorageServiceResultCallback: Interface {
    fn send_result(
        &self,
        result: ExternalStorageServiceOperationCallbackResult,
    ) -> binder::Result<()>;
}

declare_binder_interface! {
    NativeExternalStorageServiceResultCallback[IREMOTE_CALLBACK_DESCRIPTOR] {
        native: BnNativeExternalStorageServiceResultCallback(
            native_external_storage_service_result_callback_on_transact
        ),
        proxy: BpNativeExternalStorageServiceResultCallback {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure_result_callback,
    }
}

impl NativeExternalStorageServiceResultCallback for BpNativeExternalStorageServiceResultCallback {
    fn send_result(
        &self,
        _result: ExternalStorageServiceOperationCallbackResult,
    ) -> binder::Result<()> {
        Err(StatusCode::UNKNOWN_TRANSACTION.into())
    }
}

impl NativeExternalStorageServiceResultCallback
    for binder::binder_impl::Binder<BnNativeExternalStorageServiceResultCallback>
{
    fn send_result(
        &self,
        result: ExternalStorageServiceOperationCallbackResult,
    ) -> binder::Result<()> {
        self.0.send_result(result)
    }
}

/// response / callback capture / same per-operation future / callback release.
struct NativeExternalStorageServiceOperationCallback {
    response: mpsc::SyncSender<Result<(), StorageSessionCallFailure>>,
}

impl Interface for NativeExternalStorageServiceOperationCallback {}

impl NativeExternalStorageServiceResultCallback for NativeExternalStorageServiceOperationCallback {
    fn send_result(
        &self,
        result: ExternalStorageServiceOperationCallbackResult,
    ) -> binder::Result<()> {
        // Binder threads only decode and deliver this transient operation result.  They never
        // touch StorageSessionController state or wait for StorageManager's Handler, which is
        // synchronously waiting in API-34 onReset at this point.
        let result = match result {
            ExternalStorageServiceOperationCallbackResult::Completed => Ok(()),
            ExternalStorageServiceOperationCallbackResult::Failed(original) =>
                Err(StorageSessionCallFailure::Original(original)),
        };
        // Same original future; duplicate completion is a no-op and never blocks Binder.
        let _ = self.response.try_send(result);
        Ok(())
    }
}

fn result_callback_endpoint() -> native_framework::native_framework_binder_dispatch_client::Endpoint {
    native_framework::native_framework_binder_dispatch_client::Endpoint {
        binder_class: "android.os.RemoteCallback$1", method_name: "sendResult",
        transaction_code: IREMOTE_CALLBACK_SEND_RESULT_TRANSACTION as i32,
        trace_name: Some("AIDL::java::IRemoteCallback::sendResult::server"),
    }
}
// ABI-INTEROP: ABBinder::onTransact
extern "C" fn before_result_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    if code == IREMOTE_CALLBACK_SEND_RESULT_TRANSACTION {
        native_framework::native_framework_binder_dispatch_client::preopen(result_callback_endpoint(), flags)
    } else { std::ptr::null_mut() }
}
fn configure_result_callback(class: binder::binder_impl::InterfaceClass) {
    native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_result_header);
}
fn native_external_storage_service_result_callback_on_transact(
    service: &dyn NativeExternalStorageServiceResultCallback, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    if code != IREMOTE_CALLBACK_SEND_RESULT_TRANSACTION { return Err(StatusCode::UNKNOWN_TRANSACTION); }
    let mut dispatch = native_framework::native_framework_binder_dispatch_client::Transaction::enter(result_callback_endpoint())?;
    let result: Result<(), CallbackFailure> = (|| {
        use native_framework::{native_binder_death, native_bundle::Bundle};
        // Original Stub reads the Bundle envelope, then enforceNoDataAvail, then invokes
        // RemoteCallback's no-Handler listener. Only that listener resolves EXTRA_ERROR.
        let present = native_binder_death::proxy::read_int(data);
        let bundle = if present == 0 { None } else { Some(Bundle::read_original_body(data)?) };
        native_framework::native_binder_failure_sdk::enforce_no_data_avail(data)?;
        let result = decode_external_storage_service_operation_result(bundle)?;
        service.send_result(result).map_err(native_binder_death::failure::status_to_callback_failure)
    })();
    if let Err(original) = result {
        // Decode/creator/Log failure leaves the future incomplete. Shared Binder dispatch
        // owns the actual oneway warning/uncaught exit, identity and exactly-once finish.
        return match unsafe { native_framework::native_binder_failure_sdk::recover_callback_failure(
            dispatch.platform_session(), original, reply) } {
            Ok(Ok(())) => { dispatch.finish(data, reply); Ok(()) },
            Ok(Err(status)) => Err(status),
            Err(original) => std::panic::panic_any(original),
        };
    }
    dispatch.finish(data, reply);
    Ok(())
}
fn decode_external_storage_service_operation_result(bundle: Option<native_framework::native_bundle::Bundle>)
    -> Result<ExternalStorageServiceOperationCallbackResult, CallbackFailure> {
    use native_framework::native_parcelable_exception::{CREATOR, CLASS_NAME};
    let bundle = bundle.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
    match bundle.storage_session_error(EXTERNAL_STORAGE_SERVICE_EXTRA_ERROR, CLASS_NAME,
        |source| CREATOR.create_from_parcel(&mut &*source),
        |value| native_framework::native_throwable_sdk::callback_failure_to_string(value.failure()))? {
        None => Ok(ExternalStorageServiceOperationCallbackResult::Completed),
        Some(error) => Ok(ExternalStorageServiceOperationCallbackResult::Failed(error.into_failure())),
    }
}

impl NativeExternalStorageSessionResetBinder {
    /// Creates the one Storage-owned ExternalStorageService reset transport and its binding sink.
    ///
    /// The caller must retain the returned attachment and inject `binder` into
    /// `StorageManagerVoldProducer` before that producer queues its first connection.  The close
    /// authority is mandatory because the actual `Context.unbindService` owner is outside
    /// Storage; there is intentionally no constructor that silently drops a close request.
    pub fn attach(
        closer: Arc<dyn ExternalStorageServiceConnectionCloser>,
    ) -> Result<NativeExternalStorageSessionResetAttachment, String> {
        let attachment_generation = next_external_storage_session_attachment_generation()?;
        let inner = Arc::new(NativeExternalStorageSessionResetBinderInner {
            closer,
            state: Mutex::new(NativeExternalStorageSessionResetBinderState {
                cancelled_bindings: BTreeMap::new(),
                deferred_starts: BTreeMap::new(),
                deferred_ends: BTreeMap::new(),
                completed_closes: BTreeMap::new(),
                attachment_generation,
                next_lease_generation: 0,
                next_operation_generation: 0,
                next_close_generation: 0,
                last_connection_callback_generations: BTreeMap::new(),
                connections: BTreeMap::new(),
                invalidation_sink: None,
            }),
        });
        let binder: Arc<dyn ExternalStorageSessionResetBinder> = Arc::new(Self {
            inner: Arc::clone(&inner),
        });
        let receipt = ExternalStorageSessionResetAttachmentReceipt {
            generation: attachment_generation,
        };
        Ok(NativeExternalStorageSessionResetAttachment {
            binder,
            connection_sink: ExternalStorageServiceConnectionSink {
                inner: Arc::downgrade(&inner),
                attachment_generation,
            },
            receipt,
        })
    }
}

impl ExternalStorageServiceConnectionSink {
    /// The real LoadedApk-style ServiceConnection dispatcher owns delivery/ordering, including
    /// Binder death. Transport death only cancels transport operations, never invents a second
    /// Android disconnect callback or global IVold invalidation.
    pub fn binding_disconnected(&self, user_id: u32, callback_generation: u64)
        -> Result<(), CallbackFailure> {
        let Some(inner) = self.inner.upgrade() else { return Ok(()); };
        let sink = lock_unpoisoned(&inner.state).invalidation_sink.clone()
            .ok_or_else(|| session_reset_failure("Storage connection callback sink is unavailable".to_owned()))?;
        sink.binding_disconnected(user_id, callback_generation)
    }

    /// ActiveConnection.close cancels the connection future and outstanding operations before
    /// Context.unbindService, even if onServiceConnected has never supplied an endpoint.
    pub fn binding_closed(&self, user_id: u32, callback_generation: u64) -> Result<(), String> {
        validate_connection_user_id(user_id)?;
        if callback_generation == 0 {
            return Err("ExternalStorageService close has zero binding generation".to_owned());
        }
        let Some(inner) = self.inner.upgrade() else { return Ok(()); };
        let mut state = lock_unpoisoned(&inner.state);
        if state.attachment_generation != self.attachment_generation {
            return Err("ExternalStorageService close attachment is stale".to_owned());
        }
        let last = state.cancelled_bindings.entry(user_id).or_default();
        *last = (*last).max(callback_generation);
        let cancelled = || Err(StorageSessionCallFailure::Native("ExternalStorageService binding was closed".to_owned()));
        state.deferred_starts.retain(|_, operation| {
            if operation.user_id == user_id && operation.callback_generation == callback_generation
            {
                let _ = operation.response.try_send(cancelled());
                false
            } else {
                true
            }
        });
        state.deferred_ends.retain(|_, operation| {
            if operation.user_id == user_id && operation.callback_generation == callback_generation {
                let _ = operation.response.try_send(cancelled());
                false
            } else {
                true
            }
        });
        if let Some(connection) = state.connections.get_mut(&user_id) {
            if connection.connection_callback_generation == callback_generation {
                connection.close_pending = true;
                for (_, operation) in std::mem::take(&mut connection.pending_end_sessions) {
                    let _ = operation.response.try_send(cancelled());
                }
                for (_, operation) in std::mem::take(&mut connection.pending_free_cache) {
                    let _ = operation.response.try_send(cancelled());
                }
                for (_, response) in std::mem::take(&mut connection.pending_start_sessions) {
                    let _ = response.try_send(cancelled());
                }
            }
        }
        Ok(())
    }

    /// Accepts one real `ServiceConnection.onServiceConnected` Binder endpoint.
    pub fn service_connected(
        &self,
        request: ExternalStorageServiceConnectionRequest,
    ) -> Result<ExternalStorageServiceConnectionReceipt, String> {
        let inner = self
            .inner
            .upgrade()
            .ok_or_else(|| "ExternalStorageService reset transport is unavailable".to_owned())?;
        if !inner.attachment_is_current(self.attachment_generation) {
            return Err("ExternalStorageService reset attachment is stale".to_owned());
        }
        inner.install_connection(request)
    }

    /// Routes an exact `ServiceConnection.onServiceDisconnected` or `onBindingDied` callback.
    ///
    /// `false` means that the callback belonged to an older replaced lease and was ignored; it is
    /// not a successful invalidation of the current connection.
    pub fn service_disconnected(
        &self,
        receipt: ExternalStorageServiceConnectionReceipt,
    ) -> Result<bool, String> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(false);
        };
        if !inner.attachment_is_current(self.attachment_generation) {
            return Ok(false);
        }
        Ok(inner.invalidate_connection(
            receipt.connection_user_id,
            receipt.lease,
            "ExternalStorageService ServiceConnection disconnected",
            true,
        ))
    }

    /// Checks whether an exact ServiceConnection receipt is still live.
    pub fn connection_receipt_is_current(
        &self,
        receipt: &ExternalStorageServiceConnectionReceipt,
    ) -> Result<bool, String> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(false);
        };
        if !inner.attachment_is_current(self.attachment_generation) {
            return Ok(false);
        }
        Ok(inner.connection_receipt_is_current(*receipt))
    }

    /// Revalidates the owner attachment without treating it as a service or volume readiness fact.
    pub fn attachment_receipt_is_current(
        &self,
        receipt: ExternalStorageSessionResetAttachmentReceipt,
    ) -> bool {
        self.inner.upgrade().map_or(false, |inner| {
            inner.attachment_is_current(receipt.generation)
        })
    }
}

impl NativeExternalStorageSessionResetBinderInner {
    fn dispatch_end_session(&self, generation: u64, operation: Arc<PendingExternalStorageEnd>) {
        let endpoint_and_lease = {
            let mut state = lock_unpoisoned(&self.state);
            if lock_unpoisoned(&operation.payload).is_none() {
                return;
            }
            state.connections.get_mut(&operation.user_id).and_then(|connection| {
                if connection.connection_callback_generation != operation.callback_generation
                    || !connection.death_linked || connection.closed || connection.close_pending {
                    return None;
                }
                operation.lease_generation.store(connection.lease.generation(), Ordering::Release);
                connection.pending_end_sessions.insert(generation,
                    PendingExternalStorageEndSession { response: operation.response.clone() });
                Some((endpoint_clone(connection), connection.lease))
            })
        };
        let Some((endpoint, lease)) = endpoint_and_lease else {
            let _ = operation.response.try_send(Err(
                "ExternalStorageService endSession binding was closed or replaced".to_owned().into()));
            return;
        };
        let callback = BnNativeExternalStorageServiceResultCallback::new_binder(
            NativeExternalStorageServiceOperationCallback {
                response: operation.response.clone(),
            }, BinderFeatures::default());
        let result = endpoint.as_binder().transact(
            IEXTERNAL_STORAGE_SERVICE_END_SESSION_TRANSACTION,
            FLAG_ONEWAY | FLAG_CLEAR_BUF | FLAG_PRIVATE_LOCAL,
            |mut data| {
                let payload = lock_unpoisoned(&operation.payload);
                let request = payload.as_ref().ok_or(StatusCode::BAD_VALUE)?;
                data.write(&request.session_id)?;
                data.write(&1_i32)?;
                data.write(&callback.as_binder())
            });
        if let Err(error) = result {
            if error == StatusCode::DEAD_OBJECT {
                self.invalidate_connection(operation.user_id, lease,
                    "ExternalStorageService Binder died during endSession", false);
            }
            let _ = operation.response.try_send(Err(format!(
                "IExternalStorageService.endSession transact failed: {error}").into()));
        }
    }

    fn dispatch_start_session(&self, generation: u64, operation: Arc<PendingExternalStorageStart>) {
        let endpoint_and_lease = {
            let mut state = lock_unpoisoned(&self.state);
            // Serialize timeout cancellation with promotion into the live operation set. If
            // the waiter already closed its FD, do not leave a newly promoted orphan entry.
            if lock_unpoisoned(&operation.payload).is_none() {
                return;
            }
            state
                .connections
                .get_mut(&operation.user_id)
                .and_then(|connection| {
                    if connection.connection_callback_generation != operation.callback_generation
                        || !connection.death_linked
                        || connection.closed
                        || connection.close_pending
                    {
                        return None;
                    }
                    operation
                        .lease_generation
                        .store(connection.lease.generation(), Ordering::Release);
                    connection
                        .pending_start_sessions
                        .insert(generation, operation.response.clone());
                    Some((endpoint_clone(connection), connection.lease))
                })
        };
        let Some((endpoint, lease)) = endpoint_and_lease else {
            let _ = operation.response.try_send(Err(StorageSessionCallFailure::Native(
                "ExternalStorageService startSession binding was replaced".to_owned())));
            return;
        };
        let callback = BnNativeExternalStorageServiceResultCallback::new_binder(
            NativeExternalStorageServiceOperationCallback {
                response: operation.response.clone(),
            },
            BinderFeatures::default(),
        );
        let mut original_write_failure = None;
        let result = endpoint.as_binder().transact(
            IEXTERNAL_STORAGE_SERVICE_START_SESSION_TRANSACTION,
            FLAG_ONEWAY | FLAG_CLEAR_BUF | FLAG_PRIVATE_LOCAL,
            |mut data| {
                let request = lock_unpoisoned(&operation.payload).clone().ok_or(StatusCode::BAD_VALUE)?;
                data.write(&request.session_id)?;
                data.write(&3_i32)?; // FUSE | INDEXABLE, as StorageUserConnection.startSession.
                data.write(&1_i32)?; // The original nonnull typed PFD, then its real body.
                if let Err(original) = request.device_fd.write_to_parcel(&mut data, 0) {
                    original_write_failure = Some(original);
                    // Synchronous lower writer stop only. No IPC is made and this status is
                    // never projected into a replacement error instead of the retained CF.
                    return Err(StatusCode::FAILED_TRANSACTION);
                }
                data.write(&request.upper_path)?;
                data.write(&request.lower_path)?;
                data.write(&1_i32)?;
                data.write(&callback.as_binder())
            },
        );
        if let Some(original) = original_write_failure {
            let _ = operation.response.try_send(Err(StorageSessionCallFailure::Original(original)));
        } else if let Err(error) = result {
            if error == StatusCode::DEAD_OBJECT {
                self.invalidate_connection(
                    operation.user_id,
                    lease,
                    "ExternalStorageService Binder died during startSession",
                    false,
                );
            }
            let _ = operation.response.try_send(Err(StorageSessionCallFailure::Native(format!(
                "IExternalStorageService.startSession transact failed: {error}"
            ))));
        }
    }

    fn attachment_is_current(&self, attachment_generation: u64) -> bool {
        attachment_generation != 0
            && lock_unpoisoned(&self.state).attachment_generation == attachment_generation
    }

    fn next_lease_generation(
        state: &mut NativeExternalStorageSessionResetBinderState,
    ) -> Result<u64, String> {
        if state.next_lease_generation == u64::MAX {
            return Err("ExternalStorageService Binder lease generation is exhausted".to_owned());
        }
        state.next_lease_generation += 1;
        Ok(state.next_lease_generation)
    }

    fn next_operation_generation(
        state: &mut NativeExternalStorageSessionResetBinderState,
    ) -> Result<u64, String> {
        if state.next_operation_generation == u64::MAX {
            return Err("ExternalStorageService operation generation is exhausted".to_owned());
        }
        state.next_operation_generation += 1;
        Ok(state.next_operation_generation)
    }

    fn next_close_generation(
        state: &mut NativeExternalStorageSessionResetBinderState,
    ) -> Result<u64, String> {
        if state.next_close_generation == u64::MAX {
            return Err(
                "ExternalStorageService connection close generation is exhausted".to_owned(),
            );
        }
        state.next_close_generation += 1;
        Ok(state.next_close_generation)
    }

    fn install_connection(
        self: &Arc<Self>,
        request: ExternalStorageServiceConnectionRequest,
    ) -> Result<ExternalStorageServiceConnectionReceipt, String> {
        validate_connection_user_id(request.connection_user_id)?;
        if request.connection_callback_generation == 0 {
            return Err(
                "ExternalStorageService connection callback generation must be non-zero".to_owned(),
            );
        }
        let endpoint = request
            .endpoint
            .into_interface::<dyn NativeExternalStorageService>()
            .map_err(|error| {
                format!(
                    "ExternalStorageService Binder does not implement {}: {error}",
                    IEXTERNAL_STORAGE_SERVICE_DESCRIPTOR
                )
            })?;
        let (lease, replaced) = {
            let mut state = lock_unpoisoned(&self.state);
            if state
                .cancelled_bindings
                .get(&request.connection_user_id)
                .map_or(false, |last| {
                    request.connection_callback_generation <= *last
                })
            {
                return Err(
                    "ExternalStorageService callback belongs to a closed binding".to_owned(),
                );
            }
            if state
                .last_connection_callback_generations
                .get(&request.connection_user_id)
                .map_or(false, |generation| {
                    request.connection_callback_generation <= *generation
                })
            {
                return Err(
                    "ExternalStorageService connection callback generation is replayed or out of order"
                        .to_owned(),
                );
            }
            let lease = ExternalStorageServiceResetLease::for_connection(
                request.connection_user_id,
                Self::next_lease_generation(&mut state)?,
            )?;
            state.last_connection_callback_generations.insert(
                request.connection_user_id,
                request.connection_callback_generation,
            );
            let replaced = state.connections.remove(&request.connection_user_id);
            state.connections.insert(
                request.connection_user_id,
                LiveExternalStorageServiceConnection {
                    connection_callback_generation: request.connection_callback_generation,
                    lease,
                    endpoint: endpoint.clone(),
                    death: None,
                    death_linked: false,
                    close_pending: false,
                    closed: false,
                    pending_end_sessions: BTreeMap::new(),
                    pending_free_cache: BTreeMap::new(),
                    pending_start_sessions: BTreeMap::new(),
                },
            );
            (lease, replaced)
        };

        if let Some(replaced) = replaced {
            release_external_storage_service_connection(
                replaced,
                "ExternalStorageService Binder lease was replaced",
                true,
            );
        }

        let mut retained_death = None;
        if endpoint.as_binder().is_remote() {
            let weak = Arc::downgrade(self);
            let mut death = DeathRecipient::new(move || {
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                // Only cancel transient transport operations. The SAME framework dispatcher
                // already death-links this endpoint and owns the actual ServiceConnection callback.
                let _ = inner.invalidate_connection(
                    request.connection_user_id,
                    lease,
                    "ExternalStorageService Binder died",
                    false,
                );
            });
            let mut endpoint_binder = endpoint.as_binder();
            if let Err(error) = endpoint_binder.link_to_death(&mut death) {
                let _ = self.invalidate_connection(
                    request.connection_user_id,
                    lease,
                    "ExternalStorageService Binder died before linkToDeath completed",
                    true,
                );
                return Err(format!(
                    "linking ExternalStorageService Binder death: {error}"
                ));
            }
            retained_death = Some(death);
        }

        let installed = {
            let mut state = lock_unpoisoned(&self.state);
            match state.connections.get_mut(&request.connection_user_id) {
                Some(connection)
                    if connection.lease == lease
                        && !connection.close_pending
                        && !connection.closed
                        && connection.connection_callback_generation
                            == request.connection_callback_generation =>
                {
                    connection.death = retained_death.take();
                    connection.death_linked = true;
                    true
                }
                _ => false,
            }
        };
        if !installed {
            if let Some(mut death) = retained_death {
                let mut endpoint_binder = endpoint.as_binder();
                let _ = endpoint_binder.unlink_to_death(&mut death);
            }
            return Err(
                "ExternalStorageService Binder was replaced before its death lease became live"
                    .to_owned(),
            );
        }
        // CompletableFuture.thenCompose without an executor runs pending continuations on
        // the thread completing the connection. Never wait for the operation result here.
        let pending = {
            let mut state = lock_unpoisoned(&self.state);
            let mut pending = Vec::new();
            state.deferred_starts.retain(|generation, operation| {
                if operation.user_id == request.connection_user_id
                    && operation.callback_generation <= request.connection_callback_generation
                {
                    pending.push((*generation, Arc::clone(operation)));
                    false
                } else {
                    true
                }
            });
            pending
        };
        for (generation, operation) in pending.into_iter().rev() {
            self.dispatch_start_session(generation, operation);
        }
        let pending = {
            let mut state = lock_unpoisoned(&self.state);
            let mut pending = Vec::new();
            state.deferred_ends.retain(|generation, operation| {
                if operation.user_id == request.connection_user_id
                    && operation.callback_generation == request.connection_callback_generation {
                    pending.push((*generation, Arc::clone(operation)));
                    false
                } else { true }
            });
            pending
        };
        for (generation, operation) in pending {
            self.dispatch_end_session(generation, operation);
        }
        Ok(ExternalStorageServiceConnectionReceipt {
            connection_user_id: request.connection_user_id,
            connection_callback_generation: request.connection_callback_generation,
            lease,
        })
    }

    fn connection_receipt_is_current(
        &self,
        receipt: ExternalStorageServiceConnectionReceipt,
    ) -> bool {
        let state = lock_unpoisoned(&self.state);
        state
            .connections
            .get(&receipt.connection_user_id)
            .map_or(false, |connection| {
                connection.lease == receipt.lease
                    && connection.connection_callback_generation
                        == receipt.connection_callback_generation
                    && connection.death_linked
                    && !connection.closed
                    && !connection.close_pending
            })
    }

    fn invalidate_connection(
        &self,
        connection_user_id: u32,
        lease: ExternalStorageServiceResetLease,
        reason: &str,
        unlink_death: bool,
    ) -> bool {
        let connection = {
            let mut state = lock_unpoisoned(&self.state);
            let matches = state
                .connections
                .get(&connection_user_id)
                .map_or(false, |connection| connection.lease == lease);
            if !matches {
                return false;
            }
            state.connections.remove(&connection_user_id)
        };
        if let Some(connection) = connection {
            {
                let mut state = lock_unpoisoned(&self.state);
                state.deferred_starts.retain(|_, operation| {
                    if operation.user_id == connection_user_id
                        && operation.callback_generation
                            == connection.connection_callback_generation
                    {
                        let _ = operation.response.try_send(Err(StorageSessionCallFailure::Native(reason.to_owned())));
                        false
                    } else {
                        true
                    }
                });
                state.deferred_ends.retain(|_, operation| {
                    if operation.user_id == connection_user_id
                        && operation.callback_generation == connection.connection_callback_generation {
                        let _ = operation.response.try_send(Err(StorageSessionCallFailure::Native(reason.to_owned())));
                        false
                    } else { true }
                });
            }
            release_external_storage_service_connection(connection, reason, unlink_death);
            true
        } else {
            false
        }
    }

    fn remove_pending_end_session(
        &self,
        connection_user_id: u32,
        lease: ExternalStorageServiceResetLease,
        operation_generation: u64,
    ) {
        let mut state = lock_unpoisoned(&self.state);
        let Some(connection) = state.connections.get_mut(&connection_user_id) else {
            return;
        };
        if connection.lease == lease {
            connection
                .pending_end_sessions
                .remove(&operation_generation);
        }
    }

    fn remove_pending_free_cache(
        &self,
        connection_user_id: u32,
        lease: ExternalStorageServiceResetLease,
        operation_generation: u64,
    ) {
        let mut state = lock_unpoisoned(&self.state);
        let Some(connection) = state.connections.get_mut(&connection_user_id) else {
            return;
        };
        if connection.lease == lease {
            connection.pending_free_cache.remove(&operation_generation);
        }
    }

    fn remove_pending_start_session(
        &self,
        user_id: u32,
        lease: ExternalStorageServiceResetLease,
        operation_generation: u64,
    ) {
        let mut state = lock_unpoisoned(&self.state);
        if let Some(connection) = state.connections.get_mut(&user_id) {
            if connection.lease == lease {
                connection
                    .pending_start_sessions
                    .remove(&operation_generation);
            }
        }
    }

    fn lease_is_current(&self, lease: ExternalStorageServiceResetLease) -> bool {
        let Some(connection_user_id) = lease.connection_user_id() else {
            return false;
        };
        let state = lock_unpoisoned(&self.state);
        state
            .connections
            .get(&connection_user_id)
            .map_or(false, |connection| {
                connection.lease == lease
                    && connection.death_linked
                    && !connection.close_pending
                    && !connection.closed
            })
    }
}

fn next_external_storage_session_attachment_generation() -> Result<u64, String> {
    loop {
        let generation =
            NEXT_EXTERNAL_STORAGE_SESSION_ATTACHMENT_GENERATION.load(Ordering::Acquire);
        if generation == 0 || generation == u64::MAX {
            return Err(
                "ExternalStorageService reset attachment generation is exhausted".to_owned(),
            );
        }
        if NEXT_EXTERNAL_STORAGE_SESSION_ATTACHMENT_GENERATION
            .compare_exchange(
                generation,
                generation + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
        {
            return Ok(generation);
        }
    }
}

fn validate_connection_user_id(connection_user_id: u32) -> Result<(), String> {
    if i32::try_from(connection_user_id).is_err() {
        return Err(
            "ExternalStorageService connection user ID exceeds Android's signed range".to_owned(),
        );
    }
    Ok(())
}

fn release_external_storage_service_connection(
    mut connection: LiveExternalStorageServiceConnection,
    reason: &str,
    unlink_death: bool,
) {
    for (_, pending) in std::mem::take(&mut connection.pending_end_sessions) {
        // The callback may already have filled this one-slot channel.  Never block a Binder
        // death/replacement path trying to supersede that result: the waiting Handler will
        // revalidate the lease before accepting the callback receipt.
        let _ = pending.response.try_send(Err(StorageSessionCallFailure::Native(reason.to_owned())));
    }
    for (_, pending) in std::mem::take(&mut connection.pending_free_cache) {
        let _ = pending.response.try_send(Err(StorageSessionCallFailure::Native(reason.to_owned())));
    }
    for (_, response) in std::mem::take(&mut connection.pending_start_sessions) {
        let _ = response.try_send(Err(StorageSessionCallFailure::Native(reason.to_owned())));
    }
    if unlink_death {
        if let Some(mut death) = connection.death.take() {
            let mut endpoint_binder = connection.endpoint.as_binder();
            let _ = endpoint_binder.unlink_to_death(&mut death);
        }
    }
}

impl ExternalStorageSessionResetBinder for NativeExternalStorageSessionResetBinder {
    fn start_session_and_wait(
        &self,
        request: ExternalStorageServiceStartSessionRequest,
    ) -> Result<(), StorageSessionCallFailure> {
        validate_connection_user_id(request.connection_user_id)?;
        if request.connection_callback_generation == 0 {
            return Err(
                "ExternalStorageService startSession has no accepted binding generation".to_owned().into(),
            );
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        let operation = Arc::new(PendingExternalStorageStart {
            user_id: request.connection_user_id,
            callback_generation: request.connection_callback_generation,
            payload: Mutex::new(Some(Arc::new(request))),
            response: sender,
            lease_generation: AtomicU64::new(0),
        });
        let (generation, connected) = {
            let mut state = lock_unpoisoned(&self.inner.state);
            let generation =
                NativeExternalStorageSessionResetBinderInner::next_operation_generation(
                    &mut state,
                )?;
            let connection = state.connections.get(&operation.user_id);
            let connected = connection.map_or(false, |connection| {
                connection.connection_callback_generation == operation.callback_generation
                    && connection.death_linked
                    && !connection.closed
                    && !connection.close_pending
            });
            let stale = match connection {
                Some(connection) => {
                    connection.connection_callback_generation > operation.callback_generation
                        || (connection.connection_callback_generation
                            == operation.callback_generation
                            && (connection.closed || connection.close_pending))
                }
                None => state
                    .last_connection_callback_generations
                    .get(&operation.user_id)
                    .map_or(false, |last| *last >= operation.callback_generation),
            };
            if stale
                || state
                    .cancelled_bindings
                    .get(&operation.user_id)
                    .map_or(false, |last| operation.callback_generation <= *last)
            {
                return Err("ExternalStorageService startSession binding is stale".to_owned().into());
            }
            if !connected {
                state
                    .deferred_starts
                    .insert(generation, Arc::clone(&operation));
            }
            (generation, connected)
        };
        if connected {
            // Already completed future: thenCompose runs the send inline before get(timeout).
            self.inner
                .dispatch_start_session(generation, Arc::clone(&operation));
        }
        let result = receiver
            .recv_timeout(DEFAULT_REMOTE_TIMEOUT)
            .map_err(|error| {
                StorageSessionCallFailure::Native(format!("ExternalStorageService startSession completion failed: {error}"))
            })
            .and_then(|result| result);
        let result = result.map_err(|error| match error {
            StorageSessionCallFailure::Original(original) =>
                StorageSessionCallFailure::Original(future_get_failure(original)),
            other => other,
        });
        // Retire this request root outside the field lock. The callback's canonical PFD is
        // still held and explicitly closed by its own finally, after catch/log/reset as Java.
        let retired = lock_unpoisoned(&operation.payload).take();
        drop(retired);
        lock_unpoisoned(&self.inner.state)
            .deferred_starts
            .remove(&generation);
        let lease_generation = operation.lease_generation.load(Ordering::Acquire);
        if lease_generation != 0 {
            let lease = ExternalStorageServiceResetLease::for_connection(
                operation.user_id,
                lease_generation,
            )?;
            self.inner
                .remove_pending_start_session(operation.user_id, lease, generation);
            result?;
            if !self.inner.lease_is_current(lease) {
                return Err(
                    "ExternalStorageService startSession completed on a stale lease".to_owned().into(),
                );
            }
            Ok(())
        } else {
            result?;
            Err("ExternalStorageService startSession has no completed connection".to_owned().into())
        }
    }

    fn attach_reset_invalidation_sink(
        &self,
        sink: ExternalStorageServiceResetInvalidationSink,
    ) -> Result<(), String> {
        let mut state = lock_unpoisoned(&self.inner.state);
        if state.invalidation_sink.is_some() {
            return Err(
                "ExternalStorageService reset invalidation sink is already attached".to_owned(),
            );
        }
        state.invalidation_sink = Some(sink);
        Ok(())
    }

    fn current_reset_lease(&self) -> Result<ExternalStorageServiceResetLease, String> {
        Err(
            "native ExternalStorageService reset transport requires a per-StorageUserConnection \
             lease"
                .to_owned(),
        )
    }

    fn current_reset_lease_for_connection(
        &self,
        connection_user_id: u32,
    ) -> Result<ExternalStorageServiceResetLease, String> {
        validate_connection_user_id(connection_user_id)?;
        let state = lock_unpoisoned(&self.inner.state);
        let Some(connection) = state.connections.get(&connection_user_id) else {
            return Err(
                "ExternalStorageService has no live connection for the reset user".to_owned(),
            );
        };
        if !connection.death_linked || connection.close_pending || connection.closed {
            return Err(
                "ExternalStorageService connection is not live for the reset user".to_owned(),
            );
        }
        Ok(connection.lease)
    }

    fn reset_lease_is_current(
        &self,
        lease: ExternalStorageServiceResetLease,
    ) -> Result<bool, String> {
        Ok(self.inner.lease_is_current(lease))
    }

    fn end_session_and_wait(
        &self,
        request: ExternalStorageServiceEndSessionRequest,
    ) -> Result<ExternalStorageServiceEndSessionReceipt, StorageSessionCallFailure> {
        validate_external_storage_end_session_request(&request)?;
        let callback_generation = request.connection_callback_generation.ok_or_else(||
            "ExternalStorageService endSession has no accepted binding".to_owned())?;
        let (sender, receiver) = mpsc::sync_channel(1);
        let operation = Arc::new(PendingExternalStorageEnd {
            user_id: request.connection_user_id,
            callback_generation,
            payload: Mutex::new(Some(request.clone())),
            response: sender,
            lease_generation: AtomicU64::new(0),
        });
        let (generation, connected) = {
            let mut state = lock_unpoisoned(&self.inner.state);
            let generation =
                NativeExternalStorageSessionResetBinderInner::next_operation_generation(
                    &mut state)?;
            let connection = state.connections.get(&operation.user_id);
            let connected = connection.map_or(false, |connection|
                connection.connection_callback_generation == callback_generation
                    && connection.death_linked && !connection.closed && !connection.close_pending);
            let stale = state.cancelled_bindings.get(&operation.user_id)
                .map_or(false, |last| callback_generation <= *last)
                || connection.map_or(false, |connection|
                    connection.connection_callback_generation > callback_generation
                        || (connection.connection_callback_generation == callback_generation
                            && (connection.closed || connection.close_pending)));
            if stale {
                return Err("ExternalStorageService endSession binding is closed or replaced".to_owned().into());
            }
            if !connected {
                state.deferred_ends.insert(generation, Arc::clone(&operation));
            }
            (generation, connected)
        };
        if connected {
            self.inner.dispatch_end_session(generation, Arc::clone(&operation));
        }
        let result = receiver.recv_timeout(DEFAULT_REMOTE_TIMEOUT)
            .map_err(|error| StorageSessionCallFailure::Native(format!("ExternalStorageService endSession completion failed: {error}")))
            .and_then(|result| result).map_err(StorageSessionCallFailure::future_get);
        lock_unpoisoned(&operation.payload).take();
        lock_unpoisoned(&self.inner.state).deferred_ends.remove(&generation);
        let lease_generation = operation.lease_generation.load(Ordering::Acquire);
        if lease_generation != 0 {
            self.inner.remove_pending_end_session(operation.user_id,
                ExternalStorageServiceResetLease::for_connection(operation.user_id, lease_generation)?,
                generation);
        }
        result?;
        // The callback future has completed. Death racing *after* that completion does not
        // retroactively fail Java's get(); no endpoint is used after this point.
        ExternalStorageServiceResetLease::for_connection(operation.user_id, lease_generation)?;
        Ok(ExternalStorageServiceEndSessionReceipt::new(&request, lease_generation, callback_generation))
    }

    fn end_session_receipt_is_current(
        &self,
        receipt: &ExternalStorageServiceEndSessionReceipt,
    ) -> Result<bool, String> {
        validate_connection_user_id(receipt.connection_user_id)?;
        Ok(receipt.external_service_lease_generation != 0
            && receipt.connection_callback_generation != 0)
    }

    fn free_cache_and_wait(
        &self,
        request: ExternalStorageServiceFreeCacheRequest,
    ) -> Result<(), StorageSessionCallFailure> {
        validate_external_storage_free_cache_request(&request)?;
        let lease = ExternalStorageServiceResetLease::for_connection(
            request.connection_user_id,
            request.external_service_lease_generation,
        )?;
        let (endpoint, operation_generation, receiver, callback_sender) = {
            let mut state = lock_unpoisoned(&self.inner.state);
            let operation_generation =
                NativeExternalStorageSessionResetBinderInner::next_operation_generation(
                    &mut state,
                )?;
            let Some(connection) = state.connections.get_mut(&request.connection_user_id) else {
                return Err(
                    "ExternalStorageService has no live connection for freeCache".to_owned().into(),
                );
            };
            if connection.lease != lease
                || !connection.death_linked
                || connection.close_pending
                || connection.closed
            {
                return Err("ExternalStorageService freeCache lease is stale".to_owned().into());
            }
            let (sender, receiver) = mpsc::sync_channel(1);
            connection.pending_free_cache.insert(
                operation_generation,
                PendingExternalStorageFreeCache {
                    response: sender.clone(),
                },
            );
            (
                endpoint_clone(connection),
                operation_generation,
                receiver,
                sender,
            )
        };

        let callback = BnNativeExternalStorageServiceResultCallback::new_binder(
            NativeExternalStorageServiceOperationCallback {
                response: callback_sender,
            },
            BinderFeatures::default(),
        );
        let transaction_result = {
            let callback_binder = callback.as_binder();
            endpoint.as_binder().transact(
                IEXTERNAL_STORAGE_SERVICE_FREE_CACHE_TRANSACTION,
                FLAG_ONEWAY | FLAG_CLEAR_BUF | FLAG_PRIVATE_LOCAL,
                |mut data| {
                    data.write(&request.session_id)?;
                    data.write(&request.volume_uuid)?;
                    data.write(&request.bytes)?;
                    data.write(&1_i32)?;
                    data.write(&callback_binder)
                },
            )
        };
        if let Err(error) = transaction_result {
            self.inner.remove_pending_free_cache(
                request.connection_user_id,
                lease,
                operation_generation,
            );
            if error == StatusCode::DEAD_OBJECT {
                let _ = self.inner.invalidate_connection(
                    request.connection_user_id,
                    lease,
                    "ExternalStorageService Binder died during freeCache",
                    false,
                );
            }
            return Err(format!(
                "IExternalStorageService.freeCache transact failed: {error}"
            ).into());
        }

        let callback_result = receiver
            .recv_timeout(DEFAULT_REMOTE_TIMEOUT)
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => {
                    "ExternalStorageService freeCache timed out after 20 seconds".to_owned()
                }
                mpsc::RecvTimeoutError::Disconnected => {
                    "ExternalStorageService freeCache callback channel closed before completion"
                        .to_owned()
                }
            }).map_err(StorageSessionCallFailure::Native)
            .and_then(|result| result.map_err(StorageSessionCallFailure::future_get));
        self.inner.remove_pending_free_cache(
            request.connection_user_id,
            lease,
            operation_generation,
        );
        callback_result?;
        if !self.inner.lease_is_current(lease) {
            return Err("ExternalStorageService freeCache completed on a stale lease".to_owned().into());
        }
        Ok(())
    }

    fn close_user_connection(
        &self,
        request: ExternalStorageServiceCloseConnectionRequest,
    ) -> Result<ExternalStorageServiceCloseConnectionReceipt, CallbackFailure> {
        validate_external_storage_close_connection_request(request).map_err(session_reset_failure)?;
        self.close_active_connection(request.connection_user_id, request.connection_callback_generation)?;
        let close_generation = NativeExternalStorageSessionResetBinderInner::next_close_generation(
            &mut lock_unpoisoned(&self.inner.state)).map_err(session_reset_failure)?;
        let receipt = ExternalStorageServiceCloseConnectionReceipt::with_connection_close_generation(
            request, close_generation);
        lock_unpoisoned(&self.inner.state).completed_closes.insert(request.connection_user_id, receipt);
        Ok(receipt)
    }

    fn close_active_connection(&self, connection_user_id: u32,
        callback_generation: Option<u64>) -> Result<(), CallbackFailure> {
        let request = ExternalStorageServiceCloseConnectionRequest {
            connection_user_id, connection_callback_generation: callback_generation,
        };
        validate_external_storage_close_connection_request(request).map_err(session_reset_failure)?;
        if let Some(generation) = request.connection_callback_generation {
            let attachment_generation = lock_unpoisoned(&self.inner.state).attachment_generation;
            ExternalStorageServiceConnectionSink {
                inner: Arc::downgrade(&self.inner),
                attachment_generation,
            }.binding_closed(request.connection_user_id, generation).map_err(session_reset_failure)?;
        }
        let removed = {
            let mut state = lock_unpoisoned(&self.inner.state);
            if state.connections.get(&request.connection_user_id).map_or(false, |connection|
                Some(connection.connection_callback_generation) != request.connection_callback_generation) {
                return Err(session_reset_failure("ExternalStorageService close names another binding".to_owned()));
            }
            state.connections.remove(&request.connection_user_id)
        };
        if let Some(connection) = removed {
            // ActiveConnection.close cancels the same future/outstanding operations before
            // unbind. Releasing an old endpoint is not a new service-death business message.
            release_external_storage_service_connection(connection,
                "ExternalStorageService connection was closed", true);
        }
        self.inner.closer.close_connection(request)
    }

    fn consume_close_connection_receipt(
        &self,
        receipt: &ExternalStorageServiceCloseConnectionReceipt,
    ) -> Result<bool, String> {
        let mut state = lock_unpoisoned(&self.inner.state);
        let matches = receipt.connection_close_generation != 0
            && state.completed_closes.get(&receipt.connection_user_id) == Some(receipt);
        if matches {
            // The caller retains the exact receipt for its current reset effects. Transport's
            // issuance bookkeeping has no consumer after this check, including later failure.
            state.completed_closes.remove(&receipt.connection_user_id);
        }
        Ok(matches)
    }
}

fn endpoint_clone(
    connection: &LiveExternalStorageServiceConnection,
) -> Strong<dyn NativeExternalStorageService> {
    connection.endpoint.clone()
}

fn validate_external_storage_end_session_request(
    request: &ExternalStorageServiceEndSessionRequest,
) -> Result<(), String> {
    if request.vold_connection_generation == 0 || request.controller_effects_generation == 0 {
        return Err("ExternalStorageService endSession has a zero reset generation".to_owned());
    }
    validate_connection_user_id(request.connection_user_id)?;
    if request.connection_callback_generation == Some(0) {
        return Err("ExternalStorageService endSession has a zero binding generation".to_owned());
    }
    if !valid_session_id(&request.session_id) {
        return Err("invalid ExternalStorageService endSession ID".to_owned());
    }
    Ok(())
}

fn validate_external_storage_free_cache_request(
    request: &ExternalStorageServiceFreeCacheRequest,
) -> Result<(), String> {
    validate_connection_user_id(request.connection_user_id)?;
    if request.external_service_lease_generation == 0 {
        return Err("ExternalStorageService freeCache has a zero Binder lease".to_owned());
    }
    if !valid_session_id(&request.session_id) {
        return Err("invalid ExternalStorageService freeCache session ID".to_owned());
    }
    Ok(())
}

fn validate_external_storage_close_connection_request(
    request: ExternalStorageServiceCloseConnectionRequest,
) -> Result<(), String> {
    validate_connection_user_id(request.connection_user_id)?;
    if request.connection_callback_generation == Some(0) {
        return Err("ExternalStorageService close has a zero binding generation".to_owned());
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ActiveResetEffects {
    vold_connection_generation: u64,
    effects_generation: u64,
    // These record completed close operations, not live-endpoint prerequisites for onReset.
    closed_connections: BTreeMap<u32, ExternalStorageServiceCloseConnectionReceipt>,
    controller_generation: u64,
}

/// The original per-user connection owns both its session set and its callback thread.
/// Removing the last session does not close this connection or replace its Handler identity.
///
/// | Field | Target / relationship / purpose / retirement |
/// |---|---|
/// | sessions | original immutable Session objects / owned map entries, independently loaned to current start/end / original registry and failure text / remove plus last operation |
/// | thread | original per-user HandlerThread / owned / service callbacks / explicit close asks quit, final object releases superclass |
struct StorageUserConnection {
    binding_callback_generation: Mutex<Option<u64>>,
    sessions: Mutex<BTreeMap<String, Arc<StorageSession>>>,
    thread: HandlerThread,
}

/// Original immutable StorageUserConnection.Session, retained from start through remove/end.
/// Its paths are the mount callback inputs, not a later VolumeInfo or mount-state lookup.
struct StorageSession {
    generation: u64,
    session_id: String,
    upper_path: String,
    lower_path: String,
}

impl StorageUserConnection {
    fn new(user_id: u32) -> Result<Self, String> {
        let thread = HandlerThread::start(format!("StorageUserConnectionThread-{user_id}"), 0)
            .map_err(|error| format!("StorageUserConnection thread start failed: {error}"))?;
        Ok(Self {
            binding_callback_generation: Mutex::new(None),
            sessions: Mutex::new(BTreeMap::new()),
            thread,
        })
    }

    fn close_thread(&self) -> Result<(), String> {
        // StorageUserConnection.close calls quit(), not quitSafely or join. Joining from a
        // service-disconnection callback could wait on this very thread.
        self.thread
            .quit(false)
            .map(|_| ())
            .map_err(|error| format!("StorageUserConnection quit failed: {error}"))
    }
}

impl Drop for StorageUserConnection {
    fn drop(&mut self) {
        if let Err(error) = self.close_thread() {
            log::error!("{error}");
        }
    }
}

struct NativeStorageSessionControllerState {
    media_provider: Option<(String, u32)>,
    external_service_component: Option<PackageExternalStorageServiceFacts>,
    controller_invalidated: bool,
    is_resetting: bool,
    controller_generation: u64,
    next_effects_generation: u64,
    next_session_generation: u64,
    active_effects: Option<ActiveResetEffects>,
    connections: BTreeMap<u32, Arc<StorageUserConnection>>,
}

impl Default for NativeStorageSessionControllerState {
    fn default() -> Self {
        Self {
            media_provider: None,
            external_service_component: None,
            controller_invalidated: false,
            is_resetting: false,
            controller_generation: 1,
            next_effects_generation: 0,
            next_session_generation: 0,
            active_effects: None,
            connections: BTreeMap::new(),
        }
    }
}

/// The Storage-owned native replacement for the API-34 reset subset of
/// `StorageSessionController`.
///
/// It owns the actual connection/session set used by reset.  Mount and session-start operations
/// remain outside this batch; they must record their exact registry mutations through
/// [`StorageSessionControllerResetSessionSink`], never synthesize a session from a volume or user.
pub struct NativeStorageSessionControllerResetAdapter {
    // Immutable pre-vold boot selection only; never an ExternalStorageService readiness fact.
    core_diagnostic_defer_user0_sessions: bool,
    binding: Arc<dyn ExternalStorageServiceBindingSource>,
    packages: Arc<dyn PackageExternalStorageServiceFactsSource>,
    commands: TypedHandler<StorageVoldCommand>,
    bridge: Arc<VoldObserverBridge>,
    external_service: Arc<dyn ExternalStorageSessionResetBinder>,
    reset_failure_killer: Arc<dyn ExternalStorageServiceResetFailureKiller>,
    state: Mutex<NativeStorageSessionControllerState>,
}

/// Narrow session-registry ingress for the real Storage mount/session lifecycle.
///
/// The lifecycle owner records a session immediately after the equivalent
/// `StorageUserConnection` registry mutation.  It must not derive a session from a volume,
/// mounted-user set, or a successful Binder reply: API 34 retains the registry entry before the
/// asynchronous ExternalStorageService start completes.
#[derive(Clone)]
pub struct StorageSessionControllerResetSessionSink {
    controller: Weak<NativeStorageSessionControllerResetAdapter>,
    core_diagnostic_defer_user0_sessions: bool,
}

fn volume_uses_external_storage_service(volume_type: i32, mount_flags: i32) -> bool {
    volume_type == 2 || volume_type == 5 || (volume_type == 0 && mount_flags & (2 | 4) != 0)
}

fn report_core_external_storage_deferral(operation: &str) {
    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
        "StorageSessionController", &format!(
            "CORE DIAGNOSTIC User0: ExternalStorageService session chain NOT_IMPLEMENTED/DEFERRED ({operation}); no session/bind/start/end or external volume/FUSE readiness; NOT normal product or completed external storage"));
}

/// Concrete throw-site fact, not a Throwable class-name classifier.
pub(crate) enum StorageSessionUnlockFailure {
    /// Only a successful original ExternalStorageServiceException constructor takes this arm.
    Exception { original: native_framework::native_handler_runtime::CallbackFailure, message: String },
    /// Constructor Error or an unknown Native boundary never enters catch(Exception).
    Failure(native_framework::native_handler_runtime::CallbackFailure),
    /// Unwrapped original call failure. Only the real consumer's own catch may select it.
    Original(native_framework::native_handler_runtime::CallbackFailure),
}

fn external_storage_service_exception(message: String) -> StorageSessionUnlockFailure {
    match native_framework::native_throwable_sdk::exception_message(
        Some(&message.to_utf16_vec()),
        Some("com.android.server.storage.StorageSessionController$ExternalStorageServiceException")) {
        Ok(original) => StorageSessionUnlockFailure::Exception {
            original: original.into_callback_failure(), message },
        Err(failure) => StorageSessionUnlockFailure::Failure(failure),
    }
}

fn session_exception(operation: &str, session: &StorageSession, original: &CallbackFailure)
    -> Result<CallbackFailure, CallbackFailure> {
    // Only a concrete Exception producer reaches this catch. Keep its same independent
    // cause lease; unavailable metadata must not become a fabricated Throwable/cause.
    let message = format!("Failed to {operation} session: [SessionId: {}. UpperPath: {}. LowerPath: {}]",
        session.session_id, session.upper_path, session.lower_path)
        .to_utf16_vec();
    operation_exception(&message, original)
}
fn operation_exception(message: &[u16], original: &CallbackFailure)
    -> Result<CallbackFailure, CallbackFailure> {
    let cause = native_framework::native_throwable_sdk::retained_cause(original)
        .ok_or_else(|| original.clone())?;
    let result = unsafe { native_core_oj::native_throwable_text::exception_message_cause(
        Some(message),
        Some("com.android.server.storage.StorageSessionController$ExternalStorageServiceException"),
        cause) };
    let constructed = result.failure.is_null();
    // The existing adapter adopts exactly one constructor object or failure capsule.
    // Constructor Error/opaque bypass SSC's Exception catch, even with a valid inner cause.
    let failure = unsafe { native_framework::native_throwable_sdk::constructor_failure(result) };
    if constructed { Ok(failure) } else { Err(failure) }
}
fn end_session_exception(session: &StorageSession, original: &CallbackFailure)
    -> Result<CallbackFailure, CallbackFailure> {
    session_exception("end", session, original)
}

/// Fields read from the retained VolumeInfo by the real IVoldMountCallback, plus its owned FD.
/// This is an operation input, not another volume registry or a mounted/readiness receipt.
pub struct StorageSessionVolumeMount {
    /// Original VolumeInfo type.
    pub volume_type: i32,
    /// Original VolumeInfo mount flags, including separate read/write visibility bits.
    pub mount_flags: i32,
    /// Original signed mount user, before UserManager's connection-user selection.
    pub mount_user_id: i32,
    /// Original VolumeInfo ID.
    pub session_id: String,
    /// Same canonical callback PFD; both original finally paths close its same FD.
    pub device_fd: MountDescriptor,
    /// VolumeInfo.path set by onVolumeChecking, before getPath().getPath.
    pub upper_path: Option<String>,
    /// VolumeInfo.internalPath set by onVolumeChecking.
    pub lower_path: Option<String>,
}

/// Owner-backed receipt for the exact API-34 `StorageUserConnection.mSessions.put()` mutation.
///
/// A successful ExternalStorageService `startSession` reply is intentionally not required: Java
/// inserts this entry before it starts the asynchronous service call.  The receipt therefore
/// proves only the registry fact needed by reset and can never stand in for a mounted volume,
/// user-zero default, or ExternalStorageService completion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StorageSessionControllerSessionReceipt {
    controller_generation: u64,
    session_generation: u64,
    connection_user_id: u32,
    session_id: String,
}

impl StorageSessionControllerSessionReceipt {
    pub fn connection_user_id(&self) -> u32 {
        self.connection_user_id
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }
}

/// Controller-lifecycle ingress for the host that replaces or destroys the controller authority.
/// It posts to Storage's Handler and makes every outstanding reset receipt stale.
#[derive(Clone)]
pub struct StorageSessionControllerResetInvalidationSink {
    commands: TypedHandler<StorageVoldCommand>,
    controller: Weak<NativeStorageSessionControllerResetAdapter>,
}

/// Native controller plus its two Storage-owned lifecycle ingress handles.
pub struct NativeStorageSessionControllerResetAttachment {
    pub adapter: Arc<dyn StorageSessionControllerResetAdapter>,
    pub free_cache: Arc<dyn StorageManagerFreeCache>,
    pub session_sink: StorageSessionControllerResetSessionSink,
    pub invalidation_sink: StorageSessionControllerResetInvalidationSink,
}

/// API-34 `StorageManagerInternal.freeCache` backed by the one live
/// `StorageSessionController` authority.
///
/// The LocalServices method is best effort: `StorageManagerService` catches and logs the first
/// `ExternalStorageServiceException` instead of exposing it to PackageManager. Each underlying
/// session call remains synchronous and failure-closed in the concrete controller.
pub trait StorageManagerFreeCache: Send + Sync + 'static {
    fn free_cache(&self, volume_uuid: Option<&str>, bytes: i64) -> Result<(), CallbackFailure>;
}

impl NativeStorageSessionControllerResetAdapter {
    fn connect_if_needed(&self, connection_user_id: u32,
        connection: &StorageUserConnection, component: Option<PackageExternalStorageServiceFacts>)
        -> Result<u64, StorageSessionUnlockFailure> {
        // The component query precedes ActiveConnection.mLock even when an existing future
        // may be reused. It is the one component published by onUnlockUser, not a new lookup.
        let component = component.ok_or_else(|| external_storage_service_exception(format!(
                "Not ready to bind to the ExternalStorageService for user {connection_user_id}")))?;
        let mut generation = lock_unpoisoned(&connection.binding_callback_generation);
        if let Some(generation) = *generation {
            return Ok(generation);
        }
        let accepted = self.binding.bind_connection(connection_user_id, &component,
            &connection.thread.thread_handler().map_err(StorageSessionUnlockFailure::Original)?).map_err(|original| {
                if native_framework::native_throwable_sdk::is_exception(&original) {
                    StorageSessionUnlockFailure::Exception { original,
                        message: format!("Failed to bind to the ExternalStorageService for user {connection_user_id}") }
                } else { StorageSessionUnlockFailure::Failure(original) }
            })?.ok_or_else(|| external_storage_service_exception(format!(
                "Failed to bind to the ExternalStorageService for user {connection_user_id}")))?;
        if accepted == 0 {
            return Err(StorageSessionUnlockFailure::Failure(session_reset_failure(
                "ExternalStorageService binding has zero generation".to_owned())));
        }
        *generation = Some(accepted);
        Ok(accepted)
    }

    pub(crate) fn attach(
        commands: TypedHandler<StorageVoldCommand>,
        bridge: Arc<VoldObserverBridge>,
        external_service: Arc<dyn ExternalStorageSessionResetBinder>,
        reset_failure_killer: Arc<dyn ExternalStorageServiceResetFailureKiller>,
        packages: Arc<dyn PackageExternalStorageServiceFactsSource>,
        binding: Arc<dyn ExternalStorageServiceBindingSource>,
    ) -> Result<NativeStorageSessionControllerResetAttachment, String> {
        // Same existing immutable boot keys, order and default-false selection as SystemServer.
        // Read both even if the first is true; a failed property read is not a permissive opt-in.
        let integration = rustutils::system_properties::read_bool(
            "ro.boot.native_core_diagnostic_ams_ready", false)
            .map_err(|error| format!("Storage core diagnostic AMS-ready property failed: {error}"))?;
        let core = rustutils::system_properties::read_bool("ro.boot.native_core_diagnostic", false)
            .map_err(|error| format!("Storage core diagnostic property failed: {error}"))?;
        let core_diagnostic_defer_user0_sessions = integration || core;
        if core_diagnostic_defer_user0_sessions {
            report_core_external_storage_deferral("pre-vold selection; real private storage/user/key/vold/storaged work retained");
        }
        let controller = Arc::new(Self {
            core_diagnostic_defer_user0_sessions,
            binding,
            packages,
            commands: commands.clone(),
            bridge,
            external_service: Arc::clone(&external_service),
            reset_failure_killer,
            state: Mutex::new(NativeStorageSessionControllerState::default()),
        });
        external_service.attach_reset_invalidation_sink(
            ExternalStorageServiceResetInvalidationSink {
                controller: Arc::downgrade(&controller),
            },
        )?;
        Ok(NativeStorageSessionControllerResetAttachment {
            adapter: controller.clone(),
            free_cache: controller.clone(),
            session_sink: StorageSessionControllerResetSessionSink {
                controller: Arc::downgrade(&controller),
                core_diagnostic_defer_user0_sessions,
            },
            invalidation_sink: StorageSessionControllerResetInvalidationSink {
                commands,
                controller: Arc::downgrade(&controller),
            },
        })
    }

    fn require_handler(&self) -> Result<(), String> {
        if self.commands.handler().is_current_thread() {
            Ok(())
        } else {
            Err("StorageSessionController reset must run on StorageManager's Handler".to_owned())
        }
    }

    fn free_external_storage_cache(
        &self,
        volume_uuid: Option<&str>,
        bytes: i64,
    ) -> Result<(), StorageSessionCallFailure> {
        // StorageSessionController.freeCache holds mLock while walking the SparseArray and each
        // StorageUserConnection holds mSessionsLock while waiting for every callback. The one
        // controller lock and each connection's separate sessions lock retain that order;
        // Binder callback/death transport use their own locks.
        let state = lock_unpoisoned(&self.state);
        if state.controller_invalidated {
            return Err("StorageSessionController authority is invalidated".to_owned().into());
        }
        for (connection_user_id, connection) in &state.connections {
            let sessions = lock_unpoisoned(&connection.sessions);
            // Java never connects an empty StorageUserConnection merely to free cache: its
            // session loop is empty. Preserve that before requiring a live Binder lease.
            if sessions.is_empty() {
                continue;
            }
            let lease = self
                .external_service
                .current_reset_lease_for_connection(*connection_user_id)?;
            if lease.connection_user_id() != Some(*connection_user_id) {
                return Err(
                    "ExternalStorageService returned a lease for another StorageUserConnection"
                        .to_owned().into(),
                );
            }
            self.require_service_lease_current(lease)?;
            for session_id in sessions.keys() {
                self.external_service.free_cache_and_wait(
                    ExternalStorageServiceFreeCacheRequest {
                        connection_user_id: *connection_user_id,
                        external_service_lease_generation: lease.generation(),
                        session_id: session_id.clone(),
                        volume_uuid: volume_uuid.map(str::to_owned),
                        bytes,
                    },
                ).map_err(|error| match error {
                    StorageSessionCallFailure::Original(original) => {
                        if !native_framework::native_throwable_sdk::is_exception(&original) {
                            return StorageSessionCallFailure::Original(original);
                        }
                        let message = format!("Failed to free {bytes} bytes for volumeUuid : {}",
                            volume_uuid.unwrap_or("null")).to_utf16_vec();
                        match operation_exception(&message, &original) {
                            Ok(wrapper) => StorageSessionCallFailure::ExternalStorage(wrapper),
                            Err(failure) => StorageSessionCallFailure::Original(failure),
                        }
                    }
                    other => other,
                })?;
            }
        }
        Ok(())
    }

    fn next_effects_generation(
        state: &mut NativeStorageSessionControllerState,
    ) -> Result<u64, String> {
        if state.next_effects_generation == u64::MAX {
            return Err("StorageSessionController effects generation is exhausted".to_owned());
        }
        state.next_effects_generation += 1;
        Ok(state.next_effects_generation)
    }

    fn next_session_generation(
        state: &mut NativeStorageSessionControllerState,
    ) -> Result<u64, String> {
        if state.next_session_generation == u64::MAX {
            return Err("StorageSessionController session generation is exhausted".to_owned());
        }
        state.next_session_generation += 1;
        Ok(state.next_session_generation)
    }

    fn bump_controller_generation(
        state: &mut NativeStorageSessionControllerState,
    ) -> Result<(), String> {
        state.active_effects = None;
        if state.controller_generation == u64::MAX {
            state.controller_invalidated = true;
            return Err("StorageSessionController generation is exhausted".to_owned());
        }
        state.controller_generation += 1;
        Ok(())
    }

    fn invalidate_effects_if_current(&self, effects: &ActiveResetEffects) {
        let mut state = lock_unpoisoned(&self.state);
        if state.active_effects.as_ref() == Some(effects) {
            state.is_resetting = false;
            let _ = Self::bump_controller_generation(&mut state);
        }
    }

    fn abort_reset(&self) {
        let mut state = lock_unpoisoned(&self.state);
        state.is_resetting = false;
        let _ = Self::bump_controller_generation(&mut state);
    }

    fn require_vold_current(&self, generation: u64) -> Result<(), String> {
        match self.bridge.is_current_generation(generation) {
            Ok(true) => Ok(()),
            Ok(false) => Err("StorageSessionController IVold generation is stale".to_owned()),
            Err(error) => Err(bridge_error(
                "read StorageSessionController IVold generation",
                error,
            )),
        }
    }

    fn require_service_lease_current(
        &self,
        lease: ExternalStorageServiceResetLease,
    ) -> Result<(), String> {
        if self.external_service.reset_lease_is_current(lease)? {
            Ok(())
        } else {
            Err("ExternalStorageService Binder lease is stale".to_owned())
        }
    }

    fn require_reset_effects_current(
        &self,
        effects: &ActiveResetEffects,
    ) -> Result<(), String> {
        let state = lock_unpoisoned(&self.state);
        if state.controller_invalidated || state.active_effects.as_ref() != Some(effects) {
            return Err("StorageSessionController reset authority changed".to_owned());
        }
        // onReset has finished using each endpoint before closing it. A later Binder death or
        // another connection must not retroactively invalidate that completed Android effect.
        Ok(())
    }

    fn record_closed_connection_receipt(
        &self,
        effects: &mut ActiveResetEffects,
        receipt: ExternalStorageServiceCloseConnectionReceipt,
        connection: &StorageUserConnection,
    ) -> Result<(), String> {
        let connection_user_id = receipt.connection_user_id;
        // Original StorageUserConnection.close: ActiveConnection.close precedes quit().
        connection.close_thread()?;
        let mut state = lock_unpoisoned(&self.state);
        if state.active_effects.as_ref() != Some(effects) {
            return Err(
                "StorageSessionController reset was invalidated before close receipt".to_owned(),
            );
        }
        if effects
            .closed_connections
            .insert(connection_user_id, receipt)
            .is_some()
        {
            return Err(
                "StorageSessionController connection was closed twice during reset".to_owned(),
            );
        }
        state.active_effects = Some(effects.clone());
        Ok(())
    }

    /// Mirrors `StorageUserConnection.removeSessionAndWait`: after vold has been asked to
    /// unmount the session, remove the authoritative registry entry *before* issuing the remote
    /// `endSession` call.  A failed endSession does not restore the entry in Java, so neither may
    /// this native reset path.  The empty connection itself remains until the final onReset
    /// clear, matching `StorageSessionController.mConnections`.
    fn remove_session_for_reset(
        &self,
        effects: &ActiveResetEffects,
        connection: &StorageUserConnection,
        session_id: &str,
    ) -> Result<Option<Arc<StorageSession>>, String> {
        self.require_handler()?;
        let state = lock_unpoisoned(&self.state);
        if state.controller_invalidated
            || !state.is_resetting
            || state.active_effects.as_ref() != Some(effects)
        {
            return Err(
                "StorageSessionController reset was invalidated before session removal".to_owned(),
            );
        }
        drop(state);
        Ok(lock_unpoisoned(&connection.sessions).remove(session_id))
    }

    fn validate_end_session_receipt(
        receipt: &ExternalStorageServiceEndSessionReceipt,
        request: &ExternalStorageServiceEndSessionRequest,
    ) -> Result<(), String> {
        if receipt.vold_connection_generation != request.vold_connection_generation
            || receipt.controller_effects_generation != request.controller_effects_generation
            || Some(receipt.connection_callback_generation)
                != request.connection_callback_generation
            || receipt.connection_user_id != request.connection_user_id
            || receipt.session_id != request.session_id
        {
            return Err(
                "ExternalStorageService endSession receipt does not match its request".to_owned(),
            );
        }
        Ok(())
    }

    fn validate_close_connection_receipt(
        receipt: ExternalStorageServiceCloseConnectionReceipt,
        request: ExternalStorageServiceCloseConnectionRequest,
    ) -> Result<(), String> {
        if receipt.connection_callback_generation
                != request.connection_callback_generation
            || receipt.connection_user_id != request.connection_user_id
        {
            return Err(
                "ExternalStorageService close-connection receipt does not match its request"
                    .to_owned(),
            );
        }
        Ok(())
    }

    fn record_session_started(
        &self,
        connection_user_id: u32,
        session_id: String,
        upper_path: String,
        lower_path: String,
    ) -> Result<StorageSessionControllerSessionReceipt, String> {
        Self::record_session_started_locked(
            &mut lock_unpoisoned(&self.state),
            connection_user_id,
            session_id,
            upper_path,
            lower_path,
        )
    }

    fn record_session_started_locked(
        state: &mut NativeStorageSessionControllerState,
        connection_user_id: u32,
        session_id: String,
        upper_path: String,
        lower_path: String,
    ) -> Result<StorageSessionControllerSessionReceipt, String> {
        if i32::try_from(connection_user_id).is_err() {
            return Err(
                "StorageSessionController connection user ID exceeds Android's signed range"
                    .to_owned(),
            );
        }
        if !valid_session_id(&session_id) {
            return Err("invalid StorageSessionController session ID".to_owned());
        }
        if state.controller_invalidated {
            return Err("StorageSessionController authority is invalidated".to_owned());
        }
        if state.is_resetting {
            return Err("StorageSessionController is resetting".to_owned());
        }
        let controller_generation = state.controller_generation;
        let session_generation = Self::next_session_generation(state)?;
        if let std::collections::btree_map::Entry::Vacant(entry) =
            state.connections.entry(connection_user_id)
        {
            entry.insert(Arc::new(StorageUserConnection::new(connection_user_id)?));
        }
        let mut sessions = lock_unpoisoned(&state
            .connections
            .get_mut(&connection_user_id)
            .expect("connection was inserted")
            .sessions);
        if sessions.contains_key(&session_id) {
            return Err("StorageSessionController session is already registered".to_owned());
        }
        sessions.insert(session_id.clone(), Arc::new(StorageSession {
            generation: session_generation, session_id: session_id.clone(), upper_path, lower_path,
        }));
        // A session transition does not replace the controller authority or invalidate an
        // already-completed onReset receipt.  API 34's mConnections is mutable independently of
        // mIsResetting; only reset cancellation, controller replacement, or Binder lease loss
        // invalidates reset effects.
        Ok(StorageSessionControllerSessionReceipt {
            controller_generation,
            session_generation,
            connection_user_id,
            session_id,
        })
    }

    fn record_session_removed(
        &self,
        connection_user_id: u32,
        session_id: String,
    ) -> Result<(), String> {
        if i32::try_from(connection_user_id).is_err() {
            return Err(
                "StorageSessionController connection user ID exceeds Android's signed range"
                    .to_owned(),
            );
        }
        if !valid_session_id(&session_id) {
            return Err("invalid StorageSessionController session ID".to_owned());
        }
        let mut state = lock_unpoisoned(&self.state);
        if state.controller_invalidated {
            return Err("StorageSessionController authority is invalidated".to_owned());
        }
        if state.is_resetting {
            return Err("StorageSessionController is resetting".to_owned());
        }
        let Some(sessions) = state.connections.get_mut(&connection_user_id) else {
            return Err("StorageSessionController connection has no registered session".to_owned());
        };
        if lock_unpoisoned(&sessions.sessions).remove(&session_id).is_none() {
            return Err("StorageSessionController session is not registered".to_owned());
        }
        // Keep an empty connection.  API 34's onVolumeRemove removes a session but retains the
        // StorageUserConnection, and onReset later closes that connection even when it has no
        // remaining session IDs.
        Ok(())
    }

    fn session_receipt_is_current(
        &self,
        receipt: &StorageSessionControllerSessionReceipt,
    ) -> Result<bool, String> {
        let state = lock_unpoisoned(&self.state);
        if state.controller_invalidated
            || state.is_resetting
            || state.controller_generation != receipt.controller_generation
        {
            return Ok(false);
        }
        Ok(state
            .connections
            .get(&receipt.connection_user_id)
            .and_then(|connection| lock_unpoisoned(&connection.sessions).get(&receipt.session_id)
                .map(|session| session.generation))
            .map_or(false, |generation| {
                generation == receipt.session_generation
            }))
    }

    fn post_connection_lost(self: &Arc<Self>, user_id: u32, generation: u64) -> Result<(), CallbackFailure> {
        let connection = lock_unpoisoned(&self.state).connections.get(&user_id).cloned();
        let Some(connection) = connection else { return Ok(()); };
        let handler = connection.thread.thread_handler()?;
        let controller = Arc::clone(self);
        // The original ServiceConnection dispatcher uses this per-user callback Handler,
        // not StorageManager's reset Handler. The queue pins the same connection/controller;
        // cancellation/quit releases those roots without a permanent dispatcher backedge.
        let work = move || {
            let mut binding = lock_unpoisoned(&connection.binding_callback_generation);
            if *binding != Some(generation) { return Ok(()); }
            *binding = None;
            drop(binding);
            controller.external_service.close_active_connection(user_id, Some(generation))?;
            // resetUserSessions checks the same sessions object after close. An empty/explicitly
            // stopped user never triggers a reset; a nonempty one posts the existing H_RESET.
            let sessions = lock_unpoisoned(&connection.sessions);
            if !sessions.is_empty() {
                match controller.commands.send(StorageVoldCommand::MountFailureReset,
                    MessageOptions { what: H_RESET, ..MessageOptions::default() }) {
                    Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => (),
                    Err(error) => return Err(native_framework::native_handler_runtime::CallbackFailure::new(error)),
                }
            }
            Ok(())
        };
        // An actual ServiceConnection callback is already on this exact Handler: preserve
        // its synchronous close -> resetUserSessions order without a second queue hop.
        if handler.is_current_thread() { return work(); }
        let result = HandlerExecutor::new(&handler).execute_fallible(work);
        match result {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(crate) fn invalidate_controller_on_handler(&self) -> Option<u64> {
        if self.require_handler().is_err() {
            return None;
        }
        let mut state = lock_unpoisoned(&self.state);
        if state.controller_invalidated {
            return None;
        }
        let invalidated_generation = state
            .active_effects
            .as_ref()
            .map(|effects| effects.vold_connection_generation);
        state.controller_invalidated = true;
        state.is_resetting = false;
        state.active_effects = None;
        invalidated_generation
    }
}

impl StorageManagerFreeCache for NativeStorageSessionControllerResetAdapter {
    fn free_cache(&self, volume_uuid: Option<&str>, bytes: i64) -> Result<(), CallbackFailure> {
        let original = match self.free_external_storage_cache(volume_uuid, bytes) {
            Ok(()) => return Ok(()),
            Err(StorageSessionCallFailure::Original(original)) => return Err(original),
            Err(StorageSessionCallFailure::ExternalStorage(original)) => original,
            Err(StorageSessionCallFailure::Native(message)) => match external_storage_service_exception(message) {
                StorageSessionUnlockFailure::Exception { original, .. } => original,
                StorageSessionUnlockFailure::Failure(original) | StorageSessionUnlockFailure::Original(original) => return Err(original),
            },
        };
        // Original LocalService catches only ExternalStorageServiceException, logs its
        // complete cause chain, then permits PackageManager to continue. Error/unknown
        // and the Log operation's own failure take their real exceptional caller exit.
        let readout = native_framework::native_throwable_sdk::borrowed_readout(&original)
            .ok_or_else(|| original.clone())?;
        unsafe { native_framework::native_log_output::write_exception_utf16(
            native_framework::native_log_output::MAIN, 6, &"StorageManagerService".to_utf16_vec(),
            &format!("Failed to free cache of vol : {}", volume_uuid.unwrap_or("null")).to_utf16_vec(), readout) }
            .map(|_| ()).map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)
    }
}

impl StorageSessionControllerResetAdapter for NativeStorageSessionControllerResetAdapter {
    fn on_reset(
        &self,
        request: StorageSessionControllerResetRequest,
        handler_cancellation: StorageSessionControllerResetHandlerCancellation,
    ) -> Result<StorageSessionControllerResetReceipt, CallbackFailure> {
        self.require_handler().map_err(session_reset_failure)?;
        if request.vold_connection_generation == 0 {
            return Err(session_reset_failure("StorageSessionController reset has a zero IVold generation".to_owned()));
        }
        self.require_vold_current(request.vold_connection_generation).map_err(session_reset_failure)?;
        let sessions = {
            let mut state = lock_unpoisoned(&self.state);
            if state.controller_invalidated {
                return Err(session_reset_failure("StorageSessionController authority is invalidated".to_owned()));
            }
            if state.is_resetting {
                // API-34's shouldHandle(null) rejects a nested reset.  Do not turn that branch
                // into a synthetic reset receipt, because Storage is about to issue IVold.reset.
                return Err(session_reset_failure("StorageSessionController reset is already in progress".to_owned()));
            }
            // onVolumeMount registers on its Binder caller, not this Handler. AOSP sets
            // mIsResetting and copies mConnections under the same mLock: otherwise a mount can
            // register after this snapshot and be silently discarded by the final clear.
            state.is_resetting = true;
            state
                .connections
                .iter()
                .map(|(user_id, connection)| (*user_id, Arc::clone(connection)))
                .collect::<Vec<_>>()
        };

        let mut original_failure = None;
        if self.core_diagnostic_defer_user0_sessions {
            // Actual mount admission below never creates a User0 session in this profile.
            // Still execute the original reset of the SAME admitted connections, Runnable and
            // local state. An empty reset is not a synthetic external-service close/ready proof;
            // non-deferred users retain all of their real normal/error/close operations.
            report_core_external_storage_deferral("reset retains original local/Handler cleanup and real vold/user/storaged replay, not external-session completion");
        }
        let reset_result = (|| {
            let mut effects = {
                let mut state = lock_unpoisoned(&self.state);
                if state.controller_invalidated {
                    return Err("StorageSessionController authority is invalidated".to_owned());
                }
                if !state.is_resetting {
                    return Err(
                        "StorageSessionController reset was cancelled during preparation"
                            .to_owned(),
                    );
                }
                let effects_generation = Self::next_effects_generation(&mut state)?;
                let effects = ActiveResetEffects {
                    vold_connection_generation: request.vold_connection_generation,
                    effects_generation,
                    closed_connections: BTreeMap::new(),
                    controller_generation: state.controller_generation,
                };
                // Controller identity protects this invocation. Actual endpoint leases protect
                // individual IPCs only; an unconnected ActiveConnection is a valid reset input.
                state.active_effects = Some(effects.clone());
                effects
            };

            for (connection_user_id, connection) in sessions {
                self.require_reset_effects_current(&effects)?;
                let session_ids = lock_unpoisoned(&connection.sessions).keys()
                    .cloned().collect::<Vec<_>>();
                for session_id in session_ids {
                    // StorageSessionController logs and continues on a live IVold unmount error.
                    // A dead/replaced IVold is different: it invalidates this exact reset.
                    if let Err(error) = self
                        .bridge
                        .unmount(request.vold_connection_generation, &session_id)
                    {
                        self.require_vold_current(request.vold_connection_generation)
                            .map_err(|_| {
                                bridge_error("StorageSessionController IVold.unmount", error)
                            })?;
                    }
                    let Some(session) = self.remove_session_for_reset(&effects, &connection, &session_id)? else {
                        continue; // original removeSessionAndWait: already removed is legal.
                    };
                    let media_provider = lock_unpoisoned(&self.state).media_provider.clone();
                    let mut end_request = ExternalStorageServiceEndSessionRequest {
                        vold_connection_generation: request.vold_connection_generation,
                        controller_effects_generation: effects.effects_generation,
                        connection_callback_generation: None,
                        connection_user_id,
                        session_id,
                        package_name: media_provider.as_ref().map(|(package, _)| package.clone()),
                        package_app_id: media_provider.map_or(-1, |(_, app_id)| app_id as i32),
                    };
                    // endSession uses the same lazy future as startSession. Failure to bind is
                    // an end failure too: kill/close below do not demand onServiceConnected.
                    let component = lock_unpoisoned(&self.state).external_service_component.clone();
                    let binding_result = self.connect_if_needed(connection_user_id, &connection, component);
                    let mut end_exception = None;
                    let end_result = match binding_result {
                        Ok(generation) => {
                            end_request.connection_callback_generation = Some(generation);
                            self.external_service.end_session_and_wait(end_request.clone())
                        }
                        Err(StorageSessionUnlockFailure::Exception { original, message }) => {
                            end_exception = Some(match end_session_exception(&session, &original) {
                                Ok(wrapper) => wrapper,
                                Err(failure) => {
                                    original_failure = Some(failure);
                                    return Err("ExternalStorageServiceException construction failed".to_owned());
                                }
                            });
                            Err(StorageSessionCallFailure::Native(message))
                        }
                        Err(StorageSessionUnlockFailure::Failure(failure))
                            | Err(StorageSessionUnlockFailure::Original(failure)) => {
                            original_failure = Some(failure);
                            return Err("StorageUserConnection connectIfNeeded failed".to_owned());
                        }
                    }
                        .and_then(|end_receipt| {
                            Self::validate_end_session_receipt(&end_receipt, &end_request)?;
                            if self
                                .external_service
                                .end_session_receipt_is_current(&end_receipt)?
                            {
                                Ok(())
                            } else {
                                Err("ExternalStorageService endSession receipt is stale".to_owned().into())
                            }
                        });
                    if let Err(error) = end_result {
                        let original = match error {
                            StorageSessionCallFailure::Original(original) => {
                                if !native_framework::native_throwable_sdk::is_exception(&original) {
                                    original_failure = Some(original);
                                    return Err("StorageUserConnection endSession failed".to_owned());
                                }
                                match end_session_exception(&session, &original) {
                                    Ok(wrapper) => wrapper,
                                    Err(failure) => { original_failure = Some(failure);
                                        return Err("ExternalStorageServiceException construction failed".to_owned()); }
                                }
                            }
                            StorageSessionCallFailure::ExternalStorage(original) => original,
                            StorageSessionCallFailure::Native(message) => match end_exception {
                            Some(original) => original,
                            None => match external_storage_service_exception(message) {
                                StorageSessionUnlockFailure::Exception { original, .. } => original,
                                StorageSessionUnlockFailure::Failure(failure)
                                    | StorageSessionUnlockFailure::Original(failure) => {
                                    original_failure = Some(failure);
                                    return Err("ExternalStorageServiceException construction failed".to_owned());
                                }
                            }
                        },
                        };
                        let log_result = native_framework::native_throwable_sdk::borrowed_readout(&original)
                            .ok_or_else(|| original.clone()).and_then(|readout| unsafe {
                                native_framework::native_log_output::write_exception_utf16(
                                    native_framework::native_log_output::SYSTEM, 6,
                                    &"StorageSessionController".to_utf16_vec(),
                                    &format!("Failed to exit session: {}. Killing MediaProvider...", end_request.session_id)
                                        .to_utf16_vec(), readout)
                                    .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)
                            });
                        if let Err(failure) = log_result {
                            original_failure = Some(failure);
                            return Err("StorageSessionController end failure log failed".to_owned());
                        }
                        // API-34 treats every failed confirmation as unsafe, requests the exact
                        // connection-user kill, breaks this connection's session loop, and still
                        // closes the connection below.  killApplication failure is logged and
                        // ignored in Java, so this best-effort authority must not replace close.
                        let _ = self
                            .reset_failure_killer
                            .kill_after_end_session_failure(&end_request);
                        break;
                    }
                    self.require_vold_current(request.vold_connection_generation)?;
                }
                let close_request = ExternalStorageServiceCloseConnectionRequest {
                    connection_callback_generation:
                        *lock_unpoisoned(&connection.binding_callback_generation),
                    connection_user_id,
                };
                let close_receipt = match self.external_service.close_user_connection(close_request) {
                    Ok(receipt) => receipt,
                    Err(failure) => {
                        original_failure = Some(failure);
                        return Err("StorageUserConnection.close failed".to_owned());
                    }
                };
                Self::validate_close_connection_receipt(close_receipt, close_request)?;
                if !self
                    .external_service
                    .consume_close_connection_receipt(&close_receipt)?
                {
                    return Err(
                        "ExternalStorageService close-connection receipt is stale".to_owned()
                    );
                }
                self.record_closed_connection_receipt(&mut effects, close_receipt, &connection)?;
                self.require_reset_effects_current(&effects)?;
                self.require_vold_current(request.vold_connection_generation)?;
            }

            self.require_vold_current(request.vold_connection_generation)?;
            self.require_reset_effects_current(&effects)?;
            // API-34 invokes the supplied Runnable after every session has been unmounted/ended
            // and before mConnections is cleared.  This is a synchronous same-Handler call.
            let handler_cancellation = handler_cancellation
                .cancel_pending_messages()
                .map_err(|error| error.to_string())?;
            self.require_vold_current(request.vold_connection_generation)?;
            self.require_reset_effects_current(&effects)?;

            let mut state = lock_unpoisoned(&self.state);
            if state.controller_invalidated
                || !state.is_resetting
                || state.active_effects.as_ref() != Some(&effects)
            {
                return Err(
                    "StorageSessionController reset was invalidated before completion".to_owned(),
                );
            }
            state.connections.clear();
            state.is_resetting = false;
            Ok(StorageSessionControllerResetReceipt::handled(
                request.vold_connection_generation,
                effects.effects_generation,
                handler_cancellation,
            ))
        })();
        if reset_result.is_err() && original_failure.is_none() {
            // Preserve prior native resource-invalidation cleanup only. Original Error/opaque
            // from close escapes before Java's final clear; onReset has no finally for it.
            self.abort_reset();
        }
        reset_result.map_err(|message| original_failure.unwrap_or_else(|| session_reset_failure(message)))
    }

    fn reset_receipt_is_current(
        &self,
        receipt: &StorageSessionControllerResetReceipt,
    ) -> Result<bool, String> {
        self.require_handler()?;
        let effects = {
            let state = lock_unpoisoned(&self.state);
            if state.controller_invalidated {
                return Ok(false);
            }
            if state.is_resetting {
                return Ok(false);
            }
            let Some(effects) = state.active_effects.clone() else {
                return Ok(false);
            };
            if effects.vold_connection_generation != receipt.vold_connection_generation()
                || effects.effects_generation != receipt.effects_generation()
                || effects.controller_generation != state.controller_generation
            {
                return Ok(false);
            }
            effects
        };
        if self
            .require_vold_current(effects.vold_connection_generation)
            .is_err()
        {
            self.invalidate_effects_if_current(&effects);
            return Ok(false);
        }
        if self
            .require_reset_effects_current(&effects)
            .is_err()
        {
            self.invalidate_effects_if_current(&effects);
            return Ok(false);
        }
        let state = lock_unpoisoned(&self.state);
        Ok(!state.controller_invalidated
            && state.controller_generation == effects.controller_generation
            && state.active_effects.as_ref() == Some(&effects))
    }
}

impl StorageSessionControllerResetSessionSink {
    /// Diagnostic choice follows the original mount user, not the selected connection user.
    /// A profile sharing its parent's connection is not silently admitted to User0's exception.
    pub(crate) fn external_storage_sessions_deferred(&self, mount_user_id: i32) -> bool {
        self.core_diagnostic_defer_user0_sessions && mount_user_id == 0
    }

    pub(crate) fn defer_external_volume_mount(&self, mount_user_id: i32, volume_type: i32,
        mount_flags: i32, volume_id: &str, operation: &str) -> bool {
        if !self.external_storage_sessions_deferred(mount_user_id)
            || !volume_uses_external_storage_service(volume_type, mount_flags) {
            return false;
        }
        report_core_external_storage_deferral(&format!("{operation}, volume={volume_id}; NOT mounted or accepted"));
        true
    }

    pub(crate) fn report_deferred_fuse_completion(&self, mount_user_id: i32) -> bool {
        if !self.external_storage_sessions_deferred(mount_user_id) { return false; }
        report_core_external_storage_deferral("positive User0 FUSE completion refused; daemon facts/internal private roots unchanged");
        true
    }

    /// Original onUserStopping captures the connection under controller mLock, then clears
    /// under that connection's mSessionsLock. It neither closes nor removes the connection.
    pub(crate) fn on_user_stopping(&self, user_id: i32) -> Result<(), String> {
        let controller = self.controller.upgrade()
            .ok_or_else(|| "StorageSessionController authority is unavailable".to_owned())?;
        if lock_unpoisoned(&controller.state).is_resetting { return Ok(()); }
        let connection = lock_unpoisoned(&controller.state).connections.get(&(user_id as u32)).cloned();
        if let Some(connection) = connection {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "StorageSessionController",
                &format!("Removing all sessions for user: {user_id}"));
            let mut sessions = lock_unpoisoned(&connection.sessions);
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "StorageUserConnection",
                &format!("Removing  {} sessions for user: {user_id}...", sessions.len()));
            sessions.clear();
        } else {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "StorageSessionController",
                &format!("No connection found for user: {user_id}"));
        }
        Ok(())
    }

    /// Original getConnectionUserIdForVolume: two live User reads, before controller mLock.
    /// Never derive this from getUsers(true, true, true), which hides removing users.
    pub fn connection_user_id_for_volume(
        &self,
        users: &dyn crate::native_user_storage_reset_facts::UserStorageResetFactsSource,
        mount_user_id: i32,
    ) -> Result<i32, String> {
        let shared = users.is_media_shared_with_parent(mount_user_id)?;
        let profile_group = users.storage_profile_group_id(mount_user_id)?;
        Ok(match profile_group {
            Some(group) if shared => group,
            _ => mount_user_id,
        })
    }

    /// Original onVolumeMount admission and connection-user selection precede registration.
    /// Keeps controller mLock across registration, bind and wait; never across User queries.
    pub fn on_volume_mount(
        &self,
        users: &dyn crate::native_user_storage_reset_facts::UserStorageResetFactsSource,
        mount: StorageSessionVolumeMount,
    ) -> Result<(), StorageSessionCallFailure> {
        let controller = self
            .controller
            .upgrade()
            .ok_or_else(|| "StorageSessionController authority is unavailable".to_owned())?;
        // API-34 isEmulatedOrPublic accepts public only when visible for read OR write.
        // Private/ASEC/OBB volumes need no ExternalStorageService session.
        let supported = volume_uses_external_storage_service(mount.volume_type, mount.mount_flags);
        if lock_unpoisoned(&controller.state).is_resetting || !supported {
            return Ok(());
        }
        let connection_user_id = self.connection_user_id_for_volume(users, mount.mount_user_id)?;
        let connection_user_id = u32::try_from(connection_user_id)
            .map_err(|_| "ExternalStorageService connection user is negative".to_owned())?;
        let StorageSessionVolumeMount {
            session_id,
            device_fd,
            upper_path,
            lower_path,
            ..
        } = mount;
        let mut state = lock_unpoisoned(&controller.state);
        if state.is_resetting {
            return Ok(());
        }
        // Original connection creation precedes evaluation of vol.getPath().getPath().
        if let std::collections::btree_map::Entry::Vacant(entry) = state.connections.entry(connection_user_id) {
            entry.insert(Arc::new(StorageUserConnection::new(connection_user_id)?));
        }
        let paths = upper_path.zip(lower_path);
        let Some((upper_path, lower_path)) = paths else {
            drop(state);
            return Err(StorageSessionCallFailure::Original(
                native_framework::native_throwable_sdk::null_pointer_message(Some(&
                    "Attempt to invoke virtual method 'java.lang.String java.io.File.getPath()' on a null object reference".to_utf16_vec()))));
        };
        NativeStorageSessionControllerResetAdapter::record_session_started_locked(
            &mut state,
            connection_user_id,
            session_id.clone(),
            upper_path.clone(),
            lower_path.clone(),
        )?;
        // The session entry precedes connectIfNeeded and remains present on bind/start failure.
        let component = state.external_service_component.clone();
        let connection = state
            .connections
            .get(&connection_user_id)
            .expect("session registration created its connection").clone();
        let session = lock_unpoisoned(&connection.sessions).get(&session_id)
            .expect("session registration created its same Session").clone();
        let descriptor = device_fd.clone();
        let result = (|| {
            let callback_generation = controller.connect_if_needed(connection_user_id, &connection, component)
            .map_err(|failure| match failure {
                StorageSessionUnlockFailure::Exception { original, .. } => StorageSessionCallFailure::ExternalStorage(original),
                StorageSessionUnlockFailure::Failure(original)
                    | StorageSessionUnlockFailure::Original(original) => StorageSessionCallFailure::Original(original),
            })?;
            controller.external_service.start_session_and_wait(
            ExternalStorageServiceStartSessionRequest {
                connection_user_id,
                connection_callback_generation: callback_generation,
                session_id,
                device_fd,
                upper_path,
                lower_path,
            },
            )
        })();
        // ActiveConnection.startSession's catch(Exception), before its finally. Neither Error
        // nor an opaque Native failure is relabeled as a checked storage exception.
        let result = match result {
            Err(StorageSessionCallFailure::Original(original))
                | Err(StorageSessionCallFailure::ExternalStorage(original)) => {
                if native_framework::native_throwable_sdk::is_exception(&original) {
                    Err(match session_exception("start", &session, &original) {
                        Ok(wrapped) => StorageSessionCallFailure::ExternalStorage(wrapped),
                        Err(failure) => StorageSessionCallFailure::Original(failure),
                    })
                } else { Err(StorageSessionCallFailure::Original(original)) }
            },
            other => other,
        };
        // Same original PFD and FD fields. The callback's outer finally closes idempotently
        // again; a retained async request does not keep a timed-out descriptor logically open.
        if let Err(original) = descriptor.close() {
            if !native_framework::native_throwable_sdk::has_catch_membership(&original,
                native_framework::native_throwable_sdk::CatchMembership::IOException) {
                return Err(StorageSessionCallFailure::Original(original));
            }
        }
        result
    }

    /// StorageManagerService calls this inline before vold/storaged onUserStarted. Do not
    /// initialize eagerly during system_server construction or on the Storage Handler.
    pub(crate) fn on_unlock_user(&self, user_id: u32) -> Result<(), StorageSessionUnlockFailure> {
        use StorageSessionUnlockFailure::Failure;
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
            "StorageSessionController", &format!("On user unlock {user_id}"));
        if user_id != 0 {
            return Ok(());
        }
        if self.core_diagnostic_defer_user0_sessions {
            report_core_external_storage_deferral(
                "user 0 unlock: defer MediaStore discovery with the external sessions");
            return Ok(());
        }
        let controller = self
            .controller
            .upgrade()
            .ok_or_else(|| Failure(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotConnected, "StorageSessionController authority is unavailable"))))?;
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
            "StorageSessionController", "Initialialising...");
        let provider = controller.packages.discover_external_storage_provider().map_err(Failure)?
            .ok_or_else(|| external_storage_service_exception("No valid MediaStore provider found".to_owned()))?;
        // AOSP publishes package/appId before resolveService and permission validation. Keep
        // those fields even if the following service resolution fails; do not roll them back.
        lock_unpoisoned(&controller.state).media_provider =
            Some((provider.package_name.clone(), provider.uid % 100_000));
        let (service, _) = controller.packages.resolve_external_storage_service(
            &PackageExternalStorageServiceQuery::new(
                provider.package_name,
                0,
                provider.package_generation,
            ).map_err(|error| Failure(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidInput, error))))?,
        ).map_err(Failure)?.ok_or_else(|| external_storage_service_exception(
            "No valid ExternalStorageService component found".to_owned()))?;
        if service.service_permission() != "android.permission.BIND_EXTERNAL_STORAGE_SERVICE" {
            return Err(external_storage_service_exception(format!(
                "{} does not require permission android.permission.BIND_EXTERNAL_STORAGE_SERVICE",
                service.component().flatten_to_short_string())));
        }
        lock_unpoisoned(&controller.state).external_service_component = Some(service);
        Ok(())
    }

    /// Original onVolumeCreated support query; before user-zero initialization the package
    /// restriction is absent. Package remains the live service-selection authority.
    pub fn supports_external_storage(&self, user_id: u32) -> Result<bool, String> {
        let controller = self
            .controller
            .upgrade()
            .ok_or_else(|| "StorageSessionController authority is unavailable".to_owned())?;
        let package_name = lock_unpoisoned(&controller.state)
            .media_provider
            .as_ref()
            .map(|(package, _)| package.clone());
        controller
            .packages
            .supports_external_storage(package_name.as_deref(), user_id)
    }

    /// Returns the exact per-user Handler created before mSessions.put, for the original
    /// Context.bindServiceAsUser callback dispatcher. This does not bind or infer a service.
    pub fn connection_handler(
        &self,
        receipt: &StorageSessionControllerSessionReceipt,
    ) -> Result<Handler, StorageSessionCallFailure> {
        let controller = self
            .controller
            .upgrade()
            .ok_or_else(|| "StorageSessionController authority is unavailable".to_owned())?;
        let state = lock_unpoisoned(&controller.state);
        if state.controller_invalidated
            || state.is_resetting
            || state.controller_generation != receipt.controller_generation
        {
            return Err("StorageSessionController session receipt is stale".to_owned().into());
        }
        let connection = state
            .connections
            .get(&receipt.connection_user_id)
            .ok_or_else(|| "StorageSessionController connection is unavailable".to_owned())?;
        if lock_unpoisoned(&connection.sessions).get(&receipt.session_id)
            .map(|session| session.generation) != Some(receipt.session_generation) {
            return Err("StorageSessionController session receipt is stale".to_owned().into());
        }
        let connection = connection.clone();
        drop(state);
        connection.thread.thread_handler().map_err(StorageSessionCallFailure::Original)
    }

    /// Registry-only ingress still requires the original immutable Session paths. An external
    /// caller may not fill them from a later VolumeInfo or invent defaults for an end failure.
    pub fn record_started_session(
        &self,
        connection_user_id: u32,
        session_id: String,
        upper_path: String,
        lower_path: String,
    ) -> Result<StorageSessionControllerSessionReceipt, String> {
        let controller = self
            .controller
            .upgrade()
            .ok_or_else(|| "StorageSessionController reset authority is unavailable".to_owned())?;
        // IVoldMountCallback runs while the Storage Handler waits inside IVold.mount. AOSP
        // mutates mConnections/mSessions on this caller under the owner locks, not by posting
        // back to that Handler. Keep the same registry shared with reset and freeCache.
        controller.record_session_started(connection_user_id, session_id, upper_path, lower_path)
    }

    /// Revalidates a registry receipt before an Integration consumer relies on the exact session
    /// mutation. This reads the same owner-locked registry without waiting on the mount caller.
    pub fn session_receipt_is_current(
        &self,
        receipt: &StorageSessionControllerSessionReceipt,
    ) -> Result<bool, String> {
        let controller = self
            .controller
            .upgrade()
            .ok_or_else(|| "StorageSessionController reset authority is unavailable".to_owned())?;
        controller.session_receipt_is_current(receipt)
    }

    pub fn record_removed_session(
        &self,
        connection_user_id: u32,
        session_id: String,
    ) -> Result<(), String> {
        let controller = self
            .controller
            .upgrade()
            .ok_or_else(|| "StorageSessionController reset authority is unavailable".to_owned())?;
        controller.record_session_removed(connection_user_id, session_id)
    }
}

impl StorageSessionControllerResetInvalidationSink {
    /// Records a controller-authority replacement through StorageManager's existing Handler.
    ///
    /// This is deliberately enqueue-only even when a caller happens to run on that Handler: a
    /// Binder death callback may invoke it, and the resulting invalidation must share the same
    /// typed-command ordering as IVold and ExternalStorageService death.
    pub fn controller_died_or_replaced(&self) -> Result<(), String> {
        let Some(controller) = self.controller.upgrade() else {
            return Ok(());
        };
        self.commands
            .send(
                StorageVoldCommand::StorageSessionControllerInvalidated { controller },
                MessageOptions::default(),
            )
            .map_err(|error| {
                format!(
                    "StorageManager Handler rejected StorageSessionController invalidation: {error}"
                )
            })
    }
}

fn valid_session_id(session_id: &str) -> bool {
    !session_id.is_empty() && !session_id.as_bytes().contains(&0)
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Framework client for Android 14 PendingIntent semantics.
//!
//! The public value is the owner Binder identity. Creation goes through the Native extension on
//! the one `activity` service, completion uses the caller-selected Handler, and cancellation uses
//! one lazily registered remote listener fan-out to caller-selected Executors.

#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_pending_intent_client;
#[cfg(not(native_framework_libcore))]
extern crate native_activity_manager_framework_client;
#[cfg(not(native_framework_libcore))]
extern crate native_application_thread_client;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle;
#[cfg(not(native_framework_libcore))]
extern crate native_intent;
#[cfg(not(native_framework_libcore))]
extern crate native_intent_sdk_owner;

#[path = "pending_intent_context.rs"]
mod context;
#[path = "pending_intent_sdk_owner.rs"]
pub mod sdk_owner;
pub use context::{get_activity_immutable_action, get_activity_immutable_help, get_activity_notification_update_current,
    get_activity_as_user,
    get_broadcast_immutable_action, get_broadcast_as_user_action, get_broadcast_intent,
    get_broadcast_notification_update_current, get_broadcast_notification_timeout_no_create};

use binder::binder_impl::{IBinderInternal, Proxy};
use binder::{BinderFeatures, Interface, SpIBinder, Strong};
use crate::native_activity_manager_framework_client::INativeActivityManager;
use native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::INativePendingIntent::{BpNativePendingIntent, INativePendingIntent};
use native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::INativePendingIntentCancelListener::{
    BnNativePendingIntentCancelListener, INativePendingIntentCancelListener,
};
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::INativeIntentReceiver::{
    BnNativeIntentReceiver, INativeIntentReceiver,
};
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeBroadcastDelivery::NativeBroadcastDelivery as WireBroadcastDelivery;
use native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::NativePendingIntentInfo::NativePendingIntentInfo as WirePendingIntentInfo;
use native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::NativePendingIntentItem::NativePendingIntentItem as WirePendingIntentItem;
use native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::NativePendingIntentOptions::NativePendingIntentOptions as WirePendingIntentOptions;
use native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::NativePendingIntentRequest::NativePendingIntentRequest as WirePendingIntentRequest;
use native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::NativePendingIntentSendRequest::NativePendingIntentSendRequest as WirePendingIntentSendRequest;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::INativeApplicationThread::INativeApplicationThread;
use crate::native_application_thread_client::{intent_from_aidl, intent_to_aidl};
use native_handler_runtime::{CallbackFailure, Executor, Handler};
use crate::native_intent::Intent;
use native_compatibility_client::is_change_enabled;
use std::fmt;
use std::ffi::c_void;
use binder::unstable_api::{AIBinder, AsNative};
use native_context_abi::StatusRef;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub const INTENT_SENDER_BROADCAST: i32 = 1;
pub const INTENT_SENDER_ACTIVITY: i32 = 2;
pub const INTENT_SENDER_ACTIVITY_RESULT: i32 = 3;
pub const INTENT_SENDER_SERVICE: i32 = 4;
pub const INTENT_SENDER_FOREGROUND_SERVICE: i32 = 5;

pub const FLAG_ONE_SHOT: u32 = 1 << 30;
pub const FLAG_NO_CREATE: u32 = 1 << 29;
pub const FLAG_CANCEL_CURRENT: u32 = 1 << 28;
pub const FLAG_UPDATE_CURRENT: u32 = 1 << 27;
pub const FLAG_IMMUTABLE: u32 = 1 << 26;
pub const FLAG_MUTABLE: u32 = 1 << 25;
pub const FLAG_ALLOW_UNSAFE_IMPLICIT_INTENT: u32 = 1 << 24;

pub const PENDING_INTENT_EXPLICIT_MUTABILITY_REQUIRED: i64 = 160_794_467;
pub const BLOCK_MUTABLE_IMPLICIT_PENDING_INTENT: i64 = 236_704_164;

const START_CANCELED: i32 = -96;
fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PendingIntentKind {
    Broadcast,
    Activity,
    ActivityResult,
    Service,
    ForegroundService,
}

impl PendingIntentKind {
    fn android_value(self) -> i32 {
        match self {
            Self::Broadcast => INTENT_SENDER_BROADCAST,
            Self::Activity => INTENT_SENDER_ACTIVITY,
            Self::ActivityResult => INTENT_SENDER_ACTIVITY_RESULT,
            Self::Service => INTENT_SENDER_SERVICE,
            Self::ForegroundService => INTENT_SENDER_FOREGROUND_SERVICE,
        }
    }

    fn from_android(value: i32) -> Result<Self, PendingIntentClientError> {
        match value {
            INTENT_SENDER_BROADCAST => Ok(Self::Broadcast),
            INTENT_SENDER_ACTIVITY => Ok(Self::Activity),
            INTENT_SENDER_ACTIVITY_RESULT => Ok(Self::ActivityResult),
            INTENT_SENDER_SERVICE => Ok(Self::Service),
            INTENT_SENDER_FOREGROUND_SERVICE => Ok(Self::ForegroundService),
            _ => Err(PendingIntentClientError::InvalidArgument(format!(
                "unknown PendingIntent type {value}"
            ))),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PendingIntentItem {
    pub intent: Intent,
    pub owner_payload: Vec<u8>,
    pub resolved_type: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PendingIntentOptions {
    /// Exact nonnull ActivityOptions Bundle body for creation. None is original
    /// null, not an empty Bundle or an inference from default scalar fields.
    pub activity_options_bundle: Option<Vec<u8>>,
    pub splash_screen_style: Option<i32>,
    pub pending_intent_launch_flags: u32,
    pub background_activity_launch_allowed: Option<bool>,
    pub temporary_allowlist_duration_millis: i64,
    pub temporary_allowlist_type: i32,
    pub temporary_allowlist_reason_code: i32,
    pub temporary_allowlist_reason: Option<String>,
    pub alarm_broadcast: bool,
    pub interactive_broadcast: bool,
}

// Projection of fields consumed by this PendingIntent transport. Alarm's original basic
// options do not set delivery groups, SDK bounds, merger or other broadcast-only fields.
#[cfg(native_framework_libcore)]
impl From<crate::native_broadcast_options::Snapshot> for PendingIntentOptions {
    fn from(value: crate::native_broadcast_options::Snapshot) -> Self {
        Self {
            background_activity_launch_allowed: value.background_activity_launch_allowed,
            temporary_allowlist_duration_millis: value.temporary_allowlist_duration_millis,
            temporary_allowlist_type: value.temporary_allowlist_type,
            temporary_allowlist_reason_code: value.temporary_allowlist_reason_code,
            temporary_allowlist_reason: value.temporary_allowlist_reason,
            alarm_broadcast: value.alarm_broadcast,
            ..Default::default()
        }
    }
}
#[cfg(native_framework_libcore)]
impl From<crate::native_activity_options::Snapshot> for PendingIntentOptions {
    fn from(value: crate::native_activity_options::Snapshot) -> Self {
        Self {
            background_activity_launch_allowed: value.background_activity_launch_allowed,
            splash_screen_style: Some(value.splash_screen_style),
            temporary_allowlist_type: -1,
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug)]
pub struct PendingIntentCreateRequest {
    pub kind: PendingIntentKind,
    pub package_name: String,
    pub feature_id: Option<String>,
    pub activity_token: Option<SpIBinder>,
    pub result_who: Option<String>,
    pub request_code: i32,
    pub intents: Vec<PendingIntentItem>,
    pub flags: u32,
    pub options: PendingIntentOptions,
    pub user_id: i32,
}

#[derive(Clone, Debug, Default)]
pub struct PendingIntentSendRequest {
    pub code: i32,
    pub fill_in: Option<PendingIntentItem>,
    pub allowlist_token: Option<SpIBinder>,
    pub required_permission: Option<String>,
    pub flags_mask: u32,
    pub flags_values: u32,
    pub options: PendingIntentOptions,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingIntentInfo {
    pub creator_package: Option<String>,
    pub creator_uid: Option<u32>,
    pub immutable: bool,
    pub kind: PendingIntentKind,
}

#[derive(Clone, Debug)]
pub struct PendingIntentSendResult {
    pub pending_intent: NativePendingIntent,
    pub intent: Intent,
    pub result_code: i32,
    pub result_data: Option<String>,
    pub result_payload: Vec<u8>,
    pub sending_user_id: i32,
}

pub struct PendingIntentFinished {
    pub handler: Option<Handler>,
    pub callback: Arc<
        dyn Fn(PendingIntentSendResult) -> Result<(), native_handler_runtime::CallbackFailure>
            + Send
            + Sync
            + 'static,
    >,
}
/// AlarmManagerService's real completion consumer only needs the retained PendingIntent
/// instance; the original result Intent fields are not observed by this callback.
pub struct PendingIntentAlarmFinished {
    pub handler: Handler,
    pub callback: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PendingIntentClientError {
    InvalidArgument(String),
    ActivityServiceUnavailable,
    Binder(String),
    /// Actual Binder failure, without discarding exception code, service code or request size.
    BinderFailure {
        operation: &'static str,
        cause: Arc<binder::Status>,
    },
    Canceled,
    /// sendAndReturnResult's caught RemoteException, retaining the actual cause and request size.
    CanceledRemote(Arc<binder::Status>),
    IdentifierExhausted,
}

impl fmt::Display for PendingIntentClientError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArgument(message) => formatter.write_str(message),
            Self::ActivityServiceUnavailable => {
                formatter.write_str("AOSP activity Binder service is unavailable")
            }
            Self::Binder(message) => formatter.write_str(message),
            Self::BinderFailure { operation, cause } => write!(formatter, "{operation}: {cause}"),
            Self::Canceled => formatter.write_str("PendingIntent was canceled"),
            Self::CanceledRemote(cause) => {
                write!(formatter, "PendingIntent send canceled: {cause}")
            }
            Self::IdentifierExhausted => {
                formatter.write_str("PendingIntent listener identity exhausted")
            }
        }
    }
}

impl PendingIntentClientError {
    fn binder_failure(operation: &'static str, cause: impl Into<binder::Status>) -> Self {
        Self::BinderFailure {
            operation,
            cause: Arc::new(cause.into()),
        }
    }

    pub fn is_canceled(&self) -> bool {
        matches!(self, Self::Canceled | Self::CanceledRemote(_))
    }
}

impl std::error::Error for PendingIntentClientError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::CanceledRemote(cause) | Self::BinderFailure { cause, .. } => Some(cause.as_ref()),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct NativePendingIntentManager {
    manager: Strong<dyn INativeActivityManager>,
}

impl NativePendingIntentManager {
    pub fn connect() -> Result<Self, PendingIntentClientError> {
        let mut activity = crate::native_activity_manager_framework_client::get_service()
            .map_err(|error| {
                PendingIntentClientError::binder_failure("ActivityManager lookup failed", error)
            })?
            .ok_or(PendingIntentClientError::ActivityServiceUnavailable)?;
        let extension = activity
            .get_extension()
            .map_err(|status| {
                PendingIntentClientError::binder_failure(
                    "activity Binder extension lookup failed",
                    status,
                )
            })?
            .ok_or_else(|| {
                PendingIntentClientError::Binder(
                    "activity Binder has no Native component extension".to_owned(),
                )
            })?;
        let manager = extension
            .into_interface::<dyn INativeActivityManager>()
            .map_err(|status| {
                PendingIntentClientError::binder_failure(
                    "activity Binder extension has the wrong type",
                    status,
                )
            })?;
        Ok(Self { manager })
    }

    pub fn from_manager(manager: Strong<dyn INativeActivityManager>) -> Self {
        Self { manager }
    }

    pub fn get(
        &self,
        request: PendingIntentCreateRequest,
    ) -> Result<Option<NativePendingIntent>, PendingIntentClientError> {
        check_creation_request(&request)?;
        self.get_checked(request)
    }

    // The Context factory performs its original client check before prepareToLeaveProcess
    // and ActivityManager lookup. Do not repeat Compatibility queries after that boundary.
    fn get_checked(
        &self,
        request: PendingIntentCreateRequest,
    ) -> Result<Option<NativePendingIntent>, PendingIntentClientError> {
        let wire = create_request_to_wire(request)?;
        let target = self.manager.r#getPendingIntent(&wire).map_err(|status| {
            PendingIntentClientError::binder_failure("getPendingIntent failed", status)
        })?;
        target
            .map(|target| {
                target
                    .into_interface::<dyn INativePendingIntent>()
                    .map(NativePendingIntent::new)
                    .map_err(|status| {
                        PendingIntentClientError::binder_failure(
                            "PendingIntent record Binder has the wrong type",
                            status,
                        )
                    })
            })
            .transpose()
    }
}

struct CancelRegistration {
    id: u64,
    executor: Arc<dyn Executor>,
    callback: Arc<dyn Fn(NativePendingIntent) + Send + Sync + 'static>,
}

#[derive(Default)]
struct CancelState {
    next_id: u64,
    canceled: bool,
    registrations: Vec<CancelRegistration>,
    remote_listener: Option<Strong<dyn INativePendingIntentCancelListener>>,
}

struct NativePendingIntentInner {
    target: Option<Strong<dyn INativePendingIntent>>,
    cached_info: Option<Mutex<Option<PendingIntentInfo>>>,
    cancel_state: Option<Mutex<CancelState>>,
    source: Option<LocalPendingIntentSource>,
}

/// Retained original Framework object in its creating Native image. Only C-layout values and
/// callbacks cross the image; the source Arc/cache/cancel state never does.
#[repr(C)]
pub struct NativePendingIntentLocalLease {
    pub context: *mut c_void,
    pub binder: *mut AIBinder,
    pub identity: *const c_void,
    pub retain: unsafe extern "C" fn(*mut c_void) -> NativePendingIntentLocalLease,
    pub info: unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u8, usize, bool, i32, bool, bool, i32),
        LocalPendingIntentError,
    ),
    pub cancel: unsafe extern "C" fn(*mut c_void, *mut c_void, LocalPendingIntentError),
    pub get_tag: unsafe extern "C" fn(
        *mut c_void,
        *const u8,
        usize,
        bool,
        *mut c_void,
        LocalPendingIntentText,
        LocalPendingIntentError,
    ),
    pub send_alarm: unsafe extern "C" fn(
        *mut c_void,
        *const LocalAlarmSendArgs,
        *mut LocalAlarmFinished,
        *mut c_void,
        LocalPendingIntentError,
    ),
    pub release: unsafe extern "C" fn(*mut c_void),
}
/// Synchronous borrowed error projection. StatusRef preserves the original Status and Throwable.
pub type LocalPendingIntentError =
    unsafe extern "C" fn(*mut c_void, i32, StatusRef, *const u8, usize);
pub type LocalPendingIntentText = unsafe extern "C" fn(*mut c_void, *const u8, usize, bool);

/// The two API-34 Alarm delivery shapes: no-driver with no fill-in, or the original
/// FLAG_FROM_BACKGROUND Intent with only EXTRA_ALARM_COUNT. All text is borrowed synchronously.
#[repr(C)]
pub struct LocalAlarmSendArgs {
    pub application_thread: *mut AIBinder,
    pub has_fill_in: bool,
    pub alarm_count: i32,
    pub code: i32,
    pub splash_screen_style: i32,
    pub has_splash_screen_style: bool,
    pub pending_intent_launch_flags: u32,
    pub background_activity_launch_allowed: bool,
    pub has_background_activity_launch_allowed: bool,
    pub temporary_allowlist_duration_millis: i64,
    pub temporary_allowlist_type: i32,
    pub temporary_allowlist_reason_code: i32,
    pub temporary_allowlist_reason: *const u8,
    pub temporary_allowlist_reason_length: usize,
    pub has_temporary_allowlist_reason: bool,
    pub alarm_broadcast: bool,
    pub interactive_broadcast: bool,
}
/// One transferred completion; source image adopts Handler and retains the callback until
/// PendingIntent's original FinishedDispatcher completes or drops.
#[repr(C)]
pub struct LocalAlarmFinished {
    pub context: *mut c_void,
    pub handler: *const c_void,
    pub invoke: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub release: unsafe extern "C" fn(*mut c_void),
}
unsafe fn decode_local_error(
    kind: i32,
    status: StatusRef,
    message: *const u8,
    length: usize,
    operation: &'static str,
) -> PendingIntentClientError {
    match kind {
        1 => PendingIntentClientError::BinderFailure {
            operation,
            cause: Arc::new(status.copy_result().expect_err("local PI Binder status")),
        },
        2 => PendingIntentClientError::CanceledRemote(Arc::new(
            status.copy_result().expect_err("local PI remote status"),
        )),
        3 => PendingIntentClientError::Canceled,
        _ => PendingIntentClientError::Binder(
            String::from_utf8_lossy(if length == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(message, length)
            })
            .into_owned(),
        ),
    }
}
struct LocalPendingIntentSource(NativePendingIntentLocalLease);
unsafe impl Send for LocalPendingIntentSource {}
unsafe impl Sync for LocalPendingIntentSource {}
impl Drop for LocalPendingIntentSource {
    fn drop(&mut self) {
        unsafe { (self.0.release)(self.0.context) }
    }
}
struct LocalPendingIntentOwned {
    value: NativePendingIntent,
    binder: SpIBinder,
}
unsafe extern "C" fn local_retain(context: *mut c_void) -> NativePendingIntentLocalLease {
    (*context.cast::<LocalPendingIntentOwned>()).value.local_lease()
}

unsafe extern "C" fn local_info(
    context: *mut c_void,
    output: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, *const u8, usize, bool, i32, bool, bool, i32),
    error: LocalPendingIntentError,
) {
    let value = &(*context.cast::<LocalPendingIntentOwned>()).value;
    match value.info() {
        Ok(info) => {
            let package = info.creator_package.as_deref();
            let (bytes, length) =
                package.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
            complete(
                output,
                bytes,
                length,
                package.is_some(),
                info.creator_uid.unwrap_or(0) as i32,
                info.creator_uid.is_some(),
                info.immutable,
                info.kind.android_value(),
            );
        }
        Err(cause) => emit_local_error(output, cause, error),
    }
}
unsafe fn emit_local_error(
    output: *mut c_void,
    cause: PendingIntentClientError,
    complete: LocalPendingIntentError,
) {
    match &cause {
        PendingIntentClientError::BinderFailure { cause, .. } => {
            complete(output, 1, StatusRef::borrow(cause), std::ptr::null(), 0)
        }
        PendingIntentClientError::CanceledRemote(cause) => {
            complete(output, 2, StatusRef::borrow(cause), std::ptr::null(), 0)
        }
        PendingIntentClientError::Canceled => {
            complete(output, 3, StatusRef::OK, std::ptr::null(), 0)
        }
        _ => {
            let message = cause.to_string();
            complete(output, 0, StatusRef::OK, message.as_ptr(), message.len());
        }
    }
}
unsafe extern "C" fn local_cancel(
    context: *mut c_void,
    output: *mut c_void,
    error: LocalPendingIntentError,
) {
    match (*context.cast::<LocalPendingIntentOwned>()).value.cancel() {
        Ok(()) => {}
        Err(cause) => emit_local_error(output, cause, error),
    }
}
unsafe extern "C" fn local_get_tag(
    context: *mut c_void,
    prefix: *const u8,
    length: usize,
    has_prefix: bool,
    output: *mut c_void,
    complete: LocalPendingIntentText,
    error: LocalPendingIntentError,
) {
    let prefix = has_prefix
        .then(|| std::str::from_utf8_unchecked(std::slice::from_raw_parts(prefix, length)));
    match (*context.cast::<LocalPendingIntentOwned>())
        .value
        .get_tag(prefix)
    {
        Ok(value) => {
            let text = value.as_deref();
            let (bytes, length) =
                text.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
            complete(output, bytes, length, text.is_some());
        }
        Err(cause) => emit_local_error(output, cause, error),
    }
}
struct LocalAlarmFinishedSource(LocalAlarmFinished);
unsafe impl Send for LocalAlarmFinishedSource {}
unsafe impl Sync for LocalAlarmFinishedSource {}
impl LocalAlarmFinishedSource {
    fn invoke(&self) -> Result<(), CallbackFailure> {
        let failure = unsafe { (self.0.invoke)(self.0.context) };
        if failure.is_null() { Ok(()) } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
}
impl Drop for LocalAlarmFinishedSource {
    fn drop(&mut self) {
        unsafe { (self.0.release)(self.0.context) }
    }
}
unsafe extern "C" fn local_send_alarm(
    context: *mut c_void,
    args: *const LocalAlarmSendArgs,
    finished: *mut LocalAlarmFinished,
    output: *mut c_void,
    error: LocalPendingIntentError,
) {
    let finished = if finished.is_null() {
        None
    } else {
        let transferred = std::ptr::read(finished);
        let handler = Handler::from_owned_native_handle(transferred.handler);
        let source = LocalAlarmFinishedSource(transferred);
        Some(PendingIntentFinished {
            handler: Some(handler),
            callback: Arc::new(move |_result| source.invoke()),
        })
    };
    let args = &*args;
    let result = (|| -> Result<(), PendingIntentClientError> {
        extern "C" {
            fn AIBinder_incStrong(binder: *mut AIBinder);
        }
        AIBinder_incStrong(args.application_thread);
        let binder =
            binder::unstable_api::new_spibinder(args.application_thread).ok_or_else(|| {
                PendingIntentClientError::Binder(
                    "Alarm caller IApplicationThread unavailable".to_owned(),
                )
            })?;
        let thread = binder.into_interface::<dyn INativeApplicationThread>().map_err(|status|
            PendingIntentClientError::binder_failure("Alarm caller IApplicationThread failed", status))?;
        let reason = if args.has_temporary_allowlist_reason {
            Some(
                std::str::from_utf8_unchecked(std::slice::from_raw_parts(
                    args.temporary_allowlist_reason,
                    args.temporary_allowlist_reason_length,
                ))
                .to_owned(),
            )
        } else {
            None
        };
        let options = PendingIntentOptions {
            activity_options_bundle: None,
            splash_screen_style: args
                .has_splash_screen_style
                .then_some(args.splash_screen_style),
            pending_intent_launch_flags: args.pending_intent_launch_flags,
            background_activity_launch_allowed: args
                .has_background_activity_launch_allowed
                .then_some(args.background_activity_launch_allowed),
            temporary_allowlist_duration_millis: args.temporary_allowlist_duration_millis,
            temporary_allowlist_type: args.temporary_allowlist_type,
            temporary_allowlist_reason_code: args.temporary_allowlist_reason_code,
            temporary_allowlist_reason: reason,
            alarm_broadcast: args.alarm_broadcast,
            interactive_broadcast: args.interactive_broadcast,
        };
        let fill_in = args.has_fill_in.then(|| PendingIntentItem {
            intent: Intent {
                flags: crate::native_intent::FLAG_FROM_BACKGROUND,
                alarm_count: Some(args.alarm_count),
                ..Default::default()
            },
            owner_payload: Vec::new(),
            resolved_type: None,
        });
        let request = PendingIntentSendRequest {
            code: args.code,
            fill_in,
            options,
            ..Default::default()
        };
        (*context.cast::<LocalPendingIntentOwned>())
            .value
            .send(Some(&thread), request, finished)
    })();
    if let Err(cause) = result {
        emit_local_error(output, cause, error);
    }
}
unsafe extern "C" fn local_release(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<LocalPendingIntentOwned>()));
}

#[derive(Clone)]
pub struct NativePendingIntent {
    inner: Arc<NativePendingIntentInner>,
}

impl PartialEq for NativePendingIntent {
    fn eq(&self, other: &Self) -> bool {
        self.as_binder() == other.as_binder()
    }
}
impl Eq for NativePendingIntent {}

impl fmt::Debug for NativePendingIntent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NativePendingIntent")
            .field("binder", &self.as_binder())
            .finish()
    }
}

impl NativePendingIntent {
    /// Framework object identity, distinct from PendingIntent.equals (IIntentSender identity).
    pub fn same_instance(&self, other: &Self) -> bool {
        self.instance_identity() == other.instance_identity()
    }

    fn instance_identity(&self) -> *const c_void {
        self.inner.source.as_ref().map_or(Arc::as_ptr(&self.inner).cast(),
            |source| source.0.identity)
    }

    fn new(target: Strong<dyn INativePendingIntent>) -> Self {
        Self {
            inner: Arc::new(NativePendingIntentInner {
                target: Some(target),
                cached_info: Some(Mutex::new(None)),
                cancel_state: Some(Mutex::new(CancelState::default())),
                source: None,
            }),
        }
    }

    /// Reconstructs the Framework PendingIntent capability from its non-null Parcel Binder.
    /// PendingIntent.CREATOR does not probe a remote descriptor: a remote handle is represented
    /// by the original proxy immediately, and any remote failure belongs to the later operation.
    /// A local matching NDK Binder keeps its direct interface path; an unrelated local Binder
    /// follows the original asInterface fallback to a proxy instead of failing construction.
    pub fn from_parcel_binder(binder: SpIBinder) -> Result<Self, PendingIntentClientError> {
        Self::target_from_binder(binder).map(Self::new)
    }

    fn target_from_binder(
        binder: SpIBinder,
    ) -> Result<Strong<dyn INativePendingIntent>, PendingIntentClientError> {
        if !binder.is_remote() {
            if let Ok(local) = binder.clone().into_interface::<dyn INativePendingIntent>() {
                return Ok(local);
            }
        }
        let proxy = BpNativePendingIntent::from_binder(binder).map_err(|error| {
            PendingIntentClientError::binder_failure(
                "PendingIntent proxy construction failed",
                error,
            )
        })?;
        Ok(Strong::new(Box::new(proxy)))
    }

    /// Creates a C-layout lease on this exact source object before a local AlarmManager call.
    pub fn local_lease(&self) -> NativePendingIntentLocalLease {
        if let Some(source) = &self.inner.source {
            return unsafe { (source.0.retain)(source.0.context) };
        }
        let owned = Box::new(LocalPendingIntentOwned {
            value: self.clone(),
            binder: self.as_binder(),
        });
        let binder = owned.binder.as_native().cast_mut();
        NativePendingIntentLocalLease {
            context: Box::into_raw(owned).cast(),
            binder,
            identity: self.instance_identity(),
            retain: local_retain,
            info: local_info,
            cancel: local_cancel,
            get_tag: local_get_tag,
            send_alarm: local_send_alarm,
            release: local_release,
        }
    }

    /// Adopts the original source object's lease on the Alarm owner side. This is not a
    /// Parcel-created PendingIntent: metadata still reaches the source object's one cache.
    /// # Safety
    /// lease must be transferred exactly once from `local_lease`.
    pub unsafe fn from_local_lease(lease: NativePendingIntentLocalLease) -> Self {
        let source = LocalPendingIntentSource(lease);
        Self {
            inner: Arc::new(NativePendingIntentInner {
                target: None,
                cached_info: None,
                cancel_state: None,
                source: Some(source),
            }),
        }
    }

    pub fn as_binder(&self) -> SpIBinder {
        if let Some(source) = &self.inner.source {
            extern "C" {
                fn AIBinder_incStrong(binder: *mut AIBinder);
            }
            unsafe {
                AIBinder_incStrong(source.0.binder);
                return binder::unstable_api::new_spibinder(source.0.binder)
                    .expect("source PendingIntent lease retains its Binder");
            }
        }
        self.inner
            .target
            .as_ref()
            .expect("source-owned PendingIntent target")
            .as_binder()
    }

    pub fn get_tag(
        &self,
        prefix: Option<&str>,
    ) -> Result<Option<String>, PendingIntentClientError> {
        if let Some(source) = &self.inner.source {
            unsafe extern "C" fn receive(
                output: *mut c_void,
                value: *const u8,
                length: usize,
                present: bool,
            ) {
                *output.cast::<Option<Result<Option<String>, PendingIntentClientError>>>() =
                    Some(Ok(present.then(|| {
                        std::str::from_utf8_unchecked(std::slice::from_raw_parts(value, length))
                            .to_owned()
                    })));
            }
            unsafe extern "C" fn receive_error(
                output: *mut c_void,
                kind: i32,
                status: StatusRef,
                message: *const u8,
                length: usize,
            ) {
                *output.cast::<Option<Result<Option<String>, PendingIntentClientError>>>() =
                    Some(Err(decode_local_error(
                        kind,
                        status,
                        message,
                        length,
                        "getTagForIntentSender failed",
                    )));
            }
            let mut result: Option<Result<Option<String>, PendingIntentClientError>> = None;
            let (bytes, length) =
                prefix.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
            unsafe {
                (source.0.get_tag)(
                    source.0.context,
                    bytes,
                    length,
                    prefix.is_some(),
                    (&mut result as *mut Option<Result<Option<String>, PendingIntentClientError>>)
                        .cast(),
                    receive,
                    receive_error,
                )
            };
            return result.expect("local PI tag callback");
        }
        NativePendingIntentManager::connect()?
            .manager
            .r#getTagForIntentSender(Some(&self.as_binder()), prefix)
            .map_err(|status| {
                PendingIntentClientError::binder_failure("getTagForIntentSender failed", status)
            })
    }

    pub fn cancel(&self) -> Result<(), PendingIntentClientError> {
        if let Some(source) = &self.inner.source {
            unsafe extern "C" fn receive(
                output: *mut c_void,
                kind: i32,
                status: StatusRef,
                message: *const u8,
                length: usize,
            ) {
                *output.cast::<Option<PendingIntentClientError>>() = Some(decode_local_error(
                    kind,
                    status,
                    message,
                    length,
                    "cancel PendingIntent failed",
                ));
            }
            let mut error = None;
            unsafe {
                (source.0.cancel)(
                    source.0.context,
                    (&mut error as *mut Option<PendingIntentClientError>).cast(),
                    receive,
                )
            };
            return error.map_or(Ok(()), Err);
        }
        self.inner
            .target
            .as_ref()
            .expect("source-owned PendingIntent target")
            .r#cancel()
            .map_err(|status| {
                PendingIntentClientError::binder_failure("cancel PendingIntent failed", status)
            })
    }

    pub fn send(
        &self,
        caller_application_thread: Option<&Strong<dyn INativeApplicationThread>>,
        request: PendingIntentSendRequest,
        finished: Option<PendingIntentFinished>,
    ) -> Result<(), PendingIntentClientError> {
        if self.inner.source.is_some() {
            return Err(PendingIntentClientError::Binder(
                "local Alarm PendingIntent requires its source-image send path".to_owned(),
            ));
        }
        let result = self.send_and_return_result(caller_application_thread, request, finished)?;
        if result < 0 {
            Err(PendingIntentClientError::Canceled)
        } else {
            Ok(())
        }
    }

    /// The original Alarm owner sends through this exact PendingIntent object. For a local
    /// cross-image lease, source callbacks retain the original target and FinishedDispatcher.
    pub fn send_alarm(
        &self,
        caller: &Strong<dyn INativeApplicationThread>,
        request: PendingIntentSendRequest,
        finished: Option<PendingIntentAlarmFinished>,
    ) -> Result<(), PendingIntentClientError> {
        let Some(source) = &self.inner.source else {
            let finished = finished.map(|value| PendingIntentFinished {
                handler: Some(value.handler),
                callback: Arc::new(move |_result| (value.callback)()),
            });
            return self.send(Some(caller), request, finished);
        };
        let fill_in_count = match request.fill_in.as_ref() {
            None => None,
            Some(item)
                if item.owner_payload.is_empty()
                    && item.resolved_type.is_none()
                    && item.intent.flags == crate::native_intent::FLAG_FROM_BACKGROUND
                    && item.intent.action.is_none()
                    && item.intent.data_uri.is_none()
                    && item.intent.mime_type.is_none()
                    && item.intent.identifier.is_none()
                    && item.intent.package_name.is_none()
                    && item.intent.component.is_none()
                    && item.intent.categories == Default::default()
                    && item.intent.data == Default::default()
                    && item.intent.client_label.is_none()
                    && item.intent.client_intent.is_none()
                    && item.intent.reboot_nowait.is_none()
                    && item.intent.time_zone.is_none()
                    && item.intent.extra_uid.is_none()
                    && item.intent.extra_user_handle.is_none()
                    && item.intent.extra_user.is_none()
                    && item.intent.extra_text.is_none()
                    && item.intent.extra_replacing.is_none() =>
            {
                item.intent.alarm_count
            }
            _ => {
                return Err(PendingIntentClientError::InvalidArgument(
                    "Alarm fill-in Intent is outside its original background shape".to_owned(),
                ))
            }
        };
        if request.fill_in.is_some() && fill_in_count.is_none()
            || request.allowlist_token.is_some()
            || request.required_permission.is_some()
            || request.flags_mask != 0
            || request.flags_values != 0
        {
            return Err(PendingIntentClientError::InvalidArgument(
                "Alarm send arguments are outside the original reached shape".to_owned(),
            ));
        }
        let application_thread = caller.as_binder();
        let reason = request.options.temporary_allowlist_reason.as_deref();
        let args = LocalAlarmSendArgs {
            application_thread: application_thread.as_native().cast_mut(),
            has_fill_in: fill_in_count.is_some(),
            alarm_count: fill_in_count.unwrap_or(0),
            code: request.code,
            splash_screen_style: request.options.splash_screen_style.unwrap_or(0),
            has_splash_screen_style: request.options.splash_screen_style.is_some(),
            pending_intent_launch_flags: request.options.pending_intent_launch_flags,
            background_activity_launch_allowed: request
                .options
                .background_activity_launch_allowed
                .unwrap_or(false),
            has_background_activity_launch_allowed: request
                .options
                .background_activity_launch_allowed
                .is_some(),
            temporary_allowlist_duration_millis: request
                .options
                .temporary_allowlist_duration_millis,
            temporary_allowlist_type: request.options.temporary_allowlist_type,
            temporary_allowlist_reason_code: request.options.temporary_allowlist_reason_code,
            temporary_allowlist_reason: reason.map_or(std::ptr::null(), str::as_ptr),
            temporary_allowlist_reason_length: reason.map_or(0, str::len),
            has_temporary_allowlist_reason: reason.is_some(),
            alarm_broadcast: request.options.alarm_broadcast,
            interactive_broadcast: request.options.interactive_broadcast,
        };
        struct FinishedOwner {
            callback: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>,
        }
        unsafe extern "C" fn invoke(context: *mut c_void) -> *mut c_void {
            match ((*context.cast::<FinishedOwner>()).callback)() {
                Ok(()) => std::ptr::null_mut(),
                Err(error) => error.into_owned_handle(),
            }
        }
        unsafe extern "C" fn release(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<FinishedOwner>()));
        }
        let mut finished = finished.map(|value| LocalAlarmFinished {
            context: Box::into_raw(Box::new(FinishedOwner {
                callback: value.callback,
            }))
            .cast(),
            handler: value.handler.into_owned_native_handle(),
            invoke,
            release,
        });
        unsafe extern "C" fn receive_error(
            output: *mut c_void,
            kind: i32,
            status: StatusRef,
            message: *const u8,
            length: usize,
        ) {
            *output.cast::<Option<PendingIntentClientError>>() = Some(decode_local_error(
                kind,
                status,
                message,
                length,
                "send PendingIntent failed",
            ));
        }
        let mut error = None;
        unsafe {
            (source.0.send_alarm)(
                source.0.context,
                &args,
                finished
                    .as_mut()
                    .map_or(std::ptr::null_mut(), |value| value),
                (&mut error as *mut Option<PendingIntentClientError>).cast(),
                receive_error,
            )
        };
        error.map_or(Ok(()), Err)
    }

    pub fn send_and_return_result(
        &self,
        caller_application_thread: Option<&Strong<dyn INativeApplicationThread>>,
        request: PendingIntentSendRequest,
        finished: Option<PendingIntentFinished>,
    ) -> Result<i32, PendingIntentClientError> {
        if self.inner.source.is_some() {
            return Err(PendingIntentClientError::Binder(
                "local Alarm PendingIntent requires its source-image send path".to_owned(),
            ));
        }
        if finished.is_some() && caller_application_thread.is_none() {
            return Err(PendingIntentClientError::InvalidArgument(
                "PendingIntent finished receiver requires the caller's IApplicationThread Binder"
                    .to_owned(),
            ));
        }
        let wire = send_request_to_wire(request)?;
        let finished = finished.map(|finished| {
            BnNativeIntentReceiver::new_binder(
                NativePendingIntentFinishedBinder {
                    dispatcher: Arc::new(FinishedDispatcher {
                        pending_intent: self.clone(),
                        callback: finished.callback,
                        result: Mutex::new(None),
                        callback_token: native_handler_runtime::CallbackToken::new(),
                    }),
                    handler: completion_handler(finished.handler)
                        .map(|handler| handler.typed(Arc::new(FinishedDispatchRun))),
                },
                BinderFeatures::default(),
            )
        });
        let finished_binder = finished.as_ref().map(|finished| finished.as_binder());
        let result = self
            .inner
            .target
            .as_ref()
            .expect("source-owned PendingIntent target")
            .r#send(caller_application_thread, &wire, finished_binder.as_ref())
            .map_err(|status| {
                if status.is_remote_transport_failure() {
                    PendingIntentClientError::CanceledRemote(Arc::new(status))
                } else {
                    PendingIntentClientError::binder_failure("send PendingIntent failed", status)
                }
            })?;
        if result == START_CANCELED {
            return Ok(result);
        }
        Ok(result)
    }

    pub fn info(&self) -> Result<PendingIntentInfo, PendingIntentClientError> {
        if let Some(source) = &self.inner.source {
            unsafe extern "C" fn receive(
                output: *mut c_void,
                package: *const u8,
                length: usize,
                has_package: bool,
                uid: i32,
                has_uid: bool,
                immutable: bool,
                kind: i32,
            ) {
                let package = if has_package {
                    Some(
                        std::str::from_utf8_unchecked(std::slice::from_raw_parts(package, length))
                            .to_owned(),
                    )
                } else {
                    None
                };
                *output.cast::<Option<Result<PendingIntentInfo, PendingIntentClientError>>>() =
                    Some(
                        PendingIntentKind::from_android(kind).map(|kind| PendingIntentInfo {
                            creator_package: package,
                            creator_uid: has_uid.then_some(uid as u32),
                            immutable,
                            kind,
                        }),
                    );
            }
            unsafe extern "C" fn receive_error(
                output: *mut c_void,
                kind: i32,
                status: StatusRef,
                message: *const u8,
                length: usize,
            ) {
                *output.cast::<Option<Result<PendingIntentInfo, PendingIntentClientError>>>() =
                    Some(Err(decode_local_error(
                        kind,
                        status,
                        message,
                        length,
                        "get PendingIntent info failed",
                    )));
            }
            let mut result: Option<Result<PendingIntentInfo, PendingIntentClientError>> = None;
            unsafe {
                (source.0.info)(
                    source.0.context,
                    (&mut result
                        as *mut Option<Result<PendingIntentInfo, PendingIntentClientError>>)
                        .cast(),
                    receive,
                    receive_error,
                );
            }
            return result.expect("local PI info callback");
        }
        let cache = self
            .inner
            .cached_info
            .as_ref()
            .expect("source-owned PendingIntent cache");
        if let Some(info) = lock_unpoisoned(cache).clone() {
            return Ok(info);
        }
        let info = self
            .inner
            .target
            .as_ref()
            .expect("source-owned PendingIntent target")
            .r#getInfo()
            .map_err(|status| {
                PendingIntentClientError::binder_failure("get PendingIntent info failed", status)
            })?;
        let info = info_from_wire(info)?;
        *lock_unpoisoned(cache) = Some(info.clone());
        Ok(info)
    }

    pub fn flags(&self) -> Result<u32, PendingIntentClientError> {
        if self.inner.source.is_some() {
            return Err(PendingIntentClientError::Binder(
                "PendingIntent flags require the source object".to_owned(),
            ));
        }
        self.inner
            .target
            .as_ref()
            .expect("source-owned PendingIntent target")
            .r#getFlags()
            .map(|flags| flags as u32)
            .map_err(|status| {
                PendingIntentClientError::binder_failure("get PendingIntent flags failed", status)
            })
    }

    pub fn add_cancel_listener(
        &self,
        executor: Arc<dyn Executor>,
        callback: Arc<dyn Fn(NativePendingIntent) + Send + Sync + 'static>,
    ) -> Result<Option<u64>, PendingIntentClientError> {
        // Alarm's borrowed local view never registers cancel listeners. Keep its source state
        // authoritative instead of creating a second registration table in this image.
        if self.inner.source.is_some() {
            return Err(PendingIntentClientError::Binder(
                "cancel-listener registration requires the source PendingIntent image".to_owned(),
            ));
        }
        let mut state = lock_unpoisoned(
            self.inner
                .cancel_state
                .as_ref()
                .expect("source-owned PendingIntent cancel state"),
        );
        if state.canceled {
            return Ok(None);
        }
        state.next_id = state
            .next_id
            .checked_add(1)
            .ok_or(PendingIntentClientError::IdentifierExhausted)?;
        let id = state.next_id;
        let was_empty = state.registrations.is_empty();
        state.registrations.push(CancelRegistration {
            id,
            executor,
            callback,
        });
        if !was_empty {
            return Ok(Some(id));
        }
        let listener = BnNativePendingIntentCancelListener::new_binder(
            NativePendingIntentCancelBinder {
                pending_intent: Arc::downgrade(&self.inner),
            },
            BinderFeatures::default(),
        );
        let listener_binder = listener.as_binder();
        state.remote_listener = Some(listener);
        let registered = self
            .inner
            .target
            .as_ref()
            .expect("source-owned PendingIntent target")
            .r#registerCancelListener(&listener_binder)
            .map_err(|status| {
                PendingIntentClientError::binder_failure(
                    "register PendingIntent cancel listener failed",
                    status,
                )
            })?;
        if !registered {
            state.canceled = true;
            return Ok(None);
        }
        Ok(Some(id))
    }

    pub fn remove_cancel_listener(&self, id: u64) -> Result<bool, PendingIntentClientError> {
        if self.inner.source.is_some() {
            return Err(PendingIntentClientError::Binder(
                "cancel-listener removal requires the source PendingIntent image".to_owned(),
            ));
        }
        let mut state = lock_unpoisoned(
            self.inner
                .cancel_state
                .as_ref()
                .expect("source-owned PendingIntent cancel state"),
        );
        let Some(index) = state
            .registrations
            .iter()
            .position(|registration| registration.id == id)
        else {
            return Ok(false);
        };
        state.registrations.remove(index);
        if state.registrations.is_empty() {
            if let Some(listener) = state.remote_listener.take() {
                self.inner
                    .target
                    .as_ref()
                    .expect("source-owned PendingIntent target")
                    .r#unregisterCancelListener(&listener.as_binder())
                    .map_err(|status| {
                        PendingIntentClientError::binder_failure(
                            "unregister PendingIntent cancel listener failed",
                            status,
                        )
                    })?;
            }
        }
        Ok(true)
    }
}

impl NativePendingIntentInner {
    fn notify_cancelled(inner: &Arc<Self>) {
        let registrations = {
            let mut state = lock_unpoisoned(
                inner
                    .cancel_state
                    .as_ref()
                    .expect("source-owned PendingIntent cancel state"),
            );
            if state.canceled {
                return;
            }
            state.canceled = true;
            state.remote_listener = None;
            std::mem::take(&mut state.registrations)
        };
        let pending_intent = NativePendingIntent {
            inner: Arc::clone(inner),
        };
        for registration in registrations {
            let callback = Arc::clone(&registration.callback);
            let pending_intent = pending_intent.clone();
            if let Err(error) = registration
                .executor
                .execute(Box::new(move || callback(pending_intent)))
            {
                log::warn!("PendingIntent cancel executor rejected callback: {error}");
                // ArraySet iteration in API 34 stops at the first Executor.execute exception.
                // Registrations were already detached, so the remaining callbacks are released.
                break;
            }
        }
    }
}

struct NativePendingIntentCancelBinder {
    pending_intent: Weak<NativePendingIntentInner>,
}

impl Interface for NativePendingIntentCancelBinder {}

impl INativePendingIntentCancelListener for NativePendingIntentCancelBinder {
    fn r#onCancelled(&self) -> binder::Result<()> {
        if let Some(inner) = self.pending_intent.upgrade() {
            NativePendingIntentInner::notify_cancelled(&inner);
        }
        Ok(())
    }
}

// Original FinishedDispatcher owns mutable receive fields and one reusable Runnable identity.
struct FinishedDispatcher {
    pending_intent: NativePendingIntent,
    callback: Arc<
        dyn Fn(PendingIntentSendResult) -> Result<(), native_handler_runtime::CallbackFailure>
            + Send
            + Sync
            + 'static,
    >,
    result: Mutex<Option<PendingIntentSendResult>>,
    callback_token: native_handler_runtime::CallbackToken,
}
impl FinishedDispatcher {
    fn run(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let result = lock_unpoisoned(&self.result)
            .clone()
            .expect("FinishedDispatcher.run requires performReceive");
        // No field lock is held across owner callbacks or reentrant sends.
        (self.callback)(result)
    }
}
struct FinishedDispatchRun;
impl native_handler_runtime::TypedEventDispatcher<Arc<FinishedDispatcher>> for FinishedDispatchRun {
    fn dispatch(&self, _: Arc<FinishedDispatcher>) {
        unreachable!("Handler must use fallible callback dispatch")
    }
    fn try_dispatch(
        &self,
        dispatcher: Arc<FinishedDispatcher>,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        dispatcher.run()
    }
}

struct NativePendingIntentFinishedBinder {
    dispatcher: Arc<FinishedDispatcher>,
    handler: Option<native_handler_runtime::TypedHandler<Arc<FinishedDispatcher>>>,
}

impl Interface for NativePendingIntentFinishedBinder {}

impl INativeIntentReceiver for NativePendingIntentFinishedBinder {
    fn r#performReceive(&self, delivery: &WireBroadcastDelivery) -> binder::Result<()> {
        // Original FinishedDispatcher is an IIntentReceiver.Stub. ordered/sticky
        // are ignored here; the original receive fields and selected Handler remain.
        let intent = intent_from_aidl(&delivery.intent).map_err(|message|
            native_binder_death::failure::callback_failure_to_status(CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::InvalidData, message))))?;
        *lock_unpoisoned(&self.dispatcher.result) = Some(PendingIntentSendResult {
            pending_intent: self.dispatcher.pending_intent.clone(),
            intent,
            result_code: delivery.result.resultCode,
            result_data: delivery.result.resultData.clone(),
            result_payload: delivery.result.resultPayload.clone(),
            sending_user_id: delivery.sendingUserId,
        });
        if let Some(handler) = self.handler.as_ref() {
            // post(this): no coalescing or per-send result capture. Multiple queued occurrences
            // read the dispatcher's current receive fields when each run actually executes.
            let result = handler.send(
                self.dispatcher.clone(),
                native_handler_runtime::MessageOptions {
                    what: 0,
                    callback_token: Some(self.dispatcher.callback_token),
                    ..native_handler_runtime::MessageOptions::default()
                },
            );
            match result {
                Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => {}
                Err(native_handler_runtime::HandlerError::CallbackFailed(error)) =>
                    return Err(native_binder_death::failure::callback_failure_to_status(error)),
                Err(error) => return Err(native_binder_death::failure::callback_failure_to_status(
                    CallbackFailure::new(error))),
            }
        } else {
            self.dispatcher.run()
                .map_err(native_binder_death::failure::callback_failure_to_status)?;
        }
        Ok(())
    }
}

fn completion_handler(handler: Option<Handler>) -> Option<Handler> {
    // The current Alarm path supplies its own original Handler. The null-handler system-process
    // default still requires ActivityThread.isSystem and its process-shared default Handler;
    // neither a UID test nor a newly-created local fallback is a substitute for that wiring.
    handler
}

fn check_creation_request(
    request: &PendingIntentCreateRequest,
) -> Result<(), PendingIntentClientError> {
    let immutable = request.flags & FLAG_IMMUTABLE != 0;
    let mutable = request.flags & FLAG_MUTABLE != 0;
    if immutable && mutable {
        return Err(PendingIntentClientError::InvalidArgument(
            "Cannot set both FLAG_IMMUTABLE and FLAG_MUTABLE for PendingIntent".to_owned(),
        ));
    }
    if is_change_enabled(PENDING_INTENT_EXPLICIT_MUTABILITY_REQUIRED) && !immutable && !mutable {
        return Err(PendingIntentClientError::InvalidArgument(format!(
            "{}: target SDK requires FLAG_IMMUTABLE or FLAG_MUTABLE for PendingIntent",
            request.package_name
        )));
    }
    if request.kind != PendingIntentKind::ActivityResult
        && request.flags & FLAG_NO_CREATE == 0
        && mutable
        && request.flags & FLAG_ALLOW_UNSAFE_IMPLICIT_INTENT == 0
        && request.intents.last().map_or(false, |item| {
            item.intent.component.is_none() && item.intent.package_name.is_none()
        })
        && !is_change_enabled(BLOCK_MUTABLE_IMPLICIT_PENDING_INTENT)
    {
        log::warn!(
            "New mutable implicit PendingIntent for package {:?}; target SDK 34+ blocks it",
            request.package_name
        );
    }
    Ok(())
}

fn options_to_wire(
    options: PendingIntentOptions,
) -> Result<WirePendingIntentOptions, PendingIntentClientError> {
    // Bundle's signed long is transported unchanged; it is not a setter invocation.
    let duration = options.temporary_allowlist_duration_millis;
    let (has_background, background) = options
        .background_activity_launch_allowed
        .map(|value| (true, value))
        .unwrap_or((false, false));
    Ok(WirePendingIntentOptions {
        activityOptionsBundle: options.activity_options_bundle,
        hasSplashScreenStyle: options.splash_screen_style.is_some(),
        splashScreenStyle: options.splash_screen_style.unwrap_or(0),
        pendingIntentLaunchFlags: options.pending_intent_launch_flags as i32,
        hasBackgroundActivityLaunchAllowed: has_background,
        backgroundActivityLaunchAllowed: background,
        temporaryAllowlistDurationMillis: duration,
        temporaryAllowlistType: options.temporary_allowlist_type,
        temporaryAllowlistReasonCode: options.temporary_allowlist_reason_code,
        temporaryAllowlistReason: options.temporary_allowlist_reason,
        alarmBroadcast: options.alarm_broadcast,
        interactiveBroadcast: options.interactive_broadcast,
    })
}

fn item_to_wire(item: PendingIntentItem) -> WirePendingIntentItem {
    WirePendingIntentItem {
        intent: intent_to_aidl(&item.intent),
        ownerPayload: item.owner_payload,
        resolvedType: item.resolved_type,
    }
}

fn create_request_to_wire(
    request: PendingIntentCreateRequest,
) -> Result<WirePendingIntentRequest, PendingIntentClientError> {
    Ok(WirePendingIntentRequest {
        r#type: request.kind.android_value(),
        packageName: request.package_name,
        featureId: request.feature_id,
        activityToken: request.activity_token,
        resultWho: request.result_who,
        requestCode: request.request_code,
        intents: request.intents.into_iter().map(item_to_wire).collect(),
        flags: request.flags as i32,
        options: options_to_wire(request.options)?,
        userId: request.user_id,
    })
}

fn send_request_to_wire(
    request: PendingIntentSendRequest,
) -> Result<WirePendingIntentSendRequest, PendingIntentClientError> {
    Ok(WirePendingIntentSendRequest {
        code: request.code,
        fillIn: request.fill_in.map(item_to_wire),
        allowlistToken: request.allowlist_token,
        requiredPermission: request.required_permission,
        flagsMask: request.flags_mask as i32,
        flagsValues: request.flags_values as i32,
        options: options_to_wire(request.options)?,
    })
}

fn info_from_wire(
    info: WirePendingIntentInfo,
) -> Result<PendingIntentInfo, PendingIntentClientError> {
    let creator_uid = match info.creatorUid {
        -1 => None,
        value if value >= 0 => Some(value as u32),
        value => {
            return Err(PendingIntentClientError::Binder(format!(
                "system returned invalid PendingIntent creator UID {value}"
            )))
        }
    };
    Ok(PendingIntentInfo {
        creator_package: info.creatorPackage,
        creator_uid,
        immutable: info.immutable,
        kind: PendingIntentKind::from_android(info.r#type)?,
    })
}

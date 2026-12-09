// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 `PendingIntentController` and `PendingIntentRecord` Native owner.
//!
//! Records keep creator identity after the creator process dies, use Binder weak references for
//! key reuse/final release, and dispatch on behalf of the creator only after capturing the sender's
//! Binder identity. Cancellation/finalization callbacks use AMS's existing owner Handler; no
//! thread or process is introduced here.

#![allow(missing_docs)]

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
use super::background_start::BackgroundStartPrivileges;
use super::broadcast::{
    BroadcastCaller, BroadcastOptions, BroadcastPayload, BroadcastQueueAuthority, BroadcastRequest,
    BroadcastResult,
};
use super::process::ProcessListAuthority;
use super::services::{ActiveServicesAuthority, ServiceCaller};
use binder::{DeathRecipient, IBinder, SpIBinder, WpIBinder};
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::{Handler, MessageOptions, TypedEventDispatcher, TypedHandler};
use native_framework::native_intent::{Intent, IntentFilterKey, FILL_IN_DATA, IMMUTABLE_FLAGS};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use parking_lot::{ReentrantMutex, ReentrantMutexGuard};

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
pub const DEFAULT_RESCIND_BAL_PRIVILEGES: i64 = 244_637_991;

pub const FLAG_ACTIVITY_SENDER: u32 = 1 << 0;
pub const FLAG_BROADCAST_SENDER: u32 = 1 << 1;
pub const FLAG_SERVICE_SENDER: u32 = 1 << 2;

pub const START_SUCCESS: i32 = 0;
pub const START_CANCELED: i32 = -96;

const FLAG_RECEIVER_BOOT_UPGRADE: u32 = 0x0200_0000;
const PER_USER_RANGE: u32 = 100_000;
const SYSTEM_APP_ID: u32 = 1_000;
const FIRST_APP_ZYGOTE_ISOLATED_APP_ID: u32 = 90_000;
const LAST_ISOLATED_APP_ID: u32 = 99_999;
const RECENT_INTENTS_PER_UID: usize = 10;
/// Reference to AMS's original shared ActivityManagerConstants, not a controller-local copy.
pub trait PendingIntentConstants: Send + Sync + 'static {
    fn pending_intent_warning_threshold(&self) -> i32;
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PendingIntentKind {
    Broadcast,
    Activity,
    ActivityResult,
    Service,
    ForegroundService,
}

impl PendingIntentKind {
    pub fn from_android(value: i32) -> Result<Self, PendingIntentError> {
        match value {
            INTENT_SENDER_BROADCAST => Ok(Self::Broadcast),
            INTENT_SENDER_ACTIVITY => Ok(Self::Activity),
            INTENT_SENDER_ACTIVITY_RESULT => Ok(Self::ActivityResult),
            INTENT_SENDER_SERVICE => Ok(Self::Service),
            INTENT_SENDER_FOREGROUND_SERVICE => Ok(Self::ForegroundService),
            _ => Err(PendingIntentError::InvalidArgument(format!(
                "unknown IntentSender type {value}"
            ))),
        }
    }

    pub fn android_value(self) -> i32 {
        match self {
            Self::Broadcast => INTENT_SENDER_BROADCAST,
            Self::Activity => INTENT_SENDER_ACTIVITY,
            Self::ActivityResult => INTENT_SENDER_ACTIVITY_RESULT,
            Self::Service => INTENT_SENDER_SERVICE,
            Self::ForegroundService => INTENT_SENDER_FOREGROUND_SERVICE,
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

#[derive(Clone, Debug)]
pub struct PendingIntentRequest {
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

#[derive(Clone, Debug)]
pub struct PendingIntentSendRequest {
    pub code: i32,
    pub fill_in: Option<PendingIntentItem>,
    pub allowlist_token: Option<SpIBinder>,
    /// Exact API-34 `IApplicationThread caller` Binder captured by the PendingIntent Binder
    /// ingress. It is raw transport identity, not a ProcessRecord or a PID-derived lookup; the
    /// PendingIntent owner gives it to ProcessList only for an ordered finished receiver after
    /// its controller and Binder-identity ordering has completed.
    pub caller_application_thread: Option<SpIBinder>,
    pub finished_receiver: Option<SpIBinder>,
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
pub struct PendingIntentActivityRequest {
    #[cfg(target_os = "android")]
    pub safe_activity_options: Option<Arc<crate::native_safe_activity_options::SafeActivityOptions>>,
    pub creator_uid: u32,
    pub sender_pid: i32,
    pub sender_uid: u32,
    pub package_name: String,
    pub feature_id: Option<String>,
    pub intents: Vec<PendingIntentItem>,
    pub activity_token: Option<SpIBinder>,
    pub result_who: Option<String>,
    pub request_code: i32,
    pub result_code: i32,
    pub creation_options: PendingIntentOptions,
    pub sender_options: PendingIntentOptions,
    pub user_id: u32,
    pub originating_pending_intent: SpIBinder,
    pub background_start_privileges: BackgroundStartPrivileges,
}

pub trait PendingIntentPackageSource: Send + Sync + 'static {
    fn package_belongs_to_uid(&self, package_name: &str, uid: u32) -> Result<bool, String>;
    fn filter_app_access(
        &self,
        package_name: &str,
        calling_uid: u32,
        target_user_id: u32,
    ) -> Result<bool, String>;
}

pub trait PendingIntentUserSource: Send + Sync + 'static {
    fn handle_incoming_user(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        requested_user_id: i32,
        allow_all: bool,
        calling_package: &str,
    ) -> Result<i32, String>;
    fn current_or_target_user_id(&self) -> u32;
}

pub trait PendingIntentCompatSource: Send + Sync + 'static {
    fn is_change_enabled_for_package(
        &self,
        change_id: i64,
        package_name: &str,
        user_id: i32,
    ) -> Result<bool, String>;
    fn is_change_enabled_for_uid(&self, change_id: i64, uid: u32) -> Result<bool, String>;
}

pub trait PendingIntentActivitySource: Send + Sync + 'static {
    /// API-34 routes Activity-result IntentSender creation to ActivityTaskManager because its key
    /// and pending-result lifetime are owned by the activity token. PendingIntentController must
    /// not create a second record for that D04 state.
    fn get_activity_result_intent_sender(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        request: PendingIntentRequest,
    ) -> Result<Option<SpIBinder>, String>;

    fn is_uid_foreground(&self, uid: u32) -> Result<bool, String>;
    fn send_activity(&self, request: PendingIntentActivityRequest) -> Result<i32, String>;
    fn send_activity_result(&self, request: PendingIntentActivityRequest) -> Result<(), String>;
}

pub trait PendingIntentCallbackTransport: Send + Sync + 'static {
    fn cancelled(&self, listener: &SpIBinder) -> Result<(), String>;
}

pub trait PendingIntentAlarmSource: Send + Sync + 'static {
    fn remove_alarm(&self, pending_intent: &SpIBinder) -> binder::Result<()>;
}

/// AMS permission boundary evaluated against the real PendingIntent sender before identity clear.
pub trait PendingIntentBroadcastOptionsPolicy: Send + Sync + 'static {
    fn enforce_broadcast_options(
        &self,
        sender_pid: i32,
        sender_uid: u32,
        options: &PendingIntentOptions,
    ) -> Result<(), String>;
}

/// AMS/Power owner boundary for the existing pending temp allowlist; it must perform AOSP's
/// sender-process and permission checks rather than trusting the retained creator identity.
pub trait PendingIntentTempAllowlistSource: Send + Sync + 'static {
    #[allow(clippy::too_many_arguments)]
    fn temp_allowlist(
        &self,
        sender_pid: i32,
        sender_uid: u32,
        creator_uid: u32,
        duration_millis: u64,
        allowlist_type: i32,
        reason_code: i32,
        reason: Option<&str>,
        tag: &str,
    ) -> Result<(), String>;
}

#[derive(Debug)]
pub enum PendingIntentError {
    #[cfg(target_os = "android")]
    Original(native_framework::native_handler_runtime::CallbackFailure),
    InvalidArgument(String),
    Security(String),
    NotReady(String),
    Package(String),
    User(String),
    Dispatch(String),
    /// Preserve the AlarmManagerInternal owner status through the AMS Binder boundary.
    Alarm(binder::Status),
    IdentifierExhausted,
}

impl fmt::Display for PendingIntentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(target_os = "android")]
            Self::Original(original) => std::fmt::Display::fmt(original, formatter),
            Self::InvalidArgument(message) => formatter.write_str(message),
            Self::Security(message) => formatter.write_str(message),
            Self::NotReady(message) => {
                write!(formatter, "PendingIntent owner is not ready: {message}")
            }
            Self::Package(message) => write!(formatter, "Package owner failed: {message}"),
            Self::Alarm(status) => std::fmt::Display::fmt(status, formatter),
            Self::User(message) => write!(formatter, "User owner failed: {message}"),
            Self::Dispatch(message) => formatter.write_str(message),
            Self::IdentifierExhausted => {
                formatter.write_str("PendingIntent record identity exhausted")
            }
        }
    }
}

impl std::error::Error for PendingIntentError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Alarm(status) => Some(status),
            #[cfg(target_os = "android")]
            Self::Original(original) => Some(original),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct PendingIntentKey {
    kind: PendingIntentKind,
    package_name: String,
    feature_id: Option<String>,
    activity_token: Option<SpIBinder>,
    result_who: Option<String>,
    request_code: i32,
    request_intent: Option<IntentFilterKey>,
    request_resolved_type: Option<String>,
    flags: u32,
    user_id: i32,
}

impl PendingIntentKey {
    fn from_request(request: &PendingIntentRequest, flags: u32) -> Self {
        Self {
            kind: request.kind,
            package_name: request.package_name.clone(),
            feature_id: request.feature_id.clone(),
            activity_token: request.activity_token.clone(),
            result_who: request.result_who.clone(),
            request_code: request.request_code,
            request_intent: request.intents.last().map(|item| item.intent.filter_key()),
            request_resolved_type: request
                .intents
                .last()
                .and_then(|item| item.resolved_type.clone()),
            flags,
            user_id: request.user_id,
        }
    }
}

struct CancelListener {
    id: u64,
    binder: SpIBinder,
    death_recipient: Option<DeathRecipient>,
}

#[derive(Clone)]
struct TempAllowlistDuration {
    duration_millis: u64,
    allowlist_type: i32,
    reason_code: i32,
    reason: Option<String>,
}

impl Drop for CancelListener {
    fn drop(&mut self) {
        if let Some(mut recipient) = self.death_recipient.take() {
            let _ = self.binder.unlink_to_death(&mut recipient);
        }
    }
}

struct RecordEntry {
    #[cfg(target_os = "android")]
    safe_activity_options: Option<Arc<crate::native_safe_activity_options::SafeActivityOptions>>,
    id: u64,
    tag: Arc<Mutex<PendingIntentTag>>,
    creator_uid: u32,
    binder: WpIBinder,
    intents: Vec<PendingIntentItem>,
    creation_options: PendingIntentOptions,
    sent: bool,
    canceled: bool,
    allowlist_durations: BTreeMap<SpIBinder, TempAllowlistDuration>,
    allow_bg_activity_starts_for_activity_sender: BTreeSet<SpIBinder>,
    allow_bg_activity_starts_for_broadcast_sender: BTreeSet<SpIBinder>,
    allow_bg_activity_starts_for_service_sender: BTreeSet<SpIBinder>,
    cancel_listeners: Vec<CancelListener>,
}

/// Facts retained by the record Binder after cancellation removed its lookup key.  Java keeps a
/// `PendingIntentRecord` object alive while a client still owns its Binder, so `getInfo()` and
/// `getFlags()` must continue to describe that original, now-canceled record until final release.
struct RetiredRecordEntry {
    binder: WpIBinder,
    tag: Arc<Mutex<PendingIntentTag>>,
    creator_uid: u32,
    package_name: String,
    flags: u32,
    kind: PendingIntentKind,
}

// PendingIntentRecord's requestIntent/tag fields. AMS, not this controller, computes the tag
// under the original AMS monitor. Retirement retains the same object until Binder final release.
pub(crate) struct PendingIntentTag {
    pub(crate) request_intent: Option<Intent>,
    pub(crate) last_prefix: Option<String>,
    pub(crate) last_tag: Option<String>,
}

#[derive(Default)]
struct PendingIntentState {
    #[cfg(target_os = "android")]
    activity_manager_internal: Option<ActivityManagerInternal>,
    next_id: u64,
    next_cancel_listener_id: u64,
    records: BTreeMap<PendingIntentKey, RecordEntry>,
    retired_records: BTreeMap<u64, RetiredRecordEntry>,
    intents_per_uid: BTreeMap<u32, i32>,
    recent_per_uid: BTreeMap<u32, VecDeque<String>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PendingIntentDiagnostic {
    CallbackFailed {
        record_id: u64,
        operation: &'static str,
        message: String,
    },
    TargetDispatchFailed {
        record_id: u64,
        kind: PendingIntentKind,
        message: String,
    },
    HandlerClosed {
        record_id: u64,
        operation: &'static str,
    },
}

enum PendingIntentEvent {
    Finalize {
        record_id: u64,
    },
    CancelCallbacks {
        record_id: u64,
        callbacks: Vec<CancelListener>,
    },
}

struct PendingIntentEventDispatcher {
    inner: Weak<PendingIntentControllerInner>,
}

impl TypedEventDispatcher<PendingIntentEvent> for PendingIntentEventDispatcher {
    fn dispatch(&self, event: PendingIntentEvent) {
        let Some(inner) = self.inner.upgrade() else { return };
        match event {
            PendingIntentEvent::Finalize { record_id } => inner.finalize(record_id),
            PendingIntentEvent::CancelCallbacks {
                record_id,
                callbacks,
            } => inner.dispatch_cancel_callbacks(record_id, callbacks),
        }
    }
}

/// References only: neither Package authority nor BroadcastQueue state is copied here.
/// Their Native composition happens after this original pre-PMS controller is allocated.
struct PendingIntentPackageSources {
    package: Arc<dyn PendingIntentPackageSource>,
    broadcasts: BroadcastQueueAuthority,
}

struct PendingIntentControllerInner {
    // Original PendingIntentController.mLock; data borrowing is a separate short Rust guard.
    serial: ReentrantMutex<()>,
    state: Mutex<PendingIntentState>,
    package_sources: Mutex<Option<PendingIntentPackageSources>>,
    users: Arc<dyn PendingIntentUserSource>,
    compat: Arc<dyn PendingIntentCompatSource>,
    callbacks: Arc<dyn PendingIntentCallbackTransport>,
    /// The one AMS ProcessList authority. PendingIntent does not retain ProcessRecord state; it
    /// asks this owner to resolve one raw caller Binder at the API-34 `resultToApp` boundary.
    processes: ProcessListAuthority,
    services: ActiveServicesAuthority,
    activity: Mutex<Option<Arc<dyn PendingIntentActivitySource>>>,
    alarm: Mutex<Option<Arc<dyn PendingIntentAlarmSource>>>,
    broadcast_options_policy: Arc<dyn PendingIntentBroadcastOptionsPolicy>,
    temp_allowlist: Mutex<Option<Arc<dyn PendingIntentTempAllowlistSource>>>,
    events: Mutex<Option<TypedHandler<PendingIntentEvent>>>,
    constants: Arc<dyn PendingIntentConstants>,
    diagnostics: Mutex<Vec<PendingIntentDiagnostic>>,
}

struct PendingIntentStateGuard<'a> {
    data: MutexGuard<'a, PendingIntentState>,
    _serial: ReentrantMutexGuard<'a, ()>,
}
impl std::ops::Deref for PendingIntentStateGuard<'_> {
    type Target = PendingIntentState;
    fn deref(&self) -> &Self::Target { &self.data }
}
impl std::ops::DerefMut for PendingIntentStateGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.data }
}
impl PendingIntentControllerInner {
    fn lock_state(&self) -> PendingIntentStateGuard<'_> {
        let serial = self.serial.lock();
        let data = lock_unpoisoned(&self.state);
        PendingIntentStateGuard { data, _serial: serial }
    }
}

#[derive(Clone)]
pub struct PendingIntentControllerAuthority {
    inner: Arc<PendingIntentControllerInner>,
}

impl PendingIntentControllerAuthority {
    /// AMS.noteAlarmStart/Finish's local PendingIntentRecord instanceof/uid check. This is an
    /// owner identity lookup, never a remote getCreatorUid query or visibility-filtered info.
    pub fn alarm_creator_uid(&self, target: &SpIBinder) -> Option<i32> {
        if target.is_remote() { return None; }
        let weak = target.clone().downgrade();
        let state = self.inner.lock_state();
        state.records.values().find_map(|entry|
            (entry.binder == weak).then_some(entry.creator_uid as i32))
            .or_else(|| state.retired_records.values().find_map(|entry|
                (entry.binder == weak).then_some(entry.creator_uid as i32)))
    }
    pub(crate) fn tag_record(&self, target: &SpIBinder) -> Option<Arc<Mutex<PendingIntentTag>>> {
        let weak = target.clone().downgrade();
        let state = self.inner.lock_state();
        state.records.values().find_map(|entry| {
            (entry.binder == weak).then(|| entry.tag.clone())
        }).or_else(|| state.retired_records.values().find_map(|entry| {
            (entry.binder == weak).then(|| entry.tag.clone())
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_before_package_sources(
        activity_manager_main_handler: &Handler,
        users: Arc<dyn PendingIntentUserSource>,
        compat: Arc<dyn PendingIntentCompatSource>,
        callbacks: Arc<dyn PendingIntentCallbackTransport>,
        broadcast_options_policy: Arc<dyn PendingIntentBroadcastOptionsPolicy>,
        processes: ProcessListAuthority,
        services: ActiveServicesAuthority,
        constants: Arc<dyn PendingIntentConstants>,
    ) -> Self {
        let inner = Arc::new(PendingIntentControllerInner {
            serial: ReentrantMutex::new(()),
            state: Mutex::new(PendingIntentState::default()),
            package_sources: Mutex::new(None),
            users,
            compat,
            callbacks,
            processes,
            services,
            activity: Mutex::new(None),
            alarm: Mutex::new(None),
            broadcast_options_policy,
            temp_allowlist: Mutex::new(None),
            events: Mutex::new(None),
            constants,
            diagnostics: Mutex::new(Vec::new()),
        });
        // PendingIntentController101 creates new Handler(looper): same AMS Looper, distinct
        // target identity. Reusing AMS MainHandler could mix cancellation/removal namespaces.
        let handler = activity_manager_main_handler.create_handler(false, false);
        *lock_unpoisoned(&inner.events) = Some(handler.typed(Arc::new(
            PendingIntentEventDispatcher {
                inner: Arc::downgrade(&inner),
            },
        )));
        Self { inner }
    }

    /// Completes the existing controller with the real post-PMS references. No callbacks,
    /// lookups, record replacement or second Handler are performed by this attachment.
    pub fn attach_package_sources(
        &self, package: Arc<dyn PendingIntentPackageSource>, broadcasts: BroadcastQueueAuthority,
    ) -> Result<(), String> {
        let mut sources = lock_unpoisoned(&self.inner.package_sources);
        if sources.is_some() {
            return Err("PendingIntent Package/Broadcast sources already attached".to_owned());
        }
        *sources = Some(PendingIntentPackageSources { package, broadcasts });
        Ok(())
    }

    /// API-34 PendingIntentController.onActivityManagerInternalAdded(). The Java owner stores
    /// the LocalServices reference under its controller lock; retain the same nullable capture
    /// without inventing readiness or copying ActivityManager state.
    pub fn on_activity_manager_internal_added(&self) {
        #[cfg(target_os = "android")]
        {
            let mut state = self.inner.lock_state();
            state.activity_manager_internal =
                ActivityManagerInternal::get();
        }
    }

    pub fn attach_activity_source(
        &self,
        source: Arc<dyn PendingIntentActivitySource>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.activity);
        if slot.is_some() {
            return Err("PendingIntent Activity source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    pub fn attach_alarm_source(
        &self,
        source: Arc<dyn PendingIntentAlarmSource>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.alarm);
        if slot.is_some() {
            return Err("PendingIntent Alarm source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    pub fn attach_temp_allowlist_source(
        &self,
        source: Arc<dyn PendingIntentTempAllowlistSource>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.temp_allowlist);
        if slot.is_some() {
            return Err("PendingIntent temp-allowlist source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    pub fn get_intent_sender<F>(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        mut request: PendingIntentRequest,
        create_binder: F,
    ) -> Result<Option<SpIBinder>, PendingIntentError>
    where
        F: FnOnce(u64) -> Result<SpIBinder, PendingIntentError>,
    {
        if is_isolated_uid(calling_uid) {
            return Err(PendingIntentError::Security(format!(
                "isolated uid {calling_uid} cannot create a PendingIntent"
            )));
        }
        if request.package_name.is_empty() {
            return Err(PendingIntentError::InvalidArgument(
                "PendingIntent creator package is empty".to_owned(),
            ));
        }
        if request.flags & (FLAG_IMMUTABLE | FLAG_MUTABLE) == (FLAG_IMMUTABLE | FLAG_MUTABLE) {
            return Err(PendingIntentError::InvalidArgument(
                "PendingIntent cannot be both immutable and mutable".to_owned(),
            ));
        }
        if request.kind != PendingIntentKind::ActivityResult && request.intents.is_empty() {
            return Err(PendingIntentError::InvalidArgument(
                "PendingIntent intents array length must be >= 1".to_owned(),
            ));
        }
        if request.kind == PendingIntentKind::ActivityResult && request.activity_token.is_none() {
            return Err(PendingIntentError::InvalidArgument(
                "activity-result PendingIntent requires an activity token".to_owned(),
            ));
        }
        if request.kind == PendingIntentKind::Broadcast
            && request
                .intents
                .iter()
                .any(|item| item.intent.flags & FLAG_RECEIVER_BOOT_UPGRADE != 0)
        {
            return Err(PendingIntentError::InvalidArgument(
                "FLAG_RECEIVER_BOOT_UPGRADE cannot be used in a PendingIntent".to_owned(),
            ));
        }
        let no_create = request.flags & FLAG_NO_CREATE != 0;
        let cancel_current = request.flags & FLAG_CANCEL_CURRENT != 0;
        let update_current = request.flags & FLAG_UPDATE_CURRENT != 0;
        // API 34 evaluates the mutable-implicit security change on the caller-supplied user before
        // resolving USER_CURRENT or performing the creator-package ownership check.
        self.enforce_mutable_implicit(&request, no_create)?;
        let original_user = request.user_id;
        request.user_id = self
            .inner
            .users
            .handle_incoming_user(
                calling_pid,
                calling_uid,
                request.user_id,
                request.kind == PendingIntentKind::Broadcast,
                &request.package_name,
            )
            .map_err(PendingIntentError::User)?;
        if original_user == -2 {
            request.user_id = -2;
        }
        // Original AMS skips the PackageManager ownership lookup entirely for
        // root/system creators; preserve its short-circuit before the query.
        if calling_uid != 0
            && calling_uid != 1_000
            && !self
            .inner
            .package_source()?
            .package_belongs_to_uid(&request.package_name, calling_uid)
            .map_err(PendingIntentError::Package)?
        {
            return Err(PendingIntentError::Security(format!(
                "uid {calling_uid} is not allowed to create a PendingIntent as {:?}",
                request.package_name
            )));
        }
        if request.kind == PendingIntentKind::ActivityResult {
            let activity = lock_unpoisoned(&self.inner.activity)
                .clone()
                .ok_or_else(|| {
                    PendingIntentError::NotReady(
                        "D04 ActivityTaskManager Activity-result PendingIntent owner is not attached"
                            .to_owned(),
                    )
                })?;
            return activity
                .get_activity_result_intent_sender(calling_pid, calling_uid, request)
                .map_err(PendingIntentError::Dispatch);
        }
        let canonical_flags =
            request.flags & !(FLAG_NO_CREATE | FLAG_CANCEL_CURRENT | FLAG_UPDATE_CURRENT);
        let _serial = self.inner.serial.lock();
        // Original controller constructs SafeActivityOptions under mLock before
        // looking for a reusable Key. An old record keeps its original object;
        // the newly parsed candidate is discarded if reuse/noCreate wins.
        #[cfg(target_os = "android")]
        let safe_activity_options=request.options.activity_options_bundle.take()
            .map(|bytes|crate::native_safe_activity_options::SafeActivityOptions::from_marshaled_bundle(
                &bytes,calling_pid,calling_uid)).transpose().map_err(PendingIntentError::Original)?;
        #[cfg(not(target_os = "android"))]
        if request.options.activity_options_bundle.is_some() {
            return Err(PendingIntentError::NotReady(
                "ActivityOptions Bundle constructor is only paired in the Android product".to_owned()));
        }
        let key = PendingIntentKey::from_request(&request, canonical_flags);
        let canceled = {
            let mut state = self.inner.lock_state();
            state.records.get_mut(&key).and_then(|entry| {
                entry.binder.promote().map(|binder| {
                    if !cancel_current {
                        if update_current { update_record_payloads(entry, &request.intents); }
                        return (binder, entry.id, Vec::new(), false);
                    }
                    entry.canceled = true;
                    (binder, entry.id, take_cancel_listeners(entry), true)
                })
            })
        };
        if let Some((binder, record_id, callbacks, false)) = canceled.as_ref() {
            debug_assert!(callbacks.is_empty());
            let _ = record_id;
            return Ok(Some(binder.clone()));
        }
        if let Some((binder, record_id, callbacks, true)) = canceled {
            // makeIntentSenderCanceled runs before key removal and UID-stat decrement, under
            // controller.mLock. A thrown LocalService error leaves the record canceled in-map.
            self.inner.post_cancel_callbacks(record_id, callbacks);
            self.inner.remove_alarm(&binder)?;
            let mut state = self.inner.lock_state();
            if let Some(removed) = state.records.remove(&key) {
                retain_retired_record(&mut state, &key, &removed);
                decrement_uid_stat(&mut state, removed.creator_uid,
                    self.inner.constants.pending_intent_warning_threshold());
            }
            if no_create { return Ok(Some(binder)); }
        } else if no_create {
            return Ok(None);
        }
        let mut state = self.inner.lock_state();
        // A collected weak reference is overwritten. Its queued completeFinalize compares the
        // old reference with the current map entry and therefore cannot decrement UID stats.
        state.records.remove(&key);
        state.next_id = state.next_id.checked_add(1)
            .ok_or(PendingIntentError::IdentifierExhausted)?;
        let record_id = state.next_id;
        let mut binder = create_binder(record_id)?;
        state.records.insert(key, RecordEntry {
            #[cfg(target_os = "android")]
            safe_activity_options,
            id: record_id,
            tag: Arc::new(Mutex::new(PendingIntentTag {
                request_intent: request.intents.last().map(|item| item.intent.clone_filter()),
                last_prefix: None,
                last_tag: None,
            })),
            creator_uid: calling_uid,
            binder: binder.downgrade(),
            intents: request.intents,
            creation_options: request.options,
            sent: false,
            canceled: false,
            allowlist_durations: BTreeMap::new(),
            allow_bg_activity_starts_for_activity_sender: BTreeSet::new(),
            allow_bg_activity_starts_for_broadcast_sender: BTreeSet::new(),
            allow_bg_activity_starts_for_service_sender: BTreeSet::new(),
            cancel_listeners: Vec::new(),
        });
        increment_uid_stat(&mut state, calling_uid,
            self.inner.constants.pending_intent_warning_threshold());
        Ok(Some(binder))
    }

    pub fn send(
        &self,
        record_id: u64,
        sender_pid: i32,
        sender_uid: u32,
        request: PendingIntentSendRequest,
    ) -> Result<i32, PendingIntentError> {
        let serial = self.inner.serial.lock();
        let (key, record_binder, one_shot, callbacks) = {
            let mut state = self.inner.lock_state();
            let Some(key) = state
                .records
                .iter()
                .find_map(|(key, entry)| (entry.id == record_id).then(|| key.clone()))
            else {
                return Ok(START_CANCELED);
            };
            let Some(entry) = state.records.get_mut(&key) else {
                return Ok(START_CANCELED);
            };
            if entry.canceled {
                return Ok(START_CANCELED);
            }
            let Some(record_binder) = entry.binder.promote() else {
                return Ok(START_CANCELED);
            };
            entry.sent = true;
            let one_shot = key.flags & FLAG_ONE_SHOT != 0;
            let callbacks = if one_shot {
                entry.canceled = true;
                take_cancel_listeners(entry)
            } else {
                Vec::new()
            };
            (key, record_binder, one_shot, callbacks)
        };
        if one_shot {
            self.inner.post_cancel_callbacks(record_id, callbacks);
            self.inner.remove_alarm(&record_binder)?;
        }
        let prepared = {
            let mut state = self.inner.lock_state();
            if one_shot {
                let removed = state.records.remove(&key)
                    .expect("one-shot record disappeared");
                retain_retired_record(&mut state, &key, &removed);
                decrement_uid_stat(&mut state, removed.creator_uid,
                    self.inner.constants.pending_intent_warning_threshold());
                prepare_send(&key, &removed, sender_pid, sender_uid, request,
                    record_binder)
            } else {
                prepare_send(&key, state.records.get(&key)
                    .expect("PendingIntent record disappeared"), sender_pid, sender_uid,
                    request, record_binder)
            }
        };
        drop(serial); // PendingIntentRecord.sendInner dispatches outside controller.mLock.
        self.dispatch(prepared)
    }

    pub fn cancel(&self, record_id: u64, calling_uid: u32) -> Result<(), PendingIntentError> {
        let _serial = self.inner.serial.lock();
        let (package_name, binder, key) = {
            let state = self.inner.lock_state();
            let Some((key, entry)) = state.records.iter().find(|(_, entry)| entry.id == record_id)
            else {
                return Ok(());
            };
            (key.package_name.clone(), entry.binder.promote(), key.clone())
        };
        if !self
            .inner
            .package_source()?
            .package_belongs_to_uid(&package_name, calling_uid)
            .map_err(PendingIntentError::Package)?
        {
            return Err(PendingIntentError::Security(format!(
                "uid {calling_uid} is not allowed to cancel package {package_name:?}"
            )));
        }
        let callbacks = {
            let mut state = self.inner.lock_state();
            let entry = state.records.get_mut(&key)
                .expect("PendingIntent record disappeared under controller.mLock");
            entry.canceled = true;
            take_cancel_listeners(entry)
        };
        self.inner.post_cancel_callbacks(record_id, callbacks);
        if let Some(binder) = binder.as_ref() { self.inner.remove_alarm(binder)?; }
        let mut state = self.inner.lock_state();
        let entry = state.records.remove(&key)
            .expect("PendingIntent record disappeared under controller.mLock");
        retain_retired_record(&mut state, &key, &entry);
        decrement_uid_stat(&mut state, entry.creator_uid,
            self.inner.constants.pending_intent_warning_threshold());
        Ok(())
    }

    pub fn register_cancel_listener(
        &self,
        record_id: u64,
        mut listener: SpIBinder,
    ) -> Result<bool, PendingIntentError> {
        let _serial = self.inner.serial.lock();
        // Publish a generation-tagged provisional entry before linkToDeath. If the remote dies
        // during the data-borrow-free Binder operation, its callback removes this generation;
        // the commit below then observes that removal instead of resurrecting a dead listener.
        let listener_id = {
            let mut state = self.inner.lock_state();
            let duplicate = state
                .records
                .values()
                .find(|entry| entry.id == record_id)
                .and_then(|entry| {
                    (!entry.canceled).then(|| {
                        entry
                            .cancel_listeners
                            .iter()
                            .any(|existing| existing.binder == listener)
                    })
                });
            match duplicate {
                None => return Ok(false),
                Some(true) => return Ok(true),
                Some(false) => {}
            }
            state.next_cancel_listener_id = state
                .next_cancel_listener_id
                .checked_add(1)
                .ok_or(PendingIntentError::IdentifierExhausted)?;
            let listener_id = state.next_cancel_listener_id;
            state
                .records
                .values_mut()
                .find(|entry| entry.id == record_id)
                .expect("validated PendingIntent record disappeared under its lock")
                .cancel_listeners
                .push(CancelListener {
                    id: listener_id,
                    binder: listener.clone(),
                    death_recipient: None,
                });
            listener_id
        };
        if !listener.is_remote() {
            return Ok(true);
        }

        let weak = Arc::downgrade(&self.inner);
        let mut recipient = DeathRecipient::new(move || {
            if let Some(inner) = weak.upgrade() {
                inner.remove_cancel_listener_generation(record_id, listener_id);
            }
        });
        if let Err(status) = listener.link_to_death(&mut recipient) {
            self.inner
                .remove_cancel_listener_generation(record_id, listener_id);
            return Err(PendingIntentError::Dispatch(format!(
                "PendingIntent cancel listener died during registration: {status:?}"
            )));
        }
        let mut recipient = Some(recipient);
        let committed = {
            let mut state = self.inner.lock_state();
            state
                .records
                .values_mut()
                .find(|entry| entry.id == record_id && !entry.canceled)
                .and_then(|entry| {
                    entry
                        .cancel_listeners
                        .iter_mut()
                        .find(|registered| registered.id == listener_id)
                })
                .map(|registered| {
                    registered.death_recipient = recipient.take();
                })
                .is_some()
        };
        if let Some(mut recipient) = recipient {
            let _ = listener.unlink_to_death(&mut recipient);
        }
        Ok(committed)
    }

    pub fn unregister_cancel_listener(&self, record_id: u64, listener: &SpIBinder) {
        let _serial = self.inner.serial.lock();
        self.inner.remove_cancel_listener(record_id, listener);
    }

    pub fn get_info(
        &self,
        record_id: u64,
        calling_uid: u32,
    ) -> Result<PendingIntentInfo, PendingIntentError> {
        let (package_name, creator_uid, immutable, kind, user_id) = {
            let state = self.inner.lock_state();
            if let Some((key, entry)) = state
                .records
                .iter()
                .find(|(_, entry)| entry.id == record_id)
            {
                (
                    key.package_name.clone(),
                    entry.creator_uid,
                    key.flags & FLAG_IMMUTABLE != 0,
                    key.kind,
                    creator_uid_user(entry.creator_uid),
                )
            } else if let Some(entry) = state.retired_records.get(&record_id) {
                (
                    entry.package_name.clone(),
                    entry.creator_uid,
                    entry.flags & FLAG_IMMUTABLE != 0,
                    entry.kind,
                    creator_uid_user(entry.creator_uid),
                )
            } else {
                return Err(PendingIntentError::InvalidArgument(
                    "unknown PendingIntent record".to_owned(),
                ));
            }
        };
        let filtered = self
            .inner
            .package_source()?
            .filter_app_access(&package_name, calling_uid, user_id)
            .map_err(PendingIntentError::Package)?;
        Ok(PendingIntentInfo {
            creator_package: (!filtered).then_some(package_name),
            creator_uid: (!filtered).then_some(creator_uid),
            immutable,
            kind,
        })
    }

    pub fn get_flags(&self, record_id: u64) -> Result<u32, PendingIntentError> {
        let state = self.inner.lock_state();
        state
            .records
            .iter()
            .find_map(|(key, entry)| (entry.id == record_id).then_some(key.flags))
            .or_else(|| {
                state
                    .retired_records
                    .get(&record_id)
                    .map(|entry| entry.flags)
            })
            .ok_or_else(|| {
                PendingIntentError::InvalidArgument("unknown PendingIntent record".to_owned())
            })
    }

    /// ActivityManagerInternal boundary used by Alarm/Power owners. A zero duration removes the
    /// token entry exactly like `PendingIntentRecord.setAllowlistDurationLocked`.
    pub fn set_allowlist_duration(
        &self,
        target: &SpIBinder,
        allowlist_token: SpIBinder,
        duration_millis: u64,
        allowlist_type: i32,
        reason_code: i32,
        reason: Option<String>,
    ) -> bool {
        let mut state = self.inner.lock_state();
        let Some(entry) = record_for_binder_mut(&mut state, target) else {
            return false;
        };
        if duration_millis > 0 {
            entry.allowlist_durations.insert(
                allowlist_token,
                TempAllowlistDuration {
                    duration_millis,
                    allowlist_type,
                    reason_code,
                    reason,
                },
            );
        } else {
            entry.allowlist_durations.remove(&allowlist_token);
        }
        true
    }

    pub fn set_allow_bg_activity_starts(
        &self,
        target: &SpIBinder,
        allowlist_token: SpIBinder,
        flags: u32,
    ) -> bool {
        let mut state = self.inner.lock_state();
        let Some(entry) = record_for_binder_mut(&mut state, target) else {
            return false;
        };
        if flags & FLAG_ACTIVITY_SENDER != 0 {
            entry
                .allow_bg_activity_starts_for_activity_sender
                .insert(allowlist_token.clone());
        }
        if flags & FLAG_BROADCAST_SENDER != 0 {
            entry
                .allow_bg_activity_starts_for_broadcast_sender
                .insert(allowlist_token.clone());
        }
        if flags & FLAG_SERVICE_SENDER != 0 {
            entry
                .allow_bg_activity_starts_for_service_sender
                .insert(allowlist_token);
        }
        true
    }

    pub fn clear_allow_bg_activity_starts(
        &self,
        target: &SpIBinder,
        allowlist_token: &SpIBinder,
    ) -> bool {
        let mut state = self.inner.lock_state();
        let Some(entry) = record_for_binder_mut(&mut state, target) else {
            return false;
        };
        entry
            .allow_bg_activity_starts_for_activity_sender
            .remove(allowlist_token);
        entry
            .allow_bg_activity_starts_for_broadcast_sender
            .remove(allowlist_token);
        entry
            .allow_bg_activity_starts_for_service_sender
            .remove(allowlist_token);
        true
    }

    pub fn complete_finalize(&self, record_id: u64) {
        let event = PendingIntentEvent::Finalize { record_id };
        let accepted = lock_unpoisoned(&self.inner.events)
            .as_ref()
            .map(|handler| handler.send(event, MessageOptions::default()).is_ok())
            .unwrap_or(false);
        if !accepted {
            lock_unpoisoned(&self.inner.diagnostics).push(PendingIntentDiagnostic::HandlerClosed {
                record_id,
                operation: "finalize",
            });
            self.inner.finalize(record_id);
        }
    }

    pub fn remove_for_package(
        &self,
        package_name: Option<&str>,
        user_id: i32,
        app_id: u32,
        do_it: bool,
    ) -> Result<bool, PendingIntentError> {
        let _serial = self.inner.serial.lock();
        let ids = {
            let state = self.inner.lock_state();
            state
                .records
                .iter()
                .filter(|(key, entry)| {
                    if let Some(package_name) = package_name {
                        entry.creator_uid % PER_USER_RANGE == app_id
                            && (user_id == -1 || key.user_id == user_id)
                            && key.package_name == package_name
                    } else {
                        key.user_id == user_id
                    }
                })
                .map(|(_, entry)| entry.id)
                .collect::<Vec<_>>()
        };
        if ids.is_empty() || !do_it {
            return Ok(!ids.is_empty());
        }
        for id in ids {
            let (binder, callbacks, creator_uid) = {
                let mut state = self.inner.lock_state();
                let Some(key) = state
                    .records
                    .iter()
                    .find_map(|(key, entry)| (entry.id == id).then(|| key.clone()))
                else {
                    continue;
                };
                let mut entry = state
                    .records
                    .remove(&key)
                    .expect("PendingIntent record disappeared");
                let binder = entry.binder.promote();
                entry.canceled = true;
                let callbacks = take_cancel_listeners(&mut entry);
                retain_retired_record(&mut state, &key, &entry);
                (binder, callbacks, entry.creator_uid)
            };
            self.inner.post_cancel_callbacks(id, callbacks);
            if let Some(binder) = binder.as_ref() { self.inner.remove_alarm(binder)?; }
            let mut state = self.inner.lock_state();
            decrement_uid_stat(&mut state, creator_uid,
                self.inner.constants.pending_intent_warning_threshold());
        }
        Ok(true)
    }

    pub fn drain_diagnostics(&self) -> Vec<PendingIntentDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.inner.diagnostics))
    }

    fn enforce_mutable_implicit(
        &self,
        request: &PendingIntentRequest,
        no_create: bool,
    ) -> Result<(), PendingIntentError> {
        if no_create
            || request.kind == PendingIntentKind::ActivityResult
            || request.flags & FLAG_MUTABLE == 0
            || request.flags & FLAG_ALLOW_UNSAFE_IMPLICIT_INTENT != 0
        {
            return Ok(());
        }
        let blocked = self
            .inner
            .compat
            .is_change_enabled_for_package(
                BLOCK_MUTABLE_IMPLICIT_PENDING_INTENT,
                &request.package_name,
                request.user_id,
            )
            .map_err(PendingIntentError::NotReady)?;
        if blocked
            && request
                .intents
                .iter()
                .any(|item| item.intent.component.is_none() && item.intent.package_name.is_none())
        {
            return Err(PendingIntentError::InvalidArgument(format!(
                "{:?}: mutable implicit PendingIntent is blocked for target SDK 34+",
                request.package_name
            )));
        }
        Ok(())
    }

    fn dispatch(&self, prepared: PreparedSend) -> Result<i32, PendingIntentError> {
        if prepared.key.kind == PendingIntentKind::Broadcast {
            self.inner
                .broadcast_options_policy
                .enforce_broadcast_options(
                    prepared.sender_pid,
                    prepared.sender_uid,
                    &prepared.sender_options,
                )
                .map_err(PendingIntentError::Security)?;
        }
        let has_finished_receiver = prepared.finished_receiver.is_some();
        // `sendIntentSender` carries the caller ApplicationThread independently of the finished
        // IIntentReceiver.  A Binder client may bypass the typed client-side check, so reject a
        // missing source Binder here after the controller and BroadcastOptions gate but before
        // identity clear, temporary allowlisting, or a target-owner effect.
        if has_finished_receiver && prepared.caller_application_thread.is_none() {
            return Err(PendingIntentError::NotReady(
                "finished receiver requires the caller IApplicationThread Binder".to_owned(),
            ));
        }
        // This task closes only the API-34 broadcast `resultToApp` route. Activity and service
        // completion still require their own original owners; do not substitute a direct finished
        // Binder callback merely because the source caller Binder is available.
        if has_finished_receiver && prepared.key.kind != PendingIntentKind::Broadcast {
            return Err(PendingIntentError::NotReady(
                "PendingIntent finished receiver has no attached Activity/Service completion route"
                    .to_owned(),
            ));
        }
        // PendingIntentRecord captures/enforces the real sender first, then clears Binder identity
        // before every allowlist and target-owner call. Those owners receive the explicit sender
        // PID/UID below; they must never accidentally authorize using the ambient Binder caller.
        let _identity = BinderCallingIdentity::clear();
        // API-34 `sendInner` passes its raw caller as `resultToThread` to
        // ActivityManagerInternal.broadcastIntentInPackage. Resolve it only after the controller
        // and Binder-identity boundaries above, and before any temporary allowlist or target
        // effect. ProcessList alone issues the opaque generation-bound resultToApp receipt.
        let result_to_app = if has_finished_receiver {
            let caller_application_thread =
                prepared.caller_application_thread.as_ref().ok_or_else(|| {
                    PendingIntentError::NotReady(
                        "finished receiver requires the caller IApplicationThread Binder"
                            .to_owned(),
                    )
                })?;
            Some(
                self.inner
                    .processes
                    .find_application_thread_process_for_broadcast_result(caller_application_thread)
                    .ok_or_else(|| {
                        PendingIntentError::NotReady(
                            "finished receiver caller IApplicationThread has no live \
                             ProcessList resultToApp generation"
                                .to_owned(),
                        )
                    })?,
            )
        } else {
            None
        };
        if let Some(duration) = prepared.temp_allowlist.as_ref() {
            let source = lock_unpoisoned(&self.inner.temp_allowlist)
                .clone()
                .ok_or_else(|| {
                    PendingIntentError::NotReady(
                        "temporary allowlist owner is not attached".to_owned(),
                    )
                })?;
            source
                .temp_allowlist(
                    prepared.sender_pid,
                    prepared.sender_uid,
                    prepared.creator_uid,
                    duration.duration_millis,
                    duration.allowlist_type,
                    duration.reason_code,
                    duration.reason.as_deref(),
                    &prepared.allowlist_tag(),
                )
                .map_err(PendingIntentError::Dispatch)?;
        }
        let user_id = if prepared.key.user_id == -2 {
            self.inner.users.current_or_target_user_id()
        } else {
            u32::try_from(prepared.key.user_id).map_err(|_| {
                PendingIntentError::User(format!(
                    "unsupported PendingIntent user {}",
                    prepared.key.user_id
                ))
            })?
        };
        let background_start_privileges = self.background_start_privileges(&prepared)?;
        match prepared.key.kind {
            PendingIntentKind::Broadcast => {
                let caller = BroadcastCaller {
                    pid: -1,
                    uid: prepared.creator_uid,
                    process: None,
                    package_name: Some(prepared.key.package_name.clone()),
                    feature_id: prepared.key.feature_id.clone(),
                    instant_app: false,
                    instrumented: matches!(prepared.creator_uid % PER_USER_RANGE, 0 | 2_000),
                    system: prepared.creator_uid % PER_USER_RANGE == 1_000,
                };
                let request = BroadcastRequest {
                    intent: prepared.final_item.intent.clone(),
                    payload: BroadcastPayload(prepared.final_item.owner_payload.clone()),
                    payload_filter: None,
                    resolved_type: prepared.final_item.resolved_type.clone(),
                    required_permissions: prepared
                        .required_permission
                        .clone()
                        .into_iter()
                        .collect(),
                    excluded_permissions: Vec::new(),
                    excluded_packages: Vec::new(),
                    app_op: None,
                    // `sendInner` uses the sender Bundle here, not the record's creation-time
                    // SafeActivityOptions. Keep every BroadcastOptions fact carried by this
                    // Native endpoint; alarm/interactive provenance changes queue urgency and
                    // the complete temporary-allowlist tuple is policy-owned by BroadcastQueue.
                    options: prepared.sender_broadcast_options(),
                    result_to: prepared.finished_receiver.clone(),
                    initial_result: BroadcastResult {
                        code: prepared.code,
                        ..BroadcastResult::default()
                    },
                    ordered: prepared.finished_receiver.is_some(),
                    sticky: false,
                    user_id: i32::try_from(user_id).map_err(|_| {
                        PendingIntentError::User(format!("Android user {user_id} exceeds int"))
                    })?,
                    timeout_exempt: false,
                    share_identity: false,
                    background_start_privileges,
                };
                let dispatch = match result_to_app {
                    Some(result_to_app) => self
                        .inner
                        .broadcast_queue()?
                        .send_broadcast_from_pending_intent_with_result_to_app(
                            &caller,
                            request,
                            (prepared.sender_pid, prepared.sender_uid),
                            result_to_app,
                        ),
                    None => self
                        .inner
                        .broadcast_queue()?
                        .send_broadcast_from_pending_intent(&caller, request,
                            (prepared.sender_pid, prepared.sender_uid)),
                };
                if let Err(error) = dispatch {
                    lock_unpoisoned(&self.inner.diagnostics).push(
                        PendingIntentDiagnostic::TargetDispatchFailed {
                            record_id: prepared.record_id,
                            kind: prepared.key.kind,
                            message: error.to_string(),
                        },
                    );
                }
                Ok(START_SUCCESS)
            }
            PendingIntentKind::Service | PendingIntentKind::ForegroundService => {
                let caller = ServiceCaller {
                    pid: -1,
                    uid: prepared.creator_uid,
                    process: None,
                    package_name: prepared.key.package_name.clone(),
                    user_id: i32::try_from(user_id).map_err(|_| {
                        PendingIntentError::User(format!("Android user {user_id} exceeds int"))
                    })?,
                    system: prepared.creator_uid == 0
                        || prepared.creator_uid % PER_USER_RANGE == SYSTEM_APP_ID,
                };
                let result = self.inner.services.start_service_from_pending_intent(
                    &caller,
                    prepared.final_item.intent.clone(),
                    prepared.final_item.owner_payload.clone(),
                    prepared.key.kind == PendingIntentKind::ForegroundService,
                    background_start_privileges,
                );
                match result {
                    Ok(_) => {}
                    Err(super::services::ActiveServicesError::TransactionTooLarge(_)) => {
                        return Ok(START_CANCELED);
                    }
                    Err(super::services::ActiveServicesError::NotReady(source)) => {
                        return Err(PendingIntentError::NotReady(format!(
                            "ActiveServices {source} is not attached"
                        )));
                    }
                    Err(error) => {
                        lock_unpoisoned(&self.inner.diagnostics).push(
                            PendingIntentDiagnostic::TargetDispatchFailed {
                                record_id: prepared.record_id,
                                kind: prepared.key.kind,
                                message: error.to_string(),
                            },
                        );
                    }
                }
                // API 34 reports every non-TransactionTooLarge service dispatch failure only to
                // system diagnostics.  A finished receiver was rejected above until its owning
                // AMS result-recipient route exists, so PendingIntent must not invoke it here.
                Ok(START_SUCCESS)
            }
            PendingIntentKind::Activity | PendingIntentKind::ActivityResult => {
                let activity = lock_unpoisoned(&self.inner.activity)
                    .clone()
                    .ok_or_else(|| {
                        PendingIntentError::NotReady(
                            "D04 ActivityTaskManager is not attached".to_owned(),
                        )
                    })?;
                let activity_request =
                    prepared.activity_request(user_id, background_start_privileges);
                if prepared.key.kind == PendingIntentKind::Activity {
                    activity
                        .send_activity(activity_request)
                        .map_err(PendingIntentError::Dispatch)
                } else {
                    activity
                        .send_activity_result(activity_request)
                        .map_err(PendingIntentError::Dispatch)?;
                    Ok(START_SUCCESS)
                }
            }
        }
    }

    fn background_start_privileges(
        &self,
        prepared: &PreparedSend,
    ) -> Result<BackgroundStartPrivileges, PendingIntentError> {
        if prepared.explicit_bal_allowed {
            return Ok(BackgroundStartPrivileges::allow_background_activity_starts(
                prepared.allowlist_token.clone(),
            ));
        }
        if !matches!(
            prepared.key.kind,
            PendingIntentKind::Broadcast
                | PendingIntentKind::Service
                | PendingIntentKind::ForegroundService
        ) || prepared.creator_uid == prepared.sender_uid
        {
            return Ok(BackgroundStartPrivileges::None);
        }
        let activity = lock_unpoisoned(&self.inner.activity)
            .clone()
            .ok_or_else(|| {
                PendingIntentError::NotReady(
                    "D04 ActivityTaskManager UID visibility source is not attached".to_owned(),
                )
            })?;
        if !activity
            .is_uid_foreground(prepared.sender_uid)
            .map_err(PendingIntentError::NotReady)?
        {
            return Ok(BackgroundStartPrivileges::None);
        }
        match prepared.sender_options.background_activity_launch_allowed {
            Some(true) => Ok(BackgroundStartPrivileges::allow_background_activity_starts(
                None,
            )),
            Some(false) => Ok(BackgroundStartPrivileges::None),
            None if prepared.sender_uid % PER_USER_RANGE == SYSTEM_APP_ID => Ok(
                BackgroundStartPrivileges::allow_background_activity_starts(None),
            ),
            None => {
                let rescinded = self
                    .inner
                    .compat
                    .is_change_enabled_for_uid(DEFAULT_RESCIND_BAL_PRIVILEGES, prepared.sender_uid)
                    .map_err(PendingIntentError::NotReady)?;
                Ok(if rescinded {
                    BackgroundStartPrivileges::AllowForegroundService
                } else {
                    BackgroundStartPrivileges::allow_background_activity_starts(None)
                })
            }
        }
    }
}

struct PreparedSend {
    #[cfg(target_os = "android")]
    safe_activity_options: Option<Arc<crate::native_safe_activity_options::SafeActivityOptions>>,
    record_id: u64,
    key: PendingIntentKey,
    creator_uid: u32,
    sender_pid: i32,
    sender_uid: u32,
    code: i32,
    final_item: PendingIntentItem,
    all_items: Vec<PendingIntentItem>,
    /// Raw caller ApplicationThread carried only from the Binder request to the one
    /// `broadcastIntentInPackage`-equivalent ProcessList lookup in `dispatch`.
    caller_application_thread: Option<SpIBinder>,
    finished_receiver: Option<SpIBinder>,
    required_permission: Option<String>,
    // Record creation options remain distinct from sender BroadcastOptions. API 34 uses the
    // former for Activity dispatch; `broadcastIntentInPackage` receives the latter.
    creation_options: PendingIntentOptions,
    sender_options: PendingIntentOptions,
    record_binder: SpIBinder,
    temp_allowlist: Option<TempAllowlistDuration>,
    allowlist_token: Option<SpIBinder>,
    explicit_bal_allowed: bool,
}

impl PreparedSend {
    fn sender_broadcast_options(&self) -> BroadcastOptions {
        BroadcastOptions {
            alarm_broadcast: self.sender_options.alarm_broadcast,
            interactive: self.sender_options.interactive_broadcast,
            temporary_allowlist_duration_millis: self
                .sender_options
                .temporary_allowlist_duration_millis,
            temporary_allowlist_type: self.sender_options.temporary_allowlist_type,
            temporary_allowlist_reason_code: self.sender_options.temporary_allowlist_reason_code,
            temporary_allowlist_reason: self.sender_options.temporary_allowlist_reason.clone(),
            background_activity_launch_allowed: self.sender_options.background_activity_launch_allowed,
            ..BroadcastOptions::default()
        }
    }

    fn allowlist_tag(&self) -> String {
        let target = self
            .final_item
            .intent
            .action
            .clone()
            .or_else(|| {
                self.final_item
                    .intent
                    .component
                    .as_ref()
                    .map(ToString::to_string)
            })
            .or_else(|| self.final_item.intent.data_uri.clone())
            .unwrap_or_default();
        format!(
            "setPendingIntentAllowlistDuration,reason:{},pendingintent:{}:{}",
            self.temp_allowlist
                .as_ref()
                .and_then(|duration| duration.reason.as_deref())
                .unwrap_or(""),
            self.sender_uid,
            target
        )
    }

    fn activity_request(
        &self,
        user_id: u32,
        background_start_privileges: BackgroundStartPrivileges,
    ) -> PendingIntentActivityRequest {
        PendingIntentActivityRequest {
            #[cfg(target_os = "android")]
            safe_activity_options: self.safe_activity_options.clone(),
            creator_uid: self.creator_uid,
            sender_pid: self.sender_pid,
            sender_uid: self.sender_uid,
            package_name: self.key.package_name.clone(),
            feature_id: self.key.feature_id.clone(),
            intents: self.all_items.clone(),
            activity_token: self.key.activity_token.clone(),
            result_who: self.key.result_who.clone(),
            request_code: self.key.request_code,
            result_code: self.code,
            creation_options: self.creation_options.clone(),
            sender_options: self.sender_options.clone(),
            user_id,
            originating_pending_intent: self.record_binder.clone(),
            background_start_privileges,
        }
    }
}

fn prepare_send(
    key: &PendingIntentKey,
    entry: &RecordEntry,
    sender_pid: i32,
    sender_uid: u32,
    request: PendingIntentSendRequest,
    record_binder: SpIBinder,
) -> PreparedSend {
    let mut final_item = entry.intents.last().cloned().unwrap_or(PendingIntentItem {
        intent: Intent::default(),
        owner_payload: Vec::new(),
        resolved_type: None,
    });
    if key.flags & FLAG_IMMUTABLE == 0 {
        if let Some(fill_in) = request.fill_in.as_ref() {
            let changes = final_item.intent.fill_in(&fill_in.intent, key.flags);
            if changes & FILL_IN_DATA != 0 {
                final_item.resolved_type = fill_in.resolved_type.clone();
            } else {
                final_item.resolved_type = key.request_resolved_type.clone();
            }
            // Owner payload is one typed top-level value, not a Bundle map. Creator data wins;
            // a fill-in value is used only when the creator supplied no owner payload.
            if final_item.owner_payload.is_empty() {
                final_item.owner_payload = fill_in.owner_payload.clone();
            }
        } else {
            final_item.resolved_type = key.request_resolved_type.clone();
        }
        let flags_mask = request.flags_mask & !IMMUTABLE_FLAGS;
        let flags_values = request.flags_values & flags_mask;
        final_item.intent.flags = (final_item.intent.flags & !flags_mask) | flags_values;
    } else {
        final_item.resolved_type = key.request_resolved_type.clone();
    }
    final_item
        .intent
        .add_flags(request.options.pending_intent_launch_flags);
    let mut all_items = entry.intents.clone();
    if all_items.is_empty() {
        all_items.push(final_item.clone());
    } else {
        let last = all_items.len() - 1;
        all_items[last] = final_item.clone();
    }
    let allowlist_token = request.allowlist_token.clone();
    let explicit_bal_allowed = allowlist_token
        .as_ref()
        .map_or(false, |token| match key.kind {
            PendingIntentKind::Activity => entry
                .allow_bg_activity_starts_for_activity_sender
                .contains(token),
            PendingIntentKind::Broadcast => entry
                .allow_bg_activity_starts_for_broadcast_sender
                .contains(token),
            PendingIntentKind::Service | PendingIntentKind::ForegroundService => entry
                .allow_bg_activity_starts_for_service_sender
                .contains(token),
            PendingIntentKind::ActivityResult => false,
        });
    let temp_allowlist = allowlist_token
        .as_ref()
        .and_then(|token| entry.allowlist_durations.get(token))
        .cloned()
        .or_else(|| {
            (key.kind == PendingIntentKind::ForegroundService
                && request.options.temporary_allowlist_duration_millis > 0)
                .then(|| TempAllowlistDuration {
                    // This branch is entered only for a strictly positive Java long.
                    duration_millis: request.options.temporary_allowlist_duration_millis as u64,
                    allowlist_type: request.options.temporary_allowlist_type,
                    reason_code: request.options.temporary_allowlist_reason_code,
                    reason: request.options.temporary_allowlist_reason.clone(),
                })
        });
    PreparedSend {
        #[cfg(target_os = "android")]
        safe_activity_options: entry.safe_activity_options.clone(),
        record_id: entry.id,
        key: key.clone(),
        creator_uid: entry.creator_uid,
        sender_pid,
        sender_uid,
        code: request.code,
        final_item,
        all_items,
        caller_application_thread: request.caller_application_thread,
        finished_receiver: request.finished_receiver,
        required_permission: request.required_permission,
        creation_options: entry.creation_options.clone(),
        sender_options: request.options,
        record_binder,
        temp_allowlist,
        allowlist_token,
        explicit_bal_allowed,
    }
}

impl PendingIntentControllerInner {
    // Clone only the reference, then release the attachment lock before entering either
    // original owner. A missing Native connection is not package absence or send success.
    fn package_source(&self) -> Result<Arc<dyn PendingIntentPackageSource>, PendingIntentError> {
        lock_unpoisoned(&self.package_sources).as_ref().map(|source| source.package.clone())
            .ok_or_else(|| PendingIntentError::NotReady("PendingIntent Package source not attached".to_owned()))
    }

    fn broadcast_queue(&self) -> Result<BroadcastQueueAuthority, PendingIntentError> {
        lock_unpoisoned(&self.package_sources).as_ref().map(|source| source.broadcasts.clone())
            .ok_or_else(|| PendingIntentError::NotReady("PendingIntent BroadcastQueue not attached".to_owned()))
    }

    fn finalize(&self, record_id: u64) {
        let listeners = {
            let mut state = self.lock_state();
            let Some(key) = state
                .records
                .iter()
                .find_map(|(key, entry)| (entry.id == record_id).then(|| key.clone()))
            else {
                state.retired_records.remove(&record_id);
                return;
            };
            let mut entry = state
                .records
                .remove(&key)
                .expect("PendingIntent record disappeared");
            decrement_uid_stat(&mut state, entry.creator_uid, self.constants.pending_intent_warning_threshold());
            take_cancel_listeners(&mut entry)
        };
        drop(detach_cancel_listeners(listeners));
    }

    fn post_cancel_callbacks(&self, record_id: u64, callbacks: Vec<CancelListener>) {
        if callbacks.is_empty() {
            return;
        }
        let event = PendingIntentEvent::CancelCallbacks {
            record_id,
            callbacks,
        };
        let accepted = lock_unpoisoned(&self.events)
            .as_ref()
            .map(|handler| handler.send(event, MessageOptions::default()).is_ok())
            .unwrap_or(false);
        if !accepted {
            lock_unpoisoned(&self.diagnostics).push(PendingIntentDiagnostic::HandlerClosed {
                record_id,
                operation: "cancel callbacks",
            });
        }
    }

    fn dispatch_cancel_callbacks(&self, record_id: u64, callbacks: Vec<CancelListener>) {
        for callback in &callbacks {
            if let Err(message) = self.callbacks.cancelled(&callback.binder) {
                lock_unpoisoned(&self.diagnostics).push(PendingIntentDiagnostic::CallbackFailed {
                    record_id,
                    operation: "cancel",
                    message,
                });
            }
        }
        // RemoteCallbackList.kill runs only after the entire broadcast finishes.
    }

    fn remove_cancel_listener(&self, record_id: u64, listener: &SpIBinder) {
        let removed = {
            let mut state = self.lock_state();
            let Some(entry) = state.records.values_mut().find(|entry| entry.id == record_id) else {
                return;
            };
            entry
                .cancel_listeners
                .iter()
                .position(|registered| registered.binder == *listener)
                .map(|index| entry.cancel_listeners.remove(index))
        };
        if let Some(mut removed) = removed {
            if let Some(mut recipient) = removed.death_recipient.take() {
                let _ = removed.binder.unlink_to_death(&mut recipient);
            }
        }
    }

    fn remove_cancel_listener_generation(&self, record_id: u64, listener_id: u64) {
        let removed = {
            let mut state = self.lock_state();
            let Some(entry) = state.records.values_mut().find(|entry| entry.id == record_id) else {
                return;
            };
            entry
                .cancel_listeners
                .iter()
                .position(|registered| registered.id == listener_id)
                .map(|index| entry.cancel_listeners.remove(index))
        };
        if let Some(mut removed) = removed {
            if let Some(mut recipient) = removed.death_recipient.take() {
                let _ = removed.binder.unlink_to_death(&mut recipient);
            }
        }
    }

    fn remove_alarm(&self, binder: &SpIBinder) -> Result<(), PendingIntentError> {
        let alarm = lock_unpoisoned(&self.alarm).clone().ok_or_else(||
            PendingIntentError::Alarm(binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("AlarmManagerInternal is null"))))?;
        alarm.remove_alarm(binder).map_err(PendingIntentError::Alarm)
    }
}

fn retain_retired_record(
    state: &mut PendingIntentState,
    key: &PendingIntentKey,
    entry: &RecordEntry,
) {
    let previous = state.retired_records.insert(
        entry.id,
        RetiredRecordEntry {
            binder: entry.binder.clone(),
            tag: entry.tag.clone(),
            creator_uid: entry.creator_uid,
            package_name: key.package_name.clone(),
            flags: key.flags,
            kind: key.kind,
        },
    );
    debug_assert!(
        previous.is_none(),
        "PendingIntent record ID was retired more than once"
    );
}

fn update_record_payloads(entry: &mut RecordEntry, replacement: &[PendingIntentItem]) {
    let old_last = entry.intents.last().cloned();
    if replacement.is_empty() {
        entry.intents.clear();
        return;
    }
    let mut replacement = replacement.to_vec();
    if let Some(mut old_last) = old_last {
        let new_last = replacement.last().expect("replacement is nonempty");
        old_last.owner_payload = new_last.owner_payload.clone();
        let last = replacement.len() - 1;
        replacement[last] = old_last;
    }
    entry.intents = replacement;
}

fn record_for_binder_mut<'a>(
    state: &'a mut PendingIntentState,
    target: &SpIBinder,
) -> Option<&'a mut RecordEntry> {
    state.records.values_mut().find(|entry| {
        entry
            .binder
            .promote()
            .map_or(false, |binder| binder == *target)
    })
}

fn take_cancel_listeners(entry: &mut RecordEntry) -> Vec<CancelListener> {
    std::mem::take(&mut entry.cancel_listeners)
}

/// Detaches RemoteCallbackList-style death registrations after the PendingIntent lock is gone.
fn detach_cancel_listeners(listeners: Vec<CancelListener>) -> Vec<SpIBinder> {
    listeners
        .into_iter()
        .map(|mut listener| {
            if let Some(mut recipient) = listener.death_recipient.take() {
                let _ = listener.binder.unlink_to_death(&mut recipient);
            }
            listener.binder.clone()
        })
        .collect()
}

fn increment_uid_stat(state: &mut PendingIntentState, uid: u32, warning_threshold: i32) {
    let count = state
        .intents_per_uid
        .get(&uid)
        .copied()
        .unwrap_or_default()
        .wrapping_add(1);
    state.intents_per_uid.insert(uid, count);
    let low = warning_threshold.wrapping_sub(RECENT_INTENTS_PER_UID as i32).wrapping_add(1);
    if count == low {
        state.recent_per_uid.insert(uid, VecDeque::new());
    } else if count <= low || count > warning_threshold {
        return;
    }
    // A threshold change or a previously emitted warning need not leave a history buffer.
    // AOSP only allocates at the exact low bound, not on every count within the range.
    if let Some(recent) = state.recent_per_uid.get_mut(&uid) {
        if recent.len() == RECENT_INTENTS_PER_UID {
            recent.pop_front();
        }
        recent.push_back(format!("PendingIntentRecord uid={uid}"));
        if count == warning_threshold {
            log::error!("Too many PendingIntent records created for uid {uid}: {count}");
            state.recent_per_uid.remove(&uid);
        }
    }
}

fn decrement_uid_stat(state: &mut PendingIntentState, uid: u32, warning_threshold: i32) {
    let Some(count) = state.intents_per_uid.get(&uid).copied() else {
        return;
    };
    let count = count.wrapping_sub(1);
    if count == warning_threshold.wrapping_sub(RECENT_INTENTS_PER_UID as i32) {
        state.recent_per_uid.remove(&uid);
    }
    if count == 0 {
        state.intents_per_uid.remove(&uid);
    } else {
        state.intents_per_uid.insert(uid, count);
    }
}

#[cfg(test)]
mod constants_tests {
    use super::*;

    #[test]
    fn signed_threshold_changes_do_not_recreate_recent_history() {
        let mut state = PendingIntentState::default();
        // Original lower bound is threshold - RECENT_N + 1. Only hitting it allocates.
        increment_uid_stat(&mut state, 10001, 10);
        assert_eq!(state.recent_per_uid[&10001].len(), 1);
        state.recent_per_uid.remove(&10001); // Same state as after the threshold warning.
        increment_uid_stat(&mut state, 10001, 10);
        assert!(!state.recent_per_uid.contains_key(&10001));
        // A new signed Settings threshold is used on the next operation, not clamped/cached.
        decrement_uid_stat(&mut state, 10001, -1);
        assert_eq!(state.intents_per_uid[&10001], 1);
        increment_uid_stat(&mut state, 10001, 11);
        assert_eq!(state.recent_per_uid[&10001].len(), 1);
        decrement_uid_stat(&mut state, 10001, 11);
        assert!(!state.recent_per_uid.contains_key(&10001));
        state.intents_per_uid.insert(10001, i32::MAX);
        increment_uid_stat(&mut state, 10001, 2000);
        assert_eq!(state.intents_per_uid[&10001], i32::MIN);
        decrement_uid_stat(&mut state, 10001, 2000);
        assert_eq!(state.intents_per_uid[&10001], i32::MAX);
    }
}

fn is_isolated_uid(uid: u32) -> bool {
    (FIRST_APP_ZYGOTE_ISOLATED_APP_ID..=LAST_ISOLATED_APP_ID).contains(&(uid % PER_USER_RANGE))
}

fn creator_uid_user(uid: u32) -> u32 {
    uid / PER_USER_RANGE
}

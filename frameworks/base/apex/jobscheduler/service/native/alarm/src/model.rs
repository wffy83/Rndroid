// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 AlarmManager value model. Binder capabilities remain opaque and are never copied into
//! another owner.

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[cfg(target_os = "android")]
use native_framework::native_power_manager_interface;

use std::cmp;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

pub(crate) const SYSTEM_UID: i32 = 1000;
pub(crate) const USER_SYSTEM: i32 = 0;
pub(crate) const TIME_CHANGED_MASK: i32 = 1 << 16;
pub(crate) const IS_WAKEUP_MASK: i32 = (1 << 0) | (1 << 2);

/// Prevents an alarm from being coalesced with a different batch.
pub const FLAG_STANDALONE: i32 = 1 << 0;
/// Marks an alarm as the next wake-from-idle boundary.
pub const FLAG_WAKE_FROM_IDLE: i32 = 1 << 1;
/// Requests the modern allow-while-idle quota.
pub const FLAG_ALLOW_WHILE_IDLE: i32 = 1 << 2;
/// Exempts a trusted caller from allow-while-idle quotas.
pub const FLAG_ALLOW_WHILE_IDLE_UNRESTRICTED: i32 = 1 << 3;
/// Requests the compatibility allow-while-idle quota.
pub const FLAG_ALLOW_WHILE_IDLE_COMPAT: i32 = 1 << 5;
/// Gives an alarm prioritized delivery while restricted.
pub const FLAG_PRIORITIZE: i32 = 1 << 6;
/// Holds ordinary alarms until this system alarm fires.
pub const FLAG_IDLE_UNTIL: i32 = 1 << 4;

pub(crate) const POLICY_REQUESTER: usize = 0;
pub(crate) const POLICY_APP_STANDBY: usize = 1;
pub(crate) const POLICY_DEVICE_IDLE: usize = 2;
pub(crate) const POLICY_BATTERY_SAVER: usize = 3;
pub(crate) const POLICY_TARE: usize = 4;
pub(crate) const POLICY_COUNT: usize = 5;

// Original shared owner; in particular a filtered INVALID_UID must never gain core exemptions.
pub(crate) use native_framework::native_user_handle::{get_user_id as user_id, get_app_id as app_id, is_core as is_core_uid};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
/// The four alarm clock domains exposed by `AlarmManager`.
pub enum AlarmType {
    /// Wall-clock alarm that may wake the device.
    RtcWakeup = 0,
    /// Wall-clock alarm that does not wake the device.
    Rtc = 1,
    /// Elapsed-realtime alarm that may wake the device.
    ElapsedRealtimeWakeup = 2,
    /// Elapsed-realtime alarm that does not wake the device.
    ElapsedRealtime = 3,
}

impl AlarmType {
    pub(crate) fn from_i32(value: i32) -> Result<Self, AlarmError> {
        match value {
            0 => Ok(Self::RtcWakeup),
            1 => Ok(Self::Rtc),
            2 => Ok(Self::ElapsedRealtimeWakeup),
            3 => Ok(Self::ElapsedRealtime),
            _ => Err(AlarmError::InvalidArgument(format!(
                "Invalid alarm type {value}"
            ))),
        }
    }

    pub(crate) fn is_rtc(self) -> bool {
        matches!(self, Self::Rtc | Self::RtcWakeup)
    }

    pub(crate) fn is_wakeup(self) -> bool {
        matches!(self, Self::RtcWakeup | Self::ElapsedRealtimeWakeup)
    }
}

/// Original PendingIntent owner kind; no second Alarm-side type mapping.
pub use native_framework::native_pending_intent_client::PendingIntentKind;

#[derive(Clone, Debug, Eq, PartialEq)]
/// Original PendingIntent capability. Metadata is queried at Alarm construction, not supplied.
pub struct PendingIntentTarget {
    /// Actual retained Framework object, including its owner Binder and shared cached metadata.
    pub operation: native_framework::native_pending_intent_client::NativePendingIntent,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Exactly one delivery capability supplied for an alarm.
pub enum DeliveryTarget {
    /// ActivityManager-owned PendingIntent capability.
    PendingIntent(PendingIntentTarget),
    /// Direct `IAlarmListener` Binder capability.
    DirectListener {
        /// Actual listener Binder retained through scheduling and in-flight completion.
        listener: binder::SpIBinder,
    },
}

/// Original Alarm.matches operation/listener branches, without a process-local numeric key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeliveryIdentity {
    /// PendingIntent.equals compares its IIntentSender Binder.
    PendingIntent(binder::SpIBinder),
    /// Direct-listener matching compares its IAlarmListener Binder.
    Listener(binder::SpIBinder),
}

impl DeliveryTarget {
    pub(crate) fn capability(&self) -> DeliveryIdentity {
        match self {
            Self::PendingIntent(target) => DeliveryIdentity::PendingIntent(target.operation.as_binder()),
            Self::DirectListener { listener } => DeliveryIdentity::Listener(listener.clone()),
        }
    }

    pub(crate) fn is_listener(&self) -> bool {
        matches!(self, Self::DirectListener { .. })
    }
}

/// Shared Framework WorkSource value, not an Alarm-private capability or cached projection.
pub use native_power_manager_interface::WorkSource;

#[derive(Debug)]
struct AlarmClockInfoValue {
    trigger_wall_time_millis: i64,
    show_intent: Option<native_framework::native_pending_intent_client::NativePendingIntent>,
}

/// Original AlarmClockInfo object. Cloning this handle retains object identity while the
/// PendingIntent remains a real AMS-owned capability, including the nullable showIntent.
#[derive(Clone, Debug)]
pub struct AlarmClockInfo(Arc<AlarmClockInfoValue>);

impl AlarmClockInfo {
    /// Constructs one AlarmClockInfo at the original unmarshalling/call boundary.
    pub fn new(trigger_wall_time_millis: i64,
        show_intent: Option<native_framework::native_pending_intent_client::NativePendingIntent>) -> Self {
        Self(Arc::new(AlarmClockInfoValue { trigger_wall_time_millis, show_intent }))
    }

    /// The requested RTC trigger time in Unix epoch milliseconds.
    pub fn trigger_wall_time_millis(&self) -> i64 { self.0.trigger_wall_time_millis }

    /// The original nullable PendingIntent used to show the alarm.
    pub fn show_intent(&self) -> Option<&native_framework::native_pending_intent_client::NativePendingIntent> {
        self.0.show_intent.as_ref()
    }
}

impl PartialEq for AlarmClockInfo {
    fn eq(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
}
impl Eq for AlarmClockInfo {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Reason an exact request was accepted.
pub enum ExactAllowReason {
    /// Request was not exact or did not require an exact-alarm reason.
    NotApplicable,
    /// Caller holds `SCHEDULE_EXACT_ALARM` access.
    ScheduleExactPermission,
    /// Caller is exempt through the power allowlist.
    PowerAllowlist,
    /// Legacy compatibility behavior accepted the request.
    Compat,
    /// Caller holds `USE_EXACT_ALARM`.
    UseExactPermission,
    /// Direct-listener exact alarm allowed by compatibility policy.
    Listener,
    /// Caller used the prioritized-alarm permission.
    Prioritized,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// ActivityManager background-start options attached to idle delivery.
pub enum IdleOptions {
    /// Allows a foreground-service start for an exact alarm.
    WithForegroundService,
    /// Allows a foreground-service start for an alarm clock.
    WithForegroundServiceForAlarmClock,
    /// Does not allow a foreground-service start.
    WithoutForegroundService,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Binder calling identity captured before any owner-crossing call.
pub struct CallerIdentity {
    /// Calling UID.
    pub uid: i32,
    /// Calling PID.
    pub pid: i32,
    /// Claimed package, verified against the package owner.
    pub package_name: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Transport-neutral payload for API-34 `IAlarmManager.set`.
pub struct SetAlarmRequest {
    /// Raw `AlarmManager` alarm type.
    pub alarm_type: i32,
    /// Requested time in the selected clock domain.
    pub trigger_at_time_millis: i64,
    /// Zero is exact, negative requests the OS heuristic, positive is an explicit window.
    pub window_length_millis: i64,
    /// Repeat interval, or zero for one-shot delivery.
    pub interval_millis: i64,
    /// API-34 alarm flags after Binder unmarshalling.
    pub flags: i32,
    /// Nullable PendingIntent from the original AIDL parameter; exclusivity is checked by
    /// setImpl only after the Binder method's permission and exact-alarm policy work.
    pub operation: Option<native_framework::native_pending_intent_client::NativePendingIntent>,
    /// Nullable direct listener from the original AIDL parameter, retained independently of
    /// operation so the both-present and both-absent branches keep their original ordering.
    pub direct_listener: Option<binder::SpIBinder>,
    /// Optional listener attribution tag.
    pub listener_tag: Option<String>,
    /// Optional opaque WorkSource attribution.
    pub work_source: Option<WorkSource>,
    /// Optional alarm-clock metadata.
    pub alarm_clock: Option<AlarmClockInfo>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Separate readings retained at original call sites that need both clock domains.
pub struct ClockSnapshot {
    /// Milliseconds since boot, including sleep.
    pub elapsed_realtime_millis: i64,
    /// Unix epoch time in milliseconds.
    pub current_time_millis: i64,
}

impl ClockSnapshot {
    pub(crate) fn read() -> Self {
        // Original AlarmThread/removal bookkeeping reads current time before elapsed time.
        let current_time_millis = native_system_time::current_time_millis();
        let elapsed_realtime_millis = native_system_clock_client::elapsed_realtime();
        Self { current_time_millis, elapsed_realtime_millis }
    }
}

/// Original AlarmManagerService.PriorityClass. All updates occur under Alarm's mLock; atomics
/// permit shared retained Alarm snapshots without introducing a second per-record monitor.
#[derive(Debug)]
pub(crate) struct PriorityClass {
    sequence: AtomicI32,
    priority: AtomicI32,
}
impl PriorityClass {
    pub(crate) fn new(sequence: i32) -> Self {
        Self { sequence: AtomicI32::new(sequence.wrapping_sub(1)), priority: AtomicI32::new(2) }
    }
    pub(crate) fn update(&self, sequence: i32, priority: i32) {
        if self.sequence.load(Ordering::Relaxed) != sequence {
            self.priority.store(priority, Ordering::Relaxed);
            self.sequence.store(sequence, Ordering::Relaxed);
        } else if priority < self.priority.load(Ordering::Relaxed) {
            self.priority.store(priority, Ordering::Relaxed);
        }
    }
    pub(crate) fn priority(&self) -> i32 { self.priority.load(Ordering::Relaxed) }
}
impl PartialEq for PriorityClass {
    fn eq(&self, other: &Self) -> bool { std::ptr::eq(self, other) }
}
impl Eq for PriorityClass {}

#[derive(Clone, Debug, Eq, PartialEq)]
/// AlarmManager-owned normalized alarm state.
pub struct Alarm {
    /// Original makeTag result. PendingIntent queries AMS; listener tags use the original prefix.
    pub stats_tag: Option<std::sync::Arc<str>>,
    /// Monotonic owner-local alarm identifier.
    pub id: u64,
    /// Selected wall-clock or elapsed clock domain.
    pub alarm_type: AlarmType,
    /// Caller-requested trigger in the selected clock domain.
    pub original_when_millis: i64,
    /// Whether delivery is allowed to wake the device.
    pub wakeup: bool,
    /// PendingIntent or direct-listener delivery target.
    pub target: DeliveryTarget,
    /// Optional direct-listener attribution tag.
    pub listener_tag: Option<String>,
    /// Optional opaque wakelock and battery attribution.
    pub work_source: Option<WorkSource>,
    /// Validated API-34 alarm flags.
    pub flags: i32,
    /// Optional public alarm-clock metadata.
    pub alarm_clock: Option<AlarmClockInfo>,
    /// UID that scheduled the alarm.
    pub uid: i32,
    /// UID that created the PendingIntent, or the scheduling UID for listeners.
    pub creator_uid: i32,
    /// Verified scheduling package.
    pub package_name: String,
    /// PendingIntent creator package, or scheduling package for listeners.
    pub source_package: Option<String>,
    // Immutable type from the SAME PendingIntent cached-info result used by the constructor.
    // No caller-supplied metadata, second query, or mutable authority is introduced.
    pub(crate) operation_kind: Option<PendingIntentKind>,
    // Same per-package object as other alarms in this delivery generation. Existing references
    // survive removal from mPriorities, just like the original Alarm.priorityClass field.
    pub(crate) priority_class: Option<std::sync::Arc<PriorityClass>>,
    /// Accepted delivery window length.
    pub window_length_millis: i64,
    /// Accepted repeat interval, or zero for one-shot delivery.
    pub repeat_interval_millis: i64,
    /// Number of coalesced repeat occurrences represented by this delivery.
    pub count: i32,
    /// Earliest elapsed delivery time imposed by each Alarm policy.
    pub policy_when_elapsed: [i64; POLICY_COUNT],
    /// Effective earliest elapsed delivery time.
    pub when_elapsed: i64,
    /// Effective latest elapsed delivery time.
    pub max_when_elapsed: i64,
    /// Authority that allowed exact scheduling.
    pub exact_allow_reason: ExactAllowReason,
    /// Original mIdleOptions value captured by set(), not a selector resolved at delivery time.
    pub idle_options: Option<native_framework::native_pending_intent_client::PendingIntentOptions>,
    /// Whether the next standby delivery consumes temporary reserve quota.
    pub using_reserve_quota: bool,
}

impl Alarm {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        id: u64,
        alarm_type: AlarmType,
        original_when_millis: i64,
        requested_when_elapsed: i64,
        window_length_millis: i64,
        repeat_interval_millis: i64,
        target: DeliveryTarget,
        listener_tag: Option<String>,
        work_source: Option<WorkSource>,
        flags: i32,
        alarm_clock: Option<AlarmClockInfo>,
        uid: i32,
        package_name: String,
        idle_options: Option<native_framework::native_pending_intent_client::PendingIntentOptions>,
        exact_allow_reason: ExactAllowReason,
    ) -> Result<Self, AlarmError> {
        let prefix = if alarm_type.is_wakeup() { "*walarm*:" } else { "*alarm*:" };
        let stats_tag = match &target {
            DeliveryTarget::PendingIntent(target) => target.operation.get_tag(Some(prefix))
                .map_err(AlarmError::PendingIntent)?
                .map(std::sync::Arc::<str>::from),
            DeliveryTarget::DirectListener { .. } => Some(std::sync::Arc::<str>::from(
                format!("{prefix}{}", listener_tag.as_deref().unwrap_or("null")))),
        };
        // Original makeTag precedes getCreatorPackage/getCreatorUid; those two getters share
        // PendingIntent.getCachedInfo. Keep filtered null/-1, not an empty package or caller UID.
        let (creator_uid, source_package, operation_kind) = match &target {
            DeliveryTarget::PendingIntent(target) => {
                let info = target.operation.info().map_err(AlarmError::PendingIntent)?;
                (info.creator_uid.map_or(-1, |uid| uid as i32), info.creator_package, Some(info.kind))
            }
            DeliveryTarget::DirectListener { .. } => (uid, Some(package_name.clone()), None),
        };
        let mut policy_when_elapsed = [0; POLICY_COUNT];
        policy_when_elapsed[POLICY_REQUESTER] = requested_when_elapsed;
        Ok(Self {
            stats_tag,
            id,
            alarm_type,
            original_when_millis,
            wakeup: alarm_type.is_wakeup(),
            target,
            listener_tag,
            work_source,
            flags,
            alarm_clock,
            uid,
            creator_uid,
            package_name,
            source_package,
            operation_kind,
            priority_class: None,
            window_length_millis,
            repeat_interval_millis,
            count: 0,
            policy_when_elapsed,
            when_elapsed: requested_when_elapsed,
            max_when_elapsed: clamp_positive(
                requested_when_elapsed.saturating_add(window_length_millis),
            ),
            exact_allow_reason,
            idle_options,
            using_reserve_quota: false,
        })
    }

    pub(crate) fn requested_elapsed(&self) -> i64 {
        self.policy_when_elapsed[POLICY_REQUESTER]
    }

    pub(crate) fn set_policy_elapsed(&mut self, index: usize, value: i64) -> bool {
        self.policy_when_elapsed[index] = value;
        let old_when = self.when_elapsed;
        let old_max = self.max_when_elapsed;
        self.when_elapsed = self.policy_when_elapsed.iter().copied().max().unwrap_or(0);
        let requested_max = clamp_positive(
            self.policy_when_elapsed[POLICY_REQUESTER].saturating_add(self.window_length_millis),
        );
        self.max_when_elapsed = cmp::max(requested_max, self.when_elapsed);
        old_when != self.when_elapsed || old_max != self.max_when_elapsed
    }

    pub(crate) fn matches_capability(&self, capability: &DeliveryIdentity) -> bool {
        &self.target.capability() == capability
    }

    pub(crate) fn matches_source_package(&self, package_name: &str) -> bool {
        self.source_package.as_deref() == Some(package_name)
    }

    pub(crate) fn is_exact(&self) -> bool {
        self.window_length_millis == 0
    }

    pub(crate) fn is_alarm_clock(&self) -> bool {
        self.alarm_clock.is_some()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Result of crossing the PendingIntent or listener delivery boundary.
pub enum DispatchOutcome {
    /// Target accepted delivery and will invoke its completion callback.
    Accepted,
    /// PendingIntent was canceled before delivery.
    PendingIntentCanceled,
    /// Direct listener Binder was already unreachable.
    ListenerUnreachable,
}

/// Retains the Resources producer error, including its original Throwable readout and identity.
#[derive(Clone, Debug)]
pub struct AlarmResourceFailure(pub std::sync::Arc<native_resources_read_abi::ResourceReadError>);
impl PartialEq for AlarmResourceFailure {
    fn eq(&self, other: &Self) -> bool { std::sync::Arc::ptr_eq(&self.0, &other.0) }
}
impl Eq for AlarmResourceFailure {}

/// A shared reference to the original failed Calendar construction.
#[derive(Clone, Debug)]
pub struct AlarmCalendarFailure(
    pub(crate) Arc<native_framework::native_core_oj::native_calendar::SelectedError>,
);
impl PartialEq for AlarmCalendarFailure {
    fn eq(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
}
impl Eq for AlarmCalendarFailure {}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Stable error classes returned across the Native Alarm integration boundary.
pub enum AlarmError {
    /// Actual callback failure retained across the shared Handler/LocalService boundary.
    Original(native_handler_runtime::CallbackFailure),
    /// Caller supplied an invalid API value.
    InvalidArgument(String),
    /// Caller identity or permission check failed.
    Security(String),
    /// Alarm owner state violated an invariant.
    IllegalState(String),
    /// Required live owner dependency was unavailable.
    DependencyUnavailable(String),
    /// Kernel timer backend returned a negative errno value.
    Kernel(i32),
    /// Delivery or completion owner returned an error.
    Delivery(String),
    /// Preserve the shared PendingIntent client's failure through the Alarm consumer.
    PendingIntent(native_framework::native_pending_intent_client::PendingIntentClientError),
    /// Original explicit TimeZone or SystemTimeZone failure, not a string-only substitute.
    TimeZone(crate::native_alarm::TimeZoneFailure),
    /// Original Calendar factory failure, retaining its source error.
    Calendar(AlarmCalendarFailure),
    /// Original SystemClockTime boot input failure, retaining any filesystem policy payload.
    ClockTime(crate::native_system_clock_time::InitializationFailure),
    /// Context retains original runtime / rethrowFromSystemServer status across this owner.
    Broadcast(native_framework::native_activity_thread_runtime::BroadcastSendError),
    /// Original Settings.System ContentResolver/provider operation on message 2.
    Settings(native_framework::native_content_runtime::ContentError),
    /// Original Context receiver registration exception, including its Binder payload.
    Receiver(std::sync::Arc<binder::Status>),
    /// Original Context/PowerManager exception, retained across Alarm dispatch.
    Power(std::sync::Arc<binder::Status>),
    /// Original Context permission or CompatChanges Binder exception.
    Framework(std::sync::Arc<binder::Status>),
    /// Original PackageManagerInternal query failure.
    Package(std::sync::Arc<binder::Status>),
    /// Original ActivityManagerInternal field/query failure.
    ActivityManager(std::sync::Arc<binder::Status>),
    /// Original DeviceIdleInternal local-service query failure.
    DeviceIdle(std::sync::Arc<binder::Status>),
    /// Original Resources query failure, without string-only replacement.
    Resources(AlarmResourceFailure),
}

impl std::fmt::Display for AlarmError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Original(cause) => std::fmt::Display::fmt(cause, formatter),
            Self::InvalidArgument(message) | Self::Security(message)
            | Self::IllegalState(message) | Self::DependencyUnavailable(message)
            | Self::Delivery(message) => formatter.write_str(message),
            Self::Kernel(errno) => write!(formatter, "Alarm kernel error: {errno}"),
            Self::PendingIntent(cause) => std::fmt::Display::fmt(cause, formatter),
            Self::TimeZone(cause) => std::fmt::Display::fmt(cause, formatter),
            Self::Calendar(cause) => std::fmt::Display::fmt(cause.0.as_ref(), formatter),
            Self::ClockTime(cause) => std::fmt::Display::fmt(cause, formatter),
            Self::Broadcast(cause) => std::fmt::Display::fmt(cause, formatter),
            Self::Settings(cause) => std::fmt::Display::fmt(cause, formatter),
            Self::Receiver(cause) => std::fmt::Display::fmt(cause, formatter),
            Self::Power(cause) => std::fmt::Display::fmt(cause, formatter),
            Self::Framework(cause) => std::fmt::Display::fmt(cause, formatter),
            Self::Package(cause) => std::fmt::Display::fmt(cause, formatter),
            Self::ActivityManager(cause) => std::fmt::Display::fmt(cause, formatter),
            Self::DeviceIdle(cause) => std::fmt::Display::fmt(cause, formatter),
            Self::Resources(cause) => std::fmt::Display::fmt(cause.0.as_ref(), formatter),
        }
    }
}

impl std::error::Error for AlarmError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Original(cause) => Some(cause), Self::PendingIntent(cause) => Some(cause), Self::TimeZone(cause) => Some(cause),
            Self::Calendar(cause) => Some(cause.0.as_ref()), Self::ClockTime(cause) => Some(cause),
            Self::Broadcast(cause) => Some(cause), Self::Settings(cause) => Some(cause),
            Self::Receiver(cause) | Self::Power(cause) | Self::Framework(cause) | Self::Package(cause)
            | Self::ActivityManager(cause) | Self::DeviceIdle(cause) => Some(cause.as_ref()),
            Self::Resources(cause) => Some(cause.0.as_ref()),
            _ => None }
    }
}

impl AlarmError {
    pub(crate) fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        if let Self::Original(error) = self { return error; }
        let status = match &self {
            Self::Receiver(status) | Self::Power(status) | Self::Framework(status)
            | Self::Package(status) | Self::ActivityManager(status) | Self::DeviceIdle(status) => Some(status.as_ref()),
            _ => None,
        };
        if let Some(original) = status.and_then(native_framework::native_binder_death::proxy::uncaught_exception) {
            return unsafe { native_handler_runtime::CallbackFailure::from_uncaught(original) };
        }
        native_handler_runtime::CallbackFailure::new(self)
    }
}

pub(crate) fn clamp_positive(value: i64) -> i64 {
    if value >= 0 {
        value
    } else {
        i64::MAX
    }
}

pub(crate) fn convert_to_elapsed(when: i64, alarm_type: AlarmType) -> i64 {
    if alarm_type.is_rtc() {
        let current = native_system_time::current_time_millis();
        let elapsed = native_system_clock_client::elapsed_realtime();
        when.wrapping_sub(current.wrapping_sub(elapsed))
    } else {
        when
    }
}

pub(crate) fn max_trigger_time(now: i64, trigger: i64, interval: i64) -> i64 {
    const MIN_FUZZABLE_INTERVAL: i64 = 10_000;
    const HOUR: i64 = 60 * 60 * 1000;
    let mut futurity = if interval == 0 {
        trigger.saturating_sub(now)
    } else {
        interval
    };
    if futurity < MIN_FUZZABLE_INTERVAL {
        futurity = 0;
    }
    let fuzz = futurity.saturating_mul(3) / 4;
    let mut maximum = clamp_positive(trigger.saturating_add(fuzz));
    if interval == 0 {
        maximum = cmp::min(maximum, trigger.saturating_add(HOUR));
    }
    maximum
}

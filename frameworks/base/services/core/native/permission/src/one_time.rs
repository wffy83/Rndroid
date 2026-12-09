// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! One-time permission session owner and its system-server main-loop events.
//!
//! Android 14 watches one UID per session, uses main-Handler uptime callbacks for the killed-app
//! grace period, and uses AlarmManager RTC wakeup alarms for background inactivity. The Rust owner
//! keeps those clocks and authorities distinct and attaches to the existing process main Looper;
//! it never creates a replacement main thread. Timeout calls leave main through the exact shared
//! `android.perm` Handler owned by `PermissionThread` before reaching PermissionController.

#[cfg(test)]
use super::permission_thread::PermissionThreadHandle;
use crate::native_activity_manager_runtime::uid_observer::{
    UidObserverCallbacks, UidObserverCallbackFailure, UidObserverConfig, UidObserverHandle, UidStateAuthority,
    UID_OBSERVER_GONE, UID_OBSERVER_PROCSTATE,
};
use native_framework::native_handler_runtime::{
    uptime_millis, CallbackToken, Handler, HandlerError, Looper, LooperError, MessageOptions,
    ObjectToken, PollResult, TypedEventDispatcher, TypedHandler,
};
pub use crate::native_permission_client::OneTimePackageUidSource;
use std::collections::BTreeMap;
#[cfg(target_os = "android")]
use std::ffi::c_void;
use std::fmt;
use std::io;
#[cfg(target_os = "android")]
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const PROCESS_STATE_FOREGROUND_SERVICE: i32 = 4;
const PROCESS_STATE_NONEXISTENT: i32 = 20;
const DEVICE_CONFIG_NAMESPACE_PERMISSIONS: &str = "permissions";
const DEVICE_CONFIG_ONE_TIME_KILLED_DELAY_MILLIS: &str = "one_time_permissions_killed_delay_millis";
const DEFAULT_KILLED_DELAY_MILLIS: i64 = 5_000;

/// Narrow live DeviceConfig projection consumed by Permission's one-time session owner.
///
/// ConfigInfrastructure attaches its process-shared client after API-34's
/// `InstallSystemProviders` phase. Implementations must perform the requested lookup against the
/// live owner on every call and apply `DeviceConfig.getLong`'s missing/null/malformed-value
/// default behavior. This Permission owner neither caches values nor substitutes a property or
/// file-backed source.
pub trait OneTimeDeviceConfigReader: Send + Sync + 'static {
    /// Returns one current DeviceConfig long value, or `default_value` only for
    /// missing/null/malformed values using `getLong` semantics.
    fn get_long(&self, namespace: &str, key: &str, default_value: i64) -> Result<i64, String>;
}

/// Dynamic permissions-namespace DeviceConfig source for the killed-app grace period.
///
/// Android reads `one_time_permissions_killed_delay_millis` whenever a caller supplies `-1`,
/// including when tightening an existing session. The value is not a system-server boot fact.
pub trait OneTimeKilledDelaySource: Send + Sync + 'static {
    /// Returns the current DeviceConfig grace period in milliseconds.
    fn default_killed_delay_millis(&self) -> Result<i64, String>;
}

/// Production DeviceConfig adapter for `OneTimePermissionUserManager`.
///
/// This keeps the permission-specific key/default decision with Permission while the actual
/// DeviceConfig authority remains external. Each `-1` session request reaches the supplied
/// reader directly; no value is retained by this adapter.
pub struct NativeOneTimeKilledDelaySource {
    device_config: Mutex<Option<Arc<dyn OneTimeDeviceConfigReader>>>,
}

impl NativeOneTimeKilledDelaySource {
    /// Creates an adapter around an already available live DeviceConfig owner projection.
    ///
    /// Production composition uses [`Self::new_unattached`] because Permission is constructed
    /// before API-34 installs SettingsProvider. This constructor remains useful for a host whose
    /// provider phase has already completed and for owner-local conformance tests.
    pub fn new(device_config: Arc<dyn OneTimeDeviceConfigReader>) -> Self {
        Self {
            device_config: Mutex::new(Some(device_config)),
        }
    }

    /// Creates the API-34 pre-`InstallSystemProviders` state.
    ///
    /// Until the real shared client is attached, a `-1` request observes the exact constant
    /// default used by `DeviceConfig.getLong`. No value is retained, no listener is registered,
    /// and no thread or executor is created.
    pub fn new_unattached() -> Self {
        Self {
            device_config: Mutex::new(None),
        }
    }

    /// Attaches ConfigInfrastructure's one process-shared, reconnecting read client.
    ///
    /// The edge is bound once at the SettingsProvider-ready phase. Binder death and reconnection
    /// remain the shared client's responsibility; Permission retains no property value or
    /// generation cache.
    pub fn attach_device_config(
        &self,
        device_config: Arc<dyn OneTimeDeviceConfigReader>,
    ) -> Result<(), String> {
        let mut binding = lock_unpoisoned(&self.device_config);
        if binding.is_some() {
            return Err("one-time DeviceConfig client is already attached".to_owned());
        }
        *binding = Some(device_config);
        Ok(())
    }
}

impl OneTimeKilledDelaySource for NativeOneTimeKilledDelaySource {
    fn default_killed_delay_millis(&self) -> Result<i64, String> {
        let device_config = lock_unpoisoned(&self.device_config).clone();
        let Some(device_config) = device_config else {
            return Ok(DEFAULT_KILLED_DELAY_MILLIS);
        };
        device_config.get_long(
            DEVICE_CONFIG_NAMESPACE_PERMISSIONS,
            DEVICE_CONFIG_ONE_TIME_KILLED_DELAY_MILLIS,
            DEFAULT_KILLED_DELAY_MILLIS,
        )
        .map_err(|error| {
            format!(
                "DeviceConfig {DEVICE_CONFIG_NAMESPACE_PERMISSIONS}/{DEVICE_CONFIG_ONE_TIME_KILLED_DELAY_MILLIS} read failed: {error}"
            )
        })
    }
}

#[cfg(test)]
struct FixedKilledDelaySource(i64);

#[cfg(test)]
impl OneTimeKilledDelaySource for FixedKilledDelaySource {
    fn default_killed_delay_millis(&self) -> Result<i64, String> {
        Ok(self.0)
    }
}

/// UID callbacks delivered by ActivityManager's existing observer contract.
pub trait OneTimeUidObserver: Send + Sync + 'static {
    /// No process remains for the UID.
    fn on_uid_gone(&self, uid: u32);

    /// ActivityManager process-state transition for the UID.
    fn on_uid_state_changed(&self, uid: u32, process_state: i32);
}

/// Activity-owner client used by the Permission session owner.
pub trait OneTimeActivitySource: Send + Sync + 'static {
    /// Registers GONE and PROCSTATE observation at the foreground-service cut point.
    fn register_uid_observer(
        &self,
        uid: u32,
        observer: Arc<dyn OneTimeUidObserver>,
    ) -> Result<(), String>;

    /// Unregisters the exact observer instance used for this session.
    fn unregister_uid_observer(&self, observer: Arc<dyn OneTimeUidObserver>) -> Result<(), String>;

    /// Returns ActivityManager's current `PROCESS_STATE_*` value.
    fn uid_process_state(&self, uid: u32) -> Result<i32, String>;
}

/// In-process client for the ActivityManager authority in the Native system_server host.
pub struct NativeOneTimeActivitySource {
    registrations: Mutex<BTreeMap<usize, NativeUidRegistration>>,
    authority: Arc<UidStateAuthority>,
}

impl NativeOneTimeActivitySource {
    /// Attaches Permission's one-time session owner to ActivityManager's local authority.
    pub fn new(authority: Arc<UidStateAuthority>) -> Self {
        Self {
            registrations: Mutex::new(BTreeMap::new()),
            authority,
        }
    }
}

impl OneTimeActivitySource for NativeOneTimeActivitySource {
    fn register_uid_observer(
        &self,
        uid: u32,
        observer: Arc<dyn OneTimeUidObserver>,
    ) -> Result<(), String> {
        let uid = i32::try_from(uid).map_err(|_| format!("Android UID {uid} exceeds i32"))?;
        let key = Arc::as_ptr(&observer) as *const () as usize;
        let mut registrations = lock_unpoisoned(&self.registrations);
        if registrations.contains_key(&key) {
            return Err("UID observer instance is already registered".to_owned());
        }
        let callback: Arc<dyn UidObserverCallbacks> =
            Arc::new(NativeOneTimeUidObserver { uid, observer });
        let handle = self
            .authority
            .observers()
            .register(
                callback,
                UidObserverConfig {
                    calling_uid: 1_000,
                    calling_package: None,
                    which: UID_OBSERVER_GONE | UID_OBSERVER_PROCSTATE,
                    cutpoint: PROCESS_STATE_FOREGROUND_SERVICE,
                    can_interact_across_users: true,
                    uids: None,
                },
            )
            .map_err(|error| error.to_string())?;
        registrations.insert(key, NativeUidRegistration { handle });
        Ok(())
    }

    fn unregister_uid_observer(&self, observer: Arc<dyn OneTimeUidObserver>) -> Result<(), String> {
        let key = Arc::as_ptr(&observer) as *const () as usize;
        let registration = lock_unpoisoned(&self.registrations)
            .remove(&key)
            .ok_or_else(|| "UID observer instance is not registered".to_owned())?;
        if self.authority.observers().unregister(registration.handle) {
            Ok(())
        } else {
            Err("ActivityManager UID observer was already unregistered".to_owned())
        }
    }

    fn uid_process_state(&self, uid: u32) -> Result<i32, String> {
        let uid = i32::try_from(uid).map_err(|_| format!("Android UID {uid} exceeds i32"))?;
        Ok(self.authority.uid_process_state_internal(uid))
    }
}

impl Drop for NativeOneTimeActivitySource {
    fn drop(&mut self) {
        let registrations = std::mem::take(
            self.registrations
                .get_mut()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
        for (_, registration) in registrations {
            self.authority.observers().unregister(registration.handle);
        }
    }
}

struct NativeUidRegistration {
    handle: UidObserverHandle,
}

struct NativeOneTimeUidObserver {
    uid: i32,
    observer: Arc<dyn OneTimeUidObserver>,
}

impl UidObserverCallbacks for NativeOneTimeUidObserver {
    fn on_uid_gone(&self, uid: i32, _disabled: bool) -> Result<(), String> {
        if uid == self.uid {
            self.observer.on_uid_gone(uid as u32);
        }
        Ok(())
    }

    fn on_uid_state_changed(
        &self,
        uid: i32,
        process_state: i32,
        _process_state_sequence: i64,
        _capability: i32,
    ) -> Result<(), UidObserverCallbackFailure> {
        if uid == self.uid {
            self.observer
                .on_uid_state_changed(uid as u32, process_state);
        }
        Ok(())
    }
}

/// AlarmManager delivery-completion token.
///
/// Android's Alarm owner holds its delivery wakelock until this token is completed. Implementations
/// must be idempotent because cleanup also completes a token that could not reach the main queue.
pub trait OneTimeAlarmCompletion: Send + Sync + 'static {
    /// Reports that the direct listener finished handling this alarm.
    fn complete(&self) -> Result<(), String>;
}

/// Callback delivered by the Alarm owner onto Permission's main typed queue.
pub trait OneTimeAlarmListener: Send + Sync + 'static {
    /// Exact RTC wakeup alarm delivery with the Alarm-owned wakelock completion token.
    fn on_alarm(&self, completion: Arc<dyn OneTimeAlarmCompletion>);
}

/// Alarm-owner client. RTC wakeup behavior must not be replaced by an uptime-only timer.
pub trait OneTimeAlarmSource: Send + Sync + 'static {
    /// Sets the exact RTC wakeup alarm associated with one listener instance.
    fn set_exact_rtc_wakeup(
        &self,
        trigger_wall_time_millis: i64,
        listener: Arc<dyn OneTimeAlarmListener>,
    ) -> Result<(), String>;

    /// Cancels the exact listener identity previously supplied to `set_exact_rtc_wakeup`.
    fn cancel(&self, listener: Arc<dyn OneTimeAlarmListener>) -> Result<(), String>;
}

/// Android production AlarmManager direct-listener client.
///
/// The Binder callback is owner-agnostic and only transports AlarmManager's completion token. The
/// Permission-specific listener moves that token onto the existing process-main typed queue.
#[cfg(target_os = "android")]
#[derive(Default)]
pub struct NativeOneTimeAlarmSource {
    inner: Arc<NativeAlarmSourceInner>,
}

#[cfg(target_os = "android")]
#[derive(Default)]
struct NativeAlarmSourceInner {
    registrations: Mutex<BTreeMap<usize, NativeAlarmRegistration>>,
}

#[cfg(target_os = "android")]
impl NativeOneTimeAlarmSource {
    /// Read-only reachability/protocol check against the existing AlarmManager service.
    pub fn config_version(&self) -> Result<i32, String> {
        let mut version = 0;
        let status = unsafe { native_alarm_get_config_version(&mut version) };
        if status == 0 {
            Ok(version)
        } else {
            Err(format!(
                "AlarmManager getConfigVersion failed with status {status}"
            ))
        }
    }
}

#[cfg(target_os = "android")]
impl OneTimeAlarmSource for NativeOneTimeAlarmSource {
    fn set_exact_rtc_wakeup(
        &self,
        trigger_wall_time_millis: i64,
        listener: Arc<dyn OneTimeAlarmListener>,
    ) -> Result<(), String> {
        let key = Arc::as_ptr(&listener) as *const () as usize;
        let mut registrations = lock_unpoisoned(&self.inner.registrations);
        if registrations.contains_key(&key) {
            return Err("alarm listener instance is already scheduled".to_owned());
        }
        let context = Box::into_raw(Box::new(NativeAlarmCallbackContext {
            listener,
            source: Arc::downgrade(&self.inner),
            registration_key: key,
        }));
        let raw = unsafe {
            native_alarm_listener_create(
                context.cast::<c_void>(),
                native_alarm_fired,
                destroy_native_alarm_context,
            )
        };
        let raw = NonNull::new(raw)
            .ok_or_else(|| "AlarmManager direct-listener allocation failed".to_owned())?;
        registrations.insert(key, NativeAlarmRegistration { raw });
        let status =
            unsafe { native_alarm_set_exact_rtc_wakeup(raw.as_ptr(), trigger_wall_time_millis) };
        if status == 0 {
            Ok(())
        } else {
            let registration = registrations
                .remove(&key)
                .expect("alarm registration was inserted before scheduling");
            unsafe { native_alarm_listener_release(registration.raw.as_ptr()) };
            Err(format!(
                "AlarmManager setExact RTC_WAKEUP failed with status {status}"
            ))
        }
    }

    fn cancel(&self, listener: Arc<dyn OneTimeAlarmListener>) -> Result<(), String> {
        let key = Arc::as_ptr(&listener) as *const () as usize;
        let Some(registration) = lock_unpoisoned(&self.inner.registrations).remove(&key) else {
            return Ok(());
        };
        let status = unsafe { native_alarm_cancel(registration.raw.as_ptr()) };
        unsafe { native_alarm_listener_release(registration.raw.as_ptr()) };
        if status == 0 {
            Ok(())
        } else {
            Err(format!(
                "AlarmManager cancel direct listener failed with status {status}"
            ))
        }
    }
}

#[cfg(target_os = "android")]
impl Drop for NativeAlarmSourceInner {
    fn drop(&mut self) {
        let registrations = std::mem::take(
            self.registrations
                .get_mut()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
        for (_, registration) in registrations {
            unsafe {
                native_alarm_cancel(registration.raw.as_ptr());
                native_alarm_listener_release(registration.raw.as_ptr());
            }
        }
    }
}

#[cfg(target_os = "android")]
struct NativeAlarmRegistration {
    raw: NonNull<NativeAlarmListenerOpaque>,
}

#[cfg(target_os = "android")]
unsafe impl Send for NativeAlarmRegistration {}

#[cfg(target_os = "android")]
struct NativeAlarmCallbackContext {
    listener: Arc<dyn OneTimeAlarmListener>,
    source: Weak<NativeAlarmSourceInner>,
    registration_key: usize,
}

#[cfg(target_os = "android")]
struct NativeOneTimeAlarmCompletion {
    raw: NonNull<NativeAlarmCompletionOpaque>,
    source: Weak<NativeAlarmSourceInner>,
    registration_key: usize,
}

#[cfg(target_os = "android")]
unsafe impl Send for NativeOneTimeAlarmCompletion {}

#[cfg(target_os = "android")]
unsafe impl Sync for NativeOneTimeAlarmCompletion {}

#[cfg(target_os = "android")]
impl OneTimeAlarmCompletion for NativeOneTimeAlarmCompletion {
    fn complete(&self) -> Result<(), String> {
        let status = unsafe { native_alarm_completion_complete(self.raw.as_ptr()) };
        if status == 0 {
            Ok(())
        } else {
            Err(format!(
                "AlarmManager direct-listener completion failed with status {status}"
            ))
        }
    }
}

#[cfg(target_os = "android")]
impl Drop for NativeOneTimeAlarmCompletion {
    fn drop(&mut self) {
        unsafe {
            native_alarm_completion_complete(self.raw.as_ptr());
        }
        if let Some(source) = self.source.upgrade() {
            if let Some(registration) =
                lock_unpoisoned(&source.registrations).remove(&self.registration_key)
            {
                unsafe { native_alarm_listener_release(registration.raw.as_ptr()) };
            }
        }
        unsafe { native_alarm_completion_release(self.raw.as_ptr()) };
    }
}

#[cfg(target_os = "android")]
extern "C" fn native_alarm_fired(
    context: *mut c_void,
    completion: *mut NativeAlarmCompletionOpaque,
) {
    if context.is_null() || completion.is_null() {
        return;
    }
    let context = unsafe { &*(context.cast::<NativeAlarmCallbackContext>()) };
    let completion: Arc<dyn OneTimeAlarmCompletion> = Arc::new(NativeOneTimeAlarmCompletion {
        raw: NonNull::new(completion).expect("completion checked non-null"),
        source: context.source.clone(),
        registration_key: context.registration_key,
    });
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        context.listener.on_alarm(completion);
    }));
}

#[cfg(target_os = "android")]
extern "C" fn destroy_native_alarm_context(context: *mut c_void) {
    if !context.is_null() {
        unsafe { drop(Box::from_raw(context.cast::<NativeAlarmCallbackContext>())) };
    }
}

/// PermissionController consumer invoked when a one-time session expires.
pub trait OneTimePermissionTimeoutSink: Send + Sync + 'static {
    /// Resolves the target user's PermissionController component and attaches its connector to
    /// the already-created process-shared `android.perm` Handler.
    fn prepare_user(&self, user_id: u32, permission_handler: &Handler) -> Result<(), String>;

    /// Requests revocation of one-time grants for the package in its Android user.
    fn notify_timeout(&self, user_id: u32, package_name: &str) -> Result<(), String>;
}

trait OneTimeTimeoutDispatcher: Send + Sync + 'static {
    fn dispatch_timeout(&self, user_id: u32, package_name: &str) -> Result<(), String>;
}

struct DirectOneTimeTimeoutDispatcher {
    sink: Arc<dyn OneTimePermissionTimeoutSink>,
}

impl OneTimeTimeoutDispatcher for DirectOneTimeTimeoutDispatcher {
    fn dispatch_timeout(&self, user_id: u32, package_name: &str) -> Result<(), String> {
        self.sink.notify_timeout(user_id, package_name)
    }
}

#[cfg(test)]
struct QueuedTestOneTimeTimeoutDispatcher {
    permission_thread: PermissionThreadHandle,
}

#[cfg(test)]
impl OneTimeTimeoutDispatcher for QueuedTestOneTimeTimeoutDispatcher {
    fn dispatch_timeout(&self, user_id: u32, package_name: &str) -> Result<(), String> {
        self.permission_thread
            .notify_one_time_permission_session_timeout(user_id, package_name)
            .map_err(|error| error.to_string())
    }
}

/// Wall-clock source used only for AlarmManager's `RTC_WAKEUP` trigger.
pub trait OneTimeWallClock: Send + Sync + 'static {
    /// Current Unix wall-clock time in milliseconds.
    fn now_millis(&self) -> i64;
}

/// Production wall-clock source.
pub struct SystemOneTimeWallClock;

impl OneTimeWallClock for SystemOneTimeWallClock {
    fn now_millis(&self) -> i64 {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_millis();
        i64::try_from(millis).unwrap_or(i64::MAX)
    }
}

/// One retained operational diagnostic. Android logs these failures and continues teardown.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OneTimePermissionDiagnostic {
    /// Package UID lookup failed.
    PackageUidLookupFailed {
        /// Package requested by the caller.
        package_name: String,
        /// Package-owner diagnostic.
        error: String,
    },
    /// ActivityManager observer registration failed; the session expires fail-closed.
    ObserverRegistrationFailed {
        /// Full Android UID.
        uid: u32,
        /// Activity-owner diagnostic.
        error: String,
    },
    /// Current ActivityManager process state could not be obtained; the session expires.
    ProcessStateQueryFailed {
        /// Full Android UID.
        uid: u32,
        /// Activity-owner diagnostic.
        error: String,
    },
    /// ActivityManager observer teardown failed.
    ObserverUnregistrationFailed {
        /// Full Android UID.
        uid: u32,
        /// Activity-owner diagnostic.
        error: String,
    },
    /// AlarmManager exact wakeup scheduling failed; the session expires fail-closed.
    AlarmScheduleFailed {
        /// Full Android UID.
        uid: u32,
        /// Alarm-owner diagnostic.
        error: String,
    },
    /// AlarmManager cancellation failed during a state transition or teardown.
    AlarmCancellationFailed {
        /// Full Android UID.
        uid: u32,
        /// Alarm-owner diagnostic.
        error: String,
    },
    /// AlarmManager rejected the post-dispatch direct-listener completion.
    AlarmCompletionFailed {
        /// Full Android UID.
        uid: u32,
        /// Alarm-owner diagnostic.
        error: String,
    },
    /// The process main queue rejected a required typed event.
    MainQueueRejected {
        /// Full Android UID when the event is session-scoped.
        uid: Option<u32>,
        /// Queue diagnostic.
        error: String,
    },
    /// The shared `android.perm` Handler or its connector rejected the timeout notification.
    TimeoutNotificationFailed {
        /// Package whose one-time session expired.
        package_name: String,
        /// `android.perm`/connector diagnostic.
        error: String,
    },
}

/// Owner-local one-time permission sessions for one Android user.
pub struct OneTimePermissionUserManager {
    inner: Arc<ManagerInner>,
    // Production retains only its process-main typed adapter and the direct timeout sink. The
    // process-main Looper remains exclusively owned and polled by the system-server main thread;
    // PermissionControllerManager performs the sole cross-thread post to `android.perm`.
    owned_main_queue: Option<OneTimeMainQueueHandle>,
}

impl OneTimePermissionUserManager {
    /// Test-only constructor around explicit owners and isolated Handler fixtures.
    #[allow(clippy::too_many_arguments)]
    #[cfg(test)]
    pub fn new(
        user_id: u32,
        default_killed_delay_millis: i64,
        packages: Arc<dyn OneTimePackageUidSource>,
        activity: Arc<dyn OneTimeActivitySource>,
        alarms: Arc<dyn OneTimeAlarmSource>,
        permission_thread: PermissionThreadHandle,
        wall_clock: Arc<dyn OneTimeWallClock>,
        main_queue: OneTimeMainQueueHandle,
    ) -> Self {
        Self::new_with_dispatcher(
            user_id,
            Arc::new(FixedKilledDelaySource(default_killed_delay_millis)),
            packages,
            activity,
            alarms,
            Arc::new(QueuedTestOneTimeTimeoutDispatcher { permission_thread }),
            wall_clock,
            main_queue,
        )
    }

    /// Creates a production manager whose `-1` grace period reads live DeviceConfig per call.
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_killed_delay_source(
        user_id: u32,
        killed_delay_source: Arc<dyn OneTimeKilledDelaySource>,
        packages: Arc<dyn OneTimePackageUidSource>,
        activity: Arc<dyn OneTimeActivitySource>,
        alarms: Arc<dyn OneTimeAlarmSource>,
        timeout_sink: Arc<dyn OneTimePermissionTimeoutSink>,
        wall_clock: Arc<dyn OneTimeWallClock>,
        main_queue: OneTimeMainQueueHandle,
    ) -> Self {
        Self::new_with_dispatcher(
            user_id,
            killed_delay_source,
            packages,
            activity,
            alarms,
            Arc::new(DirectOneTimeTimeoutDispatcher { sink: timeout_sink }),
            wall_clock,
            main_queue,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn new_with_dispatcher(
        user_id: u32,
        killed_delay_source: Arc<dyn OneTimeKilledDelaySource>,
        packages: Arc<dyn OneTimePackageUidSource>,
        activity: Arc<dyn OneTimeActivitySource>,
        alarms: Arc<dyn OneTimeAlarmSource>,
        timeout_dispatcher: Arc<dyn OneTimeTimeoutDispatcher>,
        wall_clock: Arc<dyn OneTimeWallClock>,
        main_queue: OneTimeMainQueueHandle,
    ) -> Self {
        let inner = Arc::new(ManagerInner {
            user_id,
            killed_delay_source,
            packages,
            activity,
            alarms,
            timeout_dispatcher,
            wall_clock,
            main_queue,
            state: Mutex::new(ManagerState::default()),
            diagnostics: Mutex::new(Vec::new()),
        });
        inner.main_queue.bind_manager(Arc::downgrade(&inner));
        Self {
            inner,
            owned_main_queue: None,
        }
    }

    /// Production owned-main-queue constructor with the live DeviceConfig source.
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_owned_main_queue_and_killed_delay_source(
        user_id: u32,
        killed_delay_source: Arc<dyn OneTimeKilledDelaySource>,
        packages: Arc<dyn OneTimePackageUidSource>,
        activity: Arc<dyn OneTimeActivitySource>,
        alarms: Arc<dyn OneTimeAlarmSource>,
        timeout_sink: Arc<dyn OneTimePermissionTimeoutSink>,
        wall_clock: Arc<dyn OneTimeWallClock>,
        main_queue: OneTimeMainQueue,
    ) -> Self {
        let main_queue_handle = main_queue.transfer_adapter_ownership();
        let mut manager = Self::new_with_killed_delay_source(
            user_id,
            killed_delay_source,
            packages,
            activity,
            alarms,
            timeout_sink,
            wall_clock,
            main_queue_handle.clone(),
        );
        manager.owned_main_queue = Some(main_queue_handle);
        manager
    }

    /// Starts or aggressively tightens one package's existing UID-scoped session.
    ///
    /// Returns `Ok(false)` for an unknown/uninstalled package or after owner shutdown, matching
    /// the Java service's no-result/log-only behavior. A live DeviceConfig authority failure is
    /// returned before session state or asynchronous effects are changed.
    pub fn start_session(
        &self,
        package_name: &str,
        timeout_millis: i64,
        revoke_after_killed_delay_millis: i64,
    ) -> Result<bool, String> {
        self.inner.start_session(
            package_name,
            timeout_millis,
            revoke_after_killed_delay_millis,
        )
    }

    /// Stops a package's UID-scoped session without notifying PermissionController.
    pub fn stop_session(&self, package_name: &str) -> bool {
        self.inner.stop_session(package_name)
    }

    /// Cancels a session when Package reports `ACTION_UID_REMOVED`.
    pub fn on_uid_removed(&self, uid: u32) -> bool {
        self.inner.cancel_uid(uid)
    }

    /// Number of active UID-scoped sessions.
    pub fn active_session_count(&self) -> usize {
        lock_unpoisoned(&self.inner.state).sessions.len()
    }

    /// Drains backend and lifecycle diagnostics.
    pub fn drain_diagnostics(&self) -> Vec<OneTimePermissionDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.inner.diagnostics))
    }

    /// Cancels alarms/observers and rejects future sessions without timeout callbacks.
    pub fn shutdown(&self) {
        self.inner.shutdown();
        if let Some(main_queue) = &self.owned_main_queue {
            main_queue.quit_adapter();
        }
    }
}

impl Drop for OneTimePermissionUserManager {
    fn drop(&mut self) {
        self.inner.shutdown();
        if let Some(main_queue) = &self.owned_main_queue {
            main_queue.quit_adapter();
        }
    }
}

struct ManagerInner {
    user_id: u32,
    killed_delay_source: Arc<dyn OneTimeKilledDelaySource>,
    packages: Arc<dyn OneTimePackageUidSource>,
    activity: Arc<dyn OneTimeActivitySource>,
    alarms: Arc<dyn OneTimeAlarmSource>,
    timeout_dispatcher: Arc<dyn OneTimeTimeoutDispatcher>,
    wall_clock: Arc<dyn OneTimeWallClock>,
    main_queue: OneTimeMainQueueHandle,
    state: Mutex<ManagerState>,
    diagnostics: Mutex<Vec<OneTimePermissionDiagnostic>>,
}

#[derive(Default)]
struct ManagerState {
    sessions: BTreeMap<u32, Session>,
    next_generation: u64,
    shutting_down: bool,
}

struct Session {
    key: SessionKey,
    package_name: String,
    timeout_millis: i64,
    killed_delay_millis: i64,
    timer_start_wall_millis: Option<i64>,
    alarm_set: bool,
    observer_registered: bool,
    observer: Arc<dyn OneTimeUidObserver>,
    alarm_listener: Arc<dyn OneTimeAlarmListener>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct SessionKey {
    uid: u32,
    generation: u64,
}

#[derive(Clone, Copy)]
enum ObservedUidState {
    Gone,
    Timer,
    Active,
}

enum Effect {
    CancelKilledCallback {
        key: SessionKey,
    },
    ScheduleKilledCallback {
        key: SessionKey,
        delay_millis: i64,
    },
    SetAlarm {
        key: SessionKey,
        trigger_wall_time_millis: i64,
        listener: Arc<dyn OneTimeAlarmListener>,
    },
    CancelAlarm {
        key: SessionKey,
        listener: Arc<dyn OneTimeAlarmListener>,
    },
    UnregisterObserver {
        key: SessionKey,
        observer: Arc<dyn OneTimeUidObserver>,
    },
    PostTimeout {
        uid: u32,
        package_name: String,
    },
}

impl ManagerInner {
    fn start_session(
        self: &Arc<Self>,
        package_name: &str,
        timeout_millis: i64,
        killed_delay_millis: i64,
    ) -> Result<bool, String> {
        if lock_unpoisoned(&self.state).shutting_down {
            return Ok(false);
        }
        let uid = match self.packages.package_uid(self.user_id, package_name) {
            Ok(Some(uid)) => uid,
            Ok(None) => return Ok(false),
            Err(error) => {
                self.push_diagnostic(OneTimePermissionDiagnostic::PackageUidLookupFailed {
                    package_name: package_name.to_owned(),
                    error,
                });
                return Ok(false);
            }
        };
        let killed_delay_millis = if killed_delay_millis == -1 {
            self.killed_delay_source.default_killed_delay_millis()?
        } else {
            killed_delay_millis
        };

        let existing_key = {
            let mut state = lock_unpoisoned(&self.state);
            if state.shutting_down {
                return Ok(false);
            }
            state.sessions.get_mut(&uid).map(|session| {
                session.timeout_millis = session.timeout_millis.min(timeout_millis);
                session.killed_delay_millis = session.killed_delay_millis.min(killed_delay_millis);
                session.key
            })
        };
        if let Some(key) = existing_key {
            self.refresh_uid_state(key);
            return Ok(true);
        }

        let (key, observer, alarm_listener) = {
            let mut state = lock_unpoisoned(&self.state);
            if state.shutting_down {
                return Ok(false);
            }
            state.next_generation = state.next_generation.wrapping_add(1);
            let key = SessionKey {
                uid,
                generation: state.next_generation,
            };
            let observer: Arc<dyn OneTimeUidObserver> = Arc::new(SessionUidObserver {
                manager: Arc::downgrade(self),
                key,
            });
            let alarm_listener: Arc<dyn OneTimeAlarmListener> = Arc::new(SessionAlarmListener {
                manager: Arc::downgrade(self),
                main_queue: self.main_queue.clone(),
                key,
            });
            state.sessions.insert(
                uid,
                Session {
                    key,
                    package_name: package_name.to_owned(),
                    timeout_millis,
                    killed_delay_millis,
                    timer_start_wall_millis: None,
                    alarm_set: false,
                    observer_registered: false,
                    observer: Arc::clone(&observer),
                    alarm_listener: Arc::clone(&alarm_listener),
                },
            );
            (key, observer, alarm_listener)
        };
        drop(alarm_listener);

        if let Err(error) = self
            .activity
            .register_uid_observer(uid, Arc::clone(&observer))
        {
            self.push_diagnostic(OneTimePermissionDiagnostic::ObserverRegistrationFailed {
                uid,
                error,
            });
            self.finish_session(key, true);
            return Ok(true);
        }

        let retained = {
            let mut state = lock_unpoisoned(&self.state);
            state
                .sessions
                .get_mut(&uid)
                .filter(|session| session.key == key)
                .map(|session| session.observer_registered = true)
                .is_some()
        };
        if !retained {
            if let Err(error) = self.activity.unregister_uid_observer(observer) {
                self.push_diagnostic(OneTimePermissionDiagnostic::ObserverUnregistrationFailed {
                    uid,
                    error,
                });
            }
            return Ok(true);
        }
        self.refresh_uid_state(key);
        Ok(true)
    }

    fn stop_session(self: &Arc<Self>, package_name: &str) -> bool {
        let uid = match self.packages.package_uid(self.user_id, package_name) {
            Ok(Some(uid)) => uid,
            Ok(None) => return false,
            Err(error) => {
                self.push_diagnostic(OneTimePermissionDiagnostic::PackageUidLookupFailed {
                    package_name: package_name.to_owned(),
                    error,
                });
                return false;
            }
        };
        self.cancel_uid(uid)
    }

    fn cancel_uid(self: &Arc<Self>, uid: u32) -> bool {
        let effects = {
            let mut state = lock_unpoisoned(&self.state);
            let Some(key) = state.sessions.get(&uid).map(|session| session.key) else {
                return false;
            };
            remove_session_locked(&mut state, key, false)
        };
        self.apply_effects(effects);
        true
    }

    fn refresh_uid_state(self: &Arc<Self>, key: SessionKey) {
        match self.activity.uid_process_state(key.uid) {
            Ok(process_state) => self.transition(key, classify_current_state(process_state)),
            Err(error) => {
                self.push_diagnostic(OneTimePermissionDiagnostic::ProcessStateQueryFailed {
                    uid: key.uid,
                    error,
                });
                self.finish_session(key, true);
            }
        }
    }

    fn transition(self: &Arc<Self>, key: SessionKey, observed: ObservedUidState) {
        let now_wall = self.wall_clock.now_millis();
        let effects = {
            let mut state = lock_unpoisoned(&self.state);
            let Some(session) = state
                .sessions
                .get_mut(&key.uid)
                .filter(|session| session.key == key)
            else {
                return;
            };
            let mut effects = vec![Effect::CancelKilledCallback { key }];
            let mut expire = false;
            match observed {
                ObservedUidState::Gone => {
                    if session.killed_delay_millis == 0 {
                        expire = true;
                    } else {
                        effects.push(Effect::ScheduleKilledCallback {
                            key,
                            delay_millis: session.killed_delay_millis,
                        });
                    }
                }
                ObservedUidState::Timer => {
                    if session.timer_start_wall_millis.is_none() {
                        session.timer_start_wall_millis = Some(now_wall);
                        let trigger = now_wall.saturating_add(session.timeout_millis);
                        session.alarm_set = true;
                        if trigger > now_wall {
                            effects.push(Effect::SetAlarm {
                                key,
                                trigger_wall_time_millis: trigger,
                                listener: Arc::clone(&session.alarm_listener),
                            });
                        } else {
                            expire = true;
                        }
                    }
                }
                ObservedUidState::Active => {
                    session.timer_start_wall_millis = None;
                    if session.alarm_set {
                        session.alarm_set = false;
                        effects.push(Effect::CancelAlarm {
                            key,
                            listener: Arc::clone(&session.alarm_listener),
                        });
                    }
                }
            }
            if expire {
                effects.extend(remove_session_locked(&mut state, key, true));
            }
            effects
        };
        self.apply_effects(effects);
    }

    fn finish_session(self: &Arc<Self>, key: SessionKey, notify: bool) {
        let effects = {
            let mut state = lock_unpoisoned(&self.state);
            remove_session_locked(&mut state, key, notify)
        };
        self.apply_effects(effects);
    }

    fn on_killed_delay_elapsed(self: &Arc<Self>, key: SessionKey) {
        match self.activity.uid_process_state(key.uid) {
            Ok(PROCESS_STATE_NONEXISTENT) => self.finish_session(key, true),
            Ok(process_state) => self.transition(key, classify_current_state(process_state)),
            Err(error) => {
                self.push_diagnostic(OneTimePermissionDiagnostic::ProcessStateQueryFailed {
                    uid: key.uid,
                    error,
                });
                self.finish_session(key, true);
            }
        }
    }

    fn on_alarm_fired(self: &Arc<Self>, key: SessionKey) {
        let effects = {
            let mut state = lock_unpoisoned(&self.state);
            let Some(session) = state
                .sessions
                .get_mut(&key.uid)
                .filter(|session| session.key == key && session.alarm_set)
            else {
                return;
            };
            session.alarm_set = false;
            remove_session_locked(&mut state, key, true)
        };
        self.apply_effects(effects);
    }

    fn notify_timeout(&self, package_name: String) {
        if let Err(error) = self
            .timeout_dispatcher
            .dispatch_timeout(self.user_id, &package_name)
        {
            self.push_diagnostic(OneTimePermissionDiagnostic::TimeoutNotificationFailed {
                package_name,
                error,
            });
        }
    }

    fn apply_effects(self: &Arc<Self>, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::CancelKilledCallback { key } => {
                    self.main_queue.cancel(MainToken::KilledDelay(key));
                }
                Effect::ScheduleKilledCallback { key, delay_millis } => {
                    if let Err(error) = self.main_queue.schedule_after(
                        MainToken::KilledDelay(key),
                        delay_millis,
                        MainEvent::KilledDelayElapsed(key),
                    ) {
                        self.push_diagnostic(OneTimePermissionDiagnostic::MainQueueRejected {
                            uid: Some(key.uid),
                            error: error.to_string(),
                        });
                    }
                }
                Effect::SetAlarm {
                    key,
                    trigger_wall_time_millis,
                    listener,
                } => {
                    if let Err(error) = self
                        .alarms
                        .set_exact_rtc_wakeup(trigger_wall_time_millis, listener)
                    {
                        self.push_diagnostic(OneTimePermissionDiagnostic::AlarmScheduleFailed {
                            uid: key.uid,
                            error,
                        });
                        self.finish_session(key, true);
                    }
                }
                Effect::CancelAlarm { key, listener } => {
                    if let Err(error) = self.alarms.cancel(listener) {
                        self.push_diagnostic(
                            OneTimePermissionDiagnostic::AlarmCancellationFailed {
                                uid: key.uid,
                                error,
                            },
                        );
                    }
                }
                Effect::UnregisterObserver { key, observer } => {
                    if let Err(error) = self.activity.unregister_uid_observer(observer) {
                        self.push_diagnostic(
                            OneTimePermissionDiagnostic::ObserverUnregistrationFailed {
                                uid: key.uid,
                                error,
                            },
                        );
                    }
                }
                Effect::PostTimeout { uid, package_name } => {
                    if let Err(error) = self
                        .main_queue
                        .post(MainEvent::NotifyTimeout { package_name })
                    {
                        self.push_diagnostic(OneTimePermissionDiagnostic::MainQueueRejected {
                            uid: Some(uid),
                            error: error.to_string(),
                        });
                    }
                }
            }
        }
    }

    fn dispatch_main_event(self: &Arc<Self>, event: MainEvent) {
        match event {
            MainEvent::KilledDelayElapsed(key) => self.on_killed_delay_elapsed(key),
            MainEvent::AlarmFired { key, completion } => {
                self.on_alarm_fired(key);
                if let Err(error) = completion.complete() {
                    self.push_diagnostic(OneTimePermissionDiagnostic::AlarmCompletionFailed {
                        uid: key.uid,
                        error,
                    });
                }
            }
            MainEvent::NotifyTimeout { package_name } => self.notify_timeout(package_name),
        }
    }

    fn shutdown(self: &Arc<Self>) {
        let effects = {
            let mut state = lock_unpoisoned(&self.state);
            if state.shutting_down {
                return;
            }
            state.shutting_down = true;
            let keys: Vec<SessionKey> =
                state.sessions.values().map(|session| session.key).collect();
            keys.into_iter()
                .flat_map(|key| remove_session_locked(&mut state, key, false))
                .collect()
        };
        self.apply_effects(effects);
    }

    fn push_diagnostic(&self, diagnostic: OneTimePermissionDiagnostic) {
        lock_unpoisoned(&self.diagnostics).push(diagnostic);
    }
}

fn remove_session_locked(state: &mut ManagerState, key: SessionKey, notify: bool) -> Vec<Effect> {
    if state
        .sessions
        .get(&key.uid)
        .map_or(true, |session| session.key != key)
    {
        return Vec::new();
    }
    let session = state
        .sessions
        .remove(&key.uid)
        .expect("session key checked");
    let mut effects = vec![Effect::CancelKilledCallback { key }];
    if session.alarm_set {
        effects.push(Effect::CancelAlarm {
            key,
            listener: Arc::clone(&session.alarm_listener),
        });
    }
    if session.observer_registered {
        effects.push(Effect::UnregisterObserver {
            key,
            observer: session.observer,
        });
    }
    if notify {
        effects.push(Effect::PostTimeout {
            uid: key.uid,
            package_name: session.package_name,
        });
    }
    effects
}

fn classify_current_state(process_state: i32) -> ObservedUidState {
    if process_state == PROCESS_STATE_NONEXISTENT {
        ObservedUidState::Gone
    } else if process_state > PROCESS_STATE_FOREGROUND_SERVICE {
        ObservedUidState::Timer
    } else {
        ObservedUidState::Active
    }
}

struct SessionUidObserver {
    manager: Weak<ManagerInner>,
    key: SessionKey,
}

impl OneTimeUidObserver for SessionUidObserver {
    fn on_uid_gone(&self, uid: u32) {
        if uid == self.key.uid {
            if let Some(manager) = self.manager.upgrade() {
                manager.transition(self.key, ObservedUidState::Gone);
            }
        }
    }

    fn on_uid_state_changed(&self, uid: u32, process_state: i32) {
        if uid != self.key.uid {
            return;
        }
        let observed = if process_state > PROCESS_STATE_FOREGROUND_SERVICE
            && process_state != PROCESS_STATE_NONEXISTENT
        {
            ObservedUidState::Timer
        } else {
            ObservedUidState::Active
        };
        if let Some(manager) = self.manager.upgrade() {
            manager.transition(self.key, observed);
        }
    }
}

struct SessionAlarmListener {
    manager: Weak<ManagerInner>,
    main_queue: OneTimeMainQueueHandle,
    key: SessionKey,
}

impl OneTimeAlarmListener for SessionAlarmListener {
    fn on_alarm(&self, completion: Arc<dyn OneTimeAlarmCompletion>) {
        if let Err(error) = self.main_queue.post(MainEvent::AlarmFired {
            key: self.key,
            completion: Arc::clone(&completion),
        }) {
            if let Some(manager) = self.manager.upgrade() {
                manager.push_diagnostic(OneTimePermissionDiagnostic::MainQueueRejected {
                    uid: Some(self.key.uid),
                    error: error.to_string(),
                });
                if let Err(error) = completion.complete() {
                    manager.push_diagnostic(OneTimePermissionDiagnostic::AlarmCompletionFailed {
                        uid: self.key.uid,
                        error,
                    });
                }
            } else {
                let _ = completion.complete();
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum MainToken {
    KilledDelay(SessionKey),
}

enum MainEvent {
    KilledDelayElapsed(SessionKey),
    AlarmFired {
        key: SessionKey,
        completion: Arc<dyn OneTimeAlarmCompletion>,
    },
    NotifyTimeout {
        package_name: String,
    },
}

struct MainEnvelope {
    token: Option<(MainToken, CallbackToken)>,
    event: MainEvent,
}

#[derive(Default)]
struct MainQueueState {
    tokens: BTreeMap<MainToken, CallbackToken>,
    manager: Option<Weak<ManagerInner>>,
    pending_events: usize,
    dispatched_events: u64,
    quitting: bool,
}

/// Error returned by the process-main typed Handler adapter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OneTimeMainQueueError {
    /// Queue shutdown has started.
    QueueClosed,
    /// The real process-main Looper is owned elsewhere and cannot be polled by this adapter.
    LooperUnavailable,
    /// Dispatch was attempted from a thread other than the attached process main thread.
    WrongThread,
    /// The generic shared Runtime reported a libutils polling failure.
    PollFailed,
}

impl fmt::Display for OneTimeMainQueueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QueueClosed => formatter.write_str("one-time main queue has quit"),
            Self::LooperUnavailable => formatter.write_str("process main Looper is unavailable"),
            Self::WrongThread => formatter.write_str("one-time main queue dispatched off main"),
            Self::PollFailed => formatter.write_str("process main Looper poll failed"),
        }
    }
}

impl std::error::Error for OneTimeMainQueueError {}

/// Result of one isolated main-loop poll/dispatch iteration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OneTimeMainPollResult {
    /// One due typed event was dispatched.
    Dispatched,
    /// libutils woke without a due one-time event.
    Woken,
    /// This adapter completed shutdown; the process main Looper remains separately owned.
    Quit,
}

struct MainQueueShared {
    queue: Mutex<MainQueueState>,
}

/// Cloneable producer for one-time events targeting the existing process main Handler.
#[derive(Clone)]
pub struct OneTimeMainQueueHandle {
    shared: Arc<MainQueueShared>,
    handler: TypedHandler<MainEnvelope>,
    owner_token: ObjectToken,
}

impl OneTimeMainQueueHandle {
    fn bind_manager(&self, manager: Weak<ManagerInner>) {
        let mut queue = lock_unpoisoned(&self.shared.queue);
        assert!(
            queue.manager.as_ref().and_then(Weak::upgrade).is_none(),
            "one-time main Handler is already bound to a live manager"
        );
        queue.manager = Some(manager);
    }

    fn post(&self, event: MainEvent) -> Result<(), OneTimeMainQueueError> {
        self.enqueue(None, uptime_millis(), event)
    }

    fn schedule_after(
        &self,
        token: MainToken,
        delay_millis: i64,
        event: MainEvent,
    ) -> Result<(), OneTimeMainQueueError> {
        let delay_millis = u64::try_from(delay_millis.max(0)).unwrap_or(u64::MAX);
        let deadline = uptime_millis().saturating_add(delay_millis);
        self.enqueue(Some(token), deadline, event)
    }

    fn enqueue(
        &self,
        token: Option<MainToken>,
        deadline_millis: u64,
        event: MainEvent,
    ) -> Result<(), OneTimeMainQueueError> {
        let mut queue = lock_unpoisoned(&self.shared.queue);
        if queue.quitting {
            return Err(OneTimeMainQueueError::QueueClosed);
        }
        let callback_token = token.map(|token| {
            if let Some(previous) = queue.tokens.remove(&token) {
                let removed = self
                    .handler
                    .handler()
                    .remove_callbacks(previous, Some(self.owner_token));
                queue.pending_events = queue.pending_events.saturating_sub(removed);
            }
            CallbackToken::new()
        });
        let what = main_event_what(&event);
        self.handler
            .send_at_time(
                MainEnvelope {
                    token: token.zip(callback_token),
                    event,
                },
                deadline_millis,
                MessageOptions {
                    what,
                    object_token: Some(self.owner_token),
                    callback_token,
                    ..MessageOptions::default()
                },
            )
            .map_err(map_main_handler_error)?;
        if let Some((token, callback_token)) = token.zip(callback_token) {
            queue.tokens.insert(token, callback_token);
        }
        queue.pending_events = queue.pending_events.saturating_add(1);
        Ok(())
    }

    fn cancel(&self, token: MainToken) {
        let mut queue = lock_unpoisoned(&self.shared.queue);
        if let Some(callback_token) = queue.tokens.remove(&token) {
            let removed = self
                .handler
                .handler()
                .remove_callbacks(callback_token, Some(self.owner_token));
            queue.pending_events = queue.pending_events.saturating_sub(removed);
        }
    }

    fn quit_adapter(&self) {
        let mut queue = lock_unpoisoned(&self.shared.queue);
        if queue.quitting {
            return;
        }
        queue.quitting = true;
        let removed = self
            .handler
            .handler()
            .remove_callbacks_and_messages(Some(self.owner_token))
            .unwrap_or(0);
        queue.pending_events = queue.pending_events.saturating_sub(removed);
        queue.tokens.clear();
        queue.manager = None;
    }

    #[cfg(test)]
    fn has(&self, token: MainToken) -> bool {
        lock_unpoisoned(&self.shared.queue)
            .tokens
            .contains_key(&token)
    }
}

struct MainEventDispatcher {
    shared: Weak<MainQueueShared>,
}

impl TypedEventDispatcher<MainEnvelope> for MainEventDispatcher {
    fn dispatch(&self, envelope: MainEnvelope) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let manager = {
            let mut queue = lock_unpoisoned(&shared.queue);
            queue.pending_events = queue.pending_events.saturating_sub(1);
            queue.dispatched_events = queue.dispatched_events.saturating_add(1);
            if let Some((token, callback_token)) = envelope.token {
                if queue.tokens.get(&token) == Some(&callback_token) {
                    queue.tokens.remove(&token);
                }
            }
            queue.manager.as_ref().and_then(Weak::upgrade)
        };
        if let Some(manager) = manager {
            manager.dispatch_main_event(envelope.event);
        }
    }
}

/// One-time Permission adapter attached to the existing process-main Handler.
pub struct OneTimeMainQueue {
    handle: OneTimeMainQueueHandle,
    test_looper: Option<Looper>,
    quit_on_drop: bool,
}

impl OneTimeMainQueue {
    /// Attaches typed one-time events to the real Context process-main Handler.
    pub fn attach_handler(handler: Handler) -> Self {
        Self::attach_handler_with_test_looper(handler, None)
    }

    /// Creates an isolated current-thread Looper for conformance tests only.
    #[doc(hidden)]
    pub fn attach_current_thread() -> io::Result<Self> {
        let looper = Looper::prepare_current_thread()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let handler = Handler::new(&looper);
        Ok(Self::attach_handler_with_test_looper(handler, Some(looper)))
    }

    fn attach_handler_with_test_looper(handler: Handler, test_looper: Option<Looper>) -> Self {
        let shared = Arc::new(MainQueueShared {
            queue: Mutex::new(MainQueueState::default()),
        });
        let dispatcher: Arc<dyn TypedEventDispatcher<MainEnvelope>> =
            Arc::new(MainEventDispatcher {
                shared: Arc::downgrade(&shared),
            });
        Self {
            handle: OneTimeMainQueueHandle {
                shared,
                handler: handler.typed(dispatcher),
                owner_token: ObjectToken::new(),
            },
            test_looper,
            quit_on_drop: true,
        }
    }

    /// Returns the cross-thread typed producer.
    pub fn handle(&self) -> OneTimeMainQueueHandle {
        self.handle.clone()
    }

    // Transfers ownership of a production Handler adapter without moving a Looper across
    // threads. Test Loopers are deliberately ineligible for this path.
    fn transfer_adapter_ownership(mut self) -> OneTimeMainQueueHandle {
        assert!(
            self.test_looper.is_none(),
            "an isolated test Looper cannot leave its owner thread"
        );
        self.quit_on_drop = false;
        self.handle.clone()
    }

    /// Dispatches all currently due events on an isolated conformance Looper.
    pub fn dispatch_ready(
        &self,
        _manager: &OneTimePermissionUserManager,
    ) -> Result<usize, OneTimeMainQueueError> {
        self.ensure_owner_thread()?;
        let looper = self
            .test_looper
            .as_ref()
            .ok_or(OneTimeMainQueueError::LooperUnavailable)?;
        let before = lock_unpoisoned(&self.handle.shared.queue).dispatched_events;
        while let PollResult::Dispatched = looper.poll_once(0).map_err(map_main_looper_error)? {}
        let after = lock_unpoisoned(&self.handle.shared.queue).dispatched_events;
        Ok(after.saturating_sub(before) as usize)
    }

    /// Polls one isolated conformance Looper iteration.
    pub fn poll_once(
        &self,
        _manager: &OneTimePermissionUserManager,
        maximum_wait_millis: i32,
    ) -> Result<OneTimeMainPollResult, OneTimeMainQueueError> {
        self.ensure_owner_thread()?;
        let (before, quit) = {
            let queue = lock_unpoisoned(&self.handle.shared.queue);
            (
                queue.dispatched_events,
                queue.quitting && queue.pending_events == 0,
            )
        };
        if quit {
            return Ok(OneTimeMainPollResult::Quit);
        }
        let looper = self
            .test_looper
            .as_ref()
            .ok_or(OneTimeMainQueueError::LooperUnavailable)?;
        match looper
            .poll_once(maximum_wait_millis)
            .map_err(map_main_looper_error)?
        {
            PollResult::Quit => Ok(OneTimeMainPollResult::Quit),
            PollResult::Woken => Ok(OneTimeMainPollResult::Woken),
            PollResult::Dispatched => {
                let after = lock_unpoisoned(&self.handle.shared.queue).dispatched_events;
                if after > before {
                    Ok(OneTimeMainPollResult::Dispatched)
                } else {
                    Ok(OneTimeMainPollResult::Woken)
                }
            }
        }
    }

    /// Rejects new events and removes only this adapter's callbacks from process main.
    pub fn quit(&self, _safely: bool) {
        self.handle.quit_adapter();
    }

    fn ensure_owner_thread(&self) -> Result<(), OneTimeMainQueueError> {
        if self.handle.handler.handler().is_current_thread() {
            Ok(())
        } else {
            Err(OneTimeMainQueueError::WrongThread)
        }
    }
}

impl Drop for OneTimeMainQueue {
    fn drop(&mut self) {
        if self.quit_on_drop {
            self.quit(false);
        }
    }
}

fn main_event_what(event: &MainEvent) -> i32 {
    match event {
        MainEvent::KilledDelayElapsed(_) => 1,
        MainEvent::AlarmFired { .. } => 2,
        MainEvent::NotifyTimeout { .. } => 3,
    }
}

fn map_main_handler_error(_error: HandlerError) -> OneTimeMainQueueError {
    OneTimeMainQueueError::QueueClosed
}

fn map_main_looper_error(error: LooperError) -> OneTimeMainQueueError {
    match error {
        LooperError::WrongThread => OneTimeMainQueueError::WrongThread,
        _ => OneTimeMainQueueError::PollFailed,
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(target_os = "android")]
#[repr(C)]
struct NativeAlarmListenerOpaque {
    _private: [u8; 0],
    _marker: std::marker::PhantomData<c_void>,
}

#[cfg(target_os = "android")]
#[repr(C)]
struct NativeAlarmCompletionOpaque {
    _private: [u8; 0],
    _marker: std::marker::PhantomData<c_void>,
}

extern "C" {
    #[cfg(target_os = "android")]
    fn native_alarm_listener_create(
        context: *mut c_void,
        on_alarm: extern "C" fn(*mut c_void, *mut NativeAlarmCompletionOpaque),
        destroy: extern "C" fn(*mut c_void),
    ) -> *mut NativeAlarmListenerOpaque;
    #[cfg(target_os = "android")]
    fn native_alarm_set_exact_rtc_wakeup(
        listener: *mut NativeAlarmListenerOpaque,
        trigger_wall_time_millis: i64,
    ) -> i32;
    #[cfg(target_os = "android")]
    fn native_alarm_cancel(listener: *mut NativeAlarmListenerOpaque) -> i32;
    #[cfg(target_os = "android")]
    fn native_alarm_listener_release(listener: *mut NativeAlarmListenerOpaque);
    #[cfg(target_os = "android")]
    fn native_alarm_completion_complete(completion: *mut NativeAlarmCompletionOpaque) -> i32;
    #[cfg(target_os = "android")]
    fn native_alarm_completion_release(completion: *mut NativeAlarmCompletionOpaque);
    #[cfg(target_os = "android")]
    fn native_alarm_get_config_version(config_version: *mut i32) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::permission_thread::PermissionThreadQueue;
    use crate::native_permission_thread::PermissionThread as SharedPermissionThread;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
    use std::sync::Condvar;
    use std::thread;
    use std::time::Instant;

    struct FakePackages {
        uids: BTreeMap<String, u32>,
    }

    impl OneTimePackageUidSource for FakePackages {
        fn package_uid(&self, user_id: u32, package_name: &str) -> Result<Option<u32>, String> {
            Ok(self
                .uids
                .get(package_name)
                .copied()
                .and_then(|app_id| user_id.checked_mul(100_000)?.checked_add(app_id)))
        }
    }

    #[derive(Default)]
    struct FakeActivity {
        states: Mutex<BTreeMap<u32, i32>>,
        observers: Mutex<Vec<(u32, Arc<dyn OneTimeUidObserver>)>>,
        fail_registration: AtomicBool,
        unregister_count: AtomicUsize,
    }

    impl FakeActivity {
        fn set_state(&self, uid: u32, state: i32) {
            lock_unpoisoned(&self.states).insert(uid, state);
        }

        fn emit_state(&self, uid: u32, state: i32) {
            self.set_state(uid, state);
            let observers: Vec<Arc<dyn OneTimeUidObserver>> = lock_unpoisoned(&self.observers)
                .iter()
                .filter(|(observed_uid, _)| *observed_uid == uid)
                .map(|(_, observer)| Arc::clone(observer))
                .collect();
            for observer in observers {
                observer.on_uid_state_changed(uid, state);
            }
        }

        fn emit_gone(&self, uid: u32) {
            self.set_state(uid, PROCESS_STATE_NONEXISTENT);
            let observers: Vec<Arc<dyn OneTimeUidObserver>> = lock_unpoisoned(&self.observers)
                .iter()
                .filter(|(observed_uid, _)| *observed_uid == uid)
                .map(|(_, observer)| Arc::clone(observer))
                .collect();
            for observer in observers {
                observer.on_uid_gone(uid);
            }
        }
    }

    impl OneTimeActivitySource for FakeActivity {
        fn register_uid_observer(
            &self,
            uid: u32,
            observer: Arc<dyn OneTimeUidObserver>,
        ) -> Result<(), String> {
            if self.fail_registration.load(Ordering::SeqCst) {
                return Err("registration rejected".to_owned());
            }
            lock_unpoisoned(&self.observers).push((uid, observer));
            Ok(())
        }

        fn unregister_uid_observer(
            &self,
            observer: Arc<dyn OneTimeUidObserver>,
        ) -> Result<(), String> {
            let mut observers = lock_unpoisoned(&self.observers);
            let previous = observers.len();
            let observer_data = Arc::as_ptr(&observer) as *const ();
            observers
                .retain(|(_, registered)| Arc::as_ptr(registered) as *const () != observer_data);
            if observers.len() != previous {
                self.unregister_count.fetch_add(1, Ordering::SeqCst);
            }
            Ok(())
        }

        fn uid_process_state(&self, uid: u32) -> Result<i32, String> {
            lock_unpoisoned(&self.states)
                .get(&uid)
                .copied()
                .ok_or_else(|| "missing UID state".to_owned())
        }
    }

    #[derive(Default)]
    struct FakeAlarms {
        alarms: Mutex<Vec<(i64, Arc<dyn OneTimeAlarmListener>)>>,
        cancellation_count: AtomicUsize,
        completion_count: Arc<AtomicUsize>,
        fail_schedule: AtomicBool,
    }

    struct FakeAlarmCompletion {
        completed: AtomicBool,
        completion_count: Arc<AtomicUsize>,
    }

    impl OneTimeAlarmCompletion for FakeAlarmCompletion {
        fn complete(&self) -> Result<(), String> {
            if !self.completed.swap(true, Ordering::SeqCst) {
                self.completion_count.fetch_add(1, Ordering::SeqCst);
            }
            Ok(())
        }
    }

    impl FakeAlarms {
        fn trigger_times(&self) -> Vec<i64> {
            lock_unpoisoned(&self.alarms)
                .iter()
                .map(|(trigger, _)| *trigger)
                .collect()
        }

        fn fire_first(&self) -> bool {
            let listener = {
                let mut alarms = lock_unpoisoned(&self.alarms);
                if alarms.is_empty() {
                    return false;
                }
                alarms.remove(0).1
            };
            listener.on_alarm(Arc::new(FakeAlarmCompletion {
                completed: AtomicBool::new(false),
                completion_count: Arc::clone(&self.completion_count),
            }));
            true
        }
    }

    impl OneTimeAlarmSource for FakeAlarms {
        fn set_exact_rtc_wakeup(
            &self,
            trigger_wall_time_millis: i64,
            listener: Arc<dyn OneTimeAlarmListener>,
        ) -> Result<(), String> {
            if self.fail_schedule.load(Ordering::SeqCst) {
                return Err("alarm schedule rejected".to_owned());
            }
            lock_unpoisoned(&self.alarms).push((trigger_wall_time_millis, listener));
            Ok(())
        }

        fn cancel(&self, listener: Arc<dyn OneTimeAlarmListener>) -> Result<(), String> {
            let mut alarms = lock_unpoisoned(&self.alarms);
            let previous = alarms.len();
            let listener_data = Arc::as_ptr(&listener) as *const ();
            alarms.retain(|(_, registered)| Arc::as_ptr(registered) as *const () != listener_data);
            if alarms.len() != previous {
                self.cancellation_count.fetch_add(1, Ordering::SeqCst);
            }
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeTimeoutSink {
        notifications: Mutex<Vec<(u32, String, String)>>,
        changed: Condvar,
    }

    impl FakeTimeoutSink {
        fn wait_for_count(&self, expected: usize) {
            let deadline = Instant::now() + Duration::from_secs(2);
            let mut notifications = lock_unpoisoned(&self.notifications);
            while notifications.len() < expected {
                let now = Instant::now();
                assert!(now < deadline, "android.perm timeout dispatch timed out");
                let wait = deadline.saturating_duration_since(now);
                let (next, result) = self
                    .changed
                    .wait_timeout(notifications, wait)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                notifications = next;
                assert!(
                    !result.timed_out() || notifications.len() >= expected,
                    "android.perm timeout dispatch timed out"
                );
            }
        }
    }

    impl OneTimePermissionTimeoutSink for FakeTimeoutSink {
        fn prepare_user(&self, _user_id: u32, _permission_handler: &Handler) -> Result<(), String> {
            Ok(())
        }

        fn notify_timeout(&self, user_id: u32, package_name: &str) -> Result<(), String> {
            lock_unpoisoned(&self.notifications).push((
                user_id,
                package_name.to_owned(),
                thread::current().name().unwrap_or("unnamed").to_owned(),
            ));
            self.changed.notify_all();
            Ok(())
        }
    }

    struct FakeClock {
        now: Mutex<i64>,
    }

    impl OneTimeWallClock for FakeClock {
        fn now_millis(&self) -> i64 {
            *lock_unpoisoned(&self.now)
        }
    }

    struct RecordingDeviceConfigReader {
        calls: Mutex<Vec<(String, String, i64)>>,
    }

    impl OneTimeDeviceConfigReader for RecordingDeviceConfigReader {
        fn get_long(&self, namespace: &str, key: &str, default_value: i64) -> Result<i64, String> {
            lock_unpoisoned(&self.calls).push((
                namespace.to_owned(),
                key.to_owned(),
                default_value,
            ));
            Err("SettingsState recovery failed".to_owned())
        }
    }

    struct LiveDeviceConfigReader {
        value: AtomicI64,
    }

    impl OneTimeDeviceConfigReader for LiveDeviceConfigReader {
        fn get_long(
            &self,
            _namespace: &str,
            _key: &str,
            _default_value: i64,
        ) -> Result<i64, String> {
            Ok(self.value.load(Ordering::SeqCst))
        }
    }

    #[derive(Default)]
    struct FailingKilledDelaySource {
        calls: AtomicUsize,
    }

    impl OneTimeKilledDelaySource for FailingKilledDelaySource {
        fn default_killed_delay_millis(&self) -> Result<i64, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err("live DeviceConfig read failed".to_owned())
        }
    }

    struct Fixture {
        manager: OneTimePermissionUserManager,
        queue: OneTimeMainQueue,
        activity: Arc<FakeActivity>,
        alarms: Arc<FakeAlarms>,
        timeout: Arc<FakeTimeoutSink>,
        _permission_queue: PermissionThreadQueue,
        _permission_thread: SharedPermissionThread,
    }

    fn fixture(initial_state: i32, default_killed_delay_millis: i64) -> Fixture {
        fixture_with_killed_delay_source(
            initial_state,
            Arc::new(FixedKilledDelaySource(default_killed_delay_millis)),
        )
    }

    fn fixture_with_killed_delay_source(
        initial_state: i32,
        killed_delay_source: Arc<dyn OneTimeKilledDelaySource>,
    ) -> Fixture {
        let queue = OneTimeMainQueue::attach_current_thread().unwrap();
        let packages = Arc::new(FakePackages {
            uids: BTreeMap::from([
                ("com.example.original".to_owned(), 10_043),
                ("com.example.alias".to_owned(), 10_043),
            ]),
        });
        let activity = Arc::new(FakeActivity::default());
        activity.set_state(10_043, initial_state);
        let alarms = Arc::new(FakeAlarms::default());
        let timeout = Arc::new(FakeTimeoutSink::default());
        let permission_thread = SharedPermissionThread::start_isolated().unwrap();
        let permission_queue =
            PermissionThreadQueue::attach_handler(permission_thread.handler(), timeout.clone());
        let clock = Arc::new(FakeClock {
            now: Mutex::new(1_000),
        });
        let manager = OneTimePermissionUserManager::new_with_dispatcher(
            0,
            killed_delay_source,
            packages,
            activity.clone(),
            alarms.clone(),
            Arc::new(QueuedTestOneTimeTimeoutDispatcher {
                permission_thread: permission_queue.handle(),
            }),
            clock,
            queue.handle(),
        );
        Fixture {
            manager,
            queue,
            activity,
            alarms,
            timeout,
            _permission_queue: permission_queue,
            _permission_thread: permission_thread,
        }
    }

    #[test]
    fn native_killed_delay_source_moves_from_pre_provider_default_to_live_reads() {
        let source = NativeOneTimeKilledDelaySource::new_unattached();
        assert_eq!(source.default_killed_delay_millis(), Ok(5_000));

        let reader = Arc::new(LiveDeviceConfigReader {
            value: AtomicI64::new(7_000),
        });
        let device_config: Arc<dyn OneTimeDeviceConfigReader> = reader.clone();
        assert_eq!(source.attach_device_config(device_config), Ok(()));
        assert_eq!(source.default_killed_delay_millis(), Ok(7_000));

        reader.value.store(9_000, Ordering::SeqCst);
        assert_eq!(source.default_killed_delay_millis(), Ok(9_000));
        let duplicate: Arc<dyn OneTimeDeviceConfigReader> = reader;
        assert_eq!(
            source.attach_device_config(duplicate),
            Err("one-time DeviceConfig client is already attached".to_owned())
        );
    }

    #[test]
    fn native_killed_delay_source_preserves_live_settings_failure() {
        let reader = Arc::new(RecordingDeviceConfigReader {
            calls: Mutex::new(Vec::new()),
        });
        let device_config: Arc<dyn OneTimeDeviceConfigReader> = reader.clone();
        let source = NativeOneTimeKilledDelaySource::new(device_config);

        assert_eq!(
            source.default_killed_delay_millis(),
            Err("DeviceConfig permissions/one_time_permissions_killed_delay_millis read failed: SettingsState recovery failed".to_owned())
        );
        assert_eq!(
            lock_unpoisoned(&reader.calls).as_slice(),
            [(
                "permissions".to_owned(),
                "one_time_permissions_killed_delay_millis".to_owned(),
                5_000,
            )]
        );
    }

    #[test]
    fn killed_delay_read_failure_precedes_new_session_and_async_effects() {
        let source = Arc::new(FailingKilledDelaySource::default());
        let killed_delay_source: Arc<dyn OneTimeKilledDelaySource> = source.clone();
        let fixture = fixture_with_killed_delay_source(10, killed_delay_source);

        assert_eq!(
            fixture
                .manager
                .start_session("com.example.original", 5_000, -1),
            Err("live DeviceConfig read failed".to_owned())
        );
        assert_eq!(source.calls.load(Ordering::SeqCst), 1);
        assert_eq!(fixture.manager.active_session_count(), 0);
        assert!(lock_unpoisoned(&fixture.activity.observers).is_empty());
        assert!(fixture.alarms.trigger_times().is_empty());
        assert_eq!(fixture.queue.dispatch_ready(&fixture.manager).unwrap(), 0);
        assert!(lock_unpoisoned(&fixture.timeout.notifications).is_empty());
        assert!(fixture.manager.drain_diagnostics().is_empty());
    }

    #[test]
    fn killed_delay_read_failure_does_not_tighten_or_refresh_existing_session() {
        let source = Arc::new(FailingKilledDelaySource::default());
        let killed_delay_source: Arc<dyn OneTimeKilledDelaySource> = source.clone();
        let fixture = fixture_with_killed_delay_source(2, killed_delay_source);
        assert!(fixture
            .manager
            .start_session("com.example.original", 5_000, 4_000)
            .unwrap());
        assert_eq!(source.calls.load(Ordering::SeqCst), 0);
        let parameters_before = {
            let state = lock_unpoisoned(&fixture.manager.inner.state);
            let session = state.sessions.get(&10_043).unwrap();
            (session.timeout_millis, session.killed_delay_millis)
        };
        fixture
            .activity
            .set_state(10_043, PROCESS_STATE_NONEXISTENT);

        assert_eq!(
            fixture.manager.start_session("com.example.alias", 10, -1),
            Err("live DeviceConfig read failed".to_owned())
        );
        let parameters_after = {
            let state = lock_unpoisoned(&fixture.manager.inner.state);
            let session = state.sessions.get(&10_043).unwrap();
            (session.timeout_millis, session.killed_delay_millis)
        };
        assert_eq!(source.calls.load(Ordering::SeqCst), 1);
        assert_eq!(parameters_after, parameters_before);
        assert!(fixture.alarms.trigger_times().is_empty());
        assert_eq!(fixture.queue.dispatch_ready(&fixture.manager).unwrap(), 0);
        assert!(fixture.manager.drain_diagnostics().is_empty());
        fixture.manager.shutdown();
    }

    #[test]
    fn unknown_package_and_shutdown_do_not_turn_settings_failure_into_an_error() {
        let source = Arc::new(FailingKilledDelaySource::default());
        let killed_delay_source: Arc<dyn OneTimeKilledDelaySource> = source.clone();
        let fixture = fixture_with_killed_delay_source(2, killed_delay_source);

        assert_eq!(
            fixture
                .manager
                .start_session("com.example.unknown", 5_000, -1),
            Ok(false)
        );
        fixture.manager.shutdown();
        assert_eq!(
            fixture
                .manager
                .start_session("com.example.original", 5_000, -1),
            Ok(false)
        );
        assert_eq!(source.calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn timer_uses_exact_rtc_alarm_then_main_posts_timeout_to_android_perm() {
        let fixture = fixture(10, 5_000);
        assert!(fixture
            .manager
            .start_session("com.example.original", 5_000, -1)
            .unwrap());
        assert_eq!(fixture.alarms.trigger_times(), vec![6_000]);
        assert!(fixture.alarms.fire_first());
        assert_eq!(fixture.alarms.completion_count.load(Ordering::SeqCst), 0);
        assert_eq!(fixture.queue.dispatch_ready(&fixture.manager).unwrap(), 2);
        assert_eq!(fixture.alarms.completion_count.load(Ordering::SeqCst), 1);
        fixture.timeout.wait_for_count(1);
        assert_eq!(
            lock_unpoisoned(&fixture.timeout.notifications).as_slice(),
            [(
                0,
                "com.example.original".to_owned(),
                "android.perm".to_owned()
            )]
        );
        assert_eq!(fixture.manager.active_session_count(), 0);
        assert_eq!(fixture.activity.unregister_count.load(Ordering::SeqCst), 1);
        assert!(fixture.manager.drain_diagnostics().is_empty());
    }

    #[test]
    fn active_transition_resets_timer_and_cancels_alarm() {
        let fixture = fixture(10, 5_000);
        assert!(fixture
            .manager
            .start_session("com.example.original", 5_000, -1)
            .unwrap());
        fixture.activity.emit_state(10_043, 2);
        assert!(fixture.alarms.trigger_times().is_empty());
        assert_eq!(fixture.alarms.cancellation_count.load(Ordering::SeqCst), 1);
        assert!(!fixture.alarms.fire_first());
        assert!(lock_unpoisoned(&fixture.timeout.notifications).is_empty());
        fixture.manager.shutdown();
    }

    #[test]
    fn alarm_delivery_rejected_after_main_quit_still_releases_alarm_completion() {
        let fixture = fixture(10, 5_000);
        assert!(fixture
            .manager
            .start_session("com.example.original", 5_000, -1)
            .unwrap());
        fixture.queue.quit(false);
        assert!(fixture.alarms.fire_first());
        assert_eq!(fixture.alarms.completion_count.load(Ordering::SeqCst), 1);
        assert!(matches!(
            fixture.manager.drain_diagnostics().as_slice(),
            [OneTimePermissionDiagnostic::MainQueueRejected { .. }]
        ));
        fixture.manager.shutdown();
    }

    #[test]
    fn alarm_schedule_failure_expires_fail_closed_without_leaking_session() {
        let fixture = fixture(10, 5_000);
        fixture.alarms.fail_schedule.store(true, Ordering::SeqCst);
        assert!(fixture
            .manager
            .start_session("com.example.original", 5_000, -1)
            .unwrap());
        assert_eq!(fixture.manager.active_session_count(), 0);
        assert_eq!(fixture.queue.dispatch_ready(&fixture.manager).unwrap(), 1);
        fixture.timeout.wait_for_count(1);
        assert_eq!(lock_unpoisoned(&fixture.timeout.notifications).len(), 1);
        assert_eq!(fixture.activity.unregister_count.load(Ordering::SeqCst), 1);
        assert!(matches!(
            fixture.manager.drain_diagnostics().as_slice(),
            [OneTimePermissionDiagnostic::AlarmScheduleFailed { .. }]
        ));
    }

    #[test]
    fn gone_delay_wakes_main_then_blocks_until_due_and_rechecks_before_expiring() {
        let fixture = fixture(2, 20);
        assert!(fixture
            .manager
            .start_session("com.example.original", 5_000, -1)
            .unwrap());
        let activity = Arc::clone(&fixture.activity);
        let emitter = thread::spawn(move || {
            thread::sleep(Duration::from_millis(5));
            activity.emit_gone(10_043);
        });
        assert_eq!(
            fixture.queue.poll_once(&fixture.manager, 500).unwrap(),
            OneTimeMainPollResult::Dispatched
        );
        emitter.join().unwrap();
        assert_eq!(fixture.queue.dispatch_ready(&fixture.manager).unwrap(), 1);
        fixture.timeout.wait_for_count(1);
        assert_eq!(lock_unpoisoned(&fixture.timeout.notifications).len(), 1);
        assert_eq!(fixture.manager.active_session_count(), 0);
    }

    #[test]
    fn gone_delay_is_cancelled_when_uid_restarts_active() {
        let fixture = fixture(2, 15);
        assert!(fixture
            .manager
            .start_session("com.example.original", 5_000, -1)
            .unwrap());
        fixture.activity.emit_gone(10_043);
        fixture.activity.emit_state(10_043, 2);
        thread::sleep(Duration::from_millis(20));
        assert_eq!(fixture.queue.dispatch_ready(&fixture.manager).unwrap(), 0);
        assert!(lock_unpoisoned(&fixture.timeout.notifications).is_empty());
        assert_eq!(fixture.manager.active_session_count(), 1);
        fixture.manager.shutdown();
    }

    #[test]
    fn repeated_shared_uid_start_keeps_original_package_and_does_not_reschedule_alarm() {
        let fixture = fixture(10, 5_000);
        assert!(fixture
            .manager
            .start_session("com.example.original", 5_000, 4_000)
            .unwrap());
        assert!(fixture
            .manager
            .start_session("com.example.alias", 10, 1)
            .unwrap());
        assert_eq!(fixture.manager.active_session_count(), 1);
        assert_eq!(fixture.alarms.trigger_times(), vec![6_000]);
        assert!(fixture.alarms.fire_first());
        fixture.queue.dispatch_ready(&fixture.manager).unwrap();
        fixture.timeout.wait_for_count(1);
        assert_eq!(
            lock_unpoisoned(&fixture.timeout.notifications).as_slice(),
            [(
                0,
                "com.example.original".to_owned(),
                "android.perm".to_owned()
            )]
        );
    }

    #[test]
    fn explicit_stop_and_uid_removal_never_notify_timeout() {
        let fixture = fixture(10, 5_000);
        assert!(fixture
            .manager
            .start_session("com.example.original", 5_000, -1)
            .unwrap());
        assert!(fixture.manager.stop_session("com.example.alias"));
        assert_eq!(fixture.manager.active_session_count(), 0);
        fixture.queue.dispatch_ready(&fixture.manager).unwrap();
        assert!(lock_unpoisoned(&fixture.timeout.notifications).is_empty());

        assert!(fixture
            .manager
            .start_session("com.example.original", 5_000, -1)
            .unwrap());
        assert!(fixture.manager.on_uid_removed(10_043));
        fixture.queue.dispatch_ready(&fixture.manager).unwrap();
        assert!(lock_unpoisoned(&fixture.timeout.notifications).is_empty());
    }

    #[test]
    fn observer_registration_failure_expires_fail_closed() {
        let fixture = fixture(2, 5_000);
        fixture
            .activity
            .fail_registration
            .store(true, Ordering::SeqCst);
        assert!(fixture
            .manager
            .start_session("com.example.original", 5_000, -1)
            .unwrap());
        assert_eq!(fixture.queue.dispatch_ready(&fixture.manager).unwrap(), 1);
        assert_eq!(fixture.manager.active_session_count(), 0);
        fixture.timeout.wait_for_count(1);
        assert_eq!(lock_unpoisoned(&fixture.timeout.notifications).len(), 1);
        assert!(matches!(
            fixture.manager.drain_diagnostics().as_slice(),
            [OneTimePermissionDiagnostic::ObserverRegistrationFailed { .. }]
        ));
    }

    #[test]
    fn main_queue_has_stable_order_token_query_quit_and_thread_identity() {
        let fixture = fixture(2, 5_000);
        let handle = fixture.queue.handle();
        let key = SessionKey {
            uid: 10_043,
            generation: 99,
        };
        handle
            .schedule_after(
                MainToken::KilledDelay(key),
                50,
                MainEvent::KilledDelayElapsed(key),
            )
            .unwrap();
        assert!(handle.has(MainToken::KilledDelay(key)));
        handle.cancel(MainToken::KilledDelay(key));
        assert!(!handle.has(MainToken::KilledDelay(key)));

        handle
            .post(MainEvent::NotifyTimeout {
                package_name: "first".to_owned(),
            })
            .unwrap();
        handle
            .post(MainEvent::NotifyTimeout {
                package_name: "second".to_owned(),
            })
            .unwrap();
        assert_eq!(fixture.queue.dispatch_ready(&fixture.manager).unwrap(), 2);
        fixture.timeout.wait_for_count(2);
        assert_eq!(
            lock_unpoisoned(&fixture.timeout.notifications).as_slice(),
            [
                (0, "first".to_owned(), "android.perm".to_owned()),
                (0, "second".to_owned(), "android.perm".to_owned())
            ]
        );

        fixture.queue.quit(false);
        assert_eq!(
            handle.post(MainEvent::NotifyTimeout {
                package_name: "late".to_owned(),
            }),
            Err(OneTimeMainQueueError::QueueClosed)
        );
        assert_eq!(
            fixture.queue.poll_once(&fixture.manager, 0).unwrap(),
            OneTimeMainPollResult::Quit
        );
    }

    #[test]
    fn native_activity_source_uses_local_activity_manager_internal_state() {
        use crate::native_activity_manager_runtime::uid_observer::{UidState, CHANGE_PROCSTATE};
        use crate::native_activity_manager_runtime::ActivityManagerRuntime;

        let runtime = ActivityManagerRuntime::start().unwrap();
        let authority = runtime.uid_state_authority();
        authority
            .publish(
                10_043,
                UidState {
                    cur_proc_state: 10,
                    set_proc_state: 10,
                    min_proc_adj: 500,
                    cur_proc_state_seq: 1,
                    cur_capability: 0,
                    set_capability: 0,
                    ephemeral: false,
                    idle: false,
                    set_idle: false,
                },
                CHANGE_PROCSTATE,
            )
            .unwrap();
        let source = NativeOneTimeActivitySource::new(authority);
        assert_eq!(source.uid_process_state(10_043).unwrap(), 10);
        runtime.shutdown_owner_thread(true).unwrap();
    }

    #[cfg(target_os = "android")]
    #[test]
    fn native_alarm_source_reads_reference_config_without_scheduling_an_alarm() {
        let source = NativeOneTimeAlarmSource::default();
        assert!(source.config_version().unwrap() >= 0);
    }
}

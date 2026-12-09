// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The single retained NotificationManagerService instance and its constructor prefix.
//!
//! `construct` only allocates original state. It does not publish `notification` or the NMI
//! LocalService; those happen after onStart's complete init and policy recovery. Keeping the
//! authority here lets both Binder and LocalService operate on the same lock, records and
//! PreferencesHelper instead of independent registries.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use crate::native_user_manager_internal as native_user_manager_internal_client;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::notification_manager_service::archive::Archive;
use crate::notification_manager_service::adjustment_ingress::AdjustmentRecords;
use crate::notification_manager_service::notification_lists::{NotificationLists, RankingSort};
use crate::notification_manager_service::group_helper::{GroupCallback, GroupHelper};
use crate::notification_manager_service::notification_assistants::NotificationAssistants;
use crate::notification_manager_service::notification_assistants::AssistantCallbacks;
use crate::notification_manager_service::notification_binder_service::NotificationBinderActions;
use crate::notification_manager_service::condition_ingress::ConditionIngress;
use crate::notification_manager_service::notification_channel_logger::NotificationChannelLoggerImpl;
use crate::notification_manager_service::notification_history_manager::NotificationHistoryManager;
use crate::notification_manager_service::notification_listeners::NotificationListeners;
use crate::notification_manager_service::notification_listeners::ListenerEffects;
use crate::notification_manager_service::notification_subservice_effects::NotificationSubserviceEffects;
use crate::notification_manager_service::notification_record::{ExtractorData, NotificationRecord};
use crate::notification_manager_service::notification_record::AssistantAdjustment;
use crate::notification_manager_service::notification_record_logger::NotificationRecordLoggerImpl;
use crate::notification_manager_service::notification_review_permissions_receiver::ReviewNotificationPermissionsReceiver;
use crate::notification_manager_service::notification_settings_observer::{NotificationSettingsObserver, SettingsObserverEffects};
use crate::notification_manager_service::notification_usage_stats::NotificationUsageStats;
use crate::notification_manager_service::notification_worker::{CancelNotification, EnqueueNotification, PostNotification,
    WorkerActions, WorkerHandler};
use crate::notification_manager_service::countdown_condition_provider::CountdownConditionProvider;
use crate::notification_manager_service::schedule_condition_provider::ScheduleConditionProvider;
use crate::notification_manager_service::event_condition_provider::EventConditionProvider;
use crate::notification_manager_service::preferences_helper::{ChannelCreationEffects, ChannelMutationEffects, PreferencesHelper};
use crate::notification_manager_service::ranking_handler::RankingHandlerWorker;
use crate::notification_manager_service::ranking_helper::RankingHelper;
use crate::notification_manager_service::snooze_helper::{Repost, SnoozeHelper};
use crate::notification_manager_service::vibrator_helper::VibratorHelper;
use binder::SpIBinder;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextActivityManager,
    NativeContextAlarmManager, NativeContextAppOpsManager, NativeContextDeviceIdleManager,
    NativeContextPackageManager, NativeContextPermissionManager, NativeContextPowerManager,
    NativeContextStatsManager, NativeContextTelecomManager,
    NativeContextUserManager};
use native_device_config_read::DeviceConfigInterface;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_file_path_client::FilePath;
use native_framework::native_audio_attributes::AudioAttributes;
use native_framework::native_uri::StringUri;
use crate::lights_service::{LightImpl, LightsService};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_handler_runtime::{elapsed_realtime_millis, CallbackToken, HandlerError, HandlerExecutor,
    MessageOptions, TypedEventDispatcher, TypedHandler};
use native_framework::InstanceIdSequence;
use crate::native_managed_services::{BindingOwner, UserProfiles};
use crate::native_condition_providers::ServiceState as ConditionProviders;
use crate::native_condition_providers::SystemProvider;
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_notification_value_aidl::aidl::android::app::nativenotification::NativeAdjustmentValue::NativeAdjustmentValue;
use native_framework::native_package_client::NativePackageClient;
use native_notification_manager_aidl::aidl::android::app::nativenotification::{
    NativeNotificationChannel::NativeNotificationChannel,
    NativeCondition::NativeCondition,
};
use native_framework::native_intent::{Intent, Utf16ComponentName, FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT};
use native_framework::native_intent::IntentFilter;
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, NativeRegisteredReceiver,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_binder_process::BinderCallingIdentity;
use parking_lot::ReentrantMutex;
use once_cell::sync::OnceCell as OnceLock;
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

pub(in crate::notification_manager_service) static NMS_DEBUG: once_cell::sync::Lazy<bool> = once_cell::sync::Lazy::new(||
    native_framework::native_log_output::is_loggable("NotificationService", 3));

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[path = "notification_cancel.rs"]
mod cancellation;
#[path = "notification_post.rs"]
mod posting;
#[path = "notification_boot.rs"]
mod boot;
#[path = "notification_pull.rs"]
mod pull;

use crate::notification_manager_service::resource_ids::service as ids;

/// NMS's StrongAuthTracker subclass override, on the tracker's original Handler.
struct NmsStrongAuthHook(Weak<NotificationManagerServiceProduction>);
// StatusBar's original delegate is inward. NMS is independently rooted by its
// published Binder/SystemService, so it need not strongly cycle through StatusBar.
struct NmsStatusBarDelegate(Weak<NotificationManagerServiceProduction>);
impl crate::native_notification_delegate::NotificationDelegate for NmsStatusBarDelegate {
    fn on_set_disabled(&self, flags: i32) -> Result<(), CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(||
            NotificationManagerServiceProduction::uninitialized_policy_owner(
                "registered NotificationDelegate outlived its NMS owner"))?;
        let _monitor = owner.notification_lock.lock();
        owner.disable_notification_effects.store(flags & 0x0004_0000 != 0, Ordering::Relaxed);
        // For the original literal null record, the audio-usage branches do not
        // run and ZenModeHelper.isCall(null) is false without another query.
        if owner.disable_notification_effects.load(Ordering::Relaxed)
            || owner._retained_listener_hints.load(Ordering::Relaxed) & 1 != 0
            || owner.call_state.load(Ordering::Relaxed) != 0 {
            owner.clear_sound_locked()?;
            owner.clear_vibrate_locked()?;
        }
        Ok(())
    }
}
impl native_framework::native_lock_pattern_utils::StrongAuthChangeHandler for NmsStrongAuthHook {
    fn handle(&self, base: native_framework::native_lock_pattern_utils::BaseStrongAuthState<'_>,
        flags: i32, user: i32) {
        let Some(owner) = self.0.upgrade() else {
            // The registered Framework tracker may outlive the NMS weak back-reference while a
            // Handler callback is queued. Its base SparseIntArray update still precedes the
            // subclass work; a lost outer service is not a reason to discard that update.
            base.handle_strong_auth_required_changed(flags, user);
            return;
        };
        // The Framework base updates its own SparseIntArray before invoking the subclass.
        // The subclass monitor remains held through cancel/map mutation/repost scheduling.
        let _monitor = owner.strong_auth_monitor.lock();
        base.handle_strong_auth_required_changed(flags, user);
        if let Err(error) = owner.on_strong_auth_required_changed(user, flags) {
            // The source is a void Handler callback: an unchecked failure terminates the
            // system_server Looper. Never unwind through the C callback or report success.
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "NotificationService",
                &format!("StrongAuthTracker callback failed: {error}"));
            std::process::abort();
        }
    }
}

/// The anonymous GroupHelper.Callback closes over this exact NMS, rather than retaining a
/// second notification map. GroupHelper only invokes these after its own map monitor releases.
struct NmsGroupCallback(Weak<NotificationManagerServiceProduction>);
impl NmsGroupCallback {
    fn owner(&self) -> Result<Arc<NotificationManagerServiceProduction>, CallbackFailure> {
        self.0.upgrade().ok_or_else(||
            NotificationManagerServiceProduction::uninitialized_policy_owner(
                "NMS released before GroupHelper callback"))
    }
}

/// The SnoozeHelper constructor captures this exact outer NMS callback. A delivered repost is
/// not acknowledged until the original enqueue producer and its per-Exception catch are paired.
struct NmsSnoozeRepost(Weak<NotificationManagerServiceProduction>);
impl Repost<Mutex<NotificationRecord>> for NmsSnoozeRepost {
    fn repost_from_alarm(&self, key: Option<&[u16]>, user_id: i32) -> Result<(), CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(|| NotificationManagerServiceProduction::uninitialized_policy_owner(
            "NMS released before SnoozeHelper alarm"))?;
        owner.snooze.get().ok_or_else(|| NotificationManagerServiceProduction::uninitialized_policy_owner(
            "NMS SnoozeHelper"))?.repost_from_alarm(key, user_id)
    }
    fn repost(&self, user_id: i32, record: Arc<Mutex<NotificationRecord>>,
        mute_on_return: bool) -> Result<(), CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(||
            NotificationManagerServiceProduction::uninitialized_policy_owner(
                "NMS released before SnoozeHelper repost"))?;
        let result = {
            let source = lock(&record).sbn.clone();
            if *NMS_DEBUG {
                let key = lock(&source).key().to_vec();
                let mut message: Vec<u16> = "Reposting ".to_utf16_vec();
                message.extend(key); message.extend(format!(" {mute_on_return}").encode_utf16());
                native_framework::native_log_println::println_buffer(native_framework::native_log_output::SYSTEM,
                    3, &"NotificationService".to_utf16_vec(), &message);
            }
            let (package, op_package, uid, pid, tag, id, notification) = {
                let source = lock(&source);
                (source.package_name.clone(), source.op_package_name.clone(), source.uid,
                    source.initial_pid, source.tag.clone(), source.id, source.notification.clone())
            };
            owner.enqueue_notification_internal_snooze(&package, &op_package, uid, pid,
                tag.as_deref(), id, &notification, user_id, mute_on_return)
        };
        match result {
            Ok(()) => Ok(()),
            Err(error) => crate::native_notification_permission_helper::log_caught_failure(error, "NotificationService",
                "Cannot un-snooze notification", 6, true),
        }
    }
}

/// The anonymous onStart PostNotificationTrackerFactory overrides no methods and captures no
/// state. A tracker is created only at the later enqueue/summary call, never at this argument.
struct NmsPostNotificationTrackerFactory;

impl NmsPostNotificationTrackerFactory {
    fn new_tracker(&self, wake_lock: Option<Arc<native_framework::native_power_manager_client::PowerWakeLock>>)
        -> Arc<crate::notification_manager_service::notification_post_tracker::PostNotificationTracker> {
        Arc::new(crate::notification_manager_service::notification_post_tracker::PostNotificationTracker::new(
            wake_lock, *NMS_DEBUG))
    }
}

/// The five original NMS BroadcastReceiver objects. The package object is registered under
/// three filters but has one LoadedApk dispatcher identity and one onDestroy unregister call.
#[derive(Clone, Copy)]
enum NmsReceiverKind { Intent, Package, Timeout, Restore, Locale }

struct NmsReceiver {
    owner: Arc<NotificationManagerServiceProduction>,
    kind: NmsReceiverKind,
}

impl NativeBroadcastReceiver for NmsReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        let outcome = match self.kind {
            NmsReceiverKind::Intent => self.owner.on_intent_broadcast(delivery),
            NmsReceiverKind::Package => self.owner.on_package_broadcast(delivery),
            NmsReceiverKind::Timeout => self.owner.on_timeout_broadcast(delivery),
            NmsReceiverKind::Restore => self.owner.on_restore_broadcast(delivery),
            NmsReceiverKind::Locale => self.owner.on_locale_broadcast(delivery),
        };
        outcome.map_err(ReceiverCallbackError::from)
    }
}

/// The one `mRoleObserver` reference, null until phase 500 constructs and initializes it.
/// The later RoleObserver owner implements this narrow local lookup; it must not snapshot UID
/// exemptions into the trampoline callback.
pub(in crate::notification_manager_service) trait RoleExemptionLookup: Send + Sync {
    fn is_uid_exempt_from_trampoline_restrictions(&self, uid: i32) -> bool;
}

struct NmsTrampolineCallback {
    owner: Weak<NotificationManagerServiceProduction>,
    token: SpIBinder,
}

impl crate::native_activity_task_manager::ActivityTaskBackgroundActivityStartCallback
    for NmsTrampolineCallback {
    fn is_activity_start_allowed(&self, tokens: &[SpIBinder], uid: i32,
        package_name: &str) -> Result<bool, CallbackFailure> {
        if tokens.is_empty() {
            return Err(native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                    None::<&str>)));
        }
        if tokens.iter().any(|token| token != &self.token) { return Ok(true); }
        let owner = self.owner.upgrade().ok_or_else(||
            NotificationManagerServiceProduction::uninitialized_policy_owner(
                "NMS released before notification trampoline callback"))?;
        let message = format!("Indirect notification activity start (trampoline) from {package_name}");
        let blocked = owner.block_notification_trampoline(uid)?;
        if blocked {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "NotificationService",
                &format!("{message} blocked"));
            Ok(false)
        } else {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "NotificationService",
                &format!("{message}, this should be avoided for performance reasons"));
            Ok(true)
        }
    }

    fn can_close_system_dialogs(&self, tokens: &[SpIBinder], uid: i32)
        -> Result<bool, CallbackFailure> {
        if !tokens.iter().any(|token| token == &self.token) { return Ok(false); }
        Ok(!native_framework::native_compat_changes_client::is_change_enabled_by_uid(167_676_448, uid)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?)
    }
}
impl GroupCallback for NmsGroupCallback {
    fn add_auto_group(&self, key: &[u16]) -> Result<(), CallbackFailure> {
        self.owner()?.set_auto_group(key, true)
    }
    fn remove_auto_group(&self, key: &[u16]) -> Result<(), CallbackFailure> {
        self.owner()?.set_auto_group(key, false)
    }
    fn add_auto_group_summary(&self, user: i32, package: &str,
        triggering_key: &[u16], flags: i32) -> Result<(), CallbackFailure> {
        self.owner()?.add_auto_group_summary(user, package, triggering_key, flags)
    }
    fn remove_auto_group_summary(&self, user: i32, package: &str)
        -> Result<(), CallbackFailure> {
        self.owner()?.clear_autogroup_summary_locked(user, package)
    }
    fn update_auto_group_summary(&self, user: i32, package: &str, flags: i32)
        -> Result<(), CallbackFailure> {
        self.owner()?.update_auto_group_summary(user, package, flags)
    }
}

// ZenModeConditions asks for concrete providers only when the original captured
// ConditionProviders configuration enables each one. All three receive the same
// ActivityThread that constructed NMS; Schedule also retains NMS's Settings view.
struct NativeSystemProviderConstructors {
    activity_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>,
    settings: NativeSettingsIntClient,
}
impl crate::native_zen_mode_helper::ProviderConstructors for NativeSystemProviderConstructors {
    fn countdown(&self) -> Result<Arc<dyn SystemProvider>, CallbackFailure> {
        Ok(CountdownConditionProvider::new(self.activity_thread.clone())?)
    }
    fn schedule(&self) -> Result<Arc<dyn SystemProvider>, CallbackFailure> {
        Ok(ScheduleConditionProvider::new(self.activity_thread.clone(), self.settings.clone())?)
    }
    fn event(&self) -> Result<Arc<dyn SystemProvider>, CallbackFailure> {
        Ok(EventConditionProvider::new(self.activity_thread.clone())?)
    }
}

// Original NotificationManagerService.ALLOWLIST_TOKEN is a class-static Binder. The first
// constructor allocates it; further NMS instances retain the same token, not a fresh identity.
static ALLOWLIST_TOKEN: Mutex<Option<SpIBinder>> = Mutex::new(None);

fn allowlist_token() -> Result<SpIBinder, CallbackFailure> {
    let mut stored = ALLOWLIST_TOKEN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(token) = stored.as_ref() {
        return Ok(token.clone());
    }
    let token = native_framework::native_framework_binder_client::new_binder_token().map_err(CallbackFailure::new)?;
    *stored = Some(token.clone());
    Ok(token)
}

/// NMS's one process-local authority. Not publishable until original onStart recovery succeeds.
pub struct NotificationManagerServiceProduction {
    pub(in crate::notification_manager_service) context: NativeApplicationContext,
    activity_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>,
    pub(in crate::notification_manager_service) notification_lock: Arc<ReentrantMutex<()>>,
    user_profiles: Arc<UserProfiles>,
    // Original constructor-owned state/lifetime; its unconnected future reader is withdrawn.
    _retained_notification_instance_ids: InstanceIdSequence,
    notification_record_logger: NotificationRecordLoggerImpl,
    ranking_handler: Arc<RankingHandlerWorker>,
    pub(in crate::notification_manager_service) notification_lists: Arc<NotificationLists>,
    #[cfg(native_services_image)]
    launch_activities: crate::native_package_service::launcher_apps_consumer::NativeLauncherAppsPackageAdapter,
    // These are the exact AppGlobals and Context PackageManager instances evaluated in
    // onStart's init argument list.  Binder calls must not re-fetch either one per request.
    package_client: OnceLock<Option<NativePackageClient>>,
    package_manager: OnceLock<Option<NativeContextPackageManager>>,
    pub(in crate::notification_manager_service) package_manager_internal: OnceLock<Option<native_package_manager_internal_client::PackageManagerInternal>>,
    lights_manager: OnceLock<Option<Arc<LightsService>>>,
    notification_light: OnceLock<Option<Arc<LightImpl>>>,
    attention_light: OnceLock<Option<Arc<LightImpl>>>,
    lights: Mutex<Vec<Vec<u16>>>,
    sound_notification_key: Mutex<Option<Vec<u16>>>,
    vibrate_notification_key: Mutex<Option<Vec<u16>>>,
    // init's LocalServices lookup is retained even when null. readPolicyXml uses this exact
    // reference after beginDocument; it must not fetch a newly published service at read time.
    user_manager_internal: OnceLock<Option<native_user_manager_internal_client::UserManagerInternal>>,
    activity_manager_internal: OnceLock<Option<ActivityManagerInternal>>,
    #[cfg(not(native_services_image))]
    activity_manager_local: OnceLock<Option<crate::native_activity_manager_service::ActivityManagerLocalServiceLease>>,
    pub(in crate::notification_manager_service) companion_manager: Mutex<Option<SpIBinder>>,
    activity_task_manager_internal: OnceLock<Option<crate::native_activity_task_manager::ActivityTaskManagerLocalServiceLease>>,
    accessibility_manager: OnceLock<Option<native_framework::AccessibilityManager>>,
    am_service: OnceLock<Option<SpIBinder>>,
    app_usage_stats: OnceLock<Option<crate::native_usage_stats_internal_client::UsageStatsInternal>>,
    device_policy_internal: OnceLock<Option<crate::native_device_policy_internal_client::DevicePolicyManagerInternal>>,
    uri_grants: OnceLock<Option<binder::Strong<dyn native_uri_grants_aidl::aidl::android::app::nativeurigrants::INativeUriGrantsManager::INativeUriGrantsManager>>>,
    uri_grants_internal: OnceLock<Option<crate::native_uri_grants_internal_client::UriGrantsManagerInternal>>,
    app_ops: OnceLock<Option<NativeContextAppOpsManager>>,
    alarm_manager: OnceLock<Option<NativeContextAlarmManager>>,
    activity_manager: OnceLock<NativeContextActivityManager>,
    // Original mAudioManager remains null until phase 500 assigns the Context manager.
    audio_manager: Mutex<Option<native_framework::native_context_impl::NativeContextAudioManager>>,
    audio_manager_internal: Mutex<Option<native_framework::native_local_services::LocalService>>,
    window_manager_internal: Mutex<Option<native_framework::native_local_services::LocalService>>,
    keyguard_manager: Mutex<Option<native_framework::native_context_impl::NativeContextKeyguardManager>>,
    pull_callback: Mutex<Option<Arc<dyn native_framework::native_stats_manager::StatsPullAtomCallback>>>,
    device_config_listener: Mutex<Option<Arc<native_device_config_read::HandlerListener>>>,
    device_config_registration: Mutex<Option<native_device_config_read::NativeDeviceConfigListenerRegistration>>,
    // Original ShortcutHelper is null at construction. Its phase-500 creation/injection is
    // after the still-deferred Keyguard path, so no producer is reported successful here.
    shortcut_helper: Mutex<Option<Arc<crate::notification_manager_service::shortcut_helper::ShortcutHelper>>>,
    device_idle_manager: OnceLock<Option<NativeContextDeviceIdleManager>>,
    telecom_manager: OnceLock<Option<NativeContextTelecomManager>>,
    power_manager: OnceLock<Option<NativeContextPowerManager>>,
    permission_manager: OnceLock<Option<NativeContextPermissionManager>>,
    toast_rate_limiter: OnceLock<crate::native_count_quota_tracker::MultiRateLimiter>,
    permission_helper: OnceLock<crate::native_notification_permission_helper::PermissionHelper>,
    permission_policy_internal: OnceLock<Option<crate::native_permission_policy_internal_client::PermissionPolicyInternal>>,
    usage_stats_manager_internal: OnceLock<Option<crate::native_usage_stats_internal_client::UsageStatsInternal>>,
    platform_compat: OnceLock<Option<SpIBinder>>,
    post_tracker_factory: OnceLock<NmsPostNotificationTrackerFactory>,
    status_bar_internal: OnceLock<Option<crate::native_statusbar::internal::StatusBarManagerInternal>>,
    strong_auth_tracker: OnceLock<native_framework::native_lock_pattern_utils::StrongAuthTracker>,
    strong_auth_monitor: ReentrantMutex<()>,
    strong_auth_lockdown: Mutex<Vec<(i32, bool)>>,
    role_observer: Mutex<Option<Arc<dyn RoleExemptionLookup>>>,
    extractor_names: OnceLock<Vec<Option<String>>>,
    snooze: OnceLock<Arc<SnoozeHelper<Mutex<NotificationRecord>>>>,
    pub(in crate::notification_manager_service) worker: OnceLock<WorkerHandler>,
    pub(in crate::notification_manager_service) listeners: OnceLock<Arc<NotificationListeners>>,
    pub(in crate::notification_manager_service) condition_providers: OnceLock<Arc<ConditionProviders>>,
    zen_mode: OnceLock<Arc<crate::native_zen_mode_helper::ZenModeHelper>>,
    flag_resolver: OnceLock<native_framework::SystemUiFlagResolver>,
    channel_logger: OnceLock<NotificationChannelLoggerImpl>,
    preferences: OnceLock<Arc<PreferencesHelper>>,
    ranking_helper: OnceLock<Arc<RankingHelper>>,
    show_review_permissions_notification: AtomicBool,
    pub(in crate::notification_manager_service) assistants: OnceLock<Arc<NotificationAssistants>>,
    // Created during onStart's init argument evaluation after SnoozeHelper, WorkerHandler,
    // ranking handler and listener/assistant/ConditionProviders, before AtomicFile/GroupHelper;
    // its first
    // four-hour MSG_EMIT is not scheduled at NMS constructor time.
    usage_stats: OnceLock<Arc<NotificationUsageStats>>,
    metrics_logger: OnceLock<native_framework::native_metrics_logger_client::MetricsLogger>,
    history_manager: OnceLock<Arc<NotificationHistoryManager>>,
    // Diagnostic selection only, not history-enabled state or JobScheduler completion.
    history_cleanup_job_deferred: AtomicBool,
    vibrator_helper: OnceLock<VibratorHelper>,
    // onStart assigns mStatsManager while evaluating init's argument list, before the
    // TelephonyManager/AMI/Toast/Permission/Telecom arguments and before entering init.
    stats_manager: OnceLock<NativeContextStatsManager>,
    group_helper: OnceLock<Arc<GroupHelper>>,
    auto_group_at_count: AtomicI32,
    // The same settings view supplied by SystemServer to NMS onStart.  Zen, Preferences,
    // managed-service migration and observers must all retain this resolver-backed owner.
    pub(in crate::notification_manager_service) settings: OnceLock<NativeSettingsIntClient>,
    // Host passes its existing DeviceConfig client with this same Context at onStart; the
    // Assistant default selection reads the live systemui property on each original call.
    pub(in crate::notification_manager_service) device_config: OnceLock<SystemServerDeviceConfig>,
    // Original init's Context UserManager result, distinct from the retained UMI LocalService.
    pub(in crate::notification_manager_service) user_manager: OnceLock<Option<NativeContextUserManager>>,
    policy_file: OnceLock<Mutex<native_framework::native_atomic_file::AtomicFile>>,
    settings_observer: OnceLock<Arc<NotificationSettingsObserver>>,
    archive: OnceLock<Archive>,
    notification_pulse_enabled: AtomicBool,
    screen_on: AtomicBool,
    in_call_state_off_hook: AtomicBool,
    // The legacy listener leases this same NMS field, never a copied call-state authority.
    call_state: Arc<AtomicI32>,
    phone_state_listener: OnceLock<native_framework::native_telephony_callback::PhoneStateListener>,
    in_call_notification_uri: OnceLock<StringUri>,
    in_call_notification_audio_attributes: OnceLock<AudioAttributes>,
    in_call_notification_volume: OnceLock<f32>,
    use_attention_light: AtomicBool,
    has_light: AtomicBool,
    disable_notification_effects: AtomicBool,
    is_television: AtomicBool,
    is_automotive: AtomicBool,
    notification_effects_enabled_for_automotive: AtomicBool,
    warn_remote_views_size_bytes: AtomicI32,
    strip_remote_views_size_bytes: AtomicI32,
    msg_packages_allowed_as_conversations: OnceLock<Vec<String>>,
    default_search_selector_package: OnceLock<String>,
    // Original field initializer; registerDeviceConfigChange writes the live value only at
    // its phase-500 call, after the currently user-deferred Keyguard prefix.
    system_exempt_from_dismissal: AtomicBool,
    system_ready: AtomicBool,
    max_package_enqueue_rate: Mutex<f32>,
    lockscreen_allow_secure_notifications: AtomicBool,
    interruption_filter: AtomicI32,
    // Original SparseArray<ArraySet<ComponentName>>, initialized empty in the NMS object.
    // Values remain on the one NMS authority; listener death can remove the same entries.
    pub(in crate::notification_manager_service) listeners_disabling_effects: Mutex<Vec<(i32, Vec<Utf16ComponentName>)>>,
    pub(in crate::notification_manager_service) _retained_effects_suppressors: Mutex<Vec<Utf16ComponentName>>,
    pub(in crate::notification_manager_service) _retained_listener_hints: AtomicI32,
    pub(in crate::notification_manager_service) self_weak: OnceLock<Weak<Self>>,
    policy_save: OnceLock<TypedHandler<PolicySaveEvent>>,
    policy_save_callback: CallbackToken,
    framework_local_registration: OnceLock<native_framework::native_notification_manager_client::LocalServiceRegistration>,
    intent_receiver: Mutex<Option<Arc<NativeRegisteredReceiver>>>,
    package_receiver: Mutex<Option<Arc<NativeRegisteredReceiver>>>,
    timeout_receiver: Mutex<Option<Arc<NativeRegisteredReceiver>>>,
    restore_receiver: Mutex<Option<Arc<NativeRegisteredReceiver>>>,
    locale_receiver: Mutex<Option<Arc<NativeRegisteredReceiver>>>,
    review_receiver: Mutex<Option<Arc<NativeRegisteredReceiver>>>,
}

enum PolicySaveEvent { Save }

struct PolicySaveDispatch(Weak<NotificationManagerServiceProduction>);
impl TypedEventDispatcher<PolicySaveEvent> for PolicySaveDispatch {
    fn dispatch(&self, event: PolicySaveEvent) {
        self.try_dispatch(event).expect("NMS policy save direct dispatch failed");
    }

    fn try_dispatch(&self, event: PolicySaveEvent) -> Result<(), CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(||
            NotificationManagerServiceProduction::uninitialized_policy_owner(
                "NMS released before SavePolicyFileRunnable"))?;
        match event { PolicySaveEvent::Save => owner.save_policy_file() }
    }
}

struct NmsZenCallback(Weak<NotificationManagerServiceProduction>);
impl NmsZenCallback {
    fn owner(&self) -> Result<Arc<NotificationManagerServiceProduction>, CallbackFailure> {
        self.0.upgrade().ok_or_else(|| NotificationManagerServiceProduction::
            uninitialized_policy_owner("NMS released before Zen callback"))
    }
}
impl crate::native_zen_mode_helper::ZenCallback for NmsZenCallback {
    fn on_config_changed(&self) -> Result<(), CallbackFailure> {
        self.owner()?.handle_save_policy_file()
    }
    fn on_zen_mode_changed(&self) -> Result<(), CallbackFailure> {
        let owner = self.owner()?;
        let _identity = BinderCallingIdentity::clear();
        owner.send_registered_only_broadcast(
            "android.app.action.INTERRUPTION_FILTER_CHANGED")?;
        let mut intent = Intent::with_action(
            "android.app.action.INTERRUPTION_FILTER_CHANGED_INTERNAL");
        intent.flags = FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT;
        owner.context.send_broadcast_as_user(intent, -1,
            Some("android.permission.MANAGE_NOTIFICATIONS"))?;
        {
            let _monitor = owner.notification_lock.lock();
            owner.update_interruption_filter_locked()?;
        }
        owner.ranking_handler.request_sort()
    }
    fn on_policy_changed(&self) -> Result<(), CallbackFailure> {
        let owner = self.owner()?;
        let _identity = BinderCallingIdentity::clear();
        owner.send_registered_only_broadcast(
            "android.app.action.NOTIFICATION_POLICY_CHANGED")?;
        owner.ranking_handler.request_sort()
    }
    fn on_consolidated_policy_changed(&self) -> Result<(), CallbackFailure> {
        let owner = self.owner()?;
        let _identity = BinderCallingIdentity::clear();
        owner.ranking_handler.request_sort()
    }
    fn on_automatic_rule_status_changed(&self, user: i32, package: &str,
        id: &str, status: i32) -> Result<(), CallbackFailure> {
        let owner = self.owner()?;
        let _identity = BinderCallingIdentity::clear();
        let mut intent = Intent::with_action(
            "android.app.action.AUTOMATIC_ZEN_RULE_STATUS_CHANGED");
        intent.package_name = Some(package.to_owned());
        intent.extra_automatic_zen_rule_id = Some(id.to_owned());
        intent.extra_automatic_zen_rule_status = Some(status);
        owner.context.send_broadcast_as_user(intent, user, None)
    }
}

impl NotificationManagerServiceProduction {
    fn clear_sound_locked(&self) -> Result<(), CallbackFailure> {
        let retired = self.sound_notification_key.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(retired);
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let manager = self.audio_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let result = manager.get_ringtone_player().and_then(|player| match player {
            Some(player) => player.stop_async(), None => Ok(()),
        });
        match result {
            Ok(()) => Ok(()),
            Err(error) if native_framework::native_binder_death::is_remote_callback_failure(&error) => Ok(()),
            Err(error) => Err(error),
        }
    }
    fn clear_vibrate_locked(&self) -> Result<(), CallbackFailure> {
        let retired = self.vibrate_notification_key.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(retired);
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        self.vibrator_helper.get().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .cancel_vibration()
    }
    fn receiver_spec(&self, filter: IntentFilter, user_id: i32, flags: u32)
        -> ReceiverRegistrationSpec {
        ReceiverRegistrationSpec {
            filter,
            package_name: self.context.package_name(),
            feature_id: None,
            receiver_id: None,
            required_permission: None,
            user_id,
            flags,
        }
    }

    fn register_nms_receivers(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        const USER_ALL: i32 = -1;
        const RECEIVER_EXPORTED_UNAUDITED: u32 = 0x2;
        const RECEIVER_NOT_EXPORTED: u32 = 0x4;
        let default_user = self.context.registration_user_id();
        let make = |kind| NativeBroadcastReceiverObject::new(Box::new(NmsReceiver {
            owner: self.clone(), kind,
        }));

        let intent_object = make(NmsReceiverKind::Intent);
        let intent = Arc::new(self.activity_thread.broadcast_receiver_in_context(
            &self.context, &intent_object, None).map_err(CallbackFailure::new)?);
        let mut filter = IntentFilter::default();
        for action in ["android.intent.action.SCREEN_ON", "android.intent.action.SCREEN_OFF",
            "android.intent.action.PHONE_STATE", "android.intent.action.USER_PRESENT",
            "android.intent.action.USER_STOPPED", "android.intent.action.USER_SWITCHED",
            "android.intent.action.USER_ADDED", "android.intent.action.USER_REMOVED",
            "android.intent.action.USER_UNLOCKED",
            "android.intent.action.MANAGED_PROFILE_UNAVAILABLE"] {
            filter.add_action(action);
        }
        // An unsuccessful registration can have committed remotely. Retain the exact receiver
        // object before the Binder call; later filters reuse its same LoadedApk dispatcher.
        *lock(&self.intent_receiver) = Some(intent.clone());
        intent.register_filter(self.receiver_spec(filter, USER_ALL, 0))
            .map_err(CallbackFailure::new)?;

        let package_object = make(NmsReceiverKind::Package);
        let package = Arc::new(self.activity_thread.broadcast_receiver_in_context(
            &self.context, &package_object, None).map_err(CallbackFailure::new)?);
        *lock(&self.package_receiver) = Some(package.clone());
        let mut filter = IntentFilter::default();
        for action in ["android.intent.action.PACKAGE_ADDED",
            "android.intent.action.PACKAGE_REMOVED",
            "android.intent.action.PACKAGE_CHANGED",
            "android.intent.action.PACKAGE_RESTARTED",
            "android.intent.action.QUERY_PACKAGE_RESTART"] {
            filter.add_action(action);
        }
        filter.add_data_scheme("package");
        package.register_filter(self.receiver_spec(filter, USER_ALL, 0))
            .map_err(CallbackFailure::new)?;
        let mut filter = IntentFilter::default();
        for action in ["android.intent.action.PACKAGES_SUSPENDED",
            "android.intent.action.PACKAGES_UNSUSPENDED",
            "android.intent.action.DISTRACTING_PACKAGES_CHANGED"] {
            filter.add_action(action);
        }
        package.register_filter(self.receiver_spec(filter, USER_ALL, 0))
            .map_err(CallbackFailure::new)?;
        let mut filter = IntentFilter::default();
        filter.add_action("android.intent.action.EXTERNAL_APPLICATIONS_UNAVAILABLE");
        package.register_filter(self.receiver_spec(filter, USER_ALL, 0))
            .map_err(CallbackFailure::new)?;

        let timeout_object = make(NmsReceiverKind::Timeout);
        let timeout = Arc::new(self.activity_thread.broadcast_receiver_in_context(
            &self.context, &timeout_object, None).map_err(CallbackFailure::new)?);
        *lock(&self.timeout_receiver) = Some(timeout.clone());
        let mut filter = IntentFilter::default();
        filter.add_action("NotificationManagerService.TIMEOUT");
        filter.add_data_scheme("timeout");
        timeout.register_filter(self.receiver_spec(filter, default_user,
            RECEIVER_EXPORTED_UNAUDITED)).map_err(CallbackFailure::new)?;

        let restore_object = make(NmsReceiverKind::Restore);
        let restore = Arc::new(self.activity_thread.broadcast_receiver_in_context(
            &self.context, &restore_object, None).map_err(CallbackFailure::new)?);
        *lock(&self.restore_receiver) = Some(restore.clone());
        let mut filter = IntentFilter::default();
        filter.add_action("android.os.action.SETTING_RESTORED");
        restore.register_filter(self.receiver_spec(filter, default_user, 0))
            .map_err(CallbackFailure::new)?;

        let locale_object = make(NmsReceiverKind::Locale);
        let locale = Arc::new(self.activity_thread.broadcast_receiver_in_context(
            &self.context, &locale_object, None).map_err(CallbackFailure::new)?);
        *lock(&self.locale_receiver) = Some(locale.clone());
        let mut filter = IntentFilter::default();
        filter.add_action("android.intent.action.LOCALE_CHANGED");
        locale.register_filter(self.receiver_spec(filter, default_user, 0))
            .map_err(CallbackFailure::new)?;

        let settings = self.settings.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Settings before Review receiver"))?.clone();
        let review_object = NativeBroadcastReceiverObject::new(Box::new(
            ReviewNotificationPermissionsReceiver::new(self.context.clone(), settings)));
        let review = Arc::new(self.activity_thread.broadcast_receiver_in_context(
            &self.context, &review_object, None).map_err(CallbackFailure::new)?);
        *lock(&self.review_receiver) = Some(review.clone());
        review.register_filter(self.receiver_spec(
            ReviewNotificationPermissionsReceiver::get_filter(), default_user,
            RECEIVER_NOT_EXPORTED)).map_err(CallbackFailure::new)?;
        Ok(())
    }

    fn publish_after_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let owner: Arc<dyn NotificationBinderActions> = self.clone();
        let binder = crate::notification_manager_service::notification_binder_service::new(owner);
        let local_owner: Arc<dyn native_framework::native_notification_manager_client::LocalNotificationService> =
            self.clone();
        let registration = native_framework::native_notification_manager_client::register_local_service(
            &binder.as_binder(), &local_owner)?;
        self.framework_local_registration.set(registration).map_err(|_registration|
            Self::uninitialized_policy_owner("NMS Framework local Binder already registered"))?;
        native_framework::native_framework_service_manager::add_service_with_options(
            "notification", binder.as_binder(), false,
            native_framework::native_framework_service_manager::DUMP_FLAG_PRIORITY_CRITICAL
                | native_framework::native_framework_service_manager::DUMP_FLAG_PRIORITY_NORMAL)
            .map_err(CallbackFailure::new)?;
        match native_framework::native_local_services::add_typed_service(NOTIFICATION_INTERNAL, self.clone()) {
            0 => Ok(()),
            _ => Err(CallbackFailure::new(native_framework::native_local_services::DuplicateService)),
        }
    }

    fn on_intent_broadcast(&self, delivery: &BroadcastDelivery)
        -> Result<(), CallbackFailure> {
        let action = delivery.intent.action.as_deref().ok_or_else(||
            native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                    None::<&str>)))?;
        match action {
            "android.intent.action.SCREEN_ON" => {
                self.screen_on.store(true, Ordering::Relaxed);
                let _monitor = self.notification_lock.lock();
                self.update_lights_locked()
            }
            "android.intent.action.SCREEN_OFF" => {
                self.screen_on.store(false, Ordering::Relaxed);
                let _monitor = self.notification_lock.lock();
                self.update_lights_locked()
            }
            "android.intent.action.PHONE_STATE" => {
                let off_hook = delivery.intent.extra_phone_state.as_ref()
                    .and_then(|state| state.as_deref()) == Some("OFFHOOK");
                self.in_call_state_off_hook.store(off_hook, Ordering::Relaxed);
                let _monitor = self.notification_lock.lock();
                self.update_lights_locked()
            }
            "android.intent.action.USER_PRESENT" => {
                if let Some(light) = self.notification_light.get().and_then(Option::as_ref) {
                    light.turn_off().map_err(CallbackFailure::new)?;
                }
                Ok(())
            }
            "android.intent.action.USER_SWITCHED" => {
                let user = delivery.intent.extra_user_handle.unwrap_or(-10000);
                self.user_profiles.update_cache(&self.context).map_err(
                    native_framework::native_binder_death::failure::status_to_callback_failure)?;
                let missing_owner = || native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                        None::<&str>));
                if !self.user_profiles.is_profile_user(user) {
                    self.settings_observer.get().ok_or_else(missing_owner)?.update(None)?;
                    self.condition_providers.get().ok_or_else(missing_owner)?.on_user_switched(user)?;
                    self.listeners.get().ok_or_else(missing_owner)?.on_user_switched(user)?;
                    self.zen_mode.get().ok_or_else(missing_owner)?.on_user_switched(user)?;
                }
                self.assistants.get().ok_or_else(missing_owner)?.on_user_switched(user)
            }
            "android.intent.action.USER_UNLOCKED" => {
                let user = delivery.intent.extra_user_handle.unwrap_or(-10000);
                self.user_profiles.update_cache(&self.context).map_err(
                    native_framework::native_binder_death::failure::status_to_callback_failure)?;
                let missing_owner = || native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                        None::<&str>));
                self.assistants.get().ok_or_else(missing_owner)?.on_user_unlocked(user)?;
                // Read the shared cache after Assistant's callbacks, in the original order.
                if !self.user_profiles.is_profile_user(user) {
                    self.condition_providers.get().ok_or_else(missing_owner)?.on_user_unlocked(user)?;
                    self.listeners.get().ok_or_else(missing_owner)?.on_user_unlocked(user)?;
                    self.zen_mode.get().ok_or_else(missing_owner)?.on_user_unlocked(user)?;
                }
                Ok(())
            }
            "android.intent.action.USER_STOPPED"
            | "android.intent.action.MANAGED_PROFILE_UNAVAILABLE"
            | "android.intent.action.USER_ADDED"
            | "android.intent.action.USER_REMOVED" => Err(CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "NMS user/profile broadcast complete original mutator chain"))),
            _ => Ok(()),
        }
    }

    fn on_package_broadcast(&self, delivery: &BroadcastDelivery)
        -> Result<(), CallbackFailure> {
        let Some(action) = delivery.intent.action.as_deref() else { return Ok(()); };
        match action {
            "android.intent.action.PACKAGE_CHANGED" => {
                let Some(package) = delivery.intent.data.scheme_specific_part.as_deref() else {
                    return Ok(());
                };
                let user = delivery.intent.extra_user_handle.unwrap_or(-1);
                let uid = delivery.intent.extra_uid.unwrap_or(-1);
                let manager = self.package_client.get().and_then(Option::as_ref)
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let cancel = match manager.application_enabled_setting(package, if user == -1 { 0 } else { user }) {
                    Ok(state) => !matches!(state, 0 | 1),
                    Err(error) if error.exception_code() == binder::ExceptionCode::ILLEGAL_ARGUMENT
                        || native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => true,
                    Err(error) => return Err(native_framework::native_binder_death::failure::status_to_callback_failure(error)),
                };
                if cancel {
                    const REASON_PACKAGE_CHANGED: i32 = 5;
                    self.cancel_all_for_package_or_channel(package, None, user, REASON_PACKAGE_CHANGED, true)?;
                }
                self.worker.get().ok_or_else(|| Self::uninitialized_policy_owner(
                    "NMS WorkerHandler before PACKAGE_CHANGED"))?
                    .schedule_package_changed(package.to_owned(), user, uid)
            }
            "android.intent.action.PACKAGE_ADDED"
            | "android.intent.action.PACKAGE_REMOVED"
            | "android.intent.action.PACKAGE_RESTARTED"
            | "android.intent.action.QUERY_PACKAGE_RESTART"
            | "android.intent.action.EXTERNAL_APPLICATIONS_UNAVAILABLE"
            | "android.intent.action.PACKAGES_SUSPENDED"
            | "android.intent.action.PACKAGES_UNSUSPENDED"
            | "android.intent.action.DISTRACTING_PACKAGES_CHANGED" =>
                Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "NMS package broadcast cancel/hide/schedule original chain"))),
            _ => Ok(()),
        }
    }

    fn on_timeout_broadcast(&self, delivery: &BroadcastDelivery)
        -> Result<(), CallbackFailure> {
        let Some(action) = delivery.intent.action.as_deref() else { return Ok(()); };
        if action != "NotificationManagerService.TIMEOUT" { return Ok(()); }
        let key = delivery.intent.extra_key.as_deref()
            .map(|key| key.to_utf16_vec());
        let record = {
            let _monitor = self.notification_lock.lock();
            key.as_deref().and_then(|key| self.notification_lists.posted_by_key_locked(key))
        };
        if record.is_none() { return Ok(()); }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "NMS timeout broadcast cancelNotification original flags/reason")))
    }

    fn on_restore_broadcast(&self, delivery: &BroadcastDelivery)
        -> Result<(), CallbackFailure> {
        if delivery.intent.action.as_deref() != Some("android.os.action.SETTING_RESTORED") {
            return Ok(());
        }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "NMS restore broadcast managed services/catch original chain")))
    }

    fn on_locale_broadcast(&self, delivery: &BroadcastDelivery)
        -> Result<(), CallbackFailure> {
        if delivery.intent.action.as_deref() != Some("android.intent.action.LOCALE_CHANGED") {
            return Ok(());
        }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "NMS locale broadcast channels/Zen/preferences original chain")))
    }

    /// Original SystemService.onDestroy only unregisters these five receiver objects; the
    /// package object was registered under three filters but is unregistered once. The Review
    /// receiver is deliberately not in this list in API 34. A later DeviceConfig listener is
    /// removed here only after its phase-600 constructor/registration has been paired.
    pub fn on_destroy(&self) -> Result<(), CallbackFailure> {
        fn unregister(slot: &Mutex<Option<Arc<NativeRegisteredReceiver>>>, name: &'static str)
            -> Result<(), CallbackFailure> {
            let receiver = lock(slot).as_ref().cloned().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::NotFound, name)))?;
            receiver.unregister_typed().map_err(CallbackFailure::new)?;
            lock(slot).take();
            Ok(())
        }
        unregister(&self.intent_receiver, "NMS intent receiver was not registered")?;
        unregister(&self.package_receiver, "NMS package receiver was not registered")?;
        unregister(&self.timeout_receiver, "NMS timeout receiver was not registered")?;
        unregister(&self.restore_receiver, "NMS restore receiver was not registered")?;
        unregister(&self.locale_receiver, "NMS locale receiver was not registered")?;
        if let Some(listener) = lock(&self.device_config_registration).as_ref() {
            listener.unregister().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        }
        lock(&self.device_config_registration).take();
        lock(&self.device_config_listener).take();
        Ok(())
    }

    fn block_notification_trampoline(&self, uid: i32) -> Result<bool, CallbackFailure> {
        let role = self.role_observer.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let change = if role.as_ref().map_or(false, |observer|
            observer.is_uid_exempt_from_trampoline_restrictions(uid)) {
            227_752_274
        } else {
            167_676_448
        };
        native_framework::native_compat_changes_client::is_change_enabled_by_uid(change, uid)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    fn send_registered_only_broadcast(&self, action: &str) -> Result<(), CallbackFailure> {
        let users = self.user_manager_internal.get().and_then(Option::as_ref)
            .ok_or_else(|| Self::uninitialized_policy_owner("NMS UserManagerInternal"))?;
        let activity = self.activity_manager_internal.get().and_then(Option::as_ref)
            .ok_or_else(|| Self::uninitialized_policy_owner("NMS ActivityManagerInternal"))?;
        let profile_ids = users.get_profile_ids(activity.current_user_id(), true)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let mut intent = Intent::with_action(action);
        intent.flags = native_framework::native_intent::FLAG_RECEIVER_REGISTERED_ONLY;
        for &user in &profile_ids {
            self.context.send_broadcast_as_user(intent.clone(), user, None)?;
        }
        let providers = self.condition_providers.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS ConditionProviders"))?;
        for user in profile_ids {
            for package in providers.approvals().allowed_packages(user) {
                let package = String::from_utf16(&package).map_err(|error|
                    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                        error)))?;
                let mut targeted = Intent::with_action(action);
                targeted.package_name = Some(package);
                targeted.flags = FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT;
                self.context.send_broadcast_as_user(targeted, user, None)?;
            }
        }
        Ok(())
    }

    fn update_interruption_filter_locked(&self) -> Result<(), CallbackFailure> {
        let filter = self.zen_mode.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS ZenModeHelper"))?
            .listener_interruption_filter();
        if self.interruption_filter.load(Ordering::Relaxed) == filter { return Ok(()); }
        self.interruption_filter.store(filter, Ordering::Relaxed);
        // MESSAGE_LISTENER_NOTIFICATION_FILTER_CHANGED and its subclass Binder dispatch are
        // still being paired at the Worker/Listener original owner. A changed mode must not
        // silently look delivered merely because the current saved config remains Zen OFF.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotConnected,
            "NMS listener interruption-filter Handler/Binder dispatch not yet paired")))
    }
    fn uninitialized_policy_owner(name: &'static str) -> CallbackFailure {
        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotConnected, name))
    }

    /// The original init's synchronous policy load, including its AtomicFile monitor. This
    /// cannot be called before all six section owners, Settings and Zen callbacks are retained.
    fn load_policy_file(&self) -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        let file = self.policy_file.get().ok_or_else(|| {
            crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                Self::uninitialized_policy_owner("NMS policy AtomicFile"),
            )
        })?;
        let file = file.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        crate::notification_manager_service::policy_xml::load_ordinary_policy_file(&file, self)
    }

    /// `loadPolicyFile` consumes its own IOException/XML/NumberFormat catch set. Anything
    /// returned here is an uncaught producer error from its original slot, not an empty or
    /// default policy. Keep typed owner/cause objects rather than flattening to text.
    fn uncaught_policy_failure(error: crate::notification_manager_service::policy_xml::PolicyReadFailure) -> CallbackFailure {
        use crate::notification_manager_service::policy_xml::PolicyReadFailure;
        match error {
            PolicyReadFailure::Owner(error) => error,
            PolicyReadFailure::Value(error) => CallbackFailure::new(error),
            PolicyReadFailure::Io(error) => CallbackFailure::new(error),
            PolicyReadFailure::ZenConfig(error) => CallbackFailure::new(error),
            PolicyReadFailure::Xml(message) => CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("NMS loadPolicyFile uncaught XML parser error: {message}"),
            )),
        }
    }

    /// `handleSavePolicyFile`: the one process IoThread Handler and the same Runnable identity
    /// coalesce writes for 250ms. A closed queue's false post result is ignored by Java.
    pub(in crate::notification_manager_service) fn handle_save_policy_file(&self) -> Result<(), CallbackFailure> {
        let io = crate::native_io_thread::IoThread::process_shared().map_err(CallbackFailure::new)?;
        let events = if let Some(events) = self.policy_save.get() {
            events
        } else {
            let owner = self.self_weak.get().ok_or_else(||
                Self::uninitialized_policy_owner("NMS self reference for policy save"))?;
            let handler = io.handler().typed(Arc::new(PolicySaveDispatch(owner.clone())));
            let _ = self.policy_save.set(handler);
            self.policy_save.get().expect("NMS policy save handler installed")
        };
        if !events.handler().has_callback(self.policy_save_callback, None) {
            match events.send_delayed(PolicySaveEvent::Save, 250, MessageOptions {
                callback_token: Some(self.policy_save_callback),
                ..MessageOptions::default()
            }) {
                Ok(()) | Err(HandlerError::QueueClosed) => {},
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        Ok(())
    }

    /// SavePolicyFileRunnable's transaction. Only checked IOException starts failWrite;
    /// unchecked section failures leave AtomicFile's in-progress file as in Java.
    fn save_policy_file(&self) -> Result<(), CallbackFailure> {
        use crate::notification_manager_service::policy_xml::PolicyWriteFailure;
        let file = self.policy_file.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS policy AtomicFile"))?;
        let mut file = file.lock().unwrap_or_else(|e| e.into_inner());
        let mut stream = match file.start_write(0) {
            Ok(stream) => stream,
            Err(error) if native_framework::native_atomic_file::is_io_error(&error) => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "NotificationService",
                    &format!("Failed to save policy file: {error}"));
                return Ok(());
            }
            Err(error) => return Err(CallbackFailure::new(error)),
        };
        let write = crate::notification_manager_service::policy_xml::write_ordinary_policy_xml(&mut stream, self);
        match write {
            Ok(()) => {
                // AtomicFile.finishWrite is void in Java: its sync/close IOException is
                // logged internally and does not enter this Runnable's catch/failWrite.
                // A policy/security failure from the File owner remains unchecked.
                file.finish_write(Some(&stream)).map_err(CallbackFailure::new)?;
            }
            Err(error) if error.is_io() => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "NotificationService",
                    &format!("Failed to save policy file, restoring backup: {error:?}"));
                file.fail_write(Some(&stream)).map_err(CallbackFailure::new)?;
            }
            Err(PolicyWriteFailure::Owner(error)) => return Err(error),
            Err(PolicyWriteFailure::Serialize(error)) =>
                return Err(CallbackFailure::from_boxed(error)),
            Err(PolicyWriteFailure::ZenConfig(error)) =>
                return Err(CallbackFailure::new(error)),
            Err(PolicyWriteFailure::Snooze(crate::notification_manager_service::snooze_helper::SnoozeWriteError::Serialize(error))) =>
                return Err(CallbackFailure::from_boxed(error)),
        }
        drop(file);
        native_framework::native_backup_manager::data_changed(&self.context.package_name())
    }

    /// `readPolicyXml` obtains UserInfo immediately after beginDocument. The result is
    /// nullable even for USER_ALL; ordinary policy load still performs this lookup but
    /// only restore dereferences the managed/clone profile bits.
    fn policy_user_profile_kinds(
        &self,
        user: i32,
    ) -> Result<Option<(bool, bool)>, crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        let users = self.user_manager_internal.get().and_then(Option::as_ref)
            .ok_or_else(|| {
                crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                    native_framework::native_binder_death::failure::status_to_callback_failure(
                        binder::Status::new_exception_str(
                            binder::ExceptionCode::NULL_POINTER,
                            Some("UserManagerInternal"),
                        ),
                    ),
                )
            })?;
        users.get_user_profile_kinds(user).map_err(|status| {
            crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                native_framework::native_binder_death::failure::status_to_callback_failure(status),
            )
        })
    }

    /// Original `canUseManagedServices` predicate installed immediately before
    /// `loadPolicyFile`.  Only the checked PackageManager RemoteException is logged and
    /// ignored; a denied permission is false and other failures keep their owner carrier.
    /// The retained AppGlobals IPackageManager is distinct from Context PackageManager.
    fn can_use_managed_services(
        &self,
        package: &[u16],
        user: i32,
        required_permission: Option<&str>,
    ) -> Result<bool, crate::native_managed_services::PolicyReadError> {
        use crate::native_managed_services::PolicyReadError;
        let Some(permission) = required_permission else { return Ok(true); };
        let package = String::from_utf16(package).map_err(|error| {
            PolicyReadError::Runtime(CallbackFailure::new(error))
        })?;
        let pm = self.package_client.get().and_then(Option::as_ref).ok_or_else(|| {
            PolicyReadError::Runtime(native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER,
                    Some("AppGlobals.getPackageManager()"),
                ),
            ))
        })?;
        match pm.check_permission_remote(permission, &package, user) {
            Ok(grant) => Ok(grant == 0),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                native_framework::native_log_output::error(
                    native_framework::native_log_output::SYSTEM,
                    "NotificationService",
                    &format!("can't talk to pm: {error}"),
                );
                Ok(true)
            }
            Err(error) => Err(PolicyReadError::Runtime(
                native_framework::native_binder_death::failure::status_to_callback_failure(error),
            )),
        }
    }

    /// First-boot `setNotificationPolicyAccessGrantedForUser` through the local NMS Binder
    /// object. ConditionProviders.getRequiredPermission is null, so the managed-service
    /// predicate succeeds without a PackageManager check; the service still takes the same
    /// clean-identity boundary around approval, unordered broadcast and policy save.
    fn allow_dnd_package(&self, user: i32, package: &[u16])
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        self.check_system_or_shell_for_default_grant()?;
        let _identity = BinderCallingIdentity::clear();
        if self.can_use_managed_services(package, user, None)? {
            let providers = self.condition_providers.get().ok_or_else(||
                crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                    Self::uninitialized_policy_owner("NMS ConditionProviders")))?;
            providers.set_package_or_component_enabled(package, user, true, true, true)
                .map_err(crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner)?;
            self.send_policy_access_changed(package, user, true)?;
            self.handle_save_policy_file()
                .map_err(crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner)?;
        }
        Ok(())
    }

    /// Caller has performed the original specific permission check and owner mutation.
    /// The flag differs between default DND and Listener/Assistant grants.
    pub(in crate::notification_manager_service) fn send_policy_access_changed(&self, package: &[u16], user: i32, before_boot: bool)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        let package = String::from_utf16(package).map_err(|error|
            crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(CallbackFailure::new(error)))?;
        let mut intent = Intent::with_action(
            "android.app.action.NOTIFICATION_POLICY_ACCESS_GRANTED_CHANGED");
        intent.package_name = Some(package);
        intent.add_flags(if before_boot { FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT }
            else { native_framework::native_intent::FLAG_RECEIVER_REGISTERED_ONLY });
        self.context.send_broadcast_as_user(intent, user, None)
            .map_err(crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner)
    }

    /// The NMS-local Binder setter called by allowNotificationListener in the missing-file
    /// branch. The true userSet parameter deliberately bypasses the user's prior-choice guard.
    fn allow_notification_listener(&self, user: i32, listener: &Utf16ComponentName)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        let calling_uid = native_framework::native_binder_process::calling_uid();
        let app_id = calling_uid % 100_000;
        if calling_uid != 0 && app_id != 1000 && app_id != 1001 {
            self.context.enforce_calling_permission(
                "android.permission.MANAGE_NOTIFICATION_LISTENERS",
                Some("Caller must hold android.permission.MANAGE_NOTIFICATION_LISTENERS"))
                .map_err(|status| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                    native_framework::native_binder_death::failure::status_to_callback_failure(status)))?;
        }
        let flattened = listener.flatten_utf16();
        const MAX_SERVICE_COMPONENT_NAME_LENGTH: usize = 500;
        if flattened.len() > MAX_SERVICE_COMPONENT_NAME_LENGTH {
            let text = String::from_utf16_lossy(&flattened);
            return Err(crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                        Some(format!("Component name too long: {text}"))))));
        }
        let _identity = BinderCallingIdentity::clear();
        if self.can_use_managed_services(listener.package_utf16(), user, None)? {
            self.condition_providers.get().ok_or_else(||
                crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                    Self::uninitialized_policy_owner("NMS ConditionProviders")))?
                .set_package_or_component_enabled(&flattened, user, false, true, true)
                .map_err(crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner)?;
            self.listeners.get().ok_or_else(||
                crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                    Self::uninitialized_policy_owner("NMS NotificationListeners")))?
                .set_package_or_component_enabled(&flattened, user, true, true, true)
                .map_err(crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner)?;
            self.send_policy_access_changed(listener.package_utf16(), user, false)?;
            self.handle_save_policy_file()
                .map_err(crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner)?;
        }
        Ok(())
    }

    fn check_system_or_shell_for_default_grant(&self)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        let uid = native_framework::native_binder_process::calling_uid();
        let app_id = uid % 100_000;
        if matches!(uid, 0 | 2000) || matches!(app_id, 1000 | 1001) {
            return Ok(());
        }
        Err(crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
            native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                    Some(format!("Disallowed call for uid {uid}"))))))
    }

    /// Direct protected NMS setter, *not* the public Binder wrapper: each enabled profile is
    /// visited, and the Assistant's required request permission is checked for that profile.
    fn allow_notification_assistant(&self, base_user: i32, assistant: &Utf16ComponentName)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        let users = self.user_manager.get().and_then(Option::as_ref).ok_or_else(||
            crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                Self::uninitialized_policy_owner("NMS Context UserManager")))?;
        let flattened = assistant.flatten_utf16();
        for profile in users.enabled_profiles(base_user).map_err(|status|
            crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                native_framework::native_binder_death::failure::status_to_callback_failure(status)))? {
            let user = profile.id;
            if !self.can_use_managed_services(assistant.package_utf16(), user,
                Some("android.permission.REQUEST_NOTIFICATION_ASSISTANT_SERVICE"))? {
                continue;
            }
            self.condition_providers.get().ok_or_else(||
                crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                    Self::uninitialized_policy_owner("NMS ConditionProviders")))?
                .set_package_or_component_enabled(&flattened, user, false, true, true)
                .map_err(crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner)?;
            self.assistants.get().ok_or_else(||
                crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                    Self::uninitialized_policy_owner("NMS NotificationAssistants")))?
                .set_package_or_component_enabled(&flattened, user, true, true, false)
                .map_err(crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner)?;
            self.send_policy_access_changed(assistant.package_utf16(), user, false)?;
            self.handle_save_policy_file()
                .map_err(crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner)?;
        }
        Ok(())
    }

    /// `allowAssistant` re-queries the all-package service set for each candidate. The two
    /// direct-boot flags are explicit even while the user remains locked at PRE_BOOT.
    fn allow_assistant_candidate(&self, user: i32, candidate: &Utf16ComponentName)
        -> Result<bool, crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        const BOTH_DIRECT_BOOT: i32 = 0x000c_0000;
        let assistants = self.assistants.get().ok_or_else(||
            crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                Self::uninitialized_policy_owner("NMS NotificationAssistants")))?;
        let valid = assistants.context_fields()
            .query_package_for_services_with_extra_flags(None, BOTH_DIRECT_BOOT, user)
            .map_err(|status| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                native_framework::native_binder_death::failure::status_to_callback_failure(status)))?;
        if !valid.contains(candidate) { return Ok(false); }
        self.allow_notification_assistant(user, candidate)?;
        Ok(true)
    }

    /// The Assistant's post-policy migration check reads this Context's retained Secure
    /// Settings holder for the requested user. Only the exact value 1 marks migration done.
    pub(in crate::notification_manager_service) fn is_nas_migration_done(&self, user: i32) -> Result<bool, CallbackFailure> {
        let settings = self.settings.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Settings view"))?;
        Ok(settings.secure_for_user("nas_settings_updated", 0, user)? == 1)
    }

    /// The original UserManager.getProfileIds(baseUser, false) includes disabled profiles;
    /// writes are attempted in returned order, and Secure.putIntForUser's boolean is ignored.
    pub(in crate::notification_manager_service) fn set_nas_migration_done(&self, base_user: i32) -> Result<(), CallbackFailure> {
        let users = self.user_manager.get().and_then(Option::as_ref).ok_or_else(||
            Self::uninitialized_policy_owner("NMS Context UserManager"))?;
        let settings = self.settings.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Settings view"))?;
        for profile in users.profile_ids(base_user, false)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
            let _ = settings.secure_put_int_for_user("nas_settings_updated", 1, profile)?;
        }
        Ok(())
    }

    /// `setDefaultAssistantForUser`: DeviceConfig's live override is queried first, then the
    /// resource/XML default components in their original ArraySet order. An invalid override
    /// never suppresses the fallback, and each candidate receives its own validity query.
    pub(in crate::notification_manager_service) fn set_default_assistant_for_user(&self, user: i32)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        const BOTH_DIRECT_BOOT: i32 = 0x000c_0000;
        let assistants = self.assistants.get().ok_or_else(||
            crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                Self::uninitialized_policy_owner("NMS NotificationAssistants")))?;
        let config = self.device_config.get().ok_or_else(||
            crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                Self::uninitialized_policy_owner("NMS shared DeviceConfig input")))?;
        if let Some(package) = config.get_string("systemui", "nas_default_service")
            .map_err(|status| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                native_framework::native_binder_death::failure::status_to_callback_failure(status)))? {
            let package: Vec<u16> = package.to_utf16_vec();
            for candidate in assistants.context_fields()
                .query_package_for_services_with_extra_flags(
                    Some(&package), BOTH_DIRECT_BOOT, user)
                .map_err(|status| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                    native_framework::native_binder_death::failure::status_to_callback_failure(status)))? {
                if self.allow_assistant_candidate(user, &candidate)? { return Ok(()); }
            }
        }
        for candidate in assistants.approvals().default_components() {
            if self.allow_assistant_candidate(user, &candidate)? { return Ok(()); }
        }
        Ok(())
    }
    /// `init` assigns the two *already evaluated* onStart arguments. In particular, neither
    /// AppGlobals nor Context may be queried a second time after later constructor arguments
    /// have run: their nullable identities and exception positions are observable.
    fn retain_package_managers_at_init(&self, raw: Option<NativePackageClient>,
        context: Option<NativeContextPackageManager>) -> Result<(), CallbackFailure> {
        self.package_client.set(raw).map_err(|_| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "NMS AppGlobals PackageManager already initialized",
            ))
        })?;
        self.package_manager.set(context).map_err(|_| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "NMS Context PackageManager already initialized",
            ))
        })
    }

    /// Assigned in the original init body after PackageManagerInternal and
    /// PermissionPolicyInternal, before the first policy-file read. A null LocalService stays
    /// null; a later publication cannot silently repair this instance's retained field.
    fn capture_user_manager_internal_at_init(&self) -> Result<(), CallbackFailure> {
        let users = native_user_manager_internal_client::UserManagerInternal::get();
        self.user_manager_internal.set(users).map_err(|_| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "NMS UserManagerInternal already initialized",
            ))
        })
    }

    /// Retain exactly the LocalServices result evaluated in onStart after TelephonyManager.
    /// Re-querying here could observe a different service publication than the Java argument.
    fn retain_activity_manager_internal_at_init(&self,
        manager: Option<ActivityManagerInternal>)
        -> Result<(), CallbackFailure> {
        #[cfg(not(native_services_image))]
        let local = manager.as_ref().map(
            crate::native_activity_manager_service::ActivityManagerLocalServiceLease::from_internal);
        self.activity_manager_internal.set(manager).map_err(|_| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::AlreadyExists,
                "NMS ActivityManagerInternal already initialized")))?;
        #[cfg(not(native_services_image))]
        self.activity_manager_local.set(local).map_err(|_| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::AlreadyExists,
                "NMS ActivityManager LocalService view already initialized")))?;
        Ok(())
    }

    /// Init assigns mAtm and immediately registers one NMS trampoline callback. The nullable
    /// LocalService result is dereferenced only here, after its onStart argument evaluation;
    /// the callback retains the class-static ALLOWLIST_TOKEN Binder identity.
    fn register_trampoline_callback_at_init(self: &Arc<Self>,
        atm: Option<crate::native_activity_task_manager::ActivityTaskManagerLocalServiceLease>)
        -> Result<(), CallbackFailure> {
        self.activity_task_manager_internal.set(atm).map_err(|_atm|
            Self::uninitialized_policy_owner("NMS ActivityTaskManagerInternal already assigned"))?;
        let atm = self.activity_task_manager_internal.get().and_then(Option::as_ref)
            .ok_or_else(|| native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                    Some("ActivityTaskManagerInternal"))))?;
        let callback: Arc<dyn crate::native_activity_task_manager::ActivityTaskBackgroundActivityStartCallback> =
            Arc::new(NmsTrampolineCallback { owner: Arc::downgrade(self),
                token: allowlist_token()? });
        atm.set_background_activity_start_callback(Some(callback));
        Ok(())
    }

    /// NMS.init constructs its StrongAuthTracker subclass at its original position,
    /// after PlatformCompat lookup and before extractor-resource loading. This same object is
    /// later registered at PHASE_SYSTEM_SERVICES_READY; neither phase samples LSS on demand.
    fn construct_strong_auth_tracker_at_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let tracker = native_framework::native_lock_pattern_utils::StrongAuthTracker::new(
            &self.context, Some(Box::new(
                NmsStrongAuthHook(Arc::downgrade(self))))).map_err(CallbackFailure::new)?;
        self.strong_auth_tracker.set(tracker).map_err(|_| Self::uninitialized_policy_owner(
            "NMS StrongAuthTracker already constructed"))
    }

    /// Immediately after StrongAuthTracker construction, init reads the extractor class
    /// names. This is deliberately before UsageStats/Zen/Preferences construction, even though
    /// RankingHelper consumes the names later; only Resources.NotFound falls back to empty.
    fn read_extractor_names_at_init(&self) -> Result<(), CallbackFailure> {
        let resources = self.context.context_resources().map_err(crate::notification_manager_service::notification_record::resource_failure)?;
        let resources = resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let names = match resources.string_array_classified(
            ids::CONFIG_NOTIFICATIONSIGNALEXTRACTORS) {
            Ok(names) => names,
            Err(error) if error.not_found => Vec::new(),
            Err(error) => return Err(crate::notification_manager_service::notification_record::resource_failure(error)),
        };
        self.extractor_names.set(names).map_err(|_| Self::uninitialized_policy_owner(
            "NMS extractor names already read"))
    }

    /// The subclass's SparseBooleanArray is distinct from the Framework base's flags map.
    /// Original `isInLockDownMode` does not take the synchronized callback monitor; doing so
    /// under mNotificationLock would invert the callback's monitor→mNotificationLock order.
    /// This narrow Mutex provides Rust memory safety only and is never held over callbacks.
    pub(in crate::notification_manager_service) fn is_in_lockdown_mode(&self, user: i32) -> bool {
        self.strong_auth_lockdown.lock().unwrap_or_else(|e| e.into_inner())
            .iter().find(|(id, _)| *id == user).map_or(false, |(_, locked)| *locked)
    }

    fn on_strong_auth_required_changed(&self, user: i32, flags: i32)
        -> Result<(), CallbackFailure> {
        const STRONG_AUTH_REQUIRED_AFTER_USER_LOCKDOWN: i32 = 0x20;
        const REASON_LOCKDOWN: i32 = 23;
        let next = flags & STRONG_AUTH_REQUIRED_AFTER_USER_LOCKDOWN != 0;
        if next == self.is_in_lockdown_mode(user) { return Ok(()); }
        if next {
            let _notification_lock = self.notification_lock.lock();
            let listeners = self.listeners.get().ok_or_else(||
                Self::uninitialized_policy_owner("NMS listeners before StrongAuth callback"))?;
            for index in 0..self.notification_lists.posted_len_locked() {
                let record = self.notification_lists.posted_at_locked(index).ok_or_else(||
                    Self::uninitialized_policy_owner("NMS posted Record disappeared under lock"))?;
                let record_user = record.lock().unwrap_or_else(|e| e.into_inner())
                    .sbn.lock().unwrap_or_else(|e| e.into_inner()).user_id;
                if record_user == user {
                    listeners.notify_removed_locked(&record, REASON_LOCKDOWN,
                        Some(record.clone()))?;
                }
            }
        }
        {
            let mut states = self.strong_auth_lockdown.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, state)) = states.iter_mut().find(|(id, _)| *id == user) {
                *state = next;
            } else { states.push((user, next)); }
        }
        if !next {
            let _notification_lock = self.notification_lock.lock();
            let worker = self.worker.get().ok_or_else(||
                Self::uninitialized_policy_owner("NMS WorkerHandler before StrongAuth callback"))?;
            let mut delay = 0;
            for index in 0..self.notification_lists.posted_len_locked() {
                let record = self.notification_lists.posted_at_locked(index).ok_or_else(||
                    Self::uninitialized_policy_owner("NMS posted Record disappeared under lock"))?;
                let record_user = record.lock().unwrap_or_else(|e| e.into_inner())
                    .sbn.lock().unwrap_or_else(|e| e.into_inner()).user_id;
                if record_user != user { continue; }
                let owner = self.self_weak.get().and_then(Weak::upgrade).ok_or_else(||
                    Self::uninitialized_policy_owner("NMS released during StrongAuth callback"))?;
                worker.post_delayed_callback(delay, Box::new(move || {
                    let _notification_lock = owner.notification_lock.lock();
                    let listeners = owner.listeners.get().ok_or_else(||
                        Self::uninitialized_policy_owner("NMS listeners before lockdown repost"))?;
                    listeners.notify_posted_locked(&record, Some(&record), true)
                }))?;
                delay += 20;
            }
        }
        Ok(())
    }

    /// Assign the Context UserManager evaluated in onStart's argument list, before policy
    /// restoration. Assistant grants use this exact instance's `getEnabledProfiles`.
    fn retain_context_user_manager_at_init(&self, users: Option<NativeContextUserManager>)
        -> Result<(), CallbackFailure> {
        self.user_manager.set(users).map_err(|_| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "NMS Context UserManager already initialized",
            ))
        })
    }

    /// Original init retains this LocalService before the user and policy references. Both
    /// enqueue and cancel resolveNotificationUid against this exact instance after startup.
    fn capture_package_manager_internal_at_init(&self) -> Result<(), CallbackFailure> {
        let package = native_package_manager_internal_client::PackageManagerInternal::get();
        self.package_manager_internal.set(package).map_err(|_| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "NMS PackageManagerInternal already initialized",
            ))
        })
    }

    /// Retain the onStart `getLocalService(LightsManager.class)` argument. The two getLight
    /// operations happen later, after policy loading and status-bar delegation.
    fn retain_lights_manager_at_init(&self, manager: Option<Arc<LightsService>>)
        -> Result<(), CallbackFailure> {
        self.lights_manager.set(manager).map_err(|_manager|
            Self::uninitialized_policy_owner("NMS LightsManager argument already evaluated"))
    }

    /// Original init after loadPolicy/status-bar delegate. Even when a light is absent, the
    /// second getLight call still occurs on the same LightsManager LocalService instance.
    fn capture_lights_at_init(&self) -> Result<(), CallbackFailure> {
        let manager = self.lights_manager.get().and_then(Option::as_ref).ok_or_else(||
            native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                    Some("LightsManager"))))?;
        let notification = manager.get_light(4);
        let attention = manager.get_light(5);
        self.notification_light.set(notification).map_err(|_light|
            Self::uninitialized_policy_owner("NMS notification light already assigned"))?;
        self.attention_light.set(attention).map_err(|_light|
            Self::uninitialized_policy_owner("NMS attention light already assigned"))
    }

    /// Caller owns mNotificationLock. The current empty mLights list is its real constructor
    /// state: the Java loop visits no keys, then turns off a nonnull notification light. A
    /// future nonempty list must pair mNotificationsByKey/isInCall/screen state at this same
    /// method; it cannot be silently treated as the constructor's empty case.
    fn update_lights_locked(&self) -> Result<(), CallbackFailure> {
        let light = self.notification_light.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS notification light before pulse update"))?;
        let Some(light) = light.as_ref() else { return Ok(()); };
        if !self.lights.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "NMS nonempty LED list needs live Record/call/screen updateLightsLocked")));
        }
        light.turn_off().map_err(CallbackFailure::new)
    }

    /// `new AtomicFile(new File(systemDir, "notification_policy.xml"),
    /// "notification-policy")` is evaluated in onStart's init argument list after
    /// NotificationUsageStats. `systemDir` itself was obtained from Environment before the
    /// ranking thread started; this consumer must not recompute it later.
    fn construct_policy_file_argument(&self, system_dir: &FilePath)
        -> Result<native_framework::native_atomic_file::AtomicFile, CallbackFailure> {
        let path = system_dir.child(Some(&"notification_policy.xml".to_utf16_vec())).map_err(CallbackFailure::new)?;
        native_framework::native_atomic_file::AtomicFile::with_commit_tag(
            path, "notification-policy".to_owned()).map_err(CallbackFailure::new)
    }

    /// onStart's `getGroupHelper()` evaluates the original Context Resources integer after
    /// constructing the policy AtomicFile and before ActivityManager.getService. It binds the
    /// callback to this same NMS; no autogroup callback can claim success until its real root
    /// mutation producer is paired.
    fn construct_group_helper_argument(self: &Arc<Self>)
        -> Result<Arc<GroupHelper>, CallbackFailure> {
        let threshold = self.context.context_integer_classified(ids::CONFIG_AUTOGROUPATCOUNT)
            .map_err(crate::notification_manager_service::notification_record::resource_failure)?;
        self.auto_group_at_count.store(threshold, Ordering::Relaxed);
        let callback: Arc<dyn GroupCallback> = Arc::new(NmsGroupCallback(Arc::downgrade(self)));
        Ok(Arc::new(GroupHelper::new(threshold, callback)))
    }

    /// Original onStart init argument after Context UserManager, before StatsManager. This
    /// creates its own Context UserManager and SettingsObserver now; phase 600 later schedules
    /// cleanup and registers the observer on this retained instance.
    fn construct_history_manager_argument(&self, worker: &WorkerHandler)
        -> Result<Arc<NotificationHistoryManager>, CallbackFailure> {
        let settings = self.settings.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Settings before HistoryManager"))?;
        NotificationHistoryManager::new(self.context.clone(), &worker.handler(), settings.clone())
    }

    /// onStart reads this bool after constructing the main WorkerHandler and before evaluating
    /// init's RankingHandler argument. It is the input to PreferencesHelper's original ctor.
    fn read_review_configuration_at_on_start(&self) -> Result<(), CallbackFailure> {
        let enabled = self.context.context_boolean_classified(
            ids::CONFIG_NOTIFICATIONREVIEWPERMISSIONS).map_err(crate::notification_manager_service::notification_record::resource_failure)?;
        self.show_review_permissions_notification.store(enabled, Ordering::Relaxed);
        Ok(())
    }

    /// The original PreferencesHelper constructor runs after Zen creation/callback insertion
    /// and before RankingHelper. Publish this field only after media Settings, current-user and
    /// Zen bypass synchronization all return normally; a failed ctor leaves no half instance.
    fn construct_preferences_at_init(&self) -> Result<(), CallbackFailure> {
        let pm = self.package_manager.get().and_then(Option::as_ref).ok_or_else(||
            Self::uninitialized_policy_owner("NMS Context PackageManager before Preferences"))?;
        let settings = self.settings.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Settings view before Preferences"))?;
        let zen = self.zen_mode.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS ZenModeHelper before Preferences"))?;
        let preferences = Arc::new(PreferencesHelper::new(self.context.clone(), pm.clone(),
            settings.clone(), self.show_review_permissions_notification.load(Ordering::Relaxed)));
        preferences.initialize_constructor(zen.notification_policy().state, self)?;
        self.preferences.set(preferences).map_err(|_| Self::uninitialized_policy_owner(
            "NMS PreferencesHelper already constructed"))
    }

    /// RankingHelper consumes the already-read string-array after Preferences construction;
    /// it must not re-read Resources or move that earlier catch across constructor side effects.
    fn construct_ranking_helper_at_init(&self) -> Result<(), CallbackFailure> {
        let names = self.extractor_names.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS extractor names before RankingHelper"))?;
        let settings = self.settings.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Settings view before RankingHelper"))?;
        let preferences = self.preferences.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Preferences before RankingHelper"))?;
        let zen = self.zen_mode.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Zen before RankingHelper"))?;
        let usage = self.usage_stats.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS UsageStats before RankingHelper"))?;
        let ranking = RankingHelper::new(self.context.clone(), &self.activity_thread, settings,
            preferences.clone(), zen.clone(), usage.clone(), names)?;
        self.ranking_helper.set(Arc::new(ranking)).map_err(|_| Self::uninitialized_policy_owner(
            "NMS RankingHelper already constructed"))
    }

    /// onStart evaluates three separate AppGlobals.getPackageManager() calls, one for each
    /// managed-service constructor, *after* the init PackageManager/Context/Lights arguments.
    /// The static producer may return the same Binder each time, but a single early query and
    /// three clones would move later failures ahead of the preceding constructors.
    fn construct_managed_service_arguments(self: &Arc<Self>)
        -> Result<(Arc<NotificationListeners>, Arc<NotificationAssistants>,
            Arc<ConditionProviders>), CallbackFailure> {
        let effects = NotificationSubserviceEffects::new(Arc::downgrade(self));
        let listener_effects: Arc<dyn ListenerEffects> = effects.clone();
        let listener_pm = NativePackageClient::connect().map_err(
            native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let listeners = NotificationListeners::new(self.context.clone(),
            self.notification_lock.clone(), self.user_profiles.clone(),
            listener_pm, self.activity_thread.clone(), listener_effects)
            .map_err(CallbackFailure::new)?;
        let assistant_callbacks: Arc<dyn AssistantCallbacks> = effects;
        let assistant_pm = NativePackageClient::connect().map_err(
            native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let assistants = NotificationAssistants::new(self.context.clone(),
            self.notification_lock.clone(), self.user_profiles.clone(),
            assistant_pm, self.activity_thread.clone(), &listeners,
            assistant_callbacks)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let conditions_pm = NativePackageClient::connect().map_err(
            native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let conditions = ConditionProviders::new(self.context.clone(),
            self.user_profiles.clone(), conditions_pm, self.activity_thread.clone())
            .map_err(CallbackFailure::new)?;
        Ok((listeners, assistants, conditions))
    }

    /// `init` constructs the one ZenModeHelper only after the ConditionProviders instance and
    /// same Context PackageManager have been retained. Its constructor synchronously installs
    /// SettingsObserver/Filtering/Conditions; NMS then appends its callback before creating
    /// PreferencesHelper. No policy file has been read yet at this point.
    fn construct_zen_at_init(self: &Arc<Self>,
        resolver: native_framework::SystemUiFlagResolver)
        -> Result<(), CallbackFailure> {
        let settings = self.settings.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Settings view before Zen construction"))?;
        let providers = self.condition_providers.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS ConditionProviders before Zen construction"))?;
        let package_manager = self.package_manager.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Context PackageManager before Zen construction"))?;
        let constructors = NativeSystemProviderConstructors {
            activity_thread: self.activity_thread.clone(), settings: settings.clone(),
        };
        let event_logger = crate::native_zen_mode_event_logger::ZenModeEventLogger::new(
            package_manager.clone());
        let zen = crate::native_zen_mode_helper::ZenModeHelper::construct(self.context.clone(),
            settings.clone(), providers.clone(), &constructors, resolver, event_logger)?;
        self.zen_mode.set(zen.clone()).map_err(|_| Self::uninitialized_policy_owner(
            "NMS ZenModeHelper already constructed"))?;
        zen.add_callback(Arc::new(NmsZenCallback(Arc::downgrade(self))));
        Ok(())
    }

    /// Original init lines 2401–2402, after the policy load, light/resource reads and
    /// DEVICE_PROVISIONED gate: `initZenMode` may dispatch callbacks, then the field is assigned
    /// directly. It must not call updateInterruptionFilterLocked or post a change notification
    /// from the initial UNKNOWN value.
    fn initialize_zen_after_policy_at_init(&self) -> Result<(), CallbackFailure> {
        let zen = self.zen_mode.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS ZenModeHelper before initZenMode"))?;
        zen.init_zen_mode()?;
        self.interruption_filter.store(zen.listener_interruption_filter(), Ordering::Relaxed);
        Ok(())
    }

    /// The first statement in `init` after retaining its WorkerHandler and Resources reads
    /// Global.MAX_NOTIFICATION_ENQUEUE_RATE with the original field initializer's 5f default.
    /// The later SettingsObserver read uses the then-current field value as its default.
    fn read_initial_max_enqueue_rate_at_init(&self) -> Result<(), CallbackFailure> {
        let settings = self.settings.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Settings before enqueue-rate init"))?;
        let value = settings.global_float("max_notification_enqueue_rate", 5.0)?;
        *self.max_package_enqueue_rate.lock().unwrap_or_else(|e| e.into_inner()) = value;
        Ok(())
    }

    /// Created after initZenMode, UserProfiles.updateCache and the conditional Telephony
    /// listener, before Archive's resource read. Registration and the first synchronous update
    /// remain at phase 600; this field strongly retains the original observer in the meantime.
    fn construct_settings_observer_at_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let settings = self.settings.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Settings before SettingsObserver"))?;
        let worker = self.worker.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS WorkerHandler before SettingsObserver"))?;
        let outer: Arc<dyn SettingsObserverEffects> = self.clone();
        let observer = NotificationSettingsObserver::new(self.context.clone(), settings.clone(),
            &worker.handler(), Arc::downgrade(&outer)).map_err(|error|
                error.into_callback_failure())?;
        self.settings_observer.set(observer).map_err(|_observer|
            Self::uninitialized_policy_owner("NMS SettingsObserver already constructed"))
    }

    /// Original `new Archive(resources.getInteger(...))` immediately follows observer
    /// construction; a missing resource/error is not replaced by an empty archive.
    fn construct_archive_at_init(&self) -> Result<(), CallbackFailure> {
        let size = self.context.context_integer_classified(
            ids::CONFIG_NOTIFICATIONSERVICEARCHIVESIZE).map_err(crate::notification_manager_service::notification_record::resource_failure)?;
        self.archive.set(Archive::new(size)).map_err(|_archive|
            Self::uninitialized_policy_owner("NMS Archive already constructed"))
    }

    /// Phase 600's first synchronous statement registers eight observers and then calls
    /// update(null). Accepted registrations and queued Handler callbacks are never rolled back
    /// merely because a later registration or branch failed.
    fn observe_settings_at_apps_can_start(&self) -> Result<(), CallbackFailure> {
        self.settings_observer.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS SettingsObserver before phase 600"))?
            .observe().map_err(|error| error.into_callback_failure())
    }

    /// `cancelNotificationInternal` is the common original Binder/LocalService cancellation
    /// ingress.  It resolves the incoming user and posting UID *before* inspecting the posted
    /// and enqueued lists, then posts a distinct Runnable on the existing WorkerHandler.  The
    /// caller-supplied UID is not a replacement for Binder.getCallingUid in the system-only
    /// flag exemption.
    #[allow(clippy::too_many_arguments)]
    pub fn cancel_notification_internal(
        &self,
        package: &str,
        op_package: &str,
        calling_uid: i32,
        calling_pid: i32,
        tag: Option<&[u16]>,
        id: i32,
        incoming_user: i32,
    ) -> Result<(), CallbackFailure> {
        const INVALID_UID: i32 = -1;
        const SYSTEM_UID: i32 = 1000;
        const FLAG_FOREGROUND_SERVICE: i32 = 0x40;
        const FLAG_AUTOGROUP_SUMMARY: i32 = 0x400;
        const FLAG_USER_INITIATED_JOB: i32 = 0x8000;
        const REASON_APP_CANCEL: i32 = 8;

        let user = crate::notification_manager_service::notification_enqueue::incoming_user_for_notification(
            calling_pid,
            calling_uid,
            incoming_user,
            "cancelNotificationWithTag",
            package,
        )?;
        let pm = self
            .package_manager
            .get()
            .and_then(Option::as_ref)
            .ok_or_else(|| {
                native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(
                        binder::ExceptionCode::NULL_POINTER,
                        Some("Context PackageManager"),
                    ),
                )
            })?;
        let preferences = self.preferences.get().ok_or_else(|| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotConnected,
                "NotificationManagerService PreferencesHelper is not initialized",
            ))
        })?;
        let package_internal = self.package_manager_internal.get().and_then(Option::as_ref);
        let uid = crate::notification_manager_service::notification_enqueue::resolve_notification_uid(
            pm,
            package_internal,
            preferences,
            op_package,
            package,
            calling_uid,
            user,
        )?;
        if uid == INVALID_UID {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM,
                "NotificationService",
                &format!(
                    "{op_package}:{calling_uid} trying to cancel notification for nonexistent pkg {package} in user {user}"
                ),
            );
            return Ok(());
        }

        if package != op_package {
            let _monitor = self.notification_lock.lock();
            if let Some(record) = self
                .notification_lists
                .find_notification_locked(package, tag, id, user)
            {
                let record = record
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let actual_op_package = record
                    .sbn
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .op_package_name
                    .clone();
                if op_package != actual_op_package {
                    let tag_for_message = tag
                        .map(String::from_utf16_lossy)
                        .unwrap_or_else(|| "null".to_owned());
                    return Err(native_framework::native_binder_death::failure::status_to_callback_failure(
                        binder::Status::new_exception_str(
                            binder::ExceptionCode::SECURITY,
                            Some(format!(
                                "{op_package} does not have permission to cancel a notification they did not post {tag_for_message} {id}"
                            )),
                        ),
                    ));
                }
            }
        }

        let must_not_have_flags = if native_framework::native_binder_process::calling_uid() as i32 == SYSTEM_UID {
            0
        } else {
            FLAG_FOREGROUND_SERVICE | FLAG_USER_INITIATED_JOB | FLAG_AUTOGROUP_SUMMARY
        };
        let request = CancelNotification {
            calling_uid: uid,
            calling_pid,
            package: package.to_owned(),
            tag: tag.map(<[u16]>::to_vec),
            id,
            must_have_flags: 0,
            must_not_have_flags,
            send_delete: false,
            user_id: user,
            reason: REASON_APP_CANCEL,
            rank: -1,
            count: -1,
            elapsed_time_ms: elapsed_realtime_millis() as i64,
            callback_identity: CallbackToken::new(),
        };
        self.worker
            .get()
            .ok_or_else(|| {
                CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::NotConnected,
                    "NotificationManagerService WorkerHandler is not initialized",
                ))
            })?
            .schedule_cancel(request)
    }

    /// The channel-delete call posts cancelAll even when no matching notification exists.
    /// The Runnable's list reads happen later on the original WorkerHandler, after Preferences
    /// deletion has already begun. Posted and enqueued matches run their independent inverse
    /// passes; any unpaired conditional effect is encountered only at its actual trigger.
    fn cancel_all_for_deleted_channel(&self, package: &str, channel_id: &str,
        user_id: i32) -> Result<(), CallbackFailure> {
        const REASON_CHANNEL_REMOVED: i32 = 20;
        self.cancel_all_for_package_or_channel(package, Some(channel_id), user_id, REASON_CHANNEL_REMOVED, false)
    }

    fn cancel_all_for_package_or_channel(&self, package: &str, channel: Option<&str>, user_id: i32,
        reason: i32, send_delete: bool) -> Result<(), CallbackFailure> {
        let calling_uid = native_framework::native_process_uid::my_uid();
        let calling_pid = std::process::id() as i32;
        let elapsed_time_ms = elapsed_realtime_millis() as i64;
        let package = package.to_owned();
        let channel = channel.map(|id| id.to_utf16_vec());
        let owner = self.self_weak.get().and_then(Weak::upgrade).ok_or_else(||
            Self::uninitialized_policy_owner("NMS released before cancelAll Runnable"))?;
        let worker = self.worker.get().ok_or_else(|| Self::uninitialized_policy_owner(
            "NMS WorkerHandler before cancelAll Runnable"))?;
        match HandlerExecutor::new(&worker.handler()).execute_fallible(move || {
                crate::native_server_notification_event_log::write_notification_cancel_all(
                    calling_uid, calling_pid, Some(&package), user_id, 0, 0,
                    reason, None);
                let _monitor = owner.notification_lock.lock();
                for posted in [true, false] {
                    owner.cancel_package_by_list_locked(posted, &package,
                        channel.as_deref(), user_id, reason, send_delete, elapsed_time_ms)?;
                }
                owner.snooze.get().ok_or_else(|| Self::uninitialized_policy_owner(
                    "NMS SnoozeHelper before cancelAll Runnable"))?
                    .cancel_all_for_package(user_id, &package);
                Ok(())
            }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// Binder and same-process Framework callers enter the same NMS method. Keep the original
    /// permission, FGS/UIJ, queued cancellation, Preferences mutation and archive order here;
    /// a missing later producer is reached only after its preceding side effects have run.
    fn delete_notification_channel_internal(&self, package: &str, channel_id: &str)
        -> Result<(), CallbackFailure> {
        let is_system_or_phone = |uid| {
            let app_id = native_framework::native_user_handle::get_app_id(uid);
            uid == 0 || app_id == 1000 || app_id == 1001
        };
        if !is_system_or_phone(native_framework::native_binder_process::calling_uid() as i32) {
            // checkCallerIsSameApp samples UID and calling-user inside its own argument list,
            // before deleteNotificationChannel captures the later callingUid local variable.
            let same_app_uid = native_framework::native_binder_process::calling_uid() as i32;
            let same_app_user = native_framework::native_user_handle::get_user_id(
                native_framework::native_binder_process::calling_uid() as i32);
            let packages = self.package_manager_internal.get().and_then(Option::as_ref)
                .ok_or_else(|| native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                        Some("NotificationManagerService.mPackageManagerInternal"))))?;
            if !packages.is_same_app(Some(package), same_app_uid, same_app_user)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
                return Err(native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                        Some(format!("Package {package} is not owned by uid {same_app_uid}")))));
            }
        }
        let calling_uid = native_framework::native_binder_process::calling_uid() as i32;
        let from_system_or_system_ui = if is_system_or_phone(
            native_framework::native_binder_process::calling_uid() as i32) { true } else {
            self.context.check_calling_permission("android.permission.STATUS_BAR_SERVICE")
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? == 0
        };
        let calling_user = native_framework::native_user_handle::get_user_id(calling_uid);
        if channel_id == "miscellaneous" {
            return Err(native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                    Some("Cannot delete default channel"))));
        }
        #[cfg(native_services_image)]
        let manager = &self.activity_manager_internal;
        #[cfg(not(native_services_image))]
        let manager = &self.activity_manager_local;
        let activity = manager.get().and_then(Option::as_ref)
            .ok_or_else(|| native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                    Some("NotificationManagerService.mAmi"))))?;
        if activity.has_foreground_service_notification(package, calling_user,
            Some(channel_id))? {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "NotificationService",
                &format!("Package u{calling_user}/{package} may not delete notification channel '{channel_id}' with fg service"));
            return Err(native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                    Some(format!("Not allowed to delete channel {channel_id} with a foreground service")))));
        }
        if let Some(jobs) = crate::native_job_store::JobSchedulerInternal::get() {
            if jobs.is_notification_channel_associated_with_any_user_initiated_jobs(
                Some(channel_id), calling_user, package) {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "NotificationService",
                    &format!("Package u{calling_user}/{package} may not delete notification channel '{channel_id}' with user-initiated job"));
                return Err(native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                        Some(format!("Not allowed to delete channel {channel_id} with a user-initiated job")))));
            }
        }
        self.cancel_all_for_deleted_channel(package, channel_id, calling_user)?;
        let preferences = self.preferences.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS PreferencesHelper before channel deletion"))?;
        let newly_deleted = preferences.delete_notification_channel(package, calling_uid,
            channel_id, calling_uid, from_system_or_system_ui, wall_time_millis,
            |channel| {
                use native_framework::native_metrics_logger_client::{LogMaker, LogValue, MetricsLogger};
                // The original package monitor still spans both logger calls. Release the
                // additional Rust value mutex before crossing either logger owner boundary.
                let metric_channel = lock(channel).clone();
                let mut log = LogMaker::new(856); // ACTION_NOTIFICATION_CHANNEL
                log.set_type(5) // TYPE_UPDATE in getChannelLog
                    .set_package_name(Some(package))
                    .add_tagged_data(857, metric_channel.id.map(LogValue::Text))
                    .add_tagged_data(858, Some(LogValue::Int32(metric_channel.importance)))
                    .set_type(2); // TYPE_CLOSE
                MetricsLogger::action(&mut log).map_err(|error| {
                    // Transfer the original null-message RuntimeException leaf and captured
                    // stack exactly once; boxing MetricsLogError would erase that readout.
                    unsafe { CallbackFailure::from_uncaught(
                        native_framework::native_metrics_logger_client::into_uncaught(error)) }
                })?;
                let logged_channel = lock(channel).clone();
                self.channel_logger.get().ok_or_else(|| Self::uninitialized_policy_owner(
                    "NMS NotificationChannelLogger before channel deletion"))?
                    .log_deleted(&logged_channel, calling_uid, package)
            },
            self)?;
        if newly_deleted {
            self.archive.get().ok_or_else(|| Self::uninitialized_policy_owner(
                "NMS Archive before channel deletion"))?
                .remove_channel_notifications(package, calling_user, channel_id);
            self.history_manager.get().ok_or_else(|| Self::uninitialized_policy_owner(
                "NMS NotificationHistoryManager before channel deletion"))?
                .delete_notification_channel(package, calling_uid, channel_id)?;
            // Preserve receiver selection before the Preferences lookup and its side effects.
            let listeners = self.listeners.get().ok_or_else(|| Self::uninitialized_policy_owner(
                "NMS NotificationListeners before channel deletion"))?;
            let channel = preferences.get_notification_channel(package, calling_uid,
                Some(channel_id), true).map_err(CallbackFailure::from_boxed)?;
            listeners.notify_notification_channel_changed(package, calling_user, channel, 3)?;
            self.handle_save_policy_file()?;
        }
        Ok(())
    }

    /// Original requestBindListener body on this same published NMS allocation.
    fn request_bind_listener(&self, component: Option<&Utf16ComponentName>) -> Result<(), CallbackFailure> {
        // Java evaluates component.getPackageName before entering the caller check,
        // including for a system caller. A null component never bypasses that NPE.
        let component = component.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package = component.package_utf16();
        let caller = native_framework::native_binder_process::calling_uid() as i32;
        let app_id = native_framework::native_user_handle::get_app_id(caller);
        if caller != 0 && app_id != 1000 && app_id != 1001 {
            let caller = native_framework::native_binder_process::calling_uid() as i32;
            let user = native_framework::native_user_handle::get_user_id(
                native_framework::native_binder_process::calling_uid() as i32);
            let packages = self.package_manager_internal.get().and_then(Option::as_ref)
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !packages.is_same_app_utf16(Some(package), caller, user)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
                let mut message = "Package ".to_utf16_vec();
                message.extend_from_slice(package);
                message.extend(format!(" is not owned by uid {caller}").encode_utf16());
                return Err(native_throwable_sdk::security_message(Some(&message)));
            }
        }
        let uid = native_framework::native_binder_process::calling_uid() as i32;
        let _identity = BinderCallingIdentity::clear();
        let assistants = self.assistants.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS NotificationAssistants"))?;
        let user = native_framework::native_user_handle::get_user_id(uid);
        if assistants.is_component_enabled_for_current_profiles(component) {
            assistants.set_component_state(component, user, true)
        } else {
            self.listeners.get().ok_or_else(||
                Self::uninitialized_policy_owner("NMS NotificationListeners"))?
                .set_component_state(component, user, true)
        }
        // _identity restores on every normal/CF path, after the selected owner call.
    }

    fn check_channel_creation_caller(&self, package: &str) -> Result<(), CallbackFailure> {
        let caller = native_framework::native_binder_process::calling_uid() as i32;
        let app_id = native_framework::native_user_handle::get_app_id(caller);
        if caller == 0 || app_id == 1000 || app_id == 1001 { return Ok(()); }
        let caller = native_framework::native_binder_process::calling_uid() as i32;
        let user = native_framework::native_user_handle::get_user_id(
            native_framework::native_binder_process::calling_uid() as i32);
        let packages = self.package_manager_internal.get().and_then(Option::as_ref)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !packages.is_same_app(Some(package), caller, user)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
            return Err(native_throwable_sdk::security_message(Some(
                &format!("Package {package} is not owned by uid {caller}").to_utf16_vec())));
        }
        Ok(())
    }

    fn channel_creation_from_system_or_system_ui(&self) -> Result<bool, CallbackFailure> {
        let caller = native_framework::native_binder_process::calling_uid() as i32;
        let app_id = native_framework::native_user_handle::get_app_id(caller);
        if caller == 0 || app_id == 1000 || app_id == 1001 { return Ok(true); }
        self.context.check_calling_permission("android.permission.STATUS_BAR_SERVICE")
            .map(|permission| permission == 0)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    /// Both Stub paths use NMS's retained Package Binder and ATMS LocalService before
    /// capturing the separate caller UID passed to PreferencesHelper. Only RemoteException
    /// from the IPackageManager call is caught; owner/runtime errors escape unchanged.
    fn create_notification_channels_internal(&self, package: &str,
        channels: &mut [native_framework::native_notification_channel::NotificationChannel])
        -> Result<(), CallbackFailure> {
        self.check_channel_creation_caller(package)?;
        let packages = self.package_client.get().and_then(Option::as_ref)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let user = native_framework::native_user_handle::get_user_id(
            native_framework::native_binder_process::calling_uid() as i32);
        let task = match packages.package_uid_zero_flags(package, user) {
            Ok(uid) => self.activity_task_manager_internal.get().and_then(Option::as_ref)
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .get_task_to_show_permission_dialog_on(package, uid)?,
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => -1,
            Err(error) => return Err(native_framework::native_binder_death::failure::status_to_callback_failure(error)),
        };
        let uid = native_framework::native_binder_process::calling_uid() as i32;
        let preferences = self.preferences.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let had_channel = preferences.has_channels(package, uid, true);
        let mut needs_policy_file_change = false;
        let has_requested_notification_permission = false;
        for channel in channels {
            let providers = self.condition_providers.get()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let has_dnd_access = providers.approvals().is_allowed(
                &package.to_utf16_vec(),
                native_framework::native_user_handle::get_user_id(uid));
            let calling_uid = native_framework::native_binder_process::calling_uid() as i32;
            let from_system = self.channel_creation_from_system_or_system_ui()?;
            // The original overwrites this value on every element; it is deliberately not OR.
            needs_policy_file_change = preferences.create_notification_channel(
                package, uid, channel, has_dnd_access, calling_uid, from_system, self)?;
            if needs_policy_file_change {
                let changed = preferences.created_channel(package, uid,
                    channel.id.as_ref().expect("Preferences validated channel ID"))?;
                self.listeners.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .notify_notification_channel_changed(package,
                        native_framework::native_user_handle::get_user_id(uid), changed, 1)?;
                let mut has_channel = had_channel || has_requested_notification_permission;
                if !has_channel { has_channel = preferences.has_channels(package, uid, true); }
                if !had_channel && has_channel && !has_requested_notification_permission && task != -1 {
                    // The current system-channel call precedes Activity launch. A real task
                    // must enter the original PermissionPolicy prompt path, never a fake
                    // success or a substituted INVALID_TASK_ID. That receiver remains P1.
                    return Err(Self::uninitialized_policy_owner(
                        "NMS ShowNotificationPermissionPromptRunnable original receiver is not paired"));
                }
            }
        }
        if needs_policy_file_change { self.handle_save_policy_file()?; }
        Ok(())
    }

    /// Original Java constructor: class-static allowlist Binder, one long-lived
    /// InstanceIdSequence with NMS's 13-bit maximum, then the same Notification static token.
    /// No random bytes are consumed until a first post actually needs an instance ID.
    pub fn construct(
        context: NativeApplicationContext,
        activity_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>,
        #[cfg(native_services_image)]
        launch_activities: crate::native_package_service::launcher_apps_consumer::NativeLauncherAppsPackageAdapter,
    ) -> Result<Arc<Self>, CallbackFailure> {
        const NOTIFICATION_INSTANCE_ID_MAX: i32 = 1 << 13;
        let _debug = *NMS_DEBUG;
        let token = allowlist_token()?;
        let notification_record_logger = NotificationRecordLoggerImpl::new();
        let _retained_notification_instance_ids = InstanceIdSequence::new(NOTIFICATION_INSTANCE_ID_MAX);
        let ranking_handler = Arc::new(RankingHandlerWorker::construct()?);
        let notification_lists = Arc::new(NotificationLists::new(ranking_handler.clone()));
        let service = Arc::new(Self {
            context,
            activity_thread,
            notification_lock: Arc::new(ReentrantMutex::new(())),
            user_profiles: Arc::new(UserProfiles::default()),
            _retained_notification_instance_ids,
            notification_record_logger,
            ranking_handler,
            notification_lists,
            #[cfg(native_services_image)]
            launch_activities,
            package_client: OnceLock::new(),
            package_manager: OnceLock::new(),
            package_manager_internal: OnceLock::new(),
            lights_manager: OnceLock::new(),
            notification_light: OnceLock::new(),
            attention_light: OnceLock::new(),
            lights: Mutex::new(Vec::new()),
            sound_notification_key: Mutex::new(None),
            vibrate_notification_key: Mutex::new(None),
            user_manager_internal: OnceLock::new(),
            activity_manager_internal: OnceLock::new(),
            #[cfg(not(native_services_image))]
            activity_manager_local: OnceLock::new(),
            companion_manager: Mutex::new(None),
            activity_task_manager_internal: OnceLock::new(),
            accessibility_manager: OnceLock::new(),
            am_service: OnceLock::new(),
            app_usage_stats: OnceLock::new(),
            device_policy_internal: OnceLock::new(),
            uri_grants: OnceLock::new(),
            uri_grants_internal: OnceLock::new(),
            app_ops: OnceLock::new(),
            alarm_manager: OnceLock::new(),
            activity_manager: OnceLock::new(),
            audio_manager: Mutex::new(None),
            audio_manager_internal: Mutex::new(None),
            window_manager_internal: Mutex::new(None),
            keyguard_manager: Mutex::new(None),
            pull_callback: Mutex::new(None),
            device_config_listener: Mutex::new(None),
            device_config_registration: Mutex::new(None),
            shortcut_helper: Mutex::new(None),
            device_idle_manager: OnceLock::new(),
            telecom_manager: OnceLock::new(),
            power_manager: OnceLock::new(),
            permission_manager: OnceLock::new(),
            toast_rate_limiter: OnceLock::new(),
            permission_helper: OnceLock::new(),
            permission_policy_internal: OnceLock::new(),
            usage_stats_manager_internal: OnceLock::new(),
            platform_compat: OnceLock::new(),
            post_tracker_factory: OnceLock::new(),
            status_bar_internal: OnceLock::new(),
            strong_auth_tracker: OnceLock::new(),
            strong_auth_monitor: ReentrantMutex::new(()),
            strong_auth_lockdown: Mutex::new(Vec::new()),
            role_observer: Mutex::new(None),
            extractor_names: OnceLock::new(),
            snooze: OnceLock::new(),
            worker: OnceLock::new(),
            listeners: OnceLock::new(),
            condition_providers: OnceLock::new(),
            zen_mode: OnceLock::new(),
            flag_resolver: OnceLock::new(),
            channel_logger: OnceLock::new(),
            preferences: OnceLock::new(),
            ranking_helper: OnceLock::new(),
            show_review_permissions_notification: AtomicBool::new(false),
            assistants: OnceLock::new(),
            usage_stats: OnceLock::new(),
            metrics_logger: OnceLock::new(),
            history_manager: OnceLock::new(),
            history_cleanup_job_deferred: AtomicBool::new(false),
            vibrator_helper: OnceLock::new(),
            stats_manager: OnceLock::new(),
            group_helper: OnceLock::new(),
            auto_group_at_count: AtomicI32::new(0),
            settings: OnceLock::new(),
            device_config: OnceLock::new(),
            user_manager: OnceLock::new(),
            policy_file: OnceLock::new(),
            settings_observer: OnceLock::new(),
            archive: OnceLock::new(),
            notification_pulse_enabled: AtomicBool::new(false),
            screen_on: AtomicBool::new(true),
            in_call_state_off_hook: AtomicBool::new(false),
            call_state: Arc::new(AtomicI32::new(0)),
            phone_state_listener: OnceLock::new(),
            in_call_notification_uri: OnceLock::new(),
            in_call_notification_audio_attributes: OnceLock::new(),
            in_call_notification_volume: OnceLock::new(),
            use_attention_light: AtomicBool::new(false),
            has_light: AtomicBool::new(false),
            disable_notification_effects: AtomicBool::new(false),
            is_television: AtomicBool::new(false),
            is_automotive: AtomicBool::new(false),
            notification_effects_enabled_for_automotive: AtomicBool::new(false),
            warn_remote_views_size_bytes: AtomicI32::new(0),
            strip_remote_views_size_bytes: AtomicI32::new(0),
            msg_packages_allowed_as_conversations: OnceLock::new(),
            default_search_selector_package: OnceLock::new(),
            system_exempt_from_dismissal: AtomicBool::new(false),
            system_ready: AtomicBool::new(false),
            max_package_enqueue_rate: Mutex::new(5.0),
            lockscreen_allow_secure_notifications: AtomicBool::new(true),
            interruption_filter: AtomicI32::new(0),
            listeners_disabling_effects: Mutex::new(Vec::new()),
            _retained_effects_suppressors: Mutex::new(Vec::new()),
            _retained_listener_hints: AtomicI32::new(0),
            intent_receiver: Mutex::new(None),
            package_receiver: Mutex::new(None),
            timeout_receiver: Mutex::new(None),
            restore_receiver: Mutex::new(None),
            locale_receiver: Mutex::new(None),
            review_receiver: Mutex::new(None),
            self_weak: OnceLock::new(),
            policy_save: OnceLock::new(),
            policy_save_callback: CallbackToken::new(),
            framework_local_registration: OnceLock::new(),
        });
        service.self_weak.set(Arc::downgrade(&service)).map_err(|_| {
            Self::uninitialized_policy_owner("NMS self reference already initialized")
        })?;
        native_framework::native_notification::set_process_allowlist_token(token);
        Ok(service)
    }

    /// SystemService.onStart evaluates every init argument from left to right, then enters the
    /// original init body. No Binder or LocalService is published from an incomplete init.
    pub fn on_start(self: &Arc<Self>, settings: NativeSettingsIntClient,
        device_config: SystemServerDeviceConfig,
        quota_boot_state: Arc<dyn crate::native_count_quota_tracker::QuotaBootState>)
        -> Result<(), CallbackFailure> {
        self.settings.set(settings).map_err(|_settings|
            Self::uninitialized_policy_owner("NMS Settings input already supplied"))?;
        self.device_config.set(device_config).map_err(|_config|
            Self::uninitialized_policy_owner("NMS DeviceConfig input already supplied"))?;

        let repost: Arc<dyn Repost<Mutex<NotificationRecord>>> =
            Arc::new(NmsSnoozeRepost(Arc::downgrade(self)));
        let snooze = SnoozeHelper::new(self.context.clone(), &self.activity_thread,
            self.user_profiles.clone(), repost)?;
        let system_dir = native_framework::native_environment_root::data_system_directory()
            .map_err(CallbackFailure::new)?;
        self.ranking_handler.start_thread_on_nms_on_start()?;
        let worker_owner: Arc<dyn WorkerActions> = self.clone();
        let worker = WorkerHandler::new_on_start(Arc::downgrade(&worker_owner))?;
        self.read_review_configuration_at_on_start()?;
        let ranking_owner: Arc<dyn crate::notification_manager_service::ranking_handler::RankingActions> = self.clone();
        self.ranking_handler.create_handler_at_init(Arc::downgrade(&ranking_owner))?;

        let package_client = NativePackageClient::connect().map_err(CallbackFailure::new)?;
        let package_manager = self.context.package_manager().map_err(CallbackFailure::new)?;
        let lights_manager = LightsService::get_local_service();
        let (listeners, assistants, conditions) =
            self.construct_managed_service_arguments()?;
        // The null ICompanionDeviceManager argument has no lookup or side effect.
        let usage_stats = NotificationUsageStats::new(self.context.clone())?;
        let policy_file = self.construct_policy_file_argument(&system_dir)?;
        let activity_manager = self.context.activity_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let group_helper = self.construct_group_helper_argument()?;
        let am_service = native_framework::native_activity_manager_framework_client::get_service()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let atm = crate::native_activity_task_manager::ActivityTaskManagerLocalServiceLease::get();
        let app_usage_stats = crate::native_usage_stats_internal_client::UsageStatsInternal::get();
        let device_policy = crate::native_device_policy_internal_client::DevicePolicyManagerInternal::get_service();
        let uri_grants = native_framework::native_uri_grants_manager::get_service()?;
        let uri_grants_internal =
            crate::native_uri_grants_internal_client::UriGrantsManagerInternal::get();
        let app_ops = self.context.appops_manager().map_err(CallbackFailure::new)?;
        let user_manager = self.context.user_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let history = self.construct_history_manager_argument(&worker)?;
        let stats = self.context.stats_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        self.stats_manager.set(stats).map_err(|_stats|
            Self::uninitialized_policy_owner("NMS StatsManager argument already assigned"))?;
        let telephony = self.context.telephony_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let ami = ActivityManagerInternal::get();
        let mut toast = crate::native_count_quota_tracker::MultiRateLimiterBuilder::new(
            self.context.clone(), self.activity_thread.clone(), quota_boot_state);
        toast.add_rate_limit(3, 20_000).map_err(|error| error.into_callback_failure())?;
        toast.add_rate_limit(5, 42_000).map_err(|error| error.into_callback_failure())?;
        toast.add_rate_limit(6, 68_000).map_err(|error| error.into_callback_failure())?;
        let toast_rate_limiter = toast.build();
        // This is the fifth onStart AppGlobals.getPackageManager() expression, specifically
        // the PermissionHelper constructor argument. It must not reuse the first init argument:
        // the intervening managed-service, quota and Context constructors have already run.
        let permission_package_manager = NativePackageClient::connect()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let permission_service =
            native_framework::native_permission_framework_client::PermissionManagerClient::activity_thread_service()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let permission_client = permission_service.map(
            native_framework::native_permission_framework_client::PermissionManagerClient::from_service);
        let permission_helper = crate::native_notification_permission_helper::PermissionHelper::new(
            self.context.clone(), permission_package_manager, permission_client);
        let usage_stats_internal = crate::native_usage_stats_internal_client::UsageStatsInternal::get();
        let telecom = self.context.telecom_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let channel_logger = NotificationChannelLoggerImpl::new();
        let resolver = native_framework::SystemUiFlagResolver::get()
            .map_err(CallbackFailure::new)?;
        let permission_manager = self.context.permission_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let power_manager = self.context.power_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let post_tracker_factory = NmsPostNotificationTrackerFactory;

        self.worker.set(worker).map_err(|_worker|
            Self::uninitialized_policy_owner("NMS WorkerHandler already assigned"))?;
        // Java first obtains this Context's Resources, then reads the initial Settings float.
        // The retained Context still owns Resources; no alternate/global resource owner exists.
        let _resources = self.context.context_resources().map_err(crate::notification_manager_service::notification_record::resource_failure)?;
        self.read_initial_max_enqueue_rate_at_init()?;
        let accessibility = self.context.accessibility_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        self.accessibility_manager.set(accessibility).map_err(|_manager|
            Self::uninitialized_policy_owner("NMS AccessibilityManager already assigned"))?;
        self.am_service.set(am_service).map_err(|_am|
            Self::uninitialized_policy_owner("NMS ActivityManager service already assigned"))?;
        self.register_trampoline_callback_at_init(atm)?;
        self.uri_grants.set(uri_grants).map_err(|_manager|
            Self::uninitialized_policy_owner("NMS UriGrantsManager already assigned"))?;
        self.uri_grants_internal.set(uri_grants_internal).map_err(|_manager|
            Self::uninitialized_policy_owner("NMS UriGrantsManagerInternal already assigned"))?;
        self.retain_package_managers_at_init(package_client, package_manager)?;
        self.capture_package_manager_internal_at_init()?;
        self.permission_manager.set(permission_manager).map_err(|_manager|
            Self::uninitialized_policy_owner("NMS PermissionManager already assigned"))?;
        self.permission_policy_internal.set(
            crate::native_permission_policy_internal_client::PermissionPolicyInternal::get())
            .map_err(|_manager| Self::uninitialized_policy_owner(
                "NMS PermissionPolicyInternal already assigned"))?;
        self.capture_user_manager_internal_at_init()?;
        self.usage_stats_manager_internal.set(usage_stats_internal).map_err(|_usage|
            Self::uninitialized_policy_owner("NMS UsageStatsManagerInternal already assigned"))?;
        self.app_ops.set(app_ops).map_err(|_ops|
            Self::uninitialized_policy_owner("NMS AppOpsManager already assigned"))?;
        self.app_usage_stats.set(app_usage_stats).map_err(|_usage|
            Self::uninitialized_policy_owner("NMS AppUsageStats already assigned"))?;
        let alarm = self.context.alarm_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        self.alarm_manager.set(alarm).map_err(|_alarm|
            Self::uninitialized_policy_owner("NMS AlarmManager already assigned"))?;
        // mCompanionManager is the literal null onStart argument and has no constructor work.
        self.activity_manager.set(activity_manager).map_err(|_activity|
            Self::uninitialized_policy_owner("NMS ActivityManager already assigned"))?;
        self.retain_activity_manager_internal_at_init(ami)?;
        let device_idle = self.context.device_idle_manager()?;
        self.device_idle_manager.set(device_idle).map_err(|_idle|
            Self::uninitialized_policy_owner("NMS DeviceIdleManager already assigned"))?;
        self.device_policy_internal.set(device_policy).map_err(|_policy|
            Self::uninitialized_policy_owner("NMS DevicePolicyManagerInternal already assigned"))?;
        self.retain_context_user_manager_at_init(user_manager)?;
        self.telecom_manager.set(telecom).map_err(|_telecom|
            Self::uninitialized_policy_owner("NMS TelecomManager already assigned"))?;
        self.power_manager.set(power_manager).map_err(|_power|
            Self::uninitialized_policy_owner("NMS PowerManager already assigned"))?;
        self.post_tracker_factory.set(post_tracker_factory).map_err(|_factory|
            Self::uninitialized_policy_owner("NMS PostNotificationTrackerFactory already assigned"))?;
        let platform_compat = native_framework::native_framework_service_manager::get_service(
            "platform_compat").map_err(CallbackFailure::new)?;
        self.platform_compat.set(platform_compat).map_err(|_compat|
            Self::uninitialized_policy_owner("NMS PlatformCompat already assigned"))?;
        self.construct_strong_auth_tracker_at_init()?;
        self.read_extractor_names_at_init()?;
        self.usage_stats.set(usage_stats).map_err(|_usage|
            Self::uninitialized_policy_owner("NMS NotificationUsageStats already assigned"))?;
        self.metrics_logger.set(native_framework::native_metrics_logger_client::MetricsLogger::new())
            .map_err(|_logger| Self::uninitialized_policy_owner(
                "NMS MetricsLogger already assigned"))?;
        // mRankingHandler was created from mRankingThread's Looper in the second init argument.
        self.condition_providers.set(conditions).map_err(|_providers|
            Self::uninitialized_policy_owner("NMS ConditionProviders already assigned"))?;
        self.construct_zen_at_init(resolver)?;
        self.permission_helper.set(permission_helper).map_err(|_helper|
            Self::uninitialized_policy_owner("NMS PermissionHelper already assigned"))?;
        self.channel_logger.set(channel_logger).map_err(|_logger|
            Self::uninitialized_policy_owner("NMS NotificationChannelLogger already assigned"))?;
        self.construct_preferences_at_init()?;
        self.construct_ranking_helper_at_init()?;
        self.snooze.set(snooze).map_err(|_snooze|
            Self::uninitialized_policy_owner("NMS SnoozeHelper already assigned"))?;
        self.group_helper.set(group_helper).map_err(|_group|
            Self::uninitialized_policy_owner("NMS GroupHelper already assigned"))?;
        let vibrator = VibratorHelper::new(&self.context)?;
        self.vibrator_helper.set(vibrator).map_err(|_vibrator|
            Self::uninitialized_policy_owner("NMS VibratorHelper already assigned"))?;
        self.history_manager.set(history).map_err(|_history|
            Self::uninitialized_policy_owner("NMS HistoryManager already assigned"))?;
        self.listeners.set(listeners).map_err(|_listeners|
            Self::uninitialized_policy_owner("NMS NotificationListeners already assigned"))?;
        self.assistants.set(assistants).map_err(|_assistants|
            Self::uninitialized_policy_owner("NMS NotificationAssistants already assigned"))?;
        // The original mAllowedManagedServicePackages callback is the same NMS instance's
        // canUseManagedServices method used by PolicySections. It has no separate state.
        self.policy_file.set(Mutex::new(policy_file)).map_err(|_file|
            Self::uninitialized_policy_owner("NMS AtomicFile already assigned"))?;
        self.load_policy_file().map_err(Self::uncaught_policy_failure)?;
        let status_bar = crate::native_statusbar::internal::get();
        self.status_bar_internal.set(status_bar).map_err(|_status|
            Self::uninitialized_policy_owner("NMS StatusBarManagerInternal already assigned"))?;
        if let Some(target) = self.status_bar_internal.get().and_then(Option::as_ref) {
            target.set_notification_delegate(Arc::new(NmsStatusBarDelegate(Arc::downgrade(self))));
        }
        self.retain_lights_manager_at_init(lights_manager)?;
        self.capture_lights_at_init()?;
        let in_call_sound = self.context.context_string_classified(
            ids::CONFIG_INCALLNOTIFICATIONSOUND).map_err(crate::notification_manager_service::notification_record::resource_failure)?;
        self.in_call_notification_uri.set(StringUri::parse(&format!("file://{in_call_sound}")))
            .map_err(|_uri| Self::uninitialized_policy_owner(
                "NMS in-call notification URI already assigned"))?;
        let in_call_audio = AudioAttributes::from_usage_content_flags(2, 4, 0).map_err(|error|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput, error)))?;
        self.in_call_notification_audio_attributes.set(in_call_audio).map_err(|_audio|
            Self::uninitialized_policy_owner("NMS in-call audio attributes already assigned"))?;
        let volume = self.context.context_float(ids::CONFIG_INCALLNOTIFICATIONVOLUME)
            .map_err(crate::notification_manager_service::notification_record::resource_failure)?;
        self.in_call_notification_volume.set(volume).map_err(|_volume|
            Self::uninitialized_policy_owner("NMS in-call volume already assigned"))?;
        self.use_attention_light.store(self.context.context_boolean_classified(
            ids::CONFIG_USEATTENTIONLIGHT).map_err(crate::notification_manager_service::notification_record::resource_failure)?, Ordering::Relaxed);
        self.has_light.store(self.context.context_boolean_classified(
            ids::CONFIG_INTRUSIVENOTIFICATIONLED).map_err(crate::notification_manager_service::notification_record::resource_failure)?,
            Ordering::Relaxed);
        if self.settings.get().ok_or_else(|| Self::uninitialized_policy_owner(
            "NMS Settings before DEVICE_PROVISIONED"))?.global("device_provisioned", 0)? == 0 {
            self.disable_notification_effects.store(true, Ordering::Relaxed);
        }
        self.initialize_zen_after_policy_at_init()?;
        self.user_profiles.update_cache(&self.context)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let package_manager = self.package_manager.get().and_then(Option::as_ref)
            .ok_or_else(|| native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                    Some("PackageManager"))))?;
        if package_manager.has_system_feature(Some("android.hardware.telephony"), 0)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
            // Select the receiver before constructing the anonymous legacy listener, as in
            // Java. Its Handler belongs to the current init Looper, not mHandler/ranking.
            let telephony = telephony.as_ref().ok_or_else(||
                native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                        Some("TelephonyManager"))))?;
            // This override accesses only mCallState and static logging. Its queued listener
            // retains the exact original field without a service -> listener -> service cycle.
            let call_state = Arc::clone(&self.call_state);
            let listener = native_framework::native_telephony_callback::PhoneStateListener::call_state(
                move |state, _incoming_number| {
                    if call_state.load(Ordering::Relaxed) == state { return Ok(()); }
                    if *NMS_DEBUG {
                        let state_name = match state {
                            0 => "CALL_STATE_IDLE".to_owned(),
                            1 => "CALL_STATE_RINGING".to_owned(),
                            2 => "CALL_STATE_OFFHOOK".to_owned(),
                            state => format!("CALL_STATE_UNKNOWN_{state}"),
                        };
                        native_framework::native_log_output::debug_record(native_framework::native_log_output::SYSTEM,
                            "NotificationService", &format!("Call state changed: {state_name}"));
                    }
                    call_state.store(state, Ordering::Relaxed);
                    Ok(())
                })?;
            telephony.listen_call_state(&listener)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            // Root the logical registration without an outer-service Arc cycle. Original
            // onDestroy does not unregister this listener; do not add an extra IPC there.
            self.phone_state_listener.set(listener).map_err(|_listener|
                Self::uninitialized_policy_owner("NMS PhoneStateListener already constructed"))?;
        }
        self.construct_settings_observer_at_init()?;
        self.construct_archive_at_init()?;
        let is_television = package_manager.has_system_feature(
            Some("android.software.leanback"), 0)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            || package_manager.has_system_feature(
                Some("android.hardware.type.television"), 0)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        self.is_television.store(is_television, Ordering::Relaxed);
        self.is_automotive.store(package_manager.has_system_feature(
            Some("android.hardware.type.automotive"), 0)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?,
            Ordering::Relaxed);
        self.notification_effects_enabled_for_automotive.store(
            self.context.context_boolean_classified(
                ids::CONFIG_ENABLESERVERNOTIFICATIONEFFECTSFORAUTOMOTIVE)
                .map_err(crate::notification_manager_service::notification_record::resource_failure)?, Ordering::Relaxed);
        let resources = self.context.context_resources().map_err(crate::notification_manager_service::notification_record::resource_failure)?;
        let resources = resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let priority_exempt = resources.string_array_classified(
            ids::CONFIG_PRIORITYONLYDNDEXEMPTPACKAGES).map_err(crate::notification_manager_service::notification_record::resource_failure)?;
        self.zen_mode.get().ok_or_else(|| Self::uninitialized_policy_owner(
            "NMS Zen before priority-only exempt packages"))?
            .set_priority_exempt_packages(priority_exempt);
        self.warn_remote_views_size_bytes.store(self.context.context_integer_classified(
            ids::CONFIG_NOTIFICATIONWARNREMOTEVIEWSIZEBYTES)
            .map_err(crate::notification_manager_service::notification_record::resource_failure)?, Ordering::Relaxed);
        self.strip_remote_views_size_bytes.store(self.context.context_integer_classified(
            ids::CONFIG_NOTIFICATIONSTRIPREMOTEVIEWSIZEBYTES)
            .map_err(crate::notification_manager_service::notification_record::resource_failure)?, Ordering::Relaxed);
        let packages = resources.string_array_classified(
            ids::CONFIG_NOTIFICATIONMSGPKGSALLOWEDASCONVOS).map_err(crate::notification_manager_service::notification_record::resource_failure)?;
        let mut conversation_packages = Vec::with_capacity(packages.len());
        for package in packages {
            let package = package.ok_or_else(||
                native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                        None::<&str>)))?;
            if conversation_packages.contains(&package) {
                return Err(native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                        Some(format!("duplicate element: {package}")))));
            }
            conversation_packages.push(package);
        }
        self.msg_packages_allowed_as_conversations.set(conversation_packages)
            .map_err(|_packages| Self::uninitialized_policy_owner(
                "NMS message conversation package set already assigned"))?;
        let selector_id = resources.named_identifier(
            "config_defaultSearchSelectorPackageName", "string", "android")
            .map_err(CallbackFailure::new)?;
        let selector = self.context.context_string_classified(selector_id)
            .map_err(crate::notification_manager_service::notification_record::resource_failure)?;
        self.default_search_selector_package.set(selector).map_err(|_selector|
            Self::uninitialized_policy_owner("NMS default search selector already assigned"))?;
        self.flag_resolver.set(resolver).map_err(|_resolver|
            Self::uninitialized_policy_owner("NMS SystemUI flag resolver already assigned"))?;
        // mStatsManager was assigned during onStart argument evaluation, not here.
        self.toast_rate_limiter.set(toast_rate_limiter).map_err(|_limiter|
            Self::uninitialized_policy_owner("NMS ToastRateLimiter already assigned"))?;
        self.register_nms_receivers()?;
        self.publish_after_init()
    }

    /// Explicitly defer only the independent periodic history-retention Job in core recovery.
    /// Normal construction defaults to the original schedule; Settings/DB state is untouched.
    pub fn defer_history_cleanup_job_for_core_diagnostic(&self) {
        self.history_cleanup_job_deferred.store(true, Ordering::Relaxed);
    }

    /// Original SystemService callback posts to the constructor's same WorkerHandler.
    /// The Runnable retains its enclosing NMS; history lookup occurs on dispatch, not here.
    pub fn on_user_unlocked(self: &Arc<Self>, user_id: i32) -> Result<(), CallbackFailure> {
        let owner = self.clone();
        self.worker.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS WorkerHandler before user unlock"))?
            .post_delayed_callback(0, Box::new(move || {
                const TRACE_TAG_SYSTEM_SERVER: u64 = 1 << 19;
                native_framework::native_trace_client::trace_begin(TRACE_TAG_SYSTEM_SERVER,
                    Some("notifHistoryUnlockUser"));
                let result = (|| {
                    owner.history_manager.get().ok_or_else(||
                        Self::uninitialized_policy_owner("NMS HistoryManager before user unlock"))?
                        .on_user_unlocked(user_id)
                })();
                native_framework::native_trace_client::trace_end(TRACE_TAG_SYSTEM_SERVER);
                result
            }))
    }

    /// Original startup stage order on the same retained NMS instance and Context.
    pub fn on_boot_phase(self: &Arc<Self>, phase: i32) -> Result<(), CallbackFailure> {
        match phase {
            500 => {
                self.system_ready.store(true, Ordering::Relaxed);
                *lock(&self.audio_manager) = Some(self.context.audio_manager());
                *lock(&self.audio_manager_internal) = native_framework::native_local_services::LocalService::get(
                    "android.media.AudioManagerInternal");
                *lock(&self.window_manager_internal) = native_framework::native_local_services::LocalService::get(
                    "com.android.server.wm.WindowManagerInternal");
                *lock(&self.keyguard_manager) = self.context.keyguard_manager().map_err(|error| match error {
                    native_framework::native_keyguard_manager_client::Error::Original(error) => error,
                    native_framework::native_keyguard_manager_client::Error::Binder(error) =>
                        native_framework::native_binder_death::failure::status_to_callback_failure(error),
                    other => CallbackFailure::new(other),
                })?;
                self.zen_mode.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS Zen"))?.on_system_ready()?;
                self.finish_system_services_ready()
            }
            600 => {
                if native_framework::native_log_output::is_loggable("NativeCalendarDiag", 3) {
                    let _ = native_framework::native_log_output::debug(
                        native_framework::native_log_output::SYSTEM, "NativeCalendarDiag",
                        "phase=nms.phase600.enter");
                }
                self.observe_settings_at_apps_can_start()?;
                self.listeners.get().ok_or_else(|| Self::uninitialized_policy_owner(
                    "NMS listeners before phase 600"))?.on_boot_phase_apps_can_start();
                self.assistants.get().ok_or_else(|| Self::uninitialized_policy_owner(
                    "NMS assistants before phase 600"))?.on_boot_phase_apps_can_start();
                if native_framework::native_log_output::is_loggable("NativeCalendarDiag", 3) {
                    let _ = native_framework::native_log_output::debug(
                        native_framework::native_log_output::SYSTEM, "NativeCalendarDiag",
                        "phase=nms.condition_boot.call");
                }
                let boot_result = self.condition_providers.get().ok_or_else(|| Self::uninitialized_policy_owner(
                    "NMS ConditionProviders before phase 600"))?
                    .on_system_providers_boot_complete();
                if native_framework::native_log_output::is_loggable("NativeCalendarDiag", 3) {
                    let _ = native_framework::native_log_output::debug(
                        native_framework::native_log_output::SYSTEM, "NativeCalendarDiag",
                        &format!("phase=nms.condition_boot.return result={}",
                            if boot_result.is_ok() { "ok" } else { "error" }));
                }
                boot_result.map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                self.history_manager.get().ok_or_else(|| Self::uninitialized_policy_owner(
                    "NMS HistoryManager before phase 600"))?
                    .on_boot_phase_apps_can_start(
                        self.history_cleanup_job_deferred.load(Ordering::Relaxed))?;
                self.register_device_config_change()?;
                self.migrate_default_nas()?;
                self.maybe_show_initial_review_notification()
            }
            550 => {
                let snooze = self.snooze.get().ok_or_else(|| Self::uninitialized_policy_owner(
                    "NMS SnoozeHelper before phase 550"))?;
                snooze.schedule_reposts_for_persisted_notifications(wall_time_millis(),
                    |key, time| snooze.schedule_repost_at_time(key, time))
            }
            520 => self.update_notification_permissions_at_boot(),
            _ => Ok(()),
        }
    }

    /// NMI's original channel query reads the one PreferencesHelper instance created by init.
    /// The LocalService is published only after this field and policy recovery are complete.
    pub fn has_notification_channel(
        &self,
        package: &str,
        uid: i32,
        channel: Option<&str>,
    ) -> Result<bool, CallbackFailure> {
        let preferences = self.preferences.get().ok_or_else(|| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotConnected,
                "NotificationManagerService PreferencesHelper is not initialized",
            ))
        })?;
        preferences
            .get_notification_channel(package, uid, channel, false)
            .map(|result| result.is_some())
            .map_err(CallbackFailure::from_boxed)
    }

    /// Synchronous published Binder entry for the reached ExtServices empty-signals adjustment.
    /// Parcelable UTF-16 has already been received before the original token/identity work.
    /// All record and Assistant state is read from this service's single retained instances.
    pub fn apply_enqueued_adjustment_from_assistant(
        &self,
        token: &SpIBinder,
        value: &NativeAdjustmentValue,
    ) -> Result<(), CallbackFailure> {
        let signal_keys = match value.signalKeys.as_ref() {
            Some(keys) if keys.is_empty() => Some(Vec::new()),
            _ => return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "nonempty or null Assistant Adjustment signals need original typed Bundle producer",
            ))),
        };
        let adjustment = Arc::new(AssistantAdjustment {
            _retained_package_name: value.packageName.clone(),
            key: value.keyUtf16.clone(),
            signal_keys,
            _retained_explanation: value.explanationUtf16.clone(),
            user_id: value.userId,
            _retained_issuer: value.issuer.clone(),
        });
        let assistants = self.assistants.get().ok_or_else(|| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotConnected,
                "NotificationAssistants not initialized before Binder publication",
            ))
        })?;
        crate::notification_manager_service::adjustment_ingress::apply_enqueued_adjustment_from_assistant(
            &self.notification_lock,
            assistants,
            self.notification_lists.as_ref(),
            token,
            adjustment,
        )
    }
}

impl NotificationManagerServiceProduction {
    fn enforce_system_or_system_ui(&self, operation: &str) -> Result<(), CallbackFailure> {
        let caller = native_framework::native_binder_process::calling_uid() as i32;
        let app_id = native_framework::native_user_handle::get_app_id(caller);
        if caller != 0 && app_id != 1000 && app_id != 1001 {
            self.context.enforce_calling_permission("android.permission.STATUS_BAR_SERVICE",
                Some(operation))
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        }
        Ok(())
    }

    fn notification_listeners(&self) -> Result<&Arc<NotificationListeners>, CallbackFailure> {
        self.listeners.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS NotificationListeners"))
    }
}

impl NotificationBinderActions for NotificationManagerServiceProduction {
    fn zen_mode_config(&self) -> Result<
        native_framework::native_notification_manager_client::ZenModeConfig, CallbackFailure> {
        self.enforce_system_or_system_ui("INotificationManager.getZenModeConfig")?;
        Ok(self.zen_mode.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS ZenModeHelper"))?
            .zen_mode_config())
    }

    fn register_listener(&self, listener: Option<SpIBinder>, component: Option<Utf16ComponentName>,
        user: i32) -> Result<(), CallbackFailure> {
        use native_framework::native_notification_listener_client::INotificationListener;
        use native_framework::native_binder_death::failure::status_to_callback_failure;
        self.enforce_system_or_system_ui("INotificationManager.registerListener")?;
        let listener = listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let listener = <dyn INotificationListener as binder::FromIBinder>::try_from(listener)
            .map_err(|error| status_to_callback_failure(binder::Status::from(error)))?;
        let component = component.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let uid = native_framework::native_binder_process::calling_uid() as i32;
        self.notification_listeners()?.register_system_service(listener, component, user, uid)
            .map_err(status_to_callback_failure)
    }

    fn unregister_listener(&self, listener: Option<&SpIBinder>, user: i32)
        -> Result<(), CallbackFailure> {
        let listener = listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.notification_listeners()?.unregister_service(listener, user);
        Ok(())
    }

    fn active_notifications(&self, listener: Option<&SpIBinder>, keys: Option<&[Option<Vec<u16>>]>,
        trim: i32) -> Result<Vec<Arc<native_framework::native_notification_manager_client::ActiveNotification>>,
            CallbackFailure> {
        let listener = listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.notification_listeners()?.active_notifications(&self.notification_lists, listener, keys, trim)
    }

    fn request_bind_listener(&self, component: Option<&Utf16ComponentName>)
        -> Result<(), CallbackFailure> {
        NotificationManagerServiceProduction::request_bind_listener(self, component)
    }

    fn enqueue_notification_with_tag(&self, package: &str, op_package: &str,
        tag: Option<&str>, id: i32, notification: &native_framework::native_notification::NotificationLease,
        user_id: i32, calling_uid: i32, calling_pid: i32) -> binder::Result<()> {
        let tag = tag.map(|value| value.to_utf16_vec());
        self.enqueue_notification_internal(package, op_package, calling_uid, calling_pid,
            tag.as_deref(), id, notification, user_id)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn cancel_notification_with_tag(&self, package: &str, op_package: &str,
        tag: Option<&str>, id: i32, user_id: i32, calling_uid: i32, calling_pid: i32)
        -> binder::Result<()> {
        let tag_units = tag.map(|tag| tag.to_utf16_vec());
        self.cancel_notification_internal(package, op_package, calling_uid, calling_pid,
            tag_units.as_deref(), id, user_id)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn delete_notification_channel(&self, package: &str, channel_id: &str)
        -> binder::Result<()> {
        self.delete_notification_channel_internal(package, channel_id)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn create_notification_channels(&self, package: &str,
        channels: &[NativeNotificationChannel]) -> binder::Result<()> {
        let mut values = Vec::with_capacity(channels.len());
        for channel in channels {
            let mut value = native_framework::native_notification_channel::NotificationChannel::from_wire(&channel.value)
                .map_err(|native_framework::native_notification_channel::ChannelValueError::Audio(error)| error)?;
            // Original NotificationChannel(Parcel) trims these fields, unlike its setters
            // and the same-process Stub path. Do not reconstruct constructor defaults.
            for text in [&mut value.id, &mut value.name, &mut value.description,
                &mut value.group, &mut value.parent_id, &mut value.conversation_id] {
                if let Some(text) = text.as_mut() { text.truncate(1000); }
            }
            if let Some(sound) = value.sound.as_ref() {
                value.sound = Some(StringUri::parse_utf16(sound.as_utf16().iter().copied().take(1000).collect()));
            }
            if let Some(vibration) = value.vibration.as_mut() { vibration.truncate(1000); }
            value.sound_restored = false;
            values.push(value);
        }
        self.create_notification_channels_internal(package, &mut values)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn notify_conditions(&self, package: Option<&str>, provider: Option<&SpIBinder>,
        conditions: Option<&[Option<NativeCondition>]>) -> binder::Result<()> {
        let providers = self.condition_providers.get().ok_or_else(||
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("NMS ConditionProviders")))?;
        let worker = self.worker.get().ok_or_else(||
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("NMS WorkerHandler")))?;
        let ingress = ConditionIngress::new(providers.clone(),
            self.package_manager_internal.get().cloned().flatten(), &worker.handler());
        ingress.notify_conditions(package, provider, conditions)
    }

    fn apply_enqueued_adjustment_from_assistant(&self, token: &SpIBinder,
        adjustment: &NativeAdjustmentValue) -> binder::Result<()> {
        NotificationManagerServiceProduction::apply_enqueued_adjustment_from_assistant(
            self, token, adjustment)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
}

impl native_framework::native_notification_manager_client::LocalNotificationService for NotificationManagerServiceProduction {
    fn enqueue(&self, package: &str, op_package: &str, tag: Option<&str>,
        id: i32, notification: &native_framework::native_notification::NotificationLease, user: i32)
        -> Result<(), CallbackFailure> {
        let tag = tag.map(|value| value.to_utf16_vec());
        self.enqueue_notification_internal(package, op_package,
            native_framework::native_binder_process::calling_uid() as i32, binder::ThreadState::get_calling_pid(),
            tag.as_deref(), id, notification, user)
    }

    fn cancel(&self, package: &str, op_package: &str, tag: Option<&str>, id: i32,
        user: i32) -> Result<(), CallbackFailure> {
        let tag_units = tag.map(|tag| tag.to_utf16_vec());
        self.cancel_notification_internal(package, op_package,
            native_framework::native_binder_process::calling_uid() as i32,
            binder::ThreadState::get_calling_pid(), tag_units.as_deref(), id, user)
    }

    fn create_channels(&self, package: &str,
        channels: &mut [native_framework::native_notification_channel::NotificationChannel])
        -> Result<(), CallbackFailure> {
        self.create_notification_channels_internal(package, channels)
    }

    fn delete_channel(&self, package: &str, channel: &str)
        -> Result<(), CallbackFailure> {
        self.delete_notification_channel_internal(package, channel)
    }
}

const NOTIFICATION_INTERNAL: &str = "com.android.server.notification.NotificationManagerInternal";

impl NotificationManagerServiceProduction {
    /// Looks up the original LocalService at its consumer's lifecycle boundary.
    pub(crate) fn local_service() -> Option<Arc<Self>> {
        native_framework::native_local_services::get_typed_service(NOTIFICATION_INTERNAL)
            .map(|owner| owner.downcast().expect("NotificationManagerInternal registration"))
    }

    pub(crate) fn remove_user_initiated_job_flag(&self, _package: &str, _id: i32, _user: i32)
        -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "NMS InternalService removeUserInitiatedJobFlag Worker operation")))
    }
}

impl WorkerActions for NotificationManagerServiceProduction {
    fn run_package_changed(&self, package: String, user: i32, uid: i32) -> Result<(), CallbackFailure> {
        let name = package.to_utf16_vec();
        let missing = native_throwable_sdk::null_pointer_failure;
        self.listeners.get().ok_or_else(missing)?.on_package_changed(&name, uid)?;
        self.assistants.get().ok_or_else(missing)?.on_package_changed(&name, uid)?;
        self.condition_providers.get().ok_or_else(missing)?.on_package_changed(&name, uid)?;
        let manager = self.package_client.get().and_then(Option::as_ref).ok_or_else(missing)?;
        if self.preferences.get().ok_or_else(missing)?.on_package_changed(&package, user, manager)? {
            self.ranking_handler.request_sort()?;
            self.handle_save_policy_file()?;
        }
        Ok(())
    }

    fn run_enqueue(&self, request: EnqueueNotification) -> Result<bool, CallbackFailure> {
        self.enqueue_record_on_worker(request)
    }

    fn run_post(&self, request: PostNotification) -> Result<bool, CallbackFailure> {
        self.post_record_on_worker(request)
    }

    fn run_ranking_update(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.notification_lock.lock();
        self.listeners.get().ok_or_else(|| Self::uninitialized_policy_owner(
            "NMS NotificationListeners before ranking update"))?.notify_ranking_update_locked()
    }

    fn run_cancel(&self, request: CancelNotification) -> Result<(), CallbackFailure> {
        const REASON_SNOOZED: i32 = 18;
        let _notification_lock = self.notification_lock.lock();
        // Java scans posted before enqueued under this same monitor. A found Record must run
        // flag checks and full removal/group/effects; it cannot be treated as absent merely
        // because the current PRE_BOOT input may never have posted successfully.
        if let Some(record) = self.notification_lists.find_notification_locked(&request.package,
            request.tag.as_deref(), request.id, request.user_id) {
            return self.cancel_found_record_locked(record, &request);
        }
        if request.reason != REASON_SNOOZED {
            let snooze = self.snooze.get().ok_or_else(|| Self::uninitialized_policy_owner(
                "NMS SnoozeHelper before CancelNotificationRunnable"))?;
            if snooze.cancel(request.user_id, &request.package, request.tag.as_deref(), request.id) {
                self.handle_save_policy_file()?;
            }
        }
        Ok(())
    }

}

impl crate::notification_manager_service::ranking_handler::RankingActions for NotificationManagerServiceProduction {
    fn handle_ranking_sort(&self) -> Result<(), CallbackFailure> {
        // Java returns before taking mNotificationLock only if RankingHelper has not been
        // assigned yet (for example, a sort requested during Preferences construction).
        let Some(ranking) = self.ranking_helper.get() else { return Ok(()); };
        let _notification_lock = self.notification_lock.lock();
        let count = self.notification_lists.posted_len_locked();
        let mut previous = std::collections::HashMap::with_capacity(count);
        for position in 0..count {
            let record = self.notification_lists.posted_at_locked(position)
                .expect("posted Record under mNotificationLock");
            let (key, data) = ExtractorData::capture(&lock(&record), position)?;
            previous.insert(key, data);
            ranking.extract_signals(&record)?;
        }
        self.notification_lists.with_posted_records_locked(|records| ranking.sort(records))?;
        for position in 0..count {
            let record = self.notification_lists.posted_at_locked(position)
                .expect("sorted Record under mNotificationLock");
            let current = lock(&record);
            let Some(before) = previous.get(lock(&current.sbn).key()) else { continue; };
            if before.ranking_changed(&current, position) {
                self.worker.get().ok_or_else(|| Self::uninitialized_policy_owner(
                    "NMS WorkerHandler before ranking update"))?.schedule_ranking_update()?;
            }
            if !current._retained_pending_log_update {
                continue;
            }
            let changed = before.logging_changed(&current, position)?;
            let source = current.sbn.clone();
            drop(current);
            if changed {
                let group_key = lock(&source).group_key().to_vec();
                let group_id = self.notification_lists.group_summary_locked(&group_key).and_then(|summary| {
                    let summary_source = lock(&summary).sbn.clone();
                    let id = lock(&summary_source).instance_id();
                    id
                });
                self.notification_record_logger.log_notification_adjusted(&record, position as i32, group_id)?;
            }
            lock(&record)._retained_pending_log_update = false;
        }
        Ok(())
    }
}

impl ChannelMutationEffects for NotificationManagerServiceProduction {

    fn request_sort(&self) -> Result<(), CallbackFailure> {
        self.ranking_handler.request_sort()
    }

    fn current_user_id(&self) -> Result<i32, CallbackFailure> {
        // PreferencesHelper's original ordinary statements are *not* a finally block: an
        // exception from ActivityManager.getCurrentUser escapes before restoreCallingIdentity.
        let identity = native_framework::native_binder_process::clear_calling_identity();
        let user = native_framework::native_activity_manager_framework_client::current_user_id()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        native_framework::native_binder_process::restore_calling_identity(identity);
        Ok(user)
    }

    fn has_notification_permission(&self, uid: i32) -> Result<bool, CallbackFailure> {
        self.permission_helper.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .has_permission(uid)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    fn update_zen_policy(&self, bypassing: bool, calling_uid: i32,
        from_system_or_system_ui: bool) -> Result<(), CallbackFailure> {
        let zen = self.zen_mode.get().ok_or_else(|| Self::uninitialized_policy_owner(
            "NMS ZenModeHelper before PreferencesHelper DND update"))?;
        let mut policy = zen.notification_policy();
        policy.state = if bypassing { 1 } else { 0 };
        zen.set_notification_policy(&policy, calling_uid, from_system_or_system_ui)
    }
}

impl ChannelCreationEffects for NotificationManagerServiceProduction {
    fn log_channel_created(&self,
        channel: &native_framework::native_notification_channel::NotificationChannel,
        uid: i32, package: &str) -> Result<(), CallbackFailure> {
        use native_framework::native_metrics_logger_client::{LogMaker, LogValue, MetricsLogger};
        let mut log = LogMaker::new(856); // ACTION_NOTIFICATION_CHANNEL
        log.set_type(5).set_package_name(Some(package))
            .add_tagged_data(857, channel.id.clone().map(LogValue::Text))
            .add_tagged_data(858, Some(LogValue::Int32(channel.importance))).set_type(1); // TYPE_OPEN
        MetricsLogger::action(&mut log).map_err(|error| unsafe {
            CallbackFailure::from_uncaught(native_framework::native_metrics_logger_client::into_uncaught(error))
        })?;
        self.channel_logger.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .log_created(channel, uid, package)
    }

    fn log_channel_modified(&self,
        channel: &native_framework::native_notification_channel::NotificationChannel,
        uid: i32, package: &str, previous_logging_importance: i32) -> Result<(), CallbackFailure> {
        self.channel_logger.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .log_modified(channel, uid, package, previous_logging_importance, false)
    }
}

impl SettingsObserverEffects for NotificationManagerServiceProduction {
    fn apply_pulse_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        if self.notification_pulse_enabled.swap(enabled, Ordering::Relaxed) == enabled {
            return Ok(());
        }
        let _notification_lock = self.notification_lock.lock();
        self.update_lights_locked()
    }

    fn current_max_enqueue_rate(&self) -> f32 {
        *self.max_package_enqueue_rate.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_max_enqueue_rate(&self, value: f32) {
        *self.max_package_enqueue_rate.lock().unwrap_or_else(|e| e.into_inner()) = value;
    }

    fn update_badging(&self) -> Result<(), CallbackFailure> {
        self.preferences.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Preferences before badging update"))?
            .update_badging_enabled(self)
    }

    fn update_bubbles(&self) -> Result<(), CallbackFailure> {
        self.preferences.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Preferences before bubbles update"))?
            .update_bubbles_enabled(self)
    }

    fn current_profile_ids(&self) -> Vec<i32> {
        self.user_profiles.current_profile_ids()
    }

    fn history_enabled(&self, user_id: i32, enabled: bool) -> Result<(), CallbackFailure> {
        self.archive.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Archive before history update"))?
            .update_history_enabled(user_id, enabled);
        Ok(())
    }

    fn update_media(&self) -> Result<(), CallbackFailure> {
        self.preferences.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Preferences before media update"))?
            .update_media_notification_filtering_enabled(self)
    }

    fn update_lockscreen_private(&self) -> Result<(), CallbackFailure> {
        self.preferences.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Preferences before lockscreen-private update"))?
            .update_lockscreen_private_notifications(self)
    }

    fn update_lockscreen_show(&self) -> Result<(), CallbackFailure> {
        self.preferences.get().ok_or_else(||
            Self::uninitialized_policy_owner("NMS Preferences before lockscreen-show update"))?
            .update_lockscreen_show_notifications(self)
    }
}

impl crate::notification_manager_service::policy_xml::PolicySections for NotificationManagerServiceProduction {
    fn load_default_approved_services(&self) -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        use crate::notification_manager_service::policy_xml::PolicyReadFailure;
        self.listeners.get().ok_or_else(|| PolicyReadFailure::Owner(
            Self::uninitialized_policy_owner("NMS NotificationListeners")))?
            .load_defaults_from_config()
            .map_err(|error| PolicyReadFailure::Owner(CallbackFailure::new(error)))?;
        self.condition_providers.get().ok_or_else(|| PolicyReadFailure::Owner(
            Self::uninitialized_policy_owner("NMS ConditionProviders")))?
            .load_defaults_from_config().map_err(PolicyReadFailure::Owner)?;
        self.assistants.get().ok_or_else(|| PolicyReadFailure::Owner(
            Self::uninitialized_policy_owner("NMS NotificationAssistants")))?
            .load_defaults_from_config(true)
            .map_err(|error| PolicyReadFailure::Owner(CallbackFailure::new(error)))
    }

    fn allow_default_approved_services(&self) -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        let listeners = self.listeners.get().ok_or_else(||
            crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                Self::uninitialized_policy_owner("NMS NotificationListeners")))?;
        for listener in listeners.approvals().default_components() {
            self.allow_notification_listener(0, &listener)?;
        }
        let providers = self.condition_providers.get().ok_or_else(||
            crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
                Self::uninitialized_policy_owner("NMS ConditionProviders")))?;
        for package in providers.approvals().default_packages() {
            self.allow_dnd_package(0, &package)?;
        }
        self.set_default_assistant_for_user(0)
    }

    fn query_user_info(&self, user_id: i32)
        -> Result<Option<(bool, bool)>, crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        self.policy_user_profile_kinds(user_id)
    }

    fn read_zen(&self, root: &native_framework::native_xml::Element, parser: &mut native_framework::native_xml::ResolvedReader)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        self.zen_mode.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
            Self::uninitialized_policy_owner("NMS active ZenModeHelper")))?
            .read_policy_xml(root, parser).map_err(Into::into)
    }

    fn read_ranking(&self, root: &native_framework::native_xml::Element, parser: &mut native_framework::native_xml::ResolvedReader)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        self.preferences.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
            Self::uninitialized_policy_owner("NMS PreferencesHelper")))?
            .read_policy_xml(root, parser).map_err(Into::into)
    }

    fn read_listeners(&self, root: &native_framework::native_xml::Element, parser: &mut native_framework::native_xml::ResolvedReader)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        self.listeners.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
            Self::uninitialized_policy_owner("NMS NotificationListeners")))?
            .read_policy_xml(root, parser, None, Some(&|package, user, permission|
                self.can_use_managed_services(package, user, permission)))
            .map_err(Into::into)
    }

    fn read_assistants(&self, root: &native_framework::native_xml::Element, parser: &mut native_framework::native_xml::ResolvedReader)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        self.assistants.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
            Self::uninitialized_policy_owner("NMS NotificationAssistants")))?
            .read_policy_xml(root, parser, None, Some(&|package, user, permission|
                self.can_use_managed_services(package, user, permission)))
            .map_err(Into::into)
    }

    fn read_condition_providers(&self, root: &native_framework::native_xml::Element,
        parser: &mut native_framework::native_xml::ResolvedReader)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        self.condition_providers.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
            Self::uninitialized_policy_owner("NMS ConditionProviders")))?
            .read_policy_xml(root, parser, None, Some(&|package, user, permission|
                self.can_use_managed_services(package, user, permission)))
            .map_err(Into::into)
    }

    fn read_snoozed(&self, root: &native_framework::native_xml::Element, parser: &mut native_framework::native_xml::ResolvedReader)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        self.snooze.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
            Self::uninitialized_policy_owner("NMS SnoozeHelper")))?
            .read_policy_xml(root, parser, wall_time_millis()).map_err(Into::into)
    }

    fn set_allow_secure_lockscreen(&self, allow: bool) {
        self.lockscreen_allow_secure_notifications.store(allow, Ordering::Relaxed);
    }

    fn migrate_listeners(&self) -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        let settings = self.settings.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
            Self::uninitialized_policy_owner("NMS Settings view")))?;
        self.listeners.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
            Self::uninitialized_policy_owner("NMS NotificationListeners")))?
            .migrate_to_xml(settings).map_err(crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner)
    }

    fn migrate_assistants(&self) -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        let settings = self.settings.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
            Self::uninitialized_policy_owner("NMS Settings view")))?;
        self.assistants.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
            Self::uninitialized_policy_owner("NMS NotificationAssistants")))?
            .migrate_to_xml(settings).map_err(crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner)
    }

    fn migrate_condition_providers(&self) -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        let settings = self.settings.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
            Self::uninitialized_policy_owner("NMS Settings view")))?;
        self.condition_providers.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
            Self::uninitialized_policy_owner("NMS ConditionProviders")))?
            .migrate_to_xml(settings).map_err(crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner)
    }

    fn schedule_save_policy(&self) -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        self.handle_save_policy_file()
            .map_err(crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner)
    }

    fn reset_default_assistants_if_necessary(&self)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyReadFailure> {
        self.assistants.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(
            Self::uninitialized_policy_owner("NMS NotificationAssistants")))?
            .reset_default_assistants_if_necessary()
            .map_err(crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner)
    }

    fn write_zen(&self, out: &mut native_framework::native_xml::serializer::ResolvedSerializer<'_>)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyWriteFailure> {
        self.zen_mode.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyWriteFailure::Owner(
            Self::uninitialized_policy_owner("NMS active ZenModeHelper")))?
            .write_policy_xml(out).map_err(crate::notification_manager_service::policy_xml::PolicyWriteFailure::ZenConfig)
    }

    fn write_ranking(&self, out: &mut native_framework::native_xml::serializer::ResolvedSerializer<'_>)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyWriteFailure> {
        self.preferences.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyWriteFailure::Owner(
            Self::uninitialized_policy_owner("NMS PreferencesHelper")))?
            .write_policy_xml(out).map_err(Into::into)
    }

    fn write_listeners(&self, out: &mut native_framework::native_xml::serializer::ResolvedSerializer<'_>)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyWriteFailure> {
        let settings = self.settings.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyWriteFailure::Owner(
            Self::uninitialized_policy_owner("NMS Settings view")))?;
        self.listeners.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyWriteFailure::Owner(
            Self::uninitialized_policy_owner("NMS NotificationListeners")))?
            .write_policy_xml(out, settings).map_err(Into::into)
    }

    fn write_assistants(&self, out: &mut native_framework::native_xml::serializer::ResolvedSerializer<'_>)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyWriteFailure> {
        let settings = self.settings.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyWriteFailure::Owner(
            Self::uninitialized_policy_owner("NMS Settings view")))?;
        self.assistants.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyWriteFailure::Owner(
            Self::uninitialized_policy_owner("NMS NotificationAssistants")))?
            .write_policy_xml(out, settings).map_err(Into::into)
    }

    fn write_snoozed(&self, out: &mut native_framework::native_xml::serializer::ResolvedSerializer<'_>)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyWriteFailure> {
        self.snooze.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyWriteFailure::Owner(
            Self::uninitialized_policy_owner("NMS SnoozeHelper")))?
            .write_policy_xml(out, wall_time_millis)
            .map_err(crate::notification_manager_service::policy_xml::PolicyWriteFailure::Snooze)
    }

    fn write_condition_providers(&self, out: &mut native_framework::native_xml::serializer::ResolvedSerializer<'_>)
        -> Result<(), crate::notification_manager_service::policy_xml::PolicyWriteFailure> {
        self.condition_providers.get().ok_or_else(|| crate::notification_manager_service::policy_xml::PolicyWriteFailure::Owner(
            Self::uninitialized_policy_owner("NMS ConditionProviders")))?
            .write_policy_xml(out).map_err(Into::into)
    }

    fn allow_secure_lockscreen(&self) -> bool {
        self.lockscreen_allow_secure_notifications.load(Ordering::Relaxed)
    }
}

pub(in crate::notification_manager_service) fn wall_time_millis() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_millis() as i64,
        Err(before) => -(before.duration().as_millis() as i64),
    }
}

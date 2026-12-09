// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/NotificationHistoryManager.java
// Copyright (C) 2019 The Android Open Source Project

//! NotificationHistoryManager's constructor and phase-600 observation path.
//!
//! The Context, cached UserManager, Settings holder, JobScheduler and ContentService remain
//! with their original owners. This module owns only the manager's per-user state and its one
//! Handler-backed SettingsObserver. NotificationHistoryDatabase and the JobService execution
//! endpoint are separate, still-required owners; neither is replaced with an empty database.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentError, ContentObserverChange,
    ContentObserverTransport, ContentUri, NativeContentObserverTransport,
};
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextUserManager};
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_framework::native_job_info::JobInfoBuilder;
use parking_lot::ReentrantMutex;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

const TAG: &str = "NotificationHistory";
const JOB_TAG: &str = "NotificationHistoryJob";
const HISTORY_URI: &str = "content://settings/secure/notification_history_enabled";
const HISTORY_SETTING: &str = "notification_history_enabled";
const USER_ALL: i32 = -1;
const FLAG_PROFILE: i32 = 0x0000_1000;
const BASE_JOB_ID: i32 = 237_039_804;
const JOB_RUN_INTERVAL_MS: i64 = 20 * 60 * 1000;
const JOB_SERVICE: &str = "com.android.server.notification.NotificationHistoryJobService";

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn missing(name: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, name))
}

fn null_user_manager() -> CallbackFailure {
    CallbackFailure::new(binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER,
        Some("NotificationHistoryManager.mUserManager"),
    ))
}

fn log_history_disabled(user: i32) {
    if *crate::notification_manager_service::service::NMS_DEBUG {
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, TAG,
            &format!("History disabled for user {user}"));
    }
}

#[derive(Default)]
struct UserState {
    // Only the original state touched by observe/update is represented here. A true setting
    // must go through NotificationHistoryDatabaseFactory before a database is stored.
    history_enabled: BTreeMap<i32, bool>,
    // Original mUserUnlockedStates: write true before even the disabled/gone lookup.
    unlocked: BTreeMap<i32, bool>,
    pending_history_disables: BTreeMap<i32, bool>,
    // mUserState is initialized empty and receives actual null entries when history is
    // disabled. No database is inserted until its original factory/init succeeds.
    databases: BTreeMap<i32, Option<Arc<dyn std::any::Any + Send + Sync>>>,
}

struct ManagerCore {
    context: NativeApplicationContext,
    user_manager: Option<NativeContextUserManager>,
    settings: NativeSettingsIntClient,
    uri: ContentUri,
    // Java's mLock is reentrant: observe holds it around getUsers/update and update calls
    // onHistoryEnabledChanged, which synchronizes the same mLock again.
    monitor: ReentrantMutex<()>,
    state: Mutex<UserState>,
}

impl ManagerCore {
    fn user_manager(&self) -> Result<&NativeContextUserManager, CallbackFailure> {
        self.user_manager.as_ref().ok_or_else(null_user_manager)
    }

    fn update(&self, uri: Option<&ContentUri>, user_id: i32) -> Result<(), CallbackFailure> {
        // SettingsObserver.update evaluates getContentResolver before checking the URI.
        let _resolver = self.context.content_resolver().map_err(|message| {
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
        })?;
        if uri.is_some() && uri != Some(&self.uri) {
            return Ok(());
        }
        let enabled = self.settings.secure_for_user(HISTORY_SETTING, 0, user_id)? != 0;
        let profiles = self.user_manager()?.profile_ids(user_id, true)
            .map_err(CallbackFailure::new)?;
        for profile_id in profiles {
            self.on_history_enabled_changed(profile_id, enabled)?;
        }
        Ok(())
    }

    fn on_history_enabled_changed(&self, user_id: i32, enabled: bool)
        -> Result<(), CallbackFailure> {
        let _guard = self.monitor.lock();
        let mut state = lock(&self.state);
        if enabled {
            state.history_enabled.insert(user_id, true);
            // The original immediately constructs NotificationHistoryDatabaseFactory's
            // database (and its CE directory/IoThread state) even when the user is locked.
            // No Native owner for that database is connected. Stop at this exact reached edge;
            // claiming an empty/disabled database would corrupt later history state.
            return Err(missing("NotificationHistoryDatabaseFactory.create/init"));
        }
        if state.history_enabled.get(&user_id).copied().unwrap_or(false) {
            // A previously enabled user takes the database disable path while the enabled
            // flag is still true. Do not rewrite that flag or manufacture a pending disable
            // before the missing original database operation has run.
            return Err(missing("NotificationHistoryDatabase.disableHistory"));
        }
        // getUserHistoryAndInitializeIfNeededLocked sees false, clears mUserState and returns
        // null. onHistoryEnabledChanged then records a pending disable, including first boot.
        drop(state);
        log_history_disabled(user_id);
        let mut state = lock(&self.state);
        state.databases.insert(user_id, None);
        state.pending_history_disables.insert(user_id, true);
        Ok(())
    }

    fn observe_users(&self) -> Result<(), CallbackFailure> {
        let _guard = self.monitor.lock();
        // getUsers is inside mLock; preserve the returned order rather than sorting by ID.
        for user in self.user_manager()?.users().map_err(CallbackFailure::new)? {
            if user.flags & FLAG_PROFILE == 0 {
                self.update(None, user.id)?;
            }
        }
        Ok(())
    }

    fn on_change(&self, change: ContentObserverChange) -> Result<(), CallbackFailure> {
        // ContentObserver's default Uri[] dispatch invokes the Uri/user overload once per
        // supplied URI on the constructor's Handler. No independent observer thread exists.
        for uri in &change.uris {
            self.update(Some(uri), change.user_id)?;
        }
        Ok(())
    }
}

/// One original NotificationHistoryManager instance, retained by NMS's mHistoryManager field.
pub(in crate::notification_manager_service) struct NotificationHistoryManager {
    core: Arc<ManagerCore>,
    handler: Handler,
    // ContentObserver.mTransport is allocated on first registration and set to null by
    // releaseContentObserver before unregister IPC. A failed/uncertain register keeps it.
    transport: Mutex<Option<Arc<dyn ContentObserverTransport>>>,
}

impl NotificationHistoryManager {
    /// Original onUserUnlocked on NMS's Handler, retaining the manager's recursive mLock
    /// through lookup and its normal-only pending-removal/disable suffix.
    pub(in crate::notification_manager_service) fn on_user_unlocked(&self, user_id: i32) -> Result<(), CallbackFailure> {
        let _guard = self.core.monitor.lock();
        lock(&self.core.state).unlocked.insert(user_id, true);
        if !lock(&self.core.state).history_enabled.get(&user_id).copied().unwrap_or(false) {
            log_history_disabled(user_id);
            lock(&self.core.state).databases.insert(user_id, None);
            native_framework::native_log_output::info(
                native_framework::native_log_output::SYSTEM, TAG,
                &format!("Attempted to unlock gone/disabled user {user_id}"));
            return Ok(());
        }
        // The enabled path still requires its real database factory/init, followed by
        // pending package removals and only then a pending disable. Preserve the unlocked
        // prefix on that failure, without fabricating a database or clearing pending work.
        Err(missing("NotificationHistoryDatabaseFactory.create/init"))
    }

    /// Construct in NMS.init's original argument position. Only the Context cached
    /// UserManager is fetched; no setting is read, job is scheduled, or observer registered.
    pub(in crate::notification_manager_service) fn new(context: NativeApplicationContext, handler: &Handler,
        settings: NativeSettingsIntClient) -> Result<Arc<Self>, CallbackFailure> {
        let user_manager = context.user_manager().map_err(CallbackFailure::new)?;
        let handler = handler.clone();
        let uri = ContentUri::parse(HISTORY_URI).map_err(CallbackFailure::new)?;
        let core = Arc::new(ManagerCore { context, user_manager, settings, uri,
            monitor: ReentrantMutex::new(()), state: Mutex::new(UserState::default()) });
        // Original ContentObserver(Handler) stores the Handler now; getContentObserver creates
        // its Binder transport only when observe later registers it.
        Ok(Arc::new(Self { core, handler, transport: Mutex::new(None) }))
    }

    /// Normal onBootPhaseAppsCanStart logs/catches scheduleJob failure, then observes.
    /// Core recovery explicitly defers the independent retention Job, not history/DB state;
    /// observe still runs and its own exception is never swallowed by the schedule catch.
    pub(in crate::notification_manager_service) fn on_boot_phase_apps_can_start(&self, defer_cleanup_job: bool)
        -> Result<(), CallbackFailure> {
        if defer_cleanup_job {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM, TAG,
                "Core recovery diagnostic: deferring android/com.android.server.notification.NotificationHistoryJobService periodic retention cleanup; not scheduled or completed");
        } else if let Err(error) = self.schedule_cleanup_job() {
            log_caught_job_failure(error)?;
        }
        self.observe()
    }

    /// Original synchronous addNotification: clean identity and the manager's mLock follow
    /// complete argument construction. A disabled user still writes mUserState[user]=null.
    pub(in crate::notification_manager_service) fn add_notification(&self, notification: native_framework::native_notification_history::HistoricalNotification)
        -> Result<(), CallbackFailure> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _guard = self.core.monitor.lock();
        let user = notification.user_id();
        let state = lock(&self.core.state);
        if !state.history_enabled.get(&user).copied().unwrap_or(false) {
            drop(state);
            log_history_disabled(user);
            lock(&self.core.state).databases.insert(user, None);
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                &format!("Attempted to add notif for locked/gone/disabled user {user}"));
            return Ok(());
        }
        // Present databases are not fabricated by this constructor or the failed enable path.
        Err(missing("NotificationHistoryDatabaseFactory.create/init/addNotification"))
    }

    /// The original deletion queries this manager's retained enabled state under mLock.
    /// Before phase 600, the real SparseBooleanArray has no entries and history is disabled;
    /// it must not be replaced with a Settings query or an unconditional missing-DB failure.
    pub(in crate::notification_manager_service) fn delete_notification_channel(&self, _package: &str, uid: i32,
        _channel_id: &str) -> Result<(), CallbackFailure> {
        let _guard = self.core.monitor.lock();
        let user_id = native_framework::native_user_handle::get_user_id(uid);
        let enabled = lock(&self.core.state).history_enabled.get(&user_id)
            .copied().unwrap_or(false);
        if enabled {
            // No DB has been successfully retained: the existing enable path stops at this
            // same factory call. Never present that failed/pending construction as an empty DB.
            return Err(missing("NotificationHistoryDatabaseFactory.create/init"));
        }
        log_history_disabled(user_id);
        lock(&self.core.state).databases.insert(user_id, None);
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
            &format!("Attempted to remove channel for locked/gone/disabled user {user_id}"));
        Ok(())
    }

    fn observe(&self) -> Result<(), CallbackFailure> {
        let resolver = self.core.context.content_resolver().map_err(|message| {
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
        })?;
        let service = native_framework::native_content_adapter::framework_content_service()
            .map_err(CallbackFailure::new)?;
        let target_sdk = self.core.context.application_target_sdk().map_err(|message| {
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
        })?;
        let transport = {
            let mut slot = lock(&self.transport);
            if slot.is_none() {
                let callback_owner = self.core.clone();
                let created: Arc<dyn ContentObserverTransport> =
                    NativeContentObserverTransport::new_fallible_handler(
                        allocate_content_observer_id(), HandlerExecutor::new(&self.handler),
                        Arc::new(move |change| callback_owner.on_change(change)),
                    ).map_err(CallbackFailure::new)?;
                *slot = Some(created);
            }
            slot.as_ref().expect("created History observer transport").clone()
        };
        // A registration failure may still have committed remotely. Retain the same observer
        // through that uncertainty; never synthesize unregister/rollback.
        resolver.register_retained_content_observer(&service, &self.core.uri, false,
            transport, USER_ALL, target_sdk)
            .map_err(ContentError::into_callback_failure)?;
        self.core.observe_users()
    }

    /// Original test/lifecycle release; NMS does not implicitly call this at phase end.
    #[allow(dead_code)] // Original explicit onDestroy; NMS does not auto-unregister at phase end.
    pub(in crate::notification_manager_service) fn on_destroy(&self) -> Result<(), CallbackFailure> {
        let _resolver = self.core.context.content_resolver().map_err(|message| {
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
        })?;
        let transport = lock(&self.transport).take();
        let Some(transport) = transport else { return Ok(()); };
        // releaseContentObserver first clears mTransport/its callback, even if the following
        // ContentService lookup or unregister fails. This is not an auto-Drop action.
        let Some(content_observer) = transport.release() else { return Ok(()); };
        let service = native_framework::native_content_adapter::framework_content_service()
            .map_err(CallbackFailure::new)?;
        service.unregister_retained(content_observer)
            .map_err(ContentError::into_callback_failure)
    }

    fn schedule_cleanup_job(&self) -> Result<(), CallbackFailure> {
        let manager = self.core.context.job_scheduler()?.ok_or_else(|| {
            CallbackFailure::new(binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("NotificationHistoryJobService JobScheduler is null"),
            ))
        })?;
        let scheduler = manager.client();
        if scheduler.get_pending_job(BASE_JOB_ID).map_err(CallbackFailure::new)?.is_some() {
            return Ok(());
        }
        let mut builder = JobInfoBuilder::new(BASE_JOB_ID,
            Some((self.core.context.package_name().as_str(), JOB_SERVICE)));
        builder.set_requires_device_idle(false);
        // The original one-arg overload delegates to the original JobInfo owner. Its Rust
        // client supplies the owner's existing warning behavior without defining a new C ABI
        // callback in this NMS consumer.
        builder.set_periodic_one_arg(JOB_RUN_INTERVAL_MS)?;
        let job = builder.build(
            native_compatibility_client::is_change_enabled(194_532_703),
            native_compatibility_client::is_change_enabled(253_665_015),
        ).map_err(native_framework::native_job_info::Error::into_callback_failure)?;
        if scheduler.schedule(&job).map_err(CallbackFailure::new)? != 1 {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, JOB_TAG,
                "Failed to schedule history cleanup job");
        }
        Ok(())
    }
}

struct OriginalFailureLease {
    payload: *mut c_void,
    destroy: unsafe extern "C" fn(*mut c_void),
}
impl Drop for OriginalFailureLease {
    fn drop(&mut self) { unsafe { (self.destroy)(self.payload) }; }
}

fn log_caught_job_failure(error: CallbackFailure) -> Result<(), CallbackFailure> {
    let Some(original) = error.uncaught() else {
        // Existing Job/Context clients do not yet expose all original Throwable print
        // operations. Preserve the catch/continue edge while recording its opaque diagnostic;
        // this is not a certified Slog.e(Throwable) equivalence.
        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
            &format!("Failed to schedule cleanup job: {error}"));
        return Ok(());
    };
    let _lease = OriginalFailureLease { payload: original.error.payload,
        destroy: original.error.destroy.expect("original Throwable lease release") };
    unsafe { native_framework::native_log_output::write_exception_utf16(native_framework::native_log_output::SYSTEM, 6,
        &TAG.to_utf16_vec(),
        &"Failed to schedule cleanup job".to_utf16_vec(),
        original.readout) }
        .map_err(|failure| CallbackFailure::new(native_framework::native_log_wtf::LogPrintFailure::from(failure)))?;
    Ok(())
}

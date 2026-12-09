// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 `LauncherAppsService` authority.
//!
//! This owner retains only callback registrations, their Binder-derived caller cookies, and the
//! exact PackageMonitor subscription transition.  Package, User, Permission, DevicePolicy,
//! Shortcut, PackageInstaller, UsageStats, and D03 remain the authoritative owners of every
//! other fact and side effect.

#![allow(missing_docs)]

#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_launcher_apps_owner::model::*;
#[cfg(target_os = "android")]
use native_framework::native_background_thread::BackgroundThread;
#[cfg(not(target_os = "android"))]
use native_background_thread::BackgroundThread;
use native_framework::{native_binder_failure_sdk, native_throwable_sdk};
use native_framework::native_monitor_client::Monitor;
use native_framework::native_remote_callback_list::{self, RemoteCallbackList, CallbackSnapshot};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
#[path = "read.rs"]
mod read;
#[path = "dump_callbacks.rs"]
mod dump_callbacks;

pub struct LauncherAppsAuthorityDependencies {
    pub package: Arc<dyn LauncherAppsPackageAccess>,
    pub user: Arc<dyn LauncherAppsUserAccess>,
    pub permission: Arc<dyn LauncherAppsPermissionAccess>,
    pub device_policy: Arc<dyn LauncherAppsDevicePolicyAccess>,
    pub settings: Arc<dyn LauncherAppsSettingsAccess>,
    pub shortcut: Arc<dyn LauncherAppsShortcutAccess>,
    pub installer: Arc<dyn LauncherAppsInstallerAccess>,
    pub usage_stats: Option<Arc<dyn LauncherAppsUsageStatsAccess>>,
    #[cfg(target_os = "android")]
    #[allow(dead_code)] // Original constructor strong fields: their lifetime, not a read, is required.
    pub(crate) constructor_roots: Option<Arc<crate::native_launcher_apps_owner::production::LauncherAppsConstructorRoots>>,
    pub component_dispatcher: Arc<LauncherAppsComponentDispatcherBinding>,
    pub broadcast_dispatcher: Arc<dyn LauncherAppsBroadcastDispatcher>,
    /// The already-created `BackgroundThread.get()` singleton.  LauncherApps must not create a
    /// private HandlerThread: PackageMonitor, shortcut callback posts, and loading callbacks all
    /// share `android.bg` in API 34.
    pub background_thread: Arc<BackgroundThread>,
}

#[derive(Clone)]
struct AppsRegistration {
    caller: CallerIdentity,
    calling_package: String,
    listener: Arc<dyn AppsChangedListener>,
    // PackageCallbackList is a non-static inner class of LauncherAppsImpl. RCL's original
    // death Callback retains THIS registration/cookie until its callback release RETURN,
    // including after remove or replacement. The inward override may therefore stay Weak;
    // the death/native root and active snapshots keep the actual outer authority, not an
    // isolated registry. Published Binder/SSM and the original broadcast receivers are the
    // other independent constructor/lifecycle roots.
    _source: Arc<LauncherAppsAuthority>,
}

struct ShortcutRegistration {
    id: u64,
    query: ShortcutQuery,
    /// `None` is the exact INTERACT_ACROSS_USERS_FULL case from API 34.
    listener_user: Option<u32>,
    listener: Arc<dyn ShortcutChangeListener>,
}

struct InstallerRegistration {
    id: u64,
    subscription: Arc<dyn InstallerSessionSubscription>,
    // Keep the Binder bridge alive independently of PackageInstaller's implementation detail.
    _listener: Arc<dyn InstallerSessionListener>,
}

#[derive(Default)]
struct State {
    shortcuts: Vec<ShortcutRegistration>,
    installers: Vec<InstallerRegistration>,
    package_monitor_registered: bool,
    shortcut_package_listener_attached: bool,
    shortcut_change_listener_attached: bool,
}

pub struct LauncherAppsAuthority {
    dependencies: LauncherAppsAuthorityDependencies,
    // synchronized(mListeners) and RCL's internal synchronized(mCallbacks) are distinct
    // original monitors. Never hold the short Rust State storage lock across owner calls.
    apps_monitor: Monitor,
    apps: Arc<RemoteCallbackList>,
    // Original independent plain mDumpCallbacks, NOT PackageCallbackList and
    // not its count/death override or apps-monitor registration transitions.
    dump_callbacks: Arc<RemoteCallbackList>,
    state: Mutex<State>,
    next_registration_id: AtomicU64,
    shutting_down: AtomicBool,
}

impl LauncherAppsAuthority {
    pub fn new(dependencies: LauncherAppsAuthorityDependencies) -> Arc<Self> {
        Arc::new_cyclic(|owner: &Weak<Self>| {
            let owner = owner.clone();
            let apps = RemoteCallbackList::new_with_callback_died(Arc::new(move |_, _old_cookie| {
                if let Some(owner) = owner.upgrade() {
                    owner.check_apps_callback_count().map_err(|error| match error {
                        LauncherAppsError::Original(original) => original,
                        error => native_handler_runtime::CallbackFailure::new(error),
                    })?;
                }
                Ok(())
            }));
            Self {
                dependencies, apps_monitor: Monitor::new(), apps, dump_callbacks: RemoteCallbackList::new(),
                state: Mutex::new(State::default()),
                next_registration_id: AtomicU64::new(1),
                shutting_down: AtomicBool::new(false),
            }
        })
    }

    fn next_id(&self) -> u64 {
        self.next_registration_id.fetch_add(1, Ordering::Relaxed)
    }

    pub(crate) fn finish_constructor_context_lookup(&self) -> Result<(), LauncherAppsError> {
        self.dependencies.device_policy.finish_constructor_context_lookup()
    }

    fn ensure_active(&self) -> Result<(), LauncherAppsError> {
        if self.shutting_down.load(Ordering::Acquire) {
            Err(LauncherAppsError::IllegalState(
                "LauncherAppsService is shutting down".to_owned(),
            ))
        } else {
            Ok(())
        }
    }

    pub fn package_event_sink(self: &Arc<Self>) -> Arc<dyn LauncherAppsPackageEventSink> {
        Arc::new(PackageEventAdapter {
            authority: self.clone(),
        })
    }

    pub fn shortcut_event_sink(self: &Arc<Self>) -> Arc<dyn ShortcutOwnerEventSink> {
        Arc::new(ShortcutEventAdapter {
            authority: self.clone(),
        })
    }

    pub fn shortcut_package_change_sink(self: &Arc<Self>) -> Arc<dyn ShortcutPackageChangeSink> {
        Arc::new(ShortcutPackageChangeAdapter {
            authority: self.clone(),
        })
    }

    /// Connects the sole D04 ActivityTaskManager/PendingIntent owner. The service and all
    /// non-launch operations remain usable before this one-way attachment.
    pub fn attach_activity_task_dispatcher(
        &self,
        source: Arc<dyn LauncherAppsComponentDispatcher>,
    ) -> Result<(), LauncherAppsError> {
        self.ensure_active()?;
        self.dependencies.component_dispatcher.attach(source)
    }

    pub fn loading_progress_listener(self: &Arc<Self>) -> Arc<dyn LoadingProgressListener> {
        Arc::new(LoadingProgressAdapter {
            authority: self.clone(),
        })
    }

    /// Called exactly once during system_server composition after Shortcut's local edges exist.
    ///
    /// API 34 registers two distinct Shortcut callbacks in its constructor: the PackageMonitor
    /// gets an invalidation-only listener and posts its snapshot query to `android.bg`; the
    /// `ShortcutChangeHandler` receives the detailed delta on ShortcutService's own delivery
    /// thread.  Keeping both edges distinct preserves their ordering and thread placement.
    pub fn attach_shortcut_event_sinks(self: &Arc<Self>) -> Result<(), LauncherAppsError> {
        self.ensure_active()?;
        self
            .dependencies
            .shortcut
            .add_launcher_apps_package_listener(self.shortcut_package_change_sink())?;
        lock(&self.state).shortcut_package_listener_attached = true;
        // The original first registration and its strong non-static outer reference survive
        // a failure in the second constructor call. No compensating unregister is added.
        self
            .dependencies
            .shortcut
            .add_launcher_apps_shortcut_change_listener(self.shortcut_event_sink())?;
        lock(&self.state).shortcut_change_listener_attached = true;
        Ok(())
    }

    /// API-34 `onStart` registration for installed Incremental packages.  The Package owner
    /// decides loading state and supplies callbacks on the shared `android.bg` handler.
    pub fn register_loading_progress_for_incremental_apps(
        self: &Arc<Self>,
    ) -> Result<(), LauncherAppsError> {
        self.ensure_active()?;
        let users = self.dependencies.user.system_user_profiles()?;
        for user_id in users {
            self.dependencies.package.for_each_installed_package(user_id as i32,
                &mut |package_name| {
                    let states = self.dependencies.package.launcher_incremental_states_info(
                        package_name, native_framework::native_process_uid::my_uid() as u32,
                        user_id as i32)?.ok_or_else(|| LauncherAppsError::Original(
                            native_throwable_sdk::null_pointer_message(None)))?;
                    if states.loading {
                        let name = String::from_utf16(package_name).map_err(|_| LauncherAppsError::Dependency(
                            "Parsed package name has invalid UTF-16".into()))?;
                        self.register_loading_progress_for_package(&name, user_id)?;
                    }
                    Ok(())
                })?;
        }
        Ok(())
    }

    fn register_loading_progress_for_package(
        self: &Arc<Self>,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), LauncherAppsError> {
        self
            .dependencies
            .package
            .register_loading_progress_listener(
                package_name,
                user_id,
                self.loading_progress_listener(),
            )
    }

    pub fn register_apps_listener(
        self: &Arc<Self>,
        caller: CallerIdentity,
        calling_package: Option<&[u16]>,
        listener: Arc<dyn AppsChangedListener>,
        binder: binder::SpIBinder,
    ) -> Result<(), LauncherAppsError> {
        let calling_package = self.verify_calling_package_utf16(&caller, calling_package)?;
        let _listeners = self.apps_monitor.enter();
        if self.apps.registered_callback_count() == 0 {
            self.start_watching_package_broadcasts()?;
        }
        self.apps.unregister(&binder).map_err(|error| LauncherAppsError::Original(
            native_binder_failure_sdk::status_to_callback_failure(error)))?;
        let transaction = native_binder_process::BinderTransactionContext::capture();
        let caller = CallerIdentity { uid: transaction.calling_uid(),
            pid: transaction.calling_pid().max(0) as u32 };
        let cookie: Arc<dyn std::any::Any + Send + Sync> = Arc::new(AppsRegistration {
            caller, calling_package, listener, _source: self.clone(),
        });
        // AOSP ignores register's false (RemoteException from linkToDeath). Do not ping,
        // translate false to a failed registration, or undo the already-started monitor.
        let _accepted = self.apps.register_with_cookie(binder, Some(cookie)).map_err(|error|
            LauncherAppsError::Original(native_binder_failure_sdk::status_to_callback_failure(error)))?;
        Ok(())
    }

    fn verify_calling_package_utf16(&self, caller: &CallerIdentity,
        calling_package: Option<&[u16]>) -> Result<String, LauncherAppsError> {
        // Original verify precedes mListeners. Only RemoteException is caught here; a local
        // SecurityException/Error or Native failure retains its original object and escapes.
        let uid = match self.dependencies.package.package_uid_utf16(calling_package,
            0x000c_2000, caller.user_id() as i32) {
            Ok(uid) => uid,
            Err(LauncherAppsError::Original(original))
                if native_binder_failure_sdk::is_remote_callback_failure(&original) => -1,
            Err(error) => return Err(error),
        };
        if uid < 0 {
            let mut message = "Package not found: ".to_utf16_vec();
            if let Some(package) = calling_package { message.extend_from_slice(package); }
            else { message.extend("null".encode_utf16()); }
            native_framework::native_log_output::error_nullable(native_framework::native_log_output::MAIN,
                Some(&"LauncherAppsService".to_utf16_vec()), Some(&message))
                .map_err(LauncherAppsError::Original)?;
        }
        if uid != caller.uid as i32 {
            return Err(LauncherAppsError::Security("Calling package name mismatch".to_owned()));
        }
        // A successful manifest-backed UID match cannot have a null/malformed package name.
        // Keep this as a Native completeness error, never replace unpaired UTF-16 with U+FFFD.
        calling_package.and_then(|name| String::from_utf16(name).ok())
            .ok_or_else(|| LauncherAppsError::Dependency("Verified LauncherApps package key unavailable".to_owned()))
    }

    pub fn unregister_apps_listener(&self, binder: &binder::SpIBinder) -> Result<(), LauncherAppsError> {
        let _listeners = self.apps_monitor.enter();
        self.apps.unregister(binder).map_err(|error| LauncherAppsError::Original(
            native_binder_failure_sdk::status_to_callback_failure(error)))?;
        if self.apps.registered_callback_count() == 0 { self.stop_watching_package_broadcasts()?; }
        Ok(())
    }

    fn check_apps_callback_count(&self) -> Result<(), LauncherAppsError> {
        let _listeners = self.apps_monitor.enter();
        if self.apps.registered_callback_count() == 0 { self.stop_watching_package_broadcasts()?; }
        Ok(())
    }

    fn start_watching_package_broadcasts(self: &Arc<Self>) -> Result<(), LauncherAppsError> {
        let watching = { lock(&self.state).package_monitor_registered };
        if !watching {
            self.dependencies.broadcast_dispatcher
                .register_launcher_apps_package_monitor(self.package_event_sink())?;
            lock(&self.state).package_monitor_registered = true;
        }
        Ok(())
    }

    fn stop_watching_package_broadcasts(&self) -> Result<(), LauncherAppsError> {
        let watching = { lock(&self.state).package_monitor_registered };
        if watching {
            self.dependencies.broadcast_dispatcher.unregister_launcher_apps_package_monitor()?;
            lock(&self.state).package_monitor_registered = false;
        }
        Ok(())
    }

    fn apps_snapshot(&self) -> Result<(CallbackSnapshot, Vec<AppsSnapshot>), LauncherAppsError> {
        // The RCL snapshot, not a parallel Vec registry, retains exact old callbacks/cookies
        // throughout dispatch. Its original finally releases them after the broadcast.
        let snapshot = self.apps.begin_broadcast_typed().map_err(|failure| LauncherAppsError::Original(
            match failure {
                native_remote_callback_list::BroadcastFailure::AlreadyBroadcasting =>
                    native_throwable_sdk::illegal_state_message(Some(&"beginBroadcast() called while already in a broadcast".to_utf16_vec())),
                native_remote_callback_list::BroadcastFailure::NotBroadcasting =>
                    native_throwable_sdk::illegal_state_message(Some(&"finishBroadcast() called outside of a broadcast".to_utf16_vec())),
                error => native_handler_runtime::CallbackFailure::new(error),
            }))?;
        let listeners = (0..snapshot.callbacks().len()).map(|index| {
            let cookie = snapshot.cookie(index).and_then(|cookie| cookie.downcast_ref::<AppsRegistration>())
                .expect("LauncherApps RCL registration cookie");
            AppsSnapshot { caller: cookie.caller.clone(), calling_package: cookie.calling_package.clone(),
                listener: cookie.listener.clone() }
        }).collect();
        Ok((snapshot, listeners))
    }

    pub fn register_shortcut_listener(
        &self,
        caller: CallerIdentity,
        calling_package: String,
        query: ShortcutQuery,
        listener: Arc<dyn ShortcutChangeListener>,
        replacing: Option<u64>,
    ) -> Result<u64, LauncherAppsError> {
        self.ensure_active()?;
        self.ensure_shortcut_permission(&caller, &calling_package)?;
        validate_shortcut_query(&query)?;
        let listener_user = if self
            .dependencies
            .permission
            .has_interact_across_users_full(&caller)?
        {
            None
        } else {
            Some(caller.user_id())
        };
        let id = self.next_id();
        let mut state = lock(&self.state);
        if let Some(replacing) = replacing {
            remove_by_id(&mut state.shortcuts, replacing, |record| record.id);
        }
        state.shortcuts.push(ShortcutRegistration {
            id,
            query,
            listener_user,
            listener,
        });
        Ok(id)
    }

    pub fn unregister_shortcut_listener(&self, id: u64) {
        let mut state = lock(&self.state);
        remove_by_id(&mut state.shortcuts, id, |record| record.id);
    }

    /// `unregisterShortcutChangeCallback` repeats `ensureShortcutPermission` before removing the
    /// Binder callback.  Death cleanup deliberately bypasses this because it has no live caller.
    pub(crate) fn verify_shortcut_callback_caller(
        &self,
        caller: &CallerIdentity,
        calling_package: &str,
    ) -> Result<(), LauncherAppsError> {
        self.ensure_active()?;
        self.ensure_shortcut_permission(caller, calling_package)
    }

    pub fn register_installer_listener(
        self: &Arc<Self>,
        caller: CallerIdentity,
        calling_package: String,
        listener: Arc<dyn InstallerSessionListener>,
        replacing: Option<u64>,
    ) -> Result<u64, LauncherAppsError> {
        self.ensure_active()?;
        self.dependencies
            .package
            .verify_calling_package(&caller, &calling_package)?;
        let listening_user = caller.user_id();
        let user = self.dependencies.user.clone();
        let user_check: Arc<dyn Fn(u32) -> bool + Send + Sync> = Arc::new(move |event_user| {
            user.is_profile_accessible(listening_user, event_user, "shouldReceiveEvent", false)
                .unwrap_or(false)
        });
        let subscription = self.dependencies.installer.register_launcher_callback(
            caller,
            user_check,
            listener.clone(),
        )?;
        let id = self.next_id();
        let old = {
            let mut state = lock(&self.state);
            let old =
                replacing.and_then(|value| take_by_id(&mut state.installers, value, |r| r.id));
            state.installers.push(InstallerRegistration {
                id,
                subscription,
                _listener: listener,
            });
            old
        };
        if let Some(old) = old {
            old.subscription.unregister()?;
        }
        Ok(id)
    }

    pub fn unregister_installer_listener(&self, id: u64) -> Result<(), LauncherAppsError> {
        let registration = take_by_id(&mut lock(&self.state).installers, id, |record| record.id);
        if let Some(registration) = registration {
            registration.subscription.unregister()?;
        }
        Ok(())
    }

    pub fn query(
        &self,
        caller: CallerIdentity,
        request: LauncherRequest,
    ) -> Result<LauncherResult, LauncherAppsError> {
        self.ensure_active()?;
        match request.kind {
            REQUEST_LAUNCHER_ACTIVITIES => self
                .launcher_activities(&caller, request.package_name.as_deref(), request.user_id)
                .map(activity_list_result),
            REQUEST_RESOLVE_ACTIVITY => Ok(LauncherResult {
                resolved_activity: required_component(request.component.as_ref(), "component")
                    .and_then(|component| {
                        self.resolve_launcher_activity(&caller, component, request.user_id)
                    })?,
                ..LauncherResult::default()
            }),
            REQUEST_SHORTCUT_CONFIG_ACTIVITIES => self
                .query_activities_for_user(
                    &caller,
                    IntentSpec::create_shortcut(request.package_name.as_deref()),
                    request.user_id,
                    "Cannot retrieve activities",
                )
                .map(activity_list_result),
            REQUEST_PACKAGE_ENABLED => Ok(LauncherResult {
                boolean_value: self.is_package_enabled(
                    &caller,
                    required_string(request.package_name.as_deref(), "packageName")?,
                    request.user_id,
                )?,
                ..LauncherResult::default()
            }),
            REQUEST_SUSPENDED_EXTRAS => Ok(LauncherResult {
                launcher_extras: self.suspended_launcher_extras(
                    &caller,
                    required_string(request.package_name.as_deref(), "packageName")?,
                    request.user_id,
                )?,
                ..LauncherResult::default()
            }),
            REQUEST_APPLICATION_INFO => Ok(LauncherResult {
                application: self.application_info(
                    &caller,
                    required_string(request.package_name.as_deref(), "packageName")?,
                    request.flags,
                    request.user_id,
                )?,
                ..LauncherResult::default()
            }),
            REQUEST_USAGE_LIMIT => Ok(LauncherResult {
                usage_limit: self.usage_limit(
                    &caller,
                    &request.calling_package,
                    required_string(request.package_name.as_deref(), "packageName")?,
                    request.user_id,
                )?,
                ..LauncherResult::default()
            }),
            REQUEST_ACTIVITY_ENABLED => Ok(LauncherResult {
                boolean_value: self.activity_enabled(
                    &caller,
                    required_component(request.component.as_ref(), "component")?,
                    request.user_id,
                )?,
                ..LauncherResult::default()
            }),
            REQUEST_SHORTCUTS => Ok(LauncherResult {
                shortcuts: self.get_shortcuts(
                    &caller,
                    &request.calling_package,
                    request.shortcut_query.as_ref().ok_or_else(|| {
                        LauncherAppsError::IllegalArgument("shortcut query is required".to_owned())
                    })?,
                    request.user_id,
                )?,
                ..LauncherResult::default()
            }),
            REQUEST_SHORTCUT_ICON => Ok(LauncherResult {
                int_value: self.shortcut_icon_resource_id(
                    &caller,
                    &request.calling_package,
                    required_string(request.package_name.as_deref(), "packageName")?,
                    required_string(request.shortcut_id.as_deref(), "shortcutId")?,
                    request.user_id,
                )? as i32,
                ..LauncherResult::default()
            }),
            REQUEST_ALL_INSTALLER_SESSIONS => Ok(LauncherResult {
                sessions: self.all_installer_sessions(&caller, &request.calling_package)?,
                ..LauncherResult::default()
            }),
            REQUEST_ACTIVITY_OVERRIDES => Ok(LauncherResult {
                activity_overrides: self.activity_overrides(
                    &caller,
                    &request.calling_package,
                    request.user_id,
                )?,
                ..LauncherResult::default()
            }),
            REQUEST_HAS_SHORTCUT_HOST_PERMISSION => {
                self.dependencies
                    .package
                    .verify_calling_package(&caller, &request.calling_package)?;
                Ok(LauncherResult {
                    boolean_value: self
                        .dependencies
                        .shortcut
                        .has_shortcut_host_permission(&caller, &request.calling_package)?,
                    ..LauncherResult::default()
                })
            }
            REQUEST_HIDE_FROM_SUGGESTIONS => Ok(LauncherResult {
                boolean_value: self.should_hide_from_suggestions(
                    &caller,
                    required_string(request.package_name.as_deref(), "packageName")?,
                    request.user_id,
                )?,
                ..LauncherResult::default()
            }),
            unknown => Err(LauncherAppsError::IllegalArgument(format!(
                "unknown LauncherApps query kind {unknown}"
            ))),
        }
    }

    pub fn execute(
        &self,
        caller: CallerIdentity,
        action: LauncherAction,
    ) -> Result<LauncherResult, LauncherAppsError> {
        self.ensure_active()?;
        let value = match action.kind {
            ACTION_START_MAIN_ACTIVITY => {
                self.start_main_activity(&caller, &action)?;
                true
            }
            ACTION_START_SHORTCUT => self.start_shortcut(&caller, &action)?,
            ACTION_START_SESSION_DETAILS => {
                self.start_session_details(&caller, &action)?;
                true
            }
            ACTION_SHOW_APP_DETAILS => {
                self.show_app_details(&caller, &action)?;
                true
            }
            ACTION_PIN_SHORTCUTS => {
                self.pin_shortcuts(&caller, &action)?;
                true
            }
            ACTION_CACHE_SHORTCUTS => {
                self.cache_shortcuts(&caller, &action, true)?;
                true
            }
            ACTION_UNCACHE_SHORTCUTS => {
                self.cache_shortcuts(&caller, &action, false)?;
                true
            }
            unknown => {
                return Err(LauncherAppsError::IllegalArgument(format!(
                    "unknown LauncherApps action kind {unknown}"
                )))
            }
        };
        Ok(LauncherResult {
            boolean_value: value,
            ..LauncherResult::default()
        })
    }

    pub fn create_launch_token(
        &self,
        caller: CallerIdentity,
        request: LauncherRequest,
    ) -> Result<Option<StrongIntentSender>, LauncherAppsError> {
        self.ensure_active()?;
        match request.kind {
            REQUEST_SHORTCUT_CONFIG_INTENT => self.shortcut_config_intent(
                &caller,
                &request.calling_package,
                required_component(request.component.as_ref(), "component")?,
                request.user_id,
            ),
            REQUEST_SHORTCUT_INTENT => self.shortcut_intent(
                &caller,
                &request.calling_package,
                required_string(request.package_name.as_deref(), "packageName")?,
                required_string(request.shortcut_id.as_deref(), "shortcutId")?,
                request.user_id,
            ),
            REQUEST_ACTIVITY_LAUNCH_INTENT => self.main_activity_launch_intent(
                &caller,
                required_component(request.component.as_ref(), "component")?,
                request.user_id,
            ),
            unknown => Err(LauncherAppsError::IllegalArgument(format!(
                "query kind {unknown} cannot create a LauncherApps intent sender"
            ))),
        }
    }

    fn can_access_profile(
        &self,
        caller: &CallerIdentity,
        target_user_id: u32,
        message: &str,
    ) -> Result<bool, LauncherAppsError> {
        let calling_user_id = caller.user_id();
        if target_user_id == calling_user_id {
            return Ok(true);
        }
        if self
            .dependencies
            .permission
            .has_interact_across_users_full(caller)?
        {
            return Ok(true);
        }
        // LauncherAppsService performs this profile check before UserManagerInternal's own
        // isProfileAccessible call, yielding false (rather than a cross-profile launch) for a
        // managed-profile caller without INTERACT_ACROSS_USERS_FULL.
        {
            let _identity = native_binder_process::BinderCallingIdentity::clear();
            if self.dependencies.user.is_calling_user_a_profile(calling_user_id)? {
                native_framework::native_log_output::warning_nullable(native_framework::native_log_output::SYSTEM,
                    Some(&"LauncherAppsService".to_utf16_vec()),
                    Some(&format!("{message} for another profile {} from {} not allowed",
                        target_user_id as i32, calling_user_id as i32).to_utf16_vec()))
                    .map_err(LauncherAppsError::Original)?;
                return Ok(false);
            }
        }
        self.dependencies
            .user
            .is_profile_accessible_signed(calling_user_id as i32, target_user_id as i32, message, true)
    }

    fn is_enabled_profile_of(&self, listening_user: u32, event_user: u32, message: &str) -> bool {
        self.dependencies
            .user
            .is_profile_accessible(listening_user, event_user, message, false)
            .unwrap_or(false)
    }

    fn is_enabled_profile_of_original(&self, listening_user: u32, event_user: u32, message: &str)
        -> Result<bool, LauncherAppsError> {
        self.dependencies.user.is_profile_accessible(listening_user, event_user, message, false)
    }

    fn ensure_shortcut_permission(
        &self,
        caller: &CallerIdentity,
        calling_package: &str,
    ) -> Result<(), LauncherAppsError> {
        self.dependencies
            .package
            .verify_calling_package(caller, calling_package)?;
        if !self
            .dependencies
            .shortcut
            .has_shortcut_host_permission(caller, calling_package)?
        {
            return Err(LauncherAppsError::Security(
                "Caller can't access shortcut information".to_owned(),
            ));
        }
        Ok(())
    }

    fn ensure_strict_access_shortcuts_permission(
        &self,
        caller: &CallerIdentity,
        calling_package: &str,
    ) -> Result<(), LauncherAppsError> {
        self.dependencies
            .package
            .verify_calling_package(caller, calling_package)?;
        if !self.dependencies.permission.has_access_shortcuts(caller)? {
            return Err(LauncherAppsError::Security(
                "Caller can't access shortcut information".to_owned(),
            ));
        }
        Ok(())
    }

    fn launcher_activities(
        &self,
        caller: &CallerIdentity,
        package_name: Option<&str>,
        user_id: u32,
    ) -> Result<Option<Vec<ActivityInfo>>, LauncherAppsError> {
        let intent = IntentSpec::main_launcher(package_name.unwrap_or(""));
        let mut intent = intent;
        if package_name.is_none() {
            intent.package_name = None;
        }
        let Some(activities) =
            self.query_activities_for_user(caller, intent, user_id, "Cannot retrieve activities")?
        else {
            return Ok(None);
        };
        if !self
            .dependencies
            .settings
            .show_hidden_launcher_icon_apps_enabled()?
        {
            return Ok(Some(activities));
        }
        if self
            .dependencies
            .user
            .profiles(user_id)?
            .iter()
            .any(|profile| profile.user_id == user_id && profile.managed_profile)
        {
            return Ok(Some(activities));
        }
        if self.dependencies.device_policy.device_owner_exists()? {
            return Ok(Some(activities));
        }

        if let Some(package_name) = package_name {
            if !activities.is_empty() {
                return Ok(Some(activities));
            }
            let app =
                self.dependencies
                    .package
                    .application_info(caller.uid, package_name, 0, user_id)?;
            if self.should_show_synthetic_activity(caller, user_id, app.as_ref())? {
                let mut injected = activities;
                if let Some(activity) = self.hidden_app_activity(caller, package_name, user_id)? {
                    injected.push(activity);
                }
                return Ok(Some(injected));
            }
            return Ok(Some(activities));
        }

        let mut result = activities;
        let visible: BTreeSet<String> = result
            .iter()
            .map(|activity| activity.component.package_name.clone())
            .collect();
        for application in self
            .dependencies
            .package
            .installed_applications(caller.uid, user_id)?
        {
            if visible.contains(&application.package_name)
                || !self.should_show_synthetic_activity(caller, user_id, Some(&application))?
            {
                continue;
            }
            if let Some(activity) =
                self.hidden_app_activity(caller, &application.package_name, user_id)?
            {
                result.push(activity);
            }
        }
        Ok(Some(result))
    }

    fn should_show_synthetic_activity(
        &self,
        caller: &CallerIdentity,
        user_id: u32,
        application: Option<&ApplicationInfo>,
    ) -> Result<bool, LauncherAppsError> {
        let Some(application) = application else {
            return Ok(false);
        };
        if application.system_app || application.updated_system_app {
            return Ok(false);
        }
        for profile in self.dependencies.user.profiles(user_id)? {
            if profile.managed_profile
                && self
                    .dependencies
                    .device_policy
                    .profile_owner_package(profile.user_id)?
                    .as_deref()
                    == Some(application.package_name.as_str())
            {
                return Ok(false);
            }
        }
        if application.requested_permissions.is_empty() {
            return Ok(false);
        }
        let activities = self.dependencies.package.query_activities(
            caller.uid,
            &IntentSpec::main_launcher(&application.package_name),
            MATCH_DISABLED_COMPONENTS,
            caller.user_id(),
        )?;
        Ok(activities.iter().any(|activity| activity.enabled))
    }

    fn hidden_app_activity(
        &self,
        caller: &CallerIdentity,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<ActivityInfo>, LauncherAppsError> {
        let intent = IntentSpec {
            component: Some(ComponentName {
                package_name: package_name.to_owned(),
                class_name: "android.app.AppDetailsActivity".to_owned(),
            }),
            ..IntentSpec::default()
        };
        Ok(self
            .dependencies
            .package
            .query_activities(
                caller.uid,
                &intent,
                MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE,
                user_id,
            )?
            .into_iter()
            .next())
    }

    fn resolve_launcher_activity(
        &self,
        caller: &CallerIdentity,
        component: &ComponentName,
        user_id: u32,
    ) -> Result<Option<ActivityInfo>, LauncherAppsError> {
        if !self.can_access_profile(caller, user_id, "Cannot resolve activity")? {
            return Ok(None);
        }
        self.dependencies.package.activity_info(
            caller.uid,
            component,
            MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE,
            user_id,
        )
    }

    fn query_activities_for_user(
        &self,
        caller: &CallerIdentity,
        intent: IntentSpec,
        user_id: u32,
        message: &str,
    ) -> Result<Option<Vec<ActivityInfo>>, LauncherAppsError> {
        if !self.can_access_profile(caller, user_id, message)? {
            return Ok(None);
        }
        self.dependencies
            .package
            .query_activities(
                caller.uid,
                &intent,
                MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE,
                user_id,
            )
            .map(Some)
    }

    fn is_package_enabled(
        &self,
        caller: &CallerIdentity,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, LauncherAppsError> {
        if !self.can_access_profile(caller, user_id, "Cannot check package")? {
            return Ok(false);
        }
        Ok(self
            .dependencies
            .package
            .application_info(
                caller.uid,
                package_name,
                MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE,
                user_id,
            )?
            .map(|info| info.enabled)
            .unwrap_or(false))
    }

    fn suspended_launcher_extras(
        &self,
        caller: &CallerIdentity,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<LauncherExtras>, LauncherAppsError> {
        if !self.can_access_profile(caller, user_id, "Cannot get launcher extras")?
            || !self.dependencies.package.is_package_visible(
                caller.uid,
                package_name,
                user_id,
                false,
            )?
        {
            return Ok(None);
        }
        self.dependencies
            .package
            .suspended_launcher_extras(package_name, user_id)
    }

    fn application_info(
        &self,
        caller: &CallerIdentity,
        package_name: &str,
        flags: u32,
        user_id: u32,
    ) -> Result<Option<ApplicationInfo>, LauncherAppsError> {
        if !self.can_access_profile(caller, user_id, "Cannot check package")? {
            return Ok(None);
        }
        self.dependencies
            .package
            .application_info(caller.uid, package_name, flags, user_id)
    }

    fn should_hide_from_suggestions(
        &self,
        caller: &CallerIdentity,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, LauncherAppsError> {
        if !self.can_access_profile(caller, user_id, "cannot get shouldHideFromSuggestions")?
            || !self.dependencies.package.is_package_visible(
                caller.uid,
                package_name,
                user_id,
                false,
            )?
        {
            return Ok(false);
        }
        Ok(self
            .dependencies
            .package
            .distracting_restrictions(package_name, user_id)?
            & RESTRICTION_HIDE_FROM_SUGGESTIONS
            != 0)
    }

    fn usage_limit(
        &self,
        caller: &CallerIdentity,
        calling_package: &str,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<UsageLimit>, LauncherAppsError> {
        self.dependencies
            .package
            .verify_calling_package(caller, calling_package)?;
        if !self.can_access_profile(caller, user_id, "Cannot access usage limit")? {
            return Ok(None);
        }
        if !self
            .dependencies
            .usage_stats
            .as_ref().ok_or_else(|| LauncherAppsError::Dependency(
                "NativeBoundary: unselected LauncherApps usage-limit adapter is not paired".into()))?
            .is_caller_recents(caller.uid)?
        {
            return Err(LauncherAppsError::Security(
                "Caller is not the recents app".to_owned(),
            ));
        }
        self.dependencies
            .usage_stats
            .as_ref().ok_or_else(|| LauncherAppsError::Dependency(
                "NativeBoundary: unselected LauncherApps usage-limit adapter is not paired".into()))?
            .app_usage_limit(package_name, user_id)
    }

    fn activity_enabled(
        &self,
        caller: &CallerIdentity,
        component: &ComponentName,
        user_id: u32,
    ) -> Result<bool, LauncherAppsError> {
        if !self.can_access_profile(caller, user_id, "Cannot check component")? {
            return Ok(false);
        }
        match self
            .dependencies
            .package
            .component_enabled_setting(caller.uid, component, user_id)?
        {
            COMPONENT_ENABLED_STATE_ENABLED => Ok(true),
            COMPONENT_ENABLED_STATE_DISABLED
            | COMPONENT_ENABLED_STATE_DISABLED_USER
            | COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED => Ok(false),
            COMPONENT_ENABLED_STATE_DEFAULT => Ok(self
                .dependencies
                .package
                .activity_info(
                    caller.uid,
                    component,
                    MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE,
                    user_id,
                )?
                .map(|activity| activity.enabled)
                .unwrap_or(false)),
            unknown => Err(LauncherAppsError::IllegalState(format!(
                "unknown component enabled state {unknown}"
            ))),
        }
    }

    fn get_shortcuts(
        &self,
        caller: &CallerIdentity,
        calling_package: &str,
        query: &ShortcutQuery,
        target_user_id: u32,
    ) -> Result<Vec<ShortcutInfo>, LauncherAppsError> {
        self.ensure_shortcut_permission(caller, calling_package)?;
        if !self.can_access_profile(caller, target_user_id, "Cannot get shortcuts")? {
            return Ok(Vec::new());
        }
        validate_shortcut_query(query)?;
        if query.query_flags & SHORTCUT_QUERY_GET_PERSONS_DATA != 0 {
            self.ensure_strict_access_shortcuts_permission(caller, calling_package)?;
        }
        self.dependencies.shortcut.get_shortcuts(
            caller,
            calling_package,
            caller.user_id(),
            target_user_id,
            query,
        )
    }

    fn shortcut_icon_resource_id(
        &self,
        caller: &CallerIdentity,
        calling_package: &str,
        package_name: &str,
        shortcut_id: &str,
        target_user_id: u32,
    ) -> Result<u32, LauncherAppsError> {
        self.ensure_shortcut_permission(caller, calling_package)?;
        if !self.can_access_profile(caller, target_user_id, "Cannot access shortcuts")? {
            return Ok(0);
        }
        let query = ShortcutQuery {
            changed_since: 0,
            package_name: Some(package_name.to_owned()),
            shortcut_ids: Some(vec![Some(shortcut_id.to_owned())]),
            locus_ids: None,
            activity: None,
            query_flags: SHORTCUT_QUERY_MATCH_ALL_KINDS,
        };
        Ok(self
            .dependencies
            .shortcut
            .get_shortcuts(
                caller,
                calling_package,
                caller.user_id(),
                target_user_id,
                &query,
            )?
            .into_iter()
            .next()
            .map(|shortcut| shortcut.icon_resource_id)
            .unwrap_or(0))
    }

    fn all_installer_sessions(
        &self,
        caller: &CallerIdentity,
        calling_package: &str,
    ) -> Result<Vec<SessionInfo>, LauncherAppsError> {
        self.dependencies
            .package
            .verify_calling_package(caller, calling_package)?;
        let mut result = Vec::new();
        for user_id in self
            .dependencies
            .user
            .enabled_profile_ids(caller.user_id())?
        {
            for session in self
                .dependencies
                .installer
                .all_sessions_as_system(user_id)?
            {
                let visible = session.installer_uid == caller.uid
                    || session
                        .app_package_name
                        .as_deref()
                        .map(|package_name| {
                            self.dependencies
                                .package
                                .is_package_visible(caller.uid, package_name, user_id, false)
                                .unwrap_or(false)
                        })
                        // PackageInstaller applies `canQueryPackage` to the session app package;
                        // absent/failed package facts must not disclose a foreign session.
                        .unwrap_or(false);
                if visible {
                    result.push(session);
                }
            }
        }
        Ok(result)
    }

    fn activity_overrides(
        &self,
        caller: &CallerIdentity,
        calling_package: &str,
        user_id: u32,
    ) -> Result<Vec<ActivityOverride>, LauncherAppsError> {
        self.ensure_shortcut_permission(caller, calling_package)?;
        let managed_profile = self
            .dependencies
            .user
            .profiles(user_id)?
            .into_iter()
            .find(|profile| profile.managed_profile)
            .map(|profile| profile.user_id);
        let Some(managed_profile) = managed_profile else {
            return Ok(Vec::new());
        };
        let mut result = Vec::new();
        for (source_package_name, replacement_package) in self
            .dependencies
            .device_policy
            .launcher_shortcut_overrides()?
        {
            let activities = self.dependencies.package.query_activities(
                caller.uid,
                &IntentSpec::main_launcher(&replacement_package),
                MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE,
                managed_profile,
            )?;
            if let Some(activity) = activities.into_iter().next() {
                result.push(ActivityOverride {
                    source_package_name,
                    activity,
                });
            }
        }
        Ok(result)
    }

    fn main_launcher_intent(
        &self,
        caller: &CallerIdentity,
        component: &ComponentName,
        user_id: u32,
    ) -> Result<Option<IntentSpec>, LauncherAppsError> {
        let mut launch_intent = IntentSpec::main_launcher(&component.package_name);
        launch_intent.flags = FLAG_ACTIVITY_NEW_TASK | FLAG_ACTIVITY_RESET_TASK_IF_NEEDED;
        let activities = self.dependencies.package.query_activities(
            caller.uid,
            &launch_intent,
            MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE,
            user_id,
        )?;
        let Some(activity) = activities.into_iter().find(|activity| {
            activity.component.package_name == component.package_name
                && activity.component.class_name == component.class_name
        }) else {
            return Ok(None);
        };
        if !activity.exported {
            return Err(LauncherAppsError::Security(format!(
                "Cannot launch non-exported components {}/{}",
                component.package_name, component.class_name
            )));
        }
        launch_intent.package_name = None;
        launch_intent.component = Some(component.clone());
        Ok(Some(launch_intent))
    }

    fn start_main_activity(
        &self,
        caller: &CallerIdentity,
        action: &LauncherAction,
    ) -> Result<(), LauncherAppsError> {
        if !self.can_access_profile(caller, action.user_id, "Cannot start activity")? {
            return Ok(());
        }
        let component = required_component(action.component.as_ref(), "component")?;
        let Some(mut intent) = self.main_launcher_intent(caller, component, action.user_id)? else {
            return Err(LauncherAppsError::Security(format!(
                "Attempt to launch activity without category Intent.CATEGORY_LAUNCHER {}/{}",
                component.package_name, component.class_name
            )));
        };
        intent_source_bounds(&mut intent, action.source_bounds.as_ref());
        self.dependencies
            .component_dispatcher
            .start_activity_as_user(
                caller,
                &action.calling_package,
                action.calling_feature_id.as_deref(),
                intent,
                launcher_activity_options(action.options.clone()),
                action.user_id,
            )?;
        Ok(())
    }

    pub(crate) fn start_shortcut(
        &self,
        caller: &CallerIdentity,
        action: &LauncherAction,
    ) -> Result<bool, LauncherAppsError> {
        let package_name = required_string(action.package_name.as_deref(), "packageName")?;
        let shortcut_id = required_string(action.shortcut_id.as_deref(), "shortcutId")?;
        self.dependencies
            .package
            .verify_calling_package(caller, &action.calling_package)?;
        if !self.can_access_profile(caller, action.user_id, "Cannot start activity")? {
            return Ok(false);
        }
        if !self.dependencies.shortcut.is_pinned_by_caller(
            caller.user_id(),
            &action.calling_package,
            package_name,
            shortcut_id,
            action.user_id,
        )? {
            self.ensure_shortcut_permission(caller, &action.calling_package)?;
        }
        let mut intents = self.dependencies.shortcut.create_shortcut_intents(
            caller,
            caller.user_id(),
            &action.calling_package,
            package_name,
            shortcut_id,
            action.user_id,
        )?;
        if intents.is_empty() {
            return Ok(false);
        }
        let mut options = launcher_activity_options(action.options.clone());
        if options.apply_activity_flags_for_bubbles {
            intents[0].flags |= FLAG_ACTIVITY_NEW_DOCUMENT | FLAG_ACTIVITY_MULTIPLE_TASK;
        }
        if options.apply_multiple_task_flag_for_shortcut {
            intents[0].flags |= FLAG_ACTIVITY_MULTIPLE_TASK;
        }
        if options.apply_no_user_action_flag_for_shortcut {
            intents[0].flags |= FLAG_ACTIVITY_NO_USER_ACTION;
        }
        intents[0].flags |= FLAG_ACTIVITY_NEW_TASK;
        intent_source_bounds(&mut intents[0], action.source_bounds.as_ref());
        if let Some(theme) = self.dependencies.shortcut.starting_theme_resource_name(
            caller,
            caller.user_id(),
            &action.calling_package,
            package_name,
            shortcut_id,
            action.user_id,
        )? {
            if !theme.is_empty() {
                options.splash_screen_theme = Some(theme);
            }
        }
        self.dependencies
            .component_dispatcher
            .start_activities_as_package(
                package_name,
                action.calling_feature_id.as_deref(),
                intents,
                options,
                action.user_id,
            )
    }

    fn start_session_details(
        &self,
        caller: &CallerIdentity,
        action: &LauncherAction,
    ) -> Result<(), LauncherAppsError> {
        if !self.can_access_profile(caller, action.user_id, "Cannot start details activity")? {
            return Ok(());
        }
        let package_name = required_string(action.package_name.as_deref(), "packageName")?;
        let mut intent = IntentSpec {
            action: Some("android.intent.action.VIEW".to_owned()),
            data_uri: Some(format!("market://details?id={package_name}")),
            mime_type: None,
            package_name: None,
            component: None,
            categories: Vec::new(),
            flags: FLAG_ACTIVITY_NEW_TASK,
            referrer_uri: Some(format!("android-app://{}", action.calling_package)),
            application_uid: -1,
            source_bounds: None,
        };
        intent_source_bounds(&mut intent, action.source_bounds.as_ref());
        self.dependencies
            .component_dispatcher
            .start_activity_as_user(
                caller,
                &action.calling_package,
                action.calling_feature_id.as_deref(),
                intent,
                launcher_activity_options(action.options.clone()),
                action.user_id,
            )?;
        Ok(())
    }

    fn show_app_details(
        &self,
        caller: &CallerIdentity,
        action: &LauncherAction,
    ) -> Result<(), LauncherAppsError> {
        if !self.can_access_profile(caller, action.user_id, "Cannot show app details")? {
            return Ok(());
        }
        let component = required_component(action.component.as_ref(), "component")?;
        let uid = self
            .dependencies
            .package
            .package_uid(&component.package_name, action.user_id)?
            .map(|uid| uid as i32)
            .unwrap_or(-1);
        let mut intent = IntentSpec {
            action: Some("android.settings.APPLICATION_DETAILS_SETTINGS".to_owned()),
            data_uri: Some(format!("package:{}", component.package_name)),
            mime_type: None,
            package_name: None,
            component: None,
            categories: Vec::new(),
            flags: FLAG_ACTIVITY_NEW_TASK,
            referrer_uri: None,
            application_uid: uid,
            source_bounds: None,
        };
        intent_source_bounds(&mut intent, action.source_bounds.as_ref());
        self.dependencies
            .component_dispatcher
            .start_activity_as_user(
                caller,
                &action.calling_package,
                action.calling_feature_id.as_deref(),
                intent,
                launcher_activity_options(action.options.clone()),
                action.user_id,
            )?;
        Ok(())
    }

    fn pin_shortcuts(
        &self,
        caller: &CallerIdentity,
        action: &LauncherAction,
    ) -> Result<(), LauncherAppsError> {
        let package_name = required_string(action.package_name.as_deref(), "packageName")?;
        self.ensure_shortcut_permission(caller, &action.calling_package)?;
        if !self.can_access_profile(caller, action.user_id, "Cannot pin shortcuts")? {
            return Ok(());
        }
        self.dependencies.shortcut.pin_shortcuts(
            caller,
            &action.calling_package,
            caller.user_id(),
            package_name,
            action.user_id,
            &action.shortcut_ids,
        )
    }

    fn cache_shortcuts(
        &self,
        caller: &CallerIdentity,
        action: &LauncherAction,
        cache: bool,
    ) -> Result<(), LauncherAppsError> {
        let package_name = required_string(action.package_name.as_deref(), "packageName")?;
        self.ensure_strict_access_shortcuts_permission(caller, &action.calling_package)?;
        if !self.can_access_profile(caller, action.user_id, "Cannot cache shortcuts")? {
            return Ok(());
        }
        let cache_flags = launcher_cache_flags(action.cache_flags)?;
        self.dependencies.shortcut.cache_shortcuts(
            caller,
            &action.calling_package,
            caller.user_id(),
            package_name,
            action.user_id,
            &action.shortcut_ids,
            cache_flags,
            cache,
        )
    }

    fn shortcut_config_intent(
        &self,
        caller: &CallerIdentity,
        calling_package: &str,
        component: &ComponentName,
        user_id: u32,
    ) -> Result<Option<StrongIntentSender>, LauncherAppsError> {
        self.ensure_shortcut_permission(caller, calling_package)?;
        if !self.can_access_profile(caller, user_id, "Cannot check package")? {
            return Ok(None);
        }
        let activities = self.dependencies.package.query_activities(
            caller.uid,
            &IntentSpec::create_shortcut(Some(&component.package_name)),
            MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE,
            user_id,
        )?;
        if !activities
            .iter()
            .any(|activity| activity.component.class_name == component.class_name)
        {
            return Ok(None);
        }
        let mut intent = IntentSpec::create_shortcut(None);
        intent.component = Some(component.clone());
        Ok(Some(
            self.dependencies
                .component_dispatcher
                .create_activity_intent_sender(PendingActivityIntentRequest {
                    creator_package: "android".to_owned(),
                    creator_uid: SYSTEM_UID,
                    user_id,
                    intents: vec![intent],
                    one_shot: true,
                    immutable: true,
                    mutable: false,
                    cancel_current: true,
                    update_current: false,
                    options: ActivityLaunchOptions::default(),
                })?,
        ))
    }

    fn shortcut_intent(
        &self,
        caller: &CallerIdentity,
        calling_package: &str,
        package_name: &str,
        shortcut_id: &str,
        user_id: u32,
    ) -> Result<Option<StrongIntentSender>, LauncherAppsError> {
        self.ensure_shortcut_permission(caller, calling_package)?;
        if !self.can_access_profile(caller, user_id, "Cannot get shortcuts")? {
            return Ok(None);
        }
        let intents = self.dependencies.shortcut.create_shortcut_intents(
            caller,
            caller.user_id(),
            calling_package,
            package_name,
            shortcut_id,
            user_id,
        )?;
        if intents.is_empty() {
            return Ok(None);
        }
        let creator_uid = self
            .dependencies
            .package
            .package_uid(package_name, user_id)?
            .ok_or_else(|| {
                LauncherAppsError::NotFound(format!("package {package_name} not found"))
            })?;
        Ok(Some(
            self.dependencies
                .component_dispatcher
                .create_activity_intent_sender(PendingActivityIntentRequest {
                    creator_package: package_name.to_owned(),
                    creator_uid,
                    user_id,
                    intents,
                    one_shot: false,
                    immutable: true,
                    mutable: false,
                    cancel_current: false,
                    update_current: true,
                    options: ActivityLaunchOptions::default(),
                })?,
        ))
    }

    fn main_activity_launch_intent(
        &self,
        caller: &CallerIdentity,
        component: &ComponentName,
        user_id: u32,
    ) -> Result<Option<StrongIntentSender>, LauncherAppsError> {
        if !self
            .dependencies
            .permission
            .has_start_tasks_from_recents(caller)?
        {
            return Err(LauncherAppsError::Security(
                "Permission START_TASKS_FROM_RECENTS required".to_owned(),
            ));
        }
        if !self.can_access_profile(caller, user_id, "Cannot start activity")? {
            return Err(LauncherAppsError::ActivityNotFound(
                "Activity could not be found".to_owned(),
            ));
        }
        let Some(intent) = self.main_launcher_intent(caller, component, user_id)? else {
            return Err(LauncherAppsError::Security(format!(
                "Attempt to launch activity without category Intent.CATEGORY_LAUNCHER {}/{}",
                component.package_name, component.class_name
            )));
        };
        Ok(Some(
            self.dependencies
                .component_dispatcher
                .create_activity_intent_sender(PendingActivityIntentRequest {
                    creator_package: "android".to_owned(),
                    creator_uid: SYSTEM_UID,
                    user_id,
                    intents: vec![intent],
                    one_shot: false,
                    immutable: false,
                    mutable: true,
                    cancel_current: false,
                    update_current: false,
                    options: ActivityLaunchOptions::default(),
                })?,
        ))
    }

    pub fn on_package_event(
        self: &Arc<Self>,
        event: PackageEvent,
    ) -> Result<(), LauncherAppsError> {
        self.ensure_active()?;
        if self
            .dependencies
            .background_thread
            .handler()
            .is_current_thread()
        {
            return self.dispatch_package_event(event);
        }
        post(
            self.dependencies.background_thread.handler(),
            self.clone(),
            move |owner| {
                owner.dispatch_package_event(event)
            },
        )
    }

    /// Source `MyPackageMonitor.onShortcutChanged`: always post the snapshot query to
    /// `mCallbackHandler` even if Shortcut called us from that Handler already.
    pub fn on_shortcut_package_changed(
        self: &Arc<Self>,
        package_name: String,
        user_id: u32,
    ) -> Result<(), LauncherAppsError> {
        self.ensure_active()?;
        post(
            self.dependencies.background_thread.handler(),
            self.clone(),
            move |owner| owner.dispatch_shortcut_package_changed(package_name, user_id),
        )
    }

    /// Source `ShortcutChangeHandler`: the Shortcut owner invokes this detailed callback at its
    /// own AOSP delivery point.  Unlike PackageMonitor, do not introduce an extra `android.bg`
    /// hop here.
    pub fn on_shortcut_owner_event(
        self: &Arc<Self>,
        package_name: String,
        user_id: u32,
        removed: bool,
        shortcuts: &[CallbackShortcutInfo],
    ) -> Result<(), LauncherAppsError> {
        self.ensure_active()?;
        self.dispatch_shortcut_callback_event(package_name, user_id, removed, shortcuts)
    }

    pub fn on_loading_progress(
        self: &Arc<Self>,
        package_name: String,
        user_id: u32,
        progress: f32,
    ) -> Result<(), LauncherAppsError> {
        self.on_package_event(PackageEvent::LoadingProgress {
            package_name,
            user_id,
            progress,
        })
    }

    fn dispatch_package_event(self: &Arc<Self>, event: PackageEvent) -> Result<(), LauncherAppsError> {
        // Source `onPackagesSuspended` obtains launcher extras once before beginning its
        // RemoteCallbackList broadcast, so every listener observes the same event snapshot.
        let suspended = match &event {
            PackageEvent::Suspended {
                package_names,
                user_id,
            } => Some(
                package_names
                    .iter()
                    .map(|package_name| {
                        Ok((
                            package_name.clone(),
                            self.dependencies.package.suspended_launcher_extras(package_name, *user_id)?,
                        ))
                    })
                    .collect::<Result<Vec<_>, LauncherAppsError>>()?,
            ),
            _ => None,
        };
        let (snapshot, listeners) = self.apps_snapshot()?;
        for listener in listeners {
            self.dispatch_package_event_to_listener(&listener, &event, suspended.as_deref())?;
        }
        drop(snapshot);
        if let PackageEvent::Added {
            package_name,
            user_id,
        } = event
        {
            // Source `MyPackageMonitor.onPackageAdded` registers this only after it has emitted
            // the package-added callbacks. Package remains the authority for loading state.
            self.register_loading_progress_for_package(&package_name, user_id)?;
        }
        Ok(())
    }

    fn dispatch_package_event_to_listener(
        &self,
        listener: &AppsSnapshot,
        event: &PackageEvent,
        suspended: Option<&[(String, Option<LauncherExtras>)]>,
    ) -> Result<(), LauncherAppsError> {
        match event {
            PackageEvent::Added {
                package_name,
                user_id,
            } => {
                if self.receives_visible_package_original(listener, package_name, *user_id, "onPackageAdded")?
                {
                    notify_apps(
                        &listener.listener,
                        apps_event(
                            PACKAGE_EVENT_ADDED,
                            *user_id,
                            Some(package_name.clone()),
                            Vec::new(),
                            false,
                        ),
                    )?;
                }
            }
            PackageEvent::InternalRemoved {
                package_name,
                user_id,
                replacing,
                visibility_allow_list_app_ids,
            } => {
                if !*replacing
                    && self.is_enabled_profile_of_original(
                        listener.caller.user_id(),
                        *user_id,
                        "onPackageRemoved",
                    )?
                    && is_calling_app_id_allowed(
                        visibility_allow_list_app_ids.as_deref(),
                        listener.caller.uid,
                    )
                {
                    // Deliberately do not invoke Package visibility filtering here.  AOSP's
                    // ACTION_PACKAGE_REMOVED_INTERNAL edge uses filterUninstalled=false semantics
                    // so an unavailable package can still generate its terminal callback.
                    notify_apps(
                        &listener.listener,
                        apps_event(
                            PACKAGE_EVENT_REMOVED,
                            *user_id,
                            Some(package_name.clone()),
                            Vec::new(),
                            false,
                        ),
                    )?;
                }
            }
            PackageEvent::Modified {
                package_name,
                user_id,
            }
            | PackageEvent::StateChanged {
                package_name,
                user_id,
            } => {
                if self.receives_visible_package_original(
                    listener,
                    package_name,
                    *user_id,
                    "onPackageModified",
                )? {
                    notify_apps(
                        &listener.listener,
                        apps_event(
                            PACKAGE_EVENT_CHANGED,
                            *user_id,
                            Some(package_name.clone()),
                            Vec::new(),
                            false,
                        ),
                    )?;
                }
            }
            PackageEvent::Available {
                package_names,
                user_id,
                replacing,
            } => self.dispatch_visible_many(
                listener,
                package_names,
                *user_id,
                *replacing,
                PACKAGE_EVENT_AVAILABLE,
                "onPackagesAvailable",
            )?,
            PackageEvent::Unavailable {
                package_names,
                user_id,
                replacing,
            } => self.dispatch_visible_many(
                listener,
                package_names,
                *user_id,
                *replacing,
                PACKAGE_EVENT_UNAVAILABLE,
                "onPackagesUnavailable",
            )?,
            PackageEvent::Suspended { user_id, .. } => self.dispatch_suspended(
                listener,
                suspended.expect("suspended package event must retain its Package snapshot"),
                *user_id,
            )?,
            PackageEvent::Unsuspended {
                package_names,
                user_id,
            } => self.dispatch_visible_many(
                listener,
                package_names,
                *user_id,
                false,
                PACKAGE_EVENT_UNSUSPENDED,
                "onPackagesUnsuspended",
            )?,
            PackageEvent::ShortcutChanged { .. } => {
                // The Shortcut owner delivers the actual key-field snapshot below.  This source
                // event remains useful when Package and Shortcut notify in the same background
                // queue, but never emits an unfiltered empty callback.
            }
            PackageEvent::LoadingProgress {
                package_name,
                user_id,
                progress,
            } => {
                if self.receives_visible_package_original(
                    listener,
                    package_name,
                    *user_id,
                    "onLoadingProgressChanged",
                )? {
                    let mut value = apps_event(
                        PACKAGE_EVENT_LOADING_PROGRESS,
                        *user_id,
                        Some(package_name.clone()),
                        Vec::new(),
                        false,
                    );
                    value.loading_progress = *progress;
                    notify_apps(&listener.listener, value)?;
                }
            }
        }
        Ok(())
    }

    fn receives_visible_package_original(&self, listener: &AppsSnapshot, package: &str,
        user: u32, message: &str) -> Result<bool, LauncherAppsError> {
        if !self.is_enabled_profile_of_original(listener.caller.user_id(), user, message)? {
            return Ok(false);
        }
        self.dependencies.package.is_package_visible(listener.caller.uid, package, user, false)
    }

    fn dispatch_visible_many(
        &self,
        listener: &AppsSnapshot,
        packages: &[String],
        user_id: u32,
        replacing: bool,
        kind: i32,
        message: &str,
    ) -> Result<(), LauncherAppsError> {
        if !self.is_enabled_profile_of_original(listener.caller.user_id(), user_id, message)? {
            return Ok(());
        }
        let mut visible = Vec::with_capacity(packages.len());
        for package in packages {
            if self.dependencies.package.is_package_visible(listener.caller.uid, package, user_id, false)? {
                visible.push(package.clone());
            }
        }
        let packages = visible;
        if !packages.is_empty() {
            notify_apps(
                &listener.listener,
                apps_event(kind, user_id, None, packages, replacing),
            )?;
        }
        Ok(())
    }

    fn dispatch_suspended(
        &self,
        listener: &AppsSnapshot,
        packages: &[(String, Option<LauncherExtras>)],
        user_id: u32,
    ) -> Result<(), LauncherAppsError> {
        if !self.is_enabled_profile_of_original(listener.caller.user_id(), user_id, "onPackagesSuspended")? {
            return Ok(());
        }
        let mut without_extras = Vec::new();
        let mut with_extras = Vec::new();
        for (package_name, extras) in packages {
            if !self
                .dependencies
                .package
                .is_package_visible(listener.caller.uid, package_name, user_id, false)?
            {
                continue;
            }
            match extras {
                Some(extras) => with_extras.push((package_name.clone(), extras.clone())),
                None => without_extras.push(package_name.clone()),
            }
        }
        if !without_extras.is_empty() {
            notify_apps(
                &listener.listener,
                apps_event(
                    PACKAGE_EVENT_SUSPENDED,
                    user_id,
                    None,
                    without_extras,
                    false,
                ),
            )?;
        }
        for (package_name, extras) in with_extras {
            let mut event = apps_event(
                PACKAGE_EVENT_SUSPENDED,
                user_id,
                None,
                vec![package_name],
                false,
            );
            event.launcher_extras = extras;
            notify_apps(&listener.listener, event)?;
        }
        Ok(())
    }

    fn dispatch_shortcut_package_changed(&self, package_name: String, user_id: u32) -> Result<(), LauncherAppsError> {
        let (_snapshot, apps) = self.apps_snapshot()?;
        let result = (|| {
            for listener in apps {
                if !self.receives_visible_package_original(&listener, &package_name, user_id, "onShortcutChanged")?
                    || !self.dependencies.shortcut.has_shortcut_host_permission(
                        &listener.caller, &listener.calling_package)? { continue; }
                let list = self.dependencies.shortcut.get_shortcuts_original(&listener.caller,
                    &listener.calling_package, listener.caller.user_id(), user_id, Some(&package_name),
                    SHORTCUT_QUERY_GET_KEY_FIELDS_ONLY | SHORTCUT_QUERY_MATCH_ALL_KINDS_WITH_ALL_PINNED)?;
                let mut event = apps_event(PACKAGE_EVENT_SHORTCUT_CHANGED, user_id,
                    Some(package_name.clone()), Vec::new(), false);
                event.shortcuts = list;
                notify_apps(&listener.listener, event)?;
            }
            Ok(())
        })();
        match result {
            Err(LauncherAppsError::Original(cause)) => {
                let Some(readout) = native_throwable_sdk::borrowed_readout(&cause) else {
                    return Err(LauncherAppsError::Original(cause));
                };
                // One original catch(RuntimeException) covers the entire loop.
                // Native/checked failures are never changed into false/empty.
                if !readout.operations.runtime_exception { return Err(LauncherAppsError::Original(cause)); }
                let description = unsafe { readout.root().and_then(|root| root.description.as_ref()) }
                    .ok_or_else(|| LauncherAppsError::Original(cause.clone()))?;
                let message = description.nullable_message().map_err(|_| LauncherAppsError::Original(cause.clone()))?;
                let null = "null".to_utf16_vec();
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::MAIN, 5,
                    &"LauncherAppsService".to_utf16_vec(), message.unwrap_or(&null), readout) }
                    .map(|_| ()).map_err(|failure| LauncherAppsError::Original(
                        native_framework::native_log_output::LogPrintFailure::into_callback_failure(failure)))
            },
            result => result,
        }
        // _snapshot's original finally remains active through catch/logging.
    }

    fn dispatch_shortcut_callback_event(
        &self,
        package_name: String,
        user_id: u32,
        removed: bool,
        shortcuts: &[CallbackShortcutInfo],
    ) -> Result<(), LauncherAppsError> {
        let callbacks = {
            let state = lock(&self.state);
            state
                .shortcuts
                .iter()
                .map(|record| ShortcutSnapshot {
                    query: record.query.clone(),
                    listener_user: record.listener_user,
                    listener: record.listener.clone(),
                })
                .collect::<Vec<_>>()
        };
        for callback in callbacks {
            if callback
                .listener_user
                .map(|listener_user| {
                    listener_user == user_id
                        || self.is_enabled_profile_of(listener_user, user_id, "shortcut callback")
                })
                .unwrap_or(true)
            {
                let matched = filter_shortcuts(&package_name, shortcuts, &callback.query, removed);
                if !matched.is_empty() {
                    let result = if removed {
                        callback.listener.on_shortcuts_removed(&package_name, user_id, matched)
                    } else {
                        callback.listener.on_shortcuts_added_or_updated(&package_name, user_id, matched)
                    };
                    if let Err(cause) = result {
                        // Original catches only RemoteException. Serialization or
                        // a local callback's original failure aborts this delivery.
                        if !native_binder_failure_sdk::is_remote_callback_failure(&cause) {
                            return Err(LauncherAppsError::Original(cause));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub fn shutdown(&self) {
        if self.shutting_down.swap(true, Ordering::AcqRel) {
            return;
        }
        let (monitor, shortcut_package_listener, shortcut_change_listener, installers) = {
            let mut state = lock(&self.state);
            let monitor = state.package_monitor_registered;
            let shortcut_package_listener = state.shortcut_package_listener_attached;
            let shortcut_change_listener = state.shortcut_change_listener_attached;
            state.package_monitor_registered = false;
            state.shortcut_package_listener_attached = false;
            state.shortcut_change_listener_attached = false;
            state.shortcuts.clear();
            (
                monitor,
                shortcut_package_listener,
                shortcut_change_listener,
                std::mem::take(&mut state.installers),
            )
        };
        let _ = self.apps.kill();
        if monitor {
            let _ = self
                .dependencies
                .broadcast_dispatcher
                .unregister_launcher_apps_package_monitor();
        }
        if shortcut_change_listener {
            let _ = self
                .dependencies
                .shortcut
                .remove_launcher_apps_shortcut_change_listener();
        }
        if shortcut_package_listener {
            let _ = self
                .dependencies
                .shortcut
                .remove_launcher_apps_package_listener();
        }
        for registration in installers {
            let _ = registration.subscription.unregister();
        }
    }
}

impl Drop for LauncherAppsAuthority {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct PackageEventAdapter {
    authority: Arc<LauncherAppsAuthority>,
}

impl LauncherAppsPackageEventSink for PackageEventAdapter {
    fn on_package_event(&self, event: PackageEvent) -> Result<(), LauncherAppsError> {
        self.authority.on_package_event(event)
    }
}

struct ShortcutPackageChangeAdapter {
    authority: Arc<LauncherAppsAuthority>,
}

impl ShortcutPackageChangeSink for ShortcutPackageChangeAdapter {
    fn on_shortcut_package_changed(
        &self,
        package_name: String,
        user_id: u32,
    ) -> Result<(), LauncherAppsError> {
        self.authority.on_shortcut_package_changed(package_name, user_id)
    }
}

struct ShortcutEventAdapter {
    authority: Arc<LauncherAppsAuthority>,
}

impl ShortcutOwnerEventSink for ShortcutEventAdapter {
    fn on_shortcut_owner_event(
        &self,
        package_name: String,
        user_id: u32,
        removed: bool,
        shortcuts: &[CallbackShortcutInfo],
    ) -> Result<(), LauncherAppsError> {
        self.authority.on_shortcut_owner_event(package_name, user_id, removed, shortcuts)
    }
}

struct LoadingProgressAdapter {
    authority: Arc<LauncherAppsAuthority>,
}

impl LoadingProgressListener for LoadingProgressAdapter {
    fn on_loading_progress(
        &self,
        package_name: String,
        user_id: u32,
        progress: f32,
    ) -> Result<(), LauncherAppsError> {
        self.authority.on_loading_progress(package_name, user_id, progress)
    }
}

#[derive(Clone)]
struct AppsSnapshot {
    caller: CallerIdentity,
    calling_package: String,
    listener: Arc<dyn AppsChangedListener>,
}

#[derive(Clone)]
struct ShortcutSnapshot {
    query: ShortcutQuery,
    listener_user: Option<u32>,
    listener: Arc<dyn ShortcutChangeListener>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn remove_by_id<T>(records: &mut Vec<T>, id: u64, key: impl Fn(&T) -> u64) -> bool {
    if let Some(index) = records.iter().position(|record| key(record) == id) {
        records.remove(index);
        true
    } else {
        false
    }
}

fn take_by_id<T>(records: &mut Vec<T>, id: u64, key: impl Fn(&T) -> u64) -> Option<T> {
    records
        .iter()
        .position(|record| key(record) == id)
        .map(|index| records.remove(index))
}

type PostedEvent = Box<dyn FnOnce(Arc<LauncherAppsAuthority>) -> Result<(), LauncherAppsError> + Send>;
struct PackagePost {
    token: native_handler_runtime::CallbackToken,
    authority: Arc<LauncherAppsAuthority>,
    event: Mutex<Option<PostedEvent>>,
}
impl native_framework::native_message::RustMessageCallback for PackagePost {
    fn identity(&self) -> native_handler_runtime::CallbackToken { self.token }
    fn class_name_utf16(&self) -> Option<Vec<u16>> { None }
    unsafe fn run(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let event = lock(&self.event).take();
        if let Some(event) = event {
            event(self.authority.clone()).map_err(|error| match error {
                LauncherAppsError::Original(original) => original,
                error => native_handler_runtime::CallbackFailure::new(error),
            })?;
        }
        Ok(())
    }
}

fn post(
    handler: native_handler_runtime::Handler,
    authority: Arc<LauncherAppsAuthority>,
    event: impl FnOnce(Arc<LauncherAppsAuthority>) -> Result<(), LauncherAppsError> + Send + 'static,
) -> Result<(), LauncherAppsError> {
    let callback = Arc::new(PackagePost { token: native_handler_runtime::CallbackToken::new(),
        authority, event: Mutex::new(Some(Box::new(event))) });
    // Original Handler.post, not HandlerExecutor: false is ignored by its source caller.
    // The same public Message owns callback/authority until recycle; no weak cancellation.
    let _accepted = unsafe { native_framework::native_handler_post_sdk_owner::post_message_delayed(
        handler.into_owned_native_handle(), Some(callback), 0) }.map_err(LauncherAppsError::Original)?;
    Ok(())
}

fn required_string<'a>(value: Option<&'a str>, name: &str) -> Result<&'a str, LauncherAppsError> {
    value.ok_or_else(|| LauncherAppsError::IllegalArgument(format!("{name} is required")))
}

fn required_component<'a>(
    value: Option<&'a ComponentName>,
    name: &str,
) -> Result<&'a ComponentName, LauncherAppsError> {
    value.ok_or_else(|| LauncherAppsError::IllegalArgument(format!("{name} is required")))
}

fn validate_shortcut_query(query: &ShortcutQuery) -> Result<(), LauncherAppsError> {
    if query.shortcut_ids.is_some() && query.package_name.is_none() {
        return Err(LauncherAppsError::IllegalArgument(
            "To query by shortcut ID, package name must also be set".to_owned(),
        ));
    }
    if query.locus_ids.is_some() && query.package_name.is_none() {
        return Err(LauncherAppsError::IllegalArgument(
            "To query by locus ID, package name must also be set".to_owned(),
        ));
    }
    Ok(())
}

fn launcher_cache_flags(value: i32) -> Result<u32, LauncherAppsError> {
    match value {
        FLAG_CACHE_NOTIFICATION_SHORTCUTS => Ok(SHORTCUT_CACHE_NOTIFICATION),
        FLAG_CACHE_BUBBLE_SHORTCUTS => Ok(SHORTCUT_CACHE_BUBBLE),
        FLAG_CACHE_PEOPLE_TILE_SHORTCUTS => Ok(SHORTCUT_CACHE_PEOPLE_TILE),
        _ => Err(LauncherAppsError::IllegalArgument(
            "Invalid cache owner".to_owned(),
        )),
    }
}

fn launcher_activity_options(options: Option<ActivityLaunchOptions>) -> ActivityLaunchOptions {
    let mut options = options.unwrap_or_default();
    if options.pending_intent_background_activity_start_mode
        == PENDING_INTENT_BACKGROUND_ACTIVITY_START_SYSTEM_DEFINED
    {
        options.pending_intent_background_activity_start_mode =
            PENDING_INTENT_BACKGROUND_ACTIVITY_START_ALLOWED;
    }
    options
}

fn intent_source_bounds(intent: &mut IntentSpec, bounds: Option<&RectSpec>) {
    intent.source_bounds = bounds.cloned();
}

fn apps_event(
    kind: i32,
    user_id: u32,
    package_name: Option<String>,
    package_names: Vec<String>,
    replacing: bool,
) -> AppsChangedEvent {
    AppsChangedEvent {
        kind,
        user_id,
        package_name,
        package_names,
        replacing,
        loading_progress: 0.0,
        visibility_allow_list_app_ids: Vec::new(),
        launcher_extras: LauncherExtras::new(),
        shortcuts: Vec::new(),
    }
}

fn activity_list_result(activities: Option<Vec<ActivityInfo>>) -> LauncherResult {
    match activities {
        Some(activities) => LauncherResult {
            activities,
            ..LauncherResult::default()
        },
        None => LauncherResult {
            profile_access_denied: true,
            ..LauncherResult::default()
        },
    }
}

fn notify_apps(listener: &Arc<dyn AppsChangedListener>, event: AppsChangedEvent) -> Result<(), LauncherAppsError> {
    // RemoteCallbackList catches a failed remote one-way transaction and lets Binder death clean
    // the registration.  Do not synchronously mutate callback state during a broadcast snapshot.
    match listener.on_package_event(event) {
        Ok(()) => Ok(()),
        Err(original) if native_binder_failure_sdk::is_remote_callback_failure(&original) => {
            let Some(readout) = native_throwable_sdk::borrowed_readout(&original) else {
                return Err(LauncherAppsError::Original(original));
            };
            unsafe { native_framework::native_log_output::write_exception_utf16(
                native_framework::native_log_output::SYSTEM, 3,
                &"LauncherAppsService".to_utf16_vec(),
                &"Callback failed ".to_utf16_vec(), readout) }
                .map(|_| ()).map_err(|failure| LauncherAppsError::Original(
                    native_framework::native_log_output::LogPrintFailure::into_callback_failure(failure)))
        },
        Err(original) => Err(LauncherAppsError::Original(original)),
    }
}

fn is_calling_app_id_allowed(allow_list: Option<&[u32]>, calling_uid: u32) -> bool {
    let app_id = calling_uid % PER_USER_RANGE;
    app_id < FIRST_APPLICATION_UID
        || allow_list
            .map(|allow_list| allow_list.binary_search(&app_id).is_ok())
            .unwrap_or(true)
}

fn filter_shortcuts(
    package_name: &str,
    shortcuts: &[CallbackShortcutInfo],
    query: &ShortcutQuery,
    removed: bool,
) -> Vec<CallbackShortcutInfo> {
    if query
        .package_name
        .as_deref()
        .map(|requested| requested != package_name)
        .unwrap_or(false)
    {
        return Vec::new();
    }
    let requested_flags = (if query.query_flags & SHORTCUT_QUERY_MATCH_DYNAMIC != 0 {
        SHORTCUT_FLAG_DYNAMIC
    } else {
        0
    }) | (if query.query_flags & SHORTCUT_QUERY_MATCH_PINNED != 0 {
        SHORTCUT_FLAG_PINNED
    } else {
        0
    }) | (if query.query_flags & SHORTCUT_QUERY_MATCH_MANIFEST != 0 {
        SHORTCUT_FLAG_MANIFEST
    } else {
        0
    }) | (if query.query_flags & SHORTCUT_QUERY_MATCH_CACHED != 0 {
        SHORTCUT_FLAG_CACHED_ALL
    } else {
        0
    });
    shortcuts
        .iter()
        .filter(|shortcut| {
            query
                .activity
                .as_ref()
                .map(|activity| shortcut.activity().as_ref().map_or(false, |candidate|
                    activity.package_name == candidate.package_name && activity.class_name == candidate.class_name))
                .unwrap_or(true)
                && (query.changed_since == 0
                    || query.changed_since <= shortcut.last_changed_timestamp())
                // `ShortcutQueryWrapper` parcels `List<String>` without excluding null
                // elements. A shortcut ID itself is non-null, so a null query entry cannot
                // match it; retain the entry rather than flattening the wire list.
                && query
                    .shortcut_ids
                    .as_ref()
                    .map(|ids| {
                        let shortcut_id = shortcut.id();
                        ids.iter().any(|id| id.as_deref() == Some(shortcut_id.as_str()))
                    })
                    .unwrap_or(true)
                && query
                    .locus_ids
                    .as_ref()
                    // AOSP's `ArraySet<LocusId>.contains(si.getLocusId())` makes a null
                    // query entry match a shortcut whose LocusId is null. Compare the optional
                    // values directly so both inner nullability and list order remain intact.
                    .map(|ids| {
                        let locus_id = shortcut.locus_id();
                        ids.iter().any(|id| id.as_deref() == locus_id.as_deref())
                    })
                    .unwrap_or(true)
                && (removed || requested_flags & shortcut.flags() != 0)
        })
        .cloned()
        .collect()
}

impl Default for IntentSpec {
    fn default() -> Self {
        Self {
            action: None,
            data_uri: None,
            mime_type: None,
            package_name: None,
            component: None,
            categories: Vec::new(),
            flags: 0,
            referrer_uri: None,
            application_uid: -1,
            source_bounds: None,
        }
    }
}

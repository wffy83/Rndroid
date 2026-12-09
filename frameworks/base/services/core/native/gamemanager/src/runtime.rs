// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 GameManagerService SettingsHandler and user lifecycle.

#[cfg(native_services_image)]
use crate::native_power as power_manager_internal;
#[cfg(not(native_services_image))]
use crate::native_power_manager_internal_client as power_manager_internal;
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
use super::{configuration::{PERFORMANCE, STANDARD, UNSUPPORTED}, interventions::{self,
    InterventionFile, MODE_GAME_LOADING}, listeners::ModeListeners, packages::{GamePackages, GAME_OVERLAY},
    GameManagerService};
use native_core_oj::native_hash_set::string_set::StringSet;
use native_device_config_read::NativeDeviceConfigListenerRegistration;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::{
    native_activity_manager_framework_client as am,
    native_binder_failure_sdk::status_to_callback_failure,
    native_binder_process::BinderTransactionContext,
    native_context_impl::{NativeApplicationContext, NativeContextUserManager},
    native_environment_root, native_handler_runtime::{CallbackFailure, HandlerError, HandlerExecutor,
        MessageOptions, TypedEventDispatcher, TypedHandler},
    native_log_output::{self as log, SYSTEM}, native_log_wtf,
    native_process_priority as priority, native_throwable_sdk as failure,
};
use power_manager_internal::PowerManagerInternal;
use crate::native_service_thread::ServiceThread;
use std::{path::PathBuf, sync::{Arc, PoisonError}};

const TAG: &str = "GameManagerService";
const CLASS_NAME: &str = "com.android.server.app.GameManagerService";
pub(super) const MANAGE_GAME_MODE: &str = "android.permission.MANAGE_GAME_MODE";
pub(super) const WRITE_DELAY_MILLIS: u64 = 10_000;
const LOADING_BOOST_MAX_DURATION: i32 = 5_000;
const BACKGROUND: i32 = 10;
const DEFAULT_PRIORITY: i32 = 0;

#[derive(Clone, Copy)]
pub(super) enum UserMessage {
    WriteSettings = 1,
    RemoveSettings = 2,
    Populate = 3,
    WriteInterventions = 6,
}

/// The original GameState payload selected by the game's Binder call.
pub struct GameState {
    /// Whether the game reports loading work.
    pub loading: bool,
    /// Original mode, including unknown values supplied in a Parcel.
    pub mode: i32,
    /// App-specific state label.
    pub label: i32,
    /// App-specific quality selector.
    pub quality: i32,
}

enum Event {
    User(UserMessage, i32),
    GameState { package: String, user: i32, state: Option<GameState> },
    CancelLoading,
}

const SET_GAME_STATE: i32 = 4;
const CANCEL_LOADING: i32 = 5;

struct Pending {
    work: Arc<GameWork>,
    event: Event,
}

struct Dispatch;
impl TypedEventDispatcher<Pending> for Dispatch {
    fn dispatch(&self, pending: Pending) {
        self.try_dispatch(pending).expect("GameManagerService Handler failure");
    }

    fn try_dispatch(&self, pending: Pending) -> Result<(), CallbackFailure> {
        pending.work.dispatch(pending.event)
    }
}

/// Native constructor result retained by the original GameManager Lifecycle.
/// - thread / member / original ServiceThread / service-process lifetime.
/// - work / member / service state, Handler and captured providers / accepted callbacks may retain it.
pub struct GameManagerRuntime {
    _thread: ServiceThread,
    _uid_observer: am::RawUidObserver,
    pub(super) work: Arc<GameWork>,
}

/// Original service fields used on the Handler, callbacks and Binder threads. The accepted
/// message retains this same allocation; the dispatcher has no reverse edge to it.
pub(super) struct GameWork {
    pub(super) service: Arc<GameManagerService>,
    pub(super) packages: GamePackages,
    pub(super) power: Option<PowerManagerInternal>,
    context: NativeApplicationContext,
    users: Option<NativeContextUserManager>,
    handler: TypedHandler<Pending>,
    data_root: PathBuf,
    intervention_file: InterventionFile,
    pub(super) listeners: Arc<ModeListeners>,
}

impl GameManagerRuntime {
    /// Constructs the original Handler, PackageManager/UserManager captures and AtomicFile.
    /// The caller retains this instance through Lifecycle publication and callbacks.
    pub fn construct(context: NativeApplicationContext, device_config: SystemServerDeviceConfig)
        -> Result<Self, CallbackFailure> {
        let thread = ServiceThread::start(TAG, BACKGROUND, true).map_err(CallbackFailure::new)?;
        let handler = thread.create_handler(false).typed(Arc::new(Dispatch));
        let package_manager = context.package_manager().map_err(status_to_callback_failure)?
            .ok_or_else(failure::null_pointer_failure)?;
        let users = context.user_manager().map_err(status_to_callback_failure)?;
        let power = PowerManagerInternal::get();
        let data_root = native_environment_root::data_platform_path().map_err(|error| match error.into_uncaught() {
            Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
            Err(error) => CallbackFailure::new(error),
        })?;
        let intervention_file = InterventionFile::new(&data_root)?;
        if package_manager.has_system_feature(Some("android.software.game_service"), 0)
            .map_err(status_to_callback_failure)? {
            let message: Vec<u16> = "This product selects the GameService provider controller".encode_utf16().collect();
            return Err(failure::illegal_state_message(Some(&message)));
        }
        let work = Arc::new(GameWork {
            service: GameManagerService::new(), packages: GamePackages::new(package_manager, device_config),
            power, context, users, handler, data_root, intervention_file,
            listeners: Arc::new(ModeListeners::new()),
        });
        let uid_observer = super::receivers::register_uid_observer(work.clone())?;
        Ok(Self { _thread: thread, _uid_observer: uid_observer, work })
    }

    /// The same service object used for Binder, LocalServices and user events.
    pub fn service(&self) -> &Arc<GameManagerService> { &self.work.service }

    /// Loads the user's DE Settings synchronously, then posts their population message.
    pub fn on_user_starting(&self, user: i32) -> Result<(), CallbackFailure> {
        log::debug(SYSTEM, TAG, &format!("Starting user {user}"));
        let directory = self.work.data_root.join("system_de").join(user.to_string());
        self.work.service.read_user_settings(user, &directory)?;
        self.work.send_user(UserMessage::Populate, user, "onUserStarting", 0)
    }

    /// Refreshes selected configs on the existing Handler at foreground-user switch.
    pub fn on_user_switching(&self, user: i32) -> Result<(), CallbackFailure> {
        self.work.send_user(UserMessage::Populate, user, "onUserSwitching", 0)
    }

    /// Queues removal while mLock still guards the original presence check.
    pub fn on_user_stopping(&self, user: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.work.service.settings_monitor.enter();
        if !self.work.has_settings(user) { return Ok(()); }
        self.work.send_user(UserMessage::RemoveSettings, user, "onUserStopping", 0)
    }

    /// Registers the actual DeviceConfig namespace on Context's main Executor.
    pub fn register_device_config_listener(&self, executor: HandlerExecutor)
        -> Result<NativeDeviceConfigListenerRegistration, CallbackFailure> {
        let work = self.work.clone();
        self.work.packages.device_config().register_handler_namespace_listener(GAME_OVERLAY, executor,
            Arc::new(move |properties| {
                let user = am::current_user_id().map_err(status_to_callback_failure)?;
                let packages = properties.properties.into_keys().collect();
                work.update_configs_for_user(user, packages, true)
            })).map_err(status_to_callback_failure)
    }

    /// Original mode query, retaining Binder caller identity through AMS and permission checks.
    pub fn game_mode(&self, package: &str, user: i32) -> Result<i32, CallbackFailure> {
        self.work.game_mode(package, user)
    }

    /// Original mode mutation body used by Binder and configuration reconciliation.
    pub fn set_game_mode(&self, package: &str, mode: i32, user: i32) -> Result<(), CallbackFailure> {
        self.work.set_game_mode(package, mode, user)
    }

    /// Original setGameState rejects a non-game before posting to the Handler.
    pub fn set_game_state(&self, package: String, user: i32, state: Option<GameState>) -> Result<(), CallbackFailure> {
        if !self.work.packages.is_game(&package, user)? {
            log::debug(SYSTEM, TAG, &format!("No-op for attempt to set game state for non-game app: {package}"));
            return Ok(());
        }
        self.work.send(Event::GameState { package, user, state }, SET_GAME_STATE, None, "setGameState", 0)
    }

    /// Pairs the IOException-free GraphicsEnvironment loading path with the same cancel message.
    pub fn notify_graphics_environment_setup(&self, package: &str, user: i32) -> Result<(), CallbackFailure> {
        let calling = BinderTransactionContext::capture();
        let user = incoming_user(&calling, user, "notifyGraphicsEnvironmentSetup")?;
        if self.work.packages.uid(package, user)? != Some(calling.calling_uid() as i32) {
            log::debug(SYSTEM, TAG, &format!(
                "No-op for attempt to notify graphics env setup for different package than caller with uid: {}",
                calling.calling_uid()));
            return Ok(());
        }
        if self.work.game_mode(package, user)? == UNSUPPORTED {
            log::debug(SYSTEM, TAG, &format!(
                "No-op for attempt to notify graphics env setup for non-game app: {package}"));
            return Ok(());
        }
        let delay = self.work.loading_boost_duration(package, user)?;
        if delay == -1 { return Ok(()); }
        if self.work.handler.handler().has_messages(CANCEL_LOADING, None) {
            self.work.handler.handler().remove_messages(CANCEL_LOADING);
        } else {
            self.work.power_mode(MODE_GAME_LOADING, true)?;
        }
        let delay = if delay == 0 || delay > LOADING_BOOST_MAX_DURATION { LOADING_BOOST_MAX_DURATION } else { delay };
        self.work.send(Event::CancelLoading, CANCEL_LOADING, None, "notifyGraphicsEnvironmentSetup", delay.max(0) as u64)
    }

    /// Adds a permitted listener using its real Binder and death registration.
    pub fn add_mode_listener(&self, listener: Option<binder::SpIBinder>) -> Result<(), CallbackFailure> {
        self.work.check_manage_permission()?;
        let listener = listener.ok_or_else(failure::null_pointer_failure)?;
        self.work.listeners.add(listener, BinderTransactionContext::capture().calling_uid() as i32)
    }

    /// Removes a listener from the original notification set after the permission check.
    pub fn remove_mode_listener(&self, listener: Option<&binder::SpIBinder>) -> Result<(), CallbackFailure> {
        self.work.check_manage_permission()?;
        if let Some(listener) = listener { self.work.listeners.remove(listener); }
        Ok(())
    }
}

impl GameWork {
    pub(super) fn send_user(self: &Arc<Self>, what: UserMessage, user: i32, name: &str, delay: u64)
        -> Result<(), CallbackFailure> {
        self.send(Event::User(what, user), what as i32, Some(user as u32 as u64), name, delay)
    }

    fn send(self: &Arc<Self>, event: Event, what: i32, key: Option<u64>, name: &str, delay: u64)
        -> Result<(), CallbackFailure> {
        let options = MessageOptions { what, object_equality_key: key, ..MessageOptions::default() };
        match self.handler.send_delayed(Pending { work: self.clone(), event }, delay, options) {
            Ok(()) => Ok(()),
            Err(HandlerError::QueueClosed) => {
                log::error(SYSTEM, TAG, &format!("Failed to send user message {what} on {name}"));
                Ok(())
            }
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn remove_user_messages(&self, what: UserMessage, user: i32) -> Result<(), CallbackFailure> {
        self.handler.handler().remove_equal_messages(what as i32, Some(user as u32 as u64))
            .map(|_| ()).map_err(CallbackFailure::new)
    }

    fn dispatch(self: &Arc<Self>, event: Event) -> Result<(), CallbackFailure> {
        match event {
            Event::User(UserMessage::Populate, user) => {
                self.remove_user_messages(UserMessage::Populate, user)?;
                self.update_configs_for_user(user, self.packages.installed_games(user)?, false)
            }
            Event::User(what, user) => self.dispatch_write(what, user),
            Event::GameState { package, user, state } => self.handle_game_state(&package, user,
                state.ok_or_else(failure::null_pointer_failure)?),
            Event::CancelLoading => self.power_mode(MODE_GAME_LOADING, false),
        }
    }

    fn dispatch_write(&self, what: UserMessage, user: i32) -> Result<(), CallbackFailure> {
        if user < 0 {
            native_log_wtf::wtf_message(SYSTEM, TAG, &format!("Attempt to write settings for invalid user: {user}"))
                .map_err(native_log_wtf::LogPrintFailure::into_callback_failure)?;
            let _monitor = self.service.settings_monitor.enter();
            if matches!(what, UserMessage::RemoveSettings) {
                self.remove_user_messages(UserMessage::WriteSettings, user)?;
            }
            return self.remove_user_messages(what, user);
        }
        if matches!(what, UserMessage::RemoveSettings) {
            let _monitor = self.service.settings_monitor.enter();
            self.remove_user_messages(UserMessage::WriteSettings, user)?;
            self.remove_user_messages(what, user)?;
            return self.service.remove_user_settings(user);
        }
        priority::set_thread_priority(priority::my_tid(), DEFAULT_PRIORITY).map_err(CallbackFailure::new)?;
        if matches!(what, UserMessage::WriteSettings) {
            let _monitor = self.service.settings_monitor.enter();
            self.remove_user_messages(what, user)?;
            self.service.write_user_settings(user)?;
        } else {
            self.remove_user_messages(what, user)?;
            self.intervention_file.write(|| self.intervention_contents(user))?;
        }
        priority::set_thread_priority(priority::my_tid(), BACKGROUND).map_err(CallbackFailure::new)
    }

    fn intervention_contents(&self, user: i32) -> Result<String, CallbackFailure> {
        let users = self.users.as_ref().ok_or_else(failure::null_pointer_failure)?;
        let mut ids: Vec<i32> = users.users().map_err(status_to_callback_failure)?
            .into_iter().map(|info| info.id).collect();
        if user != -1 && !ids.contains(&user) { ids.push(user); }
        let packages = StringSet::new();
        for id in ids {
            for package in self.packages.installed_games(id)? {
                packages.add(Some(package.encode_utf16().collect()))?;
            }
        }
        let mut output = String::new();
        for package in packages.copied_values().into_iter().flatten() {
            let package = String::from_utf16(&package).map_err(CallbackFailure::new)?;
            let Some(config) = self.service.config_for_user(&package, user) else { continue; };
            let uid = self.packages.uid(&package, user)?.ok_or_else(|| {
                let name: Vec<u16> = package.encode_utf16().collect();
                unsafe { failure::constructor_failure(native_framework::
                    native_package_manager_name_not_found_exception_sdk_owner::
                    native_package_manager_name_not_found_exception_sdk_new_message(name.as_ptr(), name.len())) }
            })?;
            interventions::append_interventions(&mut output, &package, uid, self.game_mode(&package, user)?, &config);
        }
        Ok(output)
    }

    pub(super) fn has_settings(&self, user: i32) -> bool {
        let _monitor = self.service.settings_monitor.enter();
        self.service.settings.lock().unwrap_or_else(PoisonError::into_inner).contains_key(&user)
    }

    pub(super) fn update_configs_for_user(self: &Arc<Self>, user: i32, mut packages: Vec<String>, check_game: bool)
        -> Result<(), CallbackFailure> {
        if check_game {
            packages = packages.into_iter().filter_map(|package| match self.packages.is_game(&package, user) {
                Ok(true) => Some(Ok(package)),
                Ok(false) => None,
                Err(error) => Some(Err(error)),
            }).collect::<Result<_, _>>()?;
        }
        let result = (|| {
            self.packages.refresh_configurations(&self.service, &packages, user)?;
            if !self.has_settings(user) { return Ok(()); }
            for package in packages {
                let mode = self.game_mode(&package, user)?;
                let next = self.service.base_config(&package).map_or(STANDARD, |config| config.selectable_mode_or_standard(mode));
                if next != mode {
                    self.set_game_mode(&package, next, user)?;
                } else {
                    self.update_interventions(&package, mode, user)?;
                }
            }
            self.send_user(UserMessage::WriteInterventions, user, "UPDATE_CONFIGS_FOR_USERS", 0)
        })();
        match result {
            Err(error) if failure::is_exception(&error) => {
                log::error(SYSTEM, TAG, &format!("Failed to update configs for user {user}: {error}"));
                Ok(())
            }
            result => result,
        }
    }

    fn game_mode(&self, package: &str, user: i32) -> Result<i32, CallbackFailure> {
        let calling = BinderTransactionContext::capture();
        let user = incoming_user(&calling, user, "getGameMode")?;
        if !self.packages.is_game(package, user)? { return Ok(UNSUPPORTED); }
        if self.packages.uid(package, user)? != Some(calling.calling_uid() as i32) {
            self.check_manage_permission()?;
        }
        Ok(self.service.game_mode_from_settings(package, user))
    }

    fn set_game_mode(self: &Arc<Self>, package: &str, mode: i32, user: i32) -> Result<(), CallbackFailure> {
        self.check_manage_permission()?;
        if mode == UNSUPPORTED {
            log::debug(SYSTEM, TAG, &format!("No-op for attempt to set UNSUPPORTED mode for app: {package}"));
            return Ok(());
        }
        if !self.packages.is_game(package, user)? {
            log::debug(SYSTEM, TAG, &format!("No-op for attempt to set game mode for non-game app: {package}"));
            return Ok(());
        }
        let calling = BinderTransactionContext::capture();
        let (user, previous) = {
            let _monitor = self.service.settings_monitor.enter();
            let user = incoming_user(&calling, user, "setGameMode")?;
            let settings = self.service.settings.lock().unwrap_or_else(PoisonError::into_inner).get(&user).cloned();
            let Some(settings) = settings else {
                log::debug(SYSTEM, TAG, &format!("Failed to set game mode for package {package} as user {user} is not started"));
                return Ok(());
            };
            let previous = settings.game_mode(package);
            settings.set_game_mode(package.to_owned(), mode);
            (user, previous)
        };
        self.update_interventions(package, mode, user)?;
        self.listeners.notify(package, previous, mode, user)?;
        self.send_user(UserMessage::WriteSettings, user, "setGameMode", WRITE_DELAY_MILLIS)?;
        self.send_user(UserMessage::WriteInterventions, user, "setGameMode", 0)?;
        let uid = self.packages.uid(package, user)?.unwrap_or_else(|| {
            log::debug(SYSTEM, TAG, &format!("Cannot find the UID for package {package} under user {user}"));
            -1
        });
        interventions::report_mode_changed(uid, calling.calling_uid() as i32, previous, mode);
        Ok(())
    }

    pub(super) fn update_interventions(&self, package: &str, mode: i32, user: i32) -> Result<(), CallbackFailure> {
        let config = self.service.config_for_user(package, user);
        if let Some(uid) = self.packages.uid(package, user)? {
            interventions::apply_frame_rate(uid, mode, config.as_deref());
        }
        if config.is_none() { log::verbose(SYSTEM, TAG, &format!("Package configuration not found for {package}")); }
        Ok(())
    }

    pub(super) fn check_manage_permission(&self) -> Result<(), CallbackFailure> {
        self.check_permission(MANAGE_GAME_MODE)
    }

    pub(super) fn check_permission(&self, permission: &str) -> Result<(), CallbackFailure> {
        if self.context.check_calling_or_self_permission(permission)
            .map_err(status_to_callback_failure)? == 0 { return Ok(()); }
        let calling = BinderTransactionContext::capture();
        let message: Vec<u16> = format!("Access denied to process: {}, must have permission {permission}",
            calling.calling_pid()).encode_utf16().collect();
        Err(failure::security_message(Some(&message)))
    }

    fn loading_boost_duration(&self, package: &str, user: i32) -> Result<i32, CallbackFailure> {
        let mode = self.game_mode(package, user)?;
        if mode == UNSUPPORTED { return Ok(-1); }
        Ok(self.service.base_config(package).and_then(|config| config.mode_configuration(mode)
            .map(|config| config.loading_boost_duration)).unwrap_or(-1))
    }

    pub(super) fn power_mode(&self, mode: i32, enabled: bool) -> Result<(), CallbackFailure> {
        self.power.as_ref().ok_or_else(failure::null_pointer_failure)?.set_power_mode(mode, enabled)
    }

    pub(super) fn context(&self) -> &NativeApplicationContext { &self.context }

    fn handle_game_state(self: &Arc<Self>, package: &str, user: i32, state: GameState) -> Result<(), CallbackFailure> {
        let boost = self.game_mode(package, user)? == PERFORMANCE;
        let uid = self.packages.uid(package, user)?.unwrap_or_else(|| {
            log::verbose(SYSTEM, TAG, "Failed to get package metadata");
            -1
        });
        interventions::report_state_changed(package, uid, boost, state.mode, state.loading, state.label, state.quality)?;
        if !boost { return Ok(()); }
        if self.power.is_none() {
            log::debug(SYSTEM, TAG, &format!("Error setting loading mode for package {package} and userId {user}"));
            return Ok(());
        }
        self.handler.handler().remove_messages(CANCEL_LOADING);
        self.power_mode(MODE_GAME_LOADING, state.loading)?;
        if state.loading {
            let delay = self.loading_boost_duration(package, user)?;
            let delay = if delay > 0 { delay } else { LOADING_BOOST_MAX_DURATION };
            self.send(Event::CancelLoading, CANCEL_LOADING, None, "setGameState", delay as u64)?;
        }
        Ok(())
    }

    pub(super) fn package_removed(self: &Arc<Self>, package: &str, user: i32) -> Result<(), CallbackFailure> {
        {
            let _monitor = self.service.config_monitor.enter();
            self.service.configs.lock().unwrap_or_else(PoisonError::into_inner).remove(package);
        }
        let _monitor = self.service.settings_monitor.enter();
        let settings = self.service.settings.lock().unwrap_or_else(PoisonError::into_inner).get(&user).cloned();
        if let Some(settings) = settings { settings.remove_game(package); }
        self.send_user(UserMessage::WriteSettings, user, "android.intent.action.PACKAGE_REMOVED", WRITE_DELAY_MILLIS)?;
        self.send_user(UserMessage::WriteInterventions, user, "android.intent.action.PACKAGE_REMOVED", WRITE_DELAY_MILLIS)
    }

    pub(super) fn shutdown(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let _monitor = self.service.settings_monitor.enter();
        let users: Vec<_> = self.service.settings.lock().unwrap_or_else(PoisonError::into_inner).keys().copied().collect();
        for user in users {
            self.send_user(UserMessage::WriteSettings, user, "android.intent.action.ACTION_SHUTDOWN", 0)?;
            self.send_user(UserMessage::WriteInterventions, user, "android.intent.action.ACTION_SHUTDOWN", 0)?;
        }
        Ok(())
    }
}

pub(super) fn incoming_user(calling: &BinderTransactionContext, user: i32, operation: &str) -> Result<i32, CallbackFailure> {
    am::handle_incoming_user(calling.calling_pid(), calling.calling_uid() as i32, user,
        false, true, Some(operation), Some(CLASS_NAME)).map_err(status_to_callback_failure)
}

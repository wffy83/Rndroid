// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original GameManagerService.Lifecycle in SystemServer's post-PMS startup slot.

use native_framework::{native_activity_thread_runtime::{NativeRegisteredReceiver, NativeSystemActivityThread},
    native_binder_failure_sdk::status_to_callback_failure,
    native_handler_runtime::{CallbackFailure, HandlerExecutor}};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_device_config_read::NativeDeviceConfigListenerRegistration;
use crate::native_game_manager_service::runtime::GameManagerRuntime;
use crate::native_system_service::{SystemService, SystemServicePhaseFailure, TargetUser, PHASE_BOOT_COMPLETED};
use std::sync::{Arc, OnceLock};

pub(crate) const NAME: &str = "com.android.server.app.GameManagerService$Lifecycle";

pub(crate) struct GameManagerLifecycle {
    owner: Arc<GameManagerRuntime>,
    thread: Arc<NativeSystemActivityThread>,
    main: HandlerExecutor,
    background: HandlerExecutor,
    device_config_listener: OnceLock<NativeDeviceConfigListenerRegistration>,
    package_receiver: OnceLock<NativeRegisteredReceiver>,
    shutdown_receiver: OnceLock<NativeRegisteredReceiver>,
}

impl GameManagerLifecycle {
    pub(crate) fn construct(thread: Arc<NativeSystemActivityThread>, config: SystemServerDeviceConfig,
        main: HandlerExecutor, background: HandlerExecutor) -> Result<Arc<Self>, CallbackFailure> {
        let owner = GameManagerRuntime::construct(thread.application_context(), config)?;
        Ok(Arc::new(Self { owner: Arc::new(owner), thread, main, background,
            device_config_listener: OnceLock::new(), package_receiver: OnceLock::new(),
            shutdown_receiver: OnceLock::new() }))
    }

    fn start(&self) -> Result<(), CallbackFailure> {
        binder::add_service("game", self.owner.create_binder())
            .map_err(|status| status_to_callback_failure(binder::Status::from(status)))?;
        self.owner.service().publish_local_service()?;
        let listener = self.owner.register_device_config_listener(self.main.clone())?;
        self.device_config_listener.set(listener).ok().expect("GameManager Lifecycle registered once");
        let receiver = self.owner.register_package_receiver(&self.thread)?;
        self.package_receiver.set(receiver).ok().expect("GameManager Lifecycle registered once");
        Ok(())
    }

    fn boot_completed(&self) -> Result<(), CallbackFailure> {
        use native_framework::native_log_output::{self as log, SYSTEM};
        log::debug(SYSTEM, "GameManagerService", "onBootCompleted");
        let receiver = self.owner.register_shutdown_receiver(&self.thread)?;
        self.shutdown_receiver.set(receiver).ok().expect("GameManager boot phase delivered once");
        self.owner.register_stats_callbacks(self.background.clone())
    }
}

impl SystemService for GameManagerLifecycle {
    fn name(&self) -> &'static str { NAME }

    fn on_start(&self) -> Result<(), String> { self.start().map_err(|error| error.to_string()) }

    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        self.start().map_err(SystemServicePhaseFailure::Original)
    }

    fn on_boot_phase_typed(&self, phase: i32) -> Result<(), SystemServicePhaseFailure> {
        if phase == PHASE_BOOT_COMPLETED { self.boot_completed().map_err(SystemServicePhaseFailure::Original) }
        else { Ok(()) }
    }

    fn on_user_starting_typed(&self, user: &TargetUser) -> Result<(), SystemServicePhaseFailure> {
        self.owner.on_user_starting(user.user_id() as i32).map_err(SystemServicePhaseFailure::Original)
    }

    fn on_user_switching_typed(&self, _from: Option<&TargetUser>, to: &TargetUser)
        -> Result<(), SystemServicePhaseFailure> {
        self.owner.on_user_switching(to.user_id() as i32).map_err(SystemServicePhaseFailure::Original)
    }

    fn on_user_stopping_typed(&self, user: &TargetUser) -> Result<(), SystemServicePhaseFailure> {
        self.owner.on_user_stopping(user.user_id() as i32).map_err(SystemServicePhaseFailure::Original)
    }
}

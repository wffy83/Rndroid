// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PowerManagerService phase 1000 and BatterySaverStateMachine's original background prefix.
//! This is a source split of the same authority, not another policy object or scheduler.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError, HandlerExecutor};

impl PowerError {
    /// Retain the reached owner's original failure across SystemService or Runnable dispatch.
    /// Unpaired Native diagnostics remain their typed owner error; they are not guessed into
    /// a Java Throwable class or flattened into SystemServicePhaseFailure::Diagnostic(String).
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::LocalService(error) | Self::Persistence(error) | Self::Construction(error)
            | Self::Notifier(error) | Self::Shutdown(error) => error,
            Self::Settings(error) => error.into_callback_failure(),
            Self::Context(error) =>
                native_framework::native_binder_death::failure::status_to_callback_failure(error),
            Self::Broadcast(error) => {
                use native_framework::native_activity_thread_runtime::BroadcastSendError;
                let (status, remote) = match error {
                    BroadcastSendError::RemoteFromSystemServer(status) => (status, true),
                    BroadcastSendError::Exception(status) => (status, false),
                    other => return CallbackFailure::new(other),
                };
                // The retained diagnostic may share the Status, but the actual LocalException
                // object/cause is shared, not reformatted or recaptured here.
                let status = Arc::try_unwrap(status).unwrap_or_else(|status| {
                    let mut copy = binder::Status::from_ndk_fields(status.exception_code() as i32,
                        status.raw_transaction_error(), status.service_specific_error(),
                        Some(&status.exception_message()), status.transaction_request_size());
                    if let Some(original) = status.local_exception() {
                        copy = copy.with_local_exception(original.clone());
                    }
                    copy
                });
                let status = if remote {
                    native_framework::native_binder_death::remote_exception::rethrow_from_system_server(status)
                } else { status };
                native_framework::native_binder_death::failure::status_to_callback_failure(status)
            }
            Self::NullPointer(message) => native_framework::native_throwable_sdk::null_pointer_message(
                Some(&message.to_utf16_vec())),
            other => CallbackFailure::new(other),
        }
    }
}

struct PowerDeviceStateListener {
    power: Arc<NativePowerAuthority>,
    // The original listener's own mDeviceState, initially INVALID_DEVICE_STATE. It is not
    // PMS power state and has no extra Android monitor. A short storage loan ends first.
    current: Mutex<i32>,
}
impl native_framework::native_device_state_framework::DeviceStateCallback
    for PowerDeviceStateListener {
    fn on_state_changed_original(&self, device_state: i32) -> Result<(), CallbackFailure> {
        {
            let mut current = self.current.lock().unwrap_or_else(|error| error.into_inner());
            if *current == device_state { return Ok(()); }
            *current = device_state;
        }
        // Commit mDeviceState before the live clock read and any failing user-activity call.
        self.power.user_activity_internal(0, self.power.clock.uptime_millis(),
            UserActivityEvent::DeviceState, 0, SYSTEM_UID)
            .map_err(|error| error.into_callback_failure())
    }
}
struct PowerHandlerExecutor(HandlerExecutor);
impl native_framework::native_device_state_framework::CallbackExecutor for PowerHandlerExecutor {
    fn execute(&self, task: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>)
        -> Result<(), CallbackFailure> {
        self.0.execute_fallible_original(task)
    }
}

impl NativePowerAuthority {
    /// Original PowerManagerService.onBootPhase(PHASE_BOOT_COMPLETED), under the same mLock.
    pub fn boot_completed(self: &Arc<Self>) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let now = self.clock.uptime_millis();
        {
            let mut state = self.state()?;
            state.boot_completed = true;
            state.dirty |= DIRTY_BOOT_COMPLETED;
        }
        // Only LOW_POWER is cleared synchronously. The eight registrations and all reads
        // belong to BackgroundThread, even when Handler.post returns false after quit.
        self.construction.settings.put_global_i32(SETTING_LOW_POWER_MODE, 0)
            .map_err(PowerError::Settings)?;
        let background = native_framework::native_background_thread::BackgroundThread::process_shared()
            .map_err(|error| PowerError::Construction(CallbackFailure::new(error)))?;
        let power = self.clone();
        match background.executor().execute_fallible(move || power.battery_saver_boot_on_bg()
            .map_err(|error| error.into_callback_failure())) {
            Ok(()) | Err(HandlerError::QueueClosed) => {},
            Err(HandlerError::CallbackFailed(error)) => return Err(PowerError::Construction(error)),
            Err(error) => return Err(PowerError::Construction(CallbackFailure::new(error))),
        }
        // SparseArray.valueAt loop is live: Notifier can reenter mLock and change groups.
        let mut index = 0;
        loop {
            let group = self.state()?.power_groups.keys().nth(index).copied();
            let Some(group) = group else { break; };
            self.user_activity_no_update(group, now, UserActivityEvent::Other, 0, SYSTEM_UID)?;
            index += 1;
        }
        self.update_power_state()?;
        if crate::native_power::quiescent::get() {
            self.sleep_power_group(DEFAULT_DISPLAY_GROUP, self.clock.uptime_millis(),
                SleepReason::Quiescent, SYSTEM_UID)?;
        }
        // Original Context cached constructor is evaluated before the new Executor/listener.
        // The Global stores the same callback; each accepted Handler message retains it.
        let manager = self.construction.context.device_state_manager()
            .map_err(PowerError::LocalService)?;
        let executor = Arc::new(PowerHandlerExecutor(HandlerExecutor::with_original_class_name(
            &self.power_handler.handler(), "android.os.Handler")));
        manager.register_callback_with_executor(Arc::new(PowerDeviceStateListener {
            power: self.clone(), current: Mutex::new(-1),
        }), executor).map_err(PowerError::LocalService)
    }

    fn battery_saver_boot_on_bg(self: &Arc<Self>) -> Result<(), PowerError> {
        use native_framework::native_content_runtime::{allocate_content_observer_id,
            ContentObserverChange, FallibleContentObserverCallback, NativeContentObserverTransport};
        // Context.getContentResolver precedes all eight registerContentObserver calls.
        let _resolver = self.construction.context.content_resolver()
            .map_err(PowerError::Environment)?;
        let observer = self.battery_saver_observer.get_or_try_init(|| {
            let inward = self.self_reference.clone();
            NativeContentObserverTransport::new_fallible_direct_rooted(
                allocate_content_observer_id(), Arc::new(move || {
                    let power = inward.upgrade().ok_or_else(|| CallbackFailure::new(
                        PowerError::NotReady("BatterySaverStateMachine observer owner")))?;
                    let callback: Arc<FallibleContentObserverCallback> =
                        Arc::new(move |change: ContentObserverChange| {
                            // ContentObserver's Collection overload delegates once per URI.
                            for _uri in change.uris {
                                let _lock = power.main_lock.enter();
                                power.battery_saver_refresh_settings_locked()
                                    .map_err(|error| error.into_callback_failure())?;
                            }
                            Ok(())
                        });
                    Ok(callback)
                }))
        }).map_err(PowerError::Settings)?.clone();
        let service = native_framework::native_content_adapter::framework_content_service()
            .map_err(PowerError::Context)?;
        let target_sdk = self.construction.context.application_target_sdk()
            .map_err(PowerError::Environment)?;
        for name in [SETTING_LOW_POWER_MODE, SETTING_LOW_POWER_MODE_STICKY,
            SETTING_LOW_POWER_TRIGGER, SETTING_AUTOMATIC_POWER_SAVE, SETTING_DYNAMIC_ENABLED,
            SETTING_DYNAMIC_THRESHOLD, SETTING_STICKY_AUTO_DISABLE, SETTING_STICKY_AUTO_DISABLE_LEVEL] {
            // Original resolver catches its checked RemoteException; false is ignored.
            // A later unchecked failure keeps all earlier registrations and the same transport.
            let _ = self.construction.settings.register_battery_saver_observer(
                &service, observer.clone(), name, target_sdk).map_err(PowerError::Settings)?;
        }
        let _lock = self.main_lock.enter();
        let sticky = self.global_bool(SETTING_LOW_POWER_MODE_STICKY, false)?;
        self.state()?.battery_saver.on_boot_completed(sticky);
        self.battery_saver_refresh_settings_locked()?;
        // This call is not folded into refreshSettings: original boot invokes doAuto again,
        // including the unchanged-settings branch and failures from the first transition.
        self.battery_saver_auto_locked()
    }

    pub(super) fn battery_saver_refresh_settings_locked(&self) -> Result<(), PowerError> {
        let settings = self.read_battery_saver_settings()?;
        let threshold_changed = self.state()?.battery_saver.settings.trigger_level
            != settings.trigger_level;
        let Some(enabled_changed) = self.state()?.battery_saver.set_settings(settings) else {
            return Ok(());
        };
        if threshold_changed {
            self.battery_saver_post_threshold_log()?;
        }
        if !self.state()?.battery_saver.settings.sticky_auto_disable_enabled {
            self.battery_saver_hide_notification(1993)?;
        }
        if enabled_changed {
            let transition = self.state()?.battery_saver.setting_enabled_changed();
            self.apply_battery_saver_transition(transition)
        } else {
            self.battery_saver_auto_locked()
        }
    }

    pub(super) fn battery_saver_auto_locked(&self) -> Result<(), PowerError> {
        let initialized = {
            let state = self.state()?;
            let saver = &state.battery_saver;
            saver.boot_completed && saver.settings_loaded && saver.battery_status_set
        };
        if !initialized { return Ok(()); }
        let transition = self.state()?.battery_saver.auto_update();
        self.apply_battery_saver_transition(transition)?;
        // The original adaptive reads occur after updateStateLocked and any callback it made.
        let last = self.state()?.battery_saver.last_adaptive_change_elapsed;
        if self.clock.elapsed_realtime_millis().wrapping_sub(last) > 24 * 60 * 60 * 1000 {
            let _ = self.battery_saver_controller.enable_adaptive(false, 12)?;
            let _ = self.battery_saver_controller.reset_adaptive_policy(12)?;
            return Ok(());
        }
        let disable_adaptive = {
            let state = self.state()?;
            state.battery_saver.powered && state.battery_saver.battery_level >= 80
        };
        if disable_adaptive {
            let _ = self.battery_saver_controller.enable_adaptive(false, 7)?;
        }
        Ok(())
    }

    fn battery_saver_post_threshold_log(&self) -> Result<(), PowerError> {
        use native_framework::native_handler_runtime::{MessageOptions, TypedEventDispatcher};
        struct LogThreshold;
        impl TypedEventDispatcher<Arc<NativePowerAuthority>> for LogThreshold {
            fn dispatch(&self, power: Arc<NativePowerAuthority>) {
                // Original Runnable reads the current field, not the value at post time.
                // Only a short Rust storage borrow is needed; Java takes no mLock here.
                let threshold = power.state.lock().unwrap_or_else(|error|
                    error.into_inner()).battery_saver.settings.trigger_level;
                let _ = native_framework::native_event_log_client::write_event_int32(27392, threshold);
            }
        }
        let background = native_framework::native_background_thread::BackgroundThread::process_shared()
            .map_err(|error| PowerError::Construction(CallbackFailure::new(error)))?;
        let handler = background.handler();
        handler.remove_callbacks(self.battery_saver_threshold_callback, None);
        let power = self.self_reference.upgrade().expect("PMS original self reference");
        match handler.typed(Arc::new(LogThreshold)).send_delayed(power, 2000, MessageOptions {
            callback_token: Some(self.battery_saver_threshold_callback), ..MessageOptions::default()
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(PowerError::Construction(error)),
            Err(error) => Err(PowerError::Construction(CallbackFailure::new(error))),
        }
    }

    pub(super) fn battery_saver_hide_notification(&self, id: i32) -> Result<(), PowerError> {
        let background = native_framework::native_background_thread::BackgroundThread::process_shared()
            .map_err(|error| PowerError::Construction(CallbackFailure::new(error)))?;
        let power = self.self_reference.upgrade().expect("PMS original self reference");
        match background.executor().execute_fallible(move || {
            let result = power.construction.context.notification_manager()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
                .and_then(|manager| {
                    let manager = manager.ok_or_else(||
                        native_framework::native_throwable_sdk::null_pointer_message(None))?;
                    manager.cancel_as_user(Some("BatterySaverStateMachine"), id, -1)
                });
            result
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(PowerError::Construction(error)),
            Err(error) => Err(PowerError::Construction(CallbackFailure::new(error))),
        }
    }
}

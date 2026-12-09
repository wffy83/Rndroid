// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! GameManagerService callbacks on the original AMS and Context registration paths.

use super::{interventions::MODE_GAME, runtime::{GameManagerRuntime, GameWork}};
use native_framework::{
    native_activity_manager_framework_client::{self as am, RawUidObserver, RawUidObserverCallbacks,
        RawUidObserverRegistrationError},
    native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
        NativeBroadcastReceiverObject, NativeRegisteredReceiver, NativeSystemActivityThread,
        ReceiverCallbackError, ReceiverRegistrationSpec},
    native_binder_death, native_binder_failure_sdk::{callback_failure_to_status, status_to_callback_failure},
    native_handler_runtime::CallbackFailure, native_intent::IntentFilter,
    native_log_output::{self as log, SYSTEM}, native_monitor_client::Monitor,
    native_throwable_sdk::{self as failure, CatchMembership},
};
use std::{collections::BTreeSet, sync::{Arc, Mutex, PoisonError}};

const TAG: &str = "GameManagerService";
const ACTION_PACKAGE_ADDED: &str = "android.intent.action.PACKAGE_ADDED";
const ACTION_PACKAGE_REMOVED: &str = "android.intent.action.PACKAGE_REMOVED";
const ACTION_SHUTDOWN: &str = "android.intent.action.ACTION_SHUTDOWN";

/// Original mForegroundGameUids; the observer holds the same service used by Binder.
struct Observer {
    work: Arc<GameWork>,
    monitor: Monitor,
    foreground: Mutex<BTreeSet<i32>>,
}

pub(super) fn register_uid_observer(work: Arc<GameWork>) -> Result<RawUidObserver, CallbackFailure> {
    let observer = RawUidObserver::new(Arc::new(Observer {
        work, monitor: Monitor::new(), foreground: Mutex::default(),
    }));
    match observer.register(1 | 2, -1, None) {
        Ok(()) => Ok(observer),
        Err(RawUidObserverRegistrationError::Lookup(status) | RawUidObserverRegistrationError::Transaction(status))
            if native_binder_death::is_remote_aidl_exception_status(&status) => {
                log::warning(SYSTEM, TAG, "Could not register UidObserver");
                Ok(observer)
            }
        Err(RawUidObserverRegistrationError::Lookup(status) | RawUidObserverRegistrationError::Transaction(status)) =>
            Err(status_to_callback_failure(status)),
        Err(RawUidObserverRegistrationError::ServiceUnavailable) => Err(failure::null_pointer_failure()),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

impl Observer {
    fn background(&self, uid: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let became_empty = {
            let mut foreground = self.foreground.lock().unwrap_or_else(PoisonError::into_inner);
            foreground.remove(&uid) && foreground.is_empty()
        };
        if became_empty {
            log::verbose(SYSTEM, TAG, "Game power mode OFF (process removed or state changed to background)");
            self.work.power_mode(MODE_GAME, false)?;
        }
        Ok(())
    }

    fn state_changed(&self, uid: i32, state: i32) -> Result<(), CallbackFailure> {
        const TRANSIENT_BACKGROUND: i32 = 8;
        let _monitor = self.monitor.enter();
        if state >= TRANSIENT_BACKGROUND { return self.background(uid); }
        let Some(packages) = self.work.packages.packages_for_uid(uid)? else { return Ok(()); };
        let user = self.work.context().registration_user_id();
        for package in packages {
            if !self.work.packages.is_game(&package, user)? { continue; }
            if self.foreground.lock().unwrap_or_else(PoisonError::into_inner).is_empty() {
                log::verbose(SYSTEM, TAG, "Game power mode ON (process state was changed to foreground)");
                self.work.power_mode(MODE_GAME, true)?;
            }
            self.foreground.lock().unwrap_or_else(PoisonError::into_inner).insert(uid);
            break;
        }
        Ok(())
    }
}

impl RawUidObserverCallbacks for Observer {
    fn on_uid_state_changed(&self, uid: i32, state: i32, _sequence: i64, _capability: i32) -> binder::Result<()> {
        self.state_changed(uid, state).map_err(callback_failure_to_status)
    }

    fn on_uid_gone(&self, uid: i32, _disabled: bool) -> binder::Result<()> {
        self.background(uid).map_err(callback_failure_to_status)
    }
}

struct PackageReceiver(Arc<GameWork>);

impl NativeBroadcastReceiver for PackageReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, pending: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> {
        let result = (|| {
            let user = pending.sending_user_id();
            if user != am::current_user_id().map_err(status_to_callback_failure)? { return Ok(()); }
            let intent = &delivery.intent;
            let package = intent.data.scheme_specific_part.as_deref().ok_or_else(failure::null_pointer_failure)?;
            if self.0.packages.game_classification(package, user)? == Some(false) { return Ok(()); }
            match intent.action.as_deref().ok_or_else(failure::null_pointer_failure)? {
                ACTION_PACKAGE_ADDED => self.0.update_configs_for_user(user, vec![package.to_owned()], true),
                ACTION_PACKAGE_REMOVED if !intent.extra_replacing.unwrap_or(false) => self.0.package_removed(package, user),
                _ => Ok(()),
            }
        })();
        match result {
            Err(error) if failure::has_catch_membership(&error, CatchMembership::NullPointer) => {
                log::error(SYSTEM, TAG, "Failed to get package name for new package");
                Ok(())
            }
            result => result.map_err(ReceiverCallbackError::from),
        }
    }
}

struct ShutdownReceiver(Arc<GameWork>);

impl NativeBroadcastReceiver for ShutdownReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _pending: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> {
        if delivery.intent.action.as_deref() == Some(ACTION_SHUTDOWN) {
            self.0.shutdown()?;
        }
        Ok(())
    }
}

impl GameManagerRuntime {
    /// Registers the original all-user package Intent filter with Context's default scheduler.
    pub fn register_package_receiver(&self, thread: &NativeSystemActivityThread)
        -> Result<NativeRegisteredReceiver, CallbackFailure> {
        let receiver = NativeBroadcastReceiverObject::new(Box::new(PackageReceiver(self.work.clone())));
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION_PACKAGE_ADDED);
        filter.add_action(ACTION_PACKAGE_REMOVED);
        filter.add_data_scheme("package");
        register(self, thread, receiver, filter, -1, "com.android.server.app.GameManagerService$3")
    }

    /// Registers ACTION_SHUTDOWN at PHASE_BOOT_COMPLETED on the same Context and Handler.
    pub fn register_shutdown_receiver(&self, thread: &NativeSystemActivityThread)
        -> Result<NativeRegisteredReceiver, CallbackFailure> {
        let receiver = NativeBroadcastReceiverObject::new(Box::new(ShutdownReceiver(self.work.clone())));
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION_SHUTDOWN);
        register(self, thread, receiver, filter, self.work.context().registration_user_id(),
            "com.android.server.app.GameManagerService$2")
    }
}

fn register(runtime: &GameManagerRuntime, thread: &NativeSystemActivityThread,
    receiver: NativeBroadcastReceiverObject, filter: IntentFilter, user_id: i32, class: &str)
    -> Result<NativeRegisteredReceiver, CallbackFailure> {
    let context = runtime.work.context();
    let registered = thread.broadcast_receiver_in_context(context, &receiver, None)
        .map_err(|error| error.into_callback_failure())?;
    let registration = ReceiverRegistrationSpec {
        filter, package_name: context.package_name(), feature_id: None,
        receiver_id: Some(format!("{class}@{}", receiver.identity_hash_code())),
        user_id, required_permission: None, flags: 0,
    };
    let _ = registered.register_filter(registration).map_err(|error| error.into_callback_failure())?;
    Ok(registered)
}

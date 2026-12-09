// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/policy/SideFpsEventHandler.java
// Copyright (C) 2021 The Android Open Source Project

//! PhoneWindowManager.init's SideFpsEventHandler constructor and retained receiver.
//!
//! A fingerprint sensor is not a prerequisite for construction: ACTION_SCREEN_OFF is
//! registered and the dismiss timeout is read unconditionally. FingerprintManager and the
//! dialog are reached only by later power/biometric callbacks.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_appops_framework_client::receiver_id_for_object;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextPowerManager,
    NativeContextFingerprintManager};
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError,
    MessageOptions, TypedEventDispatcher};
use native_framework::native_biometric_interfaces::{CallFailure,
    authenticators_callback::{BnFingerprintAuthenticatorsRegisteredCallback,
        IFingerprintAuthenticatorsRegisteredCallback, Sensors},
    state_listener::{BnBiometricStateListener, IBiometricStateListener}};
use native_framework::native_intent::IntentFilter;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

const ACTION_SCREEN_OFF: &str = "android.intent.action.SCREEN_OFF";

/// The later SideFpsToast owner supplies the real dialog; the screen-off receiver
/// cannot declare success if a displayed dialog is present but cannot be dismissed.
#[allow(dead_code)]
pub(super) trait SideFpsDialog: Send + Sync {
    fn is_showing(&self) -> bool;
    fn dismiss(&self) -> Result<(), CallbackFailure>;
}

#[allow(dead_code)]
pub(super) struct SideFpsEventHandler {
    context: NativeApplicationContext,
    handler: Handler,
    power_manager: NativeContextPowerManager,
    side_fps_ready: AtomicBool,
    biometric_state: AtomicI32,
    dismiss_dialog_timeout: AtomicI32,
    dialog: Mutex<Option<Arc<dyn SideFpsDialog>>>,
    last_power_press_time: AtomicI64,
}

struct ScreenOffReceiver {
    owner: Arc<SideFpsEventHandler>,
}

impl NativeBroadcastReceiver for ScreenOffReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        if delivery.intent.action.as_deref() != Some(ACTION_SCREEN_OFF) {
            return Ok(());
        }
        // Java has no monitor around this call. Preserve the evaluated receiver through
        // dismiss, but do not carry the Native field lock into virtual/reentrant code.
        let active = self.owner.dialog.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(active) = active {
            active.dismiss().map_err(ReceiverCallbackError::Original)?;
            // The original unconditional assignment follows successful dismiss. A
            // reentrant replacement is also cleared; a failed dismiss retains the field.
            // Retire any replaced reference after unlocking, not in the Mutex guard.
            let removed = self.owner.dialog.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(removed);
        }
        Ok(())
    }
}

struct AuthenticatorsReady {
    owner: Arc<SideFpsEventHandler>,
    manager: NativeContextFingerprintManager,
}
impl binder::Interface for AuthenticatorsReady {}
impl IFingerprintAuthenticatorsRegisteredCallback for AuthenticatorsReady {
    fn on_all_authenticators_registered(&self, _sensors: Sensors) -> Result<(), CallFailure> {
        // Original anonymous callback queries the same captured Manager, rather than
        // inferring a power-button sensor from its argument or a product property.
        if self.manager.is_powerbutton_fps().map_err(CallFailure::local)? {
            let listener = BnBiometricStateListener::new_binder(BiometricStateCallback {
                owner: self.owner.clone(), state_runnable: Mutex::new(None),
            }, binder::BinderFeatures::default());
            self.manager.register_biometric_state_listener(Some(listener))
                .map_err(CallFailure::local)?;
            self.owner.side_fps_ready.store(true, Ordering::SeqCst);
        }
        Ok(())
    }
}

struct BiometricStateCallback {
    owner: Arc<SideFpsEventHandler>,
    state_runnable: Mutex<Option<CallbackToken>>,
}
impl binder::Interface for BiometricStateCallback {}
impl IBiometricStateListener for BiometricStateCallback {
    fn on_state_changed(&self, state: i32) -> Result<(), CallFailure> {
        self.owner.log(3, &format!("onStateChanged : {state}"));
        let previous = self.state_runnable.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some(previous) = previous { self.owner.handler.remove_callbacks(previous, None); }
        if state == 0 {
            let token = CallbackToken::new();
            *self.state_runnable.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(token);
            let task = Arc::new(IdleStateRunnable { owner: self.owner.clone(), state });
            match self.owner.handler.typed(task).send_delayed((), 500,
                MessageOptions { callback_token: Some(token), ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => (), // Original postDelayed(false) is ignored.
                Err(HandlerError::CallbackFailed(original)) => return Err(CallFailure::local(original)),
                Err(error) => return Err(CallFailure::local(CallbackFailure::new(error))),
            }
            self.owner.dismiss_dialog("STATE_IDLE").map_err(CallFailure::local)?;
        } else {
            self.owner.biometric_state.store(state, Ordering::Relaxed);
        }
        Ok(())
    }
    fn on_biometric_action(&self, action: i32) -> Result<(), CallFailure> {
        self.owner.log(3, &format!("onBiometricAction {action}"));
        Ok(())
    }
    fn on_enrollments_changed(&self, _: i32, _: i32, _: bool) -> Result<(), CallFailure> {
        Ok(()) // Original BiometricStateListener base implementation is empty.
    }
}

struct IdleStateRunnable { owner: Arc<SideFpsEventHandler>, state: i32 }
impl TypedEventDispatcher<()> for IdleStateRunnable {
    fn dispatch(&self, _: ()) { self.owner.biometric_state.store(self.state, Ordering::Relaxed); }
}

impl SideFpsEventHandler {
    /// Original feature gate precedes the Context-cached FingerprintManager query.
    pub(super) fn on_fingerprint_sensor_ready(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let package = self.context.package_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        if !package.has_system_feature(Some("android.hardware.fingerprint"), 0)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
            return Ok(());
        }
        let manager = self.context.fingerprint_manager().map_err(|error| match error {
            native_framework::native_context_impl::NativeBiometricConstructionError::Framework(status) =>
                native_framework::native_binder_death::failure::status_to_callback_failure(status),
            native_framework::native_context_impl::NativeBiometricConstructionError::Original(original) => original,
            native_framework::native_context_impl::NativeBiometricConstructionError::Pending(message) =>
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message)),
        })?.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let callback = BnFingerprintAuthenticatorsRegisteredCallback::new_binder(
            AuthenticatorsReady { owner: self.clone(), manager: manager.clone() },
            binder::BinderFeatures::default());
        manager.add_authenticators_registered_callback(Some(callback))
    }
    fn log(&self, priority: i32, message: &str) {
        native_framework::native_log_println::println(priority,
            &"SideFpsEventHandler".to_utf16_vec(),
            &message.to_utf16_vec());
    }
    fn dismiss_dialog(&self, reason: &str) -> Result<(), CallbackFailure> {
        self.log(3, &format!("Dismissing dialog with reason: {reason}"));
        let dialog = self.dialog.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(dialog) = dialog {
            if dialog.is_showing() { dialog.dismiss()?; }
        }
        Ok(())
    }
    /// Original constructor order: retain arguments/default state, register the anonymous
    /// receiver on Context's default ActivityThread handler, then read the timeout. The
    /// registered receiver captures this exact owner strongly, including on partial failure.
    pub(super) fn new(context: NativeApplicationContext, handler: Handler,
        power_manager: NativeContextPowerManager, activity_thread: &NativeSystemActivityThread,
        timeout_id: u32) -> Result<Arc<Self>, String> {
        let owner = Arc::new(Self {
            context: context.clone(), handler, power_manager,
            side_fps_ready: AtomicBool::new(false), biometric_state: AtomicI32::new(0),
            dismiss_dialog_timeout: AtomicI32::new(0), dialog: Mutex::new(None),
            last_power_press_time: AtomicI64::new(0),
        });
        let receiver = NativeBroadcastReceiverObject::new(Box::new(ScreenOffReceiver {
            owner: Arc::clone(&owner),
        }));
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION_SCREEN_OFF);
        let dispatcher = activity_thread.broadcast_receiver_in_context(
            &context, &receiver, None).map_err(|error| error.to_string())?;
        let _sticky = dispatcher.register_filter(ReceiverRegistrationSpec {
            filter,
            package_name: context.package_name(),
            feature_id: None,
            receiver_id: Some(receiver_id_for_object(
                "com.android.server.policy.SideFpsEventHandler$1",
                receiver.identity_hash_code())),
            required_permission: None,
            user_id: context.registration_user_id(),
            flags: 0,
        }).map_err(|error| error.to_string())?;
        let timeout = context.context_integer(timeout_id)?;
        owner.dismiss_dialog_timeout.store(timeout, Ordering::Relaxed);
        Ok(owner)
    }
}

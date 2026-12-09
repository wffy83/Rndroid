// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/policy/keyguard/KeyguardServiceWrapper.java
// Copyright (C) 2013 The Android Open Source Project

//! Original KeyguardServiceWrapper and KeyguardStateMonitor, on the same service and Context.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{keyguard_service_delegate::StateCallback, WindowManagerFuncs};
use binder::{BinderFeatures, Interface, Strong};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_keyguard_client::{BnKeyguardStateCallback, IKeyguardService,
    IKeyguardStateCallback, IKeyguardDrawnCallback, IKeyguardExitCallback, KeyguardCallFailure};
use native_framework::native_lock_pattern_utils::LockPatternUtils;
use native_framework::{native_bundle_object::BundleReference, native_bundle_object_client::Bundle};
use native_monitor_client::Monitor;
use std::sync::{Arc, Weak, atomic::{AtomicBool, AtomicI32, Ordering}};

// RemoteException is the wrapper's sole catch. Logging borrows the producer's actual
// Throwable until the original printlns completion; other failures escape unchanged.
fn remote_result(tag: &str, result: Result<(), KeyguardCallFailure>) -> Result<(), CallbackFailure> {
    match result {
        Ok(()) => Ok(()),
        Err(error) if error.remote_exception => {
            let original = native_framework::native_throwable_sdk::borrowed_readout(&error.failure)
                .ok_or_else(|| error.failure.clone())?;
            unsafe { native_framework::native_log_output::write_exception_utf16(3, 5,
                &tag.to_utf16_vec(),
                &"Remote Exception".to_utf16_vec(), original) }
                .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
            Ok(())
        },
        Err(error) => Err(error.failure),
    }
}

struct KeyguardStateMonitor {
    is_showing: AtomicBool,
    sim_secure: AtomicBool,
    input_restricted: AtomicBool,
    trusted: AtomicBool,
    current_user: AtomicI32,
    monitor: Monitor,
    lock_pattern_utils: LockPatternUtils,
    callback: StateCallback,
}

impl KeyguardStateMonitor {
    fn new(context: &NativeApplicationContext, callback: StateCallback)
        -> Result<Arc<Self>, CallbackFailure> {
        // Original field initializers precede the constructor: LPU is then constructed
        // before ActivityManager.getCurrentUser and before publishing the Binder callback.
        let lock_pattern_utils = LockPatternUtils::new(&context.manager_outer_reference())?;
        let current_user = native_framework::native_activity_manager_framework_client::current_user_id()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        Ok(Arc::new(Self {
            is_showing: AtomicBool::new(true), sim_secure: AtomicBool::new(true),
            input_restricted: AtomicBool::new(true), trusted: AtomicBool::new(false),
            current_user: AtomicI32::new(current_user), monitor: Monitor::new(),
            lock_pattern_utils, callback,
        }))
    }

    fn set_current_user(&self, user: i32) {
        let _guard = self.monitor.enter();
        self.current_user.store(user, Ordering::SeqCst);
    }

    fn is_secure(&self, user: i32) -> Result<bool, CallbackFailure> {
        // Original LPU call is FIRST, even while the independent SIM state is true.
        Ok(native_framework::native_lock_pattern_utils::is_secure(
            &self.lock_pattern_utils, user)? || self.sim_secure.load(Ordering::SeqCst))
    }

    fn on_showing_state_changed(&self, showing: bool, user: i32) -> Result<(), CallbackFailure> {
        if user != self.current_user.load(Ordering::SeqCst) { return Ok(()); }
        self.is_showing.store(showing, Ordering::SeqCst);
        self.callback.on_showing_changed()
    }
}

// The resident monitor's inward WMS callback edge stays weak. Only this escaping Binder
// reference roots that same enclosing WMS while SystemUI retains the original callback.
struct StateMonitorBinder {
    monitor: Arc<KeyguardStateMonitor>,
    _enclosing: Arc<dyn WindowManagerFuncs>,
}
impl Interface for StateMonitorBinder {}
impl IKeyguardStateCallback for StateMonitorBinder {
    fn on_showing_state_changed(&self, showing: bool, user: i32) -> Result<(), KeyguardCallFailure> {
        self.monitor.on_showing_state_changed(showing, user).map_err(KeyguardCallFailure::local)
    }
    fn on_sim_secure_state_changed(&self, secure: bool) -> Result<(), KeyguardCallFailure> {
        self.monitor.sim_secure.store(secure, Ordering::SeqCst);
        Ok(())
    }
    fn on_input_restricted_state_changed(&self, restricted: bool) -> Result<(), KeyguardCallFailure> {
        self.monitor.input_restricted.store(restricted, Ordering::SeqCst);
        Ok(())
    }
    fn on_trusted_changed(&self, trusted: bool) -> Result<(), KeyguardCallFailure> {
        self.monitor.trusted.store(trusted, Ordering::SeqCst);
        self.monitor.callback.on_trusted_changed().map_err(KeyguardCallFailure::local)
    }
}

pub(super) struct KeyguardServiceWrapper {
    service: Strong<dyn IKeyguardService>,
    monitor: Arc<KeyguardStateMonitor>,
}

impl KeyguardServiceWrapper {
    pub(super) fn new(context: &NativeApplicationContext, service: Strong<dyn IKeyguardService>,
        funcs: Weak<dyn WindowManagerFuncs>) -> Result<Arc<Self>, CallbackFailure> {
        let monitor = KeyguardStateMonitor::new(context, StateCallback { funcs: funcs.clone() })?;
        let enclosing = funcs.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "WMS released during KeyguardStateMonitor registration")))?;
        let callback = BnKeyguardStateCallback::new_binder(StateMonitorBinder {
            monitor: Arc::clone(&monitor), _enclosing: enclosing,
        }, BinderFeatures::default());
        remote_result("KeyguardStateMonitor", service.add_state_monitor_callback(Some(callback)))?;
        Ok(Arc::new(Self { service, monitor }))
    }

    pub(super) fn is_showing(&self) -> bool { self.monitor.is_showing.load(Ordering::SeqCst) }
    pub(super) fn is_input_restricted(&self) -> bool { self.monitor.input_restricted.load(Ordering::SeqCst) }
    pub(super) fn is_trusted(&self) -> bool { self.monitor.trusted.load(Ordering::SeqCst) }
    pub(super) fn is_secure(&self, user: i32) -> Result<bool, CallbackFailure> { self.monitor.is_secure(user) }

    pub(super) fn current_user(&self) -> i32 {
        let _monitor = self.monitor.monitor.enter();
        self.monitor.current_user.load(Ordering::SeqCst)
    }

    pub(super) fn set_occluded(&self, occluded: bool, animate: bool) -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.set_occluded(occluded, animate))
    }
    pub(super) fn dismiss_for_activity(&self) -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.dismiss_without_callback())
    }
    pub(super) fn verify_unlock(&self, callback: Strong<dyn IKeyguardExitCallback>) -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.verify_unlock(Some(callback)))
    }
    pub(super) fn on_dreaming_started(&self) -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.on_dreaming_started())
    }
    pub(super) fn on_dreaming_stopped(&self) -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.on_dreaming_stopped())
    }
    // Original wrapper lifecycle retained with its not-yet-paired outer Policy caller.
    #[allow(dead_code)]
    pub(super) fn on_started_going_to_sleep(&self, reason: i32) -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.on_started_going_to_sleep(reason))
    }
    // Original wrapper lifecycle retained with its not-yet-paired outer Policy caller.
    #[allow(dead_code)]
    pub(super) fn on_finished_going_to_sleep(&self, reason: i32, camera_gesture: bool)
        -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.on_finished_going_to_sleep(reason, camera_gesture))
    }
    pub(super) fn on_started_waking_up(&self, reason: i32, camera_gesture: bool)
        -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.on_started_waking_up(reason, camera_gesture))
    }
    pub(super) fn on_finished_waking_up(&self) -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.on_finished_waking_up())
    }
    pub(super) fn on_screen_turning_on(&self, callback: Strong<dyn IKeyguardDrawnCallback>)
        -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.on_screen_turning_on(Some(callback)))
    }
    pub(super) fn on_screen_turned_on(&self) -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.on_screen_turned_on())
    }
    // Original wrapper lifecycle retained with its not-yet-paired outer Policy caller.
    #[allow(dead_code)]
    pub(super) fn on_screen_turning_off(&self) -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.on_screen_turning_off())
    }
    // Original wrapper lifecycle retained with its not-yet-paired outer Policy caller.
    #[allow(dead_code)]
    pub(super) fn on_screen_turned_off(&self) -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.on_screen_turned_off())
    }
    pub(super) fn set_keyguard_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.set_keyguard_enabled(enabled))
    }
    pub(super) fn on_system_ready(&self) -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.on_system_ready())
    }

    pub(super) fn do_keyguard_timeout(&self, options: Option<&BundleReference>) -> Result<(), CallbackFailure> {
        let user = self.current_user();
        if self.monitor.is_secure(user)? {
            self.monitor.on_showing_state_changed(true, user)?;
        }
        let options = options.map(|value| unsafe { Bundle::from_borrowed(value.as_owner_reference()) });
        remote_result("KeyguardServiceWrapper", self.service.do_keyguard_timeout(options))
    }

    pub(super) fn start_keyguard_exit_animation(&self, start_time: i64) -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.start_keyguard_exit_animation(start_time, 0))
    }
    // Original wrapper lifecycle retained with its not-yet-paired outer Policy caller.
    #[allow(dead_code)]
    pub(super) fn set_switching_user(&self, switching: bool) -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.set_switching_user(switching))
    }
    pub(super) fn set_current_user(&self, user: i32) -> Result<(), CallbackFailure> {
        self.monitor.set_current_user(user);
        remote_result("KeyguardServiceWrapper", self.service.set_current_user(user))
    }
    pub(super) fn on_boot_completed(&self) -> Result<(), CallbackFailure> {
        remote_result("KeyguardServiceWrapper", self.service.on_boot_completed())
    }
}

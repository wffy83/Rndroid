// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original KeyguardUpdateMonitor's Trust and StrongAuth inputs on SystemUI MAIN.

use super::{KeyguardUsers, SimState};
use crate::{keyguard_state_controller::KeyguardStateController, keyguard_view_mediator::KeyguardViewMediator};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, FIRST_CALL_TRANSACTION};
use binder::{BinderFeatures, Interface, SpIBinder, Status, StatusCode};
use native_binder_death::failure::{callback_failure_to_status, status_to_callback_failure};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler};
use native_locksettings_client::{BnStrongAuthTracker, IStrongAuthTracker, LockSettingsClient};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, Once, OnceLock, PoisonError, Weak};

type Result<T = ()> = std::result::Result<T, CallbackFailure>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn handler_failure(error: HandlerError) -> CallbackFailure {
    match error { HandlerError::CallbackFailed(failure) => failure, other => CallbackFailure::new(other) }
}

fn callback_caller_is_system() -> bool { native_framework_binder_client::calling_uid() == 1000 }

#[derive(Clone)]
pub(crate) struct TrustClient(SpIBinder);

impl TrustClient {
    fn get() -> Result<Self> {
        native_framework_service_manager_client::get_service("trust").map_err(CallbackFailure::new)?
            .map(Self).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn call(&self, offset: u32, write: impl FnOnce(BorrowedParcel<'_>) -> std::result::Result<(), StatusCode>)
        -> Result {
        use native_binder_death::proxy;
        let descriptor: Vec<_> = "android.app.trust.ITrustManager".encode_utf16().collect();
        let reply = proxy::transact_with_descriptor(&self.0, &descriptor, FIRST_CALL_TRANSACTION + offset,
            0, true, write).map_err(status_to_callback_failure)?;
        let parcel = reply.parcel.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        proxy::read_exception(parcel.borrowed_ref()).map_err(status_to_callback_failure)
    }

    pub(crate) fn report_unlock_attempt(&self, user: i32, matched: bool, timeout_ms: i32) -> Result {
        self.call(0, |mut parcel| { parcel.write(&matched)?; parcel.write(&user) })?;
        if !matched && timeout_ms > 0 {
            self.call(3, |mut parcel| { parcel.write(&timeout_ms)?; parcel.write(&user) })?;
        }
        Ok(())
    }

    pub(crate) fn report_keyguard_showing_changed(&self) -> Result { self.call(7, |_| Ok(())) }

    pub(crate) fn lock_profile(&self, user: i32) -> Result {
        self.call(8, |mut parcel| { parcel.write(&user)?; parcel.write(&true) })
    }

    fn set_listener(&self, listener: &SpIBinder, register: bool) -> Result {
        self.call(if register { 5 } else { 6 }, |mut parcel| parcel.write(listener))
    }
}

enum Change {
    Trust { user: i32, enabled: bool },
    Managed { user: i32, managed: bool },
    StrongAuth { user: i32, flags: i32 },
    NonStrongBiometric { user: i32, allowed: bool },
}

struct Dispatch(Weak<KeyguardUpdateMonitor>);
impl TypedEventDispatcher<Change> for Dispatch {
    fn dispatch(&self, change: Change) {
        self.try_dispatch(change).expect("KeyguardUpdateMonitor MAIN dispatch failed");
    }

    fn try_dispatch(&self, change: Change) -> Result {
        match self.0.upgrade() { Some(owner) => owner.handle(change), None => Ok(()) }
    }
}

struct TrustListener(Weak<KeyguardUpdateMonitor>);
impl Remotable for TrustListener {
    fn get_descriptor() -> &'static str { "android.app.trust.ITrustListener" }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe { CLASS = Some(InterfaceClass::new::<Binder<Self>>()); });
        // INIT synchronizes publication of the process-local immutable Binder class.
        unsafe { CLASS.expect("Keyguard TrustListener Binder class initialized") }
    }

    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> std::result::Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }

    fn on_transact(&self, code: u32, data: &BorrowedParcel<'_>, _: &mut BorrowedParcel<'_>)
        -> std::result::Result<(), StatusCode> {
        if !callback_caller_is_system() { return Err(StatusCode::PERMISSION_DENIED); }
        let change = match code.checked_sub(FIRST_CALL_TRANSACTION) {
            Some(0) => { let _: i32 = data.read()?; None }
            Some(1) => {
                let enabled: bool = data.read()?;
                let _: bool = data.read()?; // newlyUnlocked
                let user = data.read()?;
                let _: i32 = data.read()?; // trust flags
                let _: Option<Vec<String>> = data.read()?;
                Some(Change::Trust { user, enabled })
            }
            Some(2) => {
                let managed = data.read()?;
                Some(Change::Managed { user: data.read()?, managed })
            }
            Some(4) => { let _: bool = data.read()?; let _: i32 = data.read()?; None }
            _ => return Err(StatusCode::UNKNOWN_TRANSACTION),
        };
        if data.get_data_position() != data.get_data_size() { return Err(StatusCode::BAD_VALUE); }
        if let (Some(owner), Some(change)) = (self.0.upgrade(), change) {
            owner.send(change).map_err(|failure| {
                native_log_output::warning(native_log_output::MAIN, "KeyguardUpdateMonitor",
                    &format!("Unable to queue Trust change: {failure}"));
                StatusCode::FAILED_TRANSACTION
            })?;
        }
        Ok(())
    }
}

struct StrongAuthListener(Weak<KeyguardUpdateMonitor>);
impl Interface for StrongAuthListener {}
impl IStrongAuthTracker for StrongAuthListener {
    fn onStrongAuthRequiredChanged(&self, flags: i32, user: i32) -> binder::Result<()> {
        self.send(Change::StrongAuth { user, flags })
    }

    fn onIsNonStrongBiometricAllowedChanged(&self, allowed: bool, user: i32) -> binder::Result<()> {
        self.send(Change::NonStrongBiometric { user, allowed })
    }
}

impl StrongAuthListener {
    fn send(&self, message: Change) -> binder::Result<()> {
        if !callback_caller_is_system() { return Err(Status::from(StatusCode::PERMISSION_DENIED)); }
        match self.0.upgrade() {
            Some(owner) => owner.send(message).map_err(callback_failure_to_status),
            None => Ok(()),
        }
    }
}

struct Subscriptions {
    trust: TrustClient,
    trust_listener: SpIBinder,
    lock_settings: LockSettingsClient,
    strong_auth_listener: SpIBinder,
    strong_auth_registered: bool,
}

impl Drop for Subscriptions {
    fn drop(&mut self) {
        if self.strong_auth_registered {
            if let Err(error) = self.lock_settings.unregister_strong_auth_tracker(self.strong_auth_listener.clone()) {
                native_log_output::warning(native_log_output::MAIN, "KeyguardUpdateMonitor",
                    &format!("Unable to unregister the StrongAuth listener: {error}"));
            }
        }
        if let Err(error) = self.trust.set_listener(&self.trust_listener, false) {
            native_log_output::warning(native_log_output::MAIN, "KeyguardUpdateMonitor",
                &format!("Unable to unregister the Trust listener: {error}"));
        }
    }
}

#[derive(Default)]
struct UserSecurity {
    trusted: bool,
    managed: bool,
    strong_auth: Option<i32>,
    non_strong_biometric_allowed: Option<bool>,
}

#[derive(Default)]
struct State {
    users: BTreeMap<i32, UserSecurity>,
    mediator: Weak<KeyguardViewMediator>,
    controller: Weak<KeyguardStateController>,
}

pub(crate) struct KeyguardUpdateMonitor {
    handler: TypedHandler<Change>,
    state: Mutex<State>,
    users: Arc<KeyguardUsers>,
    sim: Arc<SimState>,
    subscriptions: OnceLock<Subscriptions>,
}

impl KeyguardUpdateMonitor {
    pub(crate) fn new_for_basic_keyguard(handler: &Handler,
        users: Arc<KeyguardUsers>, sim: Arc<SimState>) -> Result<Arc<Self>> {
        let monitor = Arc::new_cyclic(|same| Self { handler: handler.typed(Arc::new(Dispatch(same.clone()))),
            state: Mutex::new(State::default()), users, sim, subscriptions: OnceLock::new() });
        let trust = TrustClient::get()?;
        let lock_settings = LockSettingsClient::get_service().map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let trust_listener = Binder::new(TrustListener(Arc::downgrade(&monitor))).as_binder();
        let strong_auth_listener = BnStrongAuthTracker::new_binder(StrongAuthListener(Arc::downgrade(&monitor)),
            BinderFeatures::default()).as_binder();
        trust.set_listener(&trust_listener, true)?;
        let mut subscriptions = Subscriptions { trust, trust_listener, lock_settings, strong_auth_listener,
            strong_auth_registered: false };
        subscriptions.lock_settings.register_strong_auth_tracker(subscriptions.strong_auth_listener.clone())
            .map_err(status_to_callback_failure)?;
        subscriptions.strong_auth_registered = true;
        assert!(monitor.subscriptions.set(subscriptions).is_ok());
        Ok(monitor)
    }

    fn subscriptions(&self) -> &Subscriptions {
        self.subscriptions.get().expect("constructed KeyguardUpdateMonitor")
    }

    pub(crate) fn trust(&self) -> &TrustClient { &self.subscriptions().trust }

    pub(crate) fn register_mediator_callback(&self, mediator: Weak<KeyguardViewMediator>) {
        lock(&self.state).mediator = mediator;
    }

    pub(crate) fn register_state_callback(&self, controller: Weak<KeyguardStateController>) {
        lock(&self.state).controller = controller;
    }

    fn send(&self, change: Change) -> Result {
        self.handler.send(change, MessageOptions::default()).map_err(handler_failure)
    }

    fn handle(&self, change: Change) -> Result {
        let (user, trust_changed, mediator, controller) = {
            let mut state = lock(&self.state);
            let (user, trust_changed) = match change {
                Change::Trust { user, enabled } => { state.users.entry(user).or_default().trusted = enabled; (user, true) }
                Change::Managed { user, managed } => { state.users.entry(user).or_default().managed = managed; (user, true) }
                Change::StrongAuth { user, flags } => { state.users.entry(user).or_default().strong_auth = Some(flags); (user, false) }
                Change::NonStrongBiometric { user, allowed } => {
                    state.users.entry(user).or_default().non_strong_biometric_allowed = Some(allowed);
                    (user, false)
                }
            };
            (user, trust_changed, state.mediator.upgrade(), state.controller.upgrade())
        };
        if self.users.selected().user != user { return Ok(()); }
        if let Some(controller) = controller {
            if trust_changed { controller.on_trust_changed()?; } else { controller.on_security_changed()?; }
        }
        if trust_changed {
            if let Some(mediator) = mediator { mediator.on_trust_changed(user)?; }
        }
        Ok(())
    }

    pub(crate) fn trust_is_managed(&self, user: i32) -> bool {
        !self.sim.is_pin_secure() && lock(&self.state).users.get(&user).is_some_and(|security| security.managed)
    }

    pub(crate) fn user_has_trust(&self, user: i32) -> bool {
        !self.sim.is_pin_secure() && lock(&self.state).users.get(&user).is_some_and(|security| security.trusted)
    }

    pub(crate) fn can_skip_bouncer(&self, user: i32) -> Result<bool> {
        if !self.user_has_trust(user) { return Ok(false); }
        // The authority read also closes the interval before MAIN processes a new StrongAuth callback.
        Ok(self.subscriptions().lock_settings.get_strong_auth_for_user(user)
            .map_err(status_to_callback_failure)? == 0)
    }

    pub(crate) fn biometric_unlock_allowed(&self, strong: bool) -> Result<bool> {
        const ALLOWING_BIOMETRIC: i32 = 0x004 | 0x100;
        let user = self.users.selected().user;
        let cached = lock(&self.state).users.get(&user).and_then(|state| state.strong_auth);
        let flags = match cached {
            Some(flags) => flags,
            None => self.subscriptions().lock_settings.get_strong_auth_for_user(user)
                .map_err(status_to_callback_failure)?,
        };
        let non_strong_allowed = lock(&self.state).users.get(&user)
            .and_then(|state| state.non_strong_biometric_allowed).unwrap_or(true);
        Ok(flags & !ALLOWING_BIOMETRIC == 0 && (strong || non_strong_allowed))
    }
}

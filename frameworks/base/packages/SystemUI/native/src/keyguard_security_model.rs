// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original KeyguardSecurityModel and the SIM-before-device credential policy.
use crate::{
    keyguard_pin_view::PinViewEffects,
    keyguard_update_monitor::{KeyguardUpdateMonitor, KeyguardUsers, SimState, UserSession, SIM_PIN_REQUIRED, SIM_PUK_REQUIRED},
    keyguard_view_mediator::KeyguardViewMediator,
    reference_component_providers::ReferenceSysUIProviders,
};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, DevicePolicyManager, Error as ContextError};
use native_handler_runtime::CallbackFailure;
use native_lock_pattern_utils_constructor::LockPatternUtils;
use std::sync::{Arc, Weak};

type Result<T = ()> = std::result::Result<T, CallbackFailure>;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum SecurityMode { None, Pattern, Pin, Password, SimPin, SimPuk }

pub(crate) struct KeyguardSecurityModel {
    puk_screen_available: bool,
    lock_pattern: Arc<LockPatternUtils>,
    sim: Arc<SimState>,
}

impl KeyguardSecurityModel {
    pub(crate) fn new(context: &Context, lock_pattern: Arc<LockPatternUtils>,
        sim: Arc<SimState>,
    ) -> Result<Arc<Self>> {
        let resources = context.context_resources()
            .map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let config = resources.named_identifier("config_enable_puk_unlock_screen", "bool", "android")
            .map_err(|error| error.into_callback_failure())?;
        let puk_screen_available = resources.boolean(config)
            .map_err(|error| error.into_callback_failure())?;
        Ok(Arc::new(Self { puk_screen_available, lock_pattern, sim }))
    }

    pub(crate) fn mode(&self, user: i32) -> Result<SecurityMode> {
        if self.puk_screen_available
            && self.sim.next_subscription(SIM_PUK_REQUIRED) >= 0
        {
            return Ok(SecurityMode::SimPuk);
        }
        if self.sim.next_subscription(SIM_PIN_REQUIRED) >= 0 {
            return Ok(SecurityMode::SimPin);
        }
        let quality = self.lock_pattern.active_password_quality(user)?;
        match quality {
            0 => Ok(SecurityMode::None),
            0x10000 => Ok(SecurityMode::Pattern),
            0x20000 | 0x30000 => Ok(SecurityMode::Pin),
            0x40000 | 0x50000 | 0x60000 | 0x80000 => Ok(SecurityMode::Password),
            _ => Err(native_throwable_sdk::illegal_state_message(
                Some(&format!("Unknown security quality:{quality}").encode_utf16().collect::<Vec<_>>()))),
        }
    }
}

/// The basic primary bouncer's original security callback. It finishes only through the
/// actual Mediator after the foreground session, security mode and secondary policy agree.
pub(crate) struct CredentialCallback {
    component: Weak<ReferenceSysUIProviders>,
    context: InwardApplicationContext,
    users: Arc<KeyguardUsers>,
    security: Arc<KeyguardSecurityModel>,
    monitor: Arc<KeyguardUpdateMonitor>,
}

impl CredentialCallback {
    pub(crate) fn new(component: &Arc<ReferenceSysUIProviders>, context: InwardApplicationContext,
        users: Arc<KeyguardUsers>, security: Arc<KeyguardSecurityModel>,
        monitor: Arc<KeyguardUpdateMonitor>) -> Arc<Self> {
        Arc::new(Self { component: Arc::downgrade(component), context, users, security, monitor })
    }

    fn mediator(&self) -> Result<Arc<KeyguardViewMediator>> {
        let component = self.component.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        component.keyguard_draw_mediator()?.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn finish(&self, session: UserSession, expected: SecurityMode) -> Result<bool> {
        if self.users.for_authentication() != Some(session) || self.security.mode(session.user)? != expected {
            return Ok(false);
        }
        if device_policy(&self.context)?.is_secondary_lockscreen_enabled(session.user)
            .map_err(ContextError::into_callback_failure)? {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Keyguard requires the administrator secondary lockscreen".encode_utf16().collect::<Vec<_>>())));
        }
        self.mediator()?.keyguard_done(session)
    }
}

impl PinViewEffects for CredentialCallback {
    fn try_dismiss_without_credential(&self, session: UserSession, mode: SecurityMode) -> Result<bool> {
        if self.users.for_authentication() != Some(session) {
            return Ok(false);
        }
        if mode == SecurityMode::None || self.monitor.can_skip_bouncer(session.user)? {
            return self.finish(session, mode);
        }
        Ok(false)
    }

    fn on_user_input(&self) -> Result { self.mediator()?.user_activity() }

    fn report_unlock_attempt(&self, user: i32, matched: bool, timeout_ms: i32) -> Result {
        device_policy(&self.context)?.report_password_attempt(user, matched)
            .map_err(ContextError::into_callback_failure)?;
        self.monitor.trust().report_unlock_attempt(user, matched, timeout_ms)
    }

    fn dismiss(&self, session: UserSession) -> Result<bool> { self.finish(session, SecurityMode::Pin) }
}

pub(crate) fn device_policy(context: &InwardApplicationContext) -> Result<DevicePolicyManager> {
    let source = context.rooted()?;
    Context::from_borrowed(source.as_abi()).device_policy_manager()
        .map_err(ContextError::into_callback_failure)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SystemUI KeyguardStateControllerImpl, on the SystemUI MAIN looper.
use crate::dump_manager::{DumpManager, Dumpable};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::{CallbackFailure, Handler};
use native_lock_pattern_utils_constructor::LockPatternUtils;
use crate::keyguard_update_monitor::{KeyguardUpdateMonitor, KeyguardUsers};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

type Result<T> = std::result::Result<T, CallbackFailure>;
const TAG_APP: u64 = 1 << 12;

/// This reader belongs to KeyguardUnlockAnimationController, including swipe-to-unlock.
pub(crate) trait SurfaceBehind: Send + Sync {
    fn is_animating_between_keyguard_and_surface_behind(&self) -> Result<bool>;
}

/// Original callback methods with default empty bodies.
pub(crate) trait Callback: Send + Sync {
    fn on_showing_changed(&self) -> Result<()> { Ok(()) }
    fn on_unlocked_changed(&self) -> Result<()> { Ok(()) }
    fn on_fading_away_changed(&self) -> Result<()> { Ok(()) }
    fn on_going_away_changed(&self) -> Result<()> { Ok(()) }
    fn on_bouncer_showing_changed(&self) -> Result<()> { Ok(()) }
    fn on_dismiss_amount_changed(&self) -> Result<()> { Ok(()) }
    fn on_launch_transition_fading_away_changed(&self) -> Result<()> { Ok(()) }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SecurityState {
    pub secure: bool,
    pub can_dismiss: bool,
    pub trust_managed: bool,
    pub trusted: bool,
    pub face_auth_enabled: bool,
}

/// Copied UI state only, read under the original owner's state lock.
#[derive(Clone, Copy, Default)]
pub(crate) struct State {
    pub showing: bool,
    pub occluded: bool,
    pub bouncer_showing: bool,
    pub fading_away: bool,
    pub fading_delay: i64,
    pub fading_duration: i64,
    pub going_away: bool,
    pub launch_transition_fading: bool,
    pub dismiss_amount: f32,
    pub dismissing_from_touch: bool,
    pub flinging_to_dismiss: bool,
    pub flinging_during_swipe: bool,
    pub snapping_back: bool,
    pub security: SecurityState,
}

#[derive(Default)]
struct Fields {
    state: State,
    callbacks: Vec<Arc<dyn Callback>>,
}

pub(crate) struct KeyguardStateController {
    context: InwardApplicationContext,
    handler: Handler,
    monitor: Arc<KeyguardUpdateMonitor>,
    lock_pattern: Arc<LockPatternUtils>,
    users: Arc<KeyguardUsers>,
    surface_behind: Arc<dyn SurfaceBehind>,
    fields: Mutex<Fields>,
}

impl Dumpable for KeyguardStateController {}

impl KeyguardStateController {
    pub(crate) fn new(context: InwardApplicationContext, handler: Handler,
        monitor: Arc<KeyguardUpdateMonitor>, lock_pattern: Arc<LockPatternUtils>,
        users: Arc<KeyguardUsers>,
        surface_behind: Arc<dyn SurfaceBehind>, dumps: &DumpManager) -> Result<Arc<Self>> {
        let controller = Arc::new(Self { context, handler, monitor, lock_pattern, surface_behind,
            users, fields: Mutex::new(Fields::default()) });
        controller.monitor.register_state_callback(Arc::downgrade(&controller));
        dumps.register_dumpable("KeyguardStateControllerImpl", controller.clone())?;
        controller.update(true)?;
        Ok(controller)
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn check_main(&self) -> Result<()> {
        if self.handler.is_current_thread() {
            Ok(())
        } else {
            Err(native_throwable_sdk::illegal_state_message(Some(
                &"Keyguard state must be published on MAIN".encode_utf16().collect::<Vec<_>>())))
        }
    }

    pub(crate) fn state(&self) -> State { self.fields().state }

    pub(crate) fn add_callback(&self, callback: Arc<dyn Callback>) -> Result<()> {
        self.check_main()?;
        let mut fields = self.fields();
        if !fields.callbacks.iter().any(|registered| Arc::ptr_eq(registered, &callback)) {
            fields.callbacks.push(callback);
        }
        Ok(())
    }

    pub(crate) fn remove_callback(&self, callback: &Arc<dyn Callback>) -> Result<()> {
        self.check_main()?;
        let removed = {
            let mut fields = self.fields();
            fields.callbacks.iter().position(|registered| Arc::ptr_eq(registered, callback))
                .map(|index| fields.callbacks.remove(index))
        };
        drop(removed);
        Ok(())
    }

    fn dispatch(&self, notify: impl Fn(&dyn Callback) -> Result<()>) -> Result<()> {
        // Callers can remove themselves or change state while receiving a callback.
        let callbacks = self.fields().callbacks.clone();
        for callback in callbacks {
            notify(callback.as_ref())?;
        }
        Ok(())
    }

    pub(crate) fn notify_showing(&self, showing: bool, occluded: bool) -> Result<()> {
        self.check_main()?;
        {
            let mut fields = self.fields();
            if (fields.state.showing, fields.state.occluded) == (showing, occluded) { return Ok(()); }
            fields.state.showing = showing;
            fields.state.occluded = occluded;
        }
        self.dispatch(|callback| callback.on_showing_changed())?;
        self.notify_dismiss_amount(if showing { 0.0 } else { 1.0 }, false)
    }

    pub(crate) fn notify_dismiss_amount(&self, amount: f32, from_touch: bool) -> Result<()> {
        self.check_main()?;
        {
            let mut fields = self.fields();
            fields.state.dismiss_amount = amount;
            fields.state.dismissing_from_touch = from_touch;
        }
        self.dispatch(|callback| callback.on_dismiss_amount_changed())
    }

    pub(crate) fn notify_fling_start(&self, to_dismiss: bool) -> Result<()> {
        self.check_main()?;
        let mut fields = self.fields();
        fields.state.flinging_to_dismiss = to_dismiss;
        fields.state.flinging_during_swipe = to_dismiss && fields.state.dismissing_from_touch;
        fields.state.snapping_back = !to_dismiss;
        Ok(())
    }

    pub(crate) fn notify_fling_end(&self) -> Result<()> {
        self.check_main()?;
        let mut fields = self.fields();
        fields.state.flinging_to_dismiss = false;
        fields.state.flinging_during_swipe = false;
        fields.state.snapping_back = false;
        Ok(())
    }

    pub(crate) fn notify_going_away(&self, going_away: bool) -> Result<()> {
        self.change(|state| &mut state.going_away, going_away, Some("keyguardGoingAway"),
            |callback| callback.on_going_away_changed())
    }

    pub(crate) fn notify_bouncer_showing(&self, showing: bool) -> Result<()> {
        self.change(|state| &mut state.bouncer_showing, showing, None,
            |callback| callback.on_bouncer_showing_changed())
    }

    pub(crate) fn notify_fading_away(&self, delay: i64, duration: i64) -> Result<()> {
        self.check_main()?;
        {
            let mut fields = self.fields();
            fields.state.fading_delay = delay;
            fields.state.fading_duration = duration;
        }
        self.set_fading_away(true)
    }

    fn set_fading_away(&self, fading: bool) -> Result<()> {
        self.change(|state| &mut state.fading_away, fading, Some("keyguardFadingAway"),
            |callback| callback.on_fading_away_changed())
    }

    pub(crate) fn done_fading(&self) -> Result<()> {
        self.notify_going_away(false)?;
        self.set_fading_away(false)
    }

    pub(crate) fn going_to_full_shade_delay(&self) -> i64 {
        let state = self.state();
        state.fading_delay.wrapping_add(state.fading_duration)
    }

    pub(crate) fn set_launch_transition_fading(&self, fading: bool) -> Result<()> {
        self.check_main()?;
        self.fields().state.launch_transition_fading = fading;
        self.dispatch(|callback| callback.on_launch_transition_fading_away_changed())
    }

    fn change(&self, field: impl FnOnce(&mut State) -> &mut bool, value: bool, trace: Option<&str>,
        notify: impl Fn(&dyn Callback) -> Result<()>) -> Result<()> {
        self.check_main()?;
        {
            let mut fields = self.fields();
            let field = field(&mut fields.state);
            if *field == value { return Ok(()); }
            if let Some(name) = trace {
                native_trace_client::trace_counter(TAG_APP, Some(name), i64::from(value));
            }
            *field = value;
        }
        self.dispatch(notify)
    }

    pub(crate) fn rotation_allowed(&self) -> Result<bool> {
        if native_system_properties_read_sdk::get_boolean("lockscreen.rot_override", false)? {
            return Ok(true);
        }
        let source = self.context.rooted()?;
        let resources = Context::from_borrowed(source.as_abi()).context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        resources.boolean(crate::status_bar_content_insets_provider::ids::LOCKSCREEN_ROTATION)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
    }

    pub(crate) fn animating_surface_behind(&self) -> Result<bool> {
        self.surface_behind.is_animating_between_keyguard_and_surface_behind()
    }

    pub(crate) fn on_security_changed(&self) -> Result<()> {
        self.update(false)
    }

    pub(crate) fn on_trust_changed(&self) -> Result<()> {
        self.update(false)?;
        self.dispatch(|callback| callback.on_showing_changed())
    }

    pub(crate) fn on_biometric_authenticated(&self, strong: bool) -> Result<()> {
        if self.monitor.biometric_unlock_allowed(strong)? {
            self.update(false)?;
        }
        Ok(())
    }

    fn update(&self, always: bool) -> Result<()> {
        self.check_main()?;
        let user = self.users.selected().user;
        let secure = self.lock_pattern.is_secure(user)?;
        let security = SecurityState {
            secure,
            can_dismiss: !secure || self.monitor.can_skip_bouncer(user)?,
            trust_managed: self.monitor.trust_is_managed(user),
            trusted: self.monitor.user_has_trust(user),
            // The basic Keyguard graph leaves FaceManager and its authentication callbacks deferred.
            face_auth_enabled: false,
        };
        {
            let mut fields = self.fields();
            if !always && fields.state.security == security { return Ok(()); }
            fields.state.security = security;
        }
        self.dispatch(|callback| callback.on_unlocked_changed())
    }
}

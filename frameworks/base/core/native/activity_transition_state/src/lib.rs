// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityTransitionState.java
// Copyright (C) 2014 The Android Open Source Project

//! Original ActivityTransitionState's per-Activity state and null-coordinator lifecycle.
//! A non-null coordinator is not replaced by an animation/no-op port.
use native_application_abi::LocalFieldValue;
use native_handler_runtime::CallbackFailure;
use std::sync::Mutex;

/// Null transition references and the original first coordinator key.
pub struct ActivityTransitionState {
    state: Mutex<State>,
}

struct State {
    pending_exit_names: Option<Vec<Vec<u16>>>,
    exiting_from: Option<Vec<Vec<u16>>>,
    exiting_to: Option<Vec<Vec<u16>>>,
    exiting_to_view: Option<Vec<LocalFieldValue>>,
    called_exit_coordinator: Option<LocalFieldValue>,
    return_exit_coordinator: Option<LocalFieldValue>,
    enter_transition_coordinator: Option<LocalFieldValue>,
    enter_activity_options: Option<crate::native_activity_options::ActivityOptionsReference>,
    has_exited: bool,
    #[allow(dead_code)] // Original postpone/start-postponed transition state; the nonnull path is unpaired.
    is_enter_postponed: bool,
    // No weak-reference table is allocated until addExitTransitionCoordinator needs it.
    exit_transition_coordinators: Option<LocalFieldValue>,
    #[allow(dead_code)] // Retain the original next key for the unpaired coordinator insertion.
    exit_transition_coordinators_key: i32,
    is_enter_triggered: bool,
}

impl ActivityTransitionState {
    /// Original saveState over this Activity's actual coordinator/name fields.
    /// The selected null fields do not create names, views or a coordinator.
    pub fn save_state(&self, _bundle: &crate::native_bundle_object::BundleReference) -> Result<(), CallbackFailure> {
        let fields = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if fields.pending_exit_names.is_none() && fields.enter_transition_coordinator.is_some() {
            return Err(boundary("EnterTransitionCoordinator.isReturning/getPendingExitSharedElementNames"));
        }
        if fields.pending_exit_names.is_some() || fields.exiting_from.is_some() {
            return Err(boundary("ActivityTransitionState shared-element name ArrayList saved state"));
        }
        Ok(())
    }
    /// ActivityTransitionState.java42–110: no Window access, coordinator or animation starts.
    #[allow(clippy::new_without_default)] // Activity owns this original explicit state constructor.
    pub fn new() -> Self {
        Self { state: Mutex::new(State { pending_exit_names: None, exiting_from: None, exiting_to: None,
            exiting_to_view: None, called_exit_coordinator: None, return_exit_coordinator: None,
            enter_transition_coordinator: None, enter_activity_options: None, has_exited: false,
            is_enter_postponed: false, exit_transition_coordinators: None,
            exit_transition_coordinators_key: 1, is_enter_triggered: false }) }
    }

    /// Original readState's live coordinator predicates and three ordered Bundle
    /// reads. A null Bundle touches no fields; absent names are actual getter results.
    pub fn read_state(&self, bundle: Option<&crate::native_bundle_object::BundleReference>)
        -> Result<(), CallbackFailure> {
        let Some(bundle) = bundle else { return Ok(()); };
        let has_enter = self.state.lock().unwrap_or_else(|error| error.into_inner())
            .enter_transition_coordinator.is_some();
        if has_enter { return Err(boundary("EnterTransitionCoordinator.isReturning restoration predicate")); }
        let names = bundle.get_string_array_list("android:pendingExitSharedElements")?;
        let previous = std::mem::replace(&mut self.state.lock().unwrap_or_else(|error| error.into_inner())
            .pending_exit_names, names);
        drop(previous);
        let has_enter = self.state.lock().unwrap_or_else(|error| error.into_inner())
            .enter_transition_coordinator.is_some();
        if !has_enter {
            let from = bundle.get_string_array_list("android:exitingMappedFrom")?;
            let previous = std::mem::replace(&mut self.state.lock().unwrap_or_else(|error| error.into_inner())
                .exiting_from, from);
            drop(previous);
            let to = bundle.get_string_array_list("android:exitingMappedTo")?;
            let previous = std::mem::replace(&mut self.state.lock().unwrap_or_else(|error| error.into_inner())
                .exiting_to, to);
            drop(previous);
        }
        Ok(())
    }

    /// Original setEnterActivityOptions always realizes the actual Decor before testing
    /// feature/nullable options. Basic Home options are not a Decor-skipping shortcut.
    /// # Safety
    /// window and its actual Context callbacks are invoked on their original calling owner.
    pub unsafe fn set_enter_activity_options(&self, window: Option<&crate::native_phone_window::PhoneWindow>,
        options: Option<crate::native_activity_options::ActivityOptionsReference>)
        -> Result<(), CallbackFailure> {
        let Some(window) = window else { return Ok(()); };
        let _decor = window.get_decor_view()?;
        if !window.window().has_feature(13) { return Ok(()); }
        let Some(options) = options else { return Ok(()); };
        {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if state.enter_activity_options.is_some() || state.enter_transition_coordinator.is_some() {
                return Ok(());
            }
        }
        if options.animation_type() != 5 { return Ok(()); }
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.enter_activity_options = Some(options);
            state.is_enter_triggered = false;
        }
        // Only a real scene-transition producer reaches the next original isReturning
        // getter. No made-up returning flag or coordinator substitutes this conditional
        // receiver; the already-assigned same options remain after an escaping failure.
        Err(boundary("scene ActivityOptions.isReturning/onActivityReenter"))
    }

    /// Original enterReady short-circuits on the actual null constructor field. A real
    /// enter-options branch preserves its two writes before reading shared-element data.
    pub fn enter_ready(&self) -> Result<(), CallbackFailure> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.enter_activity_options.is_none() || state.is_enter_triggered { return Ok(()); }
        state.is_enter_triggered = true;
        state.has_exited = false;
        drop(state);
        Err(boundary("scene ActivityOptions shared elements/EnterTransitionCoordinator"))
    }

    /// Original onResume's first operand short-circuits at the genuine constructor state.
    /// Do not query Activity.isTopOfTask when mEnterTransitionCoordinator is null. The two
    /// restore helpers are evaluated in order and retain a failing coordinator's old field.
    pub fn on_resume(&self) -> Result<(), CallbackFailure> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.enter_transition_coordinator.is_some() {
            return Err(boundary("EnterTransitionCoordinator/isTopOfTask resume branch"));
        }
        if state.called_exit_coordinator.is_some() {
            return Err(boundary("ExitTransitionCoordinator.resetViews"));
        }
        // restoreReenteringViews first checks the same still-null enter coordinator.
        // It does not clear exiting-name fields merely because no coordinator exists.
        Ok(())
    }

    /// Original onStop: restoreExitedViews, enter.stop then field=null, return.stop then
    /// field=null. No view/coordinator is created by the genuine null branches.
    pub fn on_stop(&self) -> Result<(), CallbackFailure> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.called_exit_coordinator.is_some() {
            return Err(boundary("ExitTransitionCoordinator.resetViews"));
        }
        if state.enter_transition_coordinator.is_some() {
            return Err(boundary("EnterTransitionCoordinator.getPendingExitNames/stop"));
        }
        if state.return_exit_coordinator.is_some() {
            return Err(boundary("ExitTransitionCoordinator.stop"));
        }
        Ok(())
    }

    /// Original startExitBackTransition: getPendingExitNames is the field, else the enter
    /// coordinator's names. Both null, or an existing called-exit coordinator, return false
    /// so Activity.finishAfterTransition calls finish(). A return transition is unpaired.
    pub fn start_exit_back_transition(&self) -> Result<bool, CallbackFailure> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.pending_exit_names.is_none() && state.enter_transition_coordinator.is_some() {
            return Err(boundary("EnterTransitionCoordinator.getPendingExitSharedElementNames"));
        }
        if state.pending_exit_names.is_none() || state.called_exit_coordinator.is_some() {
            return Ok(false);
        }
        Err(boundary("ActivityTransitionState return ExitTransitionCoordinator"))
    }

    /// Explicit clear releases the original coordinator/options fields, not the native peer
    /// or unrelated Activity lifecycle. Release occurs after the short Rust field borrow.
    pub fn clear(&self) {
        let removed = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            (state.pending_exit_names.take(), state.exiting_from.take(), state.exiting_to.take(),
                state.exiting_to_view.take(), state.called_exit_coordinator.take(),
                state.enter_transition_coordinator.take(), state.enter_activity_options.take(),
                state.exit_transition_coordinators.take())
        };
        drop(removed);
    }
}

#[derive(Debug)]
struct TransitionBoundary(&'static str);
impl std::fmt::Display for TransitionBoundary {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Native Activity transition lacks the actual {} receiver", self.0)
    }
}
impl std::error::Error for TransitionBoundary {}
fn boundary(method: &'static str) -> CallbackFailure { CallbackFailure::new(TransitionBoundary(method)) }

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/policy/PhoneWindow.java
// Copyright (C) 2006 The Android Open Source Project

//! The installDecor transition suffix over PhoneWindow's original fields.
use super::PhoneWindow;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::styleables as r;
use crate::native_transition::{Transition, TransitionManager};
use std::sync::{Arc, Mutex};

// PhoneWindow.USE_DEFAULT_TRANSITION is a single, empty TransitionSet. It is
// separate from TransitionManager's class-wide AutoTransition.
static USE_DEFAULT_TRANSITION: Mutex<Option<Arc<Transition>>> = Mutex::new(None);
pub(super) fn use_default_transition() -> Arc<Transition> {
    let mut value = USE_DEFAULT_TRANSITION.lock().unwrap_or_else(|error| error.into_inner());
    value.get_or_insert_with(Transition::empty_set).clone()
}

impl PhoneWindow {
    pub(super) unsafe fn install_transitions(&self, no_transition: u32)
        -> Result<(), CallbackFailure> {
        let context = self.context.upgrade().ok_or_else(||
            CallbackFailure::new(super::ReleasedPhoneWindowOwner))?;
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).transition_manager.is_none() {
            let resource = self.window.with_window_style(&context, |array|
                array.get_resource_id_classified(r::WINDOW_WINDOWCONTENTTRANSITIONMANAGER, 0))?;
            if resource != 0 {
                return Err(super::window_unpaired("TransitionInflater.inflateTransitionManager(nonzero resource)"));
            }
            let manager = Arc::new(TransitionManager::new());
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).transition_manager = Some(manager);
        }
        for at in 0..8 {
            let (current, index, use_default) = {
                let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
                match at {
                    0 => (fields.enter_transition.clone(), r::WINDOW_WINDOWENTERTRANSITION, false),
                    1 => (fields.return_transition.clone(), r::WINDOW_WINDOWRETURNTRANSITION, true),
                    2 => (fields.exit_transition.clone(), r::WINDOW_WINDOWEXITTRANSITION, false),
                    3 => (fields.reenter_transition.clone(), r::WINDOW_WINDOWREENTERTRANSITION, true),
                    4 => (fields.shared_element_enter_transition.clone(), r::WINDOW_WINDOWSHAREDELEMENTENTERTRANSITION, false),
                    5 => (fields.shared_element_return_transition.clone(), r::WINDOW_WINDOWSHAREDELEMENTRETURNTRANSITION, true),
                    6 => (fields.shared_element_exit_transition.clone(), r::WINDOW_WINDOWSHAREDELEMENTEXITTRANSITION, false),
                    7 => (fields.shared_element_reenter_transition.clone(), r::WINDOW_WINDOWSHAREDELEMENTREENTERTRANSITION, true),
                    _ => unreachable!("the original eight fields"),
                }
            };
            let default = use_default.then(use_default_transition);
            let same_default = match (&current, &default) {
                (None, None) => true,
                (Some(current), Some(default)) => Arc::ptr_eq(current, default),
                _ => false,
            };
            let value = if !same_default { current } else {
                let id = self.window.with_window_style(&context, |array|
                    array.get_resource_id_classified(index, -1))?;
                if id == -1 || id as u32 == no_transition { default } else {
                    let transition = crate::native_transition::inflate_transition(context.as_ref(), id as u32)?;
                    if transition.as_ref().and_then(|transition| transition.transition_count()) == Some(0) {
                        None
                    } else { transition }
                }
            };
            let old = {
                let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
                let slot = match at {
                    0 => &mut fields.enter_transition,
                    1 => &mut fields.return_transition,
                    2 => &mut fields.exit_transition,
                    3 => &mut fields.reenter_transition,
                    4 => &mut fields.shared_element_enter_transition,
                    5 => &mut fields.shared_element_return_transition,
                    6 => &mut fields.shared_element_exit_transition,
                    7 => &mut fields.shared_element_reenter_transition,
                    _ => unreachable!("the original eight fields"),
                };
                std::mem::replace(slot, value)
            };
            drop(old);
        }
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).allow_enter_transition_overlap.is_none() {
            let value = self.window.with_window_style(&context, |array|
                array.get_boolean_classified(r::WINDOW_WINDOWALLOWENTERTRANSITIONOVERLAP, true))?;
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).allow_enter_transition_overlap = Some(value);
        }
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).allow_return_transition_overlap.is_none() {
            let value = self.window.with_window_style(&context, |array|
                array.get_boolean_classified(r::WINDOW_WINDOWALLOWRETURNTRANSITIONOVERLAP, true))?;
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).allow_return_transition_overlap = Some(value);
        }
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).background_fade_duration_millis < 0 {
            let value = self.window.with_window_style(&context, |array|
                array.get_integer(r::WINDOW_WINDOWTRANSITIONBACKGROUNDFADEDURATION, 300))?;
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).background_fade_duration_millis = value as i64;
        }
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).shared_elements_use_overlay.is_none() {
            let value = self.window.with_window_style(&context, |array|
                array.get_boolean_classified(r::WINDOW_WINDOWSHAREDELEMENTSUSEOVERLAY, true))?;
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).shared_elements_use_overlay = Some(value);
        }
        Ok(())
    }
}

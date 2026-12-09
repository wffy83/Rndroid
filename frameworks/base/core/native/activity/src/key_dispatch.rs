// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Activity Window.Callback and its KeyEvent.Callback dispatch.
use crate::native_activity::{ActivityBaseReference, ActivityCallbackReference};
use native_handler_runtime::CallbackFailure;
use crate::native_key_event::{Callback, KeyEvent};
use std::sync::{PoisonError, atomic::Ordering};

const KEYCODE_BACK: i32 = 4;
const KEYCODE_MENU: i32 = 82;
const KEYCODE_TAB: i32 = 61;
const ECLAIR: i32 = 5;
const DEFAULT_KEYS_DISABLE: i32 = 0;
const DEFAULT_KEYS_SHORTCUT: i32 = 2;

struct ActivityKeyCallback(ActivityCallbackReference);

impl Callback for ActivityKeyCallback {
    unsafe fn on_key_down(&self, _: i32, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        self.0.on_key_down(event)
    }

    unsafe fn on_key_up(&self, _: i32, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        self.0.on_key_up(event)
    }

    unsafe fn on_key_long_press(&self, _: i32, _: &KeyEvent) -> Result<bool, CallbackFailure> {
        Ok(false)
    }

    unsafe fn on_key_multiple(&self, _: i32, _: i32, _: &KeyEvent) -> Result<bool, CallbackFailure> {
        Ok(false)
    }
}

impl ActivityBaseReference {
    /// Original Activity.dispatchKeyEvent superclass, invoking its actual Window and callback.
    /// # Safety
    /// Caller keeps this Activity, its actual APP receiver and the event on their original owner.
    pub unsafe fn super_dispatch_key_event(&self, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        let callback = self.paired_callback()?;
        callback.on_user_interaction()?;
        if event.key_code() == KEYCODE_MENU {
            if let Some(bar) = self.action_bar() {
                if unsafe { bar.on_menu_key_event(event)? } { return Ok(true); }
            }
        }
        let window = callback.get_window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let phone = crate::native_phone_window::PhoneWindow::binding_from_sdk_reference(window.as_reference())?;
        let phone = phone.borrow_on_owner();
        if phone.super_dispatch_key_event(event)? { return Ok(true); }
        let view = match self.decor()? {
            Some(decor) => decor,
            None => phone.get_decor_view()?,
        };
        let dispatcher = view.view().key_dispatcher_state();
        event.dispatch(&ActivityKeyCallback(callback), dispatcher.as_deref(),
            Some(self.0.key_dispatch_identity))
    }

    /// Original Activity.dispatchKeyShortcutEvent hierarchy and callback order.
    /// # Safety
    /// Same Activity, Window and input event on their original UI owner.
    pub(crate) unsafe fn super_dispatch_key_shortcut_event(&self, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        let callback = self.paired_callback()?;
        callback.on_user_interaction()?;
        let window = callback.get_window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let phone = crate::native_phone_window::PhoneWindow::binding_from_sdk_reference(window.as_reference())?;
        if phone.borrow_on_owner().super_dispatch_key_shortcut_event(event)? { return Ok(true); }
        callback.on_key_shortcut(event.key_code(), event)
    }

    /// Original Activity.onKeyShortcut delegates to the installed ActionBar.
    /// # Safety
    /// Same Activity and borrowed KeyEvent on their original UI owner.
    pub(crate) unsafe fn super_on_key_shortcut(&self, key_code: i32, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        match self.get_action_bar()? {
            Some(bar) => bar.on_key_shortcut(key_code, event),
            None => Ok(false),
        }
    }

    /// Original Activity.onKeyDown superclass, including its Back tracking policy.
    /// # Safety
    /// Same original Activity and KeyEvent on MAIN through possible legacy Back dispatch.
    pub unsafe fn super_on_key_down(&self, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        if event.key_code() == KEYCODE_BACK {
            if self.application_target_sdk()? >= ECLAIR { event.start_tracking(); }
            else { self.paired_callback()?.on_back_pressed()?; }
            return Ok(true);
        }
        let mode = self.0.default_key_mode.load(Ordering::Relaxed);
        if mode == DEFAULT_KEYS_DISABLE { return Ok(false); }
        if mode == DEFAULT_KEYS_SHORTCUT {
            let window = self.paired_callback()?.get_window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let phone = crate::native_phone_window::PhoneWindow::binding_from_sdk_reference(window.as_reference())?;
            return unsafe { phone.borrow_on_owner().perform_options_panel_shortcut(event) };
        }
        if event.key_code() == KEYCODE_TAB { return Ok(false); }
        if event.repeat_count() != 0 || event.is_system() {
            self.clear_default_key_text()?;
            return Ok(false);
        }
        Err(unpaired("Activity default key mode text and search dispatch"))
    }

    /// Original Activity.onKeyUp superclass, respecting the registered predictive Back callback.
    /// # Safety
    /// Same original Activity and KeyEvent on MAIN through possible legacy Back dispatch.
    pub unsafe fn super_on_key_up(&self, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        if self.application_target_sdk()? < ECLAIR || event.key_code() != KEYCODE_BACK
            || !event.is_tracking() || event.is_canceled() { return Ok(false); }
        if self.0.destroy_fields.lock().unwrap_or_else(PoisonError::into_inner)
            .default_back_callback.is_some() { return Ok(false); }
        self.paired_callback()?.on_back_pressed()?;
        Ok(true)
    }
}

fn unpaired(method: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, method))
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ExtendedEditText retains the original main-thread controller allocations.
use crate::all_apps::search::all_apps_search_bar_controller::AllAppsSearchBarController as Controller;
use native_handler_runtime::CallbackFailure;
use native_view_client::View;
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}};

pub struct ExtendedEditText {
    listeners: RefCell<Vec<Rc<Controller>>>,
    listener_modifications: Cell<u64>,
    force_disable_suggestions: Cell<bool>, back: RefCell<Option<Rc<Controller>>>,
    activity: Weak<crate::launcher::Launcher>,
}
impl ExtendedEditText {
    /// Original instance initializers run after the real EditText super returns.
    /// This is the ExtendedEditText subobject of AppsSearchContainerLayout.
    /// That owner retains its one self-owned controller before registering
    /// any listener alias; synchronous dispatch also retains the actual View.
    /// No independent listener publisher or extra field acceptance is needed.
    pub fn new(activity: Weak<crate::launcher::Launcher>) -> Self {
        Self { listeners: RefCell::new(Vec::new()), listener_modifications: Cell::new(0),
            force_disable_suggestions: Cell::new(false), back: RefCell::new(None), activity }
    }
    pub fn set_back_key_listener(&self, listener: Option<Rc<Controller>>) -> Result<(), CallbackFailure> {
        // The original owner still holds this same controller independently of
        // its back/focus aliases. Retire the replaced alias outside RefCell.
        let old = self.back.replace(listener);
        drop(old);
        Ok(())
    }
    pub fn change_focus_listener(&self, value: &Rc<Controller>, add: bool) -> Result<(), CallbackFailure> {
        let mut listeners = self.listeners.borrow_mut();
        let index = listeners.iter().position(|listener| Rc::ptr_eq(listener, value));
        let retired = match (add, index) {
            (true, None) => {
                listeners.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                listeners.push(value.clone());
                None
            }
            (false, Some(index)) => Some(listeners.remove(index)),
            _ => return Ok(()),
        };
        self.listener_modifications.set(self.listener_modifications.get().wrapping_add(1));
        drop(listeners);
        drop(retired);
        Ok(())
    }
    pub fn reset(&self, view: &View) -> Result<(), CallbackFailure> {
        let text = native_text_view_client::TextView::original_text(view, false)?;
        if text.map(|text| text.length()).transpose()?.unwrap_or(0) != 0 {
            native_text_view_client::TextView::set_text(view, Some(&[]))?;
        }
        Ok(())
    }
    pub fn hide_keyboard(&self, view: &View) -> Result<(), CallbackFailure> {
        let context = view.context()?;
        let launcher = crate::views::activity_context::lookup_launcher(Some(&context), &self.activity)?;
        crate::views::activity_context::hide_keyboard(&launcher)?;
        view.clear_focus()
    }
    /// Original ExtendedEditText.onKeyPreIme: Back release propagates to the listener.
    /// Handles the original KeyEvent during this UI pre-IME dispatch.
    pub fn on_key_pre_ime(&self, view: &View, code: i32,
        event: native_key_event_client::BorrowedKeyEvent<'_>)
        -> Result<bool, CallbackFailure> {
        const KEYCODE_BACK: i32 = 4;
        const ACTION_UP: i32 = 1;
        let (action, _) = event.action_and_code()?;
        if code == KEYCODE_BACK && action == ACTION_UP {
            let text = native_text_view_client::TextView::original_text(view, false)?;
            if text.map(|text| text.length()).transpose()?.unwrap_or(0) == 0 {
                self.hide_keyboard(view)?;
            }
            let listener = self.back.borrow().clone();
            return match listener { Some(listener) => listener.on_back_key(), None => Ok(false) };
        }
        view.super_on_key_pre_ime(code, event)
    }
    pub fn force_disable_suggestions(&self, value: bool) { self.force_disable_suggestions.set(value); }
    pub fn focus_changed(&self, focused: bool) -> Result<(), CallbackFailure> {
        let modification = self.listener_modifications.get();
        let count = self.listeners.borrow().len();
        for index in 0..count {
            if modification != self.listener_modifications.get() {
                return Err(native_throwable_sdk::concurrent_modification_failure());
            }
            let listener = self.listeners.borrow()[index].clone();
            listener.focus_changed(focused)?;
        }
        Ok(())
    }
}

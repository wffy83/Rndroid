// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/AlertDialog.java
// Copyright (C) 2007 The Android Open Source Project

//! Original AlertDialog constructor and its real AlertController superclass calls.
use crate::native_alert_controller::AlertController;
use crate::native_dialog::{Dialog, DialogObject, DialogReference};
use native_handler_runtime::CallbackFailure;
use crate::native_view::ViewReference;
use crate::native_window::{DefaultFeatureResources, WindowContext};
use crate::native_window_manager_impl::WindowManagerImpl;
use std::{cell::RefCell, rc::Rc, sync::Arc};

/// Actual AlertDialog superclass fields inside the same concrete Dialog allocation.
pub struct AlertDialog { dialog: Dialog, alert: RefCell<Option<Rc<AlertController>>> }
impl AlertDialog {
    /// Original explicit resolved-theme constructor prefix. AppError supplies
    /// its actual nonzero style; no system theme or alternative Context is made.
    /// # Safety
    /// Actual Dialog constructor Looper (including UiThread), same Context/source
    /// and implementation code through all virtual calls and failure release RETURN.
    pub unsafe fn new_before_bind(base: Arc<dyn WindowContext>, theme: u32,
        ids: &DefaultFeatureResources,
        get_manager: impl FnOnce() -> Result<Option<Arc<WindowManagerImpl>>, CallbackFailure>)
        -> Result<Self, CallbackFailure> {
        let mut getter = Some(get_manager);
        Self::new_before_bind_borrowed(base, theme, ids,
            &mut || getter.take().expect("original manager lookup occurs at most once")())
    }
    /// Same original constructor body resident in its Framework owner; only
    /// the borrowed original Context lookup is invoked in the caller's code.
    /// # Safety
    /// Same original Dialog/Context/UI owner and independent source through RETURN.
    #[inline(never)]
    pub unsafe fn new_before_bind_borrowed(base: Arc<dyn WindowContext>, theme: u32,
        ids: &DefaultFeatureResources,
        get_manager: &mut dyn FnMut() -> Result<Option<Arc<WindowManagerImpl>>, CallbackFailure>)
        -> Result<Self, CallbackFailure> {
        Ok(Self { dialog: Dialog::new_with_resolved_theme_borrowed(base, theme, ids, get_manager)?,
            alert: RefCell::new(None) })
    }
    /// Completes Alert's body only AFTER the original Dialog constructor tail.
    /// A failed controller leaves all earlier Window/theme/Handler prefix intact.
    /// # Safety
    /// Reference is the bound SAME actual most-derived Dialog on its original owner.
    pub unsafe fn finish_constructor(&self, reference: &DialogReference) -> Result<(), CallbackFailure> {
        self.dialog.phone_window().always_read_close_on_touch_attr();
        let controller = AlertController::create(self.dialog.context().clone(),
            self.dialog.phone_window().clone(), reference)?;
        let previous = self.alert.replace(Some(controller.clone()));
        drop(previous);
        Ok(())
    }
    /// SAME Dialog superclass; no second base receiver or token is issued.
    pub fn dialog(&self) -> &Dialog { &self.dialog }
    pub(crate) fn controller(&self) -> Result<Rc<AlertController>, CallbackFailure> {
        self.alert.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original AlertDialog.onCreate: Dialog superclass, then installContent.
    /// # Safety
    /// Same original concrete Dialog/Window/UI owner and complete source.
    pub unsafe fn on_create(&self) -> Result<(), CallbackFailure> {
        self.dialog.on_create()?;
        self.controller()?.install_content()
    }
    /// Original inherited onStart superclass.
    /// # Safety
    /// Same actual owner/source through all Window/back callbacks.
    pub unsafe fn on_start(&self) -> Result<(), CallbackFailure> { self.dialog.on_start() }
    /// Original inherited onStop superclass.
    /// # Safety
    /// Same actual owner/source through unregister and release RETURN.
    pub unsafe fn on_stop(&self) -> Result<(), CallbackFailure> { self.dialog.on_stop() }
    /// Selected getString/plain CharSequence path, preserving all original UTF-16
    /// units and sharing the SAME native String with the controller/TextView.
    /// # Safety
    /// Same actual Dialog/UI owner and complete source through Window/Text callbacks.
    pub unsafe fn set_title(&self, title: Option<Vec<u16>>) -> Result<(), CallbackFailure> {
        let units = title.map(Arc::new);
        let text = units.as_ref().map(|value| crate::native_spannable::PlainText::from_value(value.clone()));
        self.dialog.set_title(units.as_ref().map(|value| value.as_slice()))?;
        self.controller()?.set_title(text, units.as_ref().map(|value| value.as_slice()))
    }
    /// Original Dialog.findViewById delegates to this SAME Window hierarchy.
    /// # Safety
    /// Same actual Dialog/UI owner; the Window may install its original Decor.
    pub unsafe fn find_view_by_id(&self, id: i32) -> Result<Option<ViewReference>, CallbackFailure> {
        self.dialog.find_view_by_id(id)
    }
    /// Original Alert onKeyDown tests its actual ScrollView before Dialog.super.
    /// # Safety
    /// Same retained UI receiver/event/source through callbacks.
    pub unsafe fn on_key_down(&self, code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        if self.controller()?.on_key(event)? { return Ok(true); }
        self.dialog.on_key_down(code, event)
    }
    /// Original Alert onKeyUp tests its actual ScrollView before Dialog.super.
    /// # Safety
    /// Same retained UI receiver/event/source through callbacks.
    pub unsafe fn on_key_up(&self, code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        if self.controller()?.on_key(event)? { return Ok(true); }
        self.dialog.on_key_up(code, event)
    }
}

impl DialogObject for AlertDialog {
    fn dialog(&self) -> &Dialog { self.dialog() }
    fn declaration_name(&self) -> &'static str { "android.app.AlertDialog" }
    fn on_window_focus_changed(&self, _focused: bool) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_create(&self) -> Result<(), CallbackFailure> { unsafe { self.on_create() } }
    unsafe fn on_start(&self) -> Result<(), CallbackFailure> { unsafe { self.on_start() } }
    unsafe fn on_stop(&self) -> Result<(), CallbackFailure> { unsafe { self.on_stop() } }
    unsafe fn on_key_down(&self, code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        unsafe { self.on_key_down(code, event) }
    }
    unsafe fn on_key_up(&self, code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        unsafe { self.on_key_up(code, event) }
    }
}

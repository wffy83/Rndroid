// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/ContextMenuBuilder.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original DecorView context menu presentation for its PhoneWindow.
use super::{unpaired, DecorView};
use crate::{
    native_dialog::DialogReference,
    native_menu::{show_menu_dialog, Callback, MenuBuilder, MenuItem, MenuPopupHelper, PresenterCallback},
    native_view::ViewReference,
    native_window::Window,
};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::styleables as r;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

type PhoneFields = super::super::Fields;
type Result<T> = std::result::Result<T, CallbackFailure>;
const FEATURE_CONTEXT_MENU: i32 = 6;

pub(in crate::native_phone_window) enum ContextMenuPresentation {
    Popup(Arc<MenuPopupHelper>),
    Dialog(DialogReference),
}

impl ContextMenuPresentation {
    pub(in crate::native_phone_window) unsafe fn dismiss(&self) -> Result<()> {
        match self {
            Self::Popup(popup) => unsafe { popup.dismiss() },
            Self::Dialog(dialog) => dialog.dismiss(),
        }
    }
}

impl DecorView {
    pub(super) unsafe fn show_child_context_menu(
        &self, child: Option<&ViewReference>, point: Option<[f32; 2]>,
    ) -> Result<bool> {
        let phone = lock(&self.fields).phone_window_fields.upgrade()
            .ok_or_else(|| unpaired("released PhoneWindow context menu fields"))?;
        let helper = lock(&phone).context_menu_helper.take();
        if let Some(helper) = helper { unsafe { helper.dismiss()? }; }
        // Dismissal can synchronously close the current menu through its presenter.
        // Read the surviving builder only after those callbacks have returned.
        let (menu, callback) = {
            let fields = lock(&phone);
            (fields.context_menu.clone(), fields.context_menu_callback.clone())
        };
        let window = self.window()?;
        let context = self.view().context().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let callback = callback.unwrap_or_else(|| {
            let callback = Arc::new_cyclic(|same| ContextMenuCallback {
                same: same.clone(), window: Arc::downgrade(&window), phone: Arc::downgrade(&phone),
            });
            lock(&phone).context_menu_callback = Some(callback.clone());
            callback
        });
        let menu = match menu {
            Some(menu) => {
                menu.clear_all()?;
                menu
            }
            None => {
                let menu = unsafe { MenuBuilder::new_context_menu(context.clone())? };
                menu.set_callback(Some(callback.clone()));
                lock(&phone).context_menu = Some(menu.clone());
                menu
            }
        };
        let point = point.filter(|[x, y]| !x.is_nan() && !y.is_nan());
        let dialog_token = if point.is_none() {
            child.ok_or_else(native_throwable_sdk::null_pointer_failure)?.view().window_token()
        } else {
            None
        };
        if let Some(child) = child {
            unsafe { crate::native_view::create_context_menu(child, &menu)? };
        }
        if menu.visible_item_count()? == 0 { return Ok(false); }
        let _ = crate::native_event_log_client::write_event_int32(50001, 1);
        lock(&phone).show_context_submenu_dialog = point.is_none();
        let helper = if let Some([x, y]) = point {
            let popup = MenuPopupHelper::new(context, menu, child, false, [r::CONTEXTPOPUPMENUSTYLE, 0]);
            let offsets = [x, y].map(|value| (value + 0.5).floor() as i32);
            popup.set_callback(Some(callback));
            if !unsafe { popup.try_show(Some(offsets))? } {
                return Err(native_throwable_sdk::illegal_state_message(Some(
                    crate::native_view::declaration_name!("MenuPopupHelper cannot be used without an anchor"),
                )));
            }
            ContextMenuPresentation::Popup(popup)
        } else {
            ContextMenuPresentation::Dialog(unsafe {
                show_menu_dialog(menu, &window, dialog_token, Some(callback))?
            })
        };
        let retired = lock(&phone).context_menu_helper.replace(helper);
        drop(retired);
        Ok(true)
    }
}

pub(in crate::native_phone_window) struct ContextMenuCallback {
    same: Weak<Self>,
    window: Weak<Window>,
    phone: Weak<Mutex<PhoneFields>>,
}

impl Callback for ContextMenuCallback {
    fn item_selected(&self, _menu: &MenuBuilder, item: &Arc<MenuItem>) -> Result<bool> {
        let Some(window) = self.window.upgrade().filter(|window| !window.is_destroyed()) else { return Ok(false); };
        let Some(callback) = window.callback()? else { return Ok(false); };
        callback.owner().menu_item_selected(FEATURE_CONTEXT_MENU, item)
    }

    fn mode_changed(&self, _menu: &MenuBuilder) -> Result<()> { Ok(()) }
}

impl PresenterCallback for ContextMenuCallback {
    fn menu_closed(&self, menu: &MenuBuilder, all: bool) -> Result<()> {
        if let Some(window) = self.window.upgrade().filter(|window| !window.is_destroyed()) {
            if let Some(callback) = window.callback()? {
                let root = menu.root()?;
                if !std::ptr::eq(root.as_ref(), menu) {
                    callback.owner().panel_closed(FEATURE_CONTEXT_MENU, Some(&root))?;
                }
                if all {
                    callback.owner().panel_closed(FEATURE_CONTEXT_MENU, Some(menu))?;
                }
            }
        }
        if all {
            if let Some(phone) = self.phone.upgrade() {
                let (retired_menu, helper, submenu) = {
                    let mut fields = lock(&phone);
                    let root = fields.context_menu.as_ref().is_some_and(|root| std::ptr::eq(root.as_ref(), menu));
                    if root {
                        (fields.context_menu.take(), fields.context_menu_helper.take(), fields.context_menu_submenu.take())
                    } else {
                        (None, None, fields.context_menu_submenu.take())
                    }
                };
                drop(retired_menu);
                if let Some(helper) = helper { unsafe { helper.dismiss()? }; }
                if let Some(submenu) = submenu { submenu.dismiss()?; }
            }
        }
        Ok(())
    }

    fn submenu_opened(&self, menu: Option<&MenuBuilder>) -> Result<bool> {
        let Some(menu) = menu else { return Ok(false); };
        let callback = self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        menu.set_callback(Some(callback));
        let Some(phone) = self.phone.upgrade() else { return Ok(false); };
        if !lock(&phone).show_context_submenu_dialog { return Ok(false); }
        let window = self.window.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let helper = unsafe { show_menu_dialog(menu.own_reference()?, &window, None, None)? };
        let retired = lock(&phone).context_menu_submenu.replace(helper);
        if let Some(retired) = retired { retired.dismiss()?; }
        Ok(true)
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

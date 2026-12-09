// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/MenuDialogHelper.java
//   Copyright (C) 2006 The Android Open Source Project

//! MenuDialogHelper uses the original AlertDialog, ListMenuPresenter adapter and MenuBuilder.
use super::{list_presenter::ListMenuPresenter, popup::lock, MenuBuilder, Presenter, PresenterCallback, Result};
use crate::{
    native_alert_controller::resources as r,
    native_alert_dialog::AlertDialog,
    native_dialog::{Dialog, DialogBinding, DialogReference},
    native_key_event::KeyEvent,
    native_window::{DefaultFeatureResources, Window},
};
use binder::SpIBinder;
use native_handler_runtime::ObjectToken;
use std::{rc::Rc, sync::{Arc, atomic::Ordering::Relaxed}};

const TYPE_APPLICATION_ATTACHED_DIALOG: i32 = 1003;
const FLAG_ALT_FOCUSABLE_IM: i32 = 0x0002_0000;
const KEYCODE_BACK: i32 = 4;
const KEYCODE_MENU: i32 = 82;

struct MenuDialogHelper {
    /// Presented menu / strong / row and shortcut dispatch / last Dialog listener or pending dismiss.
    menu: Arc<MenuBuilder>,
    /// This AlertDialog / weak backedge / dismiss and key events / dismissal or retirement.
    dialog: DialogBinding,
    /// Original callback / strong / close and submenu notification / helper release.
    callback: Option<Arc<dyn PresenterCallback>>,
    key_target: ObjectToken,
}

pub(crate) unsafe fn show_menu_dialog(menu: Arc<MenuBuilder>, window: &Arc<Window>, token: Option<SpIBinder>,
    callback: Option<Arc<dyn PresenterCallback>>) -> Result<DialogReference> {
    let window_source = window.reference(None)?;
    let theme = unsafe { menu.context().view_theme()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let value = crate::native_framework_resources::AssetManagerValue::default();
    unsafe { crate::native_system_resources::resolve_theme_attribute(&theme, r::ALERT_DIALOG_THEME, &value, true)? };
    let theme = unsafe { value.with_fields(|fields| fields.resource_id as u32) };
    let ids = DefaultFeatureResources {
        options_panel: r::DEFAULT_WINDOW_FEATURE_OPTIONS_PANEL,
        context_menu: r::DEFAULT_WINDOW_FEATURE_CONTEXT_MENU,
    };
    let alert = Rc::new(unsafe { AlertDialog::new_before_bind(window_source.context_owner(), theme, &ids,
        || Ok(window.window_manager_owner()))? });
    let dialog = unsafe { Dialog::bind(alert.clone(), || window.window_manager_owner()
        .ok_or_else(native_throwable_sdk::null_pointer_failure))? };
    unsafe { alert.finish_constructor(&dialog)? };
    let content = alert.controller()?;
    let helper = Arc::new(MenuDialogHelper {
        menu: menu.clone(), dialog: dialog.inward_binding(),
        callback, key_target: ObjectToken::new(),
    });
    let presenter = unsafe { ListMenuPresenter::from_context(window, alert.dialog().context().as_ref(),
        r::LIST_MENU_ITEM_LAYOUT, helper.clone())? };
    let registration: Arc<dyn Presenter> = presenter.clone();
    menu.add_presenter(&registration, menu.context())?;
    let adapter = presenter.list_adapter()?;
    let click = {
        let helper = Arc::downgrade(&helper);
        let presenter = Arc::downgrade(&presenter);
        Arc::new(move |_: &crate::native_view::ViewReference, _: Option<&crate::native_view::ViewReference>, position, _| {
            let helper = helper.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let presenter = presenter.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let dialog = helper.dialog.rooted()?;
            let item = presenter.item(position)?;
            unsafe { helper.menu.perform_item_action(Some(item), None, 0)? };
            dialog.dismiss()
        })
    };
    unsafe { content.prepare_list(adapter, click, None)? };
    if let Some(header) = menu.header_view() {
        content.prepare_header(Some(header), None);
    } else {
        content.prepare_header(None, menu.header_icon());
        let title = menu.header_title();
        let units = title.as_ref().map(|title| title.rooted().text().string_value()).transpose()?;
        unsafe { content.set_title(title, units.as_deref().map(Vec::as_slice))? };
    }
    alert.dialog().set_canceled_on_touch_outside(true);
    let key_helper = helper.clone();
    alert.dialog().set_key_listener(Arc::new(move |event| unsafe { key_helper.on_key(event) }));
    let dismiss_menu = menu.clone();
    alert.dialog().set_dismiss_listener(Arc::new(move || presenter.close_menu(&dismiss_menu, true)));
    let target = alert.dialog().window();
    let attributes = target.attributes_reference();
    let params = attributes.attributes();
    params.window_type.store(TYPE_APPLICATION_ATTACHED_DIALOG, Relaxed);
    if let Some(token) = token {
        *lock(&params.token) = Some(token);
    }
    params.flags.fetch_or(FLAG_ALT_FOCUSABLE_IM, Relaxed);
    unsafe { alert.dialog().show()? };
    Ok(dialog)
}

impl MenuDialogHelper {
    unsafe fn on_key(&self, event: &KeyEvent) -> Result<bool> {
        let code = event.key_code();
        let start = event.action() == 0 && event.repeat_count() == 0;
        let finish = event.action() == 1 && !event.is_canceled();
        if matches!(code, KEYCODE_MENU | KEYCODE_BACK) && (start || finish) {
            let dialog = self.dialog.rooted()?;
            let phone = unsafe { dialog.borrow_on_owner() }.phone_window();
            let decor = unsafe { phone.get_decor_view()? };
            if let Some(state) = decor.view().key_dispatcher_state() {
                if start {
                    state.start_tracking(event, Some(self.key_target))?;
                    return Ok(true);
                }
                if state.is_tracking(event) {
                    self.menu.close(true)?;
                    dialog.dismiss()?;
                    return Ok(true);
                }
            }
        }
        unsafe { self.menu.perform_shortcut(code, event, 0) }
    }
}

impl PresenterCallback for MenuDialogHelper {
    fn menu_closed(&self, menu: &MenuBuilder, all: bool) -> Result<()> {
        if all || std::ptr::eq(menu, self.menu.as_ref()) {
            if let Ok(dialog) = self.dialog.rooted() { dialog.dismiss()?; }
        }
        if let Some(callback) = &self.callback { callback.menu_closed(menu, all)?; }
        Ok(())
    }

    fn submenu_opened(&self, menu: Option<&MenuBuilder>) -> Result<bool> {
        self.callback.as_ref().map_or(Ok(false), |callback| callback.submenu_opened(menu))
    }
}

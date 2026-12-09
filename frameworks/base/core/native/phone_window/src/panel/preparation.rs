// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/policy/PhoneWindow.java
//   Copyright (C) 2006 The Android Open Source Project

//! PhoneWindow's original preparePanel and the menu callback it registers.
use super::{lock, PanelFeatureState, Result};
use crate::{
    native_input_event::InputEvent,
    native_key_event::KeyEvent,
    native_menu::{key_character_map, Callback, MenuBuilder, MenuItem, PresenterCallback},
    native_phone_window::{PhoneOwnerBinding, PhonePayloadBinding, PhoneWindow, ReleasedPhoneWindowOwner,
        material_decor_toolbar},
    native_view::ViewBinding,
};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

impl PhonePayloadBinding {
    /// Use the same constructor-issued PhoneWindow on the current event owner.
    pub(in crate::native_phone_window) unsafe fn with_panel_owner<T>(
        &self, call: impl FnOnce(&PhoneWindow) -> Result<T>,
    ) -> Result<T> {
        let expired = || CallbackFailure::new(ReleasedPhoneWindowOwner);
        match &self.fields.binding {
            PhoneOwnerBinding::Main(binding) => {
                let phone = binding.rooted().ok_or_else(expired)?;
                call(unsafe { phone.borrow_on_owner() })
            }
            PhoneOwnerBinding::Looper(binding) => {
                let phone = binding.rooted().ok_or_else(expired)?;
                call(unsafe { phone.borrow_on_owner() })
            }
        }
    }
}

impl PhoneWindow {
    pub(super) unsafe fn prepare_panel(&self, panel: &Arc<PanelFeatureState>, event: Option<&KeyEvent>) -> Result<bool> {
        if self.window.is_destroyed() { return Ok(false); }
        if lock(&panel.0).prepared { return Ok(true); }
        let previous = lock(&self.fields).prepared_panel.clone();
        if let Some(previous) = previous.filter(|previous| !Arc::ptr_eq(previous, panel)) {
            self.close_panel_state(&previous, false)?;
        }

        let callback = self.window.callback()?;
        if let Some(callback) = &callback {
            let feature = lock(&panel.0).feature;
            let view = callback.owner().create_panel_view(feature)?;
            let old = std::mem::replace(&mut lock(&panel.0).created_view,
                view.as_ref().map(|view| view.inward_binding()));
            drop(old);
        }
        let feature = lock(&panel.0).feature;
        let toolbar = if matches!(feature, 0 | 8) { self.decor_toolbar()? } else { None };
        if let Some(toolbar) = &toolbar {
            toolbar.set_menu_prepared();
        }

        let (has_custom_view, refresh, has_menu) = {
            let state = lock(&panel.0);
            (state.created_view.is_some(), state.refresh_menu_content, state.menu.is_some())
        };
        if !has_custom_view {
            if !has_menu {
                let mut context = self.context.upgrade()
                    .ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?.view_context()?;
                if toolbar.is_some() { context = unsafe { action_bar_menu_context(context)? }; }
                let menu = unsafe { MenuBuilder::new(context)? };
                let owner = self.payload_binding.get().cloned()
                    .ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?;
                menu.set_callback(Some(Arc::new(PanelMenuCallback(owner))));
                panel.set_menu(Some(menu))?;
            }
            if !has_menu || refresh {
                let menu = panel.menu().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if let Some(toolbar) = &toolbar {
                    unsafe { toolbar.set_menu(Some(menu.clone()), self.action_menu_presenter_callback()?)?; }
                }
                menu.stop_dispatching();
                let panel_feature = lock(&panel.0).feature;
                let created = match &callback {
                    Some(callback) => callback.owner().create_panel_menu(panel_feature, &menu)
                        .inspect_err(|_| menu.defer_after_dispatch_failure(true))?,
                    None => false,
                };
                if !created {
                    panel.set_menu(None)?;
                    if let Some(toolbar) = &toolbar {
                        unsafe { toolbar.set_menu(None, self.action_menu_presenter_callback()?)?; }
                    }
                    return Ok(false);
                }
                lock(&panel.0).refresh_menu_content = false;
            }

            let (menu, frozen) = {
                let state = lock(&panel.0);
                (state.menu.clone(), state.frozen_action_views.clone())
            };
            let menu = menu.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            menu.stop_dispatching();
            let prepared = (|| {
                if let Some(saved) = frozen {
                    unsafe { menu.restore_action_view_states(Some(&saved), Self::saved_state_creator())? };
                    let old = lock(&panel.0).frozen_action_views.take();
                    drop(old);
                }

                let (menu, custom, panel_feature) = {
                    let state = lock(&panel.0);
                    (state.menu.clone(), state.created_view.clone(), state.feature)
                };
                let menu = menu.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let custom = custom.as_ref().map(ViewBinding::rooted).transpose()?;
                let callback = callback.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let accepted = callback.owner().prepare_panel(panel_feature, custom.as_ref(), &menu)?;
                if accepted {
                    const NUMERIC: i32 = 1;
                    let keymap = key_character_map(event.map_or(-1, InputEvent::device_id))?;
                    panel.menu().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .set_qwerty_mode(keymap.key_character_map_keyboard_type() != NUMERIC)?;
                } else if let Some(toolbar) = &toolbar {
                    unsafe { toolbar.set_menu(None, self.action_menu_presenter_callback()?)?; }
                }
                panel.menu().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .start_dispatching()?;
                Ok(accepted)
            })();
            let accepted = prepared.inspect_err(|_| menu.defer_after_dispatch_failure(true))?;
            if !accepted { return Ok(false); }
        }

        {
            let mut state = lock(&panel.0);
            state.prepared = true;
            state.handled = false;
        }
        let old = lock(&self.fields).prepared_panel.replace(panel.clone());
        drop(old);
        Ok(true)
    }

    unsafe fn open_prepared_panel(&self, panel: &Arc<PanelFeatureState>, event: Option<&KeyEvent>) -> Result<()> {
        if panel.is_open() || self.window.is_destroyed() { return Ok(()); }
        let feature = lock(&panel.0).feature;
        if feature == 0 {
            let context = self.context.upgrade()
                .ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?.view_context()?;
            let resources = unsafe { context.view_resources()? }
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let config = crate::native_system_resources::configuration_for_resources(&resources)?;
            let xlarge = config.with_fields(|config| config.screen_layout & 0xf == 4);
            let targets_honeycomb = context.application_target_sdk()? >= 11;
            if xlarge && targets_honeycomb { return Ok(()); }
        }
        let callback = self.window.callback()?;
        if let Some(callback) = callback {
            let feature = lock(&panel.0).feature;
            if !callback.owner().menu_opened(feature, panel.menu().as_deref())? {
                return self.close_panel_state(panel, true);
            }
        }
        let Some(manager) = self.window.window_manager_owner() else { return Ok(()); };
        if !unsafe { self.prepare_panel(panel, event)? } { return Ok(()); }
        unsafe { self.show_prepared_panel(panel, &manager) }
    }

    pub(super) fn reopen_restored_panel(&self, panel: &Arc<PanelFeatureState>) -> Result<()> {
        unsafe { self.open_prepared_panel(panel, None) }
    }

    pub(crate) unsafe fn set_options_panel_visible(&self, visible: bool) -> Result<()> {
        if let Some(toolbar) = self.decor_toolbar()? {
            if toolbar.can_show_overflow() && !self.has_permanent_menu_key()? {
                if visible { unsafe { toolbar.show_overflow()?; } }
                else { unsafe { toolbar.hide_overflow()?; } }
                return Ok(());
            }
        }
        if visible {
            let panel = self.panel(0)?.ok_or_else(|| native_throwable_sdk::runtime_exception_message(
                Some(crate::native_view::declaration_name!("The feature has not been requested"))))?;
            unsafe { self.open_prepared_panel(&panel, None) }
        } else {
            self.close_feature_panel(0)
        }
    }

    pub(in crate::native_phone_window) unsafe fn panel_key(&self, feature: i32, down: bool, event: &KeyEvent)
        -> Result<()> {
        if down {
            if event.repeat_count() != 0 { return Ok(()); }
            lock(&self.fields).panel_chording_key = event.key_code();
            if let Some(panel) = self.panel(feature)?.filter(|panel| !panel.is_open()) {
                unsafe { self.prepare_panel(&panel, Some(event))?; }
            }
            return Ok(());
        }
        if std::mem::take(&mut lock(&self.fields).panel_chording_key) == 0 { return Ok(()); }
        let panel = self.panel(feature)?;
        if event.is_canceled() { return Ok(()); }
        let decor = lock(&self.fields).decor.clone();
        if decor.is_some_and(|decor| decor.has_primary_action_mode()) { return Ok(()); }
        let Some(panel) = panel else { return Ok(()); };
        if feature == 0 {
            if let Some(toolbar) = self.decor_toolbar()? {
                if toolbar.can_show_overflow() && !self.has_permanent_menu_key()? {
                    let changed = if toolbar.overflow_showing() {
                        unsafe { toolbar.hide_overflow()? }
                    } else if !self.window.is_destroyed() && unsafe { self.prepare_panel(&panel, Some(event))? } {
                        unsafe { toolbar.show_overflow()? }
                    } else { false };
                    if changed { self.play_panel_click()?; }
                    return Ok(());
                }
            }
        }
        let (open, handled, prepared, refresh) = {
            let state = lock(&panel.0);
            (state.is_open, state.handled, state.prepared, state.refresh_menu_content)
        };
        if open || handled {
            self.close_panel_state(&panel, true)?;
            if !open { return Ok(()); }
        } else {
            if !prepared { return Ok(()); }
            if refresh {
                lock(&panel.0).prepared = false;
                if !unsafe { self.prepare_panel(&panel, Some(event))? } { return Ok(()); }
            }
            let _ = crate::native_event_log_client::write_event_int32(50001, 0);
            unsafe { self.open_prepared_panel(&panel, Some(event))? };
        }
        self.play_panel_click()
    }

    fn play_panel_click(&self) -> Result<()> {
        let context = self.context.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?;
        if let Some(audio) = context.audio_manager()? {
            const FX_KEY_CLICK: i32 = 0;
            audio.play_sound_effect(FX_KEY_CLICK, crate::native_user_handle::USER_CURRENT)?;
        } else {
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "PhoneWindow",
                "Couldn't get audio manager");
        }
        Ok(())
    }

    unsafe fn perform_panel_shortcut(&self, panel: &Arc<PanelFeatureState>, event: &KeyEvent, flags: i32)
        -> Result<bool> {
        if event.is_system() {
            return Ok(false);
        }
        let prepared = lock(&panel.0).prepared;
        if !prepared && !unsafe { self.prepare_panel(panel, Some(event))? } {
            return Ok(false);
        }
        let Some(menu) = panel.menu() else { return Ok(false); };
        let handled = unsafe { menu.perform_shortcut(event.key_code(), event, flags)? };
        if handled {
            lock(&panel.0).handled = true;
            if flags & 1 == 0 && lock(&self.fields).decor_content_parent.is_none() {
                self.close_panel_state(panel, true)?;
            }
        }
        Ok(handled)
    }

    /// Activity's DEFAULT_KEYS_SHORTCUT dispatch to the requested options panel.
    pub(crate) unsafe fn perform_options_panel_shortcut(&self, event: &KeyEvent) -> Result<bool> {
        let Some(panel) = self.panel(0)? else { return Ok(false); };
        const FLAG_ALWAYS_PERFORM_CLOSE: i32 = 2;
        unsafe { self.perform_panel_shortcut(&panel, event, FLAG_ALWAYS_PERFORM_CLOSE) }
    }

    pub(in crate::native_phone_window) unsafe fn prepared_panel_shortcut(&self, event: &KeyEvent,
        open_required: bool) -> Result<bool> {
        let active = lock(&self.fields).prepared_panel.clone();
        let Some(panel) = active.filter(|panel| !open_required || panel.is_open()) else { return Ok(false); };
        let flags = if open_required { 0 } else { 1 }; // FLAG_PERFORM_NO_CLOSE
        let handled = unsafe { self.perform_panel_shortcut(&panel, event, flags)? };
        if handled && !open_required {
            let current = lock(&self.fields).prepared_panel.clone();
            if let Some(current) = current { lock(&current.0).handled = true; }
        }
        Ok(handled)
    }

    pub(in crate::native_phone_window) unsafe fn temporary_panel_shortcut(&self, event: &KeyEvent) -> Result<bool> {
        let Some(panel) = self.panel(0)? else { return Ok(false); };
        if lock(&self.fields).prepared_panel.is_some() { return Ok(false); }
        unsafe { self.prepare_panel(&panel, Some(event))?; }
        let handled = unsafe { self.perform_panel_shortcut(&panel, event, 1)? };
        lock(&panel.0).prepared = false;
        Ok(handled)
    }

    pub(in crate::native_phone_window) unsafe fn release_panel_back(&self, feature: i32) -> Result<()> {
        if feature == 0 {
            if self.panel(0)?.is_some_and(|panel| lock(&panel.0).expanded) {
                return self.reopen_options_panel(true);
            }
        }
        self.close_feature_panel(feature)
    }

    pub(super) fn reopen_options_panel(&self, toggle_mode: bool) -> Result<()> {
        if let Some(toolbar) = self.decor_toolbar()? {
            if toolbar.can_show_overflow() && (!self.has_permanent_menu_key()? || toolbar.overflow_pending()) {
                let callback = self.window.callback()?;
                if !toolbar.overflow_showing() || !toggle_mode {
                    if let Some(callback) = callback.filter(|_| !self.window.is_destroyed()) {
                        if lock(&self.fields).invalidate_panel_features & 1 != 0 {
                            self.do_pending_panel_invalidation()?;
                        }
                        if let Some(panel) = self.panel(0)? {
                            let (menu, view, refreshing) = {
                                let state = lock(&panel.0);
                                (state.menu.clone(), state.created_view.clone(), state.refresh_menu_content)
                            };
                            if let Some(menu) = menu.filter(|_| !refreshing) {
                                let view = view.map(|view| view.rooted()).transpose()?;
                                if callback.owner().prepare_panel(0, view.as_ref(), &menu)? {
                                    callback.owner().menu_opened(8, Some(&menu))?;
                                    unsafe { toolbar.show_overflow()?; }
                                }
                            }
                        }
                    }
                } else {
                    unsafe { toolbar.hide_overflow()?; }
                    if let (Some(panel), Some(callback)) = (self.panel(0)?, callback.filter(|_| !self.window.is_destroyed())) {
                        callback.owner().panel_closed(8, panel.menu().as_deref())?;
                    }
                }
                return Ok(());
            }
        }
        let Some(panel) = self.panel(0)? else { return Ok(()); };
        let expanded = {
            let mut state = lock(&panel.0);
            state.refresh_decor_view = true;
            state.expanded ^ toggle_mode
        };
        self.close_panel_state(&panel, false)?;
        lock(&panel.0).expanded = expanded;
        unsafe { self.open_prepared_panel(&panel, None) }
    }

    pub(in crate::native_phone_window) fn decor_toolbar(&self)
        -> Result<Option<Arc<crate::native_toolbar::widget_wrapper::ToolbarWidgetWrapper>>> {
        let parent = lock(&self.fields).decor_content_parent.clone();
        material_decor_toolbar(parent)
    }

    fn has_permanent_menu_key(&self) -> Result<bool> {
        let context = self.context.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?.view_context()?;
        let ids = crate::native_view::ConstructorResources::framework();
        Ok(unsafe { crate::native_view_configuration::ViewConfiguration::get(context.as_ref(), &ids.configuration)? }
            .has_permanent_menu_key())
    }

    fn action_menu_presenter_callback(&self) -> Result<Arc<dyn PresenterCallback>> {
        let mut fields = lock(&self.fields);
        if let Some(callback) = &fields.action_menu_presenter_callback { return Ok(callback.clone()); }
        let owner = self.payload_binding.get().cloned().ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?;
        let callback: Arc<dyn PresenterCallback> = Arc::new(ActionMenuEvents(owner));
        fields.action_menu_presenter_callback = Some(callback.clone());
        Ok(callback)
    }

    pub(super) fn close_action_menu(&self, menu: Option<&MenuBuilder>) -> Result<()> {
        {
            let mut fields = lock(&self.fields);
            if fields.closing_action_menu { return Ok(()); }
            fields.closing_action_menu = true;
        }
        if let Some(toolbar) = self.decor_toolbar()? { unsafe { toolbar.dismiss_popups()?; } }
        if let Some(callback) = self.window.callback()?.filter(|_| !self.window.is_destroyed()) {
            callback.owner().panel_closed(8, menu)?;
        }
        lock(&self.fields).closing_action_menu = false;
        Ok(())
    }
}

struct ActionMenuEvents(PhonePayloadBinding);

unsafe fn action_bar_menu_context(mut context: Arc<dyn crate::native_view::ViewContext>)
    -> Result<Arc<dyn crate::native_view::ViewContext>> {
    use crate::native_toolbar::r::{ACTION_BAR_THEME, ACTION_BAR_WIDGET_THEME};
    let base = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let resource = |theme: &native_system_resources_client::Theme, attribute| {
        let mut attrs = theme.obtain_styled_attributes_null_classified(&[attribute], 0, 0)?;
        let result = attrs.get_resource_id_classified(0, 0)? as u32;
        attrs.recycle_classified()?;
        Ok::<_, CallbackFailure>(result)
    };
    let themed = || {
        let resources = unsafe { context.view_resources()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let theme = resources.new_theme()?;
        theme.set_to(Some(&base))?;
        Ok::<_, CallbackFailure>(theme)
    };
    let action_bar = resource(&base, ACTION_BAR_THEME)?;
    let mut theme = None;
    if action_bar != 0 {
        let overlay = themed()?;
        overlay.apply_style(action_bar, true)?;
        theme = Some(overlay);
    }
    let widget = resource(theme.as_ref().unwrap_or(&base), ACTION_BAR_WIDGET_THEME)?;
    if widget != 0 {
        if theme.is_none() { theme = Some(themed()?); }
        theme.as_ref().expect("widget theme initialized").apply_style(widget, true)?;
    }
    if let Some(theme) = theme {
        context = unsafe { crate::native_context_theme_wrapper::InflationThemeContext::new_with_theme(context, theme)? };
    }
    Ok(context)
}

impl PresenterCallback for ActionMenuEvents {
    fn menu_closed(&self, menu: &MenuBuilder, _: bool) -> Result<()> {
        unsafe { self.0.with_panel_owner(|phone| phone.close_action_menu(Some(menu))) }
    }

    fn submenu_opened(&self, menu: Option<&MenuBuilder>) -> Result<bool> {
        unsafe { self.0.with_panel_owner(|phone| {
            let Some(callback) = phone.window.callback()? else { return Ok(false); };
            callback.owner().menu_opened(8, menu)?;
            Ok(true)
        }) }
    }
}

struct PanelMenuCallback(PhonePayloadBinding);

impl Callback for PanelMenuCallback {
    fn item_selected(&self, menu: &MenuBuilder, item: &Arc<MenuItem>) -> Result<bool> {
        unsafe { self.0.with_panel_owner(|phone| {
            let callback = phone.window.callback()?;
            let Some(callback) = callback.filter(|_| !phone.window.is_destroyed()) else { return Ok(false); };
            let root = menu.root()?;
            let Some(panel) = phone.find_menu_panel(&root) else { return Ok(false); };
            let feature = lock(&panel.0).feature;
            callback.owner().menu_item_selected(feature, item)
        }) }
    }

    fn mode_changed(&self, _menu: &MenuBuilder) -> Result<()> {
        unsafe { self.0.with_panel_owner(|phone| phone.reopen_options_panel(true)) }
    }
}

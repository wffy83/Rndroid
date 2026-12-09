// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/policy/PhoneWindow.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/com/android/internal/view/menu/IconMenuPresenter.java
//   Copyright (C) 2011 The Android Open Source Project

//! PhoneWindow's attached panel Decor, layout and window lifetime.
use super::{lock, rotation, PanelFeatureState, PhoneWindow, Result};
use crate::{
    native_menu::{icon_presenter::IconMenuPresenter, list_presenter::ListMenuPresenter, MenuBuilder, Presenter, PresenterCallback},
    native_phone_window::{layout::framework_decor_resources, DecorView, PhonePayloadBinding, ReleasedPhoneWindowOwner},
    native_view::{LayoutParams, LayoutParamsObject, ViewLayoutParamsReference, ViewReference},
    native_window::{WindowAttributes, WindowAttributesReference, WindowContext},
    native_window_manager_impl::WindowManagerImpl,
};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::styleables as r;
use std::sync::{Arc, Mutex, atomic::Ordering::Relaxed};

const MATCH_PARENT: i32 = -1;
const WRAP_CONTENT: i32 = -2;
const TYPE_APPLICATION_ATTACHED_DIALOG: i32 = 1003;
const FLAG_ALT_FOCUSABLE_IM: i32 = 0x0002_0000;
const FLAG_SPLIT_TOUCH: i32 = 0x0080_0000;
const FOCUS_DOWN: i32 = 130;

#[derive(Clone, Copy, Default)]
pub(super) struct PanelStyle {
    background: u32,
    full_background: u32,
    animations: i32,
    pub(super) compact: bool,
    list_theme: u32,
}

impl PanelStyle {
    unsafe fn read(context: &dyn WindowContext) -> Result<Self> {
        // Preserve AssetManager's resource ID order while resolving the five
        // attributes that PanelFeatureState reads.
        const ATTRIBUTES: &[u32] = &[
            r::THEME[r::THEME_PANELBACKGROUND],
            r::THEME[r::THEME_PANELFULLBACKGROUND],
            r::THEME[r::THEME_WINDOWANIMATIONSTYLE],
            r::THEME[r::THEME_PANELMENUISCOMPACT],
            r::THEME[r::THEME_PANELMENULISTTHEME],
        ];
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = theme.obtain_styled_attributes_null_classified(ATTRIBUTES, 0, 0)?;
        let style = Self {
            background: attributes.get_resource_id_classified(0, 0)? as u32,
            full_background: attributes.get_resource_id_classified(1, 0)? as u32,
            animations: attributes.get_resource_id_classified(2, 0)?,
            compact: attributes.get_boolean_classified(3, false)?,
            list_theme: attributes.get_resource_id_classified(4, r::THEME_EXPANDED_MENU as i32)? as u32,
        };
        attributes.recycle_classified()?;
        Ok(style)
    }
}

fn panel_view_width(params: Option<&ViewLayoutParamsReference>) -> i32 {
    match params {
        Some(ViewLayoutParamsReference::Group(params)) => params.base().size().0,
        Some(ViewLayoutParamsReference::Window(params)) => params.attributes().width.load(Relaxed),
        None => WRAP_CONTENT,
    }
}

impl PhoneWindow {
    pub(super) unsafe fn show_prepared_panel(&self, panel: &PanelFeatureState,
        manager: &Arc<WindowManagerImpl>) -> Result<()> {
        let (feature, has_decor, refresh) = {
            let state = lock(&panel.0);
            (state.feature, state.decor.is_some(), state.refresh_decor_view)
        };
        let rebuild = !has_decor || refresh;
        let context = self.context.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?;
        if !has_decor {
            let decor = self.generate_decor(feature, &framework_decor_resources())?;
            let old = lock(&panel.0).decor.replace(decor);
            drop(old);
            let style = PanelStyle::read(context.as_ref())?;
            lock(&panel.0).style = style;
            let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let list_theme = lock(&panel.0).style.list_theme;
            let mut window = theme.obtain_styled_attributes_null_classified(
                &[r::WINDOW[r::WINDOW_WINDOWELEVATION]], 0, list_theme)?;
            let elevation = window.get_dimension_classified(0, 0.0)?;
            if elevation != 0.0 { panel.decor()?.view().set_elevation(elevation)?; }
            window.recycle_classified()?;
        } else if refresh {
            let decor = panel.decor()?;
            if decor.group().child_count() > 0 {
                let source = decor.view().reference()?;
                decor.group().remove_all_views(Some(&source))?;
            }
        }
        let width = if rebuild {
            let shown = self.panel_content(panel, &panel.decor()?.view().reference()?)?
                .as_ref().map(ViewReference::inward_binding);
            let retired = std::mem::replace(&mut lock(&panel.0).shown_view, shown);
            drop(retired);
            if !panel.has_panel_items()? { return Ok(()); }
            let params = panel.shown_panel_view()?.view().layout_params();
            let measured_width = panel_view_width(params.as_ref());
            let style = lock(&panel.0).style;
            let (width, background) = if measured_width == MATCH_PARENT {
                (MATCH_PARENT, style.full_background)
            } else {
                (WRAP_CONTENT, style.background)
            };
            panel.decor()?.set_window_background(
                context.context_drawable(background)?.map(|value| Arc::new(Mutex::new(value))),
            )?;

            {
                let previous = panel.shown_panel_view()?;
                if let Some(parent) = previous.view().parent()?.and_then(|parent| parent.inherited_group()) {
                    let parent_source = parent.view().reference()?;
                    parent.remove_view(Some(previous.allocation()?), Some(&parent_source), Some(&previous))?;
                }
            }
            let params: Arc<dyn LayoutParamsObject> = match params {
                Some(ViewLayoutParamsReference::Group(params)) => params,
                Some(ViewLayoutParamsReference::Window(params)) => Arc::new(LayoutParams::new(
                    params.attributes().width.load(Relaxed), params.attributes().height.load(Relaxed))),
                None => Arc::new(LayoutParams::new(WRAP_CONTENT, WRAP_CONTENT)),
            };
            let decor = panel.decor()?;
            let source = decor.view().reference()?;
            let shown = panel.shown_panel_view()?;
            decor.group().add_view_in_source(Some(shown.allocation()?), -1, params, Some(&shown), Some(&source))?;
            if !panel.shown_panel_view()?.allocation()?.has_focus() {
                panel.shown_panel_view()?.allocation()?.request_focus(FOCUS_DOWN, None)?;
            }
            width
        } else {
            let (list_mode, custom) = {
                let state = lock(&panel.0);
                (state.style.compact || state.expanded, state.created_view.clone())
            };
            if !list_mode {
                MATCH_PARENT
            } else if let Some(custom) = custom {
                if panel_view_width(custom.rooted()?.view().layout_params().as_ref()) == MATCH_PARENT {
                    MATCH_PARENT
                } else {
                    WRAP_CONTENT
                }
            } else {
                WRAP_CONTENT
            }
        };
        if !panel.has_panel_items()? { return Ok(()); }
        lock(&panel.0).handled = false;
        let attributes = Arc::new(WindowAttributes::default());
        attributes.width.store(width, Relaxed);
        attributes.height.store(WRAP_CONTENT, Relaxed);
        attributes.window_type.store(TYPE_APPLICATION_ATTACHED_DIALOG, Relaxed);
        attributes.flags.store(FLAG_ALT_FOCUSABLE_IM | FLAG_SPLIT_TOUCH, Relaxed);
        attributes.format.store(panel.decor()?.default_opacity(), Relaxed);
        let manager = manager.reference(self.activity_config_callback()?)?;
        let compact = lock(&panel.0).style.compact;
        let gravity = if compact {
            let gravity = rotation::options_panel_gravity(context.as_ref())?;
            rotation::add_window(self, context.as_ref())?;
            gravity
        } else {
            rotation::CENTER_BOTTOM
        };
        attributes.gravity.store(gravity, Relaxed);
        attributes.window_animations.store(lock(&panel.0).style.animations, Relaxed);
        let attached = (|| {
            let decor = panel.decor()?;
            let source = decor.view().reference()?;
            manager.add_view(Some(&source), &WindowAttributesReference::from_attributes(attributes))?;
            Ok(decor)
        })();
        let decor = match attached {
            Ok(decor) => decor,
            Err(failure) => {
                if compact { rotation::remove_window(self); }
                return Err(failure);
            }
        };
        let retired = {
            let mut state = lock(&panel.0);
            state.is_open = true;
            std::mem::replace(&mut state.attached_decor, Arc::downgrade(&decor))
        };
        drop(retired);
        panel.apply_frozen_presenters()
    }

    unsafe fn panel_content(&self, panel: &PanelFeatureState, source: &ViewReference)
        -> Result<Option<ViewReference>> {
        let (custom, has_menu, compact, expanded) = {
            let state = lock(&panel.0);
            (state.created_view.clone(), state.menu.is_some(), state.style.compact, state.expanded)
        };
        if let Some(custom) = custom { return custom.rooted().map(Some); }
        if !has_menu { return Ok(None); }
        let events = self.panel_menu_events()?;
        if !compact {
            let view = unsafe { self.icon_panel_content(panel, source, &events)? };
            if !expanded {
                let allocation = view.allocation()?;
                let icon = allocation.icon_menu_view().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
                let animations = icon.window_animations();
                if animations != 0 { lock(&panel.0).style.animations = animations; }
                return Ok(Some(view));
            }
        }
        if panel.list_presenter().is_none() {
            let theme = lock(&panel.0).style.list_theme;
            let presenter = ListMenuPresenter::for_panel(&self.window, theme,
                crate::native_alert_controller::resources::LIST_MENU_ITEM_LAYOUT, events);
            let old = lock(&panel.0).list_presenter.replace(presenter.clone());
            drop(old);
            let menu = panel.menu().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let registration: Arc<dyn Presenter> = presenter;
            menu.add_presenter(&registration, menu.context())?;
        }
        let presenter = panel.list_presenter().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(icon) = panel.icon_presenter() {
            presenter.set_item_index_offset(icon.actual_item_count()?)?;
        }
        let presenter = panel.list_presenter().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view = unsafe { presenter.menu_view(source)? };
        let allocation = view.allocation()?;
        let list = allocation.list_view_superclass().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let animations = list.expanded_menu_animations()?;
        if animations != 0 { lock(&panel.0).style.animations = animations; }
        Ok(Some(view))
    }

    unsafe fn icon_panel_content(&self, panel: &PanelFeatureState, source: &ViewReference,
        events: &Arc<dyn PresenterCallback>) -> Result<ViewReference> {
        if panel.icon_presenter().is_none() {
            let context = self.context.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?;
            let presenter = unsafe { IconMenuPresenter::for_panel(&self.window, context.view_context()?,
                events.clone())? };
            let old = lock(&panel.0).icon_presenter.replace(presenter.clone());
            drop(old);
            let menu = panel.menu().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let registration: Arc<dyn Presenter> = presenter;
            menu.add_presenter(&registration, menu.context())?;
        }
        let presenter = panel.icon_presenter().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { presenter.menu_view(source) }
    }

    fn panel_menu_events(&self) -> Result<Arc<dyn PresenterCallback>> {
        let mut fields = lock(&self.fields);
        if let Some(events) = &fields.panel_menu_events { return Ok(events.clone()); }
        let phone = self.payload_binding.get().cloned()
            .ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?;
        let events: Arc<dyn PresenterCallback> = Arc::new(PanelMenuEvents(phone));
        fields.panel_menu_events = Some(events.clone());
        Ok(events)
    }

    pub(in crate::native_phone_window) fn close_panel_state(&self, panel: &PanelFeatureState,
        notify: bool) -> Result<()> {
        if notify && lock(&panel.0).feature == 0
            && self.decor_toolbar()?.is_some_and(|toolbar| toolbar.overflow_showing()) {
            return self.close_action_menu(panel.menu().as_deref());
        }
        let (decor, compact) = {
            let state = lock(&panel.0);
            (state.attached_decor.upgrade(), state.style.compact)
        };
        let notification = if let Some(manager) = self.window.window_manager_owner().filter(|_| panel.is_open()) {
            if let Some(decor) = decor {
                unsafe { manager.reference(None)?.remove_view(&decor.view().reference()?)? };
            }
            if compact { rotation::remove_window(self); }
            if notify {
                self.call_on_panel_closed(panel, None)
            } else {
                Ok(())
            }
        } else {
            Ok(())
        };
        let retired = {
            let mut state = lock(&panel.0);
            state.is_open = false;
            state.prepared = false;
            state.handled = false;
            if state.expanded {
                state.refresh_decor_view = true;
                state.expanded = false;
            }
            (state.shown_view.take(), std::mem::take(&mut state.attached_decor))
        };
        drop(retired);
        let retired = {
            let mut fields = lock(&self.fields);
            if fields.prepared_panel.as_ref().is_some_and(|current| std::ptr::eq(current.as_ref(), panel)) {
                fields.panel_chording_key = 0;
                fields.prepared_panel.take()
            } else { None }
        };
        drop(retired);
        notification
    }

    pub(in crate::native_phone_window) fn close_feature_panel(&self, feature: i32) -> Result<()> {
        if feature == 6 { return self.close_context_menu(); }
        let panel = self.panel(feature)?.ok_or_else(|| native_throwable_sdk::runtime_exception_message(Some(
            crate::native_view::declaration_name!("The feature has not been requested"),
        )))?;
        self.close_panel_state(&panel, true)
    }

    fn call_on_panel_closed(&self, panel: &PanelFeatureState, menu: Option<&MenuBuilder>) -> Result<()> {
        let callback = self.window.callback()?;
        let Some(callback) = callback else { return Ok(()); };
        let (feature, open, stored) = {
            let state = lock(&panel.0);
            (state.feature, state.is_open, state.menu.clone())
        };
        if open && !self.window.is_destroyed() {
            callback.owner().panel_closed(feature, menu.or(stored.as_deref()))?;
        }
        Ok(())
    }
}

impl PanelFeatureState {
    fn decor(&self) -> Result<Arc<DecorView>> {
        lock(&self.0).decor.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn shown_panel_view(&self) -> Result<ViewReference> {
        let shown = lock(&self.0).shown_view.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        shown.rooted()
    }

    fn has_panel_items(&self) -> Result<bool> {
        let (presentation, shown) = {
            let state = lock(&self.0);
            let Some(shown) = state.shown_view.clone() else { return Ok(false); };
            if state.created_view.is_some() { return Ok(true); }
            let list = if state.expanded || state.style.compact {
                Some(state.list_presenter.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
            } else { None };
            (list, shown)
        };
        if let Some(presenter) = presentation { return Ok(presenter.count()? > 0); }
        let group = shown.rooted()?.allocation()?.inherited_group()
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        Ok(group.child_count() > 0)
    }
}

struct PanelMenuEvents(PhonePayloadBinding);

impl PresenterCallback for PanelMenuEvents {
    fn menu_closed(&self, menu: &MenuBuilder, all: bool) -> Result<()> {
        unsafe { self.0.with_panel_owner(|phone| {
            let root = menu.root()?;
            let submenu = !std::ptr::eq(menu, root.as_ref());
            if let Some(panel) = phone.find_menu_panel(&root) {
                if submenu { phone.call_on_panel_closed(&panel, Some(&root))?; }
                phone.close_panel_state(&panel, submenu || all)?;
            }
            Ok(())
        }) }
    }

    fn submenu_opened(&self, menu: Option<&MenuBuilder>) -> Result<bool> {
        if menu.is_none() {
            unsafe { self.0.with_panel_owner(|phone| {
                if phone.window.has_feature(8) && !phone.window.is_destroyed() {
                    if let Some(callback) = phone.window.callback()? { callback.owner().menu_opened(8, None)?; }
                }
                Ok(())
            })?; }
        }
        Ok(true)
    }
}

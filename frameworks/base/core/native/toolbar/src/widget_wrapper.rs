// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/widget/ToolbarWidgetWrapper.java
//   Copyright (C) 2014 The Android Open Source Project

//! The styled ToolbarWidgetWrapper owned by Material window decor.
use super::{action_menu::ActionMenuPresenter, r, Toolbar};
use crate::{
    native_layout_inflater::LayoutInflaterReference,
    native_menu::{MenuBuilder, MenuItem, PresenterCallback},
    native_spannable::TextRef,
    native_view::{ConstructorResources, DrawableReference, HierarchyState, OnClickListener, ViewBinding, ViewContext, ViewObject, ViewReference},
    native_window::WindowCallbackBinding,
};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;
const USE_LOGO: i32 = 1;
const SHOW_HOME: i32 = 2;
const HOME_AS_UP: i32 = 4;
const SHOW_TITLE: i32 = 8;
const SHOW_CUSTOM: i32 = 16;

struct Fields {
    title_set: bool,
    title: Option<TextRef>,
    subtitle: Option<TextRef>,
    display: i32,
    icon: Option<DrawableReference>,
    logo: Option<DrawableReference>,
    navigation_icon: Option<DrawableReference>,
    home_description: Option<TextRef>,
    custom: Option<ViewBinding>,
    callback: Option<WindowCallbackBinding>,
    menu_prepared: bool,
    presenter: Option<Arc<ActionMenuPresenter>>,
}

pub(crate) struct ToolbarWidgetWrapper {
    toolbar: Arc<Toolbar>,
    default_navigation_icon: Option<DrawableReference>,
    fields: Mutex<Fields>,
}

impl ToolbarWidgetWrapper {
    pub(super) unsafe fn new(toolbar: &Toolbar) -> Result<Arc<Self>> {
        let toolbar = toolbar.own_reference()?;
        let view = toolbar.inherited_view();
        let context = view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut style = theme.obtain_styled_attributes_null_classified(&r::ACTIONBAR, r::ACTION_BAR_STYLE, 0)?;
        let load = |index| crate::native_system_resources::styled_drawable(&style, index)
            .map(|drawable| drawable.map(|drawable| Arc::new(Mutex::new(drawable))));
        let default_navigation_icon = load(r::ACTIONBAR_HOMEASUPINDICATOR)?;
        let title = unsafe { crate::native_system_resources::styled_text(&style, r::ACTIONBAR_TITLE)? }
            .as_ref().map(|title| title.resident());
        let subtitle = unsafe { crate::native_system_resources::styled_text(&style, r::ACTIONBAR_SUBTITLE)? }
            .as_ref().map(|subtitle| subtitle.resident());
        let title = if super::system_views::nonempty(title.as_ref())? { title } else { toolbar.label(false) };
        let subtitle = if super::system_views::nonempty(subtitle.as_ref())? { subtitle } else { toolbar.label(true) };
        let logo = load(r::ACTIONBAR_LOGO)?;
        let icon = load(r::ACTIONBAR_ICON)?;
        let display = style.get_int(r::ACTIONBAR_DISPLAYOPTIONS, 0)?;
        let navigation_icon = toolbar.navigation_icon();
        let home_description = toolbar.navigation_description();
        let wrapper = Arc::new(Self {
            toolbar, default_navigation_icon, fields: Mutex::new(Fields {
                title_set: title.is_some(), title: title.clone(), subtitle: subtitle.clone(),
                display, icon, logo, navigation_icon, home_description, custom: None, callback: None,
                menu_prepared: false, presenter: None,
            }),
        });
        let toolbar = &wrapper.toolbar;
        if display & HOME_AS_UP != 0 {
            unsafe { wrapper.update_navigation_description()?; wrapper.update_navigation_icon()?; }
        }
        unsafe { wrapper.update_logo()?; }
        if display & SHOW_TITLE != 0 {
            unsafe { toolbar.set_label(false, title.clone())?; toolbar.set_label(true, subtitle)?; }
        }
        let custom_resource = style.get_resource_id_classified(r::ACTIONBAR_CUSTOMNAVIGATIONLAYOUT, 0)? as u32;
        if custom_resource != 0 {
            unsafe { wrapper.inflate_custom_view(context, custom_resource)?; }
            unsafe { wrapper.set_display_options(SHOW_CUSTOM, SHOW_CUSTOM)?; }
        }
        let height = style.get_dimension_pixel_size(r::ACTIONBAR_HEIGHT, 0)?;
        if height > 0 {
            let original = view.layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let params = original.group_parameters().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            params.base().set_height(height);
            view.set_layout_params(Some(params.clone()))?;
        }
        let start = style.get_dimension_pixel_offset(r::ACTIONBAR_CONTENTINSETSTART, -1)?;
        let end = style.get_dimension_pixel_offset(r::ACTIONBAR_CONTENTINSETEND, -1)?;
        if start >= 0 || end >= 0 {
            toolbar.fields.lock().unwrap_or_else(PoisonError::into_inner)
                .content_insets.set_relative(start.max(0), end.max(0));
        }
        for (subtitle, index) in [(false, r::ACTIONBAR_TITLETEXTSTYLE), (true, r::ACTIONBAR_SUBTITLETEXTSTYLE)] {
            let appearance = style.get_resource_id_classified(index, 0)?;
            if appearance != 0 {
                unsafe { toolbar.set_label_appearance(subtitle, appearance as u32)?; }
            }
        }
        let popup_theme = style.get_resource_id_classified(r::ACTIONBAR_POPUPTHEME, 0)?;
        if popup_theme != 0 {
            unsafe { toolbar.set_popup_theme(popup_theme as u32)?; }
        }
        style.recycle_classified()?;

        let navigation = unsafe { MenuBuilder::new(context.clone())? };
        let home = navigation.add(0, r::HOME as i32, 0, title)?;
        unsafe { toolbar.set_navigation_click_listener(Some(Arc::new(NavigationClick {
            wrapper: Arc::downgrade(&wrapper), home, _menu: navigation,
        })))?; }
        Ok(wrapper)
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn set_callback(&self, callback: Option<WindowCallbackBinding>) {
        let retired = std::mem::replace(&mut self.fields().callback, callback);
        drop(retired);
    }

    pub(crate) fn title(&self) -> Option<TextRef> { self.toolbar.label(false) }

    pub(crate) fn context(&self) -> Result<Arc<dyn ViewContext>> {
        self.toolbar.inherited_view().context().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) fn display_options(&self) -> i32 { self.fields().display }

    pub(crate) unsafe fn set_display_options(&self, value: i32, mask: i32) -> Result<()> {
        let (display, changed) = {
            let mut fields = self.fields();
            let previous = fields.display;
            fields.display = (previous & !mask) | (value & mask);
            (fields.display, previous ^ fields.display)
        };
        if changed & HOME_AS_UP != 0 {
            if display & HOME_AS_UP != 0 { unsafe { self.update_navigation_description()?; } }
            unsafe { self.update_navigation_icon()?; }
        }
        if changed & (SHOW_HOME | USE_LOGO) != 0 { unsafe { self.update_logo()?; } }
        if changed & SHOW_TITLE != 0 {
            let (title, subtitle) = if display & SHOW_TITLE != 0 {
                let fields = self.fields();
                (fields.title.clone(), fields.subtitle.clone())
            } else { (None, None) };
            unsafe { self.toolbar.set_label(false, title)?; self.toolbar.set_label(true, subtitle)?; }
        }
        if changed & SHOW_CUSTOM != 0 {
            if let Some(view) = self.custom_view()? {
                if display & SHOW_CUSTOM != 0 { unsafe { self.toolbar.group.add_view_default(Some(view.allocation()?))?; } }
                else { self.remove_custom_view(&view)?; }
            }
        }
        Ok(())
    }

    pub(crate) unsafe fn set_window_title(&self, title: Option<TextRef>) -> Result<()> {
        if self.fields().title_set { return Ok(()); }
        unsafe { self.set_label(false, title, false) }
    }

    pub(crate) unsafe fn set_label(&self, subtitle: bool, text: Option<TextRef>, explicit: bool) -> Result<()> {
        let (show, old) = {
            let mut fields = self.fields();
            if explicit { fields.title_set = true; }
            let slot = if subtitle { &mut fields.subtitle } else { &mut fields.title };
            let old = std::mem::replace(slot, text.clone());
            (fields.display & SHOW_TITLE != 0, old)
        };
        drop(old);
        if show { unsafe { self.toolbar.set_label(subtitle, text)?; } }
        Ok(())
    }

    pub(crate) fn label(&self, subtitle: bool) -> Option<TextRef> { self.toolbar.label(subtitle) }

    unsafe fn update_navigation_icon(&self) -> Result<()> {
        let icon = {
            let fields = self.fields();
            if fields.display & HOME_AS_UP == 0 { None }
            else { fields.navigation_icon.clone().or_else(|| self.default_navigation_icon.clone()) }
        };
        unsafe { self.toolbar.set_navigation_icon(icon, &ConstructorResources::framework()) }
    }

    unsafe fn update_navigation_description(&self) -> Result<()> {
        let description = {
            let fields = self.fields();
            if fields.display & HOME_AS_UP == 0 { return Ok(()); }
            fields.home_description.clone()
        };
        let description = if super::system_views::nonempty(description.as_ref())? { description } else {
            let context = self.context()?;
            let resources = unsafe { context.view_resources()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            Some(unsafe { crate::native_system_resources::resources_text(&resources, r::ACTION_BAR_UP_DESCRIPTION)? }.resident())
        };
        unsafe { self.toolbar.set_navigation_description(description) }
    }

    pub(crate) unsafe fn set_home_as_up_indicator(&self, icon: Option<DrawableReference>) -> Result<()> {
        let previous = std::mem::replace(&mut self.fields().navigation_icon, icon);
        drop(previous);
        unsafe { self.update_navigation_icon() }
    }

    pub(crate) unsafe fn set_home_content_description(&self, text: Option<TextRef>) -> Result<()> {
        let previous = std::mem::replace(&mut self.fields().home_description, text);
        drop(previous);
        unsafe { self.update_navigation_description() }
    }

    pub(crate) fn custom_view(&self) -> Result<Option<ViewReference>> {
        let view = self.fields().custom.clone();
        view.map(|view| view.rooted()).transpose()
    }

    fn remove_custom_view(&self, view: &ViewReference) -> Result<()> {
        unsafe { self.toolbar.group.remove_view(Some(view.allocation()?), None, Some(view)) }
    }

    pub(crate) unsafe fn set_custom_view(&self, view: Option<&ViewReference>) -> Result<()> {
        let showing = self.display_options() & SHOW_CUSTOM != 0;
        if showing {
            if let Some(current) = self.custom_view()? { self.remove_custom_view(&current)?; }
        }
        let previous = std::mem::replace(&mut self.fields().custom, view.map(ViewReference::inward_binding));
        drop(previous);
        if showing {
            if let Some(view) = view { unsafe { self.toolbar.group.add_view_default(Some(view.allocation()?))?; } }
        }
        Ok(())
    }

    pub(crate) unsafe fn inflate_custom_view(&self, context: &Arc<dyn ViewContext>, resource: u32) -> Result<()> {
        let inflater = unsafe { context.layout_inflater_reference()? };
        let inflater = unsafe { LayoutInflaterReference::from_borrowed_reference(&inflater) }
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let source = self.toolbar.inherited_view().reference()?;
        let custom = unsafe { inflater.inflate(resource, Some(source), false, &ConstructorResources::framework())? };
        unsafe { self.set_custom_view(Some(&custom)) }
    }

    unsafe fn update_logo(&self) -> Result<()> {
        let drawable = {
            let fields = self.fields();
            match fields.display & (SHOW_HOME | USE_LOGO) {
                3 => fields.logo.clone().or_else(|| fields.icon.clone()),
                SHOW_HOME => fields.icon.clone(),
                _ => None,
            }
        };
        unsafe { self.toolbar.set_logo(drawable) }
    }

    pub(crate) fn has_icon(&self) -> bool { self.fields().icon.is_some() }

    pub(crate) unsafe fn install_default_icon(&self) -> Result<()> {
        let view = self.toolbar.inherited_view();
        let context = view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let drawable = unsafe { crate::native_system_resources::reference_drawable_for_density(
            resources.borrowed_handle(), r::DEFAULT_ACTIVITY_ICON, 0, std::ptr::null(),
        ) }.map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        unsafe { self.set_icon(drawable.map(|drawable| Arc::new(Mutex::new(drawable)))) }
    }

    pub(crate) unsafe fn set_icon(&self, icon: Option<DrawableReference>) -> Result<()> {
        unsafe { self.set_icon_or_logo(false, icon) }
    }

    pub(crate) unsafe fn set_icon_or_logo(&self, logo: bool, image: Option<DrawableReference>) -> Result<()> {
        let retired = {
            let mut fields = self.fields();
            std::mem::replace(if logo { &mut fields.logo } else { &mut fields.icon }, image)
        };
        drop(retired);
        unsafe { self.update_logo() }
    }

    pub(crate) fn collapse_action_view(&self) -> Result<bool> { self.toolbar.collapse_action_view() }

    pub(crate) fn set_menu_prepared(&self) { self.fields().menu_prepared = true; }

    pub(crate) unsafe fn set_menu(&self, menu: Option<Arc<MenuBuilder>>, callback: Arc<dyn PresenterCallback>) -> Result<()> {
        let view = self.toolbar.inherited_view();
        let context = view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let presenter = self.fields().presenter.get_or_insert_with(|| ActionMenuPresenter::for_decor_toolbar(context.clone())).clone();
        presenter.set_callback(Some(callback));
        unsafe { self.toolbar.set_menu(menu, presenter) }
    }

    pub(crate) fn can_show_overflow(&self) -> bool {
        self.toolbar.inherited_view().visibility() == 0
            && self.toolbar.peek_menu_view().is_some_and(|menu| menu.is_overflow_reserved())
    }

    pub(crate) fn overflow_showing(&self) -> bool { self.toolbar.is_overflow_menu_showing() }

    pub(crate) fn overflow_pending(&self) -> bool {
        self.toolbar.peek_menu_view().is_some_and(|menu| menu.is_overflow_menu_show_pending())
    }

    pub(crate) unsafe fn show_overflow(&self) -> Result<bool> { unsafe { self.toolbar.show_overflow_menu() } }
    pub(crate) unsafe fn hide_overflow(&self) -> Result<bool> { unsafe { self.toolbar.hide_overflow_menu() } }
    pub(crate) unsafe fn dismiss_popups(&self) -> Result<()> { unsafe { self.toolbar.dismiss_popup_menus() } }

    pub(crate) unsafe fn save_toolbar(&self, states: &HierarchyState) -> Result<()> {
        unsafe { self.toolbar.dispatch_save_instance_state(Some(states)) }
    }

    pub(crate) unsafe fn restore_toolbar(&self, states: &HierarchyState) -> Result<()> {
        unsafe { self.toolbar.dispatch_restore_instance_state(Some(states)) }
    }
}

struct NavigationClick {
    wrapper: Weak<ToolbarWidgetWrapper>,
    home: Arc<MenuItem>,
    _menu: Arc<MenuBuilder>,
}

impl OnClickListener for NavigationClick {
    fn source_root(&self) -> Result<Option<native_application_abi::Reference>> { Ok(None) }

    unsafe fn on_click(&self, _: &ViewReference) -> Result<()> {
        let Some(wrapper) = self.wrapper.upgrade() else { return Ok(()); };
        let callback = {
            let fields = wrapper.fields();
            if !fields.menu_prepared { return Ok(()); }
            fields.callback.clone()
        };
        if let Some(callback) = callback { callback.retain()?.owner().menu_item_selected(0, &self.home)?; }
        Ok(())
    }
}

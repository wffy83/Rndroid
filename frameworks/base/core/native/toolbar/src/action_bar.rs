// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/app/ToolbarActionBar.java
//   Copyright (C) 2014 The Android Open Source Project

//! ToolbarActionBar, including the Window.Callback wrapper and original menu invalidator.
use super::{r, Toolbar};
use crate::{
    native_adapter::{
        spinner::{Spinner, ACTION_DROP_DOWN_STYLE, MODE_THEME},
        ItemSelectedListener, SpinnerAdapter,
    },
    native_choreographer::RunnableCallback,
    native_input_event::InputEvent,
    native_key_event::KeyEvent,
    native_menu::{Callback, MenuBuilder, MenuItem, PresenterCallback},
    native_motion_event::MotionEvent,
    native_spannable::TextRef,
    native_view::{
        ConstructorResources, DrawableReference, LayoutParams, LayoutParamsObject, MarginLayoutParams,
        OnClickListener, QueuedActionRoot, QueuedViewAction, View, ViewContext, ViewObject, ViewReference,
    },
    native_window::{WindowCallback, WindowCallbackBinding, WindowCallbackReference},
    native_window_manager_layout_params::WindowAttributesReference,
};
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure, CallbackToken};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;
pub(crate) type VisibilityListener = dyn Fn(bool) -> Result<()> + Send + Sync;

#[derive(Default)]
struct MenuVisibilityState {
    visible: bool,
    listeners: Vec<Option<(usize, Arc<VisibilityListener>)>>,
}

#[derive(Default)]
pub(crate) struct MenuVisibility(Mutex<MenuVisibilityState>);

impl MenuVisibility {
    pub(crate) fn add(&self, listener: Option<(usize, Arc<VisibilityListener>)>) {
        lock(&self.0).listeners.push(listener);
    }

    pub(crate) fn remove(&self, identity: Option<usize>) {
        let removed = {
            let mut state = lock(&self.0);
            state.listeners.iter().position(|slot| slot.as_ref().map(|(id, _)| *id) == identity)
                .map(|index| state.listeners.remove(index))
        };
        drop(removed);
    }

    pub(crate) fn dispatch(&self, visible: bool) -> Result<()> {
        let count = {
            let mut state = lock(&self.0);
            if state.visible == visible { return Ok(()); }
            state.visible = visible;
            state.listeners.len()
        };
        for index in 0..count {
            let slot = lock(&self.0).listeners.get(index).cloned();
            let (_, listener) = slot
                .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            listener(visible)?;
        }
        Ok(())
    }
}
const OPTIONS_PANEL: i32 = 0;
const ACTION_BAR: i32 = 8;
const USE_LOGO: i32 = 1;
const SHOW_HOME: i32 = 2;
pub(crate) const HOME_AS_UP: i32 = 4;
const SHOW_TITLE: i32 = 8;
pub(crate) const HOME_ITEM_ID: i32 = r::HOME as i32;
const SHOW_CUSTOM: i32 = 16;

pub(crate) struct ActionBarLayoutParams {
    margins: MarginLayoutParams,
    gravity: Mutex<i32>,
}

impl ActionBarLayoutParams {
    pub(crate) const CLASS: &'static str = "android.app.ActionBar$LayoutParams";
    pub(crate) const DEFAULT_GRAVITY: i32 = super::GRAVITY_START | super::GRAVITY_CENTER_VERTICAL;

    pub(crate) fn new(width: i32, height: i32, gravity: i32) -> Self {
        Self { margins: MarginLayoutParams::new(width, height), gravity: Mutex::new(gravity) }
    }

    pub(crate) unsafe fn from_xml(context: &dyn ViewContext,
        parser: &mut native_system_resources_client::XmlResourceParser) -> Result<Self> {
        let margins = MarginLayoutParams::new_xml(context, parser)?;
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attrs = theme.obtain_styled_attributes_xml_classified(parser, &[super::ANDROID_LAYOUT_GRAVITY_ATTR], 0, 0)?;
        let gravity = attrs.get_int(0, 0)?;
        attrs.recycle_classified()?;
        Ok(Self { margins, gravity: Mutex::new(gravity) })
    }

    pub(crate) fn copy(source: &dyn LayoutParamsObject, typed: bool) -> Result<Self> {
        let (margins, gravity) = if typed {
            if source.class_name() != Self::CLASS {
                return Err(native_throwable_sdk::class_cast_message(None));
            }
            let fields = source.margin_fields().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            let gravity = source.frame_gravity().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            (MarginLayoutParams::copy_of(fields), gravity)
        } else {
            (MarginLayoutParams::from_base(source.base()), 0)
        };
        Ok(Self { margins, gravity: Mutex::new(gravity) })
    }
}

impl LayoutParamsObject for ActionBarLayoutParams {
    fn class_name(&self) -> &'static str { Self::CLASS }
    fn base(&self) -> &LayoutParams { self.margins.base() }
    fn is_frame_layout(&self) -> bool { false }
    fn is_linear_layout(&self) -> bool { false }
    fn margin_fields(&self) -> Option<&MarginLayoutParams> { Some(&self.margins) }
    fn frame_gravity(&self) -> Option<i32> { Some(*lock(&self.gravity)) }
    fn set_frame_gravity(&self, gravity: i32) -> Result<()> { *lock(&self.gravity) = gravity; Ok(()) }
    fn linear_values(&self) -> Option<(f32, i32)> { None }
    fn resolve_layout_direction(&self, direction: i32) { self.margins.resolve_layout_direction(direction); }
}

struct Fields {
    display: i32,
    title: Option<TextRef>,
    subtitle: Option<TextRef>,
    title_set: bool,
    icon: Option<DrawableReference>,
    logo: Option<DrawableReference>,
    navigation_icon: Option<DrawableReference>,
    home_description: Option<TextRef>,
    custom: Option<crate::native_view::ViewBinding>,
    menu_callbacks_set: bool,
    menu_prepared: bool,
    closing_menu: bool,
    navigation_mode: i32,
    /// ToolbarWidgetWrapper's original Spinner, retained when it leaves the Toolbar.
    spinner: Option<Arc<Spinner>>,
}

pub(crate) struct ToolbarActionBar {
    same: Weak<Self>,
    toolbar: Arc<Toolbar>,
    original_callback: WindowCallbackBinding,
    invalidator: Arc<MenuInvalidator>,
    _navigation_menu: Arc<MenuBuilder>,
    home_item: Arc<MenuItem>,
    default_navigation_icon: Option<DrawableReference>,
    menu_visibility: MenuVisibility,
    fields: Mutex<Fields>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) unsafe fn drawable_resource(context: &dyn ViewContext, resource: u32) -> Result<Option<DrawableReference>> {
    if resource == 0 { return Ok(None); }
    let resources = unsafe { context.view_resources()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let theme = unsafe { context.view_theme()? };
    let drawable = unsafe { crate::native_system_resources::reference_drawable_for_density(
        resources.borrowed_handle(), resource, 0,
        theme.as_ref().map_or(std::ptr::null(), |theme| theme.borrowed_handle()),
    ) }.map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
    Ok(drawable.map(|drawable| Arc::new(Mutex::new(drawable))))
}

impl ToolbarActionBar {
    pub(crate) unsafe fn new(
        toolbar: &Toolbar,
        window_title: Option<TextRef>,
        callback: WindowCallbackBinding,
    ) -> Result<Arc<Self>> {
        let toolbar = toolbar.own_reference()?;
        let view = toolbar.inherited_view();
        let context = view
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let theme = unsafe { context.view_theme()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attrs = theme.obtain_styled_attributes_null_classified(
            &r::ACTIONBAR,
            r::ACTION_BAR_STYLE,
            0,
        )?;
        let default_icon = crate::native_system_resources::styled_drawable(
            &attrs,
            r::ACTIONBAR_HOMEASUPINDICATOR,
        )?
        .map(|drawable| Arc::new(Mutex::new(drawable)));
        attrs.recycle_classified()?;
        let toolbar_title = toolbar.label(false);
        let subtitle = toolbar.label(true);
        let nav = toolbar.navigation_icon();
        let default_icon = nav.clone().or(default_icon);
        let home_description = toolbar.navigation_description();
        let mut display = SHOW_TITLE | SHOW_HOME | USE_LOGO;
        if nav.is_some() {
            display |= HOME_AS_UP;
        }
        let navigation_menu = unsafe { MenuBuilder::new(context.clone())? };
        let home_item = navigation_menu.add(0, HOME_ITEM_ID, 0, toolbar_title.clone())?;
        let bar = Arc::new_cyclic(|same| Self {
            same: same.clone(),
            toolbar,
            original_callback: callback,
            invalidator: MenuInvalidator::new(same.clone()),
            _navigation_menu: navigation_menu,
            home_item,
            default_navigation_icon: default_icon,
            menu_visibility: MenuVisibility::default(),
            fields: Mutex::new(Fields {
                display,
                title_set: toolbar_title.is_some(),
                title: toolbar_title,
                subtitle,
                icon: None,
                logo: None,
                navigation_icon: nav,
                home_description,
                custom: None,
                menu_callbacks_set: false,
                menu_prepared: false,
                closing_menu: false,
                navigation_mode: 0,
                spinner: None,
            }),
        });
        let home_description = lock(&bar.fields).home_description.clone();
        unsafe {
            if display & HOME_AS_UP != 0
                && !super::system_views::nonempty(home_description.as_ref())?
            {
                bar.update_navigation_description()?;
                let description = bar.toolbar.navigation_description();
                let _retired = std::mem::replace(&mut lock(&bar.fields).home_description, description);
            }
            bar.toolbar
                .set_navigation_click_listener(Some(Arc::new(NavigationClick(bar.same.clone()))))?;
            let weak = bar.same.clone();
            bar.toolbar.set_menu_item_click_listener(Some(Arc::new(move |item| {
                weak.upgrade().map_or(Ok(false), |bar| bar.menu_item_selected(OPTIONS_PANEL, item))
            })));
            bar.set_window_title(window_title)?;
        }
        Ok(bar)
    }

    pub(crate) fn callback_binding(self: &Arc<Self>) -> WindowCallbackBinding {
        let callback: Arc<dyn WindowCallback> = self.clone();
        WindowCallbackReference::new(callback, None).inward_binding()
    }

    pub(crate) fn display_options(&self) -> i32 {
        lock(&self.fields).display
    }

    pub(crate) fn height(&self) -> i32 {
        self.toolbar.inherited_view().height()
    }

    pub(crate) fn is_showing(&self) -> bool {
        self.toolbar.inherited_view().visibility() == 0
    }

    pub(crate) unsafe fn set_showing(&self, showing: bool) -> Result<()> {
        let visibility = if showing { 0 } else { 8 };
        unsafe { self.toolbar.inherited_view().set_visibility(visibility) }
    }

    pub(crate) unsafe fn elevation(&self) -> Result<f32> {
        unsafe { self.toolbar.inherited_view().elevation() }
    }

    pub(crate) unsafe fn set_elevation(&self, value: f32) -> Result<()> {
        unsafe { self.toolbar.inherited_view().set_elevation(value) }
    }

    pub(crate) fn set_hide_on_content_scroll_enabled(&self, enabled: bool) -> Result<()> {
        if enabled {
            return Err(native_throwable_sdk::unsupported_operation_message(Some(
                crate::native_view::declaration_name!("Hide on content scroll is not supported in this action bar configuration."),
            )));
        }
        Ok(())
    }

    pub(crate) fn set_hide_offset(&self, offset: i32) -> Result<()> {
        if offset != 0 {
            return Err(native_throwable_sdk::unsupported_operation_message(Some(
                crate::native_view::declaration_name!("Setting an explicit action bar hide offset is not supported in this action bar configuration."),
            )));
        }
        Ok(())
    }

    pub(crate) fn title_text(&self, subtitle: bool) -> Option<TextRef> {
        self.toolbar.label(subtitle)
    }

    pub(crate) fn themed_context(&self) -> Result<Arc<dyn ViewContext>> {
        self.toolbar
            .inherited_view()
            .context()
            .cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) unsafe fn text_resource(&self, resource: u32) -> Result<TextRef> {
        let context = self.themed_context()?;
        let resources = unsafe { context.view_resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(
            unsafe { crate::native_system_resources::resources_text(&resources, resource)? }
                .resident(),
        )
    }

    pub(crate) unsafe fn set_background(
        &self,
        background: Option<DrawableReference>,
    ) -> Result<()> {
        unsafe {
            self.toolbar
                .inherited_view()
                .set_background_drawable(background)
        }
    }

    pub(crate) unsafe fn set_display_options(&self, value: i32, mask: i32) -> Result<()> {
        let (changed, options) = {
            let mut fields = lock(&self.fields);
            let before = fields.display;
            fields.display = (value & mask) | (before & !mask);
            (fields.display ^ before, fields.display)
        };
        if changed & HOME_AS_UP != 0 {
            if options & HOME_AS_UP != 0 {
                unsafe { self.update_navigation_description()? };
            }
            unsafe { self.update_navigation_icon()? };
        }
        if changed & (USE_LOGO | SHOW_HOME) != 0 {
            unsafe { self.update_logo()? };
        }
        if changed & SHOW_TITLE != 0 {
            let show = options & SHOW_TITLE != 0;
            let title = show.then(|| lock(&self.fields).title.clone()).flatten();
            unsafe { self.toolbar.set_label(false, title)? };
            let subtitle = show.then(|| lock(&self.fields).subtitle.clone()).flatten();
            unsafe { self.toolbar.set_label(true, subtitle)? };
        }
        if changed & SHOW_CUSTOM != 0 {
            let custom = lock(&self.fields).custom.clone();
            if let Some(custom) = custom {
                let reference = custom.rooted()?;
                if options & SHOW_CUSTOM != 0 {
                    unsafe {
                        self.add_custom(&reference)?;
                    }
                } else {
                    unsafe {
                        self.toolbar.group.remove_view(
                            Some(reference.allocation()?),
                            None,
                            Some(&reference),
                        )?;
                    }
                }
            }
        }
        Ok(())
    }

    unsafe fn add_custom(&self, view: &ViewReference) -> Result<()> {
        unsafe {
            self.toolbar
                .group
                .add_view_at_in_source(Some(view.allocation()?), -1, Some(view), None)
        }
    }

    unsafe fn ensure_spinner(&self) -> Result<Arc<Spinner>> {
        if let Some(spinner) = lock(&self.fields).spinner.clone() { return Ok(spinner); }
        let toolbar = self.toolbar.inherited_view();
        let context = toolbar.context().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let spinner = unsafe { Spinner::new(context, &ConstructorResources::framework(), None, 0,
            [ACTION_DROP_DOWN_STYLE, 0], MODE_THEME, None)? };
        let previous = lock(&self.fields).spinner.replace(spinner.clone());
        drop(previous);
        spinner.view().set_layout_params(Some(Arc::new(super::ToolbarLayoutParams::new(
            -2, -2, super::GRAVITY_START | super::GRAVITY_CENTER_VERTICAL, 0))))?;
        Ok(spinner)
    }

    pub(crate) unsafe fn set_navigation_mode(&self, mode: i32) -> Result<()> {
        if mode == 2 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                crate::native_view::declaration_name!("Tabs not supported in this configuration"))));
        }
        let (old, spinner) = {
            let fields = lock(&self.fields);
            (fields.navigation_mode, fields.spinner.clone())
        };
        if old == mode { return Ok(()); }
        if old == 1 {
            if let Some(spinner) = spinner {
                let child = spinner.view().reference()?;
                if child.view().parent()?.and_then(|parent| parent.field_view())
                    .is_some_and(|parent| Arc::ptr_eq(&parent, &self.toolbar.inherited_view())) {
                    unsafe { self.toolbar.group.remove_view(Some(child.allocation()?), None, Some(&child))? };
                }
            }
        }
        lock(&self.fields).navigation_mode = mode;
        match mode {
            0 => Ok(()),
            1 => {
                let spinner = unsafe { self.ensure_spinner()? };
                let child = spinner.view().reference()?;
                unsafe { self.toolbar.group.add_view_at_in_source(Some(child.allocation()?), 0, Some(&child), None) }
            }
            _ => {
                let message = format!("Invalid navigation mode {mode}").encode_utf16().collect::<Vec<_>>();
                Err(native_throwable_sdk::illegal_argument_message(Some(&message)))
            }
        }
    }

    pub(crate) unsafe fn set_list_navigation_callbacks(&self, adapter: Option<Arc<dyn SpinnerAdapter>>,
        listener: Arc<dyn ItemSelectedListener>) -> Result<()> {
        let spinner = unsafe { self.ensure_spinner()? };
        spinner.set_adapter(adapter)?;
        spinner.set_selected_listener(Some(listener));
        Ok(())
    }

    pub(crate) fn set_selected_navigation_item(&self, position: i32) -> Result<()> {
        let spinner = {
            let fields = lock(&self.fields);
            if fields.navigation_mode != 1 {
                return Err(native_throwable_sdk::illegal_state_message(Some(crate::native_view::declaration_name!(
                    "setSelectedNavigationIndex not valid for current navigation mode"))));
            }
            fields.spinner.clone()
        }.ok_or_else(|| native_throwable_sdk::illegal_state_message(Some(crate::native_view::declaration_name!(
            "Can't set dropdown selected position without an adapter"))))?;
        spinner.set_selection(position)
    }

    pub(crate) fn reject_tab_operation(&self) -> Result<()> {
        Err(native_throwable_sdk::unsupported_operation_message(Some(
            crate::native_view::declaration_name!("Tabs are not supported in toolbar action bars"),
        )))
    }

    pub(crate) unsafe fn set_custom_view(&self, view: Option<&ViewReference>) -> Result<()> {
        let params = view.map(|_| Arc::new(ActionBarLayoutParams::new(-2, -2, ActionBarLayoutParams::DEFAULT_GRAVITY)) as Arc<dyn LayoutParamsObject>);
        self.set_custom_view_with_layout(view, params)
    }

    pub(crate) unsafe fn set_custom_view_with_layout(&self, view: Option<&ViewReference>,
        params: Option<Arc<dyn LayoutParamsObject>>) -> Result<()> {
        if let Some(view) = view { view.view().set_layout_params(params)?; }
        let current = if self.display_options() & SHOW_CUSTOM != 0 {
            lock(&self.fields).custom.clone()
        } else {
            None
        };
        if let Some(current) = current {
            let current = current.rooted()?;
            unsafe {
                self.toolbar.group.remove_view(
                    Some(current.allocation()?),
                    None,
                    Some(&current),
                )?;
            }
        }
        let _retired = std::mem::replace(
            &mut lock(&self.fields).custom,
            view.map(ViewReference::inward_binding),
        );
        if self.display_options() & SHOW_CUSTOM != 0 {
            if let Some(view) = view {
                unsafe {
                    self.add_custom(view)?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn custom_view(&self) -> Result<Option<ViewReference>> {
        let view = lock(&self.fields).custom.clone();
        view.map(|view| view.rooted()).transpose()
    }

    pub(crate) unsafe fn inflate_custom_view(&self, resource: u32) -> Result<()> {
        use crate::native_layout_inflater::LayoutInflaterReference;
        let toolbar = self.toolbar.inherited_view();
        let context = toolbar
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let inflater = unsafe { context.layout_inflater_reference()? };
        let inflater = unsafe { LayoutInflaterReference::from_borrowed_reference(&inflater) }
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let custom = unsafe {
            inflater.inflate(
                resource,
                Some(toolbar.reference()?),
                false,
                &ConstructorResources::framework(),
            )?
        };
        unsafe { self.set_custom_view(Some(&custom)) }
    }

    pub(crate) unsafe fn set_window_title(&self, title: Option<TextRef>) -> Result<()> {
        if lock(&self.fields).title_set {
            return Ok(());
        }
        unsafe { self.set_title_inner(title, false) }
    }

    pub(crate) unsafe fn set_title(&self, title: Option<TextRef>) -> Result<()> {
        unsafe { self.set_title_inner(title, true) }
    }

    unsafe fn set_title_inner(&self, title: Option<TextRef>, explicit: bool) -> Result<()> {
        let (_retired, show) = {
            let mut fields = lock(&self.fields);
            fields.title_set |= explicit;
            let retired = std::mem::replace(&mut fields.title, title.clone());
            (retired, fields.display & SHOW_TITLE != 0)
        };
        if show {
            unsafe {
                self.toolbar.set_label(false, title)?;
            }
        }
        Ok(())
    }

    pub(crate) unsafe fn set_subtitle(&self, subtitle: Option<TextRef>) -> Result<()> {
        let _retired = std::mem::replace(&mut lock(&self.fields).subtitle, subtitle.clone());
        if self.display_options() & SHOW_TITLE != 0 {
            unsafe {
                self.toolbar.set_label(true, subtitle)?;
            }
        }
        Ok(())
    }

    pub(crate) unsafe fn set_icon_or_logo(
        &self,
        logo: bool,
        image: Option<DrawableReference>,
    ) -> Result<()> {
        let _retired = {
            let mut fields = lock(&self.fields);
            if logo {
                std::mem::replace(&mut fields.logo, image)
            } else {
                std::mem::replace(&mut fields.icon, image)
            }
        };
        unsafe { self.update_logo() }
    }

    unsafe fn update_logo(&self) -> Result<()> {
        let image = {
            let fields = lock(&self.fields);
            match fields.display & (USE_LOGO | SHOW_HOME) {
                3 => fields.logo.clone().or_else(|| fields.icon.clone()),
                SHOW_HOME => fields.icon.clone(),
                _ => None,
            }
        };
        unsafe { self.toolbar.set_logo(image) }
    }

    pub(crate) unsafe fn set_home_as_up_indicator(
        &self,
        icon: Option<DrawableReference>,
    ) -> Result<()> {
        let _retired = std::mem::replace(&mut lock(&self.fields).navigation_icon, icon);
        unsafe { self.update_navigation_icon() }
    }

    unsafe fn update_navigation_icon(&self) -> Result<()> {
        let icon = {
            let fields = lock(&self.fields);
            if fields.display & HOME_AS_UP != 0 {
                fields
                    .navigation_icon
                    .clone()
                    .or_else(|| self.default_navigation_icon.clone())
            } else {
                None
            }
        };
        unsafe {
            self.toolbar
                .set_navigation_icon(icon, &ConstructorResources::framework())
        }
    }

    pub(crate) unsafe fn set_home_content_description(&self, title: Option<TextRef>) -> Result<()> {
        let _retired = std::mem::replace(&mut lock(&self.fields).home_description, title);
        unsafe { self.update_navigation_description() }
    }

    unsafe fn update_navigation_description(&self) -> Result<()> {
        let description = {
            let fields = lock(&self.fields);
            if fields.display & HOME_AS_UP == 0 {
                return Ok(());
            }
            fields.home_description.clone()
        };
        let description = if super::system_views::nonempty(description.as_ref())? {
            description
        } else {
            Some(unsafe { self.text_resource(r::ACTION_BAR_UP_DESCRIPTION)? })
        };
        unsafe { self.toolbar.set_navigation_description(description) }
    }

    pub(crate) unsafe fn invalidate_options_menu(&self) -> Result<bool> {
        let view = self.toolbar.inherited_view().reference()?;
        view.remove_queued_action(self.invalidator.as_ref())?;
        unsafe {
            view.post_queued_on_animation(self.invalidator.clone())?;
        }
        Ok(true)
    }

    pub(crate) unsafe fn open_options_menu(&self) -> Result<bool> {
        unsafe { self.toolbar.show_overflow_menu() }
    }

    pub(crate) unsafe fn close_options_menu(&self) -> Result<bool> {
        unsafe { self.toolbar.hide_overflow_menu() }
    }

    pub(crate) fn set_default_display_home_as_up_enabled(&self, _enabled: bool) {}
    pub(crate) fn set_show_hide_animation_enabled(&self, _enabled: bool) {}
    pub(crate) fn on_configuration_changed(&self) {}

    pub(crate) fn collapse_action_view(&self) -> Result<bool> {
        self.toolbar.collapse_action_view()
    }

    pub(crate) unsafe fn on_menu_key_event(&self, event: &KeyEvent) -> Result<bool> {
        if event.action() == 1 {
            unsafe {
                self.open_options_menu()?;
            }
        }
        Ok(true)
    }

    pub(crate) unsafe fn on_key_shortcut(&self, key_code: i32, event: &KeyEvent) -> Result<bool> {
        const NUMERIC: i32 = 1;
        let menu = unsafe { self.toolbar.menu()? };
        let keys = crate::native_menu::key_character_map(event.device_id())?;
        menu.set_qwerty_mode(keys.key_character_map_keyboard_type() != NUMERIC)?;
        unsafe { menu.perform_shortcut(key_code, event, 0) }
    }

    pub(crate) fn destroy(&self) -> Result<()> {
        self.toolbar
            .inherited_view()
            .reference()?
            .remove_queued_action(self.invalidator.as_ref())
            .map(|_| ())
    }

    unsafe fn menu(&self) -> Result<Arc<MenuBuilder>> {
        if !lock(&self.fields).menu_callbacks_set {
            self.toolbar.set_menu_callbacks(
                Arc::new(PresenterEvents(self.same.clone())),
                Arc::new(MenuEvents(self.same.clone())),
            );
            lock(&self.fields).menu_callbacks_set = true;
        }
        unsafe { self.toolbar.menu() }
    }

    unsafe fn populate_options_menu(&self) -> Result<()> {
        let menu = unsafe { self.menu()? };
        menu.stop_dispatching();
        let result = (|| {
            menu.clear()?;
            if !self.create_panel_menu(OPTIONS_PANEL, &menu)?
                || !self.prepare_panel(OPTIONS_PANEL, None, &menu)?
            {
                menu.clear()?;
            }
            Ok(())
        })();
        menu.start_dispatching().and(result)
    }

    pub(crate) fn add_menu_visibility_listener(
        &self,
        listener: Option<(usize, Arc<VisibilityListener>)>,
    ) {
        self.menu_visibility.add(listener);
    }

    pub(crate) fn remove_menu_visibility_listener(&self, identity: Option<usize>) {
        self.menu_visibility.remove(identity);
    }

    pub(crate) fn start_action_mode(&self, _callback: Arc<dyn super::action_mode::Callback>)
        -> Result<Option<Arc<super::action_mode::StandaloneActionMode>>> {
        Ok(None)
    }

    pub(crate) fn dispatch_menu_visibility_changed(&self, visible: bool) -> Result<()> {
        self.menu_visibility.dispatch(visible)
    }
}

impl WindowCallback for ToolbarActionBar {
    #[allow(private_interfaces, reason = "ActionMode remains within Framework")]
    fn start_primary_action_mode(&self, callback: Arc<dyn super::action_mode::Callback>)
        -> Result<Option<Arc<super::action_mode::StandaloneActionMode>>> {
        self.original_callback.retain()?.owner().start_primary_action_mode(callback)
    }

    #[allow(private_interfaces, reason = "ActionMode remains within Framework")]
    fn action_mode_started(&self, mode: &Arc<super::action_mode::StandaloneActionMode>) -> Result<()> {
        self.original_callback.retain()?.owner().action_mode_started(mode)
    }

    #[allow(private_interfaces, reason = "ActionMode remains within Framework")]
    fn action_mode_finished(&self, mode: &Arc<super::action_mode::StandaloneActionMode>) -> Result<()> {
        self.original_callback.retain()?.owner().action_mode_finished(mode)
    }
    fn retain_source(self: Arc<Self>) -> Result<Option<Reference>> {
        Ok(self.original_callback.retain()?.retain_component_source())
    }
    unsafe fn dispatch_touch_event(&self, event: &MotionEvent) -> Result<bool> {
        unsafe { self.original_callback.retain()?.dispatch_touch_event(event) }
    }
    unsafe fn dispatch_key_event(&self, event: &KeyEvent) -> Result<bool> {
        unsafe { self.original_callback.retain()?.dispatch_key_event(event) }
    }
    unsafe fn dispatch_key_shortcut_event(&self, event: &KeyEvent) -> Result<bool> {
        unsafe {
            self.original_callback
                .retain()?
                .owner()
                .dispatch_key_shortcut_event(event)
        }
    }
    unsafe fn on_window_focus_changed(&self, focused: bool) -> Result<()> {
        unsafe {
            self.original_callback
                .retain()?
                .on_window_focus_changed(focused)
        }
    }
    unsafe fn on_attached_to_window(&self) -> Result<()> {
        unsafe { self.original_callback.retain()?.on_attached_to_window() }
    }
    unsafe fn on_detached_from_window(&self) -> Result<()> {
        unsafe { self.original_callback.retain()?.on_detached_from_window() }
    }
    unsafe fn on_content_changed(&self) -> Result<()> {
        unsafe {
            self.original_callback
                .retain()?
                .owner()
                .on_content_changed()
        }
    }
    unsafe fn on_window_attributes_changed(
        &self,
        attributes: &WindowAttributesReference,
    ) -> Result<()> {
        unsafe {
            self.original_callback
                .retain()?
                .owner()
                .on_window_attributes_changed(attributes)
        }
    }

    fn create_panel_menu(&self, feature: i32, menu: &MenuBuilder) -> Result<bool> {
        self.original_callback
            .retain()?
            .owner()
            .create_panel_menu(feature, menu)
    }

    fn prepare_panel(
        &self,
        feature: i32,
        view: Option<&ViewReference>,
        menu: &MenuBuilder,
    ) -> Result<bool> {
        let prepared = self
            .original_callback
            .retain()?
            .owner()
            .prepare_panel(feature, view, menu)?;
        if prepared {
            lock(&self.fields).menu_prepared = true;
        }
        Ok(prepared)
    }

    fn create_panel_view(&self, feature: i32) -> Result<Option<ViewReference>> {
        if feature != OPTIONS_PANEL {
            return self
                .original_callback
                .retain()?
                .owner()
                .create_panel_view(feature);
        }
        let view = self.toolbar.inherited_view();
        let context = view
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let panel = unsafe {
            View::new_context_with_class(
                Some(context.clone()),
                crate::native_view::declaration_name!("android.view.View"),
                &ConstructorResources::framework(),
                None,
            )?
        };
        panel.reference().map(Some)
    }

    fn menu_item_selected(&self, feature: i32, item: &Arc<MenuItem>) -> Result<bool> {
        self.original_callback
            .retain()?
            .owner()
            .menu_item_selected(feature, item)
    }

    fn menu_opened(&self, feature: i32, menu: Option<&MenuBuilder>) -> Result<bool> {
        self.original_callback
            .retain()?
            .owner()
            .menu_opened(feature, menu)
    }

    fn panel_closed(&self, feature: i32, menu: Option<&MenuBuilder>) -> Result<()> {
        self.original_callback
            .retain()?
            .owner()
            .panel_closed(feature, menu)
    }
}

struct NavigationClick(Weak<ToolbarActionBar>);
impl OnClickListener for NavigationClick {
    fn source_root(&self) -> Result<Option<Reference>> {
        Ok(None)
    }
    unsafe fn on_click(&self, _view: &ViewReference) -> Result<()> {
        if let Some(bar) = self.0.upgrade() {
            let prepared = lock(&bar.fields).menu_prepared;
            if prepared {
                bar.menu_item_selected(OPTIONS_PANEL, &bar.home_item)?;
            }
        }
        Ok(())
    }
}

struct MenuEvents(Weak<ToolbarActionBar>);
impl Callback for MenuEvents {
    fn item_selected(&self, _menu: &MenuBuilder, _item: &Arc<MenuItem>) -> Result<bool> {
        Ok(false)
    }
    fn mode_changed(&self, menu: &MenuBuilder) -> Result<()> {
        let Some(bar) = self.0.upgrade() else {
            return Ok(());
        };
        if bar.toolbar.is_overflow_menu_showing() {
            bar.panel_closed(ACTION_BAR, Some(menu))?;
        } else if bar.prepare_panel(OPTIONS_PANEL, None, menu)? {
            bar.menu_opened(ACTION_BAR, Some(menu))?;
        }
        Ok(())
    }
}

struct PresenterEvents(Weak<ToolbarActionBar>);
impl PresenterCallback for PresenterEvents {
    fn menu_closed(&self, menu: &MenuBuilder, _all: bool) -> Result<()> {
        let Some(bar) = self.0.upgrade() else {
            return Ok(());
        };
        {
            let mut fields = lock(&bar.fields);
            if fields.closing_menu {
                return Ok(());
            }
            fields.closing_menu = true;
        }
        unsafe { bar.toolbar.dismiss_popup_menus()? };
        bar.panel_closed(ACTION_BAR, Some(menu))?;
        lock(&bar.fields).closing_menu = false;
        Ok(())
    }

    fn submenu_opened(&self, menu: Option<&MenuBuilder>) -> Result<bool> {
        let Some(bar) = self.0.upgrade() else {
            return Ok(false);
        };
        bar.menu_opened(ACTION_BAR, menu)?;
        Ok(true)
    }
}

struct MenuInvalidator {
    same: Weak<Self>,
    bar: Weak<ToolbarActionBar>,
    token: CallbackToken,
    animation: RunnableCallback,
}

impl MenuInvalidator {
    fn new(bar: Weak<ToolbarActionBar>) -> Arc<Self> {
        Arc::new_cyclic(|same| {
            let owner = same.clone();
            Self {
                same: same.clone(),
                bar,
                token: CallbackToken::new(),
                animation: RunnableCallback::new(move || {
                    if let Some(invalidator) = owner.upgrade() {
                        unsafe {
                            <Self as QueuedViewAction>::run(invalidator.as_ref())?;
                        }
                    }
                    Ok(())
                }),
            }
        })
    }
}

impl QueuedViewAction for MenuInvalidator {
    fn callback_token(&self) -> CallbackToken {
        self.token
    }
    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>> {
        Ok(self
            .same
            .upgrade()
            .map(|value| QueuedActionRoot::new(value, None)))
    }
    fn choreographer_callback(&self) -> Option<&RunnableCallback> {
        Some(&self.animation)
    }
    unsafe fn run(&self) -> Result<()> {
        if let Some(bar) = self.bar.upgrade() {
            unsafe {
                bar.populate_options_menu()?;
            }
        }
        Ok(())
    }
}

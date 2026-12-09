// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/MenuInflater.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/com/android/internal/app/ToolbarActionBar.java
//   Copyright (C) 2014 The Android Open Source Project
// frameworks/base/core/java/com/android/internal/app/WindowDecorActionBar.java
//   Copyright (C) 2010 The Android Open Source Project

//! Activity's Toolbar ActionBar lifecycle and Window.Callback menu routing.
use super::{ActivityBaseReference, ActivityCallbackReference};
use crate::{
    native_activity_client::image_abi::OptionsMenuOperation,
    native_key_event::KeyEvent,
    native_menu::{MenuBuilder, MenuItem}, native_spannable::TextRef,
    native_toolbar::{action_bar::{ToolbarActionBar, VisibilityListener}, window_decor_action_bar::{unpaired, WindowDecorActionBar}},
    native_view::{DrawableReference, LayoutParamsObject, ViewContext, ViewReference},
};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, PoisonError};

type Result<T> = std::result::Result<T, CallbackFailure>;

#[derive(Clone)]
pub(super) enum ActivityActionBar {
    Toolbar(Arc<ToolbarActionBar>),
    WindowDecor(Arc<WindowDecorActionBar>),
}

// Same methods on the two original ActionBar owners. Their distinct policies
// (window callbacks, navigation and visibility) stay with the original class.
macro_rules! forward_action_bar {
    (safe $name:ident($($arg:ident: $kind:ty),*) -> $output:ty) => {
        pub(super) fn $name(&self, $($arg: $kind),*) -> $output {
            match self {
                Self::Toolbar(bar) => bar.$name($($arg),*),
                Self::WindowDecor(bar) => bar.$name($($arg),*),
            }
        }
    };
    (unsafe $name:ident($($arg:ident: $kind:ty),*) -> $output:ty) => {
        pub(super) unsafe fn $name(&self, $($arg: $kind),*) -> $output {
            match self {
                Self::Toolbar(bar) => unsafe { bar.$name($($arg),*) },
                Self::WindowDecor(bar) => unsafe { bar.$name($($arg),*) },
            }
        }
    };
}

impl ActivityActionBar {
    forward_action_bar!(safe themed_context() -> Result<Arc<dyn ViewContext>>);
    forward_action_bar!(safe display_options() -> i32);
    forward_action_bar!(safe title_text(subtitle: bool) -> Option<TextRef>);
    forward_action_bar!(safe custom_view() -> Result<Option<ViewReference>>);
    forward_action_bar!(unsafe elevation() -> Result<f32>);
    forward_action_bar!(safe collapse_action_view() -> Result<bool>);
    forward_action_bar!(safe set_show_hide_animation_enabled(enabled: bool) -> ());
    forward_action_bar!(safe set_hide_on_content_scroll_enabled(enabled: bool) -> Result<()>);
    forward_action_bar!(safe add_menu_visibility_listener(listener: Option<(usize, Arc<VisibilityListener>)>) -> ());
    forward_action_bar!(safe remove_menu_visibility_listener(identity: Option<usize>) -> ());
    forward_action_bar!(safe dispatch_menu_visibility_changed(visible: bool) -> Result<()>);
    forward_action_bar!(unsafe set_display_options(value: i32, mask: i32) -> Result<()>);
    forward_action_bar!(unsafe set_elevation(value: f32) -> Result<()>);
    forward_action_bar!(unsafe set_showing(showing: bool) -> Result<()>);
    forward_action_bar!(unsafe set_window_title(title: Option<TextRef>) -> Result<()>);
    forward_action_bar!(unsafe set_title(title: Option<TextRef>) -> Result<()>);
    forward_action_bar!(unsafe set_subtitle(title: Option<TextRef>) -> Result<()>);
    forward_action_bar!(unsafe set_icon_or_logo(logo: bool, image: Option<DrawableReference>) -> Result<()>);
    forward_action_bar!(unsafe set_home_as_up_indicator(image: Option<DrawableReference>) -> Result<()>);
    forward_action_bar!(unsafe set_home_content_description(text: Option<TextRef>) -> Result<()>);
    forward_action_bar!(unsafe set_custom_view(view: Option<&ViewReference>) -> Result<()>);
    forward_action_bar!(unsafe set_custom_view_with_layout(view: Option<&ViewReference>, params: Option<Arc<dyn LayoutParamsObject>>) -> Result<()>);
    forward_action_bar!(unsafe inflate_custom_view(resource: u32) -> Result<()>);
    forward_action_bar!(safe set_hide_offset(offset: i32) -> Result<()>);

    pub(super) fn height(&self) -> Result<i32> {
        match self { Self::Toolbar(bar) => Ok(bar.height()), Self::WindowDecor(bar) => bar.height() }
    }

    pub(super) fn is_showing(&self) -> Result<bool> {
        match self { Self::Toolbar(bar) => Ok(bar.is_showing()), Self::WindowDecor(bar) => bar.is_showing() }
    }

    pub(super) fn hide_offset(&self) -> Result<i32> {
        match self { Self::Toolbar(_) => Ok(0), Self::WindowDecor(bar) => bar.hide_offset() }
    }

    pub(super) unsafe fn set_background(&self, position: u32, image: Option<DrawableReference>) -> Result<()> {
        match self {
            Self::Toolbar(bar) if position == 3 => unsafe { bar.set_background(image) },
            Self::Toolbar(_) => Ok(()),
            Self::WindowDecor(bar) => unsafe { bar.set_background(position, image) },
        }
    }

    pub(super) unsafe fn text_resource(&self, resource: u32) -> Result<TextRef> {
        match self {
            Self::Toolbar(bar) => unsafe { bar.text_resource(resource) },
            Self::WindowDecor(bar) => {
                let context = bar.toolbar_context()?;
                let resources = unsafe { context.view_resources()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                Ok(unsafe { crate::native_system_resources::resources_text(&resources, resource)? }.resident())
            }
        }
    }

    pub(super) unsafe fn drawable_resource(&self, resource: u32) -> Result<Option<DrawableReference>> {
        let context = match self { Self::Toolbar(bar) => bar.themed_context()?, Self::WindowDecor(bar) => bar.toolbar_context()? };
        unsafe { crate::native_toolbar::action_bar::drawable_resource(context.as_ref(), resource) }
    }

    pub(super) unsafe fn set_default_display_home_as_up_enabled(&self, enabled: bool) -> Result<()> {
        match self {
            Self::Toolbar(bar) => { bar.set_default_display_home_as_up_enabled(enabled); Ok(()) },
            Self::WindowDecor(bar) => unsafe { bar.set_default_display_home_as_up_enabled(enabled) },
        }
    }

    pub(super) fn on_configuration_changed(&self) {
        if let Self::Toolbar(bar) = self { bar.on_configuration_changed(); }
    }

    pub(super) unsafe fn on_menu_key_event(&self, event: &KeyEvent) -> Result<bool> {
        match self { Self::Toolbar(bar) => unsafe { bar.on_menu_key_event(event) }, Self::WindowDecor(_) => Ok(false) }
    }

    pub(super) unsafe fn on_key_shortcut(&self, code: i32, event: &KeyEvent) -> Result<bool> {
        match self { Self::Toolbar(bar) => unsafe { bar.on_key_shortcut(code, event) }, Self::WindowDecor(_) => Ok(false) }
    }

    pub(super) fn destroy(&self) -> Result<()> {
        match self { Self::Toolbar(bar) => bar.destroy(), Self::WindowDecor(_) => Ok(()) }
    }
}

impl ActivityBaseReference {
    pub(super) fn inherited_primary_action_mode(&self, callback: Arc<dyn crate::native_toolbar::action_mode::Callback>)
        -> Result<Option<Arc<crate::native_toolbar::action_mode::StandaloneActionMode>>> {
        let Some(bar) = (unsafe { self.get_action_bar()? }) else { return Ok(None); };
        match bar {
            ActivityActionBar::Toolbar(bar) => bar.start_action_mode(callback),
            ActivityActionBar::WindowDecor(_) => Err(unpaired("WindowDecorActionBar contextual ActionMode")),
        }
    }

    pub(super) fn action_bar(&self) -> Option<ActivityActionBar> {
        self.0
            .action_bar
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(super) unsafe fn super_on_menu_opened(&self, feature: i32) -> Result<bool> {
        if feature == 8 {
            if let Some(bar) = unsafe { self.get_action_bar()? } {
                bar.dispatch_menu_visibility_changed(true)?;
            } else {
                crate::native_log_output::error_record(crate::native_log_output::MAIN, "Activity",
                    "Tried to open action bar menu with no action bar");
            }
        }
        Ok(true)
    }

    pub(super) unsafe fn super_on_panel_closed(&self, feature: i32, menu: Option<&MenuBuilder>)
        -> Result<()> {
        match feature {
            0 => {
                self.fragments().manager().close_options_menu(menu)?;
                self.paired_callback()?.menu_closed(false, menu)
            }
            6 => self.paired_callback()?.menu_closed(true, menu),
            8 => unsafe { self.get_action_bar()? }
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .dispatch_menu_visibility_changed(false),
            _ => Ok(()),
        }
    }

    pub(super) unsafe fn options_menu_inflater(&self)
        -> Result<Arc<crate::native_menu::inflater::MenuInflater>> {
        let existing = self.0.menu_inflater.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(existing) = existing {
            return Ok(existing);
        }
        let context: Arc<dyn crate::native_view::ViewContext> = if let Some(bar) = unsafe { self.get_action_bar()? } {
            bar.themed_context()?
        } else {
            self.0.window_context.lock().unwrap_or_else(PoisonError::into_inner)
                .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?
        };
        let owner = self.paired_callback()?.inward_binding();
        let inflater = Arc::new(crate::native_menu::inflater::MenuInflater::for_activity(context, owner));
        let retired = self.0.menu_inflater.lock().unwrap_or_else(PoisonError::into_inner)
            .replace(inflater.clone());
        drop(retired);
        Ok(inflater)
    }

    pub(super) fn super_on_menu_closed(&self, context: bool, menu: Option<&MenuBuilder>) -> Result<()> {
        if let Some(parent) = self.parent_menu_callback()? {
            parent.menu_closed(context, menu)?;
        }
        Ok(())
    }

    fn parent_menu_callback(&self) -> Result<Option<ActivityCallbackReference>> {
        let binding = self.0.attachment.lock().unwrap_or_else(PoisonError::into_inner).parent.clone();
        binding.map(|parent| parent.retain()).transpose()
    }

    pub(super) fn super_on_options_menu(&self, prepare: bool, menu: &MenuBuilder) -> Result<bool> {
        self.parent_menu_callback()?.map_or(Ok(true), |parent| parent.options_menu(prepare, menu))
    }

    pub(super) fn super_on_menu_item_selected(&self, context: bool, item: &Arc<MenuItem>) -> Result<bool> {
        self.parent_menu_callback()?.map_or(Ok(false), |parent| parent.select_menu_item(context, item))
    }

    pub(super) unsafe fn options_menu(&self, operation: OptionsMenuOperation) -> Result<()> {
        let window = self.0.window.lock().unwrap_or_else(PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !unsafe { window.borrow_on_owner() }.window().has_feature(0) {
            return Ok(());
        }
        if let Some(ActivityActionBar::Toolbar(bar)) = self.action_bar() {
            let handled = unsafe { match operation {
                OptionsMenuOperation::Open => bar.open_options_menu(),
                OptionsMenuOperation::Close => bar.close_options_menu(),
                OptionsMenuOperation::Invalidate => bar.invalidate_options_menu(),
            } }?;
            if handled {
                return Ok(());
            }
        }
        let window = self.0.window.lock().unwrap_or_else(PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let window = unsafe { window.borrow_on_owner() };
        unsafe { match operation {
            OptionsMenuOperation::Open => window.set_options_panel_visible(true),
            OptionsMenuOperation::Close => window.set_options_panel_visible(false),
            OptionsMenuOperation::Invalidate => window.invalidate_options_panel(),
        } }
    }

    pub(super) unsafe fn get_action_bar(&self) -> Result<Option<ActivityActionBar>> {
        unsafe {
            self.init_window_decor_action_bar()?;
        }
        Ok(self.action_bar())
    }

    pub(super) unsafe fn set_action_bar(&self, toolbar: Option<&ViewReference>) -> Result<()> {
        let callback = self.paired_callback()?;
        let window = self
            .0
            .window
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let window = window.borrow_on_owner();
        unsafe {
            window.get_decor_view()?;
        }
        let origin = callback.window_callback_reference().inward_binding();
        if matches!(unsafe { self.get_action_bar()? }, Some(ActivityActionBar::WindowDecor(_))) {
            let description = "This Activity already has an action bar supplied by the window decor. Do not request Window.FEATURE_ACTION_BAR and set android:windowActionBar to false in your theme to use a Toolbar instead.";
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &description.encode_utf16().collect::<Vec<_>>(),
            )));
        }
        let retired_inflater = self.0.menu_inflater.lock()
            .unwrap_or_else(PoisonError::into_inner).take();
        drop(retired_inflater);
        if let Some(previous) = self.action_bar() {
            previous.destroy()?;
        }
        let next = if let Some(toolbar) = toolbar {
            let allocation = toolbar.allocation()?;
            let toolbar = allocation
                .native_toolbar()
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            let title = self
                .0
                .attachment
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .title
                .clone();
            Some(unsafe { ToolbarActionBar::new(toolbar, title, origin.clone())? })
        } else {
            None
        };
        let callback = next.as_ref().map_or(origin, |bar| bar.callback_binding());
        let old = std::mem::replace(
            &mut *self
                .0
                .action_bar
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
            next.clone().map(ActivityActionBar::Toolbar),
        );
        window.window().set_callback(Some(callback));
        drop(old);
        if window.window().has_feature(0) {
            if let Some(bar) = next {
                unsafe {
                    bar.invalidate_options_menu()?;
                }
            } else {
                window.invalidate_options_panel()?;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn finish_after_transition(
        &self,
        callback: &ActivityCallbackReference,
    ) -> Result<()> {
        if !self.0.transition_state.start_exit_back_transition()? {
            unsafe {
                callback.finish()?;
            }
        }
        Ok(())
    }

    pub(super) fn navigate_up_without_parent(&self) -> Result<bool> {
        let info = self
            .0
            .attachment
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .activity_info
            .clone();
        if info.is_some_and(|info| info.activity_parent_activity_name.is_some()) {
            return Err(CallbackFailure::new(std::io::Error::other(
                "NativeBoundary: Activity.navigateUpTo declared parent",
            )));
        }
        Ok(false)
    }
}

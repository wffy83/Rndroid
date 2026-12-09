// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/app/WindowDecorActionBar.java
//   Copyright (C) 2010 The Android Open Source Project

//! Activity's WindowDecorActionBar, operating on the Views in its own PhoneWindow.
use super::{action_bar::{MenuVisibility, VisibilityListener, HOME_AS_UP}, r, widget_wrapper::ToolbarWidgetWrapper};
use crate::{
    native_spannable::TextRef,
    native_view::{DrawableReference, LayoutParamsObject, ViewBinding, ViewContext, ViewReference},
};
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16 as _;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

type Result<T> = std::result::Result<T, CallbackFailure>;
const VISIBLE: i32 = 0;
const GONE: i32 = 8;

struct Fields {
    themed_context: Option<Arc<dyn ViewContext>>,
    display_home_as_up_set: bool,
    window_visibility: i32,
    animate: bool,
    content_animations: bool,
    hidden_by_app: bool,
    hidden_by_system: bool,
    showing: bool,
}

pub(crate) struct WindowDecorActionBar {
    overlay: ViewBinding,
    container: ViewBinding,
    split: Option<ViewBinding>,
    content: Option<ViewBinding>,
    toolbar: Arc<ToolbarWidgetWrapper>,
    menu_visibility: MenuVisibility,
    fields: Mutex<Fields>,
}

impl WindowDecorActionBar {
    pub(crate) unsafe fn new(decor: &ViewReference, overlay_mode: bool) -> Result<Arc<Self>> {
        let incompatible = || native_throwable_sdk::illegal_state_message(Some(
            &"WindowDecorActionBar can only be used with a compatible window decor layout".to_utf16_vec()));
        let overlay = decor.find_view_by_id(r::DECOR_CONTENT_PARENT as i32)?.ok_or_else(incompatible)?;
        let allocation = overlay.allocation()?;
        let layout = allocation.native_action_bar_overlay_layout().ok_or_else(incompatible)?;
        let toolbar = layout.decor_toolbar()?;
        let context = decor.find_view_by_id(r::ACTION_CONTEXT_BAR as i32)?.ok_or_else(incompatible)?;
        context.allocation()?.native_action_bar_context_view().ok_or_else(incompatible)?;
        let container = decor.find_view_by_id(r::ACTION_BAR_CONTAINER as i32)?.ok_or_else(incompatible)?;
        container.allocation()?.native_action_bar_container().ok_or_else(incompatible)?;
        let split = decor.find_view_by_id(r::SPLIT_ACTION_BAR as i32)?.map(|view| {
            view.allocation()?.native_action_bar_container().ok_or_else(incompatible)?;
            Ok::<_, CallbackFailure>(view.inward_binding())
        }).transpose()?;
        let context = toolbar.context()?;
        let theme = unsafe { context.view_theme()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let home_as_up = toolbar.display_options() & HOME_AS_UP != 0;
        let content = if overlay_mode { None } else {
            decor.find_view_by_id(r::CONTENT as i32)?.map(|view| view.inward_binding())
        };
        let bar = Arc::new(Self {
            overlay: overlay.inward_binding(), container: container.inward_binding(), split, content, toolbar,
            menu_visibility: MenuVisibility::default(),
            fields: Mutex::new(Fields {
                themed_context: None, display_home_as_up_set: home_as_up,
                window_visibility: VISIBLE, animate: false, content_animations: true,
                hidden_by_app: false, hidden_by_system: false, showing: true,
            }),
        });
        layout.set_action_bar_visibility_callback(Some(Arc::downgrade(&bar)))?;
        let mut style = theme.obtain_styled_attributes_null_classified(&r::ACTIONBAR, r::ACTION_BAR_STYLE, 0)?;
        if style.get_boolean_classified(r::ACTIONBAR_HIDEONCONTENTSCROLL, false)? {
            bar.set_hide_on_content_scroll_enabled(true)?;
        }
        let elevation = style.get_dimension_pixel_size(r::ACTIONBAR_ELEVATION, 0)?;
        if elevation != 0 { unsafe { bar.set_elevation(elevation as f32)?; } }
        style.recycle_classified()?;
        Ok(bar)
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with_layout<R>(&self, call: impl FnOnce(&super::action_bar_overlay_layout::ActionBarOverlayLayout) -> Result<R>) -> Result<R> {
        let source = self.overlay.rooted()?;
        let allocation = source.allocation()?;
        call(allocation.native_action_bar_overlay_layout().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }

    pub(crate) fn themed_context(&self) -> Result<Arc<dyn ViewContext>> {
        if let Some(context) = self.fields().themed_context.clone() { return Ok(context); }
        let context = self.toolbar.context()?;
        let theme = unsafe { context.view_theme()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = theme.obtain_styled_attributes_null_classified(&[r::ACTION_BAR_WIDGET_THEME], 0, 0)?;
        let resource = attributes.get_resource_id_classified(0, 0)? as u32;
        attributes.recycle_classified()?;
        let context = if resource == 0 { context } else { unsafe { context.wrap_theme(resource)? } };
        self.fields().themed_context = Some(context.clone());
        Ok(context)
    }

    pub(crate) fn display_options(&self) -> i32 { self.toolbar.display_options() }
    pub(crate) fn toolbar_context(&self) -> Result<Arc<dyn ViewContext>> { self.toolbar.context() }

    pub(crate) unsafe fn set_display_options(&self, value: i32, mask: i32) -> Result<()> {
        if mask & HOME_AS_UP != 0 { self.fields().display_home_as_up_set = true; }
        unsafe { self.toolbar.set_display_options(value, mask) }
    }

    pub(crate) unsafe fn set_default_display_home_as_up_enabled(&self, enabled: bool) -> Result<()> {
        if !self.fields().display_home_as_up_set {
            unsafe { self.set_display_options(if enabled { HOME_AS_UP } else { 0 }, HOME_AS_UP)?; }
        }
        Ok(())
    }

    pub(crate) unsafe fn set_window_title(&self, title: Option<TextRef>) -> Result<()> { unsafe { self.toolbar.set_window_title(title) } }
    pub(crate) unsafe fn set_title(&self, title: Option<TextRef>) -> Result<()> { unsafe { self.toolbar.set_label(false, title, true) } }
    pub(crate) unsafe fn set_subtitle(&self, title: Option<TextRef>) -> Result<()> { unsafe { self.toolbar.set_label(true, title, false) } }
    pub(crate) fn title_text(&self, subtitle: bool) -> Option<TextRef> { self.toolbar.label(subtitle) }
    pub(crate) unsafe fn set_icon_or_logo(&self, logo: bool, image: Option<DrawableReference>) -> Result<()> {
        unsafe { self.toolbar.set_icon_or_logo(logo, image) }
    }
    pub(crate) unsafe fn set_home_as_up_indicator(&self, image: Option<DrawableReference>) -> Result<()> {
        unsafe { self.toolbar.set_home_as_up_indicator(image) }
    }
    pub(crate) unsafe fn set_home_content_description(&self, text: Option<TextRef>) -> Result<()> {
        unsafe { self.toolbar.set_home_content_description(text) }
    }

    pub(crate) fn custom_view(&self) -> Result<Option<ViewReference>> { self.toolbar.custom_view() }
    pub(crate) unsafe fn set_custom_view(&self, view: Option<&ViewReference>) -> Result<()> {
        unsafe { self.toolbar.set_custom_view(view) }
    }
    pub(crate) unsafe fn set_custom_view_with_layout(&self, view: Option<&ViewReference>, params: Option<Arc<dyn LayoutParamsObject>>) -> Result<()> {
        if let Some(view) = view { view.view().set_layout_params(params)?; }
        unsafe { self.toolbar.set_custom_view(view) }
    }
    pub(crate) unsafe fn inflate_custom_view(&self, resource: u32) -> Result<()> {
        unsafe { self.toolbar.inflate_custom_view(&self.themed_context()?, resource) }
    }

    pub(crate) fn add_menu_visibility_listener(&self, listener: Option<(usize, Arc<VisibilityListener>)>) { self.menu_visibility.add(listener); }
    pub(crate) fn remove_menu_visibility_listener(&self, identity: Option<usize>) { self.menu_visibility.remove(identity); }
    pub(crate) fn dispatch_menu_visibility_changed(&self, visible: bool) -> Result<()> { self.menu_visibility.dispatch(visible) }

    pub(crate) fn collapse_action_view(&self) -> Result<bool> { self.toolbar.collapse_action_view() }

    pub(crate) fn on_window_visibility_changed(&self, visibility: i32) { self.fields().window_visibility = visibility; }
    pub(crate) fn set_show_hide_animation_enabled(&self, enabled: bool) { self.fields().animate = enabled; }

    pub(crate) unsafe fn on_system_visibility(&self, stable: bool, bar_visible: bool) -> Result<()> {
        {
            let mut fields = self.fields();
            fields.content_animations = !stable;
            fields.hidden_by_system = stable && !bar_visible;
        }
        unsafe { self.update_visibility(true) }
    }

    pub(crate) unsafe fn set_showing(&self, showing: bool) -> Result<()> {
        self.fields().hidden_by_app = !showing;
        unsafe { self.update_visibility(false) }
    }

    unsafe fn update_visibility(&self, from_system: bool) -> Result<()> {
        let (showing, animate, translate_content) = {
            let fields = self.fields();
            let showing = !fields.hidden_by_app && !fields.hidden_by_system;
            if showing == fields.showing { return Ok(()); }
            (showing, fields.window_visibility == VISIBLE && (fields.animate || from_system), fields.content_animations)
        };
        if animate { return Err(unpaired("WindowDecorActionBar show/hide animation")); }
        self.fields().showing = showing;
        let source = self.container.rooted()?;
        let view = source.view();
        if showing { unsafe { view.set_alpha(1.0)?; } }
        if showing || translate_content { unsafe { view.set_translation_y(0.0)?; } }
        if translate_content {
            if let Some(content) = &self.content { unsafe { content.rooted()?.view().set_translation_y(0.0)?; } }
        }
        unsafe { view.set_visibility(if showing { VISIBLE } else { GONE })?; }
        source.allocation()?.native_action_bar_container().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_transitioning(false)?;
        self.with_layout(|layout| layout.request_apply_insets())
    }

    pub(crate) fn height(&self) -> Result<i32> { Ok(self.container.rooted()?.view().height()) }
    pub(crate) fn is_showing(&self) -> Result<bool> {
        let height = self.height()?;
        let showing = self.fields().showing;
        Ok(showing && (height == 0 || self.hide_offset()? < height))
    }

    pub(crate) unsafe fn set_elevation(&self, value: f32) -> Result<()> {
        unsafe { self.container.rooted()?.view().set_elevation(value)?; }
        if let Some(split) = &self.split { unsafe { split.rooted()?.view().set_elevation(value)?; } }
        Ok(())
    }
    pub(crate) unsafe fn elevation(&self) -> Result<f32> { unsafe { self.container.rooted()?.view().elevation() } }

    pub(crate) unsafe fn set_background(&self, position: u32, image: Option<DrawableReference>) -> Result<()> {
        if position == 5 && self.split.is_none() { return Ok(()); }
        let view = if position == 5 { self.split.as_ref().unwrap_or(&self.container) } else { &self.container };
        let source = view.rooted()?;
        let allocation = source.allocation()?;
        let container = allocation.native_action_bar_container().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe {
            match position {
                3 => container.set_primary_background(image),
                4 => container.set_stacked_background(image),
                5 => container.set_split_background(image),
                _ => Err(native_throwable_sdk::illegal_argument_message(None)),
            }
        }
    }

    pub(crate) fn hide_offset(&self) -> Result<i32> {
        Ok((unsafe { self.container.rooted()?.view().transition_translation()? }[1] as i32).wrapping_neg())
    }
    pub(crate) fn set_hide_offset(&self, offset: i32) -> Result<()> {
        if offset != 0 && !self.with_layout(|layout| Ok(layout.is_in_overlay_mode()))? {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Action bar must be in overlay mode (Window.FEATURE_OVERLAY_ACTION_BAR) to set a non-zero hide offset".to_utf16_vec())));
        }
        let source = self.container.rooted()?;
        unsafe { source.view().set_translation_y(-(offset.clamp(0, source.view().height()) as f32)) }
    }
    pub(crate) fn set_hide_on_content_scroll_enabled(&self, enabled: bool) -> Result<()> {
        if !enabled { return Ok(()); }
        if !self.with_layout(|layout| Ok(layout.is_in_overlay_mode()))? {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Action bar must be in overlay mode (Window.FEATURE_OVERLAY_ACTION_BAR) to enable hide on content scroll".to_utf16_vec())));
        }
        Err(unpaired("WindowDecorActionBar hide on content scroll"))
    }
}

pub(crate) fn unpaired(operation: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, operation))
}

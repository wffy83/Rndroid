// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/Toolbar.java
// Copyright (C) 2014 The Android Open Source Project

//! Original android.widget.Toolbar implementation folded into the Framework artifact.
use native_handler_runtime::CallbackFailure;
use crate::native_image_view::ImageView;
use native_system_resources_client::XmlResourceParser;
use crate::native_view::{
    ConstructorResources, DrawableReference, LayoutParams, LayoutParamsObject, MarginLayoutParams,
    MeasureSpec, View, ViewContext, ViewGroup, ViewGroupLayout, ViewObject, ViewReference,
};
use std::sync::{Arc, Mutex, Weak};
use action_menu::{ActionMenuPresenter, ActionMenuView};
use crate::{
    native_abs_saved_state::SavedStateLease,
    native_menu::{Callback as MenuCallback, MenuBuilder, Presenter, PresenterCallback},
    native_spannable::TextRef, native_view::ViewBinding,
};

pub(crate) mod r {
    include!(concat!(env!("OUT_DIR"), "/toolbar_ids.rs"));
}

#[cfg(target_os = "android")]
mod sdk;
pub(crate) mod action_menu;
mod expanded;
pub(crate) mod saved_state;
mod system_views;
pub(crate) mod action_bar;
pub(crate) mod context_view;
pub(crate) mod action_mode;
pub(crate) mod action_bar_container;
pub(crate) mod action_bar_overlay_layout;
pub(crate) mod widget_wrapper;
pub(crate) mod window_decor_action_bar;

const UNDEFINED_INSET: i32 = i32::MIN;
const GRAVITY_TOP: i32 = 0x30;
const GRAVITY_BOTTOM: i32 = 0x50;
const GRAVITY_CENTER_VERTICAL: i32 = 0x10;
const GRAVITY_VERTICAL_MASK: i32 = 0x70;
const GRAVITY_LEFT: i32 = 0x03;
const GRAVITY_RIGHT: i32 = 0x05;
const GRAVITY_START: i32 = 0x0080_0003;
const GRAVITY_CENTER_HORIZONTAL: i32 = 0x01;
const GRAVITY_HORIZONTAL_MASK: i32 = 0x07;
const ANDROID_LAYOUT_GRAVITY_ATTR: u32 = 0x0101_00b3;

const VIEW_TYPE_CUSTOM: i32 = 0;
const VIEW_TYPE_SYSTEM: i32 = 1;
const VIEW_TYPE_EXPANDED: i32 = 2;

#[derive(Clone, Copy)]
struct RtlSpacingHelper {
    left: i32,
    right: i32,
    start: i32,
    end: i32,
    explicit_left: i32,
    explicit_right: i32,
    is_rtl: bool,
    is_relative: bool,
}

impl Default for RtlSpacingHelper {
    fn default() -> Self {
        Self {
            left: 0,
            right: 0,
            start: UNDEFINED_INSET,
            end: UNDEFINED_INSET,
            explicit_left: 0,
            explicit_right: 0,
            is_rtl: false,
            is_relative: false,
        }
    }
}

impl RtlSpacingHelper {
    fn set_absolute(&mut self, left: i32, right: i32) {
        self.is_relative = false;
        if left != UNDEFINED_INSET {
            self.explicit_left = left;
            self.left = left;
        }
        if right != UNDEFINED_INSET {
            self.explicit_right = right;
            self.right = right;
        }
    }

    fn set_relative(&mut self, start: i32, end: i32) {
        self.start = start;
        self.end = end;
        self.is_relative = true;
        if self.is_rtl {
            if end != UNDEFINED_INSET { self.left = end; }
            if start != UNDEFINED_INSET { self.right = start; }
        } else {
            if start != UNDEFINED_INSET { self.left = start; }
            if end != UNDEFINED_INSET { self.right = end; }
        }
    }

    fn set_direction(&mut self, is_rtl: bool) {
        if is_rtl == self.is_rtl {
            return;
        }
        self.is_rtl = is_rtl;
        if self.is_relative {
            if is_rtl {
                self.left = if self.end != UNDEFINED_INSET { self.end } else { self.explicit_left };
                self.right = if self.start != UNDEFINED_INSET { self.start } else { self.explicit_right };
            } else {
                self.left = if self.start != UNDEFINED_INSET { self.start } else { self.explicit_left };
                self.right = if self.end != UNDEFINED_INSET { self.end } else { self.explicit_right };
            }
        } else {
            self.left = self.explicit_left;
            self.right = self.explicit_right;
        }
    }

    fn start(&self) -> i32 {
        if self.is_rtl { self.right } else { self.left }
    }

    fn end(&self) -> i32 {
        if self.is_rtl { self.left } else { self.right }
    }
}

/// Original Toolbar.LayoutParams extending MarginLayoutParams with gravity and viewType.
pub struct ToolbarLayoutParams {
    margins: MarginLayoutParams,
    gravity: i32,
    view_type: Mutex<i32>,
}

impl ToolbarLayoutParams {
    fn new(width: i32, height: i32, gravity: i32, view_type: i32) -> Self {
        Self {
            margins: MarginLayoutParams::new(width, height),
            gravity,
            view_type: Mutex::new(view_type),
        }
    }

    unsafe fn new_xml(context: &dyn ViewContext, parser: &mut XmlResourceParser)
        -> Result<Self, CallbackFailure> {
        let margins = MarginLayoutParams::new_xml(context, parser)?;
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attrs = theme.obtain_styled_attributes_xml_classified(
            parser, &[ANDROID_LAYOUT_GRAVITY_ATTR], 0, 0,
        )?;
        let gravity = attrs.get_int(0, 0)?;
        attrs.recycle_classified()?;
        Ok(Self {
            margins,
            gravity,
            view_type: Mutex::new(VIEW_TYPE_CUSTOM),
        })
    }

    fn gravity(&self) -> i32 {
        self.gravity
    }

    fn view_type(&self) -> i32 {
        *self.view_type.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn set_view_type(&self, view_type: i32) {
        *self.view_type.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = view_type;
    }
}

impl LayoutParamsObject for ToolbarLayoutParams {
    fn class_name(&self) -> &'static str { "android.widget.Toolbar$LayoutParams" }
    fn base(&self) -> &LayoutParams { self.margins.base() }
    fn is_frame_layout(&self) -> bool { false }
    fn is_linear_layout(&self) -> bool { false }
    fn margin_fields(&self) -> Option<&MarginLayoutParams> { Some(&self.margins) }
    fn frame_gravity(&self) -> Option<i32> { Some(self.gravity()) }
    fn linear_values(&self) -> Option<(f32, i32)> { None }
    fn toolbar_layout(&self) -> Option<&Self> { Some(self) }
    fn resolve_layout_direction(&self, direction: i32) {
        self.margins.resolve_layout_direction(direction);
    }
}

struct Fields {
    nav_button_view: Option<Arc<ImageView>>,
    navigation_description: Option<TextRef>,
    logo_view: Option<Arc<ImageView>>,
    title_view: Option<Arc<crate::native_text_view::TextView>>,
    subtitle_view: Option<Arc<crate::native_text_view::TextView>>,
    title: Option<TextRef>,
    subtitle: Option<TextRef>,
    title_color: u32,
    subtitle_color: u32,
    menu_view: Option<Arc<ActionMenuView>>,
    menu_item_click: Option<Arc<action_menu::ItemClick>>,
    pending_menu_callbacks: Option<(Arc<dyn PresenterCallback>, Arc<dyn MenuCallback>)>,
    outer_presenter: Option<Arc<ActionMenuPresenter>>,
    expanded_presenter: Option<Arc<expanded::ExpandedActionViewMenuPresenter>>,
    expanded_action_view: Option<ViewBinding>,
    restore_overflow: Option<Arc<saved_state::RestoreOverflow>>,
    hidden_views: Vec<ViewBinding>,
    collapse_button: Option<Arc<ImageView>>,
    collapse_icon: Option<DrawableReference>,
    collapse_description: Option<TextRef>,
    popup_theme: u32,
    popup_context: Option<Arc<dyn ViewContext>>,
    nav_button_style: u32,
    gravity: i32,
    button_gravity: i32,
    max_button_height: i32,
    eating_touch: bool,
    content_insets: RtlSpacingHelper,
    content_inset_start_with_navigation: i32,
    content_inset_end_with_actions: i32,
    _title_margin_start: i32,
    _title_margin_end: i32,
    _title_margin_top: i32,
    _title_margin_bottom: i32,
    _title_text_appearance: u32,
    _subtitle_text_appearance: u32,
}

/// Original android.widget.Toolbar ViewGroup subclass.
pub struct Toolbar {
    group: Arc<ViewGroup>,
    same: Weak<Self>,
    fields: Mutex<Fields>,
}

impl Toolbar {
    /// Original XML constructor using `com.android.internal.R.attr.toolbarStyle`.
    /// # Safety
    /// Real Context/AttributeSet/source on the actual original hierarchy owner.
    pub unsafe fn new_xml(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        parser: &mut XmlResourceParser,
        source_layout: u32,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let group = ViewGroup::new_styled_with_style(
            context.clone(),
            crate::native_view::declaration_name!("android.widget.Toolbar"),
            ids,
            Some(parser),
            source_layout,
            [r::TOOLBAR_STYLE, 0],
        )?;
        let toolbar = Arc::new_cyclic(|same| Self {
            group,
            same: same.clone(),
            fields: Mutex::new(Fields {
                nav_button_view: None,
                navigation_description: None,
                logo_view: None,
                title_view: None,
                subtitle_view: None,
                title: None,
                subtitle: None,
                title_color: 0,
                subtitle_color: 0,
                menu_view: None,
                menu_item_click: None,
                pending_menu_callbacks: None,
                outer_presenter: None,
                expanded_presenter: None,
                expanded_action_view: None,
                restore_overflow: None,
                hidden_views: Vec::new(),
                collapse_button: None,
                collapse_icon: None,
                collapse_description: None,
                popup_theme: 0,
                popup_context: None,
                nav_button_style: 0,
                gravity: GRAVITY_START | GRAVITY_CENTER_VERTICAL,
                button_gravity: GRAVITY_TOP,
                max_button_height: -1,
                eating_touch: false,
                content_insets: RtlSpacingHelper::default(),
                content_inset_start_with_navigation: UNDEFINED_INSET,
                content_inset_end_with_actions: UNDEFINED_INSET,
                _title_margin_start: 0,
                _title_margin_end: 0,
                _title_margin_top: 0,
                _title_margin_bottom: 0,
                _title_text_appearance: 0,
                _subtitle_text_appearance: 0,
            }),
        });
        let allocation: Arc<dyn ViewObject> = toolbar.clone();
        toolbar.group.view().bind_allocation(&allocation);

        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attrs = theme.obtain_styled_attributes_xml_classified(
            parser, &r::TOOLBAR, r::TOOLBAR_STYLE, 0,
        )?;
        toolbar.group.view().save_attribute_data_for_styleable()?;

        let title_appearance = attrs.get_resource_id_classified(r::TOOLBAR_TITLETEXTAPPEARANCE, 0)? as u32;
        let subtitle_appearance = attrs.get_resource_id_classified(r::TOOLBAR_SUBTITLETEXTAPPEARANCE, 0)? as u32;
        let nav_button_style = attrs.get_resource_id_classified(r::TOOLBAR_NAVIGATIONBUTTONSTYLE, 0)? as u32;
        let gravity = attrs.get_int(r::TOOLBAR_GRAVITY, GRAVITY_START | GRAVITY_CENTER_VERTICAL)?;
        let button_gravity = attrs.get_int(r::TOOLBAR_BUTTONGRAVITY, GRAVITY_TOP)?;

        let title_margin = attrs.get_dimension_pixel_offset(r::TOOLBAR_TITLEMARGIN, 0)?;
        let margin_start = attrs.get_dimension_pixel_offset(r::TOOLBAR_TITLEMARGINSTART, -1)?;
        let margin_end = attrs.get_dimension_pixel_offset(r::TOOLBAR_TITLEMARGINEND, -1)?;
        let margin_top = attrs.get_dimension_pixel_offset(r::TOOLBAR_TITLEMARGINTOP, -1)?;
        let margin_bottom = attrs.get_dimension_pixel_offset(r::TOOLBAR_TITLEMARGINBOTTOM, -1)?;
        let max_button_height = attrs.get_dimension_pixel_size(r::TOOLBAR_MAXBUTTONHEIGHT, -1)?;

        let inset_start = attrs.get_dimension_pixel_offset(r::TOOLBAR_CONTENTINSETSTART, UNDEFINED_INSET)?;
        let inset_end = attrs.get_dimension_pixel_offset(r::TOOLBAR_CONTENTINSETEND, UNDEFINED_INSET)?;
        let inset_left = attrs.get_dimension_pixel_size(r::TOOLBAR_CONTENTINSETLEFT, 0)?;
        let inset_right = attrs.get_dimension_pixel_size(r::TOOLBAR_CONTENTINSETRIGHT, 0)?;
        let inset_start_nav = attrs.get_dimension_pixel_offset(
            r::TOOLBAR_CONTENTINSETSTARTWITHNAVIGATION, UNDEFINED_INSET,
        )?;
        let inset_end_actions = attrs.get_dimension_pixel_offset(
            r::TOOLBAR_CONTENTINSETENDWITHACTIONS, UNDEFINED_INSET,
        )?;

        {
            let mut fields = toolbar.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields._title_text_appearance = title_appearance;
            fields._subtitle_text_appearance = subtitle_appearance;
            fields.nav_button_style = nav_button_style;
            fields.gravity = gravity;
            fields.button_gravity = button_gravity;
            fields._title_margin_start = if margin_start >= 0 { margin_start } else { title_margin };
            fields._title_margin_end = if margin_end >= 0 { margin_end } else { title_margin };
            fields._title_margin_top = if margin_top >= 0 { margin_top } else { title_margin };
            fields._title_margin_bottom = if margin_bottom >= 0 { margin_bottom } else { title_margin };
            fields.max_button_height = max_button_height;
            fields.content_insets.set_absolute(inset_left, inset_right);
            if inset_start != UNDEFINED_INSET || inset_end != UNDEFINED_INSET {
                fields.content_insets.set_relative(inset_start, inset_end);
            }
            fields.content_inset_start_with_navigation = inset_start_nav;
            fields.content_inset_end_with_actions = inset_end_actions;
        }

        let nav_icon = crate::native_system_resources::styled_drawable(&attrs, r::TOOLBAR_NAVIGATIONICON)?;
        let navigation_description = unsafe { crate::native_system_resources::styled_text(&attrs, r::TOOLBAR_NAVIGATIONCONTENTDESCRIPTION)? };
        let title = unsafe { crate::native_system_resources::styled_text(&attrs, r::TOOLBAR_TITLE)? };
        let subtitle = unsafe { crate::native_system_resources::styled_text(&attrs, r::TOOLBAR_SUBTITLE)? };
        let collapse_icon = crate::native_system_resources::styled_drawable(&attrs, r::TOOLBAR_COLLAPSEICON)?;
        let collapse_description = unsafe { crate::native_system_resources::styled_text(&attrs, r::TOOLBAR_COLLAPSECONTENTDESCRIPTION)? };
        let logo = crate::native_system_resources::styled_drawable(&attrs, r::TOOLBAR_LOGO)?;
        let logo_description = unsafe { crate::native_system_resources::styled_text(&attrs, r::TOOLBAR_LOGODESCRIPTION)? };
        let title_color = if attrs.has_value_classified(r::TOOLBAR_TITLETEXTCOLOR)? {
            Some(attrs.get_color(r::TOOLBAR_TITLETEXTCOLOR, -1)? as u32)
        } else { None };
        let subtitle_color = if attrs.has_value_classified(r::TOOLBAR_SUBTITLETEXTCOLOR)? {
            Some(attrs.get_color(r::TOOLBAR_SUBTITLETEXTCOLOR, -1)? as u32)
        } else { None };
        let popup_theme = attrs.get_resource_id_classified(r::TOOLBAR_POPUPTHEME, 0)? as u32;
        attrs.recycle_classified()?;
        toolbar.set_popup_theme(popup_theme)?;
        {
            let mut fields = toolbar.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.collapse_icon = collapse_icon.map(|icon| Arc::new(Mutex::new(icon)));
            fields.collapse_description = collapse_description.as_ref().map(|text| text.resident());
        }

        toolbar.set_label(false, title.as_ref().map(|text| text.resident()))?;
        toolbar.set_label(true, subtitle.as_ref().map(|text| text.resident()))?;
        if let Some(drawable) = nav_icon {
            toolbar.set_navigation_icon(Some(Arc::new(Mutex::new(drawable))), ids)?;
        }
        toolbar.set_navigation_description(navigation_description.as_ref().map(|text| text.resident()))?;
        if let Some(logo) = logo { toolbar.set_logo(Some(Arc::new(Mutex::new(logo))))?; }
        toolbar.set_logo_description(logo_description.as_ref().map(|text| text.resident()))?;
        if let Some(color) = title_color { toolbar.set_label_color(false, color)?; }
        if let Some(color) = subtitle_color { toolbar.set_label_color(true, color)?; }

        Ok(toolbar)
    }

    unsafe fn ensure_nav_button_view(&self, ids: &ConstructorResources) -> Result<Arc<ImageView>, CallbackFailure> {
        if let Some(existing) = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).nav_button_view.clone() {
            return Ok(existing);
        }
        let context = self.group.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (nav_style, button_gravity) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.nav_button_style, fields.button_gravity)
        };
        let button = ImageView::new_image_button_with_style(context.clone(), ids, 0, nav_style)?;
        let lp = Arc::new(ToolbarLayoutParams::new(
            -2, -2, GRAVITY_START | (button_gravity & GRAVITY_VERTICAL_MASK), VIEW_TYPE_SYSTEM,
        ));
        button.inherited_view().set_layout_params(Some(lp))?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).nav_button_view = Some(button.clone());
        Ok(button)
    }

    /// Original Toolbar.setNavigationIcon(Drawable).
    /// # Safety
    /// Main owner with complete Toolbar and Drawable sources through RETURN.
    pub unsafe fn set_navigation_icon(
        &self,
        icon: Option<DrawableReference>,
        ids: &ConstructorResources,
    ) -> Result<(), CallbackFailure> {
        if icon.is_some() {
            let button = self.ensure_nav_button_view(ids)?;
            self.add_system_view(button.clone(), true)?;
            crate::native_view::ImageViewSuperclass::set_image_drawable_super(button.as_ref(), icon)?;
        } else {
            let button = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).nav_button_view.clone();
            if let Some(button) = button {
                self.remove_system_view(button.clone())?;
                crate::native_view::ImageViewSuperclass::set_image_drawable_super(button.as_ref(), None)?;
            }
        }
        Ok(())
    }

    fn is_child(&self, view: &View) -> Result<bool, CallbackFailure> {
        Ok(view.parent()?.and_then(|parent| parent.inherited_group())
            .is_some_and(|parent| Arc::ptr_eq(&parent, &self.group)))
    }

    fn should_layout(&self, view: &View) -> Result<bool, CallbackFailure> {
        Ok(self.is_child(view)? && view.visibility() != 8)
    }

    fn current_content_inset_start(&self) -> i32 {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let has_nav = fields.nav_button_view.as_ref().map_or(false, |nav| {
            crate::native_view::ImageViewSuperclass::image_drawable(nav.as_ref()).is_some()
        });
        let base = fields.content_insets.start();
        if has_nav && fields.content_inset_start_with_navigation != UNDEFINED_INSET {
            base.max(fields.content_inset_start_with_navigation.max(0))
        } else {
            base
        }
    }

    fn current_content_inset_end(&self) -> Result<i32, CallbackFailure> {
        let (base, with_actions, menu) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.content_insets.end(), fields.content_inset_end_with_actions, fields.menu_view.clone())
        };
        let has_actions = menu.and_then(|view| view.peek_menu()).map_or(Ok(false), |menu| menu.has_visible_items())?;
        Ok(if has_actions { base.max(with_actions.max(0)) } else { base })
    }

    fn child_margins(child: &View) -> [i32; 4] {
        Self::layout_margins(child.layout_params().as_ref()).map_or([0; 4], MarginLayoutParams::margins)
    }

    fn layout_margins(params: Option<&crate::native_view::ViewLayoutParamsReference>) -> Option<&MarginLayoutParams> {
        params.and_then(|params| params.group_parameters()).and_then(|group| group.margin_fields())
    }

    fn child_gravity(child: &View) -> i32 {
        child.layout_params()
            .and_then(|lp| lp.group_parameters().and_then(|g| g.frame_gravity()))
            .unwrap_or(0)
    }

    fn child_view_type(view: &View) -> Result<i32, CallbackFailure> {
        let params = view.layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        params.group_parameters().and_then(|params| params.toolbar_layout())
            .map(ToolbarLayoutParams::view_type)
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
    }

    fn collect_custom_views(
        &self,
        views: &mut Vec<ViewReference>,
        gravity: i32,
    ) -> Result<(), CallbackFailure> {
        let rtl = self.group.view().layout_direction()? == 1;
        let count = self.group.child_count();
        views.clear();
        for index in 0..count {
            let index = if rtl { count - 1 - index } else { index };
            self.group.with_child_at_rooted(index, |_, source| {
                let child = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let params = child.view().layout_params()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let params = params.group_parameters().and_then(|params| params.toolbar_layout())
                    .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
                if params.view_type() != VIEW_TYPE_CUSTOM || !self.should_layout(child.view())? {
                    return Ok(());
                }
                let direction = self.group.view().layout_direction()? == 1;
                let absolute = crate::native_view_gravity::absolute(params.gravity(), direction)
                    & GRAVITY_HORIZONTAL_MASK;
                let horizontal = match absolute {
                    GRAVITY_LEFT | GRAVITY_RIGHT | GRAVITY_CENTER_HORIZONTAL => absolute,
                    _ if direction => GRAVITY_RIGHT,
                    _ => GRAVITY_LEFT,
                };
                if horizontal == gravity {
                    views.push(child.clone());
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    fn expanded_action(&self) -> Result<Option<ViewReference>, CallbackFailure> {
        let action = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).expanded_action_view.clone();
        action.as_ref().map(ViewBinding::rooted).transpose()
    }

    fn visible_expanded_action(&self) -> Result<Option<ViewReference>, CallbackFailure> {
        let action = self.expanded_action()?;
        match action {
            Some(action) if self.should_layout(action.view())? => Ok(Some(action)),
            _ => Ok(None),
        }
    }

    pub(crate) fn peek_menu_view(&self) -> Option<Arc<ActionMenuView>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).menu_view.clone()
    }

    fn set_menu_item_click_listener(&self, listener: Option<Arc<action_menu::ItemClick>>) {
        let (view, retired) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.menu_view.clone(), std::mem::replace(&mut fields.menu_item_click, listener.clone()))
        };
        if let Some(view) = view {
            view.set_item_click_listener(listener);
        }
        drop(retired);
    }

    fn set_menu_callbacks(
        &self,
        presenter: Arc<dyn PresenterCallback>,
        menu: Arc<dyn MenuCallback>,
    ) {
        let view = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(view) = fields.menu_view.clone() else {
                let retired = fields.pending_menu_callbacks.replace((presenter, menu));
                drop(fields);
                drop(retired);
                return;
            };
            view
        };
        view.set_menu_callbacks(Some(presenter), Some(menu));
    }

    unsafe fn set_popup_theme(&self, theme: u32) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.popup_theme == theme { return Ok(()); }
            fields.popup_theme = theme;
        }
        let context = if theme == 0 {
            None
        } else {
            let context = self.group.view().context().cloned()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            Some(context.wrap_theme(theme)?)
        };
        let retired = std::mem::replace(
            &mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).popup_context,
            context,
        );
        drop(retired);
        Ok(())
    }

    unsafe fn ensure_menu_view(&self) -> Result<Arc<ActionMenuView>, CallbackFailure> {
        if let Some(view) = self.peek_menu_view() { return Ok(view); }
        let context = self.group.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view = unsafe { ActionMenuView::new(context.clone(), &ConstructorResources::framework(), None, 0)? };
        let (theme, callbacks, retired) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.popup_theme, fields.pending_menu_callbacks.take(), fields.menu_view.replace(view.clone()))
        };
        drop(retired);
        if let Some((presenter, menu)) = callbacks {
            view.set_menu_callbacks(Some(presenter), Some(menu));
        }
        unsafe { view.set_popup_theme(theme)? };
        let (gravity, click) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.button_gravity & GRAVITY_VERTICAL_MASK, fields.menu_item_click.clone())
        };
        view.set_item_click_listener(click);
        let params = Arc::new(ToolbarLayoutParams::new(-2, -2, 0x0080_0005 | gravity, VIEW_TYPE_SYSTEM));
        unsafe { self.group.add_view(Some(view.clone()), -1, params)? };
        Ok(view)
    }

    fn ensure_expanded_presenter(&self) -> Arc<expanded::ExpandedActionViewMenuPresenter> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .expanded_presenter.get_or_insert_with(|| expanded::ExpandedActionViewMenuPresenter::new(
                self.same.clone(),
            )).clone()
    }

    /// Original Toolbar.setMenu entry for the window decor's ToolbarWidgetWrapper.
    /// # Safety
    /// The window's menu, Toolbar and wrapper presenter must remain on their UI owner.
    pub(crate) unsafe fn set_menu(
        &self, menu: Option<Arc<MenuBuilder>>, outer: Arc<ActionMenuPresenter>,
    ) -> Result<(), CallbackFailure> {
        if menu.is_none() && self.peek_menu_view().is_none() { return Ok(()); }
        let view = unsafe { self.ensure_menu_view()? };
        let old = view.peek_menu();
        if old.as_ref().map(Arc::as_ptr) == menu.as_ref().map(Arc::as_ptr) { return Ok(()); }

        if let Some(old) = old {
            let (outer, expanded) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.outer_presenter.clone(), fields.expanded_presenter.clone())
            };
            if let Some(outer) = outer { old.remove_presenter(&(outer as Arc<dyn Presenter>)); }
            if let Some(expanded) = expanded { old.remove_presenter(&(expanded as Arc<dyn Presenter>)); }
        }

        let expanded = self.ensure_expanded_presenter();
        let context = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).popup_context.clone();
        let context = context.or_else(|| self.group.view().context().cloned())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        outer.set_expanded_action_views_exclusive(true);
        if let Some(menu) = menu.as_ref() {
            menu.add_presenter(&(outer.clone() as Arc<dyn Presenter>), &context)?;
            menu.add_presenter(&(expanded as Arc<dyn Presenter>), &context)?;
        } else {
            outer.init_menu(&context, None)?;
            expanded.init_menu(None)?;
            outer.update_menu_view(true)?;
            expanded.update_menu_view(true)?;
        }
        let view = self.peek_menu_view().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let theme = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).popup_theme;
        unsafe { view.set_popup_theme(theme)? };
        view.set_presenter(outer.clone());
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .outer_presenter.replace(outer);
        drop(retired);
        Ok(())
    }

    pub(crate) unsafe fn menu(&self) -> Result<Arc<MenuBuilder>, CallbackFailure> {
        let view = unsafe { self.ensure_menu_view()? };
        if let Some(menu) = view.peek_menu() { return Ok(menu); }
        let menu = unsafe { view.menu()? };
        let presenter = self.ensure_expanded_presenter();
        let view = self.peek_menu_view().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        view.set_expanded_action_views_exclusive(true)?;
        let context = view.popup_context();
        let registered: Arc<dyn Presenter> = presenter.clone();
        menu.add_presenter(&registered, &context)?;
        unsafe { self.peek_menu_view().ok_or_else(native_throwable_sdk::null_pointer_failure)?.menu() }
    }

    unsafe fn inflate_menu(&self, resource: u32) -> Result<(), CallbackFailure> {
        let context = self.group.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let inflater = crate::native_menu::inflater::MenuInflater::new(context.clone(), None);
        let menu = unsafe { self.menu()? };
        unsafe { inflater.inflate(resource, Some(&menu)) }
    }

    unsafe fn set_overflow_icon(&self, icon: Option<DrawableReference>) -> Result<(), CallbackFailure> {
        unsafe { self.menu()? };
        let view = self.peek_menu_view().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { view.set_overflow_icon(icon) }
    }

    unsafe fn overflow_icon(&self) -> Result<Option<DrawableReference>, CallbackFailure> {
        unsafe { self.menu()? };
        let view = self.peek_menu_view().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { view.overflow_icon() }
    }

    pub(crate) unsafe fn show_overflow_menu(&self) -> Result<bool, CallbackFailure> {
        self.peek_menu_view().map_or(Ok(false), |view| unsafe { view.show_overflow_menu() })
    }

    pub(crate) unsafe fn hide_overflow_menu(&self) -> Result<bool, CallbackFailure> {
        self.peek_menu_view().map_or(Ok(false), |view| unsafe { view.hide_overflow_menu() })
    }

    pub(crate) fn is_overflow_menu_showing(&self) -> bool {
        self.peek_menu_view().is_some_and(|view| view.is_overflow_menu_showing())
    }

    pub(crate) unsafe fn dismiss_popup_menus(&self) -> Result<(), CallbackFailure> {
        self.peek_menu_view().map_or(Ok(()), |view| unsafe { view.dismiss_popup_menus() })
    }

    unsafe fn measure_child_constrained(
        &self,
        child: &ViewReference,
        parent_width_spec: i32,
        width_used: i32,
        parent_height_spec: i32,
        height_used: i32,
        height_constraint: i32,
    ) -> Result<(), CallbackFailure> {
        let view = self.group.view();
        let padding = view.padding();
        let margins = Self::child_margins(child.view());
        let (lp_w, lp_h) = child.view().layout_params()
            .and_then(|lp| lp.group_parameters().map(|g| g.base().size()))
            .unwrap_or((-2, -2));

        let child_width_spec = ViewGroup::child_measure_spec(
            parent_width_spec,
            padding[0].wrapping_add(padding[2]).wrapping_add(margins[0]).wrapping_add(margins[2]).wrapping_add(width_used),
            lp_w,
        );
        let mut child_height_spec = ViewGroup::child_measure_spec(
            parent_height_spec,
            padding[1].wrapping_add(padding[3]).wrapping_add(margins[1]).wrapping_add(margins[3]).wrapping_add(height_used),
            lp_h,
        );
        let child_height_mode = MeasureSpec::mode(child_height_spec);
        if child_height_mode != MeasureSpec::EXACTLY && height_constraint >= 0 {
            let size = if child_height_mode != 0 {
                MeasureSpec::size(child_height_spec).min(height_constraint)
            } else {
                height_constraint
            };
            child_height_spec = MeasureSpec::make(size, MeasureSpec::EXACTLY);
        }
        child.measure(child_width_spec, child_height_spec)
    }

    unsafe fn measure_child_collapse_margins(
        &self,
        child: &ViewReference,
        parent_width_spec: i32,
        width_used: i32,
        parent_height_spec: i32,
        height_used: i32,
        collapsing_margins: &mut [i32; 2],
    ) -> Result<i32, CallbackFailure> {
        let view = self.group.view();
        let padding = view.padding();
        let margins = Self::child_margins(child.view());
        let left_diff = margins[0].wrapping_sub(collapsing_margins[0]);
        let right_diff = margins[2].wrapping_sub(collapsing_margins[1]);
        let left_margin = left_diff.max(0);
        let right_margin = right_diff.max(0);
        let h_margins = left_margin.wrapping_add(right_margin);
        collapsing_margins[0] = (-left_diff).max(0);
        collapsing_margins[1] = (-right_diff).max(0);

        let (lp_w, lp_h) = child.view().layout_params()
            .and_then(|lp| lp.group_parameters().map(|g| g.base().size()))
            .unwrap_or((-2, -2));

        let child_width_spec = ViewGroup::child_measure_spec(
            parent_width_spec,
            padding[0].wrapping_add(padding[2]).wrapping_add(h_margins).wrapping_add(width_used),
            lp_w,
        );
        let child_height_spec = ViewGroup::child_measure_spec(
            parent_height_spec,
            padding[1].wrapping_add(padding[3]).wrapping_add(margins[1]).wrapping_add(margins[3]).wrapping_add(height_used),
            lp_h,
        );
        child.measure(child_width_spec, child_height_spec)?;
        Ok(child.view().measured_width().wrapping_add(h_margins))
    }

    fn get_child_top(&self, child: &View, alignment_height: i32) -> i32 {
        let view = self.group.view();
        let padding = view.padding();
        let height = view.height();
        let margins = Self::child_margins(child);
        let child_height = child.measured_height();
        let alignment_offset = if alignment_height > 0 {
            child_height.wrapping_sub(alignment_height) / 2
        } else {
            0
        };
        let default_vgrav = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).gravity & GRAVITY_VERTICAL_MASK;
        let child_vgrav = Self::child_gravity(child) & GRAVITY_VERTICAL_MASK;
        let vgrav = match child_vgrav {
            GRAVITY_TOP | GRAVITY_BOTTOM | GRAVITY_CENTER_VERTICAL => child_vgrav,
            _ => default_vgrav,
        };
        match vgrav {
            GRAVITY_TOP => padding[1].wrapping_sub(alignment_offset),
            GRAVITY_BOTTOM => height.wrapping_sub(padding[3]).wrapping_sub(child_height)
                .wrapping_sub(margins[3]).wrapping_sub(alignment_offset),
            _ => {
                let space = height.wrapping_sub(padding[1]).wrapping_sub(padding[3]);
                let mut space_above = space.wrapping_sub(child_height) / 2;
                if space_above < margins[1] {
                    space_above = margins[1];
                } else {
                    let space_below = height.wrapping_sub(padding[3]).wrapping_sub(child_height)
                        .wrapping_sub(space_above).wrapping_sub(padding[1]);
                    if space_below < margins[3] {
                        space_above = space_above.wrapping_sub(margins[3].wrapping_sub(space_below)).max(0);
                    }
                }
                padding[1].wrapping_add(space_above)
            }
        }
    }

    unsafe fn layout_child_left(
        &self,
        child: &ViewReference,
        mut left: i32,
        collapsing_margins: &mut [i32; 2],
        alignment_height: i32,
    ) -> Result<i32, CallbackFailure> {
        let params = child.view().layout_params();
        let margins = Self::layout_margins(params.as_ref());
        let l = margins.map_or(0, |params| params.margins()[0]).wrapping_sub(collapsing_margins[0]);
        left = left.wrapping_add(l.max(0));
        collapsing_margins[0] = l.wrapping_neg().max(0);
        let top = self.get_child_top(child.view(), alignment_height);
        let w = child.view().measured_width();
        let h = child.view().measured_height();
        child.layout(left, top, left.wrapping_add(w), top.wrapping_add(h))?;
        // onLayout and its listeners can mutate the parameters this pass owns.
        let right_margin = margins.map_or(0, |params| params.margins()[2]);
        Ok(left.wrapping_add(w).wrapping_add(right_margin))
    }

    unsafe fn layout_child_right(
        &self,
        child: &ViewReference,
        mut right: i32,
        collapsing_margins: &mut [i32; 2],
        alignment_height: i32,
    ) -> Result<i32, CallbackFailure> {
        let params = child.view().layout_params();
        let margins = Self::layout_margins(params.as_ref());
        let r = margins.map_or(0, |params| params.margins()[2]).wrapping_sub(collapsing_margins[1]);
        right = right.wrapping_sub(r.max(0));
        collapsing_margins[1] = r.wrapping_neg().max(0);
        let top = self.get_child_top(child.view(), alignment_height);
        let w = child.view().measured_width();
        let h = child.view().measured_height();
        child.layout(right.wrapping_sub(w), top, right, top.wrapping_add(h))?;
        let left_margin = margins.map_or(0, |params| params.margins()[0]);
        Ok(right.wrapping_sub(w).wrapping_sub(left_margin))
    }
}

impl Toolbar {
    pub(super) fn navigation_view(&self) -> Result<Option<ViewReference>, CallbackFailure> {
        let nav = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .nav_button_view.clone();
        nav.map(|button| button.inherited_view().reference()).transpose()
    }
}

impl ViewObject for Toolbar {
    #[allow(private_interfaces)]
    fn native_toolbar(&self) -> Option<&Toolbar> { Some(self) }
    fn declaration_name(&self) -> Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("android.widget.Toolbar"))
    }
    fn inherited_view(&self) -> Arc<View> { self.group.view().clone() }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> { Some(self.group.clone()) }
    fn group_layout(&self) -> Option<&dyn ViewGroupLayout> { Some(self) }

    unsafe fn on_save_instance_state(&self) -> Result<Option<SavedStateLease>, CallbackFailure> {
        unsafe { self.save_toolbar_state() }.map(Some)
    }

    unsafe fn on_restore_instance_state(&self, state: Option<&SavedStateLease>) -> Result<(), CallbackFailure> {
        unsafe { self.restore_toolbar_state(state) }
    }

    unsafe fn on_detached_from_window(&self) -> Result<(), CallbackFailure> {
        self.group.on_detached_from_window_super();
        self.cancel_overflow_restore()
    }

    unsafe fn on_rtl_properties_changed(&self, layout_direction: i32) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .content_insets.set_direction(layout_direction == 1);
        Ok(())
    }

    unsafe fn on_touch_event_super(
        &self,
        event: &crate::native_motion_event::MotionEvent,
    ) -> Result<bool, CallbackFailure> {
        const DOWN: i32 = 0;
        const UP: i32 = 1;
        const CANCEL: i32 = 3;
        let action = event.action_masked();
        let eating_touch = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if action == DOWN {
                fields.eating_touch = false;
            }
            fields.eating_touch
        };
        // Keep the entire gesture on the Toolbar. Only View's accepted
        // gestures continue through its normal press and click handling.
        if !eating_touch {
            let handled = unsafe { self.group.view().on_touch_event_super(self, event)? };
            if action == DOWN && !handled {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).eating_touch = true;
            }
        }
        if matches!(action, UP | CANCEL) {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).eating_touch = false;
        }
        Ok(true)
    }

    unsafe fn on_measure(&self, width_spec: i32, height_spec: i32) -> Result<(), CallbackFailure> {
        let view = self.group.view();
        let is_rtl = view.layout_direction()? == 1;
        let (margin_start_index, margin_end_index) = if is_rtl { (1, 0) } else { (0, 1) };
        let mut collapsing_margins = [0i32; 2];
        let mut width = 0i32;
        let mut height = 0i32;
        let mut child_state = 0i32;

        let max_button_height = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.content_insets.set_direction(is_rtl);
            fields.max_button_height
        };

        let mut nav_width = 0i32;
        for collapse in [false, true] {
            if let Some(nav_ref) = self.visible_start_button(collapse)? {
                self.measure_child_constrained(&nav_ref, width_spec, width, height_spec, 0, max_button_height)?;
                let m = Self::child_margins(nav_ref.view());
                nav_width = nav_ref.view().measured_width().wrapping_add(m[0]).wrapping_add(m[2]);
                height = height.max(nav_ref.view().measured_height().wrapping_add(m[1]).wrapping_add(m[3]));
                child_state |= nav_ref.view().measured_state();
            }
        }

        let inset_start = self.current_content_inset_start();
        width = width.wrapping_add(inset_start.max(nav_width));
        collapsing_margins[margin_start_index] = (inset_start - nav_width).max(0);

        let mut menu_width = 0;
        let menu = self.peek_menu_view();
        if let Some(reference) = self.visible_system_child(menu.as_deref())? {
            self.measure_child_constrained(&reference, width_spec, width, height_spec, 0, max_button_height)?;
            let child = reference.view();
            let [left, top, right, bottom] = Self::child_margins(child);
            menu_width = child.measured_width().wrapping_add(left).wrapping_add(right);
            height = height.max(child.measured_height().wrapping_add(top).wrapping_add(bottom));
            child_state |= child.measured_state();
        }
        let inset_end = self.current_content_inset_end()?;
        width = width.wrapping_add(inset_end.max(menu_width));
        collapsing_margins[margin_end_index] = inset_end.wrapping_sub(menu_width).max(0);

        for expanded in [true, false] {
            let action = if expanded { self.visible_expanded_action()? } else { self.visible_logo()? };
            let Some(action) = action else { continue; };
            width = width.wrapping_add(self.measure_child_collapse_margins(
                &action, width_spec, width, height_spec, 0, &mut collapsing_margins,
            )?);
            let [_, top, _, bottom] = Self::child_margins(action.view());
            height = height.max(action.view().measured_height().wrapping_add(top).wrapping_add(bottom));
            child_state |= action.view().measured_state();
        }

        let count = self.group.child_count();
        for i in 0..count {
            self.group.with_child_at_rooted(i, |_, source| {
                let child = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if Self::child_view_type(child.view())? != VIEW_TYPE_CUSTOM || !self.should_layout(child.view())? {
                    return Ok(());
                }
                width = width.wrapping_add(self.measure_child_collapse_margins(
                    child, width_spec, width, height_spec, 0, &mut collapsing_margins,
                )?);
                let [_, top, _, bottom] = Self::child_margins(child.view());
                height = height.max(child.view().measured_height().wrapping_add(top).wrapping_add(bottom));
                child_state |= child.view().measured_state();
                Ok(())
            })?;
        }

        let labels = self.measure_labels(width_spec, height_spec, width, &mut collapsing_margins)?;
        width = width.wrapping_add(labels[0]);
        height = height.max(labels[1]);
        child_state |= labels[2];
        let padding = view.padding();
        width = width.wrapping_add(padding[0]).wrapping_add(padding[2]);
        height = height.wrapping_add(padding[1]).wrapping_add(padding[3]);

        let measured_w = crate::native_view::resolve_size_and_state(
            width.max(view.suggested_minimum_width()?),
            width_spec,
            child_state & 0xff00_0000u32 as i32,
        );
        let measured_h = crate::native_view::resolve_size_and_state(
            height.max(view.suggested_minimum_height()?),
            height_spec,
            child_state << 16,
        );
        view.set_measured_dimension(self, measured_w, measured_h)?;
        Ok(())
    }

    unsafe fn on_layout(&self, _changed: bool, _l: i32, t: i32, _r: i32, b: i32) -> Result<(), CallbackFailure> {
        let view = self.group.view();
        let is_rtl = view.layout_direction()? == 1;
        let width = view.width();
        let height = view.height();
        let padding = view.padding();
        let mut left = padding[0];
        let mut right = width.wrapping_sub(padding[2]);
        let mut collapsing_margins = [0i32; 2];

        let min_height = view.minimum_height();
        let alignment_height = if min_height >= 0 { min_height.min(b - t) } else { 0 };

        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .content_insets.set_direction(is_rtl);

        for collapse in [false, true] {
            if let Some(nav_ref) = self.visible_start_button(collapse)? {
                if is_rtl {
                    right = self.layout_child_right(&nav_ref, right, &mut collapsing_margins, alignment_height)?;
                } else {
                    left = self.layout_child_left(&nav_ref, left, &mut collapsing_margins, alignment_height)?;
                }
            }
        }

        let menu = self.peek_menu_view();
        if let Some(reference) = self.visible_system_child(menu.as_deref())? {
            if is_rtl { left = self.layout_child_left(&reference, left, &mut collapsing_margins, alignment_height)?; }
            else { right = self.layout_child_right(&reference, right, &mut collapsing_margins, alignment_height)?; }
        }
        let start = self.current_content_inset_start();
        let end = self.current_content_inset_end()?;
        let (inset_left, inset_right) = if is_rtl { (end, start) } else { (start, end) };
        collapsing_margins[0] = (inset_left - left).max(0);
        collapsing_margins[1] = (inset_right - (width - padding[2] - right)).max(0);
        left = left.max(inset_left);
        right = right.min(width.wrapping_sub(padding[2]).wrapping_sub(inset_right));

        for expanded in [true, false] {
            let action = if expanded { self.visible_expanded_action()? } else { self.visible_logo()? };
            let Some(action) = action else { continue; };
            if is_rtl { right = self.layout_child_right(&action, right, &mut collapsing_margins, alignment_height)?; }
            else { left = self.layout_child_left(&action, left, &mut collapsing_margins, alignment_height)?; }
        }
        let edges = self.layout_labels([left, right], [height, padding[1], padding[3]], is_rtl, &mut collapsing_margins)?;
        [left, right] = edges;

        let mut custom = Vec::new();
        self.collect_custom_views(&mut custom, GRAVITY_LEFT)?;
        for child in &custom {
            left = self.layout_child_left(child, left, &mut collapsing_margins, alignment_height)?;
        }
        self.collect_custom_views(&mut custom, GRAVITY_RIGHT)?;
        for child in &custom {
            right = self.layout_child_right(child, right, &mut collapsing_margins, alignment_height)?;
        }

        self.collect_custom_views(&mut custom, GRAVITY_CENTER_HORIZONTAL)?;
        let [mut collapse_left, mut collapse_right] = collapsing_margins;
        let mut center_width = 0i32;
        for child in &custom {
            let [left, _, right, _] = Self::child_margins(child.view());
            let left = left.wrapping_sub(collapse_left);
            let right = right.wrapping_sub(collapse_right);
            collapse_left = left.wrapping_neg().max(0);
            collapse_right = right.wrapping_neg().max(0);
            center_width = center_width
                .wrapping_add(left.max(0))
                .wrapping_add(child.view().measured_width())
                .wrapping_add(right.max(0));
        }
        let parent_center = padding[0].wrapping_add(width.wrapping_sub(padding[0]).wrapping_sub(padding[2]) / 2);
        let mut center_left = parent_center.wrapping_sub(center_width / 2);
        let center_right = center_left.wrapping_add(center_width);
        if center_left < left {
            center_left = left;
        } else if center_right > right {
            center_left = center_left.wrapping_sub(center_right.wrapping_sub(right));
        }
        for child in custom {
            center_left = self.layout_child_left(&child, center_left, &mut collapsing_margins, alignment_height)?;
        }
        Ok(())
    }

    fn on_finish_inflate(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_set_alpha(&self, _alpha: i32) -> Result<bool, CallbackFailure> { Ok(false) }
    fn resolve_layout_params(&self) -> Result<(), CallbackFailure> { self.group.resolve_layout_params_super() }
    fn resolve_layout_params_in_read(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.group.resolve_layout_params_super_in_read(Some(read))
    }
    fn has_transient_state(&self) -> bool { self.group.has_transient_state() }
    unsafe fn invalidate_drawable(&self, who: *const std::ffi::c_void) -> Result<(), CallbackFailure> {
        self.group.view().invalidate_drawable_super(who)
    }
}

impl ViewGroupLayout for Toolbar {
    fn on_view_removed(
        &self,
        _child: &Arc<dyn ViewObject>,
        _receiver: Option<&ViewReference>,
        _child_source: Option<&ViewReference>,
    ) -> Result<(), CallbackFailure> {
        Ok(())
    }
    fn default_layout_params(&self) -> Result<Option<Arc<dyn LayoutParamsObject>>, CallbackFailure> {
        Ok(Some(Arc::new(ToolbarLayoutParams::new(-2, -2, GRAVITY_START | GRAVITY_CENTER_VERTICAL, VIEW_TYPE_CUSTOM))))
    }
    unsafe fn generate_layout_params(&self, parser: &mut XmlResourceParser)
        -> Result<Arc<dyn LayoutParamsObject>, CallbackFailure> {
        let context = self.group.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Arc::new(ToolbarLayoutParams::new_xml(context.as_ref(), parser)?))
    }
    fn check_layout_params(&self, params: &Arc<dyn LayoutParamsObject>) -> Result<bool, CallbackFailure> {
        Ok(params.toolbar_layout().is_some())
    }
    fn copy_layout_params(&self, params: &Arc<dyn LayoutParamsObject>)
        -> Result<Arc<dyn LayoutParamsObject>, CallbackFailure> {
        if let Some(source) = params.toolbar_layout() {
            return Ok(Arc::new(ToolbarLayoutParams { margins: MarginLayoutParams::copy_of(&source.margins),
                gravity: source.gravity(), view_type: Mutex::new(source.view_type()) }));
        }
        if params.class_name() == action_bar::ActionBarLayoutParams::CLASS {
            let margins = params.margin_fields().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            let gravity = params.frame_gravity().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            return Ok(Arc::new(ToolbarLayoutParams { margins: MarginLayoutParams::copy_of(margins),
                gravity, view_type: Mutex::new(VIEW_TYPE_CUSTOM) }));
        }
        let margins = match params.margin_fields() {
            Some(source) => MarginLayoutParams::copy_of(source),
            None => MarginLayoutParams::from_base(params.base()),
        };
        Ok(Arc::new(ToolbarLayoutParams { margins, gravity: 0, view_type: Mutex::new(VIEW_TYPE_CUSTOM) }))
    }
    fn copy_window_layout_params(&self, (width, height): (i32, i32))
        -> Result<Arc<dyn LayoutParamsObject>, CallbackFailure> {
        Ok(Arc::new(ToolbarLayoutParams::new(width, height, 0, VIEW_TYPE_CUSTOM)))
    }
}

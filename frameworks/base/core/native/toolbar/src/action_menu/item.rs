// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/ActionMenuItemView.java
//   Copyright (C) 2010 The Android Open Source Project

//! The original ActionMenuItemView over its actual TextView superclass.
use super::{lock, presenter::ActionMenuPresenter, ActionMenuView, Result};
use super::super::r;
use crate::{
    native_menu::{MenuItem, MenuPopupHelper},
    native_motion_event::MotionEvent,
    native_popup_window::{ActionItemPopup, ForwardingListener},
    native_spannable::TextRef,
    native_text_view::TextView,
    native_view::{
        ConstructorResources, DrawableReference, MeasureSpec, OnClickListener, TextViewSuperclass,
        View, ViewContext, ViewGroup, ViewGroupLayout, ViewObject, ViewReadLoan, ViewReference,
    },
};
use native_system_resources_client::XmlResourceParser;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex, Weak},
};

struct Fields {
    item: Option<Arc<MenuItem>>,
    icon: Option<DrawableReference>,
    title: Option<TextRef>,
    invoker: Weak<ActionMenuView>,
    presenter: Weak<ActionMenuPresenter>,
    forwarding: Option<Arc<ForwardingListener>>,
    allow_text_with_icon: bool,
    expanded_format: bool,
    saved_padding_left: i32,
}

pub(crate) struct ActionMenuItemView {
    text: Arc<TextView>,
    same: Weak<Self>,
    max_icon_size: i32,
    min_width: i32,
    fields: Mutex<Fields>,
}

impl ActionMenuItemView {
    pub(crate) unsafe fn new_xml(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        parser: &mut XmlResourceParser,
        source_layout: u32,
    ) -> Result<Arc<Self>> {
        let name = crate::native_view::declaration_name!(
            "com.android.internal.view.menu.ActionMenuItemView"
        );
        let (text, _reference) = unsafe {
            TextView::new_styled_with_class(
                context.clone(),
                ids,
                Some(parser),
                source_layout,
                [0, 0],
                name,
                None,
            )?
        };
        let resources = unsafe { context.view_resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let allow_text = allow_text_with_icon(&resources)?;
        let theme = unsafe { context.view_theme()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = theme.obtain_styled_attributes_xml_classified(
            parser, &r::ACTIONMENUITEMVIEW, 0, 0,
        )?;
        let min_width = attributes.get_dimension_pixel_size(r::ACTIONMENUITEMVIEW_MINWIDTH, 0)?;
        attributes.recycle_classified()?;
        let density = crate::native_system_resources::density_for_resources(&resources)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let row = Arc::new_cyclic(|same| Self {
            text,
            same: same.clone(),
            max_icon_size: (32.0 * density + 0.5) as i32,
            min_width,
            fields: Mutex::new(Fields {
                item: None,
                icon: None,
                title: None,
                invoker: Weak::new(),
                presenter: Weak::new(),
                forwarding: None,
                allow_text_with_icon: allow_text,
                expanded_format: false,
                saved_padding_left: -1,
            }),
        });
        let receiver: Arc<dyn ViewObject> = row.clone();
        let view = row.inherited_view();
        view.bind_allocation(&receiver);
        unsafe {
            view.set_click_listener(Some(Arc::new(Click(Arc::downgrade(&row)))))?;
            view.set_flags(0x10000, 0x10000)?;
        }
        Ok(row)
    }

    pub(super) fn item(&self) -> Option<Arc<MenuItem>> {
        lock(&self.fields).item.clone()
    }

    fn require_item(&self) -> Result<Arc<MenuItem>> {
        self.item().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    unsafe fn invoke(&self) -> Result<bool> {
        let (item, invoker) = {
            let fields = lock(&self.fields);
            (fields.item.clone(), fields.invoker.upgrade())
        };
        match (item, invoker) {
            (Some(item), Some(invoker)) => unsafe { invoker.invoke_item(item) },
            _ => Ok(false),
        }
    }

    pub(super) unsafe fn initialize(&self, item: &Arc<MenuItem>) -> Result<()> {
        let retired = lock(&self.fields).item.replace(item.clone());
        drop(retired);
        unsafe { self.set_icon(item.icon()?)? };
        let previous = std::mem::replace(&mut lock(&self.fields).title, item.title_condensed());
        drop(previous);
        unsafe { self.update_text_button_visibility()? };
        let view = self.inherited_view();
        view.set_id(item.id());
        unsafe { view.set_visibility(if item.is_visible()? { 0 } else { 8 })? };
        let source = view.reference()?;
        source.with_read(|read| unsafe { self.set_enabled_in_read(item.is_enabled(), read) })?;
        if item.submenu().is_some() && lock(&self.fields).forwarding.is_none() {
            let receiver: Arc<dyn ActionItemPopup> = self
                .same
                .upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let forwarding =
                unsafe { ForwardingListener::new_action_item(Arc::downgrade(&receiver), &source)? };
            lock(&self.fields).forwarding = Some(forwarding);
        }
        Ok(())
    }

    unsafe fn set_icon(&self, icon: Option<DrawableReference>) -> Result<()> {
        let previous = std::mem::replace(&mut lock(&self.fields).icon, icon.clone());
        drop(previous);
        if let Some(icon) = &icon {
            unsafe {
                crate::native_view::with_drawable(icon, |drawable| {
                    let mut width = drawable.intrinsic_width()?;
                    let mut height = drawable.intrinsic_height()?;
                    if width > self.max_icon_size {
                        let scale = self.max_icon_size as f32 / width as f32;
                        height = (height as f32 * scale) as i32;
                        width = self.max_icon_size;
                    }
                    if height > self.max_icon_size {
                        let scale = self.max_icon_size as f32 / height as f32;
                        width = (width as f32 * scale) as i32;
                        height = self.max_icon_size;
                    }
                    drawable.set_bounds(crate::native_rect::Rect {
                        left: 0,
                        top: 0,
                        right: width,
                        bottom: height,
                    })
                })?
            };
        }
        unsafe {
            self.text.set_compound_drawables([icon, None, None, None])?;
            self.update_text_button_visibility()
        }
    }

    pub(super) fn has_text(&self) -> Result<bool> {
        Ok(!self.text.text()?.text().is_empty()?)
    }

    /// # Safety
    /// Call on the same View owner through TextView layout invalidation.
    pub(crate) unsafe fn set_item_padding(&self, padding: [i32; 4]) -> Result<()> {
        lock(&self.fields).saved_padding_left = padding[0];
        unsafe { self.text.set_padding_super(padding) }
    }

    pub(super) unsafe fn set_expanded_format(&self, expanded: bool) -> Result<()> {
        let item = {
            let mut fields = lock(&self.fields);
            if fields.expanded_format == expanded {
                return Ok(());
            }
            fields.expanded_format = expanded;
            fields.item.clone()
        };
        if let Some(item) = item {
            item.action_format_changed()?;
        }
        Ok(())
    }

    pub(super) fn needs_divider_before(&self) -> Result<bool> {
        if !self.has_text()? {
            return Ok(false);
        }
        let item = self.require_item()?;
        Ok(unsafe { item.icon()? }.is_none())
    }

    unsafe fn update_text_button_visibility(&self) -> Result<()> {
        let title = lock(&self.fields).title.clone();
        let has_title = title.as_ref().map_or(Ok(false), |title| {
            title.text().is_empty().map(|empty| !empty)
        })?;
        let show_title = {
            let fields = lock(&self.fields);
            fields.icon.is_none() || fields.item.as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.shows_text_as_action()
                && (fields.allow_text_with_icon || fields.expanded_format)
        };
        let visible = has_title && show_title;
        let title = visible.then(|| lock(&self.fields).title.clone()).flatten();
        let view = self.inherited_view();
        view.reference()?.with_read(|read| unsafe {
            self.text.set_text_sequence_super(title.map(|value| value.rooted()), read)?;
            let description = self.require_item()?.content_description();
            let description = self.label_or_hidden_title(description, visible)?;
            view.set_content_description_sequence(
                description.map(|value| value.rooted()),
                Some(read),
            )?;
            let tooltip = self.require_item()?.tooltip_text();
            view.set_tooltip_text(self.label_or_hidden_title(tooltip, visible)?)
        })
    }

    fn label_or_hidden_title(&self, label: Option<TextRef>, title_visible: bool) -> Result<Option<TextRef>> {
        if label.as_ref().map_or(Ok(true), |value| value.text().is_empty())? {
            return if title_visible { Ok(None) } else { Ok(self.require_item()?.title()) };
        }
        Ok(label)
    }

    pub(super) fn set_presentation(
        &self,
        invoker: Weak<ActionMenuView>,
        presenter: Weak<ActionMenuPresenter>,
    ) {
        let mut fields = lock(&self.fields);
        fields.invoker = invoker;
        fields.presenter = presenter;
    }

    fn popup(&self) -> Option<Arc<MenuPopupHelper>> {
        let presenter = lock(&self.fields).presenter.upgrade()?;
        presenter.action_submenu()
    }
}

struct Click(Weak<ActionMenuItemView>);
impl OnClickListener for Click {
    fn source_root(&self) -> Result<Option<native_application_abi::Reference>> {
        Ok(None)
    }
    unsafe fn on_click(&self, _view: &ViewReference) -> Result<()> {
        if let Some(item) = self.0.upgrade() {
            unsafe { item.invoke()? };
        }
        Ok(())
    }
}

impl ActionItemPopup for ActionMenuItemView {
    unsafe fn start(&self) -> Result<bool> {
        Ok(unsafe { self.invoke()? } && self.popup().is_some_and(|popup| popup.is_showing()))
    }

    unsafe fn stop(&self) -> Result<bool> {
        if let Some(popup) = self.popup().filter(|popup| popup.is_showing()) {
            unsafe { popup.dismiss()? };
        }
        Ok(true)
    }

    fn list(&self) -> Option<Arc<crate::native_adapter::list_view::ListView>> {
        self.popup().and_then(|popup| popup.list())
    }
}

fn allow_text_with_icon(
    resources: &native_system_resources_client::Resources,
) -> Result<bool> {
    let config = crate::native_system_resources::configuration_for_resources(resources)?;
    Ok(config.with_fields(|config| config.screen_width_dp >= 480 || config.orientation == 2))
}

impl ViewObject for ActionMenuItemView {
    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.Button")
    }

    fn declaration_name(&self) -> Result<&'static [u16]> {
        Ok(crate::native_view::declaration_name!(
            "com.android.internal.view.menu.ActionMenuItemView"
        ))
    }
    fn inherited_view(&self) -> Arc<View> {
        self.text.inherited_view()
    }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> {
        None
    }
    fn group_layout(&self) -> Option<&dyn ViewGroupLayout> {
        None
    }
    fn text_view_superclass(&self) -> Option<&dyn TextViewSuperclass> {
        Some(self.text.as_ref())
    }
    fn action_menu_item_view(&self) -> Option<&Self> {
        Some(self)
    }
    fn on_finish_inflate(&self) -> Result<()> {
        self.text.on_finish_inflate()
    }
    fn resolve_layout_params(&self) -> Result<()> {
        self.text.resolve_layout_params()
    }
    fn on_set_alpha(&self, alpha: i32) -> Result<bool> {
        self.text.on_set_alpha(alpha)
    }
    fn has_transient_state(&self) -> bool {
        self.text.has_transient_state()
    }

    unsafe fn invalidate_drawable(&self, who: *const c_void) -> Result<()> {
        unsafe { self.text.invalidate_drawable(who) }
    }

    unsafe fn on_draw_in_read(
        &self,
        canvas: &crate::native_view::DrawingCanvas<'_>,
        read: &ViewReadLoan<'_>,
    ) -> Result<()> {
        unsafe { self.text.on_draw_in_read(canvas, read) }
    }

    unsafe fn on_layout_in_read(
        &self,
        changed: bool,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        read: &ViewReadLoan<'_>,
    ) -> Result<()> {
        unsafe {
            self.text
                .on_layout_in_read(changed, left, top, right, bottom, read)
        }
    }

    unsafe fn on_touch_event_super(&self, event: &MotionEvent) -> Result<bool> {
        let forwarding = {
            let fields = lock(&self.fields);
            fields.forwarding.clone().filter(|_| {
                fields
                    .item
                    .as_ref()
                    .is_some_and(|item| item.submenu().is_some())
            })
        };
        if let Some(forwarding) = forwarding {
            if unsafe { forwarding.on_touch(event)? } {
                return Ok(true);
            }
        }
        unsafe { self.text.on_touch_event_super(event) }
    }

    unsafe fn on_configuration_changed(
        &self,
        config: Option<&crate::native_configuration::ConfigurationReference>,
    ) -> Result<()> {
        unsafe { self.text.on_configuration_changed(config)? };
        let view = self.inherited_view();
        let context = view
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = unsafe { context.view_resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let allow_text = allow_text_with_icon(&resources)?;
        lock(&self.fields).allow_text_with_icon = allow_text;
        unsafe { self.update_text_button_visibility() }
    }

    unsafe fn on_restore_instance_state(
        &self,
        _state: Option<&crate::native_abs_saved_state::SavedStateLease>,
    ) -> Result<()> {
        unsafe { self.text.on_restore_instance_state(None) }
    }

    unsafe fn on_measure(&self, width: i32, height: i32) -> Result<()> {
        self.inherited_view()
            .reference()?
            .with_read(|read| unsafe { self.on_measure_in_read(width, height, read) })
    }

    unsafe fn on_measure_in_read(
        &self,
        width: i32,
        height: i32,
        read: &ViewReadLoan<'_>,
    ) -> Result<()> {
        let view = self.inherited_view();
        let text_visible = self.has_text()?;
        let saved_padding_left = lock(&self.fields).saved_padding_left;
        if text_visible && saved_padding_left >= 0 {
            let [_, top, right, bottom] = view.padding();
            unsafe { self.text.set_padding_super([saved_padding_left, top, right, bottom])? };
        }
        unsafe { self.text.on_measure_in_read(width, height, read)? };
        let mode = MeasureSpec::mode(width);
        let target = if mode == MeasureSpec::AT_MOST {
            MeasureSpec::size(width).min(self.min_width)
        } else {
            self.min_width
        };
        if mode != MeasureSpec::EXACTLY && self.min_width > 0 && view.measured_width() < target {
            unsafe {
                self.text.on_measure_in_read(
                    MeasureSpec::make(target, MeasureSpec::EXACTLY),
                    height,
                    read,
                )?
            };
        }
        let icon = (!text_visible).then(|| lock(&self.fields).icon.clone()).flatten();
        if let Some(icon) = icon {
            let bounds =
                unsafe { crate::native_view::with_drawable(&icon, |drawable| drawable.bounds())? };
            let left = view
                .measured_width()
                .wrapping_sub(bounds.right.wrapping_sub(bounds.left))
                / 2;
            let [_, top, right, bottom] = view.padding();
            unsafe { self.text.set_padding_super([left, top, right, bottom])? };
        }
        Ok(())
    }
}

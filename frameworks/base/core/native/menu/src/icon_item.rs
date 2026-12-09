// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/IconMenuItemView.java
//   Copyright (C) 2006 The Android Open Source Project

//! com.android.internal.view.menu.IconMenuItemView on its original TextView.
use super::{
    icon_view::{IconMenuLayoutParams, IconMenuView},
    popup::lock,
    r, MenuItem, Result,
};
use crate::{
    native_graphics_drawable::{borrow_instance, Rect},
    native_spannable::{PlainText, TextRef},
    native_text_view::{TextView, TextViewParentMethods},
    native_view::{
        ConstructorResources, DrawableReference, LayoutParamsObject, TextViewSuperclass,
        ViewContext, ViewLayoutParamsReference, ViewObject, ViewReadLoan, ViewReference,
    },
};
use native_system_resources_client::XmlResourceParser;
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use std::sync::{Arc, Mutex, OnceLock, Weak};

const CLASS: &[u16] =
    crate::native_view::declaration_name!("com.android.internal.view.menu.IconMenuItemView");
const BOTTOM_CENTER_HORIZONTAL: i32 = 0x51;
const CENTER: i32 = 0x11;
const START_CENTER_VERTICAL: i32 = 0x0080_0013;

#[derive(Default)]
struct Fields {
    item: Option<Arc<MenuItem>>,
    icon: Option<DrawableReference>,
    /// Group owns this TextView while it is a child. Both the original
    /// invoker and the stale-layout notification point back to that group.
    group: Weak<IconMenuView>,
    shortcut_mode: bool,
    shortcut_caption: Option<TextRef>,
}

struct Style {
    disabled_alpha: f32,
    text_appearance: i32,
}

#[derive(Default)]
pub(crate) struct IconMenuItemView {
    fields: Mutex<Fields>,
    style: OnceLock<Style>,
}

impl IconMenuItemView {
    pub(crate) unsafe fn new_xml(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        parser: &mut XmlResourceParser,
        source: u32,
    ) -> Result<(Arc<TextView>, ViewReference)> {
        // This payload has no separate View or declarations. XML construction
        // establishes the actual TextView before resolving this style suffix.
        let item = Arc::new(Self::default());
        let result = unsafe {
            TextView::new_styled_with_parent(
                context.clone(),
                ids,
                Some(parser),
                source,
                [0, 0],
                CLASS,
                (None, item.clone()),
            )?
        };
        let theme = unsafe { context.view_theme()? }.ok_or_else(null_pointer_failure)?;
        let mut attributes =
            theme.obtain_styled_attributes_xml_classified(parser, &r::MENUVIEW, 0, 0)?;
        let style = Style {
            disabled_alpha: attributes
                .get_float_classified(r::MENUVIEW_ITEMICONDISABLEDALPHA, 0.8)?,
            text_appearance: attributes
                .get_resource_id_classified(r::MENUVIEW_ITEMTEXTAPPEARANCE, -1)?,
        };
        attributes.recycle_classified()?;
        item.style
            .set(style)
            .map_err(|_| class_cast_message(None))?;
        Ok(result)
    }

    pub(crate) fn item(&self) -> Option<Arc<MenuItem>> {
        lock(&self.fields).item.clone()
    }

    pub(super) fn attach_to(&self, group: Weak<IconMenuView>) {
        lock(&self.fields).group = group;
    }

    pub(super) unsafe fn bind(&self, owner: &TextView, item: Arc<MenuItem>) -> Result<()> {
        unsafe { self.initialize_item(owner, &item)? };
        let view = owner.inherited_view();
        // IconMenuPresenter reapplies the row's current enabled state.
        view.reference()?
            .with_read(|read| unsafe { owner.set_enabled_in_read(view.is_enabled(), read) })?;
        self.apply_text_layout_params(owner)
    }

    pub(crate) unsafe fn initialize_item_view(
        &self,
        owner: &TextView,
        item: &Arc<MenuItem>,
    ) -> Result<()> {
        unsafe { self.initialize_item(owner, item)? };
        owner.inherited_view().reference()?.with_read(|read| unsafe {
            owner.set_enabled_in_read(item.is_enabled(), read)
        })
    }

    unsafe fn initialize_item(&self, owner: &TextView, item: &Arc<MenuItem>) -> Result<()> {
        let retired = lock(&self.fields).item.replace(item.clone());
        drop(retired);
        unsafe { self.initialize(owner, item.title_condensed(), item.icon()?)? };
        let view = owner.inherited_view();
        unsafe { view.set_visibility(if item.is_visible()? { 0 } else { 8 }) }
    }

    pub(super) unsafe fn initialize(
        &self,
        owner: &TextView,
        title: Option<TextRef>,
        icon: Option<DrawableReference>,
    ) -> Result<()> {
        let view = owner.inherited_view();
        unsafe {
            view.set_clickable(true)?;
            view.set_focusable(1)?;
        }
        let style = self.style.get().ok_or_else(null_pointer_failure)?;
        let reference = view.reference()?;
        if style.text_appearance != -1 {
            reference.with_read(|read| unsafe {
                owner.set_text_appearance(style.text_appearance, read)
            })?;
        }
        if lock(&self.fields).shortcut_mode {
            unsafe { self.set_caption_mode(owner, true)? };
        } else if let Some(title) = &title {
            reference.with_read(|read| unsafe {
                owner.set_text_sequence_super(Some(title.rooted()), read)
            })?;
        }
        unsafe { self.set_icon(owner, icon)? };
        if let Some(item) = self.item() {
            let content = item.content_description();
            let content = match content {
                Some(content) if content.text().len()? != 0 => Some(content),
                _ => title,
            };
            reference.with_read(|read| unsafe {
                view.set_content_description_sequence(content.map(|text| text.rooted()), Some(read))
            })?;
            unsafe { view.set_tooltip_text(item.tooltip_text())? };
        }
        Ok(())
    }

    pub(super) unsafe fn set_caption_mode(&self, owner: &TextView, requested: bool) -> Result<()> {
        let Some(item) = self.item() else {
            return Ok(());
        }; // More has no MenuItem.
        let show = requested && item.should_show_shortcut()?;
        lock(&self.fields).shortcut_mode = show;
        let title = if show {
            let cached = lock(&self.fields).shortcut_caption.clone();
            if let Some(cached) = cached {
                Some(cached)
            } else {
                let caption = PlainText::from_owned(unsafe { item.shortcut_label()? });
                let retired = lock(&self.fields).shortcut_caption.replace(caption.clone());
                drop(retired);
                Some(caption)
            }
        } else {
            item.title_condensed()
        };
        owner
            .inherited_view()
            .reference()?
            .with_read(|read| unsafe {
                owner.set_text_sequence_super(title.map(|title| title.rooted()), read)
            })
    }

    unsafe fn set_icon(&self, owner: &TextView, icon: Option<DrawableReference>) -> Result<()> {
        let retired = std::mem::replace(&mut lock(&self.fields).icon, icon.clone());
        drop(retired);
        let has_icon = icon.is_some();
        if let Some(icon) = &icon {
            let drawable = unsafe { borrow_instance(lock(icon).as_native_handle()) };
            drawable.set_bounds(Rect {
                left: 0,
                top: 0,
                right: drawable.intrinsic_width()?,
                bottom: drawable.intrinsic_height()?,
            })?;
        }
        unsafe { owner.set_text_compound_super([None, icon, None, None], false)? };
        unsafe {
            owner.set_gravity(if has_icon {
                BOTTOM_CENTER_HORIZONTAL
            } else {
                CENTER
            })?
        };
        if has_icon {
            owner.inherited_view().request_layout()?;
        }
        Ok(())
    }

    fn apply_text_layout_params(&self, owner: &TextView) -> Result<()> {
        let view = owner.inherited_view();
        let params: Arc<dyn LayoutParamsObject> = match view.layout_params() {
            None => IconMenuLayoutParams::for_item(),
            Some(ViewLayoutParamsReference::Group(params))
                if params.icon_menu_layout().is_some() =>
            {
                params
            }
            Some(_) => return Err(class_cast_message(None)),
        };
        let width = unsafe { owner.desired_width_for_current_text()? };
        params
            .icon_menu_layout()
            .ok_or_else(|| class_cast_message(None))?
            .set_desired_width(width as i32);
        view.set_layout_params(Some(params))
    }

    pub(crate) fn visibility_set(&self) -> Result<()> {
        let group = lock(&self.fields).group.upgrade();
        if let Some(group) = group {
            group.mark_stale_children()?;
        }
        Ok(())
    }
}

impl TextViewParentMethods for IconMenuItemView {
    fn declaration_name(&self) -> Result<&'static [u16]> {
        Ok(CLASS)
    }
    fn icon_menu_item(&self) -> Option<&Self> {
        Some(self)
    }

    fn on_text_changed(&self, owner: &TextView) -> Result<()> {
        self.apply_text_layout_params(owner)
    }

    unsafe fn perform_click(&self, owner: &TextView) -> Result<bool> {
        if unsafe { owner.perform_click_super()? } {
            return Ok(true);
        }
        let (group, item) = {
            let fields = lock(&self.fields);
            (fields.group.upgrade(), fields.item.clone())
        };
        if let Some(group) = group {
            if unsafe { group.menu()?.perform_item_action(item, None, 0)? } {
                unsafe { owner.inherited_view().play_sound_effect(0)? }; // CLICK
                return Ok(true);
            }
        }
        Ok(false)
    }

    unsafe fn layout_text_view(
        &self,
        owner: &TextView,
        _changed: bool,
        _bounds: [i32; 4],
        read: &ViewReadLoan<'_>,
    ) -> Result<()> {
        unsafe { owner.layout_text_super_public(read)? };
        let icon = lock(&self.fields).icon.clone();
        if let Some(icon) = icon {
            let line_top = unsafe { owner.first_line_top_in_view(read)? };
            let view = owner.inherited_view();
            let drawable = unsafe { borrow_instance(lock(&icon).as_native_handle()) };
            let [left, top, right, bottom] = crate::native_view_gravity::apply(
                START_CENTER_VERTICAL,
                drawable.intrinsic_width()?,
                drawable.intrinsic_height()?,
                [0, 0, view.width(), line_top],
                view.layout_direction()? == 1,
            );
            drawable.set_bounds(Rect {
                left,
                top,
                right,
                bottom,
            })?;
        }
        Ok(())
    }

    unsafe fn drawable_state_changed(
        &self,
        owner: &TextView,
        read: Option<&ViewReadLoan<'_>>,
    ) -> Result<()> {
        unsafe { owner.drawable_state_changed_super(read)? };
        let (item, icon) = {
            let fields = lock(&self.fields);
            (fields.item.clone(), fields.icon.clone())
        };
        if let (Some(item), Some(icon)) = (item, icon) {
            let view = owner.inherited_view();
            let alpha = if !item.is_enabled() && (view.is_pressed() || !view.is_focused()) {
                (self
                    .style
                    .get()
                    .ok_or_else(null_pointer_failure)?
                    .disabled_alpha
                    * 255.0) as i32
            } else {
                255
            };
            unsafe { borrow_instance(lock(&icon).as_native_handle()) }.set_alpha(alpha)?;
        }
        Ok(())
    }
}

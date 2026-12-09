// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/keyguard/KeyguardSliceView.java
// Copyright (C) 2017 The Android Open Source Project

//! KeyguardSliceView's local display of the original default provider's rows.
use crate::keyguard_slice_provider::{AttachedInstance, Row, Rows};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_drawable_client::Drawable;
use native_handler_runtime::CallbackFailure;
use native_text_view_client::TextView;
use native_throwable_sdk::null_pointer_failure;
use native_view_client::{View, ViewMember, ViewResult};
use std::{cell::{Cell, RefCell}, collections::BTreeMap, rc::Rc};

mod ids { include!(concat!(env!("OUT_DIR"), "/systemui_keyguard_slice_resource_ids.rs")); }

const VISIBLE: i32 = 0;
const GONE: i32 = 8;
const TAG_APP: u64 = 1 << 12;

type CreateTextView = dyn Fn() -> Result<ViewResult, CallbackFailure>;
type ContentChanged = dyn Fn() -> Result<(), CallbackFailure>;

#[derive(Clone, Copy)]
struct Dimensions {
    icon: i32,
    header_icon: i32,
    padding: i32,
    icon_padding: i32,
}

impl Dimensions {
    fn read(resources: &native_system_resources_client::Resources) -> Result<Self, CallbackFailure> {
        let dimension = |id| resources.dimension(id).map_err(|error| error.into_callback_failure());
        Ok(Self {
            icon: dimension(ids::WIDGET_ICON_SIZE)? as i32,
            header_icon: dimension(ids::HEADER_ICON_SIZE)? as i32,
            padding: dimension(ids::WIDGET_HORIZONTAL_PADDING)? as i32 / 2,
            icon_padding: dimension(ids::WIDGET_ICON_PADDING)? as i32,
        })
    }
}

struct Item {
    view: ViewMember,
    icon: Option<Drawable>,
}

/// Owned by Keyguard's view controller on MAIN. Insets and ViewRoot state
/// remain in the real framework views. The row factory creates the original
/// KeyguardSliceTextView subclass with its default style.
pub(crate) struct KeyguardSliceView {
    context: InwardApplicationContext,
    title: ViewMember,
    row: ViewMember,
    create_text_view: Rc<CreateTextView>,
    content_changed: Option<Rc<ContentChanged>>,
    items: RefCell<BTreeMap<Vec<u16>, Item>>,
    dimensions: Cell<Dimensions>,
    text_color: Cell<u32>,
    dark_amount: Cell<f32>,
    has_header: Cell<bool>,
}

impl KeyguardSliceView {
    /// # Safety
    /// Run on the original MAIN with the actual inflated KeyguardSliceView and source.
    pub(crate) fn finish_inflate(
        context: InwardApplicationContext, view: &View, text_color: u32,
        create_text_view: Rc<CreateTextView>, content_changed: Option<Rc<ContentChanged>>,
    ) -> Result<Self, CallbackFailure> {
        let title = view.find_view_by_id(ids::TITLE as i32)?.ok_or_else(null_pointer_failure)?.into_member();
        let row = view.find_view_by_id(ids::ROW as i32)?.ok_or_else(null_pointer_failure)?.into_member();
        let resources = view.resources()?.ok_or_else(null_pointer_failure)?;
        let dimensions = Dimensions::read(&resources)?;
        Ok(Self {
            context, title, row, create_text_view, content_changed, dimensions: Cell::new(dimensions),
            items: RefCell::new(BTreeMap::new()),
            text_color: Cell::new(text_color),
            dark_amount: Cell::new(0.0),
            has_header: Cell::new(false),
        })
    }

    /// The original same-process branch of KeyguardSliceViewController.refresh.
    /// # Safety
    /// The default provider and these original Keyguard views are live on MAIN.
    pub(crate) unsafe fn refresh_default(&self, attached: &AttachedInstance) -> Result<(), CallbackFailure> {
        native_trace_client::trace_begin(TAG_APP, Some("KeyguardSliceViewController#refresh"));
        if let Some(provider) = attached.get() {
            unsafe { self.show(provider.rows()?) }?;
        } else {
            native_log_output::warning_record(native_log_output::MAIN, "KeyguardSliceViewController",
                "Keyguard slice not bound yet?");
            self.hide()?;
        }
        native_trace_client::trace_end(TAG_APP);
        Ok(())
    }

    fn hide(&self) -> Result<(), CallbackFailure> {
        self.title.with_rooted(|title| title.view().set_visibility(GONE))?;
        self.row.with_rooted(|row| row.view().set_visibility(GONE))?;
        self.has_header.set(false);
        self.notify_content_changed()
    }

    unsafe fn show(&self, rows: Rows) -> Result<(), CallbackFailure> {
        native_trace_client::trace_begin(TAG_APP, Some("KeyguardSliceView#showSlice"));
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let has_header = rows.header.is_some();
        self.has_header.set(has_header);
        self.title.with_rooted(|title| {
            title.view().set_visibility(if has_header { VISIBLE } else { GONE })?;
            if let Some(header) = &rows.header {
                TextView::set_text(title.view(), header.title.as_deref())?;
            }
            Ok(())
        })?;
        let color = self.blend_color();
        unsafe { self.row.with_rooted(|row| {
            row.view().set_visibility(if has_header || !rows.entries.is_empty() { VISIBLE } else { GONE })?;
            let mut visible = Vec::with_capacity(rows.entries.len());
            for (index, entry) in rows.entries.into_iter().enumerate() {
                let tag = entry.uri.spelling()?;
                let existing = self.items.borrow().get(&tag).map(|item| item.view.clone());
                let view = if let Some(existing) = existing {
                    existing
                } else {
                    let button = (self.create_text_view)()?;
                    TextView::set_text_color(button.view(), color)?;
                    row.view().add_view_at(Some(button.view()), index as i32)?;
                    let member = button.into_member();
                    self.items.borrow_mut().insert(tag.clone(), Item { view: member.clone(), icon: None });
                    member
                };
                let icon = self.bind_item(&context, &view, entry, color, has_header)?;
                if let Some(item) = self.items.borrow_mut().get_mut(&tag) { item.icon = icon; }
                visible.push(tag);
            }
            let retired: Vec<_> = self.items.borrow().keys().filter(|tag| !visible.contains(tag))
                .cloned().collect();
            for tag in retired {
                let view = self.items.borrow().get(&tag).map(|item| item.view.clone())
                    .ok_or_else(null_pointer_failure)?;
                view.with_rooted(|view| row.view().remove_view(Some(view.view())))?;
                self.items.borrow_mut().remove(&tag);
            }
            Ok(())
        }) }?;
        self.notify_content_changed()?;
        native_trace_client::trace_end(TAG_APP);
        Ok(())
    }

    unsafe fn bind_item(
        &self, context: &Context, view: &ViewMember, entry: Row, color: u32, header: bool,
    ) -> Result<Option<Drawable>, CallbackFailure> {
        let dimensions = self.dimensions.get();
        let icon = match entry.end_icon {
            Some(icon) => icon.load_drawable(context.as_abi())?,
            None => None,
        };
        if let Some(icon) = &icon {
            let size = if header { dimensions.header_icon } else { dimensions.icon };
            let width = icon.intrinsic_width()? as f32;
            let height = icon.intrinsic_height()? as f32;
            let scaled = (width / height * size as f32) as i32;
            icon.set_bounds([0, 0, scaled.max(1), size])?;
            unsafe { icon.set_tint(color) }?;
        }
        view.with_rooted(|button| {
            let view = button.view();
            TextView::set_text(view, entry.title.as_deref())?;
            view.set_content_description(entry.description.as_deref())?;
            TextView::set_compound_drawables_relative(view, [icon.as_ref(), None, None, None])?;
            let has_text = entry.title.as_ref().is_some_and(|title| !title.is_empty());
            view.set_padding([0, dimensions.padding, 0, if has_text { dimensions.padding } else { 0 }])?;
            TextView::set_compound_drawable_padding(view, dimensions.icon_padding)?;
            // The local content rows have no primary actions. The provider's
            // separate action-only URI is filtered before this view sees it.
            view.set_clickable(false)
        })?;
        Ok(icon)
    }

    /// The original status area's palette blend toward white on AOD.
    /// # Safety
    /// Original MAIN and original current TextView children.
    pub(crate) unsafe fn set_dark_amount(&self, amount: f32) -> Result<(), CallbackFailure> {
        self.dark_amount.set(amount);
        unsafe { self.update_text_colors() }
    }

    /// # Safety
    /// Original MAIN and original current TextView children.
    pub(crate) unsafe fn set_text_color(&self, color: u32) -> Result<(), CallbackFailure> {
        self.text_color.set(color);
        unsafe { self.update_text_colors() }
    }

    unsafe fn update_text_colors(&self) -> Result<(), CallbackFailure> {
        let color = self.blend_color();
        self.title.with_rooted(|title| TextView::set_text_color(title.view(), color))?;
        let children: Vec<_> = self.items.borrow().values().map(|item|
            (item.view.clone(), item.icon.clone())).collect();
        for (child, icon) in children {
            child.with_rooted(|view| TextView::set_text_color(view.view(), color))?;
            if let Some(icon) = icon { unsafe { icon.set_tint(color) }?; }
        }
        Ok(())
    }

    fn blend_color(&self) -> u32 {
        let ratio = self.dark_amount.get();
        let color = self.text_color.get();
        let mut mixed = 0;
        for shift in [0u32, 8, 16, 24] {
            let channel = ((color >> shift) & 0xff) as f32;
            let blended = (channel * (1.0 - ratio) + 255.0 * ratio) as u32;
            mixed |= blended << shift;
        }
        mixed
    }

    fn notify_content_changed(&self) -> Result<(), CallbackFailure> {
        self.content_changed.as_ref().map_or(Ok(()), |callback| callback())
    }
}

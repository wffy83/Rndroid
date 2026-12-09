// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/Toolbar.java
// Copyright (C) 2014 The Android Open Source Project

//! Toolbar's navigation, logo, labels and custom children share its real ViewGroup.
use super::{
    Toolbar, ToolbarLayoutParams, GRAVITY_CENTER_VERTICAL, GRAVITY_START, VIEW_TYPE_SYSTEM,
};
use crate::{
    native_image_view::ImageView,
    native_spannable::{TextRef, TruncateAt},
    native_text_view::TextView,
    native_view::{
        ConstructorResources, DrawableReference, ImageViewSuperclass, OnClickListener,
        TextViewSuperclass, ViewBinding, ViewGroupLayout, ViewLayoutParamsReference, ViewObject,
    },
};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, PoisonError};

type Result<T> = std::result::Result<T, CallbackFailure>;

impl Toolbar {
    pub(super) fn own_reference(&self) -> Result<Arc<Self>> {
        self.same
            .upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(super) unsafe fn add_system_view(
        &self,
        child: Arc<dyn ViewObject>,
        allow_hide: bool,
    ) -> Result<()> {
        let view = child.inherited_view();
        let binding = ViewBinding::from_allocation(&child);
        let hide = {
            let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if fields
                .hidden_views
                .iter()
                .any(|entry| entry.same_allocation(&binding))
            {
                return Ok(());
            }
            allow_hide && fields.expanded_action_view.is_some()
        };
        if view
            .parent()?
            .and_then(|parent| parent.inherited_group())
            .is_some_and(|parent| Arc::ptr_eq(&parent, &self.group))
        {
            return Ok(());
        }
        let params: Arc<dyn crate::native_view::LayoutParamsObject> = match view.layout_params() {
            Some(ViewLayoutParamsReference::Group(params)) if params.toolbar_layout().is_some() => params,
            Some(ViewLayoutParamsReference::Group(params)) => self.copy_layout_params(&params)?,
            Some(window @ ViewLayoutParamsReference::Window(_)) => self.copy_window_layout_params(window.size())?,
            None => Arc::new(ToolbarLayoutParams::new(-2, -2, GRAVITY_START | GRAVITY_CENTER_VERTICAL, VIEW_TYPE_SYSTEM)),
        };
        params.toolbar_layout().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?
            .set_view_type(VIEW_TYPE_SYSTEM);
        if hide {
            view.set_layout_params(Some(params))?;
            self.fields
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .hidden_views
                .push(binding);
            return Ok(());
        }
        unsafe { self.group.add_view(Some(child), -1, params) }
    }

    pub(super) unsafe fn remove_system_view(&self, child: Arc<dyn ViewObject>) -> Result<()> {
        let binding = ViewBinding::from_allocation(&child);
        let attached = child.inherited_view().parent()?
            .and_then(|parent| parent.inherited_group())
            .is_some_and(|parent| Arc::ptr_eq(&parent, &self.group));
        if !attached && !self.fields.lock().unwrap_or_else(PoisonError::into_inner)
            .hidden_views.iter().any(|entry| entry.same_allocation(&binding))
        {
            return Ok(());
        }
        // removeView can reenter Toolbar and hide this same child during an expansion.
        unsafe { self.group.remove_view(Some(child), None, None)? };
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            fields
                .hidden_views
                .iter()
                .position(|entry| entry.same_allocation(&binding))
                .map(|index| fields.hidden_views.remove(index))
        };
        drop(previous);
        Ok(())
    }

    pub(super) fn navigation_icon(&self) -> Option<DrawableReference> {
        let nav = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .nav_button_view
            .clone();
        nav.and_then(|button| button.image_drawable())
    }

    pub(super) fn navigation_description(&self) -> Option<TextRef> {
        self.fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .navigation_description
            .clone()
    }

    pub(super) unsafe fn set_navigation_description(&self, value: Option<TextRef>) -> Result<()> {
        let visible = nonempty(value.as_ref())?;
        let button = if visible {
            Some(unsafe { self.ensure_nav_button_view(&ConstructorResources::framework())? })
        } else {
            self.fields
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .nav_button_view
                .clone()
        };
        if let Some(button) = button {
            let view = button.inherited_view();
            let reference = view.reference()?;
            reference.with_read(|read| unsafe {
                view.set_content_description_sequence(
                    value.as_ref().map(TextRef::rooted),
                    Some(read),
                )
            })?;
        }
        let old = std::mem::replace(
            &mut self
                .fields
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .navigation_description,
            value,
        );
        drop(old);
        Ok(())
    }

    pub(super) unsafe fn set_navigation_click_listener(
        &self,
        callback: Option<Arc<dyn OnClickListener>>,
    ) -> Result<()> {
        let button = unsafe { self.ensure_nav_button_view(&ConstructorResources::framework())? };
        unsafe { button.inherited_view().set_click_listener(callback) }
    }

    unsafe fn logo_view(&self, needed: bool) -> Result<Option<Arc<ImageView>>> {
        let previous = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .logo_view
            .clone();
        if previous.is_some() || !needed {
            return Ok(previous);
        }
        let context = self
            .group
            .view()
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let logo = unsafe {
            ImageView::new_context(
                context.clone(),
                &ConstructorResources::framework(),
                crate::native_view::declaration_name!("android.widget.ImageView"),
                None,
            )?
        };
        self.fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .logo_view = Some(logo.clone());
        Ok(Some(logo))
    }

    pub(super) unsafe fn set_logo(&self, value: Option<DrawableReference>) -> Result<()> {
        let Some(logo) = (unsafe { self.logo_view(value.is_some())? }) else {
            return Ok(());
        };
        if value.is_some() {
            unsafe { self.add_system_view(logo.clone(), true)? };
        } else {
            unsafe { self.remove_system_view(logo.clone())? };
        }
        unsafe { logo.set_image_drawable_super(value) }
    }

    pub(super) unsafe fn set_logo_description(&self, value: Option<TextRef>) -> Result<()> {
        if let Some(logo) = unsafe { self.logo_view(nonempty(value.as_ref())?)? } {
            let view = logo.inherited_view();
            view.reference()?.with_read(|read| unsafe {
                view.set_content_description_sequence(
                    value.as_ref().map(TextRef::rooted),
                    Some(read),
                )
            })?;
        }
        Ok(())
    }

    pub(super) fn set_label_color(&self, subtitle: bool, color: u32) -> Result<()> {
        let label = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if subtitle {
                fields.subtitle_color = color;
                fields.subtitle_view.clone()
            } else {
                fields.title_color = color;
                fields.title_view.clone()
            }
        };
        if let Some(label) = label {
            label
                .inherited_view()
                .reference()?
                .with_read(|read| label.set_text_color(color, read))?;
        }
        Ok(())
    }

    pub(super) unsafe fn set_label_appearance(&self, subtitle: bool, appearance: u32) -> Result<()> {
        let label = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if subtitle {
                fields._subtitle_text_appearance = appearance;
                fields.subtitle_view.clone()
            } else {
                fields._title_text_appearance = appearance;
                fields.title_view.clone()
            }
        };
        if let Some(label) = label {
            label.inherited_view().reference()?.with_read(|read| unsafe {
                label.set_text_appearance(appearance as i32, read)
            })?;
        }
        Ok(())
    }

    pub(super) fn label(&self, subtitle: bool) -> Option<TextRef> {
        let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
        if subtitle {
            fields.subtitle.clone()
        } else {
            fields.title.clone()
        }
    }

    pub(super) unsafe fn set_label(&self, subtitle: bool, value: Option<TextRef>) -> Result<()> {
        let (previous, appearance, color) = {
            let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if subtitle {
                (
                    fields.subtitle_view.clone(),
                    fields._subtitle_text_appearance,
                    fields.subtitle_color,
                )
            } else {
                (
                    fields.title_view.clone(),
                    fields._title_text_appearance,
                    fields.title_color,
                )
            }
        };
        let enabled = nonempty(value.as_ref())?;
        let label = if let Some(previous) = previous {
            Some(previous)
        } else if enabled {
            let context = self
                .group
                .view()
                .context()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let (view, reference) = unsafe {
                TextView::new_context(context.clone(), &ConstructorResources::framework())?
            };
            reference.with_read(|read| unsafe {
                view.set_single_line(true, read)?;
                view.set_ellipsize(Some(TruncateAt::End))?;
                if appearance != 0 {
                    view.set_text_appearance(appearance as i32, read)?;
                }
                if color != 0 {
                    view.set_text_color(color, read)?;
                }
                Ok(())
            })?;
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if subtitle {
                fields.subtitle_view = Some(view.clone());
            } else {
                fields.title_view = Some(view.clone());
            }
            Some(view)
        } else {
            None
        };
        if let Some(label) = label {
            if enabled {
                unsafe { self.add_system_view(label.clone(), true)? };
            } else {
                unsafe { self.remove_system_view(label.clone())? };
            }
            let reference = label.inherited_view().reference()?;
            reference.with_read(|read| unsafe {
                label.set_text_sequence_super(value.as_ref().map(TextRef::rooted), read)
            })?;
        }
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            let field = if subtitle {
                &mut fields.subtitle
            } else {
                &mut fields.title
            };
            std::mem::replace(field, value)
        };
        drop(old);
        Ok(())
    }

    pub(super) fn visible_logo(&self) -> Result<Option<crate::native_view::ViewReference>> {
        let logo = self.fields.lock().unwrap_or_else(PoisonError::into_inner).logo_view.clone();
        self.visible_system_child(logo.as_deref())
    }

    pub(super) fn visible_start_button(&self, collapse: bool)
        -> Result<Option<crate::native_view::ViewReference>> {
        let button = {
            let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if collapse { fields.collapse_button.clone() } else { fields.nav_button_view.clone() }
        };
        self.visible_system_child(button.as_deref())
    }

    fn visible_label(&self, subtitle: bool) -> Result<Option<crate::native_view::ViewReference>> {
        let label = {
            let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if subtitle { fields.subtitle_view.clone() } else { fields.title_view.clone() }
        };
        self.visible_system_child(label.as_deref())
    }
}

pub(super) fn nonempty(value: Option<&TextRef>) -> Result<bool> {
    value.map_or(Ok(false), |value| {
        value.text().is_empty().map(|empty| !empty)
    })
}

impl Toolbar {
    pub(super) fn visible_system_child<V: ViewObject>(
        &self,
        child: Option<&V>,
    ) -> Result<Option<crate::native_view::ViewReference>> {
        let Some(child) = child else {
            return Ok(None);
        };
        let view = child.inherited_view();
        if self.should_layout(&view)? {
            return view.reference().map(Some);
        }
        Ok(None)
    }

    pub(super) unsafe fn measure_labels(
        &self,
        width_spec: i32,
        height_spec: i32,
        width_used: i32,
        collapsing: &mut [i32; 2],
    ) -> Result<[i32; 3]> {
        let [start, top, end, bottom] = self.title_margins();
        let width_used = width_used.wrapping_add(start).wrapping_add(end);
        let vertical = top.wrapping_add(bottom);
        let mut width = 0;
        let mut height = 0i32;
        let mut state = 0;
        for subtitle in [false, true] {
            let Some(label) = self.visible_label(subtitle)? else {
                continue;
            };
            let measured = unsafe {
                self.measure_child_collapse_margins(
                    &label,
                    width_spec,
                    width_used,
                    height_spec,
                    height.wrapping_add(vertical),
                    collapsing,
                )?
            };
            let [left, top, right, bottom] = Self::child_margins(label.view());
            width = if !subtitle {
                label
                    .view()
                    .measured_width()
                    .wrapping_add(left)
                    .wrapping_add(right)
            } else {
                width.max(measured)
            };
            height = height
                .wrapping_add(label.view().measured_height())
                .wrapping_add(top)
                .wrapping_add(bottom);
            state |= label.view().measured_state();
        }
        Ok([width, height, state])
    }

    pub(super) unsafe fn layout_labels(
        &self,
        mut edges: [i32; 2],
        [height, pad_top, pad_bottom]: [i32; 3],
        rtl: bool,
        collapsing: &mut [i32; 2],
    ) -> Result<[i32; 2]> {
        let [head, tail] = [self.visible_label(false)?, self.visible_label(true)?];
        let Some(first) = head.as_ref().or(tail.as_ref()) else {
            return Ok(edges);
        };
        let last = tail.as_ref().unwrap_or(first);
        let [margin_start, margin_top, _, margin_bottom] = self.title_margins();
        let mut text_height = 0i32;
        let mut has_width = false;
        for label in [head.as_ref(), tail.as_ref()].into_iter().flatten() {
            let [_, top, _, bottom] = Self::child_margins(label.view());
            text_height = text_height
                .wrapping_add(label.view().measured_height())
                .wrapping_add(top)
                .wrapping_add(bottom);
            has_width |= label.view().measured_width() > 0;
        }
        let ([_, first_top, _, first_bottom], [_, _, _, last_bottom]) = (
            Self::child_margins(first.view()),
            Self::child_margins(last.view()),
        );
        let gravity = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .gravity
            & super::GRAVITY_VERTICAL_MASK;
        let mut top = match gravity {
            super::GRAVITY_TOP => self.group.view().padding()[1]
                .wrapping_add(first_top).wrapping_add(margin_top),
            super::GRAVITY_BOTTOM => height
                .wrapping_sub(pad_bottom)
                .wrapping_sub(last_bottom)
                .wrapping_sub(margin_bottom)
                .wrapping_sub(text_height),
            _ => {
                let space = height.wrapping_sub(pad_top).wrapping_sub(pad_bottom);
                let mut before = space.wrapping_sub(text_height) / 2;
                let start = first_top.wrapping_add(margin_top);
                if before < start {
                    before = start;
                } else {
                    let after = space.wrapping_sub(text_height).wrapping_sub(before);
                    if after < first_bottom.wrapping_add(margin_bottom) {
                        before = before
                            .wrapping_sub(
                                last_bottom.wrapping_add(margin_bottom).wrapping_sub(after),
                            )
                            .max(0);
                    }
                }
                pad_top.wrapping_add(before)
            }
        };
        let side = usize::from(rtl);
        let start = if has_width { margin_start } else { 0 };
        let delta = start.wrapping_sub(collapsing[side]);
        collapsing[side] = delta.wrapping_neg().max(0);
        let anchor = if rtl {
            edges[1].wrapping_sub(delta.max(0))
        } else {
            edges[0].wrapping_add(delta.max(0))
        };
        let mut ends = [anchor; 2];
        for (index, label) in [head, tail].into_iter().enumerate() {
            let Some(label) = label else {
                continue;
            };
            let [_, leading, _, trailing] = Self::child_margins(label.view());
            if index == 1 {
                top = top.wrapping_add(leading);
            }
            let width = label.view().measured_width();
            let bottom = top.wrapping_add(label.view().measured_height());
            let (left, right) = if rtl {
                (anchor.wrapping_sub(width), anchor)
            } else {
                (anchor, anchor.wrapping_add(width))
            };
            unsafe { label.layout(left, top, right, bottom)? };
            top = bottom.wrapping_add(trailing);
            let margin_end = self.title_margins()[2];
            ends[index] = if rtl {
                // The original subtitle path subtracts the trailing margin from its right edge.
                (if index == 1 { right } else { left }).wrapping_sub(margin_end)
            } else {
                right.wrapping_add(margin_end)
            };
        }
        edges[side] = if !has_width { anchor } else if rtl {
            ends[0].min(ends[1])
        } else {
            ends[0].max(ends[1])
        };
        Ok(edges)
    }

    fn title_margins(&self) -> [i32; 4] {
        let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
        [
            fields._title_margin_start,
            fields._title_margin_top,
            fields._title_margin_end,
            fields._title_margin_bottom,
        ]
    }
}

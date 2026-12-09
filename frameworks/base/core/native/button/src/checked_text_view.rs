// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/CheckedTextView.java
//   Copyright (C) 2007 The Android Open Source Project

//! The original CheckedTextView, used by ListView's choice row layouts.

use super::r;
use crate::{
    native_graphics_drawable::{BackgroundDrawableCallback, Rect},
    native_text_view::{TextView, TextViewParentMethods},
    native_view::{
        with_drawable, ConstructorResources, DrawableReference, DrawableState, DrawingCanvas,
        ViewContext, ViewObject, ViewReadLoan, ViewReference,
    },
};
use native_color_state_list_client::ColorStateList;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlResourceParser;
use std::{
    ffi::c_void,
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError},
};

mod sdk;

type Result<T> = std::result::Result<T, CallbackFailure>;

const END: i32 = 0x0080_0005;
static CHECKED: LazyLock<DrawableState> =
    LazyLock::new(|| crate::native_view::new_drawable_state(vec![r::STATE_CHECKED]));

struct Fields {
    checked: bool,
    resource: u32,
    mark: Option<DrawableReference>,
    tint: Option<Option<ColorStateList>>,
    blend: Option<Option<i32>>,
    base_padding: i32,
    width: i32,
    gravity: i32,
    needs_layout: bool,
}

/// Actual CheckedTextView fields embedded in its original TextView allocation.
pub struct CheckedTextView(Mutex<Fields>);

impl CheckedTextView {
    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn is_checked(&self) -> bool {
        self.fields().checked
    }

    pub(crate) unsafe fn set_checked(&self, owner: &TextView, checked: bool) -> Result<()> {
        let changed = {
            let mut fields = self.fields();
            std::mem::replace(&mut fields.checked, checked) != checked
        };
        if changed {
            unsafe { owner.refresh_drawable_state()? };
            unsafe { owner.inherited_view().notify_accessibility_state_changed(0)? };
        }
        Ok(())
    }

    fn mark(&self) -> Option<DrawableReference> {
        self.fields().mark.clone()
    }

    unsafe fn set_mark_resource(&self, owner: &TextView, resource: u32) -> Result<()> {
        if resource != 0 && self.fields().resource == resource {
            return Ok(());
        }
        let mark = if resource == 0 {
            None
        } else {
            unsafe { owner.inherited_view().context_resource_drawable(resource)? }
        };
        unsafe { self.set_mark(owner, mark, resource) }
    }

    unsafe fn set_mark(&self, owner: &TextView, mark: Option<DrawableReference>, resource: u32) -> Result<()> {
        let view = owner.inherited_view();
        if let Some(old) = self.mark() {
            unsafe { with_drawable(&old, |drawable| {
                drawable.set_callback(None);
                Ok(())
            })? };
            view.unschedule_drawable_all(&old)?;
        }
        let needs_layout = match (self.mark().as_ref(), mark.as_ref()) {
            (Some(old), Some(new)) => !super::same_drawable(old, new),
            (None, None) => false,
            _ => true,
        };
        self.fields().needs_layout = needs_layout;
        if let Some(mark) = mark.as_ref() {
            let callback: Arc<dyn BackgroundDrawableCallback> = view.clone();
            unsafe { with_drawable(mark, |drawable| {
                drawable.set_callback(Some(callback));
                drawable.set_visible(view.visibility() == 0, false)?;
                drawable.set_state(Some(CHECKED.clone()))?;
                owner.set_min_height(drawable.intrinsic_height()?)?;
                let width = drawable.intrinsic_width()?;
                self.fields().width = width;
                drawable.set_state(view.drawable_state()?)?;
                Ok(())
            })? }
        } else {
            self.fields().width = 0;
        }
        let retired = {
            let mut fields = self.fields();
            fields.resource = resource;
            std::mem::replace(&mut fields.mark, mark)
        };
        drop(retired);
        unsafe { self.apply_tint(owner)? };
        unsafe { view.resolve_padding() }
    }

    fn mark_on_left(&self, rtl: bool) -> bool {
        crate::native_view_gravity::absolute(self.fields().gravity, rtl) & 7 == 3
    }

    pub(crate) fn set_base_padding(&self, owner: &TextView, padding: [i32; 4]) -> Result<()> {
        let left = self.mark_on_left(owner.inherited_view().layout_direction()? == 1);
        self.fields().base_padding = padding[if left { 0 } else { 2 }];
        Ok(())
    }

    pub(crate) fn update_padding(&self, owner: &TextView, direction: i32) -> Result<()> {
        let view = owner.inherited_view();
        view.reset_horizontal_padding_to_initial_values()?;
        let (padding, layout) = {
            let fields = self.fields();
            (fields.base_padding.wrapping_add(fields.width), fields.needs_layout)
        };
        let changed = view.set_resolved_horizontal_padding(self.mark_on_left(direction == 1), padding);
        if changed || layout {
            view.request_layout()?;
            self.fields().needs_layout = false;
        }
        Ok(())
    }

    pub(crate) fn owns_mark(&self, drawable: *const c_void) -> bool {
        self.mark().is_some_and(|mark| crate::native_view::drawable_handle(&mark) == drawable)
    }

    pub(crate) unsafe fn set_mark_visible(&self, visible: bool) -> Result<()> {
        if let Some(mark) = self.mark() {
            unsafe { with_drawable(&mark, |drawable| drawable.set_visible(visible, false))? };
        }
        Ok(())
    }

    pub(crate) unsafe fn mark_hotspot(&self, x: f32, y: f32) -> Result<()> {
        if let Some(mark) = self.mark() {
            unsafe { with_drawable(&mark, |drawable| drawable.set_hotspot(x, y))? };
        }
        Ok(())
    }

    unsafe fn apply_tint(&self, owner: &TextView) -> Result<()> {
        let (mark, tint, blend) = {
            let fields = self.fields();
            (fields.mark.clone(), fields.tint.clone(), fields.blend)
        };
        let Some(mark) = mark else { return Ok(()); };
        if tint.is_none() && blend.is_none() {
            return Ok(());
        }
        unsafe {
            with_drawable(&mark, |drawable| {
                drawable.mutate()?;
                if let Some(tint) = tint {
                    drawable.set_tint_list(tint)?;
                }
                if let Some(blend) = blend {
                    drawable.set_tint_blend_mode(blend)?;
                }
                if drawable.is_stateful()? {
                    drawable.set_state(owner.inherited_view().drawable_state()?)?;
                }
                Ok(())
            })
        }
    }

    pub(crate) unsafe fn new_xml(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        parser: &mut XmlResourceParser,
        source: u32,
    ) -> Result<(Arc<TextView>, ViewReference)> {
        unsafe { Self::new(context, ids, Some(parser), source, [r::CHECKEDTEXTVIEWSTYLE, 0]) }
    }

    unsafe fn new(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        mut parser: Option<&mut XmlResourceParser>,
        source: u32,
        style: [u32; 2],
    ) -> Result<(Arc<TextView>, ViewReference)> {
        let fields = Arc::new(Self(Mutex::new(Fields {
            checked: false, resource: 0, mark: None, tint: None, blend: None,
            base_padding: 0, width: 0, gravity: END, needs_layout: false,
        })));
        let (owner, reference) = unsafe {
            TextView::new_styled_with_parent(
                context.clone(), ids, parser.as_deref_mut(), source, style,
                fields.declaration_name()?, (None, fields.clone()),
            )?
        };
        let theme = unsafe { context.view_theme()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = match parser {
            Some(parser) => theme.obtain_styled_attributes_xml_classified(parser, &r::CHECKEDTEXTVIEW, style[0], style[1])?,
            None => theme.obtain_styled_attributes_null_classified(&r::CHECKEDTEXTVIEW, style[0], style[1])?,
        };
        owner.inherited_view().save_attribute_data_for_styleable()?;
        if let Some(mark) = crate::native_system_resources::styled_drawable(&attributes, r::CHECKEDTEXTVIEW_CHECKMARK)? {
            unsafe { fields.set_mark(&owner, Some(Arc::new(Mutex::new(mark))), 0)? };
        }
        if attributes.has_value_classified(r::CHECKEDTEXTVIEW_CHECKMARKTINTMODE)? {
            let value = attributes.get_int(r::CHECKEDTEXTVIEW_CHECKMARKTINTMODE, -1)?;
            fields.fields().blend = Some(crate::native_graphics_drawable::parse_blend_mode(value, None));
        }
        if attributes.has_value_classified(r::CHECKEDTEXTVIEW_CHECKMARKTINT)? {
            fields.fields().tint = Some(attributes.get_color_state_list(r::CHECKEDTEXTVIEW_CHECKMARKTINT)?);
        }
        fields.fields().gravity = attributes.get_int(r::CHECKEDTEXTVIEW_CHECKMARKGRAVITY, END)?;
        let checked = attributes.get_boolean_classified(r::CHECKEDTEXTVIEW_CHECKED, false)?;
        unsafe { owner.set_checked_if_checkable(checked)? };
        attributes.recycle_classified()?;
        unsafe { fields.apply_tint(&owner)? };
        Ok((owner, reference))
    }
}

impl TextViewParentMethods for CheckedTextView {
    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.CheckedTextView")
    }
    fn checked_text_view(&self) -> Option<&CheckedTextView> { Some(self) }
    fn declaration_name(&self) -> Result<&'static [u16]> {
        Ok(crate::native_view::declaration_name!("android.widget.CheckedTextView"))
    }

    unsafe fn draw_text_view(&self, owner: &TextView, canvas: &DrawingCanvas<'_>, read: &ViewReadLoan<'_>) -> Result<()> {
        unsafe { owner.on_draw_super(canvas, read)? };
        let (mark, base, width) = {
            let fields = self.fields();
            (fields.mark.clone(), fields.base_padding, fields.width)
        };
        let Some(mark) = mark else { return Ok(()); };
        let view = owner.inherited_view();
        let [scroll_x, _] = view.scroll();
        let left = if self.mark_on_left(view.layout_direction()? == 1) {
            base
        } else {
            view.width().wrapping_sub(base).wrapping_sub(width)
        }.wrapping_add(scroll_x);
        let bounds = unsafe { with_drawable(&mark, |drawable| {
            let height = drawable.intrinsic_height()?;
            let available = view.height().wrapping_sub(height);
            let top = match owner.gravity() & 0x70 { 0x50 => available, 0x10 => available / 2, _ => 0 };
            let bounds = Rect {
                left, top, right: left.wrapping_add(width), bottom: top.wrapping_add(height),
            };
            drawable.set_bounds(bounds)?;
            drawable.draw(canvas)?;
            Ok(bounds)
        })? };
        if let Some(background) = view.background() {
            unsafe { with_drawable(&background, |drawable| drawable.set_hotspot_bounds(bounds))? };
        }
        Ok(())
    }

    fn create_drawable_state(&self, owner: &TextView, extra_space: i32) -> Result<Option<DrawableState>> {
        let state = owner.create_drawable_state_super(extra_space.wrapping_add(1))?;
        if unsafe { owner.checked_with_default(|| self.is_checked())? } {
            crate::native_view::merge_drawable_states(state.as_ref(), Some(&CHECKED))?;
        }
        Ok(state)
    }

    unsafe fn drawable_state_changed(&self, owner: &TextView, read: Option<&ViewReadLoan<'_>>) -> Result<()> {
        unsafe { owner.drawable_state_changed_super(read)? };
        if let Some(mark) = self.mark() {
            let view = owner.inherited_view();
            let invalidate = unsafe { with_drawable(&mark, |drawable| {
                Ok(drawable.is_stateful()? && drawable.set_state(view.drawable_state_in_source(read)?)?)
            })? };
            if invalidate {
                unsafe { owner.invalidate_drawable(crate::native_view::drawable_handle(&mark))? };
            }
        }
        Ok(())
    }

    unsafe fn jump_drawables_to_current_state(&self, owner: &TextView, read: Option<&ViewReadLoan<'_>>) -> Result<()> {
        unsafe { owner.jump_drawables_to_current_state_super(read)? };
        if let Some(mark) = self.mark() {
            unsafe { with_drawable(&mark, |drawable| drawable.jump_to_current_state())? };
        }
        Ok(())
    }

    unsafe fn verify_drawable(&self, owner: &TextView, drawable: *const c_void) -> Result<bool> {
        Ok(self.owns_mark(drawable) || unsafe { owner.verify_compound_drawable_super(drawable)? })
    }
}

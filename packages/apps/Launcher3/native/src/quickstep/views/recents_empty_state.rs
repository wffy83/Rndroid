// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RecentsView's original empty-message fields and first valid-size layout.
//! Called even while the normal Home overview panel is INVISIBLE.
use native_drawable_client::Drawable;
use native_handler_runtime::CallbackFailure;
use native_spannable_client::CharSequence;
use native_text_layout_client::{Alignment, Layout, StaticLayoutBuilder};
use native_text_paint_client::TextPaint;
use native_view_client::{ConstructorContext, View};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub(super) struct EmptyState {
    icon: RefCell<Option<Drawable>>,
    message: RefCell<Option<CharSequence>>,
    paint: RefCell<Option<Rc<TextPaint>>>,
    padding: Cell<i32>,
    layout: RefCell<Option<Layout>>,
    last_measure_size: RefCell<Option<native_graphics_point_sdk::Point>>,
    show: Cell<bool>,
    listener: RefCell<Option<Rc<dyn Fn(bool) -> Result<(), CallbackFailure>>>>,
}
impl EmptyState {
    pub(super) fn showing(&self) -> bool { self.show.get() }

    pub(super) fn uninitialized() -> Self {
        Self {
            icon: RefCell::new(None),
            message: RefCell::new(None),
            paint: RefCell::new(None),
            padding: Cell::new(0),
            layout: RefCell::new(None),
            last_measure_size: RefCell::new(None),
            show: Cell::new(false),
            listener: RefCell::new(None),
        }
    }
    pub(super) fn initialize_size_field(&self) -> Result<(), CallbackFailure> {
        let point = native_graphics_point_sdk::Point::new()?;
        let old = self.last_measure_size.replace(Some(point));
        drop(old);
        Ok(())
    }
    fn last_size(&self) -> Result<native_graphics_point_sdk::Point, CallbackFailure> {
        self.last_measure_size
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(super) unsafe fn initialize(
        &self,
        view: &View,
        context: &ConstructorContext,
    ) -> Result<(), CallbackFailure> {
        let icon = context.drawable(crate::r::DRAWABLE_IC_EMPTY_RECENTS)?;
        let old = self.icon.replace(icon);
        drop(old);
        let icon = self.icon()?;
        native_view_client::set_drawable_view_callback(&icon, Some(view))?;
        let resources = context
            .resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let message = resources.text_sequence(crate::r::STRING_RECENTS_EMPTY_MESSAGE)?;
        let old = self.message.replace(Some(message));
        drop(old);
        let paint = Rc::new(TextPaint::new()?);
        let old = self.paint.replace(Some(paint.clone()));
        drop(old);
        let theme = context
            .theme()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        paint
            .paint()
            .set_color(crate::graphics::graphics_utils::attr_color(
                &theme,
                crate::r::ATTR_TEXTCOLORPRIMARY,
            )? as u32);
        let resources = view
            .resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        paint.paint().set_text_size(
            resources
                .dimension_float(crate::r::DIMEN_RECENTS_EMPTY_MESSAGE_TEXT_SIZE)
                .map_err(|error| error.into_callback_failure())?,
        );
        let family = crate::util::themes::default_body_font(context)?;
        let face = native_typeface_client::Typeface::create(family.as_deref(), 0)?;
        paint.paint().set_typeface(Some(&face))?;
        paint.paint().set_anti_alias(true);
        let resources = view
            .resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.padding.set(
            resources
                .dimension(crate::r::DIMEN_RECENTS_EMPTY_MESSAGE_TEXT_PADDING)
                .map_err(|error| error.into_callback_failure())?,
        );
        view.set_will_not_draw(false)
    }
    fn icon(&self) -> Result<Drawable, CallbackFailure> {
        self.icon
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn message(&self) -> Result<CharSequence, CallbackFailure> {
        self.message
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(super) unsafe fn update_message(
        &self,
        view: &View,
        task_count: i32,
    ) -> Result<(), CallbackFailure> {
        let empty = task_count == 0;
        let bounds = view.bounds()?;
        let size = [
            bounds[2].wrapping_sub(bounds[0]),
            bounds[3].wrapping_sub(bounds[1]),
        ];
        let changed = self.last_size()?.values()? != size;
        if empty == self.show.get() && !changed {
            return Ok(());
        }
        if empty {
            let text = self.message()?;
            view.set_content_description_sequence(Some(&text))?;
        } else {
            view.set_content_description(Some(&[]))?;
        }
        self.show.set(empty);
        unsafe { self.update_ui(view, changed) }?;
        view.invalidate()?;
        let listener = self.listener.borrow().clone();
        if let Some(listener) = listener {
            listener(self.show.get())?;
        }
        Ok(())
    }
    pub(super) unsafe fn update_ui(
        &self,
        view: &View,
        size_changed: bool,
    ) -> Result<(), CallbackFailure> {
        let bounds = view.bounds()?;
        let width = bounds[2].wrapping_sub(bounds[0]);
        let height = bounds[3].wrapping_sub(bounds[1]);
        let valid = width > 0 && height > 0;
        if size_changed && valid {
            let old = self.layout.replace(None);
            drop(old);
            self.last_size()?.set([width, height])?;
        }
        if self.show.get() && valid && self.layout.borrow().is_none() {
            let size = self.last_size()?.values()?;
            let padding = self.padding.get();
            let width = size[0].wrapping_sub(padding).wrapping_sub(padding);
            let message = self.message()?;
            let paint = self
                .paint
                .borrow()
                .clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let builder = unsafe { StaticLayoutBuilder::obtain(
                Some(&message),
                0,
                message.length()?,
                Some(&paint),
                width,
            ) }?;
            builder.set_alignment(Some(Alignment::Center))?;
            let layout = unsafe { builder.build() }?;
            let old = self.layout.replace(Some(layout));
            drop(old);
            let layout = self
                .layout
                .borrow()
                .clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let total = layout
                .height()?
                .wrapping_add(self.padding.get())
                .wrapping_add(self.icon()?.intrinsic_height()?);
            let size = self.last_size()?.values()?;
            let top = size[1].wrapping_sub(total) / 2;
            let left = size[0].wrapping_sub(self.icon()?.intrinsic_width()?) / 2;
            let right = left.wrapping_add(self.icon()?.intrinsic_width()?);
            let bottom = top.wrapping_add(self.icon()?.intrinsic_height()?);
            self.icon()?.set_bounds([left, top, right, bottom])?;
        }
        Ok(())
    }
    pub(super) fn verify(&self, who: &Drawable) -> Result<bool, CallbackFailure> {
        if !self.show.get() {
            return Ok(false);
        }
        self.icon()?.is_same_instance(who)
    }
    pub(super) unsafe fn set_alpha(&self, alpha: i32) -> Result<(), CallbackFailure> {
        let paint = self
            .paint
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        paint.paint().set_alpha(alpha)?;
        unsafe { self.icon()?.set_alpha(alpha) }
    }
    pub(super) unsafe fn draw(
        &self,
        view: &View,
        insets: [i32; 4],
        canvas: &native_canvas_sdk::Canvas,
    ) -> Result<(), CallbackFailure> {
        let layout = self.layout.borrow().clone();
        if !self.show.get() || layout.is_none() {
            return Ok(());
        }
        let geometry = view.geometry()?;
        let scroll = view.scroll()?;
        let left = insets[0].wrapping_add(geometry[2]);
        let top = insets[1].wrapping_add(geometry[3]);
        let right = insets[2].wrapping_add(geometry[4]);
        let bottom = insets[3].wrapping_add(geometry[5]);
        canvas.save()?;
        canvas.translate(
            scroll[0].wrapping_add(left.wrapping_sub(right) / 2) as f32,
            (top.wrapping_sub(bottom) / 2) as f32,
        )?;
        let icon = self.icon()?;
        icon.draw(canvas)?;
        let padding = self.padding.get();
        let bottom = icon.bounds()?[3].wrapping_add(padding);
        canvas.translate(padding as f32, bottom as f32)?;
        unsafe { layout.unwrap().draw(canvas) }?;
        canvas.restore()
    }
}

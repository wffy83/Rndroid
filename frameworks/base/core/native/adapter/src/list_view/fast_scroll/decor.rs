// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/FastScroller.java
//   Copyright (C) 2008 The Android Open Source Project

//! FastScroller's original five overlay children and style-driven geometry.
use super::{
    animations::{Animations, Change},
    r, ListView, Phase, Result,
};
use crate::{
    native_image_view::ImageView,
    native_spannable::{TextRef, TruncateAt},
    native_system_resources,
    native_text_view::TextView,
    native_view::{
        with_drawable, ConstructorResources, DrawableReference, ImageViewSuperclass,
        OverlayViewGroup, TextViewSuperclass, View, ViewObject,
    },
};
use native_color_state_list_client::ColorStateList;
use std::sync::{Arc, Mutex, PoisonError};

const SCROLLBARS_INSIDE_OVERLAY: i32 = 0;
const SCROLLBARS_INSIDE_INSET: i32 = 0x0100_0000;
const SCROLLBAR_LEFT: i32 = 1;
pub(super) const SCROLLBAR_DEFAULT: i32 = 0;
const AT_MOST: i32 = i32::MIN;
const SCALE_TYPE_FIT_XY: i32 = 1;

#[derive(Clone, Default)]
struct Style {
    thumb: Option<DrawableReference>,
    track: Option<DrawableReference>,
    thumb_min: [i32; 2],
    preview_min: [i32; 2],
    preview_background: [u32; 2],
    preview_position: i32,
    thumb_position: i32,
    preview_padding: i32,
    text_appearance: u32,
    text_color: Option<ColorStateList>,
    text_size: i32,
    width: i32,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Geometry {
    pub right_side: bool,
    pub thumb: [i32; 4],
    pub offset: f32,
    pub range: f32,
    container: [i32; 4],
    preview_position: i32,
    pub track_exists: bool,
}

pub(super) struct Decor {
    /// Children / retained together with the actual overlay / rendering and hit tests / scroller retirement.
    thumb: Arc<ImageView>,
    track: Arc<ImageView>,
    background: Arc<View>,
    labels: [Arc<TextView>; 2],
    style: Mutex<Style>,
    geometry: Mutex<Geometry>,
    animations: Animations,
    pub minimum_touch_target: i32,
}

impl Decor {
    pub(super) unsafe fn new(list: &ListView, resource: u32) -> Result<Self> {
        let host = list.base.view();
        let context = host
            .context()
            .cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let ids = &ConstructorResources::framework();
        let image_name = crate::native_view::declaration_name!("android.widget.ImageView");
        let track = unsafe { ImageView::new_context(context.clone(), ids, image_name, None)? };
        let thumb = unsafe { ImageView::new_context(context.clone(), ids, image_name, None)? };
        let background = unsafe {
            View::new_context(
                Some(context.clone()),
                crate::native_view::declaration_name!("android.view.View"),
                ids,
            )?
        };
        let (primary, _) = unsafe { TextView::new_context(context.clone(), ids)? };
        let (secondary, _) = unsafe { TextView::new_context(context.clone(), ids)? };
        let labels = [primary, secondary];
        let direction = host.layout_direction()?;
        for label in &labels {
            let view = label.inherited_view();
            unsafe {
                view.reference()?
                    .with_read(|read| label.set_single_line(true, read))?;
                label.set_ellipsize(Some(TruncateAt::Middle))?;
                label.set_gravity(0x11)?;
                view.set_layout_direction(direction)?;
                view.set_alpha(0.0)?;
            }
        }
        unsafe {
            track.set_image_scale_type_super(SCALE_TYPE_FIT_XY)?;
            thumb.set_image_scale_type_super(SCALE_TYPE_FIT_XY)?;
            background.set_alpha(0.0)?;
        }
        let resources = unsafe { context.view_resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let minimum_touch_target = resources
            .dimension(r::FAST_SCROLL_MINIMUM_TOUCH_TARGET)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let result = Self {
            track,
            thumb,
            background,
            labels,
            style: Mutex::new(Style::default()),
            geometry: Mutex::new(Geometry::default()),
            animations: Animations::default(),
            minimum_touch_target,
        };
        unsafe { result.set_style(list, resource)? };
        Ok(result)
    }

    fn views(&self) -> [Arc<View>; 5] {
        [
            self.track.inherited_view(),
            self.thumb.inherited_view(),
            self.background.clone(),
            self.labels[0].inherited_view(),
            self.labels[1].inherited_view(),
        ]
    }

    pub(super) unsafe fn attach(&self, overlay: &OverlayViewGroup) -> Result<()> {
        let views = self.views();
        for (index, view) in views.iter().enumerate() {
            let addition = view
                .reference()
                .and_then(|view| unsafe { overlay.add_view(Some(&view)) });
            if let Err(failure) = addition {
                // ViewGroup adds the child before resetting inherited properties.
                // Roll back the attempted child as well as the completed prefix.
                for view in views[..=index].iter().rev() {
                    let _ = view
                        .reference()
                        .and_then(|view| unsafe { overlay.remove_view(Some(&view)) });
                }
                return Err(failure);
            }
        }
        Ok(())
    }

    pub(super) unsafe fn remove(&self, overlay: &OverlayViewGroup) {
        for view in self.views().into_iter().rev() {
            let _ = view.reference().and_then(|view| unsafe { overlay.remove_view(Some(&view)) });
        }
    }

    pub(super) unsafe fn set_style(&self, list: &ListView, resource: u32) -> Result<()> {
        let context = list
            .base
            .view()
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let theme = unsafe { context.view_theme()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attr = theme.obtain_styled_attributes_null_classified(
            &r::FASTSCROLL,
            r::FAST_SCROLL_STYLE,
            resource,
        )?;
        let dim = |index| attr.get_dimension_pixel_size(index, 0);
        let image = |index| {
            native_system_resources::styled_drawable(&attr, index)
                .map(|drawable| drawable.map(|drawable| Arc::new(Mutex::new(drawable))))
        };
        let mut style = Style {
            thumb: image(r::FASTSCROLL_THUMBDRAWABLE)?,
            track: image(r::FASTSCROLL_TRACKDRAWABLE)?,
            thumb_min: [
                dim(r::FASTSCROLL_THUMBMINWIDTH)?,
                dim(r::FASTSCROLL_THUMBMINHEIGHT)?,
            ],
            preview_min: [dim(r::FASTSCROLL_MINWIDTH)?, dim(r::FASTSCROLL_MINHEIGHT)?],
            preview_background: [
                attr.get_resource_id_classified(r::FASTSCROLL_BACKGROUNDLEFT, 0)? as u32,
                attr.get_resource_id_classified(r::FASTSCROLL_BACKGROUNDRIGHT, 0)? as u32,
            ],
            preview_position: attr.get_int(r::FASTSCROLL_POSITION, 0)?,
            thumb_position: attr.get_int(r::FASTSCROLL_THUMBPOSITION, 0)?,
            preview_padding: dim(r::FASTSCROLL_PADDING)?,
            text_appearance: attr.get_resource_id_classified(r::FASTSCROLL_TEXTAPPEARANCE, 0)?
                as u32,
            text_color: attr.get_color_state_list(r::FASTSCROLL_TEXTCOLOR)?,
            text_size: dim(r::FASTSCROLL_TEXTSIZE)?,
            width: 0,
        };
        attr.recycle_classified()?;
        style.width = style.thumb_min[0].max(0);
        for image in [&style.track, &style.thumb].into_iter().flatten() {
            let width = unsafe { with_drawable(image, |image| image.intrinsic_width())? };
            style.width = style.width.max(width);
        }
        let thumb = self.thumb.inherited_view();
        unsafe {
            self.track.set_image_drawable_super(style.track.clone())?;
            self.thumb.set_image_drawable_super(style.thumb.clone())?;
            thumb.set_minimum_width(style.thumb_min[0])?;
            thumb.set_minimum_height(style.thumb_min[1])?;
        }
        for label in &self.labels {
            let view = label.inherited_view();
            unsafe {
                view.reference()?.with_read(|read| {
                    if style.text_appearance != 0 {
                        label.set_text_appearance(style.text_appearance as i32, read)?;
                    }
                    if let Some(color) = &style.text_color {
                        label.set_text_color_list(Some(color.clone()), read)?;
                    }
                    Ok(())
                })?;
                if style.text_size > 0 {
                    label.set_raw_text_size(style.text_size as f32, true)?;
                }
                label.set_include_font_padding(false)?;
                view.set_padding([style.preview_padding; 4])?;
            }
        }
        *self.style.lock().unwrap_or_else(PoisonError::into_inner) = style;
        Ok(())
    }

    pub(super) fn width(&self) -> i32 {
        self.style
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .width
    }

    pub(super) fn geometry(&self) -> Geometry {
        *self.geometry.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) unsafe fn layout(&self, list: &ListView) -> Result<()> {
        let host = list.base.view();
        let (scrollbar_style, position) = host.scrollbar_style_and_position();
        let right_side = if position == SCROLLBAR_DEFAULT {
            host.layout_direction()? != 1
        } else {
            position != SCROLLBAR_LEFT
        };
        let style = self
            .style
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let mut container = [0, 0, host.width(), host.height()];
        if matches!(
            scrollbar_style,
            SCROLLBARS_INSIDE_OVERLAY | SCROLLBARS_INSIDE_INSET
        ) {
            let [left, top, right, bottom] = unsafe { host.resolved_padding()? };
            container = [
                left,
                top,
                container[2].wrapping_sub(right),
                container[3].wrapping_sub(bottom),
            ];
            if scrollbar_style == SCROLLBARS_INSIDE_INSET {
                if right_side {
                    container[2] = container[2].wrapping_add(style.width);
                } else {
                    container[0] = container[0].wrapping_sub(style.width);
                }
            }
        }
        let view = self.thumb.inherited_view();
        let max_width = extent(container[0], container[2]);
        let max_height = extent(container[1], container[3]);
        unsafe { measure(&view, max_width, max_height)? };
        let (width, height) = (view.measured_width().min(max_width), view.measured_height());
        let left = if right_side {
            container[2].wrapping_sub(width)
        } else {
            container[0]
        };
        let thumb = [left, 0, left.wrapping_add(width), height];
        unsafe { layout(&view, thumb)? };
        let track = self.track.inherited_view();
        unsafe { measure(&track, max_width, max_height)? };
        let track_width = track.measured_width();
        let track_left = left.wrapping_add(width.wrapping_sub(track_width) / 2);
        let inset = if style.thumb_position == 1 {
            0
        } else {
            height / 2
        };
        let top = container[1].wrapping_add(inset);
        let bottom = container[3].wrapping_sub(inset);
        unsafe {
            layout(
                &track,
                [
                    track_left,
                    top,
                    track_left.wrapping_add(track_width),
                    bottom,
                ],
            )?
        };
        let inset = if style.thumb_position == 1 {
            height as f32 / 2.0
        } else {
            0.0
        };
        *self.geometry.lock().unwrap_or_else(PoisonError::into_inner) = Geometry {
            right_side,
            thumb,
            offset: top as f32 + inset,
            range: (bottom as f32 - inset) - (top as f32 + inset),
            container,
            preview_position: style.preview_position,
            track_exists: style.track.is_some(),
        };
        unsafe {
            self.background
                .set_background_resource(style.preview_background[usize::from(right_side)])?
        };
        let [left, top, right, bottom] = unsafe { self.background.resolved_padding()? };
        for label in &self.labels {
            let view = label.inherited_view();
            unsafe {
                view.set_minimum_width(extent(left.wrapping_add(right), style.preview_min[0]))?;
                view.set_minimum_height(extent(top.wrapping_add(bottom), style.preview_min[1]))?;
            }
        }
        let primary = self.animations.primary();
        let bounds = unsafe { self.layout_preview_label(primary)? };
        unsafe {
            self.layout_preview_label(1 - primary)?;
            self.layout_preview_background(bounds)
        }
    }

    unsafe fn layout_preview_label(&self, index: usize) -> Result<[i32; 4]> {
        let geom = self.geometry();
        let [left, top, right, bottom] = geom.container;
        let [pl, pt, pr, pb] = unsafe { self.background.resolved_padding()? };
        let width = extent(left, right);
        let height = extent(top, bottom);
        let available = match (geom.preview_position, geom.right_side) {
            (0, _) => width,
            (_, true) => geom.thumb[0],
            (_, false) => width.wrapping_sub(geom.thumb[2]),
        };
        let max_width = extent(pl.wrapping_add(pr), available);
        let view = self.labels[index].inherited_view();
        unsafe { measure(&view, max_width, height)? };
        let w = view.measured_width().min(max_width);
        let x = match (geom.preview_position, geom.right_side) {
            (0, _) => left.wrapping_add(width.wrapping_sub(w) / 2),
            (_, true) => geom.thumb[0].wrapping_sub(pr).wrapping_sub(w),
            (_, false) => geom.thumb[2].wrapping_add(pl),
        };
        let y = if geom.preview_position == 0 {
            top.wrapping_add(height / 10).wrapping_add(pt)
        } else {
            pt
        };
        let bounds = [
            x,
            y,
            x.wrapping_add(w),
            y.wrapping_add(view.measured_height()),
        ];
        unsafe {
            layout(&view, bounds)?;
            view.set_pivot_x(if geom.right_side { w as f32 } else { 0.0 })?;
        }
        Ok([
            bounds[0].wrapping_sub(pl),
            bounds[1].wrapping_sub(pt),
            bounds[2].wrapping_add(pr),
            bounds[3].wrapping_add(pb),
        ])
    }

    unsafe fn layout_preview_background(&self, bounds: [i32; 4]) -> Result<()> {
        unsafe {
            layout(&self.background, bounds)?;
            self.background.set_pivot_x(if self.geometry().right_side {
                bounds[2].wrapping_sub(bounds[0]) as f32
            } else {
                0.0
            })
        }
    }

    pub(super) unsafe fn set_preview(&self, list: &ListView, label: Option<TextRef>) -> Result<()> {
        let primary = self.animations.primary();
        let index = 1 - primary;
        let text = &self.labels[index];
        let target = text.inherited_view();
        let showing = self.labels[primary].inherited_view();
        let source = target.reference()?;
        unsafe {
            source.with_read(|read| {
                text.set_text_sequence_super(label.as_ref().map(TextRef::rooted), read)
            })?
        }
        let bounds = unsafe { self.layout_preview_label(index)? };
        self.animations.cancel_preview()?;
        let fade = vec![Change::alpha(&target, 1.0), Change::alpha(&showing, 0.0)];
        let mut resize = vec![Change::bounds(&self.background, bounds)];
        let [left, _, right, _] = unsafe { self.background.resolved_padding()? };
        let available = self
            .background
            .width()
            .wrapping_sub(left)
            .wrapping_sub(right);
        let target_width = target.width();
        let showing_width = showing.width();
        let needs_scale = target_width > available && target_width != 0;
        let scale = if needs_scale {
            available as f32 / target_width as f32
        } else {
            1.0
        };
        unsafe { target.set_scale_x(scale)? };
        if needs_scale {
            resize.push(unsafe { Change::scale_x(&target, 1.0)? });
        }
        if showing_width > target_width && showing_width != 0 {
            resize.push(unsafe {
                Change::scale_x(&showing, target_width as f32 / showing_width as f32)?
            });
        }
        self.animations
            .start_preview(&list.base.view().reference()?, fade, resize)
    }

    pub(super) unsafe fn set_progress(&self, fraction: f32) -> Result<()> {
        let geom = self.geometry();
        let middle = fraction * geom.range + geom.offset;
        let thumb = self.thumb.inherited_view();
        let half = self.background.height() as f32 / 2.0;
        let desired = match geom.preview_position {
            1 => middle,
            2 => middle - half,
            _ => 0.0,
        };
        let min = geom.container[1] as f32 + half;
        let max = geom.container[3] as f32 - half;
        let preview = if desired < min {
            min
        } else if desired > max {
            max
        } else {
            desired
        } - half;
        unsafe {
            thumb.set_translation_y(middle - thumb.height() as f32 / 2.0)?;
            self.background.set_translation_y(preview)?;
            for label in &self.labels {
                label.inherited_view().set_translation_y(preview)?;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn transition(
        &self,
        list: &ListView,
        phase: Phase,
        preview: bool,
        animate: bool,
    ) -> Result<()> {
        self.animations.cancel_decor()?;
        let visible = phase != Phase::Hidden;
        let dragging = phase == Phase::Dragging;
        let alpha = if visible { 1.0 } else { 0.0 };
        let [track, thumb, background, first, second] = self.views();
        let offset = if visible {
            0.0
        } else if self.geometry().right_side {
            thumb.width() as f32
        } else {
            -(thumb.width() as f32)
        };
        let mut properties = vec![
            Change::alpha(&track, alpha),
            Change::alpha(&thumb, alpha),
            unsafe { Change::translation_x(&track, offset)? },
            unsafe { Change::translation_x(&thumb, offset)? },
        ];
        let host = list.base.view().reference()?;
        let show_preview = dragging && preview;
        if !visible || show_preview {
            properties.push(Change::alpha(&background, alpha));
        }
        if !visible {
            properties.push(Change::alpha(&first, 0.0));
            properties.push(Change::alpha(&second, 0.0));
        }
        self.animations
            .start_decor(&host, if visible { 150 } else { 300 }, properties, animate)?;
        if visible && !show_preview {
            let hide_preview = vec![
                Change::alpha(&background, 0.0),
                Change::alpha(&first, 0.0),
                Change::alpha(&second, 0.0),
            ];
            self.animations
                .start_decor(&host, 300, hide_preview, animate)?;
        }
        Ok(())
    }

    pub(super) unsafe fn set_dragging(&self, dragging: bool) -> Result<()> {
        unsafe {
            self.thumb.set_pressed(dragging)?;
            self.track.set_pressed(dragging)
        }
    }

    pub(super) fn cancel_animations(&self) -> Result<()> {
        self.animations
            .cancel_decor()
            .and(self.animations.cancel_preview())
    }
}

fn extent(start: i32, end: i32) -> i32 {
    end.wrapping_sub(start).max(0)
}

unsafe fn measure(view: &Arc<View>, width: i32, height: i32) -> Result<()> {
    unsafe {
        view.reference()?
            .measure((width & 0x3fff_ffff) | AT_MOST, height & 0x3fff_ffff)
    }
}

unsafe fn layout(view: &Arc<View>, [left, top, right, bottom]: [i32; 4]) -> Result<()> {
    unsafe { view.reference()?.layout(left, top, right, bottom) }
}

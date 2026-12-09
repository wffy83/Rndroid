// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/View.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original View ScrollabilityCache and its same-Handler fade Runnable.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{construction, ConstructorResources, DrawableReference, View, ViewObject, ViewReadLoan, ViewReference};
use native_handler_runtime::{CallbackFailure, CallbackToken};
use crate::native_animation_utils;
use crate::native_render_node::canvas::DrawingCanvas;
use native_system_resources_client::{styleables as r, ThemedTypedArray};
use std::{ffi::c_void, ptr::NonNull, sync::{Arc, Mutex, Weak}};

const OFF: i32 = 0;
const ON: i32 = 1;
const FADING: i32 = 2;
const FADING_EDGE_HORIZONTAL: i32 = 0x1000;
const FADING_EDGE_VERTICAL: i32 = 0x2000;
pub(super) const FADING_EDGE_MASK: i32 = FADING_EDGE_HORIZONTAL | FADING_EDGE_VERTICAL;
const INDICATOR_TOP: i32 = 0x0100;
const INDICATOR_BOTTOM: i32 = 0x0200;
const INDICATOR_LEFT: i32 = 0x0400;
const INDICATOR_RIGHT: i32 = 0x0800;
const INDICATOR_START: i32 = 0x1000;
const INDICATOR_END: i32 = 0x2000;
pub(super) const SCROLL_INDICATOR_MASK: i32 = INDICATOR_TOP | INDICATOR_BOTTOM
    | INDICATOR_LEFT | INDICATOR_RIGHT | INDICATOR_START | INDICATOR_END;

// The original canScrollHorizontally/Vertically base bodies query the live
// subclass metrics in offset, range, extent order.
unsafe fn can_scroll(receiver: &dyn ViewObject, vertical: bool, backward: bool)
    -> Result<bool, CallbackFailure> {
    let (offset, range, extent) = if vertical {
        unsafe { (receiver.compute_vertical_scroll_offset()?, receiver.compute_vertical_scroll_range()?,
            receiver.compute_vertical_scroll_extent()?) }
    } else {
        unsafe { (receiver.compute_horizontal_scroll_offset()?, receiver.compute_horizontal_scroll_range()?,
            receiver.compute_horizontal_scroll_extent()?) }
    };
    let distance = range.wrapping_sub(extent);
    Ok(distance != 0 && if backward { offset > 0 } else { offset < distance.wrapping_sub(1) })
}

impl View {
    fn has_scroll_indicator(&self, mask: i32) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3 & mask != 0
    }

    pub(super) unsafe fn draw_scroll_indicators(&self, receiver: &dyn ViewObject, canvas: &DrawingCanvas<'_>)
        -> Result<(), CallbackFailure> {
        let drawable = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.private_flags3 & SCROLL_INDICATOR_MASK == 0 {
                return Ok(());
            }
            fields.scroll_indicator_drawable.clone()
        };
        let Some(drawable) = drawable else { return Ok(()); };
        if self.attach_info().is_none() {
            return Ok(());
        }
        let (height, width) = unsafe {
            construction::with_drawable(&drawable, |drawable| {
                Ok((drawable.intrinsic_height()?, drawable.intrinsic_width()?))
            })?
        };
        let (left, top, right, bottom) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let [left, top] = fields.scroll;
            (left, top, left.wrapping_add(fields.bounds[2].wrapping_sub(fields.bounds[0])),
                top.wrapping_add(fields.bounds[3].wrapping_sub(fields.bounds[1])))
        };
        let draw = |left, top, right, bottom| unsafe {
            construction::with_drawable(&drawable, |drawable| {
                drawable.set_bounds(crate::native_rect::Rect { left, top, right, bottom })?;
                drawable.draw(canvas)
            })
        };
        if self.has_scroll_indicator(INDICATOR_TOP) && unsafe { can_scroll(receiver, true, true)? } {
            draw(left, top, right, top.wrapping_add(height))?;
        }
        if self.has_scroll_indicator(INDICATOR_BOTTOM) && unsafe { can_scroll(receiver, true, false)? } {
            draw(left, bottom.wrapping_sub(height), right, bottom)?;
        }
        let (start, end) = if self.layout_direction()? == 1 { (INDICATOR_END, INDICATOR_START) }
            else { (INDICATOR_START, INDICATOR_END) };
        if self.has_scroll_indicator(INDICATOR_LEFT | start) && unsafe { can_scroll(receiver, false, true)? } {
            draw(left, top, left.wrapping_add(width), bottom)?;
        }
        if self.has_scroll_indicator(INDICATOR_RIGHT | end) && unsafe { can_scroll(receiver, false, false)? } {
            draw(right.wrapping_sub(width), top, right, bottom)?;
        }
        Ok(())
    }
}

fn fading_edge_flag(horizontal: bool) -> i32 {
    if horizontal { FADING_EDGE_HORIZONTAL } else { FADING_EDGE_VERTICAL }
}

pub(crate) unsafe fn default_vertical_fading_edge_strengths(receiver: &dyn ViewObject)
    -> Result<[f32; 2], CallbackFailure> {
    let top = if unsafe { receiver.compute_vertical_scroll_offset()? } > 0 { 1.0 } else { 0.0 };
    let offset = unsafe { receiver.compute_vertical_scroll_offset()? };
    let extent = unsafe { receiver.compute_vertical_scroll_extent()? };
    let range = unsafe { receiver.compute_vertical_scroll_range()? };
    let bottom = if offset.wrapping_add(extent) < range { 1.0 } else { 0.0 };
    Ok([top, bottom])
}

extern "C" {
    fn native_hwui_graphics_interpolator_new(values: i32, frames: i32) -> *mut c_void;
    fn native_hwui_graphics_interpolator_delete(value: *mut c_void);
    fn native_hwui_graphics_interpolator_set_key_frame(value: *mut c_void, index: i32,
        time: i32, values: *const f32) -> bool;
    fn native_hwui_graphics_interpolator_time_to_values(value: *const c_void,
        time: i32, values: *mut f32) -> i32;
}
struct AlphaInterpolator(NonNull<c_void>);
// This is only SkiaInterpolator's native data, originally also freed by a
// finalizer thread. All mutation/read is serialized by CacheState's mutex;
// there is no Rc, owner-local borrow, callback or Android authority in it.
unsafe impl Send for AlphaInterpolator {}
impl AlphaInterpolator {
    fn new() -> Self {
        Self(NonNull::new(unsafe { native_hwui_graphics_interpolator_new(1, 2) })
            .expect("original native Interpolator allocation"))
    }
    fn key_frame(&mut self, index: i32, time: i32, alpha: f32) {
        // The original JNI setter ignores Skia's bool result as well.
        unsafe { native_hwui_graphics_interpolator_set_key_frame(self.0.as_ptr(), index, time, &alpha); }
    }
    fn alpha(&mut self, value: &mut f32) -> i32 {
        // Interpolator.timeToValues(float[]) uses uptime, rather than the
        // potentially locked AnimationUtils clock used to set the keys.
        unsafe { native_hwui_graphics_interpolator_time_to_values(self.0.as_ptr(),
            native_handler_runtime::uptime_millis() as i32, value) }
    }
}
impl Drop for AlphaInterpolator {
    fn drop(&mut self) { unsafe { native_hwui_graphics_interpolator_delete(self.0.as_ptr()) } }
}

struct CacheState {
    scroll_bar: Option<DrawableReference>,
    fade: bool,
    state: i32,
    delay: i32,
    duration: i32,
    size: i32,
    fading_edge_length: i32,
    min_touch_target: i32,
    fade_start: i64,
    dragging_state:i32,
    interpolator: AlphaInterpolator,
    interpolator_value: Option<f32>,
    bounds: [i32; 4],
    paint: crate::native_graphics_paint::Paint,
    matrix: crate::native_graphics_matrix_client::Matrix,
    shader: Arc<crate::native_graphics_shader::Shader>,
    fade_color: u32,
}
impl CacheState {
    fn set_fade_color(&mut self, color: u32) -> Result<(), CallbackFailure> {
        if self.fade_color == color { return Ok(()); }
        self.shader = crate::native_graphics_shader::Shader::linear_colors(
            [0.0, 0.0, 0.0, 1.0], Some(&[color | 0xff00_0000, color & 0x00ff_ffff]), None, Some(0))?;
        unsafe { crate::native_graphics_paint::set_xfermode(self.paint.as_native_handle(), None) };
        self.fade_color = color;
        Ok(())
    }
}
pub(super) struct ScrollabilityCache { state: Mutex<CacheState>, token: CallbackToken, host: Weak<View> }
impl ScrollabilityCache {
    fn new(configuration: &crate::native_view_configuration::ViewConfiguration, host: &Arc<View>) -> Result<Arc<Self>, CallbackFailure> {
        let interpolator = AlphaInterpolator::new();
        let fading_edge_length = configuration.scaled_fading_edge_length();
        let size = configuration.scaled_scroll_bar_size();
        let min_touch_target = configuration.scaled_min_scrollbar_touch_target();
        let delay = crate::native_view_configuration::scroll_default_delay();
        let duration = crate::native_view_configuration::scroll_bar_fade_duration();
        let mut paint = crate::native_graphics_paint::Paint::new(0)?;
        let matrix = crate::native_graphics_matrix_client::Matrix::new();
        let shader = crate::native_graphics_shader::Shader::linear_colors([0.0, 0.0, 0.0, 1.0],
            Some(&[0xff00_0000, 0]), None, Some(0 /* CLAMP */))?;
        unsafe { crate::native_graphics_paint::set_shader(paint.as_native_handle(), Some(shader.clone())); }
        unsafe {
            let mode = Arc::new(crate::native_graphics_paint::Xfermode::from_mode(
                crate::native_graphics_paint::BlendMode::DstOut.value()));
            crate::native_graphics_paint::set_xfermode(paint.as_native_handle(), Some(mode));
        }
        Ok(Arc::new(Self { state: Mutex::new(CacheState { scroll_bar: None, fade: false,
            state: OFF, delay, duration, size, fading_edge_length,
            min_touch_target: min_touch_target, fade_start: 0,dragging_state:0, interpolator, interpolator_value: None,
            bounds: [0; 4],
            paint, matrix, shader, fade_color: 0 }), token: CallbackToken::new(), host: Arc::downgrade(host) }))
    }
    pub(super) fn scroll_bar(&self) -> Option<DrawableReference> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).scroll_bar.clone()
    }
    pub(super) fn is_on(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state != OFF
    }
}

// A queued origin owns the same complete View and cache. The resident View/cache
// stores no Full source or queued origin, so host's original backedge is an alias.
#[derive(Clone)]
struct FadeCallback { cache: Arc<ScrollabilityCache>, host: ViewReference }
impl crate::native_message::RustMessageCallback for FadeCallback {
    fn identity(&self) -> CallbackToken { self.cache.token }
    fn class_name_utf16(&self) -> Option<Vec<u16>> {
        Some("android.view.View$ScrollabilityCache".to_utf16_vec())
    }
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        let now = native_animation_utils::current_animation_time_millis();
        let start = self.cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fade_start;
        if now < start { return Ok(()); }
        {
            let mut state = self.cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.interpolator.key_frame(0, now as i32, 255.0);
            let end = (now as i32).wrapping_add(state.duration);
            state.interpolator.key_frame(1, end, 0.0);
            state.state = FADING;
        }
        self.host.view().invalidate_detached(true, true)
    }
}

impl View {
    pub(crate) unsafe fn set_scrollbar_geometry_super(&self, position: bool, value: i32)
        -> Result<(), CallbackFailure> {
        const STYLE_MASK: i32 = 0x0300_0000;
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if position {
                if fields.vertical_scrollbar_position == value { return Ok(()); }
                fields.vertical_scrollbar_position = value;
            } else {
                if fields.view_flags & STYLE_MASK == value { return Ok(()); }
                fields.view_flags = (fields.view_flags & !STYLE_MASK) | (value & STYLE_MASK);
            }
        }
        self.compute_opaque_flags()?;
        self.resolve_padding()
    }

    pub(super) unsafe fn draw_content_with_fading_edges(&self,
        receiver: &dyn ViewObject, canvas: &DrawingCanvas<'_>, read: &ViewReadLoan<'_>, edges: i32)
        -> Result<(), CallbackFailure> {
        let cache = self.scroll_cache().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let fade_length = cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .fading_edge_length;
        let vertical = edges & FADING_EDGE_VERTICAL != 0;
        let horizontal = edges & FADING_EDGE_HORIZONTAL != 0;
        let ([left, top, right, bottom], text_distances) = if let Some(text) = receiver.text_view_superclass() {
            text.horizontal_fading_edges(read)?
        } else {
            let [x, y] = self.scroll();
            let [left, top, right, bottom] = self.padding();
            ([x.wrapping_add(left), y.wrapping_add(top),
                x.wrapping_add(self.width()).wrapping_sub(right),
                y.wrapping_add(self.height()).wrapping_sub(bottom)], None)
        };
        let mut length = fade_length;
        if vertical { length = length.min(bottom.wrapping_sub(top) / 2); }
        if horizontal { length = length.min(right.wrapping_sub(left) / 2); }
        let [top_fade, bottom_fade] = if vertical {
            receiver.vertical_fading_edge_strengths()?.map(|strength| strength.clamp(0.0, 1.0) * fade_length as f32)
        } else { [0.0; 2] };
        let [left_fade, right_fade] = if horizontal {
            if let Some(distances) = text_distances {
                distances.map(|distance| distance.clamp(0.0, fade_length.max(0) as f32))
            } else {
                let left = receiver.compute_horizontal_scroll_offset()? > 0;
                let offset = receiver.compute_horizontal_scroll_offset()?;
                let extent = receiver.compute_horizontal_scroll_extent()?;
                let range = receiver.compute_horizontal_scroll_range()?;
                let right = offset.wrapping_add(extent) < range;
                [left, right].map(|draw| if draw { fade_length as f32 } else { 0.0 })
            }
        } else { [0.0; 2] };
        let clips = [
            [left, top, right, top.wrapping_add(length)],
            [left, bottom.wrapping_sub(length), right, bottom],
            [left, top, left.wrapping_add(length), bottom],
            [right.wrapping_sub(length), top, right, bottom],
        ];
        let fades = [top_fade, bottom_fade, left_fade, right_fade];
        let draw = fades.map(|fade| fade > 1.0);
        let solid_color = receiver.solid_color();
        let save_count = match canvas {
            DrawingCanvas::Raster(canvas) => canvas.save_count(),
            DrawingCanvas::Recording(canvas) => canvas.save_count(),
        };
        let mut layers = [None; 4];
        if solid_color == 0 {
            for (index, clip) in clips.into_iter().enumerate() {
                if draw[index] {
                    layers[index] = Some(match canvas {
                        DrawingCanvas::Raster(canvas) => canvas.save_unclipped_layer(clip),
                        DrawingCanvas::Recording(canvas) => canvas.save_unclipped_layer(clip),
                    });
                }
            }
        } else {
            cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_fade_color(solid_color)?;
        }
        let content = receiver.on_draw_in_read(canvas, read)
            .and_then(|()| receiver.dispatch_draw_in_read(canvas, read));
        let restore = (|| {
            // The same scroll cache Paint, Matrix and Shader handle only native
            // Canvas calls here. There is no View/Drawable reentry under this guard.
            let mut state = cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for (index, (fade, saved)) in fades.into_iter().zip(layers).enumerate().rev() {
                if !draw[index] { continue; }
                let (xx, xy, x, yx, yy, y) = match index {
                    0 => (1.0, 0.0, left, 0.0, fade, top),
                    1 => (-1.0, 0.0, left, 0.0, -fade, bottom),
                    2 => (0.0, fade, left, -1.0, 0.0, top),
                    _ => (0.0, -fade, right, 1.0, 0.0, top),
                };
                state.matrix.set_values(&[xx, xy, x as f32, yx, yy, y as f32, 0.0, 0.0, 1.0]);
                state.shader.set_local_matrix(Some(&state.matrix));
                let shader = state.shader.clone();
                crate::native_graphics_paint::set_shader(state.paint.as_native_handle(), Some(shader));
                if let Some(saved) = saved {
                    match canvas {
                        DrawingCanvas::Raster(canvas) => canvas.restore_unclipped_layer(saved, Some(&mut state.paint))?,
                        DrawingCanvas::Recording(canvas) => canvas.restore_unclipped_layer(saved, Some(&mut state.paint))?,
                    }
                } else {
                    let [left, top, right, bottom] = clips[index].map(|coordinate| coordinate as f32);
                    canvas.draw_rect_with_owner_paint(left, top, right, bottom, state.paint.as_native_handle())?;
                }
            }
            Ok(())
        })();
        let final_restore = canvas.restore_to_count(save_count);
        content.and(restore).and(final_restore)
    }

    /// Original horizontal fading-edge flag and shared scroll-cache initialization.
    /// Call on the View's owner.
    pub unsafe fn set_horizontal_fading_edge_enabled(&self, enabled: bool)
        -> Result<(), CallbackFailure> {
        self.set_fading_edge_enabled(true, enabled)
    }

    pub(crate) fn fading_edge_enabled(&self, horizontal: bool) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .view_flags & fading_edge_flag(horizontal) != 0
    }

    pub(crate) unsafe fn set_fading_edge_enabled(&self, horizontal: bool, enabled: bool)
        -> Result<(), CallbackFailure> {
        if self.fading_edge_enabled(horizontal) == enabled {
            return Ok(());
        }
        if enabled {
            self.init_scroll_cache()?;
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .view_flags ^= fading_edge_flag(horizontal);
        Ok(())
    }

    pub(crate) unsafe fn set_fading_edge_length(&self, length: i32) -> Result<(), CallbackFailure> {
        self.init_scroll_cache()?.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .fading_edge_length = length;
        Ok(())
    }

    pub(super) unsafe fn initialize_fading_edge(&self, attributes: &ThemedTypedArray)
        -> Result<(), CallbackFailure> {
        let cache = self.init_scroll_cache()?;
        let default = cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fading_edge_length;
        let length = attributes.get_dimension_pixel_size(r::VIEW_FADINGEDGELENGTH, default)?;
        cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fading_edge_length = length;
        Ok(())
    }

    fn scroll_cache(&self) -> Option<Arc<ScrollabilityCache>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).scroll_cache.clone()
    }
    // Inherits initialize_scrollbars' same Context/owner and complete receiver
    // contract while ViewConfiguration invokes the original Context getters.
    unsafe fn init_scroll_cache(&self) -> Result<Arc<ScrollabilityCache>, CallbackFailure> {
        if let Some(cache) = self.scroll_cache() { return Ok(cache); }
        let context = self.context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = crate::native_view_configuration::ViewConfiguration::get(context.as_ref(),
            &ConstructorResources::framework().configuration)?;
        let cache = ScrollabilityCache::new(&configuration, &self.inherited_view())?;
        let old = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).scroll_cache, Some(cache.clone()));
        drop(old);
        Ok(cache)
    }
    unsafe fn initialize_scrollbar_drawable(&self, cache: &Arc<ScrollabilityCache>)
        -> Result<DrawableReference, CallbackFailure> {
        if let Some(drawable) = cache.scroll_bar() { return Ok(drawable); }
        let drawable = Arc::new(Mutex::new(crate::native_graphics_drawable::new_scrollbar_instance()?));
        cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).scroll_bar = Some(drawable.clone());
        let state = self.drawable_state()?;
        construction::with_drawable(&drawable, |bar| bar.set_state(state))?;
        let callback: Arc<dyn crate::native_graphics_drawable::BackgroundDrawableCallback> = self.inherited_view();
        construction::with_drawable(&drawable, |bar| { bar.set_callback(Some(callback)); Ok(()) })?;
        Ok(drawable)
    }
    pub(super) unsafe fn initialize_scrollbars(&self, attributes: &ThemedTypedArray)
        -> Result<(), CallbackFailure> {
        let cache = self.init_scroll_cache()?;
        let bar = self.initialize_scrollbar_drawable(&cache)?;
        let fade = attributes.get_boolean_classified(r::VIEW_FADESCROLLBARS, true)?;
        {
            let mut state = cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fade { state.state = ON; }
            state.fade = fade;
        }
        let duration = attributes.get_int(r::VIEW_SCROLLBARFADEDURATION, crate::native_view_configuration::scroll_bar_fade_duration())?;
        cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).duration = duration;
        let delay = attributes.get_int(r::VIEW_SCROLLBARDEFAULTDELAYBEFOREFADE, crate::native_view_configuration::scroll_default_delay())?;
        cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).delay = delay;
        let context = self.context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = crate::native_view_configuration::ViewConfiguration::get(context.as_ref(),
            &ConstructorResources::framework().configuration)?;
        let size = attributes.get_dimension_pixel_size(r::VIEW_SCROLLBARSIZE, configuration.scaled_scroll_bar_size())?;
        cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).size = size;
        let track = crate::native_system_resources::styled_drawable(&attributes, r::VIEW_SCROLLBARTRACKHORIZONTAL)?.map(|drawable| Arc::new(Mutex::new(drawable)));
        set_child(&bar, track.as_ref(), false, false)?;
        let thumb = crate::native_system_resources::styled_drawable(&attributes, r::VIEW_SCROLLBARTHUMBHORIZONTAL)?.map(|drawable| Arc::new(Mutex::new(drawable)));
        if let Some(thumb) = &thumb { set_child(&bar, Some(thumb), false, true)?; }
        if attributes.get_boolean_classified(r::VIEW_SCROLLBARALWAYSDRAWHORIZONTALTRACK, false)? {
            construction::with_drawable(&bar, |bar| bar.scrollbar_set_always_draw_track(false, true))?;
        }
        let track = crate::native_system_resources::styled_drawable(&attributes, r::VIEW_SCROLLBARTRACKVERTICAL)?.map(|drawable| Arc::new(Mutex::new(drawable)));
        set_child(&bar, track.as_ref(), true, false)?;
        let thumb = crate::native_system_resources::styled_drawable(&attributes, r::VIEW_SCROLLBARTHUMBVERTICAL)?.map(|drawable| Arc::new(Mutex::new(drawable)));
        if let Some(thumb) = &thumb { set_child(&bar, Some(thumb), true, true)?; }
        if attributes.get_boolean_classified(r::VIEW_SCROLLBARALWAYSDRAWVERTICALTRACK, false)? {
            construction::with_drawable(&bar, |bar| bar.scrollbar_set_always_draw_track(true, true))?;
        }
        // AOSP applies direction only to the final (vertical) track/thumb locals.
        let rtl = self.layout_direction()? == 1;
        if let Some(track) = &track { construction::with_drawable(track, |drawable| drawable.set_layout_direction(rtl))?; }
        if let Some(thumb) = &thumb { construction::with_drawable(thumb, |drawable| drawable.set_layout_direction(rtl))?; }
        self.resolve_padding()
    }
    pub(crate) unsafe fn scrollbar_size(&self, vertical: bool) -> Result<i32, CallbackFailure> {
        let extra = if vertical {
            let allocation = self.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().and_then(std::sync::Weak::upgrade);
            allocation.as_deref().and_then(ViewObject::list_view_superclass)
                .map_or(0, |list| list.fast_scroller_width())
        } else { 0 };
        let Some(cache) = self.scroll_cache() else { return Ok(extra); };
        let Some(bar) = cache.scroll_bar() else { return Ok(extra); };
        let size = construction::with_drawable(&bar, |bar| bar.scrollbar_size(vertical))?;
        let size = if size > 0 { size } else {
            cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).size
        };
        Ok(size.max(extra))
    }
    /// Original public length of the enabled vertical fading edge.
    pub(crate) fn vertical_fading_edge_length(&self) -> i32 {
        self.fading_edge_length(false)
    }

    pub(crate) fn fading_edge_length(&self, horizontal: bool) -> i32 {
        if !self.fading_edge_enabled(horizontal) { return 0; }
        self.scroll_cache().map_or(0, |cache|
            cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fading_edge_length)
    }
    /// Original no-argument null-cache short circuit and default fade delay.
    /// # Safety
    /// Same serialized View/Handler owner and complete receiver/code through callbacks.
    pub unsafe fn awaken_scroll_bars(&self) -> Result<bool, CallbackFailure> {
        let Some(cache) = self.scroll_cache() else { return Ok(false); };
        let delay = cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).delay;
        self.awaken_scroll_bars_with_delay(&cache, delay, true)
    }
    /// Original explicit start-delay overload, sharing the same cache/Handler.
    /// # Safety
    /// Same original View/hierarchy owner through drawable and scheduling callbacks.
    pub unsafe fn awaken_scroll_bars_after(&self,delay:i32)->Result<bool,CallbackFailure>{
        let Some(cache)=self.scroll_cache()else{return Ok(false);};
        self.awaken_scroll_bars_with_delay(&cache,delay,true)
    }
    pub(super) unsafe fn initial_awaken_scroll_bars(&self) -> Result<(), CallbackFailure> {
        if let Some(cache) = self.scroll_cache() {
            let delay = cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).delay.wrapping_mul(4);
            self.awaken_scroll_bars_with_delay(&cache, delay, true)?;
        }
        Ok(())
    }
    unsafe fn awaken_scroll_bars_with_delay(&self, cache: &Arc<ScrollabilityCache>,
        mut delay: i32, invalidate: bool) -> Result<bool, CallbackFailure> {
        if !cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fade { return Ok(false); }
        self.initialize_scrollbar_drawable(cache)?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 0x300 == 0 { return Ok(false); }
        if invalidate { self.post_invalidate_on_animation()?; }
        if cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state == OFF { delay = delay.max(750); }
        let start = native_animation_utils::current_animation_time_millis().wrapping_add(i64::from(delay));
        {
            let mut state = cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.fade_start = start; state.state = ON;
        }
        if let Some(info) = self.attach_info() {
            let root = info.view_root.rooted().ok_or_else(|| construction::unpaired("scrollbar lost its selected Handler Root"))?.into_owned()?;
            root.handler()?.remove_callbacks(cache.token, None);
            let current = self.attach_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let root = current.view_root.rooted().ok_or_else(|| construction::unpaired("scrollbar lost its selected Handler Root"))?.into_owned()?;
            let handler = root.handler()?;
            let host = cache.host.upgrade().ok_or_else(|| construction::unpaired("scrollbar lost its original host"))?.reference()?;
            let callback = Arc::new(FadeCallback { cache: cache.clone(), host });
            let source = native_application_abi::SourceLease::Rust(callback.clone());
            let target = crate::native_handler_runtime_owner::handler_with_source_lease(handler.into_owned_native_handle(), source);
            let message = crate::native_message::obtain_with_callback(Some(callback.clone()));
            crate::native_message::send_to_handler_at_time(message.as_raw(), target, start as u64)
                .map_err(|error| CallbackFailure::from_owned_handle(error))?;
        }
        Ok(true)
    }
    #[inline(always)]
    pub(super) unsafe fn draw_scroll_bars<T: ViewObject + ?Sized>(&self, receiver: &T,
        canvas: &DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        self.draw_scroll_bars_shared(receiver.as_view_object(), canvas)
    }
    #[inline(never)]
    unsafe fn draw_scroll_bars_shared(&self, receiver: &dyn ViewObject,
        canvas: &DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        let Some(cache) = self.scroll_cache() else { return Ok(()); };
        let initial = cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state;
        if initial == OFF { return Ok(()); }
        let invalidate = initial == FADING;
        if invalidate {
            let alpha = {
                let mut state = cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let mut value = state.interpolator_value.unwrap_or(0.0);
                let result = state.interpolator.alpha(&mut value);
                state.interpolator_value = Some(value);
                if result == 2 { state.state = OFF; None }
                else { Some(crate::native_java_math_sdk::round_float(value)) }
            };
            if let Some(alpha) = alpha {
                let bar = cache.scroll_bar().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                construction::with_drawable(&bar, |bar| bar.mutate()?.set_alpha(alpha))?;
            }
        } else {
            let bar = cache.scroll_bar().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            construction::with_drawable(&bar, |bar| bar.mutate()?.set_alpha(255))?;
        }
        let horizontal = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 0x100 != 0;
        let vertical = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 0x200 != 0
            && !receiver.is_vertical_scrollbar_hidden()?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).round_scrollbar_renderer.is_some() {
            return Err(construction::unpaired("View original round scrollbar renderer"));
        }
        if horizontal || vertical {
            let bar = cache.scroll_bar().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if horizontal {
                let range = receiver.compute_horizontal_scroll_range()?;
                let offset = receiver.compute_horizontal_scroll_offset()?;
                let extent = receiver.compute_horizontal_scroll_extent()?;
                construction::with_drawable(&bar, |bar| bar.scrollbar_set_parameters(range, offset, extent, false))?;
                let bounds = self.horizontal_scrollbar_bounds(receiver)?;
                cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bounds = bounds;
                construction::with_drawable(&bar, |bar| {
                    bar.set_bounds(crate::native_rect::Rect { left: bounds[0], top: bounds[1], right: bounds[2], bottom: bounds[3] })?;
                    bar.draw(canvas)
                })?;
                if invalidate {
                    let current = cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bounds;
                    self.invalidate_rect(current)?;
                }
            }
            if vertical {
                let range = receiver.compute_vertical_scroll_range()?;
                let offset = receiver.compute_vertical_scroll_offset()?;
                let extent = receiver.compute_vertical_scroll_extent()?;
                construction::with_drawable(&bar, |bar| bar.scrollbar_set_parameters(range, offset, extent, true))?;
                let bounds = self.vertical_scrollbar_bounds()?;
                cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bounds = bounds;
                construction::with_drawable(&bar, |bar| {
                    bar.set_bounds(crate::native_rect::Rect { left: bounds[0], top: bounds[1], right: bounds[2], bottom: bounds[3] })?;
                    bar.draw(canvas)
                })?;
                if invalidate {
                    let current = cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bounds;
                    self.invalidate_rect(current)?;
                }
            }
        }
        Ok::<_, CallbackFailure>(())
    }
    pub(super) unsafe fn pointer_over_scrollbar(&self, receiver: &dyn ViewObject, x: f32, y: f32)
        -> Result<bool, CallbackFailure> {
        let Some(cache) = self.scroll_cache() else { return Ok(false); };
        let (minimum, dragging) = {
            let state = cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.min_touch_target, state.dragging_state != 0)
        };
        if dragging { return Ok(true); }
        let (flags, [scroll_x, scroll_y]) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.view_flags, fields.scroll)
        };
        let [x, y] = [x + scroll_x as f32, y + scroll_y as f32];
        for vertical in [true, false] {
            let (range, extent) = if vertical {
                if flags & 0x200 == 0 || receiver.is_vertical_scrollbar_hidden()? { continue; }
                unsafe { (receiver.compute_vertical_scroll_range()?, receiver.compute_vertical_scroll_extent()?) }
            } else {
                if flags & 0x100 == 0 { continue; }
                unsafe { (receiver.compute_horizontal_scroll_range()?, receiver.compute_horizontal_scroll_extent()?) }
            };
            if range <= extent { continue; }
            let (axis, cross, axis_start, axis_end, mut cross_start, mut cross_end, offset) = if vertical {
                let [left, top, right, bottom] = unsafe { self.vertical_scrollbar_bounds()? };
                (y, x, top, bottom, left, right, unsafe { receiver.compute_vertical_scroll_offset()? })
            } else {
                let [left, top, right, bottom] = unsafe { self.horizontal_scrollbar_bounds(receiver)? };
                (x, y, left, right, top, bottom, unsafe { receiver.compute_horizontal_scroll_offset()? })
            };
            let thickness = cross_end.wrapping_sub(cross_start);
            if thickness < minimum {
                let adjust = minimum.wrapping_sub(thickness) / 2;
                if vertical && self.resolved_vertical_scrollbar_position()? == 1 {
                    cross_start = cross_start.wrapping_sub(adjust).max(scroll_x);
                    cross_end = cross_start.wrapping_add(minimum);
                } else {
                    let limit = if vertical { scroll_x.wrapping_add(self.width()) }
                        else { scroll_y.wrapping_add(self.height()) };
                    cross_end = cross_end.wrapping_add(adjust).min(limit);
                    cross_start = cross_end.wrapping_sub(minimum);
                }
            }
            let (length, offset) = crate::native_graphics_drawable::scrollbar_thumb_geometry(
                axis_end.wrapping_sub(axis_start), thickness, extent, range, offset);
            let thumb = axis_start.wrapping_add(offset);
            let adjust = minimum.wrapping_sub(length).max(0) / 2;
            if cross >= cross_start as f32 && cross <= cross_end as f32
                && axis >= thumb.wrapping_sub(adjust) as f32
                && axis <= thumb.wrapping_add(length).wrapping_add(adjust) as f32 {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) unsafe fn is_on_scrollbar(
        &self, receiver: &dyn ViewObject, x: f32, y: f32,
    ) -> Result<bool, CallbackFailure> {
        let Some(cache) = self.scroll_cache() else { return Ok(false); };
        let minimum = cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).min_touch_target;
        let (flags, scroll, round) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.view_flags, fields.scroll, fields.round_scrollbar_renderer.is_some())
        };
        let x = (x + scroll[0] as f32) as i32;
        let y = (y + scroll[1] as f32) as i32;
        let right_edge = scroll[0].wrapping_add(self.width());
        let bottom_edge = scroll[1].wrapping_add(self.height());
        let contains = |[left, top, right, bottom]: [i32; 4]| {
            x >= left && x < right && y >= top && y < bottom
        };
        let can_scroll_vertically = unsafe { receiver.compute_vertical_scroll_range()? > receiver.compute_vertical_scroll_extent()? };
        if flags & 0x200 != 0 && !receiver.is_vertical_scrollbar_hidden()? && can_scroll_vertically {
            let bounds = if round {
                [scroll[0], scroll[1], right_edge, bottom_edge]
            } else {
                let [mut left, mut top, mut right, mut bottom] = unsafe { self.vertical_scrollbar_bounds()? };
                let width = right.wrapping_sub(left);
                let height = bottom.wrapping_sub(top);
                if width < minimum {
                    let adjustment = minimum.wrapping_sub(width) / 2;
                    if self.resolved_vertical_scrollbar_position()? == 2 {
                        right = right.wrapping_add(adjustment).min(right_edge);
                        left = right.wrapping_sub(minimum);
                    } else {
                        left = left.wrapping_add(adjustment).max(scroll[0]);
                        right = left.wrapping_add(minimum);
                    }
                }
                if height < minimum {
                    top = top.wrapping_sub(minimum.wrapping_sub(height) / 2);
                    bottom = top.wrapping_add(minimum);
                }
                [left, top, right, bottom]
            };
            if contains(bounds) {
                return Ok(true);
            }
        }
        let can_scroll_horizontally = unsafe { receiver.compute_horizontal_scroll_range()? > receiver.compute_horizontal_scroll_extent()? };
        if flags & 0x100 == 0 || !can_scroll_horizontally {
            return Ok(false);
        }
        let [mut left, mut top, mut right, mut bottom] = unsafe { self.horizontal_scrollbar_bounds(receiver)? };
        let width = right.wrapping_sub(left);
        let height = bottom.wrapping_sub(top);
        if height < minimum {
            bottom = bottom.wrapping_add(minimum.wrapping_sub(height) / 2).min(bottom_edge);
            top = bottom.wrapping_sub(minimum);
        }
        if width < minimum {
            left = left.wrapping_sub(minimum.wrapping_sub(width) / 2);
            right = left.wrapping_add(minimum);
        }
        Ok(contains([left, top, right, bottom]))
    }

    fn resolved_vertical_scrollbar_position(&self) -> Result<i32, CallbackFailure> {
        let position = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).vertical_scrollbar_position;
        if position == 0 {
            Ok(if self.layout_direction()? == 1 { 1 } else { 2 })
        } else {
            Ok(position)
        }
    }

    unsafe fn horizontal_scrollbar_bounds<T: ViewObject + ?Sized>(&self, receiver: &T)
        -> Result<[i32; 4], CallbackFailure> {
        let inside = if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 0x0200_0000 == 0 { -1 } else { 0 };
        let vertical = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 0x200 != 0
            && !receiver.is_vertical_scrollbar_hidden()?;
        let size = self.scrollbar_size(false)?;
        let gap = if vertical { self.scrollbar_size(true)? } else { 0 };
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let width = fields.bounds[2].wrapping_sub(fields.bounds[0]);
        let height = fields.bounds[3].wrapping_sub(fields.bounds[1]);
        let top = fields.scroll[1].wrapping_add(height).wrapping_sub(size)
            .wrapping_sub(fields.user_padding_bottom & inside);
        Ok([fields.scroll[0].wrapping_add(fields.padding[0] & inside), top,
            fields.scroll[0].wrapping_add(width).wrapping_sub(fields.user_padding_right & inside).wrapping_sub(gap),
            top.wrapping_add(size)])
    }
    unsafe fn vertical_scrollbar_bounds(&self) -> Result<[i32; 4], CallbackFailure> {
        let inside = if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 0x0200_0000 == 0 { -1 } else { 0 };
        let size = self.scrollbar_size(true)?;
        let position = self.resolved_vertical_scrollbar_position()?;
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let width = fields.bounds[2].wrapping_sub(fields.bounds[0]);
        let height = fields.bounds[3].wrapping_sub(fields.bounds[1]);
        let left = if position == 1 { fields.scroll[0].wrapping_add(fields.user_padding_left & inside) }
            else { fields.scroll[0].wrapping_add(width).wrapping_sub(size).wrapping_sub(fields.user_padding_right & inside) };
        Ok([left, fields.scroll[1].wrapping_add(fields.padding[1] & inside), left.wrapping_add(size),
            fields.scroll[1].wrapping_add(height).wrapping_sub(fields.user_padding_bottom & inside)])
    }
}

unsafe fn set_child(bar: &DrawableReference, child: Option<&DrawableReference>, vertical: bool, thumb: bool)
    -> Result<(), CallbackFailure> {
    let set = |child: Option<&crate::native_graphics_drawable::DrawableBorrow<'_>>| {
        construction::with_drawable(bar, |bar| if thumb { bar.scrollbar_set_thumb(vertical, child) }
            else { bar.scrollbar_set_track(vertical, child) })
    };
    match child { Some(child) => construction::with_drawable(child, |child| set(Some(child))), None => set(None) }
}

impl View {
    pub(super) fn handle_scroll_bar_dragging(&self, event:&crate::native_motion_event::MotionEvent)
        ->Result<bool,CallbackFailure> {
        use crate::native_input_event::InputEvent;
        let cache=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).scroll_cache.clone();
        let Some(cache)=cache else{return Ok(false);};
        // Original getX/getY validate before the source/button gate.
        let _point=event.point(0)?;
        let action=event.action();
        let state=cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dragging_state;
        if (state==0 && action!=0) || event.source()&0x2002!=0x2002 || event.button_state()&1==0 {
            cache.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dragging_state=0;
            return Ok(false);
        }
        Err(construction::unpaired("View mouse scrollbar drag geometry/virtual scroll"))
    }
}

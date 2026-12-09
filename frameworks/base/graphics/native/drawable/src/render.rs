// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::model::{
    AnimatorValue, DrawableConstantState, DrawableInstance, DrawableKind, GradientType, Rect,
    ShapeType, VectorAnimatorTrack, VectorNode, WrapperKind,
};
use super::DrawableError;
use std::ffi::{c_char, c_void, CString};
use std::ptr::NonNull;
use std::slice;

#[repr(C)]
struct NativeDrawableSurface {
    _private: [u8; 0],
}

#[repr(C)]
struct NativeDrawableImage {
    _private: [u8; 0],
}

#[derive(Clone, Copy)]
#[repr(C)]
struct NativeDrawableRect {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

#[derive(Clone, Copy)]
#[repr(C)]
struct NativeDrawablePaint {
    color: u32,
    alpha: u8,
    style: u8,
    stroke_cap: u8,
    stroke_join: u8,
    stroke_width: f32,
    stroke_miter: f32,
    dash_width: f32,
    dash_gap: f32,
    anti_alias: bool,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
struct NativeDrawableImageInfo {
    width: i32,
    height: i32,
    frame_count: i32,
    repetition_count: i32,
    nine_patch: bool,
}

type Surface = *mut NativeDrawableSurface;

extern "C" {
    fn native_drawable_surface_create(
        width: i32,
        height: i32,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> Surface;
    fn native_drawable_surface_destroy(surface: Surface);
    fn native_drawable_surface_save(surface: Surface) -> i32;
    fn native_drawable_surface_save_layer_alpha(surface: Surface, alpha: u8) -> i32;
    fn native_drawable_surface_save_layer_tint(
        surface: Surface,
        alpha: u8,
        has_tint: bool,
        tint: u32,
        tint_mode: i32,
    ) -> i32;
    fn native_drawable_surface_restore_to_count(surface: Surface, count: i32);
    fn native_drawable_surface_translate(surface: Surface, x: f32, y: f32);
    fn native_drawable_surface_scale(surface: Surface, x: f32, y: f32, px: f32, py: f32);
    fn native_drawable_surface_rotate(surface: Surface, degrees: f32, px: f32, py: f32);
    fn native_drawable_surface_clip_rect(surface: Surface, rect: NativeDrawableRect) -> bool;
    fn native_drawable_surface_clip_path(
        surface: Surface,
        path: *const c_char,
        fill_type: u8,
    ) -> bool;
    fn native_drawable_surface_draw_rect(
        surface: Surface,
        rect: NativeDrawableRect,
        paint: *const NativeDrawablePaint,
    );
    fn native_drawable_surface_draw_oval(
        surface: Surface,
        rect: NativeDrawableRect,
        paint: *const NativeDrawablePaint,
    );
    fn native_drawable_surface_draw_round_rect(
        surface: Surface,
        rect: NativeDrawableRect,
        radii: *const f32,
        paint: *const NativeDrawablePaint,
    );
    fn native_drawable_surface_draw_ring(
        surface: Surface,
        rect: NativeDrawableRect,
        inner_radius: f32,
        thickness: f32,
        paint: *const NativeDrawablePaint,
    );
    fn native_drawable_surface_apply_src_in_color(surface: Surface, color: u32);
    fn native_drawable_surface_draw_path(
        surface: Surface,
        path: *const c_char,
        trim_start: f32,
        trim_end: f32,
        trim_offset: f32,
        fill_type: u8,
        paint: *const NativeDrawablePaint,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> bool;
    fn native_drawable_surface_draw_morphed_path(
        surface: Surface,
        from_path: *const c_char,
        to_path: *const c_char,
        fraction: f32,
        trim_start: f32,
        trim_end: f32,
        trim_offset: f32,
        fill_type: u8,
        paint: *const NativeDrawablePaint,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> bool;
    fn native_drawable_surface_draw_linear_gradient(
        surface: Surface,
        rect: NativeDrawableRect,
        start_x: f32,
        start_y: f32,
        end_x: f32,
        end_y: f32,
        colors: *const u32,
        positions: *const f32,
        color_count: usize,
        shape: u8,
        radii: *const f32,
        inner_radius: f32,
        thickness: f32,
        paint: *const NativeDrawablePaint,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> bool;
    fn native_drawable_surface_draw_radial_gradient(
        surface: Surface,
        rect: NativeDrawableRect,
        center_x: f32,
        center_y: f32,
        radius: f32,
        colors: *const u32,
        positions: *const f32,
        color_count: usize,
        shape: u8,
        radii: *const f32,
        inner_radius: f32,
        thickness: f32,
        paint: *const NativeDrawablePaint,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> bool;
    fn native_drawable_surface_draw_sweep_gradient(
        surface: Surface,
        rect: NativeDrawableRect,
        center_x: f32,
        center_y: f32,
        colors: *const u32,
        positions: *const f32,
        color_count: usize,
        shape: u8,
        radii: *const f32,
        inner_radius: f32,
        thickness: f32,
        paint: *const NativeDrawablePaint,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> bool;
    fn native_drawable_image_decode(
        bytes: *const u8,
        size: usize,
        info: *mut NativeDrawableImageInfo,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> *mut NativeDrawableImage;
    fn native_drawable_image_destroy(image: *mut NativeDrawableImage);
    fn native_drawable_image_set_repetition_count(
        image: *mut NativeDrawableImage,
        count: i32,
    ) -> bool;
    fn native_drawable_image_advance(image: *mut NativeDrawableImage) -> i32;
    fn native_drawable_image_frame_duration(image: *const NativeDrawableImage, frame: i32) -> i32;
    fn native_drawable_surface_draw_image(
        surface: Surface,
        image: *const NativeDrawableImage,
        destination: NativeDrawableRect,
        alpha: u8,
        filter: bool,
        mirror_x: bool,
        tile_x: i32,
        tile_y: i32,
        tile_width: f32,
        tile_height: f32,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> bool;
    fn native_drawable_surface_draw_nine_patch(
        surface: Surface,
        image: *const NativeDrawableImage,
        destination: NativeDrawableRect,
        alpha: u8,
        filter: bool,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> bool;
    fn native_drawable_surface_copy_argb8888(
        surface: *const NativeDrawableSurface,
        output: *mut u8,
        output_size: usize,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> bool;
    fn native_drawable_surface_encode_png(
        surface: *const NativeDrawableSurface,
        output: *mut *const u8,
        output_size: *mut usize,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> bool;
    fn native_drawable_encoded_bytes_destroy(bytes: *const u8, size: usize);
}

/// Software rendering result in the exact requested dimensions.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RenderedDrawable {
    /// Pixel width.
    pub width: u32,
    /// Pixel height.
    pub height: u32,
    /// Premultiplied Android ARGB_8888 bytes in native little-endian pixel order.
    pub argb8888: Vec<u8>,
    /// Lossless PNG bytes produced with maximum zlib compression.
    pub png: Vec<u8>,
}

pub(crate) struct DecodedImageInfo {
    pub width: i32,
    pub height: i32,
    pub frame_count: i32,
    pub repetition_count: i32,
    pub nine_patch: bool,
    pub frame_durations: Vec<u32>,
}

struct OwnedSurface(NonNull<NativeDrawableSurface>);

impl Drop for OwnedSurface {
    fn drop(&mut self) {
        // SAFETY: This wrapper uniquely owns the bridge allocation.
        unsafe { native_drawable_surface_destroy(self.0.as_ptr()) }
    }
}

struct OwnedImage(NonNull<NativeDrawableImage>);

impl Drop for OwnedImage {
    fn drop(&mut self) {
        // SAFETY: This wrapper uniquely owns the bridge allocation.
        unsafe { native_drawable_image_destroy(self.0.as_ptr()) }
    }
}

pub(crate) fn inspect_image(bytes: &[u8]) -> Result<DecodedImageInfo, DrawableError> {
    let (_, info) = decode_image(bytes)?;
    Ok(info)
}

fn decode_image(bytes: &[u8]) -> Result<(OwnedImage, DecodedImageInfo), DrawableError> {
    let mut native_info = NativeDrawableImageInfo::default();
    let mut error = [0 as c_char; 512];
    // SAFETY: byte storage, output, and diagnostic buffer outlive the synchronous call.
    let image = unsafe {
        native_drawable_image_decode(
            bytes.as_ptr(),
            bytes.len(),
            &mut native_info,
            error.as_mut_ptr(),
            error.len(),
        )
    };
    let image = NonNull::new(image).ok_or_else(|| bridge_error(&error))?;
    let image = OwnedImage(image);
    let frame_durations = (0..native_info.frame_count)
        .map(|frame| {
            // SAFETY: image remains owned while immutable frame metadata is queried.
            unsafe { native_drawable_image_frame_duration(image.0.as_ptr(), frame) }.max(1) as u32
        })
        .collect();
    Ok((
        image,
        DecodedImageInfo {
            width: native_info.width,
            height: native_info.height,
            frame_count: native_info.frame_count,
            repetition_count: native_info.repetition_count,
            nine_patch: native_info.nine_patch,
            frame_durations,
        },
    ))
}

pub(crate) fn draw(
    instance: &DrawableInstance,
    encode_png: bool,
) -> Result<RenderedDrawable, DrawableError> {
    if instance.authority.as_ref().map_or(false, |authority| !authority.is_current()) {
        return Err(DrawableError::Stale(
            "drawable authority is stale before software draw".to_owned(),
        ));
    }
    let width = instance.bounds.width();
    let height = instance.bounds.height();
    if width <= 0 || height <= 0 {
        return Err(DrawableError::Invalid(
            "drawable has non-positive intrinsic/bounds dimensions".to_owned(),
        ));
    }
    let byte_count = usize::try_from(width)
        .ok()
        .and_then(|width| {
            usize::try_from(height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| DrawableError::Invalid("drawable output size overflows usize".to_owned()))?;
    let mut error = [0 as c_char; 512];
    // SAFETY: dimensions and diagnostic buffer are valid for the call.
    let surface =
        unsafe { native_drawable_surface_create(width, height, error.as_mut_ptr(), error.len()) };
    let surface = OwnedSurface(NonNull::new(surface).ok_or_else(|| bridge_error(&error))?);
    // Keep each persistent child's actual bounds. The output surface only changes the canvas
    // origin; rebuilding local rectangles would destroy the wrapper's retained bounds.
    unsafe {
        native_drawable_surface_translate(
            surface.0.as_ptr(),
            -(instance.bounds.left as f32),
            -(instance.bounds.top as f32),
        );
    }
    if instance.visible {
        draw_constant(
            surface.0.as_ptr(),
            &instance.constant,
            instance,
            instance.bounds,
        )?;
        if let Some(filter) = instance.explicit_color_filter {
            // SAFETY: surface remains owned for the whole render.
            unsafe { native_drawable_surface_apply_src_in_color(surface.0.as_ptr(), filter) };
        } else if let Some(tint) = &instance.tint {
            let color = tint.get_color_for_state(instance.state_values().as_deref(), tint.default_color())?;
            // SAFETY: surface remains owned for the whole render.
            unsafe { native_drawable_surface_apply_src_in_color(surface.0.as_ptr(), color) };
        }
    }
    if instance.authority.as_ref().map_or(false, |authority| !authority.is_current()) {
        return Err(DrawableError::Stale(
            "drawable authority changed during software draw".to_owned(),
        ));
    }
    let mut argb8888 = vec![0; byte_count];
    // SAFETY: output has the exact byte size validated above.
    let copied = unsafe {
        native_drawable_surface_copy_argb8888(
            surface.0.as_ptr(),
            argb8888.as_mut_ptr(),
            argb8888.len(),
            error.as_mut_ptr(),
            error.len(),
        )
    };
    if !copied {
        return Err(bridge_error(&error));
    }
    let png = if encode_png {
        encode(surface.0.as_ptr())?
    } else {
        Vec::new()
    };
    if instance.authority.as_ref().map_or(false, |authority| !authority.is_current()) {
        return Err(DrawableError::Stale(
            "drawable authority changed during output encoding".to_owned(),
        ));
    }
    Ok(RenderedDrawable {
        width: width as u32,
        height: height as u32,
        argb8888,
        png,
    })
}

fn draw_constant(
    surface: Surface,
    constant: &DrawableConstantState,
    instance: &DrawableInstance,
    bounds: Rect,
) -> Result<(), DrawableError> {
    let (colors, tint_mode) = match &constant.kind {
        DrawableKind::Gradient(state) => {
            let state = state.lock().unwrap_or_else(|p| p.into_inner());
            (state.tint.clone(), state.blend_mode)
        }
        _ => (constant.tint.clone(), Some(constant.tint_mode)),
    };
    let tint = colors.filter(|_| tint_mode.is_some())
        .as_ref()
        .map(|colors| colors.get_color_for_state(instance.state_values().as_deref(), colors.default_color())).transpose()?;
    let constant_alpha = (constant.base_alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    let layer = if tint.is_some() || constant_alpha != u8::MAX {
        // SAFETY: the surface remains valid and the filter inputs are plain values.
        Some(unsafe {
            native_drawable_surface_save_layer_tint(
                surface,
                constant_alpha,
                tint.is_some(),
                tint.unwrap_or_default(),
                tint_mode.unwrap_or(5),
            )
        })
    } else {
        None
    };
    match &constant.kind {
        DrawableKind::Color(state) => {
            let color = state.lock().unwrap_or_else(|p| p.into_inner()).use_color;
            draw_color(surface, bounds, color, u8::MAX);
        }
        DrawableKind::Bitmap(image)
        | DrawableKind::NinePatch(image)
        | DrawableKind::AnimatedImage(image) => {
            draw_image(surface, image, constant, instance, bounds)?;
        }
        DrawableKind::Gradient(gradient) => {
            let gradient = gradient.lock().unwrap_or_else(|p| p.into_inner()).clone();
            draw_gradient(surface, &gradient, instance, bounds)?;
        }
        DrawableKind::Vector(vector) => draw_vector(surface, vector, instance, bounds, &[])?,
        DrawableKind::AnimatedVector {
            vector, animations, ..
        } => {
            let DrawableKind::Vector(vector) = &vector.kind else {
                return Err(DrawableError::Inflate(
                    "animated-vector lost vector constant state".to_owned(),
                ));
            };
            draw_vector(surface, vector, instance, bounds, animations)?;
        }
        DrawableKind::LiveContainer(_)
        | DrawableKind::ColorStateList(_)
        | DrawableKind::NativeVector(_)
        | DrawableKind::NativeAnimatedVector(_) => {
            return Err(DrawableError::Invalid(
                "DrawableContainer drawing is not attached".to_owned(),
            ));
        }
        DrawableKind::LevelList { items } => {
            if let Some(item) = instance.selected.and_then(|index| items.get(index)) {
                draw_constant(surface, &item.drawable, instance, bounds)?;
            }
        }
        DrawableKind::AnimationList { frames, one_shot } => {
            let frame_index = animation_list_frame(
                frames,
                *one_shot,
                instance.animation.elapsed_millis,
                instance.animation.frame,
            );
            if let Some((frame, _)) = frames.get(frame_index) {
                draw_constant(surface, frame, instance, bounds)?;
            }
        }
        DrawableKind::Transition { layers } => {
            if let Some(first) = layers.first() {
                let progress = instance.animation.frame.min(255) as u8;
                let first_bounds = resolve_layer_bounds(first, bounds, instance.layout_rtl);
                if instance.transition_cross_fade && progress > 0 {
                    draw_with_layer_alpha(
                        surface,
                        &first.drawable,
                        instance,
                        first_bounds,
                        255 - progress,
                    )?;
                } else {
                    draw_constant(surface, &first.drawable, instance, first_bounds)?;
                }
                if progress > 0 {
                    if let Some(second) = layers.get(1) {
                        let second_bounds =
                            resolve_layer_bounds(second, bounds, instance.layout_rtl);
                        draw_with_layer_alpha(
                            surface,
                            &second.drawable,
                            instance,
                            second_bounds,
                            progress,
                        )?;
                    }
                }
            }
        }
        DrawableKind::Layer(_) => {
            return Err(DrawableError::Invalid(
                "LayerDrawable draw owner is not attached".to_owned(),
            ))
        }
        DrawableKind::Wrapper { state } => {
            // Snapshot only owner state; never retain its lock across child draw/callbacks.
            let wrapper = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
            let kind = &wrapper.kind;
            let child = &wrapper.child;
            if matches!(kind, WrapperKind::Inset(_) | WrapperKind::Scale(_)) {
                if !std::ptr::eq(constant, instance.constant.as_ref()) {
                    return Err(DrawableError::Invalid(
                        "container's persistent wrapper child is not attached".to_owned(),
                    ));
                }
                if let Some(child) = &instance.wrapped {
                    let child = child.lock().unwrap();
                    if !matches!(kind, WrapperKind::Scale(_)) || child.level != 0 {
                        draw_constant(surface, &child.constant, &child, child.bounds)?;
                    }
                }
            } else if let Some(child) = child {
                draw_wrapper(surface, kind, child, instance, bounds)?;
            }
        }
        DrawableKind::Ripple(_) => {
            return Err(DrawableError::Invalid(
                "RippleDrawable draw and animation owner not attached".to_owned(),
            ))
        }
        DrawableKind::AdaptiveIcon {
            background,
            foreground,
            monochrome,
        } => {
            let _ = monochrome;
            let mask = instance
                .authority
                .as_ref()
                .and_then(|authority| authority.platform.as_ref())
                .ok_or_else(|| {
                    DrawableError::Stale(
                        "Resources did not inject generation-bound config_icon_mask".to_owned(),
                    )
                })?
                .adaptive_icon_mask_path
                .as_str();
            let mask = CString::new(mask.as_bytes()).map_err(|_| {
                DrawableError::Invalid("adaptive icon mask contains NUL".to_owned())
            })?;
            let save = save(surface);
            // SAFETY: API-34 defines the injected path in a 100x100 viewport.
            let clipped = unsafe {
                native_drawable_surface_translate(surface, bounds.left as f32, bounds.top as f32);
                native_drawable_surface_scale(
                    surface,
                    bounds.width() as f32 / 100.0,
                    bounds.height() as f32 / 100.0,
                    0.0,
                    0.0,
                );
                let clipped = native_drawable_surface_clip_path(surface, mask.as_ptr(), 0);
                native_drawable_surface_scale(
                    surface,
                    100.0 / bounds.width() as f32,
                    100.0 / bounds.height() as f32,
                    0.0,
                    0.0,
                );
                native_drawable_surface_translate(
                    surface,
                    -(bounds.left as f32),
                    -(bounds.top as f32),
                );
                clipped
            };
            if !clipped {
                restore(surface, save);
                return Err(DrawableError::Bridge(
                    "Skia rejected config_icon_mask path".to_owned(),
                ));
            }
            if clipped {
                let inset_x = bounds.width() / 4;
                let inset_y = bounds.height() / 4;
                let layer_bounds = Rect {
                    left: bounds.left - inset_x,
                    top: bounds.top - inset_y,
                    right: bounds.right + inset_x,
                    bottom: bounds.bottom + inset_y,
                };
                draw_constant(surface, background, instance, layer_bounds)?;
                draw_constant(surface, foreground, instance, layer_bounds)?;
            }
            restore(surface, save);
        }
    }
    if let Some(count) = layer {
        restore(surface, count);
    }
    Ok(())
}

fn animation_list_frame(
    frames: &[(std::sync::Arc<DrawableConstantState>, u32)],
    one_shot: bool,
    elapsed: u64,
    baseline_frame: usize,
) -> usize {
    let total = frames
        .iter()
        .map(|(_, duration)| u64::from(*duration))
        .sum::<u64>();
    if frames.is_empty() || total == 0 {
        return baseline_frame.min(frames.len().saturating_sub(1));
    }
    if one_shot && elapsed >= total {
        return frames.len() - 1;
    }
    let mut within = elapsed % total;
    for (index, (_, duration)) in frames.iter().enumerate() {
        if within < u64::from(*duration) {
            return index;
        }
        within = within.saturating_sub(u64::from(*duration));
    }
    frames.len() - 1
}

fn resolve_layer_bounds(layer: &super::model::LayerItem, bounds: Rect, layout_rtl: bool) -> Rect {
    let relative_left = if layout_rtl {
        layer.inset_end
    } else {
        layer.inset_start
    };
    let relative_right = if layout_rtl {
        layer.inset_start
    } else {
        layer.inset_end
    };
    let left = if relative_left == i32::MIN {
        layer.insets.left
    } else {
        relative_left
    };
    let right = if relative_right == i32::MIN {
        layer.insets.right
    } else {
        relative_right
    };
    let container = Rect {
        left: bounds.left.saturating_add(left),
        top: bounds.top.saturating_add(layer.insets.top),
        right: bounds.right.saturating_sub(right),
        bottom: bounds.bottom.saturating_sub(layer.insets.bottom),
    };
    let intrinsic_width = layer.drawable.intrinsic_width;
    let intrinsic_height = layer.drawable.intrinsic_height;
    let mut gravity = layer.gravity;
    if gravity & 7 == 0 {
        gravity |= if layer.width < 0 { 7 } else { 0x0080_0003 };
    }
    if gravity & 0x70 == 0 {
        gravity |= if layer.height < 0 { 0x70 } else { 0x30 };
    }
    if layer.width < 0 && intrinsic_width < 0 {
        gravity |= 7;
    }
    if layer.height < 0 && intrinsic_height < 0 {
        gravity |= 0x70;
    }
    apply_gravity(
        gravity,
        if layer.width < 0 {
            intrinsic_width
        } else {
            layer.width
        },
        if layer.height < 0 {
            intrinsic_height
        } else {
            layer.height
        },
        container,
        layout_rtl,
    )
}

fn draw_with_layer_alpha(
    surface: Surface,
    constant: &DrawableConstantState,
    instance: &DrawableInstance,
    bounds: Rect,
    alpha: u8,
) -> Result<(), DrawableError> {
    // SAFETY: surface is retained and alpha is an Android byte alpha.
    let count = unsafe { native_drawable_surface_save_layer_alpha(surface, alpha) };
    draw_constant(surface, constant, instance, bounds)?;
    restore(surface, count);
    Ok(())
}

fn draw_image(
    surface: Surface,
    state: &super::model::ImageState,
    constant: &DrawableConstantState,
    instance: &DrawableInstance,
    bounds: Rect,
) -> Result<(), DrawableError> {
    let (image, _) = decode_image(&state.encoded)?;
    if state.animated {
        // SAFETY: image is exclusively owned during this render.
        unsafe {
            let _ =
                native_drawable_image_set_repetition_count(image.0.as_ptr(), state.repeat_count);
            for _ in 0..instance.animation.frame {
                if native_drawable_image_advance(image.0.as_ptr()) < 0 {
                    break;
                }
            }
        }
    }
    let mut error = [0 as c_char; 512];
    let mirror = constant.auto_mirrored && instance.layout_rtl;
    let destination =
        if state.nine_patch || state.animated || state.tile_x >= 0 || state.tile_y >= 0 {
            bounds
        } else {
            apply_gravity(
                state.gravity,
                state.width,
                state.height,
                bounds,
                instance.layout_rtl,
            )
        };
    let save_count = save(surface);
    // SAFETY: surface and finite destination clip are valid.
    unsafe {
        native_drawable_surface_clip_rect(surface, native_rect(bounds));
    }
    // SAFETY: all handles and diagnostic storage are valid for the synchronous call.
    let success = unsafe {
        if state.nine_patch {
            native_drawable_surface_draw_nine_patch(
                surface,
                image.0.as_ptr(),
                native_rect(destination),
                instance.alpha,
                state.filter,
                error.as_mut_ptr(),
                error.len(),
            )
        } else {
            native_drawable_surface_draw_image(
                surface,
                image.0.as_ptr(),
                native_rect(destination),
                instance.alpha,
                state.filter,
                mirror,
                state.tile_x,
                state.tile_y,
                state.width as f32,
                state.height as f32,
                error.as_mut_ptr(),
                error.len(),
            )
        }
    };
    restore(surface, save_count);
    if success {
        Ok(())
    } else {
        Err(bridge_error(&error))
    }
}

fn apply_gravity(gravity: i32, width: i32, height: i32, container: Rect, layout_rtl: bool) -> Rect {
    let [left, top, right, bottom] = crate::native_view_gravity::apply(
        gravity,
        width,
        height,
        [
            container.left,
            container.top,
            container.right,
            container.bottom,
        ],
        layout_rtl,
    );
    Rect {
        left,
        top,
        right,
        bottom,
    }
}

fn draw_gradient(
    surface: Surface,
    gradient: &super::model::GradientState,
    instance: &DrawableInstance,
    bounds: Rect,
) -> Result<(), DrawableError> {
    let corner_radii = gradient.corner_radii.unwrap_or([gradient.corner_radius; 8]);
    let gradient_colors = gradient.gradient_colors.as_deref().unwrap_or(&[]);
    let gradient_positions = gradient.positions.as_deref().unwrap_or(&[]);
    let fill_color = gradient
        .solid
        .as_ref()
        .map(|colors| colors.get_color_for_state(instance.state_values().as_deref(), colors.default_color())).transpose()?;
    if let Some(color) = fill_color {
        match gradient.shape {
            ShapeType::Oval => draw_oval(surface, bounds, color, instance.alpha),
            ShapeType::Line => {
                let height = gradient.stroke_width.max(1);
                let center = bounds.top + bounds.height() / 2;
                draw_color(
                    surface,
                    Rect {
                        top: center - height / 2,
                        bottom: center + (height + 1) / 2,
                        ..bounds
                    },
                    color,
                    instance.alpha,
                );
            }
            ShapeType::Rectangle => {
                if corner_radii.iter().any(|radius| *radius > 0.0) {
                    let color_paint = paint(color, instance.alpha);
                    // SAFETY: radii has exactly eight finite values from inflation.
                    unsafe {
                        native_drawable_surface_draw_round_rect(
                            surface,
                            native_rect(bounds),
                            corner_radii.as_ptr(),
                            &color_paint,
                        )
                    };
                } else {
                    draw_color(surface, bounds, color, instance.alpha);
                }
            }
            ShapeType::Ring => {
                let base = bounds.width().min(bounds.height()) as f32;
                let inner = if gradient.inner_radius >= 0 {
                    gradient.inner_radius as f32
                } else {
                    base / gradient.inner_radius_ratio.max(0.001)
                };
                let mut thickness = if gradient.thickness >= 0 {
                    gradient.thickness as f32
                } else {
                    base / gradient.thickness_ratio.max(0.001)
                };
                if gradient.use_level_for_shape {
                    thickness *= instance.level as f32 / 10_000.0;
                }
                let color_paint = paint(color, instance.alpha);
                // SAFETY: surface, rect and paint remain valid.
                unsafe {
                    native_drawable_surface_draw_ring(
                        surface,
                        native_rect(bounds),
                        inner,
                        thickness.max(0.001),
                        &color_paint,
                    )
                };
            }
            ShapeType::Unknown(_) => {
                return Err(DrawableError::Invalid(
                    "unknown shape rendering is not attached".to_owned(),
                ))
            }
        }
    }
    if gradient_colors.len() >= 2 {
        let colors = gradient_colors
            .iter()
            .map(|color| color.get_color_for_state(instance.state_values().as_deref(), color.default_color()))
            .collect::<Result<Vec<_>, _>>()?;
        let positions = if gradient_positions.len() == colors.len() {
            gradient_positions.as_ptr()
        } else {
            std::ptr::null()
        };
        let mut paint = paint(0xffff_ffff, instance.alpha);
        let mut error = [0 as c_char; 512];
        let rect = native_rect(bounds);
        let shape = match gradient.shape {
            ShapeType::Rectangle => 0,
            ShapeType::Oval => 1,
            ShapeType::Line => 2,
            ShapeType::Ring => 3,
            ShapeType::Unknown(_) => {
                return Err(DrawableError::Invalid(
                    "unknown shape rendering is not attached".to_owned(),
                ))
            }
        };
        let radii = if corner_radii.iter().any(|radius| *radius > 0.0) {
            corner_radii.as_ptr()
        } else {
            std::ptr::null()
        };
        let ring_base = bounds.width().min(bounds.height()) as f32;
        let inner_radius = if gradient.inner_radius >= 0 {
            gradient.inner_radius as f32
        } else {
            ring_base / gradient.inner_radius_ratio.max(0.001)
        };
        let mut thickness = if gradient.thickness >= 0 {
            gradient.thickness as f32
        } else {
            ring_base / gradient.thickness_ratio.max(0.001)
        };
        if gradient.use_level_for_shape {
            thickness *= instance.level as f32 / 10_000.0;
        }
        paint.stroke_width = gradient.stroke_width.max(1) as f32;
        let success = match gradient.gradient_type {
            GradientType::Linear => {
                let angle = gradient.orientation_angle as f32;
                let radians = angle.to_radians();
                let cx = (bounds.left + bounds.right) as f32 * 0.5;
                let cy = (bounds.top + bounds.bottom) as f32 * 0.5;
                let dx = radians.cos() * bounds.width() as f32 * 0.5;
                let dy = -radians.sin() * bounds.height() as f32 * 0.5;
                // SAFETY: arrays and paint live through the call.
                unsafe {
                    native_drawable_surface_draw_linear_gradient(
                        surface,
                        rect,
                        cx - dx,
                        cy - dy,
                        cx + dx,
                        cy + dy,
                        colors.as_ptr(),
                        positions,
                        colors.len(),
                        shape,
                        radii,
                        inner_radius,
                        thickness,
                        &paint,
                        error.as_mut_ptr(),
                        error.len(),
                    )
                }
            }
            GradientType::Sweep => {
                let cx = bounds.left as f32 + bounds.width() as f32 * gradient.center_x;
                let cy = bounds.top as f32 + bounds.height() as f32 * gradient.center_y;
                // SAFETY: arrays and paint live through the call.
                unsafe {
                    native_drawable_surface_draw_sweep_gradient(
                        surface,
                        rect,
                        cx,
                        cy,
                        colors.as_ptr(),
                        positions,
                        colors.len(),
                        shape,
                        radii,
                        inner_radius,
                        thickness,
                        &paint,
                        error.as_mut_ptr(),
                        error.len(),
                    )
                }
            }
            GradientType::Radial => {
                let cx = bounds.left as f32 + bounds.width() as f32 * gradient.center_x;
                let cy = bounds.top as f32 + bounds.height() as f32 * gradient.center_y;
                let radius = if gradient.use_level {
                    gradient.radius * instance.level as f32 / 10_000.0
                } else {
                    gradient.radius
                };
                // SAFETY: arrays and paint live through the call.
                unsafe {
                    native_drawable_surface_draw_radial_gradient(
                        surface,
                        rect,
                        cx,
                        cy,
                        radius.max(0.001),
                        colors.as_ptr(),
                        positions,
                        colors.len(),
                        shape,
                        radii,
                        inner_radius,
                        thickness,
                        &paint,
                        error.as_mut_ptr(),
                        error.len(),
                    )
                }
            }
            GradientType::Unknown(_) => {
                return Err(DrawableError::Invalid(
                    "unknown gradient rendering is not attached".to_owned(),
                ))
            }
        };
        if !success {
            return Err(bridge_error(&error));
        }
    }
    if gradient.stroke_width > 0 {
        if let Some(stroke) = &gradient.stroke_color {
            let mut stroke_paint = paint(stroke.get_color_for_state(instance.state_values().as_deref(), stroke.default_color())?, instance.alpha);
            stroke_paint.style = 1;
            stroke_paint.stroke_width = gradient.stroke_width as f32;
            stroke_paint.dash_width = gradient.dash_width;
            stroke_paint.dash_gap = gradient.dash_gap;
            // SAFETY: surface and paint are valid.
            unsafe {
                native_drawable_surface_draw_rect(surface, native_rect(bounds), &stroke_paint)
            };
        }
    }
    Ok(())
}

fn draw_vector(
    surface: Surface,
    vector: &super::model::VectorState,
    instance: &DrawableInstance,
    bounds: Rect,
    animations: &[VectorAnimatorTrack],
) -> Result<(), DrawableError> {
    if vector.viewport_width <= 0.0 || vector.viewport_height <= 0.0 {
        return Err(DrawableError::Inflate(
            "vector viewport is non-positive".to_owned(),
        ));
    }
    let _intrinsic_metadata = (vector.width, vector.height);
    let save_count = save(surface);
    // SAFETY: surface is valid and transform values were validated while inflating.
    unsafe {
        native_drawable_surface_translate(surface, bounds.left as f32, bounds.top as f32);
        native_drawable_surface_scale(
            surface,
            bounds.width() as f32 / vector.viewport_width,
            bounds.height() as f32 / vector.viewport_height,
            0.0,
            0.0,
        );
    }
    let root_alpha = (vector.root_alpha.clamp(0.0, 1.0) * f32::from(instance.alpha)).round() as u8;
    if vector.auto_mirrored && instance.layout_rtl {
        // SAFETY: surface is valid and vector viewport is positive.
        unsafe {
            native_drawable_surface_translate(surface, vector.viewport_width, 0.0);
            native_drawable_surface_scale(surface, -1.0, 1.0, 0.0, 0.0);
        }
    }
    draw_vector_nodes(surface, &vector.nodes, instance, root_alpha, animations)?;
    restore(surface, save_count);
    Ok(())
}

fn draw_vector_nodes(
    surface: Surface,
    nodes: &[VectorNode],
    instance: &DrawableInstance,
    alpha: u8,
    animations: &[VectorAnimatorTrack],
) -> Result<(), DrawableError> {
    for node in nodes {
        match node {
            VectorNode::Group {
                name,
                rotation,
                pivot_x,
                pivot_y,
                scale_x,
                scale_y,
                translate_x,
                translate_y,
                children,
            } => {
                let rotation =
                    animated_float(animations, name.as_deref(), "rotation", *rotation, instance);
                let pivot_x =
                    animated_float(animations, name.as_deref(), "pivotX", *pivot_x, instance);
                let pivot_y =
                    animated_float(animations, name.as_deref(), "pivotY", *pivot_y, instance);
                let scale_x =
                    animated_float(animations, name.as_deref(), "scaleX", *scale_x, instance);
                let scale_y =
                    animated_float(animations, name.as_deref(), "scaleY", *scale_y, instance);
                let translate_x = animated_float(
                    animations,
                    name.as_deref(),
                    "translateX",
                    *translate_x,
                    instance,
                );
                let translate_y = animated_float(
                    animations,
                    name.as_deref(),
                    "translateY",
                    *translate_y,
                    instance,
                );
                let count = save(surface);
                // SAFETY: surface and finite transform values are valid.
                unsafe {
                    native_drawable_surface_translate(surface, translate_x, translate_y);
                    native_drawable_surface_rotate(surface, rotation, pivot_x, pivot_y);
                    native_drawable_surface_scale(surface, scale_x, scale_y, pivot_x, pivot_y);
                }
                draw_vector_nodes(surface, children, instance, alpha, animations)?;
                restore(surface, count);
            }
            VectorNode::ClipPath {
                name,
                data,
                fill_type,
            } => {
                let data = animated_path_step(animations, name.as_deref(), data, instance);
                let path = CString::new(data.as_bytes()).map_err(|_| {
                    DrawableError::Inflate("vector clip path contains NUL".to_owned())
                })?;
                // SAFETY: surface and C string are valid.
                if !unsafe { native_drawable_surface_clip_path(surface, path.as_ptr(), *fill_type) }
                {
                    return Err(DrawableError::Bridge(
                        "Skia rejected vector clip path".to_owned(),
                    ));
                }
            }
            VectorNode::Path {
                name,
                data,
                fill,
                fill_alpha,
                stroke,
                stroke_alpha,
                stroke_width,
                stroke_cap,
                stroke_join,
                stroke_miter,
                fill_type,
                trim_start,
                trim_end,
                trim_offset,
            } => {
                let morph = animated_path_morph(animations, name.as_deref(), instance);
                let fill_alpha = animated_float(
                    animations,
                    name.as_deref(),
                    "fillAlpha",
                    *fill_alpha,
                    instance,
                );
                let stroke_alpha = animated_float(
                    animations,
                    name.as_deref(),
                    "strokeAlpha",
                    *stroke_alpha,
                    instance,
                );
                let stroke_width = animated_float(
                    animations,
                    name.as_deref(),
                    "strokeWidth",
                    *stroke_width,
                    instance,
                );
                let trim_start = animated_float(
                    animations,
                    name.as_deref(),
                    "trimPathStart",
                    *trim_start,
                    instance,
                );
                let trim_end = animated_float(
                    animations,
                    name.as_deref(),
                    "trimPathEnd",
                    *trim_end,
                    instance,
                );
                let trim_offset = animated_float(
                    animations,
                    name.as_deref(),
                    "trimPathOffset",
                    *trim_offset,
                    instance,
                );
                if let Some(fill) = fill {
                    let color = animated_color(
                        animations,
                        name.as_deref(),
                        "fillColor",
                        fill.get_color_for_state(instance.state_values().as_deref(), fill.default_color())?,
                        instance,
                    );
                    draw_vector_path(
                        surface,
                        VectorPathDraw {
                            data,
                            morph,
                            color,
                            alpha: (f32::from(alpha) * fill_alpha.clamp(0.0, 1.0)).round() as u8,
                            style: 0,
                            stroke_width: 0.0,
                            cap: *stroke_cap,
                            join: *stroke_join,
                            miter: *stroke_miter,
                            trim_start,
                            trim_end,
                            trim_offset,
                            fill_type: *fill_type,
                        },
                    )?;
                }
                if let Some(stroke) = stroke {
                    let color = animated_color(
                        animations,
                        name.as_deref(),
                        "strokeColor",
                        stroke.get_color_for_state(instance.state_values().as_deref(), stroke.default_color())?,
                        instance,
                    );
                    draw_vector_path(
                        surface,
                        VectorPathDraw {
                            data,
                            morph,
                            color,
                            alpha: (f32::from(alpha) * stroke_alpha.clamp(0.0, 1.0)).round() as u8,
                            style: 1,
                            stroke_width,
                            cap: *stroke_cap,
                            join: *stroke_join,
                            miter: *stroke_miter,
                            trim_start,
                            trim_end,
                            trim_offset,
                            fill_type: *fill_type,
                        },
                    )?;
                }
            }
        }
    }
    Ok(())
}

fn animated_float(
    tracks: &[VectorAnimatorTrack],
    target: Option<&str>,
    property: &str,
    base: f32,
    instance: &DrawableInstance,
) -> f32 {
    let Some((track, fraction)) = active_track(tracks, target, property, instance) else {
        return base;
    };
    match (&track.from, &track.to) {
        (AnimatorValue::Float(from), AnimatorValue::Float(to)) => from + (to - from) * fraction,
        _ => base,
    }
}

fn animated_color(
    tracks: &[VectorAnimatorTrack],
    target: Option<&str>,
    property: &str,
    base: u32,
    instance: &DrawableInstance,
) -> u32 {
    let Some((track, fraction)) = active_track(tracks, target, property, instance) else {
        return base;
    };
    match (&track.from, &track.to) {
        (AnimatorValue::Color(from), AnimatorValue::Color(to)) => {
            let interpolate = |shift: u32| {
                let from = ((from >> shift) & 0xff) as f32;
                let to = ((to >> shift) & 0xff) as f32;
                (from + (to - from) * fraction).round().clamp(0.0, 255.0) as u32
            };
            (interpolate(24) << 24)
                | (interpolate(16) << 16)
                | (interpolate(8) << 8)
                | interpolate(0)
        }
        _ => base,
    }
}

fn animated_path_step(
    tracks: &[VectorAnimatorTrack],
    target: Option<&str>,
    base: &str,
    instance: &DrawableInstance,
) -> String {
    let Some((track, fraction)) = active_track(tracks, target, "pathData", instance) else {
        return base.to_owned();
    };
    match (&track.from, &track.to) {
        (AnimatorValue::Path(from), AnimatorValue::Path(to)) => {
            if fraction < 0.5 {
                from.clone()
            } else {
                to.clone()
            }
        }
        _ => base.to_owned(),
    }
}

fn animated_path_morph<'a>(
    tracks: &'a [VectorAnimatorTrack],
    target: Option<&str>,
    instance: &DrawableInstance,
) -> Option<(&'a str, &'a str, f32)> {
    let (track, fraction) = active_track(tracks, target, "pathData", instance)?;
    match (&track.from, &track.to) {
        (AnimatorValue::Path(from), AnimatorValue::Path(to)) => {
            Some((from.as_str(), to.as_str(), fraction))
        }
        _ => None,
    }
}

fn active_track<'a>(
    tracks: &'a [VectorAnimatorTrack],
    target: Option<&str>,
    property: &str,
    instance: &DrawableInstance,
) -> Option<(&'a VectorAnimatorTrack, f32)> {
    if !instance.animation.running && instance.animation.elapsed_millis == 0 {
        return None;
    }
    let target = target?;
    let track = tracks
        .iter()
        .find(|track| track.target_name == target && track.property_name == property)?;
    let elapsed = instance
        .animation
        .elapsed_millis
        .saturating_sub(u64::from(track.start_delay));
    if instance.animation.elapsed_millis < u64::from(track.start_delay) {
        return Some((track, 0.0));
    }
    if track.duration == 0 {
        return Some((track, 1.0));
    }
    let duration = u64::from(track.duration);
    let iteration = elapsed / duration;
    let max_iteration = if track.repeat_count < 0 {
        u64::MAX
    } else {
        track.repeat_count as u64
    };
    let mut fraction = if iteration > max_iteration {
        1.0
    } else {
        (elapsed % duration) as f32 / duration as f32
    };
    if track.repeat_mode == 2 && iteration % 2 == 1 {
        fraction = 1.0 - fraction;
    }
    Some((track, fraction.clamp(0.0, 1.0)))
}

fn draw_wrapper(
    surface: Surface,
    wrapper: &WrapperKind,
    child: &DrawableConstantState,
    instance: &DrawableInstance,
    bounds: Rect,
) -> Result<(), DrawableError> {
    match wrapper {
        WrapperKind::Inset(_) | WrapperKind::Scale(_) => Err(DrawableError::Invalid(
            "Inset/Scale drawing requires the persistent child instance".to_owned(),
        )),
        WrapperKind::Clip {
            gravity,
            orientation,
        } => {
            let _gravity = gravity;
            let fraction = instance.level as f32 / 10_000.0;
            let mut clip = bounds;
            if orientation & 1 != 0 {
                clip.right = clip.left + (bounds.width() as f32 * fraction).round() as i32;
            }
            if orientation & 2 != 0 {
                clip.top = clip.bottom - (bounds.height() as f32 * fraction).round() as i32;
            }
            let count = save(surface);
            // SAFETY: surface and calculated rect are valid.
            unsafe {
                native_drawable_surface_clip_rect(surface, native_rect(clip));
            }
            draw_constant(surface, child, instance, bounds)?;
            restore(surface, count);
            Ok(())
        }
        WrapperKind::Rotate {
            from,
            to,
            pivot_x,
            pivot_y,
        } => {
            let degrees = from + (to - from) * instance.level as f32 / 10_000.0;
            let px = bounds.left as f32 + bounds.width() as f32 * pivot_x;
            let py = bounds.top as f32 + bounds.height() as f32 * pivot_y;
            let count = save(surface);
            // SAFETY: surface and finite values are valid.
            unsafe { native_drawable_surface_rotate(surface, degrees, px, py) };
            draw_constant(surface, child, instance, bounds)?;
            restore(surface, count);
            Ok(())
        }
        WrapperKind::AnimatedRotate {
            pivot_x,
            pivot_y,
            frames,
            ..
        } => {
            let degrees = if *frames == 0 {
                0.0
            } else {
                360.0 * instance.animation.frame as f32 / *frames as f32
            };
            let count = save(surface);
            // SAFETY: surface and finite values are valid.
            unsafe {
                native_drawable_surface_rotate(
                    surface,
                    degrees,
                    bounds.left as f32 + bounds.width() as f32 * pivot_x,
                    bounds.top as f32 + bounds.height() as f32 * pivot_y,
                )
            };
            draw_constant(surface, child, instance, bounds)?;
            restore(surface, count);
            Ok(())
        }
    }
}

struct VectorPathDraw<'a> {
    data: &'a str,
    morph: Option<(&'a str, &'a str, f32)>,
    color: u32,
    alpha: u8,
    style: u8,
    stroke_width: f32,
    cap: u8,
    join: u8,
    miter: f32,
    trim_start: f32,
    trim_end: f32,
    trim_offset: f32,
    fill_type: u8,
}

fn draw_vector_path(surface: Surface, draw: VectorPathDraw<'_>) -> Result<(), DrawableError> {
    let mut path_paint = paint(draw.color, draw.alpha);
    path_paint.style = draw.style;
    path_paint.stroke_width = draw.stroke_width;
    path_paint.stroke_cap = draw.cap;
    path_paint.stroke_join = draw.join;
    path_paint.stroke_miter = draw.miter;
    let mut error = [0 as c_char; 512];
    let success = if let Some((from, to, fraction)) = draw.morph {
        let from = CString::new(from.as_bytes()).map_err(|_| {
            DrawableError::Inflate("vector morph from-path contains NUL".to_owned())
        })?;
        let to = CString::new(to.as_bytes())
            .map_err(|_| DrawableError::Inflate("vector morph to-path contains NUL".to_owned()))?;
        // SAFETY: both C strings, paint, surface and diagnostic storage are valid.
        unsafe {
            native_drawable_surface_draw_morphed_path(
                surface,
                from.as_ptr(),
                to.as_ptr(),
                fraction,
                draw.trim_start,
                draw.trim_end,
                draw.trim_offset,
                draw.fill_type,
                &path_paint,
                error.as_mut_ptr(),
                error.len(),
            )
        }
    } else {
        let data = CString::new(draw.data.as_bytes())
            .map_err(|_| DrawableError::Inflate("vector path contains NUL".to_owned()))?;
        // SAFETY: C string, paint, surface and diagnostic storage are valid.
        unsafe {
            native_drawable_surface_draw_path(
                surface,
                data.as_ptr(),
                draw.trim_start,
                draw.trim_end,
                draw.trim_offset,
                draw.fill_type,
                &path_paint,
                error.as_mut_ptr(),
                error.len(),
            )
        }
    };
    if success {
        Ok(())
    } else {
        Err(bridge_error(&error))
    }
}

fn draw_color(surface: Surface, bounds: Rect, color: u32, alpha: u8) {
    let color_paint = paint(color, alpha);
    // SAFETY: surface and paint live for the synchronous call.
    unsafe { native_drawable_surface_draw_rect(surface, native_rect(bounds), &color_paint) }
}

fn draw_oval(surface: Surface, bounds: Rect, color: u32, alpha: u8) {
    let color_paint = paint(color, alpha);
    // SAFETY: surface and paint live for the synchronous call.
    unsafe { native_drawable_surface_draw_oval(surface, native_rect(bounds), &color_paint) }
}

fn paint(color: u32, alpha: u8) -> NativeDrawablePaint {
    NativeDrawablePaint {
        color,
        alpha,
        style: 0,
        stroke_cap: 0,
        stroke_join: 0,
        stroke_width: 0.0,
        stroke_miter: 4.0,
        dash_width: 0.0,
        dash_gap: 0.0,
        anti_alias: true,
    }
}

fn native_rect(rect: Rect) -> NativeDrawableRect {
    NativeDrawableRect {
        left: rect.left as f32,
        top: rect.top as f32,
        right: rect.right as f32,
        bottom: rect.bottom as f32,
    }
}

fn save(surface: Surface) -> i32 {
    // SAFETY: callers retain the owned surface.
    unsafe { native_drawable_surface_save(surface) }
}

fn restore(surface: Surface, count: i32) {
    // SAFETY: count came from the same surface's save operation.
    unsafe { native_drawable_surface_restore_to_count(surface, count) }
}

fn encode(surface: Surface) -> Result<Vec<u8>, DrawableError> {
    let mut output = std::ptr::null();
    let mut output_size = 0;
    let mut error = [0 as c_char; 512];
    // SAFETY: surface and outputs remain valid for the call.
    let success = unsafe {
        native_drawable_surface_encode_png(
            surface,
            &mut output,
            &mut output_size,
            error.as_mut_ptr(),
            error.len(),
        )
    };
    if !success {
        return Err(bridge_error(&error));
    }
    if output.is_null() && output_size != 0 {
        return Err(DrawableError::Bridge(
            "PNG bridge returned invalid bytes".to_owned(),
        ));
    }
    // SAFETY: bridge owns output until destroy; copy before releasing it.
    let bytes = unsafe {
        let copied = if output_size == 0 {
            Vec::new()
        } else {
            slice::from_raw_parts(output, output_size).to_vec()
        };
        native_drawable_encoded_bytes_destroy(output, output_size);
        copied
    };
    Ok(bytes)
}

fn bridge_error(buffer: &[c_char]) -> DrawableError {
    let pointer = buffer.as_ptr().cast::<u8>();
    let length = buffer
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(buffer.len());
    // SAFETY: length is within the fixed diagnostic buffer.
    let bytes = unsafe { slice::from_raw_parts(pointer, length) };
    DrawableError::Bridge(String::from_utf8_lossy(bytes).into_owned())
}

#[allow(dead_code)]
fn _opaque_marker(_: *mut c_void) {}

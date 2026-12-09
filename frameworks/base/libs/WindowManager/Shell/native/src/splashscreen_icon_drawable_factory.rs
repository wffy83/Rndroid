// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original SplashscreenIconDrawableFactory drawables for the Shell splash screen.
//! The drawables retain their original fields shared by the splash worker and drawing threads.
use native_application_abi::SourceBinding;
use native_bitmap_client::{Bitmap, Config as BitmapConfig};
use native_canvas_sdk::Canvas;
use native_drawable_client::{Drawable, DrawableCallbacks, DrawableClass, DrawableOverrides};
use native_graphics_color_filter_client::ColorFilter;
use native_graphics_matrix_sdk::Matrix;
use native_graphics_paint_client::Paint;
use native_graphics_path_sdk::Path;
use native_handler_runtime::{
    CallbackFailure, Handler, MessageOptions, TypedEventDispatcher,
};
use once_cell::sync::OnceCell;
use std::{
    sync::{Arc, Mutex, PoisonError},
};

mod framework_r {
    include!(concat!(env!("OUT_DIR"), "/starting_surface_framework_resource_ids.rs"));
}

const MASK_SIZE: f32 = 100.0;
const EXTRA_INSET_FRACTION: f32 = 0.25;
const DEFAULT_VIEW_PORT_SCALE: f32 = 1.0 / (1.0 + 2.0 * EXTRA_INSET_FRACTION);
// Paint.ANTI_ALIAS_FLAG (1) | Paint.FILTER_BITMAP_FLAG (2) | Paint.DITHER_FLAG (4)
const ICON_PAINT_FLAGS: u32 = 1 | 2 | 4;
// PixelFormat.RGBA_8888 (1)
const PIXEL_FORMAT_RGBA_8888: i32 = 1;

static SHARED_MASK: OnceCell<Path> = OnceCell::new();

fn shared_mask() -> Result<&'static Path, CallbackFailure> {
    SHARED_MASK.get_or_try_init(|| {
        let mask_str = native_system_resources_client::system_string_classified(
            framework_r::CONFIG_ICON_MASK,
        )
        .map_err(|e| e.into_callback_failure())?;
        let units: Vec<u16> = mask_str.encode_utf16().collect();
        Path::from_path_data(Some(&units))
    })
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn diagnostic(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        format!("NativeBoundary: {message}"),
    ))
}

struct PostTask {
    body: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>,
}
struct PostDispatcher;
impl TypedEventDispatcher<Arc<Mutex<Option<PostTask>>>> for PostDispatcher {
    fn dispatch(&self, event: Arc<Mutex<Option<PostTask>>>) {
        let _ = self.try_dispatch(event);
    }
    fn try_dispatch(&self, event: Arc<Mutex<Option<PostTask>>>) -> Result<(), CallbackFailure> {
        if let Some(task) = lock(&event).take() {
            (task.body)()?;
        }
        Ok(())
    }
}

pub(crate) fn post_on_handler(
    handler: &Handler,
    source: &SourceBinding,
    body: impl FnOnce() -> Result<(), CallbackFailure> + Send + 'static,
) -> Result<(), CallbackFailure> {
    let rooted = source.rooted().ok_or_else(|| {
        CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "NativeBoundary: splash icon preDrawHandler Application source was retired",
        ))
    })?;
    handler
        .typed(Arc::new(PostDispatcher))
        .send_message_delayed_with_source(
            Arc::new(Mutex::new(Some(PostTask { body: Box::new(body) }))),
            0,
            MessageOptions::default(),
            &rooted,
        )
        .map_err(|err| match err {
            native_handler_runtime::HandlerError::CallbackFailed(original) => original,
            other => CallbackFailure::new(other),
        })
}

/// Original SplashscreenIconDrawableFactory.makeIconDrawable: returns `[foreground, background]`.
pub(crate) fn make_icon_drawable(
    background_color: i32,
    theme_color: i32,
    foreground_drawable: &Drawable,
    src_icon_size: i32,
    icon_size: i32,
    load_in_detail: bool,
    pre_draw_handler: &Handler,
    source: &SourceBinding,
) -> Result<[Option<Drawable>; 2], CallbackFailure> {
    let mut draw_background = theme_color != 0 && theme_color != background_color;
    let foreground = if foreground_drawable.is_animatable()? {
        return Err(diagnostic(
            "SplashscreenIconDrawableFactory AnimatableIconAnimateListener is not paired",
        ));
    } else if foreground_drawable.is_adaptive()? {
        draw_background = false;
        make_immobile_icon_drawable(
            foreground_drawable,
            src_icon_size,
            icon_size,
            load_in_detail,
            pre_draw_handler,
            source,
        )?
    } else {
        let adaptive = make_adaptive_foreground_drawable(foreground_drawable)?;
        make_immobile_icon_drawable(
            &adaptive,
            src_icon_size,
            icon_size,
            load_in_detail,
            pre_draw_handler,
            source,
        )?
    };
    let background = if draw_background {
        Some(make_mask_background_drawable(theme_color)?)
    } else {
        None
    };
    Ok([Some(foreground), background])
}

/// Original SplashscreenIconDrawableFactory.makeLegacyIconDrawable.
#[allow(dead_code)]
pub(crate) fn make_legacy_icon_drawable(
    stub_drawable: &Drawable,
    src_icon_size: i32,
    icon_size: i32,
    load_in_detail: bool,
    pre_draw_handler: &Handler,
    source: &SourceBinding,
) -> Result<[Option<Drawable>; 2], CallbackFailure> {
    let fg = make_immobile_icon_drawable(
        stub_drawable,
        src_icon_size,
        icon_size,
        load_in_detail,
        pre_draw_handler,
        source,
    )?;
    Ok([Some(fg), None])
}

// ---------------------------------------------------------------------------
// ImmobileIconDrawable
// ---------------------------------------------------------------------------

struct ImmobileIconState {
    paint: Paint,
    matrix: Matrix,
    icon_bitmap: Option<Bitmap>,
}

struct ImmobileIconInstance {
    state: Mutex<ImmobileIconState>,
}

static IMMOBILE_ICON: DrawableClass<ImmobileIconInstance> = DrawableClass::new(
    "com.android.wm.shell.startingsurface.SplashscreenIconDrawableFactory$ImmobileIconDrawable",
);

struct ImmobileOverrides;
impl DrawableOverrides<ImmobileIconInstance> for ImmobileOverrides {
    const CALLBACKS: DrawableCallbacks<ImmobileIconInstance> = DrawableCallbacks {
        draw: Some(immobile_draw),
        set_alpha: Some(|_, _, _| Ok(())),
        set_color_filter: Some(|_, _, _| Ok(())),
        get_opacity: Some(|_, _| Ok(PIXEL_FORMAT_RGBA_8888)),
        ..DrawableCallbacks::INHERITED
    };
}

fn immobile_draw(owner: &ImmobileIconInstance, drawable: &Drawable, canvas: &Canvas)
    -> Result<(), CallbackFailure> {
    let needs_invalidate = {
        let state = lock(&owner.state);
        if let Some(bitmap) = &state.icon_bitmap {
            canvas.draw_bitmap_matrix(Some(bitmap), &state.matrix, Some(&state.paint))?;
            false
        } else {
            true
        }
    };
    if needs_invalidate {
        drawable.invalidate_self()?;
    }
    Ok(())
}

fn pre_draw_icon(owner: &Arc<ImmobileIconInstance>, drawable: &Drawable, size: i32) -> Result<(), CallbackFailure> {
    let mut state = lock(&owner.state);
    if state.icon_bitmap.is_some() {
        return Ok(());
    }
    let bitmap = Bitmap::create(size.max(1), size.max(1), Some(BitmapConfig::Argb8888))?;
    let canvas = Canvas::with_bitmap(Some(&bitmap))?;
    drawable.set_bounds([0, 0, size, size])?;
    drawable.draw(&canvas)?;
    state.icon_bitmap = Some(bitmap);
    Ok(())
}

fn make_immobile_icon_drawable(
    drawable: &Drawable,
    src_icon_size: i32,
    icon_size: i32,
    load_in_detail: bool,
    pre_draw_handler: &Handler,
    source: &SourceBinding,
) -> Result<Drawable, CallbackFailure> {
    let paint = Paint::new(ICON_PAINT_FLAGS)?;
    let matrix = Matrix::new()?;
    let target_size = if load_in_detail {
        icon_size
    } else {
        let scale = if src_icon_size > 0 {
            icon_size as f32 / src_icon_size as f32
        } else {
            1.0
        };
        matrix.set_scale(scale, scale)?;
        src_icon_size
    };
    let owner = Arc::new(ImmobileIconInstance {
        state: Mutex::new(ImmobileIconState {
            paint,
            matrix,
            icon_bitmap: None,
        }),
    });
    let pre_draw_owner = owner.clone();
    let pre_draw_drawable = drawable.clone();
    post_on_handler(pre_draw_handler, source, move || {
        pre_draw_icon(&pre_draw_owner, &pre_draw_drawable, target_size)
    })?;
    Drawable::new_subclass(IMMOBILE_ICON.shared::<ImmobileOverrides>(owner))
}

// ---------------------------------------------------------------------------
// MaskBackgroundDrawable & AdaptiveForegroundDrawable
// ---------------------------------------------------------------------------

struct MaskBackgroundState {
    mask_scale_only: Path,
    mask_matrix: Matrix,
    background_paint: Option<Paint>,
    foreground: Option<Drawable>,
}

struct MaskBackgroundInstance {
    state: Mutex<MaskBackgroundState>,
}

static MASK_BACKGROUND: DrawableClass<MaskBackgroundInstance> = DrawableClass::new(
    "com.android.wm.shell.startingsurface.SplashscreenIconDrawableFactory$MaskBackgroundDrawable",
);
static ADAPTIVE_FOREGROUND: DrawableClass<MaskBackgroundInstance> = DrawableClass::new(
    "com.android.wm.shell.startingsurface.SplashscreenIconDrawableFactory$AdaptiveForegroundDrawable",
);

struct MaskOverrides;
impl DrawableOverrides<MaskBackgroundInstance> for MaskOverrides {
    const CALLBACKS: DrawableCallbacks<MaskBackgroundInstance> = DrawableCallbacks {
        draw: Some(mask_draw),
        on_bounds_change: Some(mask_on_bounds_change),
        set_alpha: Some(mask_set_alpha),
        set_color_filter: Some(mask_set_color_filter),
        get_opacity: Some(|_, _| Ok(PIXEL_FORMAT_RGBA_8888)),
        ..DrawableCallbacks::INHERITED
    };
}

fn update_mask_bounds(state: &mut MaskBackgroundState, bounds: [i32; 4]) -> Result<(), CallbackFailure> {
    let width = bounds[2] - bounds[0];
    let height = bounds[3] - bounds[1];
    if width <= 0 || height <= 0 {
        return Ok(());
    }
    let scale = width as f32 / MASK_SIZE;
    state.mask_matrix.set_scale(scale, scale)?;
    state.mask_matrix.post_translate(bounds[0] as f32, bounds[1] as f32)?;
    let mask = shared_mask()?;
    {
        mask.transform(&state.mask_matrix, Some(&state.mask_scale_only))?;
    }
    if let Some(ref fg) = state.foreground {
        let cx = width / 2;
        let cy = height / 2;
        let inset_w = (width as f32 / (DEFAULT_VIEW_PORT_SCALE * 2.0)) as i32;
        let inset_h = (height as f32 / (DEFAULT_VIEW_PORT_SCALE * 2.0)) as i32;
        fg.set_bounds([cx - inset_w, cy - inset_h, cx + inset_w, cy + inset_h])?;
    }
    Ok(())
}

fn mask_on_bounds_change(owner: &MaskBackgroundInstance, drawable: &Drawable,
    left: i32, top: i32, right: i32, bottom: i32) -> Result<(), CallbackFailure> {
    let has_foreground = {
        let mut state = lock(&owner.state);
        update_mask_bounds(&mut state, [left, top, right, bottom])?;
        state.foreground.is_some()
    };
    if has_foreground {
        drawable.invalidate_self()?;
    }
    Ok(())
}

fn mask_draw(owner: &MaskBackgroundInstance, _: &Drawable, canvas: &Canvas)
    -> Result<(), CallbackFailure> {
    let state = lock(&owner.state);
    canvas.clip_path(&state.mask_scale_only, false)?;
    if let Some(ref paint) = state.background_paint {
        canvas.draw_path(Some(&state.mask_scale_only), Some(paint))?;
    }
    if let Some(ref foreground) = state.foreground {
        foreground.draw(canvas)?;
    }
    Ok(())
}

fn mask_set_alpha(owner: &MaskBackgroundInstance, _: &Drawable, alpha: i32)
    -> Result<(), CallbackFailure> {
    if let Some(ref mut paint) = lock(&owner.state).background_paint {
        paint.set_alpha(alpha)?;
    }
    Ok(())
}

fn mask_set_color_filter(owner: &MaskBackgroundInstance, _: &Drawable, filter: Option<&ColorFilter>)
    -> Result<(), CallbackFailure> {
    let foreground = lock(&owner.state).foreground.clone();
    if let Some(foreground) = foreground {
        foreground.set_color_filter(filter)?;
    }
    Ok(())
}

fn make_mask_background_drawable(background_color: i32) -> Result<Drawable, CallbackFailure> {
    let mask = shared_mask()?;
    let mask_scale_only = Path::copy_of(Some(mask))?;
    let mask_matrix = Matrix::new()?;
    let background_paint = if background_color != 0 {
        let mut paint = Paint::new(ICON_PAINT_FLAGS)?;
        paint.set_color(background_color as u32);
        paint.set_fill_style();
        Some(paint)
    } else {
        None
    };
    let owner = Arc::new(MaskBackgroundInstance {
        state: Mutex::new(MaskBackgroundState {
            mask_scale_only,
            mask_matrix,
            background_paint,
            foreground: None,
        }),
    });
    Drawable::new_subclass(MASK_BACKGROUND.shared::<MaskOverrides>(owner))
}

fn make_adaptive_foreground_drawable(foreground: &Drawable) -> Result<Drawable, CallbackFailure> {
    let mask = shared_mask()?;
    let mask_scale_only = Path::copy_of(Some(mask))?;
    let mask_matrix = Matrix::new()?;
    let owner = Arc::new(MaskBackgroundInstance {
        state: Mutex::new(MaskBackgroundState {
            mask_scale_only,
            mask_matrix,
            background_paint: None,
            foreground: Some(foreground.clone()),
        }),
    });
    Drawable::new_subclass(ADAPTIVE_FOREGROUND.shared::<MaskOverrides>(owner))
}

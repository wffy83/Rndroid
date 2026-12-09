// Copyright (C) 2009 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Actual ImageWallpaper.CanvasEngine. Resident fields do not own their
//! enclosing ImageWallpaper/ServiceRecord. Accepted work/Display callbacks
//! retain this exact Engine and its complete source before escaping.
use super::{image_wallpaper::ImageWallpaper, local_color_extractor::WallpaperLocalColorExtractor};
use crate::concurrency::executor_impl::Runnable;
use native_application_abi::{Reference, SharedReference};
use native_bitmap_client::Bitmap;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_wallpaper_manager_client::{ContextWallpaperManager, WallpaperManagerBinding};
use native_wallpaper_service_sdk::{Engine, SurfaceHolder, WallpaperEngineCallbacks};
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const TAG: &str = "ImageWallpaper";
const LOCK: i32 = 2;
const SYSTEM: i32 = 1;
struct Fields {
    manager: Option<WallpaperManagerBinding>,
    holder: Option<SurfaceHolder>,
    bitmap: Option<Bitmap>,
    wide_color: bool,
    bitmap_usages: i32,
    lockscreen_live: bool,
}
pub(super) struct CanvasEngine {
    superclass: Engine,
    image: Weak<ImageWallpaper>,
    extractor: Arc<WallpaperLocalColorExtractor>,
    // Original mLock is reentrant; no representation Mutex is held across
    // foreign/virtual calls or the recursive draw/load sequence.
    monitor: ReentrantMutex<()>,
    fields: Mutex<Fields>,
}
impl CanvasEngine {
    pub(super) fn new(image: &Arc<ImageWallpaper>) -> Result<Arc<Self>, CallbackFailure> {
        let superclass = Engine::new(image.superclass())?;
        superclass.set_fixed_size_allowed(true)?;
        superclass.set_show_for_all_users(true)?;
        let engine = Arc::new_cyclic(|weak| Self {
            superclass, image: Arc::downgrade(image), monitor: ReentrantMutex::new(()),
            fields: Mutex::new(Fields { manager: None, holder: None, bitmap: None,
                wide_color: false, bitmap_usages: 0, lockscreen_live: false }),
            extractor: WallpaperLocalColorExtractor::new(image.long_executor.clone(), weak.clone()),
        });
        if let Some(pages) = image.computed_pages() { engine.extractor.on_page_changed(pages)?; }
        Ok(engine)
    }
    fn image(&self) -> Result<Arc<ImageWallpaper>, CallbackFailure> {
        self.image.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe, "Native CanvasEngine enclosing ImageWallpaper is retired")))
    }
    pub(super) fn work_source(&self) -> Result<SharedReference, CallbackFailure> {
        // One in-flight source only. Frame retains SAME ServiceRecord and
        // attached EngineWrapper; never store this back in resident fields.
        self.superclass.retained_service()
    }
    fn context(&self) -> Result<Context, CallbackFailure> {
        let context = self.superclass.display_context()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Context::from_borrowed(&context))
    }
    fn manager(&self) -> Result<ContextWallpaperManager, CallbackFailure> {
        let binding = lock(&self.fields).manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        binding.rooted()
    }
    fn on_create(self: &Arc<Self>, holder: &SurfaceHolder) -> Result<(), CallbackFailure> {
        trace_begin("ImageWallpaper.CanvasEngine#onCreate");
        // DEBUG is the original constant false, not a diagnostic skip.
        let manager = self.context()?.wallpaper_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let retired = lock(&self.fields).manager.replace(manager.into_inward_binding());
        drop(retired);
        let source = self.work_source()?;
        let live = self.manager()?.is_lockscreen_live_wallpaper_enabled()?;
        lock(&self.fields).lockscreen_live = live;
        let retired = lock(&self.fields).holder.replace(holder.clone());
        drop(retired);
        let dimensions = self.manager()?.peek_bitmap_dimensions(
            if live { self.source_flag()? } else { SYSTEM }, true)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let width = 128.max(dimensions.width());
        let height = 128.max(dimensions.height());
        self.holder()?.set_fixed_size(width, height)?;
        // Register the same listener identity, with a complete outward source
        // BEFORE registration can accept or synchronously reenter it.
        self.context()?.display_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .register_listener(self.clone(), None, source.as_reference())?;
        self.update_display_size()?;
        trace_end();
        Ok(())
    }
    fn on_destroy(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.context()?.display_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .unregister_listener(self)?;
        self.extractor.clean_up()
    }
    fn holder(&self) -> Result<SurfaceHolder, CallbackFailure> {
        lock(&self.fields).holder.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn draw_frame(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let source = self.work_source()?;
        let engine = self.clone();
        self.image()?.long_executor.execute_with_source(Runnable::new(move || {
            let _monitor = engine.monitor.lock();
            engine.draw_frame_internal()
        }), source.as_reference())
    }
    fn is_bitmap_loaded(&self) -> Result<bool, CallbackFailure> {
        let bitmap = lock(&self.fields).bitmap.clone();
        match bitmap {
            Some(bitmap) => Ok(!bitmap.is_recycled()?), None => Ok(false),
        }
    }
    fn draw_frame_internal(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if lock(&self.fields).holder.is_none() {
            return log(6, "attempt to draw a frame without a valid surface");
        }
        if !self.is_bitmap_loaded()? { return self.load_wallpaper_and_draw_frame(); }
        {
            let mut fields = lock(&self.fields);
            fields.bitmap_usages = fields.bitmap_usages.wrapping_add(1);
        }
        let bitmap = lock(&self.fields).bitmap.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.draw_frame_on_canvas(&bitmap)?;
        self.superclass.report_engine_shown(false)?;
        self.unload_bitmap_if_not_used_internal()
    }
    fn draw_frame_on_canvas(&self, bitmap: &Bitmap) -> Result<(), CallbackFailure> {
        trace_begin("ImageWallpaper.CanvasEngine#drawFrame");
        let surface = self.holder()?.surface()?;
        let wide = lock(&self.fields).wide_color;
        // Still called inside the original mLock from the LongExecutor.
        let canvas = match surface.lock_hardware_canvas(wide) {
            Ok(canvas) => Some(canvas),
            Err(original) if native_throwable_sdk::has_catch_membership(&original,
                native_throwable_sdk::CatchMembership::IllegalState) => {
                log_cause(5, Some(&"Unable to lock canvas".encode_utf16().collect::<Vec<_>>()), &original)?;
                None
            },
            Err(original) => return Err(original),
        };
        if let Some(canvas) = canvas {
            // Original getSurfaceFrame is BEFORE the try/finally. Failure at
            // that statement does not invent an unlock call.
            let destination = self.holder()?.surface_frame()?;
            let draw = canvas.draw_bitmap(bitmap, &destination);
            canvas.unlock_and_post()?;
            draw?;
        }
        trace_end();
        Ok(())
    }
    pub(super) fn on_mini_bitmap_updated(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let source = self.work_source()?;
        let engine = self.clone();
        self.image()?.long_executor.execute_with_source(Runnable::new(move || {
            let _monitor = engine.monitor.lock();
            engine.unload_bitmap_if_not_used_internal()
        }), source.as_reference())
    }
    fn unload_bitmap_if_not_used_internal(&self) -> Result<(), CallbackFailure> {
        let unload = {
            let mut fields = lock(&self.fields);
            fields.bitmap_usages = fields.bitmap_usages.wrapping_sub(1);
            if fields.bitmap_usages <= 0 { fields.bitmap_usages = 0;true } else { false }
        };
        if !unload { return Ok(()); }
        trace_begin("ImageWallpaper.CanvasEngine#unloadBitmap");
        let bitmap = lock(&self.fields).bitmap.clone();
        if let Some(bitmap) = bitmap { bitmap.recycle()?; }
        let retired = lock(&self.fields).bitmap.take();
        drop(retired);
        // Original uses superclass getSurfaceHolder, not the nullable
        // subclass mSurfaceHolder cleared by onSurfaceDestroyed.
        let surface = self.superclass.surface_holder()?.surface()?;
        surface.hwui_destroy()?;
        let _service = self.work_source()?;
        self.manager()?.forget_loaded_wallpaper()?;
        trace_end();
        Ok(())
    }
    fn load_bitmap(&self) -> Result<Option<Bitmap>, CallbackFailure> {
        let live = lock(&self.fields).lockscreen_live;
        let _service = self.work_source()?;
        let image = self.image()?;
        let manager = self.manager()?;
        let user = image.user_tracker.user_id()?;
        if live {
            manager.get_bitmap_as_user(user, false, self.source_flag()?, true)
        } else {
            manager.get_bitmap_legacy(user, false)
        }
    }
    fn load_wallpaper_and_draw_frame(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        trace_begin("ImageWallpaper.CanvasEngine#loadWallpaper");
        let first = self.load_bitmap().and_then(|bitmap| {
            if let Some(bitmap) = &bitmap {
                if bitmap.byte_count()? > native_wallpaper_service_sdk::Canvas::max_bitmap_size()? {
                    return Err(native_throwable_sdk::runtime_exception_message(Some(
                        &"Wallpaper is too large to draw!".encode_utf16().collect::<Vec<_>>())));
                }
            }
            Ok(bitmap)
        });
        let bitmap = match first {
            Err(original) if runtime_or_oom(&original) => {
                log_cause(5, Some(&"Unable to load wallpaper!".encode_utf16().collect::<Vec<_>>()), &original)?;
                let _service = self.work_source()?;
                let which = if lock(&self.fields).lockscreen_live { self.superclass.wallpaper_flags()? } else { SYSTEM };
                let user = self.image()?.user_tracker.user_id()?;
                self.manager()?.clear_wallpaper(which, user)?;
                match self.load_bitmap() {
                    Err(original) if runtime_or_oom(&original) => {
                        log_cause(5, Some(&"Unable to load default wallpaper!".encode_utf16().collect::<Vec<_>>()), &original)?;
                        None
                    },
                    result => result?,
                }
            },
            result => result?,
        };
        let mut load_success = false;
        match bitmap {
            None => log(5, "Could not load bitmap")?,
            Some(bitmap) if bitmap.is_recycled()? => log(6, "Attempt to load a recycled bitmap")?,
            Some(bitmap) => {
                let old = lock(&self.fields).bitmap.clone();
                if old.as_ref().map_or(false, |old| old.as_reference().as_ptr() == bitmap.as_reference().as_ptr()) {
                    log(6, "Loaded a bitmap that was already loaded")?;
                } else {
                    load_success = true;
                    if let Some(old) = old { old.recycle()?; }
                    let retired = lock(&self.fields).bitmap.replace(bitmap.clone());
                    drop(retired);
                    let _service = self.work_source()?;
                    let which = if lock(&self.fields).lockscreen_live { self.source_flag()? } else { SYSTEM };
                    let wide = self.manager()?.wallpaper_supports_wcg(which)?;
                    {
                        let mut fields = lock(&self.fields);
                        fields.wide_color = wide;
                        fields.bitmap_usages = fields.bitmap_usages.wrapping_add(2);
                    }
                    self.extractor.on_bitmap_changed(bitmap)?;
                    self.draw_frame_internal()?;
                    let source = self.work_source()?;
                    let engine = self.clone();
                    let _cancellation = self.image()?.long_executor.execute_delayed_with_source(
                        Runnable::new(move || {
                            let _monitor = engine.monitor.lock();
                            engine.unload_bitmap_if_not_used_internal()
                        }), 2000, &source)?;
                }
            },
        }
        if !load_success { self.superclass.report_engine_shown(false)?; }
        trace_end();
        Ok(())
    }
    pub(super) fn on_colors_processed(&self, regions: &[native_application_abi::SharedReference], colors: &[Reference])
        -> Result<(), CallbackFailure> {
        match self.superclass.notify_local_colors_changed(regions, colors) {
            Err(original) if is_runtime(&original) => {
                let message = original_message(&original)?;
                log_cause(6, message.as_deref(), &original)
            },
            result => result,
        }
    }
    fn source_flag(&self) -> Result<i32, CallbackFailure> {
        Ok(if self.superclass.wallpaper_flags()? == LOCK { LOCK } else { SYSTEM })
    }
    fn update_display_size(&self) -> Result<(), CallbackFailure> {
        let metrics = self.context()?.current_window_metrics()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let bounds = metrics.bounds().map_err(native_context_sdk::Error::into_callback_failure)?;
        self.extractor.set_display_dimensions(bounds.width(), bounds.height())
    }
    fn on_offsets_changed(&self, x_step: f32) -> Result<(), CallbackFailure> {
        let pages = if x_step > 0.0 && x_step <= 1.0 {
            // Math.round(float), including saturation and the final Java int
            // addition's wrapping. No f64 reciprocal is substituted.
            round_float(1.0_f32 / x_step).wrapping_add(1)
        } else { 1 };
        if self.image()?.update_pages(pages) { self.extractor.on_page_changed(pages)?; }
        Ok(())
    }
}

impl native_context_sdk::DisplayListener for CanvasEngine {
    fn on_display_added(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_removed(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        if id == self.context()?.display_id().map_err(native_context_sdk::Error::into_callback_failure)? {
            self.update_display_size()?;
        }
        Ok(())
    }
}
impl WallpaperEngineCallbacks for CanvasEngine {
    const SHOULD_ZOOM_OUT_WALLPAPER: bool = true;
    const SHOULD_WAIT_FOR_ENGINE_SHOWN: bool = true;
    const SUPPORTS_LOCAL_COLOR_EXTRACTION: bool = true;

    fn engine(&self) -> &Engine { &self.superclass }

    fn on_create(self: &Arc<Self>, holder: &SurfaceHolder) -> Result<(), CallbackFailure> {
        CanvasEngine::on_create(self, holder)
    }

    fn on_destroy(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        CanvasEngine::on_destroy(self)
    }

    fn on_surface_destroyed(self: &Arc<Self>, _holder: &SurfaceHolder) -> Result<(), CallbackFailure> {
        let retired = lock(&self.fields).holder.take();
        drop(retired);
        Ok(())
    }

    fn on_surface_redraw_needed(self: &Arc<Self>, _holder: &SurfaceHolder) -> Result<(), CallbackFailure> {
        self.draw_frame()
    }

    fn on_offsets_changed(self: &Arc<Self>, _x: f32, _y: f32, x_step: f32, _y_step: f32,
        _x_pixels: i32, _y_pixels: i32) -> Result<(), CallbackFailure> {
        CanvasEngine::on_offsets_changed(self, x_step)
    }
}

fn is_runtime(original: &CallbackFailure) -> bool {
    native_throwable_sdk::borrowed_readout(original).map_or(false, |readout| readout.operations.runtime_exception)
}
fn round_float(value: f32) -> i32 {
    // Original Math.round float raw-exponent/significand branch; adding 0.5
    // in f32 would incorrectly round odd integral values above 2^23.
    let bits = value.to_bits() as i32;
    let exponent = (bits & 0x7f80_0000) >> 23;
    let shift = 149 - exponent;
    if shift & !0x1f == 0 {
        let mut significand = (bits & 0x007f_ffff) | 0x0080_0000;
        if bits < 0 { significand = -significand; }
        ((significand >> shift).wrapping_add(1)) >> 1
    } else { value as i32 }
}
fn runtime_or_oom(original: &CallbackFailure) -> bool {
    is_runtime(original) || native_throwable_sdk::has_catch_membership(original,
        native_throwable_sdk::CatchMembership::OutOfMemory)
}
fn original_message(original: &CallbackFailure) -> Result<Option<Vec<u16>>, CallbackFailure> {
    let throwable = native_throwable_sdk::failure_throwable(original).ok_or_else(|| original.clone())?;
    throwable.with_message(|message| message.map(<[u16]>::to_vec))
        .map_err(|_| original.clone())
}
fn log_cause(priority: i32, message: Option<&[u16]>, original: &CallbackFailure)
    -> Result<(), CallbackFailure> {
    let throwable = native_throwable_sdk::failure_throwable(original).ok_or_else(|| original.clone())?;
    native_log_output::write_failure_throwable_nullable(native_log_output::MAIN, priority,
        Some(&TAG.encode_utf16().collect::<Vec<_>>()), message, &throwable).map(|_| ())
}
fn log(priority: i32, message: &str) -> Result<(), CallbackFailure> {
    let tag = TAG.encode_utf16().collect::<Vec<_>>();
    let message = message.encode_utf16().collect::<Vec<_>>();
    if priority == 5 { native_log_output::warning_nullable(native_log_output::MAIN, Some(&tag), Some(&message)) }
    else { native_log_output::error_nullable(native_log_output::MAIN, Some(&tag), Some(&message)) }.map(|_| ())
}
fn trace_begin(name: &str) { native_trace_client::trace_begin(1 << 12, Some(name)); }
fn trace_end() { native_trace_client::trace_end(1 << 12); }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

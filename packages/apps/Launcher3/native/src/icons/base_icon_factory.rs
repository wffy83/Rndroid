// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original iconloaderlib BaseIconFactory. Raster, mask, Drawable and Picture
//! operations stay in the shared Framework owners, on the original caller.
use super::{bitmap_info::{BitmapInfo, FLAG_CLONE, FLAG_INSTANT, FLAG_WORK},
    color_extractor::ColorExtractor, fixed_scale_drawable::FixedScaleDrawable,
    icon_normalizer::IconNormalizer, icon_provider::IconProvider,
    shadow_generator::ShadowGenerator};
use crate::util::flag_op::FlagOp;
use native_application_client::InwardApplicationContext;
use native_bitmap_client::{Bitmap, Config};
use native_canvas_sdk::{Canvas, PaintFlagsDrawFilter, RasterCanvas};
use native_context_sdk::{Context, PackageManager};
use native_drawable_client::Drawable;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard};

pub const MODE_DEFAULT: i32 = 0;
pub const MODE_ALPHA: i32 = 1;
pub const MODE_WITH_SHADOW: i32 = 2;
pub const MODE_HARDWARE: i32 = 3;
pub const MODE_HARDWARE_WITH_SHADOW: i32 = 4;
const DEFAULT_WRAPPER_BACKGROUND: u32 = 0xffff_ffff;

/// Original constructor's concrete class, solely for its protected virtual.
/// This is language dispatch metadata, not an Android feature/ready flag.
pub enum FactoryClass { Base, Launcher }

pub struct IconOptions {
    pub shrink_non_adaptive: bool,
    pub instant_app: bool,
    pub clone_profile: bool,
    pub generation_mode: i32,
    pub user: Option<i32>,
    pub extracted_color: Option<i32>,
}
impl Default for IconOptions {
    fn default() -> Self { Self { shrink_non_adaptive: true, instant_app: false,
        clone_profile: false, generation_mode: MODE_WITH_SHADOW, user: None, extracted_color: None } }
}
impl IconOptions {
    pub fn with_user(mut self, user: Option<i32>) -> Self { self.user = user; self }
    pub fn with_instant_app(mut self, value: bool) -> Self { self.instant_app = value; self }
    pub fn with_shrink_non_adaptive(mut self, value: bool) -> Self { self.shrink_non_adaptive = value; self }
    pub fn with_extracted_color(mut self, value: i32) -> Self { self.extracted_color = Some(value); self }
    pub fn with_generation_mode(mut self, value: i32) -> Self { self.generation_mode = value; self }
    pub fn with_clone_profile(mut self, value: bool) -> Self { self.clone_profile = value; self }
}
pub struct BaseIconFactory {
    context: InwardApplicationContext,
    package_manager: Option<PackageManager>,
    canvas: RasterCanvas,
    icon_dpi: i32,
    icon_bitmap_size: i32,
    shape_detection: bool,
    class: FactoryClass,
    fields: Mutex<Fields>,
    user_badged: Mutex<Vec<(i32, bool)>>,
}
struct Fields {
    old_bounds: [i32; 4],
    color_extractor: ColorExtractor,
    mono_enabled: bool,
    normalizer: Option<Arc<IconNormalizer>>,
    shadow_generator: Option<Arc<ShadowGenerator>>,
    white_shadow_layer: Option<Bitmap>,
    wrapper_icon: Option<Drawable>,
    wrapper_background: u32,
}
impl BaseIconFactory {
    /// Original createIconBitmap(Bitmap), retaining decoded pixels unless the
    /// real size comparison selects the original BitmapDrawable rescale path.
    pub unsafe fn create_icon_bitmap_from_bitmap(&self, bitmap: Option<&Bitmap>)
        -> Result<Arc<BitmapInfo>, CallbackFailure> {
        let bitmap = bitmap.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bitmap = if self.icon_bitmap_size != bitmap.width()?
            || self.icon_bitmap_size != bitmap.height()? {
            let application = self.context.rooted()?;
            let view = Context::from(&application).resources_sdk_view()?;
            let drawable = Drawable::new_bitmap(view.as_ref(), Some(bitmap))?;
            unsafe { self.create_icon_bitmap(Some(&drawable), 1., MODE_DEFAULT) }?
        } else { Some(bitmap.clone()) };
        let color = lock(&self.fields).color_extractor.find_dominant_color_by_hue(
            bitmap.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        Ok(Arc::new(BitmapInfo::new(bitmap, color)?))
    }
    pub unsafe fn new(context: InwardApplicationContext, icon_dpi: i32, icon_bitmap_size: i32,
        shape_detection: bool, class: FactoryClass) -> Result<Self, CallbackFailure> {
        let user_badged = Mutex::new(Vec::new());
        let application = context.rooted()?;
        let package_manager = Context::from(&application).package_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let color_extractor = ColorExtractor::new();
        let canvas = RasterCanvas::new()?;
        let filter = PaintFlagsDrawFilter::new(4, 2)?;
        canvas.with_canvas(|canvas| canvas.set_draw_filter(Some(filter.as_draw_filter())))?;
        let value = Self { context, package_manager, canvas, icon_dpi, icon_bitmap_size,
            shape_detection, class, user_badged, fields: Mutex::new(Fields { old_bounds: [0; 4],
                color_extractor, mono_enabled: false,
                normalizer: None, shadow_generator: None, white_shadow_layer: None,
                wrapper_icon: None, wrapper_background: 0 }) };
        value.clear();
        Ok(value)
    }
    pub fn icon_dpi(&self) -> i32 { self.icon_dpi }
    pub fn icon_bitmap_size(&self) -> i32 { self.icon_bitmap_size }
    pub fn application_context(&self) -> &InwardApplicationContext { &self.context }
    pub fn clear(&self) { lock(&self.fields).wrapper_background = DEFAULT_WRAPPER_BACKGROUND; }
    pub fn close(&self) { self.clear(); }
    pub fn set_mono_enabled(&self, enabled: bool) { lock(&self.fields).mono_enabled = enabled; }
    pub fn set_wrapper_background_color(&self, color: u32) {
        lock(&self.fields).wrapper_background = if color >> 24 < 255 { DEFAULT_WRAPPER_BACKGROUND } else { color };
    }
    pub fn normalizer(&self) -> Result<Arc<IconNormalizer>, CallbackFailure> {
        if let Some(value) = lock(&self.fields).normalizer.clone() { return Ok(value); }
        let application = self.context.rooted()?;
        let value = Arc::new(IconNormalizer::new(&Context::from(&application),
            self.icon_bitmap_size, self.shape_detection)?);
        let retired = lock(&self.fields).normalizer.replace(value.clone());
        drop(retired);
        Ok(value)
    }
    pub fn shadow_generator(&self) -> Result<Arc<ShadowGenerator>, CallbackFailure> {
        if let Some(value) = lock(&self.fields).shadow_generator.clone() { return Ok(value); }
        let value = Arc::new(ShadowGenerator::new(self.icon_bitmap_size)?);
        let retired = lock(&self.fields).shadow_generator.replace(value.clone());
        drop(retired);
        Ok(value)
    }
    pub fn bitmap_flag_op(&self, options: Option<&IconOptions>) -> Result<FlagOp, CallbackFailure> {
        let mut operation = FlagOp::no_op();
        if let Some(options) = options {
            if options.instant_app { operation = operation.add_flag(FLAG_INSTANT); }
            if let Some(user) = options.user {
                let cached = {
                    let entries = lock(&self.user_badged);
                    entries.binary_search_by_key(&user, |&(id, _)| id).ok().map(|i| entries[i].1)
                };
                let badged = match cached {
                    Some(badged) => badged,
                    None => {
                        // The inward issuer contains an independent image lease.
                        let drawable = super::noop_drawable::new()?;
                        let result = self.package_manager.as_ref()
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                            .user_badged_icon(Some(&drawable), Some(user))?;
                        let badged = result.as_ref().map_or(true, |result|
                            result.as_reference().as_ptr() != drawable.as_reference().as_ptr());
                        let mut entries = lock(&self.user_badged);
                        match entries.binary_search_by_key(&user, |&(id, _)| id) {
                            Ok(index) => entries[index].1 = badged,
                            Err(index) => {
                                entries.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                                entries.insert(index, (user, badged));
                            }
                        }
                        badged
                    }
                };
                operation = operation.set_flag(FLAG_CLONE, badged && options.clone_profile);
                operation = operation.set_flag(FLAG_WORK, badged && !options.clone_profile);
            }
        }
        Ok(operation)
    }
    pub unsafe fn create_badged_icon_bitmap(&self, icon: Option<&Drawable>, options: Option<&IconOptions>)
        -> Result<Arc<BitmapInfo>, CallbackFailure> {
        let shrink = options.map_or(true, |options| options.shrink_non_adaptive);
        let mut scale = 0.;
        let icon = unsafe { self.normalize_and_wrap(icon, shrink, None, &mut scale) }?;
        let bitmap = unsafe { self.create_icon_bitmap(icon.as_ref(), scale,
            options.map_or(MODE_WITH_SHADOW, |options| options.generation_mode)) }?;
        let color = match options.and_then(|options| options.extracted_color) {
            Some(color) => color,
            None => lock(&self.fields).color_extractor.find_dominant_color_by_hue(
                bitmap.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?,
        };
        let info = Arc::new(BitmapInfo::new(bitmap, color)?);
        // The actual default/non-clock Frame icons used by this path do not
        // implement BitmapInfo.Extender. Configured clock Extenders are an
        // explicitly unpaired producer in IconProvider, not guessed here.
        if IconProvider::atleast_t()? && lock(&self.fields).mono_enabled {
            if let Some(mono) = self.monochrome_drawable(icon.as_ref())? {
                let mono = unsafe { self.create_icon_bitmap(Some(&mono), scale, MODE_ALPHA) }?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                info.set_mono_icon(mono, self)?;
            }
        }
        let operation = self.bitmap_flag_op(options)?;
        Ok(info.with_flags(&operation))
    }
    pub unsafe fn normalize_and_wrap(&self, icon: Option<&Drawable>, shrink: bool,
        mut out_bounds: Option<&mut [f32; 4]>, out_scale: &mut f32)
        -> Result<Option<Drawable>, CallbackFailure> {
        let Some(icon) = icon else { return Ok(None); };
        let mut result = icon.clone();
        let scale;
        if shrink && !icon.is_adaptive()? {
            if lock(&self.fields).wrapper_icon.is_none() {
                let application = self.context.rooted()?;
                let drawable = Context::from(&application)
                    .drawable(crate::r::ADAPTIVE_ICON_DRAWABLE_WRAPPER)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let drawable = drawable.mutate()?;
                let retired = lock(&self.fields).wrapper_icon.replace(drawable);
                drop(retired);
            }
            let wrapper = lock(&self.fields).wrapper_icon.as_ref().expect("original assigned wrapper").clone();
            // The real shared Adaptive getter performs the same class check;
            // no local generic Wrapper or cached mask substitutes for it.
            wrapper.set_bounds([0, 0, 1, 1])?;
            let mut shape = [false];
            let mut value = unsafe { self.normalizer()?.scale(icon, out_bounds.as_deref_mut(),
                Some(&wrapper.adaptive_mask()?), Some(&mut shape)) }?;
            if !shape[0] {
                let foreground = wrapper.adaptive_foreground()?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                unsafe { FixedScaleDrawable::configure(&foreground, Some(icon), value) }?;
                result = wrapper.clone();
                value = unsafe { self.normalizer()?.scale(&result, out_bounds, None, None) }?;
                let background = wrapper.adaptive_background()?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let color = lock(&self.fields).wrapper_background;
                background.set_color(color)?;
            }
            scale = value;
        } else { scale = unsafe { self.normalizer()?.scale(icon, out_bounds, None, None) }?; }
        *out_scale = scale;
        Ok(Some(result))
    }
    pub unsafe fn create_scaled_bitmap(&self, icon: Option<&Drawable>, mode: i32)
        -> Result<Option<Bitmap>, CallbackFailure> {
        let mut bounds = [0.; 4];
        let mut scale = 0.;
        let icon = unsafe { self.normalize_and_wrap(icon, true, Some(&mut bounds), &mut scale) }?;
        unsafe { self.create_icon_bitmap(icon.as_ref(), native_java_math_sdk::min_float(scale,
            ShadowGenerator::get_scale_for_bounds(bounds)), mode) }
    }
    pub unsafe fn create_icon_bitmap(&self, icon: Option<&Drawable>, scale: f32, mode: i32)
        -> Result<Option<Bitmap>, CallbackFailure> {
        let size = self.icon_bitmap_size;
        let bitmap = match mode {
            MODE_ALPHA => Bitmap::create(size, size, Some(Config::Alpha8))?,
            MODE_HARDWARE | MODE_HARDWARE_WITH_SHADOW => return super::bitmap_renderer::create_hardware_bitmap(
                size, size, |canvas| unsafe { self.draw_icon_bitmap(canvas, icon, scale, mode, None) }),
            _ => Bitmap::create(size, size, Some(Config::Argb8888))?,
        };
        if icon.is_none() { return Ok(Some(bitmap)); }
        self.canvas.with_canvas(|canvas| {
            canvas.set_bitmap(Some(&bitmap))?;
            unsafe { self.draw_icon_bitmap(canvas, icon, scale, mode, Some(&bitmap)) }?;
            // Original normal-only cleanup, not a synthetic finally.
            canvas.set_bitmap(None)
        })?;
        Ok(Some(bitmap))
    }
    unsafe fn draw_icon_bitmap(&self, canvas: &Canvas, icon: Option<&Drawable>, scale: f32,
        mode: i32, target: Option<&Bitmap>) -> Result<(), CallbackFailure> {
        let size = self.icon_bitmap_size;
        let icon = icon.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        lock(&self.fields).old_bounds = icon.bounds()?;
        if icon.is_adaptive()? {
            let offset = (native_java_math_sdk::ceil((super::shadow_generator::BLUR_FACTOR * size as f32) as f64) as i32)
                .max(native_java_math_sdk::round_float(size as f32 * (1. - scale) / 2.));
            icon.set_bounds([0, 0, size.wrapping_sub(offset).wrapping_sub(offset),
                size.wrapping_sub(offset).wrapping_sub(offset)])?;
            let saved = canvas.save()?;
            canvas.translate(offset as f32, offset as f32)?;
            if mode == MODE_WITH_SHADOW || mode == MODE_HARDWARE_WITH_SHADOW {
                unsafe { self.shadow_generator()?.add_path_shadow(&icon.adaptive_mask()?, canvas) }?;
            }
            icon.draw(canvas)?;
            canvas.restore_to_count(saved)?;
        } else {
            if let Some(bitmap) = icon.bitmap_drawable_bitmap()? {
                if bitmap.density()? == 0 {
                    let application = self.context.rooted()?;
                    let metrics = Context::from(&application).context_resources()
                        .map_err(|cause| cause.into_callback_failure())?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.display_metrics()?;
                    icon.set_target_density(&metrics)?;
                }
            }
            let mut width = size;
            let mut height = size;
            let intrinsic_width = icon.intrinsic_width()?;
            let intrinsic_height = icon.intrinsic_height()?;
            if intrinsic_width > 0 && intrinsic_height > 0 {
                let ratio = intrinsic_width as f32 / intrinsic_height as f32;
                match intrinsic_width.cmp(&intrinsic_height) {
                    std::cmp::Ordering::Greater => height = (width as f32 / ratio) as i32,
                    std::cmp::Ordering::Less => width = (height as f32 * ratio) as i32,
                    std::cmp::Ordering::Equal => {},
                }
            }
            let left = size.wrapping_sub(width) / 2;
            let top = size.wrapping_sub(height) / 2;
            icon.set_bounds([left, top, left.wrapping_add(width), top.wrapping_add(height)])?;
            canvas.save()?;
            canvas.scale_pivot(scale, scale, (size / 2) as f32, (size / 2) as f32)?;
            icon.draw(canvas)?;
            canvas.restore()?;
            if mode == MODE_WITH_SHADOW {
                if let Some(target) = target {
                    unsafe { self.shadow_generator()?.draw_shadow(target, canvas) }?;
                    canvas.save()?;
                    canvas.scale_pivot(scale, scale, (size / 2) as f32, (size / 2) as f32)?;
                    icon.draw(canvas)?;
                    canvas.restore()?;
                }
            }
        }
        // Reentrant Drawable code can overwrite this original mutable field.
        // Re-read it HERE, rather than restoring a Rust local old-bounds copy.
        let old_bounds = lock(&self.fields).old_bounds;
        icon.set_bounds(old_bounds)
    }
    pub fn white_shadow_layer(&self) -> Result<Option<Bitmap>, CallbackFailure> {
        if lock(&self.fields).white_shadow_layer.is_none() {
            let icon = { Drawable::new_adaptive(Some(&native_drawable_client::color_drawable(0xffff_ffff)?),
                None, None)? };
            let bitmap = unsafe { self.create_scaled_bitmap(Some(&icon), MODE_HARDWARE_WITH_SHADOW)? };
            let retired = std::mem::replace(&mut lock(&self.fields).white_shadow_layer, bitmap);
            drop(retired);
        }
        Ok(lock(&self.fields).white_shadow_layer.clone())
    }
    pub fn make_default_icon(&self) -> Result<Arc<BitmapInfo>, CallbackFailure> {
        let icon = native_system_resources_client::Resources::system().drawable_for_density(
            crate::r::framework::SYM_DEF_APP_ICON, self.icon_dpi, None)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { self.create_badged_icon_bitmap(Some(&icon), None) }
    }
    fn monochrome_drawable(&self, base: Option<&Drawable>) -> Result<Option<Drawable>, CallbackFailure> {
        if let Some(base) = base {
            if base.is_adaptive()? && base.adaptive_monochrome()?.is_some() {
                return Err(CallbackFailure::new(UnpairedClippedMonochrome));
            }
        }
        if matches!(self.class, FactoryClass::Launcher)
            && crate::config::feature_flags::FeatureFlags::enable_forced_mono_icon(&self.context)? {
            return Err(CallbackFailure::new(UnpairedForcedMonochrome));
        }
        Ok(None)
    }
    pub fn badge_size_for_icon_size(size: i32) -> i32 { (0.444_f32 * size as f32) as i32 }
}
#[derive(Debug)]
struct UnpairedClippedMonochrome;
impl std::fmt::Display for UnpairedClippedMonochrome {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("NativeBoundary: selected BaseIconFactory.ClippedMonoDrawable is unpaired")
    }
}
impl std::error::Error for UnpairedClippedMonochrome {}
#[derive(Debug)]
struct UnpairedForcedMonochrome;
impl std::fmt::Display for UnpairedForcedMonochrome {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("NativeBoundary: selected LauncherIcons.MonochromeIconFactory is unpaired")
    }
}
impl std::error::Error for UnpairedForcedMonochrome {}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

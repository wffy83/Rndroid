// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Selected original WallpaperColors constructors used by wallpaper restoration
//! and color extraction. This owner is linked once in the Framework artifact.

#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use native_utf16::EncodeUtf16 as _;
use crate::native_integer_hash_map::IntegerMap as IntMap;
use native_handler_runtime::CallbackFailure;
use crate::native_internal_graphics_cam::Cam;
use std::sync::Arc;
use once_cell::sync::OnceCell;

struct DarkThresholds { bright: f32, max_dark_area: f32 }
static THRESHOLDS: OnceCell<DarkThresholds> = OnceCell::new();
fn initialize() -> Result<&'static DarkThresholds, CallbackFailure> {
    THRESHOLDS.get_or_try_init(|| {
        // WallpaperColors static final values belong to this class, not a
        // per-wallpaper/service snapshot or per-extraction property reread.
        let bright = native_system_properties::get_int("persist.wallpapercolors.threshold",70)
            .map_err(CallbackFailure::new)? as f32 / 100.0;
        let max_dark_area = native_system_properties::get_int("persist.wallpapercolors.max_dark_area",5)
            .map_err(CallbackFailure::new)? as f32 / 100.0;
        Ok(DarkThresholds { bright,max_dark_area })
    })
}

/// Original flag for wallpapers which allow dark foreground text.
pub const HINT_SUPPORTS_DARK_TEXT: i32 = 1;
/// Original flag for wallpapers which allow a dark theme.
pub const HINT_SUPPORTS_DARK_THEME: i32 = 2;
/// Original flag marking bitmap-derived colors, rather than supplied live colors.
pub const HINT_FROM_BITMAP: i32 = 4;

/// The original integer color/population map retained by the population
/// constructor. The selected producers finish constructing it before publication.
// Both constructors bind primitive i32 values for the map's whole lifetime.
pub struct ColorPopulations(IntMap<i32>);
impl ColorPopulations {
    /// Original new HashMap(initialCapacity) used by the persistent reader.
    pub fn with_capacity(capacity: usize) -> Self { Self(unsafe { IntMap::with_capacity(capacity) }) }
    /// Original default HashMap constructor used by bitmap extraction.
    pub fn new() -> Self { Self(unsafe { IntMap::new() }) }
    /// Original put replaces the same key without moving its iteration position.
    pub fn put(&mut self, color: i32, count: i32) -> Result<(), CallbackFailure> {
        self.0.put(color, count).map(|_| ())
    }
    /// Original entry iteration, needed by the Parcel and persistent writers.
    pub fn entries(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        // The private map can mutate only through &mut ColorPopulations. No
        // alias or callback can structurally modify it during this &self loan.
        self.0.iter().map(|entry|entry.expect("immutable ColorPopulations iterator"))
    }
    /// Original number of distinct colors.
    pub fn len(&self) -> usize { self.0.len() }
    /// Whether the original map has no entries.
    pub fn is_empty(&self) -> bool { self.len() == 0 }
}
impl Default for ColorPopulations { fn default() -> Self { Self::new() } }

/// One original color object. Its population constructor retains the same map
/// allocation supplied by the producer, not a wallpaper-service cache/projection.
pub struct WallpaperColors {
    main: Vec<i32>, all: Arc<ColorPopulations>, hints: i32,
}
fn invalid(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
}
fn oom(_:std::collections::TryReserveError)->CallbackFailure { native_throwable_sdk::out_of_memory_failure() }
fn capacity<T>(length:usize)->Result<Vec<T>,CallbackFailure> {
    let mut values=Vec::new();values.try_reserve_exact(length).map_err(oom)?;Ok(values)
}
fn wrap_degrees(degrees: i32) -> usize {
    if degrees < 0 { (degrees % 360 + 360) as usize }
    else if degrees >= 360 { (degrees % 360) as usize } else { degrees as usize }
}
fn rounded_hue(cam: Cam) -> usize {
    // Math.round(float): floor of the promoted double value plus one-half.
    wrap_degrees((f64::from(cam.hue()) + 0.5).floor() as i32)
}
fn double_compare(left: f64, right: f64) -> std::cmp::Ordering {
    if left < right { return std::cmp::Ordering::Less; }
    if left > right { return std::cmp::Ordering::Greater; }
    // Double.compare uses canonical NaN bits and signed-long comparison, including -0.
    let bits = |value: f64| if value.is_nan() { 0x7ff8000000000000_i64 }
        else { value.to_bits() as i64 };
    bits(left).cmp(&bits(right))
}
impl WallpaperColors {
    /// Original WallpaperColors(Parcel): read the lists/map and final hints in
    /// wire order. This constructor never rescans, reranks or normalizes colors.
    pub fn read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<Arc<Self>, CallbackFailure> {
        initialize()?;
        let mut main = Vec::new();
        let mut all = ColorPopulations::new();
        let count = native_binder_death::proxy::read_int(parcel);
        for _ in 0..count {
            let color = native_binder_death::proxy::read_int(parcel);
            main.try_reserve(1).map_err(oom)?;
            main.push(color);
        }
        let count = native_binder_death::proxy::read_int(parcel);
        for _ in 0..count {
            let color = native_binder_death::proxy::read_int(parcel);
            let population = native_binder_death::proxy::read_int(parcel);
            all.put(color, population)?;
        }
        let hints = native_binder_death::proxy::read_int(parcel);
        Ok(Arc::new(Self { main, all: Arc::new(all), hints }))
    }
    /// Original Parcelable writer. Map iteration remains its original Integer
    /// HashMap order; every scalar write keeps the shared Parcel failure.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        let write = |parcel: &mut binder::binder_impl::BorrowedParcel<'_>, value| {
            native_binder_death::proxy::write_int(parcel, value)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        };
        write(parcel, self.main.len() as i32)?;
        for color in &self.main { write(parcel, *color)?; }
        write(parcel, self.all.len() as i32)?;
        for (color, population) in self.all.entries() {
            write(parcel, color)?;
            write(parcel, population)?;
        }
        write(parcel, self.hints)
    }
    /// Original constructor with three Color.valueOf ARGB values and explicit hints.
    pub fn from_primary(primary: Option<i32>, secondary: Option<i32>, tertiary: Option<i32>, hints: i32)
        -> Result<Arc<Self>, CallbackFailure> {
        initialize()?;
        let primary = primary.ok_or_else(|| invalid("Primary color should never be null."))?;
        let mut main = capacity(3)?;
        let mut all = ColorPopulations::new();
        main.push(primary); all.put(primary, 0)?;
        if let Some(secondary) = secondary { main.push(secondary); all.put(secondary, 0)?; }
        if let Some(tertiary) = tertiary {
            if secondary.is_none() { return Err(invalid(
                "tertiaryColor can't be specified when secondaryColor is null")); }
            main.push(tertiary); all.put(tertiary, 0)?;
        }
        Ok(Arc::new(Self { main, all: Arc::new(all), hints }))
    }
    /// Original population constructor: score all colors, preserve stable ties,
    /// then keep every hue-separated seed (it does not truncate the list to three).
    pub fn from_populations(all: Arc<ColorPopulations>, hints: i32) -> Result<Arc<Self>, CallbackFailure> {
        initialize()?;
        // Cam is Copy data; the two other temporary maps contain primitive f64.
        // None of their Clone implementations invokes an object callback.
        let cams = unsafe { IntMap::new() };
        for (color, _) in all.entries() {
            cams.put(color, Cam::from_int(color))?;
        }
        let mut total = 0.0_f64;
        for (_, population) in all.entries() { total += f64::from(population); }
        let mut proportions = [0.0_f64; 360];
        for (color, population) in all.entries() {
            let hue = rounded_hue(cams.get(color).expect("same input color"));
            proportions[hue] += f64::from(population) / total;
        }
        let hue_proportions = unsafe { IntMap::new() };
        for (color, _) in all.entries() {
            let hue = rounded_hue(cams.get(color).expect("same input color")) as i32;
            let mut proportion = 0.0;
            for index in hue - 15..hue + 15 { proportion += proportions[wrap_degrees(index)]; }
            hue_proportions.put(color, proportion)?;
        }
        let scores = unsafe { IntMap::new() };
        for entry in hue_proportions.iter() {
            let(color,proportion)=entry?;
            scores.put(color, f64::from(cams.get(color).expect("same input color").chroma())
                + proportion * 100.0)?;
        }
        let mut ordered = capacity(scores.len())?;
        for entry in scores.iter() { let(color,score)=entry?; ordered.push((color,score)); }
        ordered.sort_by(|left, right| double_compare(right.1, left.1));
        let mut main: Vec<i32> = capacity(ordered.len())?;
        'seed: for (color, _) in ordered {
            let hue = cams.get(color).expect("same input color").hue();
            for other in &main {
                let other = cams.get(*other).expect("selected input color").hue();
                let difference = 180.0_f32 - ((hue - other).abs() - 180.0_f32).abs();
                if difference < 15.0 { continue 'seed; }
            }
            main.push(color);
        }
        Ok(Arc::new(Self { main, all, hints }))
    }
    /// Original bitmap constructor selected by actual non-low-RAM configuration.
    /// Other configurations fail explicitly rather than substituting Celebi.
    pub fn from_bitmap(bitmap:&Arc<crate::native_bitmap::Bitmap>,dim_amount:f32)
        ->Result<Arc<Self>,CallbackFailure> {
        initialize()?;
        const AREA:i32=112*112;
        let original_area=bitmap.width().wrapping_mul(bitmap.height());
        let should_recycle=original_area>AREA;
        let selected=if should_recycle {
            let scale=(f64::from(AREA)/f64::from(original_area)).sqrt();
            let width=(f64::from(bitmap.width())*scale) as i32;
            let height=(f64::from(bitmap.height())*scale) as i32;
            bitmap.scaled(if width==0 { 1 } else { width },if height==0 { 1 } else { height })?
        } else { bitmap.clone() };
        if crate::native_activity_manager_framework::is_low_ram_device_static()? {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "WallpaperColors low-RAM Variational quantizer is not implemented")));
        }
        let count=(original_area/16).clamp(5,128) as usize;
        let palette=crate::native_internal_graphics_palette::from_bitmap(&selected,count,AREA)?;
        let mut swatches=capacity(palette.len())?;
        swatches.extend_from_slice(&palette);
        // Java's original comparator subtracts ints, including overflow. Stable
        // ties keep the original WSMeans cluster index order.
        swatches.sort_by(|a,b|b.population.wrapping_sub(a.population).cmp(&0));
        let mut all=ColorPopulations::new();
        for swatch in swatches { all.put(swatch.color,swatch.population)?; }
        // Original calculateDarkHints allocates/reads its own second int array.
        let hints=calculate_dark_hints(&selected.pixels()?,dim_amount)?;
        if should_recycle { selected.recycle(); }
        Self::from_populations(Arc::new(all),HINT_FROM_BITMAP|hints)
    }
    /// Same original main-color list, including any additional selected seeds.
    pub fn main_colors(&self) -> &[i32] { &self.main }
    /// Same original retained population-map allocation.
    pub fn all_colors(&self) -> &Arc<ColorPopulations> { &self.all }
    /// Original unnormalized hints field.
    pub fn hints(&self) -> i32 { self.hints }
}

/// Original calculateDarkHints on the getPixels output from the selected bitmap.
/// These are sRGB unpremultiplied ints, not decoder-native/F16/profile pixels.
pub fn calculate_dark_hints(pixels: &[i32], mut dim_amount: f32) -> Result<i32, CallbackFailure> {
    let thresholds = initialize()?;
    // MathUtils.constrain: Math.min(Math.max(amount, 0), 1), retaining NaN.
    if dim_amount < 0.0 { dim_amount = 0.0; }
    if dim_amount > 1.0 { dim_amount = 1.0; }
    let max_dark = (pixels.len() as f32 * thresholds.max_dark_area) as i32;
    let black = ((255.0*dim_amount) as i32).wrapping_shl(24);
    let mut dark = 0_i32;
    let mut total = 0.0;
    for pixel in pixels {
        let alpha = *pixel as u32 >> 24;
        let dimmed = crate::native_internal_graphics_color_utils::composite_colors(black,*pixel);
        let luminance = crate::native_internal_graphics_color_utils::calculate_luminance(dimmed);
        let contrast = crate::native_contrast_color_util::contrast_with_black(*pixel);
        if contrast <= 5.5 && alpha != 0 { dark = dark.wrapping_add(1); }
        total += luminance;
    }
    let mean = total / pixels.len() as f64;
    let mut hints = 0;
    if mean > f64::from(thresholds.bright) && dark <= max_dark { hints |= HINT_SUPPORTS_DARK_TEXT; }
    if mean < f64::from(0.3_f32) { hints |= HINT_SUPPORTS_DARK_THEME; }
    Ok(hints)
}

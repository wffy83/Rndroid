// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original VariationalKMeansQuantizer with its com.android.internal.ml.clustering.KMeans,
//! and Palette.Builder(Bitmap, Quantizer).generate for a caller-supplied quantizer.
//! The quantizer instance keeps its KMeans and seeded java.util.Random across calls.
use crate::native_internal_graphics_palette::Swatch;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_java_random_client::JavaRandom;
use std::{ffi::c_void, sync::{Arc, Mutex}};

struct Mean { centroid: Vec<f32>, items: Vec<usize> }

/// Original KMeans(Random(0), maxIterations, convergenceEpsilon).
struct KMeans { random: JavaRandom, max_iterations: usize, sq_convergence_epsilon: f32 }
impl KMeans {
    fn sq_distance(a: &[f32], b: &[f32]) -> f32 {
        let mut distance = 0.0_f32;
        for index in 0..a.len() { distance += (a[index] - b[index]) * (a[index] - b[index]); }
        distance
    }
    fn predict(&self, k: usize, data: &[[f32; 3]]) -> Result<Vec<Mean>, CallbackFailure> {
        if data.is_empty() {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &native_utf16::EncodeUtf16::to_utf16_vec("Data set is empty."))));
        }
        let mut means = Vec::new();
        means.try_reserve_exact(k).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for _ in 0..k {
            let mut centroid = vec![0.0_f32; 3];
            for value in centroid.iter_mut() { *value = self.random.next_float(); }
            means.push(Mean { centroid, items: Vec::new() });
        }
        for _ in 0..self.max_iterations {
            if self.step(&mut means, data)? { break; }
        }
        Ok(means)
    }
    fn step(&self, means: &mut [Mean], data: &[[f32; 3]]) -> Result<bool, CallbackFailure> {
        for mean in means.iter_mut().rev() { mean.items.clear(); }
        for index in (0..data.len()).rev() {
            let nearest = Self::nearest(&data[index], means).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            means[nearest].items.push(index);
        }
        let mut converged = true;
        for mean in means.iter_mut().rev() {
            if mean.items.is_empty() { continue; }
            let old = std::mem::replace(&mut mean.centroid, vec![0.0_f32; 3]);
            for item in &mean.items {
                for p in 0..3 { mean.centroid[p] += data[*item][p]; }
            }
            let count = mean.items.len() as f32;
            for value in mean.centroid.iter_mut() { *value /= count; }
            if Self::sq_distance(&old, &mean.centroid) > self.sq_convergence_epsilon { converged = false; }
        }
        Ok(converged)
    }
    fn nearest(point: &[f32; 3], means: &[Mean]) -> Option<usize> {
        let mut nearest = None;
        let mut nearest_distance = f32::MAX;
        for (index, mean) in means.iter().enumerate() {
            let distance = Self::sq_distance(point, &mean.centroid);
            if distance < nearest_distance { nearest = Some(index); nearest_distance = distance; }
        }
        nearest
    }
    fn score(means: &[Mean]) -> f64 {
        let mut score = 0.0_f64;
        for (i, mean) in means.iter().enumerate() {
            for (j, other) in means.iter().enumerate() {
                if i == j { continue; }
                score += f64::from(Self::sq_distance(&mean.centroid, &other.centroid)).sqrt();
            }
        }
        score
    }
}

/// Original VariationalKMeansQuantizer() with its cluster distance 0.25 and one run.
pub struct VariationalKMeansQuantizer {
    min_cluster_sq_distance: f32,
    initializations: i32,
    kmeans: KMeans,
    quantized: Option<Vec<Swatch>>,
}
impl Default for VariationalKMeansQuantizer {
    fn default() -> Self {
        Self { min_cluster_sq_distance: 0.25 * 0.25, initializations: 1,
            kmeans: KMeans { random: JavaRandom::new(0), max_iterations: 30, sq_convergence_epsilon: 0.0 },
            quantized: None }
    }
}
impl VariationalKMeansQuantizer {
    /// Original quantize(pixels, maxColors).
    pub fn quantize(&mut self, pixels: &[i32], max_colors: usize) -> Result<(), CallbackFailure> {
        let mut data = Vec::new();
        data.try_reserve_exact(pixels.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for pixel in pixels {
            let hsl = crate::native_internal_graphics_color_utils::color_to_hsl(*pixel);
            data.push([hsl[0] / 360.0, hsl[1], hsl[2]]);
        }
        let mut optimal: Option<Vec<Mean>> = None;
        let mut optimal_score = -f64::MAX;
        let mut runs = self.initializations;
        while runs > 0 {
            let means = self.kmeans.predict(max_colors, &data)?;
            let score = KMeans::score(&means);
            if optimal.is_none() || score > optimal_score { optimal_score = score; optimal = Some(means); }
            runs -= 1;
        }
        let mut means = optimal.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut i = 0;
        while i < means.len() {
            let mut j = i + 1;
            while j < means.len() {
                let distance = KMeans::sq_distance(&means[i].centroid, &means[j].centroid);
                if distance < self.min_cluster_sq_distance {
                    let removed = means.remove(j);
                    means[i].items.extend(removed.items);
                    for k in 0..3 {
                        let current = means[i].centroid[k];
                        // float += double: the sum is evaluated in double, then narrowed.
                        means[i].centroid[k] = (f64::from(current)
                            + f64::from(removed.centroid[k] - current) / 2.0) as f32;
                    }
                    // Original j-- followed by the loop's j++.
                } else { j += 1; }
            }
            i += 1;
        }
        let mut colors = Vec::new();
        for mean in &means {
            if mean.items.is_empty() { continue; }
            let color = crate::native_internal_graphics_color_utils::hsl_to_color(
                [mean.centroid[0] * 360.0, mean.centroid[1], mean.centroid[2]]);
            colors.push(Swatch { color, population: mean.items.len() as i32 });
        }
        self.quantized = Some(colors);
        Ok(())
    }
    /// Original getQuantizedColors; null before the first quantize.
    pub fn quantized_colors(&self) -> Option<&[Swatch]> { self.quantized.as_deref() }
}

type SwatchReceiver = unsafe extern "C" fn(*mut c_void, *const Swatch, usize, bool);

// API: C:com.android.internal.graphics.palette.VariationalKMeansQuantizer#<init>()
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Mutex<VariationalKMeansQuantizer>>()); }
// API: C:com.android.internal.graphics.palette.VariationalKMeansQuantizer#<init>()
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Mutex<VariationalKMeansQuantizer>>())); }
unsafe fn quantizer<'a>(value: *const Reference) -> Result<&'a Mutex<VariationalKMeansQuantizer>, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Ok(&*value.as_ptr().cast())
}
fn finished(value: Result<(), CallbackFailure>) -> *mut c_void {
    value.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original no-argument constructor.
/// # Safety
/// output is writable and adopts one owned Reference.
// API: C:com.android.internal.graphics.palette.VariationalKMeansQuantizer#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_variational_kmeans_quantizer_sdk_new(output: *mut Reference) {
    let object = Arc::new(Mutex::new(VariationalKMeansQuantizer::default()));
    output.write(unsafe { Reference::from_class_parts(Arc::into_raw(object).cast(), retain, release, REFERENCE_CLASS.identity()) });
}

/// Original quantize(int[], int) on the same instance.
/// # Safety
/// value is a live quantizer Reference; pixels borrows `length` ints.
// API: M:com.android.internal.graphics.palette.VariationalKMeansQuantizer#quantize(int[],int)
#[no_mangle]
pub unsafe extern "C" fn native_variational_kmeans_quantizer_sdk_quantize(value: *const Reference,
    pixels: *const i32, length: usize, max_colors: i32) -> *mut c_void {
    finished((|| {
        let pixels = if length == 0 { &[][..] } else { std::slice::from_raw_parts(pixels, length) };
        quantizer(value)?.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .quantize(pixels, max_colors.max(0) as usize)
    })())
}

/// Original getQuantizedColors on the same instance; null is distinct from empty.
/// # Safety
/// value is a live quantizer Reference; receive borrows the list synchronously.
// API: M:com.android.internal.graphics.palette.VariationalKMeansQuantizer#getQuantizedColors()
#[no_mangle]
pub unsafe extern "C" fn native_variational_kmeans_quantizer_sdk_quantized_colors(value: *const Reference,
    receive: SwatchReceiver, context: *mut c_void) -> *mut c_void {
    finished((|| {
        let quantizer = quantizer(value)?.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let colors = quantizer.quantized_colors();
        receive(context, colors.map_or(std::ptr::null(), <[Swatch]>::as_ptr), colors.map_or(0, <[Swatch]>::len),
            colors.is_some());
        Ok(())
    })())
}

/// Caller-implemented Palette.Quantizer: quantize then getQuantizedColors.
#[repr(C)]
pub struct QuantizerCallbacks {
    /// The implementing object.
    pub object: *const c_void,
    /// Original quantize(int[], int).
    pub quantize: unsafe extern "C" fn(*const c_void, *const i32, usize, i32) -> *mut c_void,
    /// Original getQuantizedColors, delivered to the supplied receiver.
    pub quantized_colors: unsafe extern "C" fn(*const c_void, SwatchReceiver, *mut c_void) -> *mut c_void,
}

/// Original new Palette.Builder(bitmap, quantizer).maximumColorCount(n).generate(): the
/// default 112*112 resize area, no region, then Palette(swatches) and its dominant swatch.
/// The received swatches are delivered with the dominant index (or usize::MAX).
/// # Safety
/// bitmap is a live Bitmap Reference; callbacks are valid for the synchronous call.
// API: C:com.android.internal.graphics.palette.Palette.Builder#<init>(android.graphics.Bitmap,com.android.internal.graphics.palette.Quantizer), M:com.android.internal.graphics.palette.Palette.Builder#maximumColorCount(int), M:com.android.internal.graphics.palette.Palette.Builder#generate(), M:com.android.internal.graphics.palette.Palette#getSwatches(), M:com.android.internal.graphics.palette.Palette#getDominantSwatch()
#[no_mangle]
pub unsafe extern "C" fn native_palette_sdk_generate(bitmap: *const Reference, max_colors: i32,
    quantizer: *const QuantizerCallbacks,
    receive: unsafe extern "C" fn(*mut c_void, *const Swatch, usize, usize), context: *mut c_void)
    -> *mut c_void {
    finished((|| {
        let bitmap = bitmap.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let quantizer = quantizer.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bitmap = crate::native_bitmap::Bitmap::from_borrowed_reference(bitmap)?;
        if bitmap.is_recycled() {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &native_utf16::EncodeUtf16::to_utf16_vec("Bitmap is not valid"))));
        }
        let area = 112 * 112;
        let bitmap_area = bitmap.width().wrapping_mul(bitmap.height());
        let selected = if bitmap_area > area {
            let scale = (f64::from(area) / f64::from(bitmap_area)).sqrt();
            bitmap.scaled((f64::from(bitmap.width()) * scale).ceil() as i32,
                (f64::from(bitmap.height()) * scale).ceil() as i32)?
        } else { bitmap.clone() };
        let pixels = selected.pixels()?;
        let failure = (quantizer.quantize)(quantizer.object, pixels.as_ptr(), pixels.len(), max_colors);
        if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
        if !Arc::ptr_eq(&bitmap, &selected) { selected.recycle(); }
        // API: M:com.android.internal.graphics.palette.Palette.Builder#generate()
        unsafe extern "C" fn collect(context: *mut c_void, data: *const Swatch, length: usize, present: bool) {
            *context.cast::<Option<Vec<Swatch>>>() = present.then(||
                if length == 0 { Vec::new() } else { std::slice::from_raw_parts(data, length).to_vec() });
        }
        let mut swatches: Option<Vec<Swatch>> = None;
        let failure = (quantizer.quantized_colors)(quantizer.object, collect,
            (&mut swatches as *mut Option<Vec<Swatch>>).cast());
        if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
        // Palette(List) dereferences the list in findDominantSwatch.
        let swatches = swatches.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut dominant = usize::MAX;
        let mut max_population = i32::MIN;
        for (index, swatch) in swatches.iter().enumerate() {
            if swatch.population > max_population { dominant = index; max_population = swatch.population; }
        }
        receive(context, swatches.as_ptr(), swatches.len(), dominant);
        Ok(())
    })())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

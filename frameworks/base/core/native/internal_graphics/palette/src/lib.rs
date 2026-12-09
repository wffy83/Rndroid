// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Selected Palette/Celebi color quantization. Wu/WSMeans keep their original
//! arithmetic, histogram iteration, initial centroids and seeded Random instance.
//! The low-RAM Variational path is not implemented by this selected component.

// Index-based loops preserve the original matrix/prefix-sum evaluation order.
#![allow(clippy::needless_range_loop)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_color_space::LabConnector;
use native_handler_runtime::CallbackFailure;
use crate::native_integer_hash_map::IntegerMap;
use crate::native_java_random_client::JavaRandom;

/// Original VariationalKMeansQuantizer, KMeans and quantizer-supplied Palette generation.
#[cfg(target_os = "android")]
pub mod variational;

/// Original immutable Palette.Swatch color and population.
#[repr(C)]
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Swatch {
    /// Original ARGB integer, including any zero-population centroid.
    pub color: i32,
    /// Unnormalized original cluster population.
    pub population: i32,
}

fn oom(_: std::collections::TryReserveError) -> CallbackFailure {
    native_throwable_sdk::out_of_memory_failure()
}
fn array<T: Clone>(length: usize, initial: T) -> Result<Vec<T>, CallbackFailure> {
    let mut result = Vec::new();
    result.try_reserve_exact(length).map_err(oom)?;
    result.resize(length, initial);
    Ok(result)
}
fn capacity<T>(length: usize) -> Result<Vec<T>, CallbackFailure> {
    let mut result = Vec::new();
    result.try_reserve_exact(length).map_err(oom)?;
    Ok(result)
}
fn histogram(pixels: &[i32]) -> Result<IntegerMap<i32>, CallbackFailure> {
    // V is the primitive population count; Clone has no callbacks.
    let map = unsafe { IntegerMap::new() };
    for pixel in pixels { map.increment(*pixel)?; }
    Ok(map)
}

/// Original CelebiQuantizer.quantize: Wu starting colors, then the same histogram
/// in WSMeans with two original Lab connectors. No alternate quantizer is chosen.
pub fn celebi(pixels: &[i32], color_count: usize) -> Result<Vec<Swatch>, CallbackFailure> {
    let counts = histogram(pixels)?;
    let clusters = if counts.len() <= color_count {
        let mut colors = capacity(counts.len())?;
        for entry in counts.iter() { let(color,_)=entry?; colors.push(color); }
        colors
    } else {
        let mut wu = Wu::new(&counts)?;
        wu.create_moments();
        let cubes = wu.create_boxes(color_count)?;
        wu.colors(&cubes)?
    };
    // Wu publishes its original Palette before WSMeans construction. The actual
    // Palette(List<Swatch>) constructor rejects an empty generated list here.
    if clusters.is_empty() {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"List of Swatches is not valid".to_utf16_vec())));
    }
    wsmeans(&clusters, &counts, color_count)
}

/// Original synchronous Palette.Builder(bitmap,Celebi)/resizeBitmapArea path,
/// with no region/filter or alternate quantizer. Any temporary Bitmap is recycled
/// only after quantization succeeds, before the published Swatches are returned.
pub fn from_bitmap(bitmap:&std::sync::Arc<crate::native_bitmap::Bitmap>,color_count:usize,area:i32)
    ->Result<Vec<Swatch>,CallbackFailure> {
    if bitmap.is_recycled() { return Err(native_throwable_sdk::illegal_argument_message(Some(
        &"Bitmap is not valid".to_utf16_vec()))); }
    let bitmap_area=bitmap.width().wrapping_mul(bitmap.height());
    let selected=if area>0 && bitmap_area>area {
        let scale=(f64::from(area)/f64::from(bitmap_area)).sqrt();
        bitmap.scaled((f64::from(bitmap.width())*scale).ceil() as i32,
            (f64::from(bitmap.height())*scale).ceil() as i32)?
    } else { bitmap.clone() };
    let pixels=selected.pixels()?;
    let swatches=celebi(&pixels,color_count)?;
    if !std::sync::Arc::ptr_eq(bitmap,&selected) { selected.recycle(); }
    Ok(swatches)
}

#[derive(Clone, Copy, Default)]
struct Cube { lo: [usize; 3], hi: [usize; 3], volume: usize }
struct Wu { moments: [Vec<i32>; 4], squares: Vec<f64> }
fn index(r: usize, g: usize, b: usize) -> usize {
    (r << 10) + (r << 6) + (g << 5) + r + g + b
}
fn sum_square(r: i32, g: i32, b: i32) -> i32 {
    r.wrapping_mul(r).wrapping_add(g.wrapping_mul(g)).wrapping_add(b.wrapping_mul(b))
}
fn corners(cube: Cube) -> [usize; 8] {
    let [r0, g0, b0] = cube.lo;
    let [r1, g1, b1] = cube.hi;
    [index(r1,g1,b1), index(r1,g1,b0), index(r1,g0,b1), index(r1,g0,b0),
        index(r0,g1,b1), index(r0,g1,b0), index(r0,g0,b1), index(r0,g0,b0)]
}
fn volume(cube: Cube, values: &[i32]) -> i32 {
    let p = corners(cube);
    values[p[0]].wrapping_sub(values[p[1]]).wrapping_sub(values[p[2]])
        .wrapping_add(values[p[3]]).wrapping_sub(values[p[4]])
        .wrapping_add(values[p[5]]).wrapping_add(values[p[6]]).wrapping_sub(values[p[7]])
}
fn top(cube: Cube, direction: usize, position: usize, values: &[i32]) -> i32 {
    let mut partial = cube;
    partial.hi[direction] = position;
    let p = corners(partial);
    match direction {
        0 => values[p[0]].wrapping_sub(values[p[1]]).wrapping_sub(values[p[2]]).wrapping_add(values[p[3]]),
        1 => values[p[0]].wrapping_sub(values[p[1]]).wrapping_sub(values[p[4]]).wrapping_add(values[p[5]]),
        2 => values[p[0]].wrapping_sub(values[p[2]]).wrapping_sub(values[p[4]]).wrapping_add(values[p[6]]),
        _ => unreachable!("selected Wu direction"),
    }
}
fn bottom(cube: Cube, direction: usize, values: &[i32]) -> i32 {
    top(cube, direction, cube.lo[direction], values).wrapping_neg()
}
impl Wu {
    fn new(counts: &IntegerMap<i32>) -> Result<Self, CallbackFailure> {
        let mut result = Self { moments: [array(35937, 0)?, array(35937, 0)?,
            array(35937, 0)?, array(35937, 0)?], squares: array(35937, 0.0)? };
        for entry in counts.iter() {
            let(pixel,count)=entry?;
            let r = (pixel >> 16) & 255;
            let g = (pixel >> 8) & 255;
            let b = pixel & 255;
            let i = index(((r >> 3) + 1) as usize, ((g >> 3) + 1) as usize, ((b >> 3) + 1) as usize);
            let values = [count, r.wrapping_mul(count), g.wrapping_mul(count), b.wrapping_mul(count)];
            for channel in 0..4 {
                result.moments[channel][i] = result.moments[channel][i].wrapping_add(values[channel]);
            }
            // Java multiplies/adds ints before converting the histogram moment to double.
            result.squares[i] += f64::from(count.wrapping_mul(sum_square(r, g, b)));
        }
        Ok(result)
    }
    fn create_moments(&mut self) {
        for r in 1..33 {
            let mut area = [[0_i32; 33]; 4];
            let mut area2 = [0.0; 33];
            for g in 1..33 {
                let mut line = [0_i32; 4];
                let mut line2 = 0.0;
                for b in 1..33 {
                    let i = index(r,g,b);
                    let previous = index(r-1,g,b);
                    for channel in 0..4 {
                        line[channel] = line[channel].wrapping_add(self.moments[channel][i]);
                        area[channel][b] = area[channel][b].wrapping_add(line[channel]);
                        self.moments[channel][i] = self.moments[channel][previous].wrapping_add(area[channel][b]);
                    }
                    line2 += self.squares[i];
                    area2[b] += line2;
                    self.squares[i] = self.squares[previous] + area2[b];
                }
            }
        }
    }
    fn variance(&self, cube: Cube) -> f64 {
        let r = volume(cube, &self.moments[1]);
        let g = volume(cube, &self.moments[2]);
        let b = volume(cube, &self.moments[3]);
        let p = corners(cube);
        let xx = self.squares[p[0]] - self.squares[p[1]] - self.squares[p[2]] + self.squares[p[3]]
            - self.squares[p[4]] + self.squares[p[5]] + self.squares[p[6]] - self.squares[p[7]];
        xx - f64::from(sum_square(r,g,b)) / f64::from(volume(cube, &self.moments[0]))
    }
    fn maximize(&self, cube: Cube, direction: usize, whole: [i32; 4]) -> (i32, f64) {
        let base: [i32; 4] = std::array::from_fn(|channel| bottom(cube,direction,&self.moments[channel]));
        let mut maximum = 0.0;
        let mut cut = -1;
        for i in cube.lo[direction] + 1..cube.hi[direction] {
            let mut half: [i32; 4] = std::array::from_fn(|channel|
                base[channel].wrapping_add(top(cube,direction,i,&self.moments[channel])));
            if half[0] == 0 { continue; }
            let mut value = f64::from(sum_square(half[1],half[2],half[3])) / f64::from(half[0]);
            for channel in 0..4 { half[channel] = whole[channel].wrapping_sub(half[channel]); }
            if half[0] == 0 { continue; }
            value += f64::from(sum_square(half[1],half[2],half[3])) / f64::from(half[0]);
            if value > maximum { maximum = value; cut = i as i32; }
        }
        (cut,maximum)
    }
    fn cut(&self, one: &mut Cube) -> Option<Cube> {
        let whole = std::array::from_fn(|channel| volume(*one,&self.moments[channel]));
        let candidates: [(i32,f64); 3] = std::array::from_fn(|direction| self.maximize(*one,direction,whole));
        let direction = if candidates[0].1 >= candidates[1].1 && candidates[0].1 >= candidates[2].1 {
            if candidates[0].0 < 0 { return None; }
            0
        } else if candidates[1].1 >= candidates[0].1 && candidates[1].1 >= candidates[2].1 { 1 }
            else { 2 };
        let mut two = *one;
        one.hi[direction] = candidates[direction].0 as usize;
        two.lo[direction] = one.hi[direction];
        one.volume = (one.hi[0]-one.lo[0]) * (one.hi[1]-one.lo[1]) * (one.hi[2]-one.lo[2]);
        two.volume = (two.hi[0]-two.lo[0]) * (two.hi[1]-two.lo[1]) * (two.hi[2]-two.lo[2]);
        Some(two)
    }
    fn create_boxes(&self, count: usize) -> Result<Vec<Cube>, CallbackFailure> {
        let mut cubes = array(count,Cube::default())?;
        let mut variance = array(count,0.0)?;
        cubes[0].hi = [32,32,32];
        let mut generated = 0;
        let mut next = 0;
        let mut i = 1;
        while i < count {
            if let Some(two) = self.cut(&mut cubes[next]) {
                cubes[i] = two;
                variance[next] = if cubes[next].volume > 1 { self.variance(cubes[next]) } else { 0.0 };
                variance[i] = if cubes[i].volume > 1 { self.variance(cubes[i]) } else { 0.0 };
            } else { variance[next] = 0.0; i -= 1; }
            next = 0;
            let mut value = variance[0];
            for k in 1..=i {
                if variance[k] > value { value = variance[k]; next = k; }
            }
            generated = i + 1;
            if value <= 0.0 { break; }
            i += 1;
        }
        cubes.truncate(generated);
        Ok(cubes)
    }
    fn colors(&self, cubes: &[Cube]) -> Result<Vec<i32>, CallbackFailure> {
        let mut colors = capacity(cubes.len())?;
        for cube in cubes {
            let weight = volume(*cube,&self.moments[0]);
            if weight > 0 {
                let r = volume(*cube,&self.moments[1]) / weight;
                let g = volume(*cube,&self.moments[2]) / weight;
                let b = volume(*cube,&self.moments[3]) / weight;
                colors.push((0xff000000_u32 as i32) | r.wrapping_shl(16) | g.wrapping_shl(8) | b);
            }
        }
        Ok(colors)
    }
}

struct LabPoints { rgb_to_lab: LabConnector, lab_to_rgb: LabConnector }
impl LabPoints {
    fn new() -> Result<Self, CallbackFailure> {
        let rgb_to_lab = LabConnector::new(true).map_err(|e| e.into_callback_failure())?;
        let lab_to_rgb = LabConnector::new(false).map_err(|e| e.into_callback_failure())?;
        Ok(Self { rgb_to_lab,lab_to_rgb })
    }
    fn point(&self, color: i32) -> [f32; 3] {
        self.rgb_to_lab.transform([((color >> 16) & 255) as f32 / 255.0,
            ((color >> 8) & 255) as f32 / 255.0, (color & 255) as f32 / 255.0])
    }
    fn color(&self, point: [f32; 3]) -> i32 {
        let value = self.lab_to_rgb.transform(point);
        // Color.rgb(float): float arithmetic then Java float-to-int saturation/NaN.
        (0xff000000_u32 as i32) | ((value[0]*255.0+0.5) as i32).wrapping_shl(16)
            | ((value[1]*255.0+0.5) as i32).wrapping_shl(8) | (value[2]*255.0+0.5) as i32
    }
    fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
        // The subtractions are floats, subsequently promoted to double.
        let l = f64::from(a[0]-b[0]);
        let delta_a = f64::from(a[1]-b[1]);
        let delta_b = f64::from(a[2]-b[2]);
        (l*l+delta_a*delta_a+delta_b*delta_b) as f32
    }
}
fn float_compare(a: f32, b: f32) -> std::cmp::Ordering {
    if a < b { return std::cmp::Ordering::Less; }
    if a > b { return std::cmp::Ordering::Greater; }
    let bits = |v: f32| if v.is_nan() { 0x7fc00000_i32 } else { v.to_bits() as i32 };
    bits(a).cmp(&bits(b))
}
fn wsmeans(initial: &[i32], counts: &IntegerMap<i32>, max_colors: usize)
    -> Result<Vec<Swatch>, CallbackFailure> {
    let provider = LabPoints::new()?;
    let mut clusters = capacity(initial.len())?;
    for color in initial { clusters.push(provider.point(*color)); }
    let mut pixels = capacity(counts.len())?;
    let mut points = capacity(counts.len())?;
    for entry in counts.iter() { let(color,_)=entry?;pixels.push(color); points.push(provider.point(color)); }
    // Celebi has already published/validated its nonempty Wu Palette. The
    // independent no-input-centroids WSMeans entry is not part of this caller.
    let max_colors = max_colors.min(clusters.len()).min(points.len());
    let mut indices = array(pixels.len(),0_usize)?;
    let mut populations = array(pixels.len(),0_i32)?;
    let random = JavaRandom::new(0x42688);
    for i in 0..pixels.len() {
        indices[i] = random.next_int(max_colors as i32)? as usize;
        populations[i] = counts.get(pixels[i]).expect("same histogram key");
    }
    let matrix_length = max_colors * max_colors;
    let mut distances = array(matrix_length,0.0_f32)?;
    let mut neighbors = array(matrix_length,0_usize)?;
    for _ in 0..10 {
        for i in 0..max_colors {
            for j in i+1..max_colors {
                let distance = LabPoints::distance(clusters[i],clusters[j]);
                distances[j*max_colors+i] = distance;
                distances[i*max_colors+j] = distance;
            }
        }
        for i in 0..max_colors {
            let mut ordered = capacity(max_colors)?;
            for index in 0..max_colors { ordered.push((index,distances[i*max_colors+index])); }
            ordered.sort_by(|a,b| float_compare(a.1,b.1));
            for j in 0..max_colors { neighbors[i*max_colors+j] = ordered[j].0; }
        }
        let mut moved = false;
        for i in 0..points.len() {
            let old = indices[i];
            let previous = LabPoints::distance(points[i],clusters[old]);
            let mut minimum = previous;
            let mut new = None;
            for j in 1..max_colors {
                let t = neighbors[old*max_colors+j];
                if distances[old*max_colors+t] >= 4.0 * previous { break; }
                let distance = LabPoints::distance(points[i],clusters[t]);
                if distance < minimum { minimum = distance; new = Some(t); }
            }
            if let Some(new) = new {
                let delta = (f64::from(minimum).sqrt()-f64::from(previous).sqrt()).abs() as f32;
                if delta > 3.0 { moved = true; indices[i] = new; }
            }
        }
        if !moved { break; }
        populations = array(max_colors,0_i32)?;
        let mut sums = [array(max_colors,0.0_f32)?,array(max_colors,0.0_f32)?,array(max_colors,0.0_f32)?];
        for i in 0..points.len() {
            let cluster = indices[i];
            let count = counts.get(pixels[i]).expect("same histogram key");
            populations[cluster] = populations[cluster].wrapping_add(count);
            for channel in 0..3 { sums[channel][cluster] += points[i][channel] * count as f32; }
        }
        for i in 0..max_colors {
            for channel in 0..3 { clusters[i][channel] = sums[channel][i] / populations[i] as f32; }
        }
    }
    let mut swatches = capacity(max_colors)?;
    for i in 0..max_colors {
        swatches.push(Swatch { color: provider.color(clusters[i]),population: populations[i] });
    }
    Ok(swatches)
}

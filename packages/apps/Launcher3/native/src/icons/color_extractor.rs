// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original iconloaderlib ColorExtractor. The APP retains its original scratch
//! arrays/SparseArray; Bitmap pixels and Color's HSV conversion stay in Frame.
use native_bitmap_client::Bitmap;
use native_handler_runtime::CallbackFailure;
use std::collections::BTreeMap;

const NUM_SAMPLES: i32 = 20;
pub struct ColorExtractor {
    hsv: [f32; 3],
    hue_scores: [f32; 360],
    pixels: [i32; NUM_SAMPLES as usize],
    rgb_scores: BTreeMap<i32, f32>,
}
impl ColorExtractor {
    pub fn new() -> Self {
        Self { hsv: [0.; 3], hue_scores: [0.; 360], pixels: [0; NUM_SAMPLES as usize],
            rgb_scores: BTreeMap::new() }
    }
    /// Same original per-factory, graphics-serialized mutable receiver. A
    /// failed pixel/HSV call leaves precisely the scratch prefix already set;
    /// it is not hidden behind a caller cache or converted into a default color.
    pub fn find_dominant_color_by_hue(&mut self, bitmap: &Bitmap)
        -> Result<i32, CallbackFailure> {
        let height = bitmap.height()?;
        let width = bitmap.width()?;
        let mut stride = native_java_math_sdk::sqrt(
            (height.wrapping_mul(width) / NUM_SAMPLES) as f64) as i32;
        if stride < 1 { stride = 1; }
        self.hsv.fill(0.);
        self.hue_scores.fill(0.);
        let mut high_score = -1.;
        let mut best_hue = -1;
        self.pixels.fill(0);
        let mut pixel_count = 0usize;
        let mut y = 0;
        while y < height {
            let mut x = 0;
            while x < width {
                let argb = bitmap.pixel(x, y)?;
                let alpha = (argb >> 24) & 0xff;
                if alpha >= 0x80 {
                    let rgb = argb | 0xff00_0000u32 as i32;
                    native_graphics_color_client::color_to_hsv(rgb, Some(&mut self.hsv))?;
                    let hue = self.hsv[0] as i32;
                    if (0..self.hue_scores.len() as i32).contains(&hue) {
                        if pixel_count < NUM_SAMPLES as usize {
                            self.pixels[pixel_count] = rgb;
                            pixel_count += 1;
                        }
                        let score = self.hsv[1] * self.hsv[2];
                        self.hue_scores[hue as usize] += score;
                        if self.hue_scores[hue as usize] > high_score {
                            high_score = self.hue_scores[hue as usize];
                            best_hue = hue;
                        }
                    }
                }
                x = x.wrapping_add(stride);
            }
            y = y.wrapping_add(stride);
        }
        self.rgb_scores.clear();
        let mut best_color = 0xff00_0000u32 as i32;
        high_score = -1.;
        for i in 0..pixel_count {
            let rgb = self.pixels[i];
            native_graphics_color_client::color_to_hsv(rgb, Some(&mut self.hsv))?;
            let hue = self.hsv[0] as i32;
            if hue == best_hue {
                let saturation = self.hsv[1];
                let value = self.hsv[2];
                let bucket = ((saturation * 100.) as i32).wrapping_add((value * 10000.) as i32);
                let score = saturation * value;
                let total = self.rgb_scores.get(&bucket).map_or(score, |old| *old + score);
                self.rgb_scores.insert(bucket, total);
                if total > high_score {
                    high_score = total;
                    best_color = rgb;
                }
            }
        }
        Ok(best_color)
    }
}

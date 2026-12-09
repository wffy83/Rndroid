// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ColorExtractor field initialization only. No bitmap/pixel traversal.
use std::{collections::BTreeMap, sync::Mutex};
/// Same iconloader ColorExtractor fields, originally private and zero/empty.
pub struct ColorExtractor {
    _temporary_hsv: Mutex<[f32; 3]>,
    _temporary_hue_histogram: Mutex<[f32; 360]>,
    _temporary_pixels: Mutex<[i32; 20]>,
    _temporary_rgb_scores: Mutex<BTreeMap<i32, f32>>,
}
impl ColorExtractor {
    /// Original float[3], float[360], int[NUM_SAMPLES=20], SparseArray constructor.
    /// These primitive private collections have no runtime pixel work here.
    pub fn new() -> Self {
        Self {
            _temporary_hsv: Mutex::new([0.0; 3]),
            _temporary_hue_histogram: Mutex::new([0.0; 360]),
            _temporary_pixels: Mutex::new([0; 20]),
            _temporary_rgb_scores: Mutex::new(BTreeMap::new()),
        }
    }
}
impl Default for ColorExtractor {
    fn default() -> Self {
        Self::new()
    }
}

// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

//! Original android.content.res FontScaleConverter and Factory owner.
//! Only the five original lookup tables are shared. Interpolated and out-of-range
//! converters are new allocations on every request, as in the original Factory.

#[cfg(not(native_framework_libcore))]
extern crate self as native_font_scale_converter;

use std::sync::LazyLock;
use std::cmp::Ordering;
use std::sync::Arc;

/// Original converter's source-SP and target-DP lookup table owner.
#[derive(Debug)]
pub struct FontScaleConverter {
    from_sp: Vec<f32>,
    to_dp: Vec<f32>,
}

/// Original constructor's IllegalArgumentException condition and message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidTable;

impl std::fmt::Display for InvalidTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Array lengths must match and be nonzero")
    }
}

impl std::error::Error for InvalidTable {}

impl FontScaleConverter {
    /// Takes ownership of the original table arrays. As in Java, sortedness and
    /// monotonicity are caller requirements, not additional constructor checks.
    pub fn new(from_sp: Vec<f32>, to_dp: Vec<f32>) -> Result<Self, InvalidTable> {
        if from_sp.len() != to_dp.len() || from_sp.is_empty() {
            return Err(InvalidTable);
        }
        Ok(Self { from_sp, to_dp })
    }

    /// Converts SP to DP with the original signed table interpolation.
    pub fn convert_sp_to_dp(&self, sp: f32) -> f32 {
        lookup_and_interpolate(sp, &self.from_sp, &self.to_dp)
    }

    /// Converts DP to SP with the original inverse table interpolation.
    pub fn convert_dp_to_sp(&self, dp: f32) -> f32 {
        lookup_and_interpolate(dp, &self.to_dp, &self.from_sp)
    }
}

fn lookup_and_interpolate(value: f32, source: &[f32], target: &[f32]) -> f32 {
    // Android Math.abs clears even a NaN's sign. Math.signum preserves +/-0
    // and NaN; Rust's signum would turn zero into +/-1 instead.
    let positive = f32::from_bits(value.to_bits() & 0x7fff_ffff);
    let sign = if value == 0.0 || value.is_nan() { value }
        else if value < 0.0 { -1.0 } else { 1.0 };
    let insertion = match binary_search(source, positive) {
        Ok(index) => return sign * target[index],
        Err(insertion) => insertion,
    };
    if insertion == source.len() {
        let last = source.len() - 1;
        if source[last] == 0.0 { return 0.0; }
        let factor = target[last] / source[last];
        return value * factor;
    }
    let (start_sp, start_dp) = if insertion == 0 { (0.0, 0.0) }
        else { (source[insertion - 1], target[insertion - 1]) };
    sign * constrained_map(start_dp, target[insertion], start_sp, source[insertion], positive)
}

fn float_bits(value: f32) -> i32 {
    // Float.floatToIntBits canonicalizes all NaNs for Arrays.binarySearch.
    (if value.is_nan() { 0x7fc0_0000 } else { value.to_bits() }) as i32
}

fn binary_search(values: &[f32], key: f32) -> Result<usize, usize> {
    let mut low = 0;
    let mut high = values.len();
    while low < high {
        // Same lower midpoint as Java's inclusive (low + high) >>> 1.
        let mid = low + (high - low - 1) / 2;
        let value = values[mid];
        let order = if value < key { Ordering::Less }
            else if value > key { Ordering::Greater }
            else { float_bits(value).cmp(&float_bits(key)) };
        match order {
            Ordering::Less => low = mid + 1,
            Ordering::Greater => high = mid,
            Ordering::Equal => return Ok(mid),
        }
    }
    Err(low)
}

fn lerp(start: f32, stop: f32, amount: f32) -> f32 {
    start + (stop - start) * amount
}

fn constrained_map(range_min: f32, range_max: f32, value_min: f32, value_max: f32,
    value: f32) -> f32 {
    let amount = if value_min != value_max { (value - value_min) / (value_max - value_min) }
        else { 0.0 };
    // MathUtils.constrain's comparisons preserve NaN and negative zero.
    let amount = if amount < 0.0 { 0.0 } else if amount > 1.0 { 1.0 } else { amount };
    lerp(range_min, range_max, amount)
}

const COMMON_SP: [f32; 9] = [8.0, 10.0, 12.0, 14.0, 18.0, 20.0, 24.0, 30.0, 100.0];
const KEY_MULTIPLIER: f32 = 100.0;

fn key(scale: f32) -> i32 {
    // Rust's saturating float cast matches Java narrowing: NaN -> 0,
    // infinities/overflow -> the appropriate i32 limit, otherwise truncate.
    (scale * KEY_MULTIPLIER) as i32
}

static LOOKUP_TABLES: LazyLock<[(i32, Arc<FontScaleConverter>); 5]> = LazyLock::new(|| {
    fn table(scale: f32, to_dp: [f32; 9]) -> (i32, Arc<FontScaleConverter>) {
        (key(scale), Arc::new(FontScaleConverter {
            from_sp: COMMON_SP.to_vec(), to_dp: to_dp.to_vec(),
        }))
    }
    [
        table(1.15, [9.2, 11.5, 13.8, 16.4, 19.8, 21.8, 25.2, 30.0, 100.0]),
        table(1.3, [10.4, 13.0, 15.6, 18.8, 21.6, 23.6, 26.4, 30.0, 100.0]),
        table(1.5, [12.0, 15.0, 18.0, 22.0, 24.0, 26.0, 28.0, 30.0, 100.0]),
        table(1.8, [14.4, 18.0, 21.6, 24.4, 27.6, 30.8, 32.8, 34.8, 100.0]),
        table(2.0, [16.0, 20.0, 24.0, 26.0, 30.0, 34.0, 36.0, 38.0, 100.0]),
    ]
});

/// Tests the original factory threshold for nonlinear font scaling.
pub fn is_non_linear_font_scaling_active(font_scale: f32) -> bool {
    // This tree replaces the provisional 1.05 with first table key / 100 - .02.
    let minimum_scale = LOOKUP_TABLES[0].0 as f32 / KEY_MULTIPLIER - 0.02;
    font_scale >= minimum_scale
}

/// Returns the shared exact table or an uncached converter for an active scale.
pub fn for_scale(font_scale: f32) -> Option<Arc<FontScaleConverter>> {
    if !is_non_linear_font_scaling_active(font_scale) { return None; }
    let tables = &*LOOKUP_TABLES;
    let insertion = match tables.binary_search_by_key(&key(font_scale), |entry| entry.0) {
        Ok(index) => return Some(tables[index].1.clone()),
        Err(index) => index,
    };
    if insertion == 0 || insertion == tables.len() {
        return Some(Arc::new(FontScaleConverter {
            from_sp: vec![1.0], to_dp: vec![font_scale],
        }));
    }
    let (start_key, start) = &tables[insertion - 1];
    let (end_key, end) = &tables[insertion];
    let amount = constrained_map(0.0, 1.0, *start_key as f32 / KEY_MULTIPLIER,
        *end_key as f32 / KEY_MULTIPLIER, font_scale);
    let to_dp = COMMON_SP.iter().map(|&sp| {
        let start_dp = start.convert_sp_to_dp(sp);
        let end_dp = end.convert_sp_to_dp(sp);
        lerp(start_dp, end_dp, amount)
    }).collect();
    Some(Arc::new(FontScaleConverter { from_sp: COMMON_SP.to_vec(), to_dp }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn both_ways(table: &FontScaleConverter, dp: f32, sp: f32) {
        assert!((table.convert_sp_to_dp(sp) - dp).abs() <= 0.05);
        assert!((table.convert_dp_to_sp(dp) - sp).abs() <= 0.05);
    }

    #[test]
    fn aosp_converter_samples() {
        // FontScaleConverterTest: interpolation, below/above bounds, negatives.
        let table = FontScaleConverter::new(vec![8.0, 10.0, 20.0], vec![8.0, 10.0, 20.0]).unwrap();
        for sp in [1.0, 8.0, 10.0, 30.0, 20.0, 5.0, 0.0] { both_ways(&table, sp, sp); }
        let table = FontScaleConverter::new(vec![8.0, 10.0, 30.0], vec![16.0, 20.0, 60.0]).unwrap();
        for sp in [1.0, 8.0, 10.0, 30.0, 20.0, 5.0, 0.0, 100.0, 31.0, 1000.0, 2000.0, 10000.0,
            -1.0, -8.0, -10.0, -30.0, -20.0, -5.0] { both_ways(&table, sp * 2.0, sp); }
        let table = FontScaleConverter::new(vec![2.0, 10.0, 20.0, 100.0], vec![3.0, 15.0, 30.0, 150.0]).unwrap();
        for sp in [2.0, 1.0, 8.0, 10.0, 20.0, 50.0, 5.0, 0.0] { both_ways(&table, sp * 1.5, sp); }
    }

    #[test]
    fn aosp_factory_samples() {
        // Enabled FontScaleConverterFactoryTest methods; the stale 1.1 method
        // has no @Test and conflicts with this tree's actual active threshold.
        for scale in [-1.0, 0.0, 0.85, 1.0, 1.02, 1.10] {
            assert!(!is_non_linear_font_scaling_active(scale));
            assert!(for_scale(scale).is_none());
        }
        for scale in [1.15, 1.1499999, 1.5, 2.0, 3.0] {
            assert!(is_non_linear_font_scaling_active(scale));
        }
        for (scale, small_factor) in [(2.0, 2.0), (3.0, 3.0), (1.9999, 2.0), (1.6, 1.6)] {
            let table = for_scale(scale).unwrap();
            for sp in [1.0, 8.0, 10.0, 5.0, 0.0] {
                assert!((table.convert_sp_to_dp(sp) - sp * small_factor).abs() <= 0.05);
            }
        }
        let table = for_scale(3.0).unwrap();
        both_ways(&table, 150.0, 50.0);
        both_ways(&table, 300.0, 100.0);
        let table = for_scale(1.6).unwrap();
        assert!(table.convert_sp_to_dp(20.0) < 32.0);
        assert!(table.convert_sp_to_dp(100.0) < 160.0);
        for (_, table) in LOOKUP_TABLES.iter() {
            assert_eq!(table.from_sp.len(), table.to_dp.len());
            assert!(table.from_sp.windows(2).all(|pair| pair[0] < pair[1]));
            assert!(table.to_dp.windows(2).all(|pair| pair[0] < pair[1]));
        }
    }

    #[test]
    fn numeric_boundaries_and_original_sharing() {
        assert!(matches!(FontScaleConverter::new(vec![], vec![]), Err(InvalidTable)));
        assert!(matches!(FontScaleConverter::new(vec![1.0], vec![]), Err(InvalidTable)));
        assert_eq!(InvalidTable.to_string(), "Array lengths must match and be nonzero");
        let table = for_scale(1.5).unwrap();
        for zero in [0.0f32, -0.0] {
            assert_eq!(table.convert_sp_to_dp(zero).to_bits(), zero.to_bits());
            assert_eq!(table.convert_dp_to_sp(zero).to_bits(), zero.to_bits());
        }
        for value in [f32::NAN, f32::from_bits(0xffc0_0042)] {
            assert!(table.convert_sp_to_dp(value).is_nan());
            assert!(for_scale(value).is_none());
        }
        assert_eq!(table.convert_sp_to_dp(f32::INFINITY), f32::INFINITY);
        assert_eq!(table.convert_sp_to_dp(f32::NEG_INFINITY), f32::NEG_INFINITY);
        assert!(for_scale(f32::NEG_INFINITY).is_none());
        assert!(for_scale(f32::INFINITY).unwrap().convert_sp_to_dp(0.0).is_nan());
        let with_specials = FontScaleConverter::new(vec![-0.0, 0.0], vec![f32::INFINITY, 2.0]).unwrap();
        assert_eq!(with_specials.convert_sp_to_dp(0.0).to_bits(), 0.0f32.to_bits());
        let with_nan = FontScaleConverter::new(vec![1.0, f32::NAN], vec![2.0, 3.0]).unwrap();
        assert!(with_nan.convert_sp_to_dp(f32::NAN).is_nan());
        let zero_end = FontScaleConverter::new(vec![0.0], vec![1.0]).unwrap();
        assert_eq!(zero_end.convert_sp_to_dp(-2.0).to_bits(), 0.0f32.to_bits());
        let minimum = 115.0f32 / 100.0 - 0.02;
        assert!(for_scale(f32::from_bits(minimum.to_bits() - 1)).is_none());
        assert!(for_scale(minimum).is_some());
        assert!(Arc::ptr_eq(&for_scale(1.15).unwrap(), &for_scale(1.1501).unwrap()));
        assert!(!Arc::ptr_eq(&for_scale(1.6).unwrap(), &for_scale(1.6).unwrap()));
        assert!(!Arc::ptr_eq(&for_scale(3.0).unwrap(), &for_scale(3.0).unwrap()));
    }
}

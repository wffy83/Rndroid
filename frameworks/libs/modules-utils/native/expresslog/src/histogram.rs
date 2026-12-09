// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Histogram/UniformOptions/ScaledRangeOptions for the reached Job consumers;
//! the hashing and StatsEvent producers are the same shared engines used by Counter.#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;


/// Original Histogram.BinOptions interface; implementations retain their original algorithm.
pub trait BinOptions: Send + Sync {
    /// Includes the original underflow and overflow bins.
    fn bins_count(&self) -> i32;
    /// Returns the original zero-based sample bin.
    fn bin_for_sample(&self, sample: f32) -> i32;
}

/// Original UniformOptions constructor's IllegalArgumentException cases.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UniformOptionsError {
    /// binCount < 1, checked before the range.
    NonPositiveBinCount,
    /// exclusiveMaxValue <= minValue. NaN is deliberately not rejected by this comparison.
    InvalidRange,
}
impl std::fmt::Display for UniformOptionsError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(match self {
            Self::NonPositiveBinCount => "Bin count should be positive number",
            Self::InvalidRange => "Bins range invalid (maxValue < minValue)",
        })
    }
}
impl std::error::Error for UniformOptionsError {}

/// Original immutable per-Histogram bin options, with single-precision arithmetic.
pub struct UniformOptions {
    bin_count: i32,
    min_value: f32,
    exclusive_max_value: f32,
    bin_size: f32,
}
impl UniformOptions {
    /// Adds the original underflow and overflow bins after validating in original order.
    pub fn new(bin_count: i32, min_value: f32, exclusive_max_value: f32)
        -> Result<Self, UniformOptionsError> {
        if bin_count < 1 { return Err(UniformOptionsError::NonPositiveBinCount); }
        if exclusive_max_value <= min_value { return Err(UniformOptionsError::InvalidRange); }
        Ok(Self {
            bin_count: bin_count.wrapping_add(2),
            min_value,
            exclusive_max_value,
            bin_size: (exclusive_max_value - min_value) / bin_count as f32,
        })
    }

    /// Original count includes the two implicit bins, with Java signed-int overflow.
    pub fn bins_count(&self) -> i32 { self.bin_count }

    /// Original comparisons and float-to-int conversion (including NaN -> 0).
    pub fn bin_for_sample(&self, sample: f32) -> i32 {
        if sample < self.min_value { return 0; }
        if sample >= self.exclusive_max_value { return self.bin_count.wrapping_sub(1); }
        ((sample - self.min_value) / self.bin_size + 1.0) as i32
    }
}

impl BinOptions for UniformOptions {
    fn bins_count(&self) -> i32 { UniformOptions::bins_count(self) }
    fn bin_for_sample(&self, sample: f32) -> i32 { UniformOptions::bin_for_sample(self, sample) }
}

/// Original ScaledRangeOptions constructor failures, in validation order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScaledRangeOptionsError {
    /// IllegalArgumentException: binCount < 1.
    NonPositiveBinCount,
    /// IllegalArgumentException: firstBinWidth < 1f.
    InvalidFirstBinWidth,
    /// IllegalArgumentException: scaleFactor < 1f.
    InvalidScaleFactor,
    /// NegativeArraySizeException from binCount + 1 signed-int overflow.
    NegativeArraySize,
    /// IllegalArgumentException: a calculated boundary exceeds Integer.MAX_VALUE.
    BucketTooLarge,
}
impl std::fmt::Display for ScaledRangeOptionsError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(match self {
            Self::NonPositiveBinCount => "Bin count should be positive number",
            Self::InvalidFirstBinWidth => "First bin width invalid (should be 1.f at minimum)",
            Self::InvalidScaleFactor => "Scaled factor invalid (should be 1.f at minimum)",
            Self::NegativeArraySize => "-2147483648",
            Self::BucketTooLarge => "Attempted to create a bucket larger than maxint",
        })
    }
}
impl std::error::Error for ScaledRangeOptionsError {}

/// Original long[] bin boundaries, owned by this options instance (not a shared data cache).
pub struct ScaledRangeOptions { bins: Vec<i64> }
impl ScaledRangeOptions {
    /// Preserves the float parameters promoted to double in initBins, and per-step long cast.
    pub fn new(bin_count: i32, min_value: i32, first_bin_width: f32, scale_factor: f32)
        -> Result<Self, ScaledRangeOptionsError> {
        if bin_count < 1 { return Err(ScaledRangeOptionsError::NonPositiveBinCount); }
        if first_bin_width < 1.0 { return Err(ScaledRangeOptionsError::InvalidFirstBinWidth); }
        if scale_factor < 1.0 { return Err(ScaledRangeOptionsError::InvalidScaleFactor); }
        let count = bin_count.checked_add(1)
            .ok_or(ScaledRangeOptionsError::NegativeArraySize)?;
        let mut bins = vec![0_i64; count as usize];
        bins[0] = i64::from(min_value);
        let mut last_width = f64::from(first_bin_width);
        for index in 1..bins.len() {
            let current_bin_min_value = bins[index - 1] as f64 + last_width;
            if current_bin_min_value > f64::from(i32::MAX) {
                return Err(ScaledRangeOptionsError::BucketTooLarge);
            }
            bins[index] = current_bin_min_value as i64;
            last_width *= f64::from(scale_factor);
        }
        Ok(Self { bins })
    }

    /// Original bins.length + 1, including underflow/overflow.
    pub fn bins_count(&self) -> i32 { (self.bins.len() as i32).wrapping_add(1) }

    /// Retains float boundary comparisons followed by the original float-to-long search key.
    pub fn bin_for_sample(&self, sample: f32) -> i32 {
        if sample < self.bins[0] as f32 { return 0; }
        if sample >= self.bins[self.bins.len() - 1] as f32 { return self.bins.len() as i32; }
        let sample = sample as i64;
        // Arrays.binarySearch(long[]) returns the first midpoint it matches, not the first
        // duplicate. This distinction also preserves the original permissive NaN options.
        let mut low = 0_i32;
        let mut high = self.bins.len() as i32 - 1;
        while low <= high {
            let mid = ((low as u32).wrapping_add(high as u32) >> 1) as i32;
            let value = self.bins[mid as usize];
            match value.cmp(&sample) {
                std::cmp::Ordering::Less => low = mid + 1,
                std::cmp::Ordering::Greater => high = mid - 1,
                std::cmp::Ordering::Equal => return mid + 1,
            }
        }
        // Original negative binary-search result -> Math.abs(index) - 2, then + 1.
        low
    }
}
impl BinOptions for ScaledRangeOptions {
    fn bins_count(&self) -> i32 { ScaledRangeOptions::bins_count(self) }
    fn bin_for_sample(&self, sample: f32) -> i32 { ScaledRangeOptions::bin_for_sample(self, sample) }
}

/// Original Histogram instance. Its caller retains it at the original lifetime/owner slot;
/// there is no process-global registry or copied statistics engine here.
pub struct Histogram {
    metric_id_hash: i64,
    bin_options: Box<dyn BinOptions>,
}
impl Histogram {
    /// Original constructor hashes once, after the already-evaluated bin options argument.
    pub fn new(metric_id: &str, bin_options: impl BinOptions + 'static) -> Self {
        Self::new_utf16(&metric_id.to_utf16_vec(), bin_options)
    }

    /// UTF-16 form preserves the original hash encoding for non-scalar strings as well.
    pub fn new_utf16(metric_id: &[u16], bin_options: impl BinOptions + 'static) -> Self {
        Self { metric_id_hash: super::hash_string(metric_id), bin_options: Box::new(bin_options) }
    }

    /// Histogram.logSample: bin calculation precedes StatsExpressLog atom 593 construction.
    pub fn log_sample(&self, sample: f32) {
        let bin_index = self.bin_options.bin_for_sample(sample);
        let mut event = native_stats_event_sdk::Builder::new();
    event.set_atom_id(593);
        event.write_long(self.metric_id_hash).write_long(1).write_int(bin_index);
        event.use_pooled_buffer();
        native_stats_event_sdk::write(event.build());
    }

    /// Original UID overload, with the annotation attached only to the preceding UID field.
    pub fn log_sample_with_uid(&self, uid: i32, sample: f32) {
        let bin_index = self.bin_options.bin_for_sample(sample);
        let mut event = native_stats_event_sdk::Builder::new();
    event.set_atom_id(658);
        event.write_long(self.metric_id_hash).write_long(1).write_int(bin_index).write_int(uid);
        event.add_bool_annotation(1, true);
        event.use_pooled_buffer();
        native_stats_event_sdk::write(event.build());
    }
}

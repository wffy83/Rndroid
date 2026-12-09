// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original `StorageManager.computeStorageCacheBytes` arithmetic.
//!
//! The caller obtains DeviceConfig, filesystem, and Settings values in Java evaluation order
//! from its own Context. This process-shared owner performs the one API-34 calculation for both
//! the Framework APP client and StorageManager's PackageInstaller consumer.

/// Inputs after their original live reads have completed.
#[derive(Clone, Copy)]
pub(in crate::native_storage_manager) struct StorageCacheBytesSnapshot {
    pub(in crate::native_storage_manager) threshold_percent_high: i32,
    pub(in crate::native_storage_manager) reserve_percent_high: i32,
    pub(in crate::native_storage_manager) reserve_percent_low: i32,
    pub(in crate::native_storage_manager) total_bytes: i64,
    pub(in crate::native_storage_manager) usable_bytes: i64,
    pub(in crate::native_storage_manager) threshold_low_bytes: i64,
}

fn java_math_round(value: f64) -> i64 {
    if value.is_nan() {
        0
    } else if value >= i64::MAX as f64 {
        i64::MAX
    } else if value <= i64::MIN as f64 {
        i64::MIN
    } else {
        (value + 0.5).floor() as i64
    }
}

pub(in crate::native_storage_manager) fn compute(snapshot: StorageCacheBytesSnapshot) -> i64 {
    let high_bytes = snapshot
        .total_bytes
        .wrapping_mul(i64::from(snapshot.threshold_percent_high))
        / 100;
    if snapshot.usable_bytes > high_bytes {
        return snapshot
            .total_bytes
            .wrapping_mul(i64::from(snapshot.reserve_percent_high))
            / 100;
    }
    if snapshot.usable_bytes < snapshot.threshold_low_bytes {
        return snapshot
            .total_bytes
            .wrapping_mul(i64::from(snapshot.reserve_percent_low))
            / 100;
    }
    // Preserve Java's overflowing long intermediates before conversion to double, including
    // its NaN and infinity behavior when the configured thresholds coincide.
    let delta = snapshot
        .reserve_percent_high
        .wrapping_sub(snapshot.reserve_percent_low);
    let numerator = i64::from(delta).wrapping_mul(snapshot.total_bytes);
    let denominator = high_bytes.wrapping_sub(snapshot.threshold_low_bytes);
    let slope = numerator as f64 / (100.0 * denominator as f64);
    let intercept = snapshot
        .total_bytes
        .wrapping_mul(i64::from(snapshot.reserve_percent_low)) as f64
        / 100.0
        - snapshot.threshold_low_bytes as f64 * slope;
    java_math_round(slope * snapshot.usable_bytes as f64 + intercept)
}

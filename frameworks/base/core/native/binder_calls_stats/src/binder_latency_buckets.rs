// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/BinderLatencyBuckets.java
//   Copyright (C) 2017 The Android Open Source Project

//! Complete com.android.internal.os.BinderLatencyBuckets.java, including invalid inputs.
//! Holding table: buckets / member / same mutable fixed-length int array / last object or
//! getBuckets escape. Arc clones preserve identity; the short scalar-only lock protects Rust
//! memory safety and cannot call user code. No static state, threads, callbacks, GC or ABI.
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};
/// Original threshold array, including getBuckets' mutable alias (not a defensive copy).
pub struct BinderLatencyBuckets {
    buckets: Arc<Mutex<Box<[i32]>>>,
}
impl BinderLatencyBuckets {
    /// Original constructor order: allocate bucketCount-1, store index zero, then build.
    pub fn new(
        bucket_count: i32,
        first_bucket_size: i32,
        scale: f32,
    ) -> Result<Self, CallbackFailure> {
        let length = bucket_count.wrapping_sub(1);
        if length < 0 {
            let message: Vec<u16> = length.to_string().encode_utf16().collect();
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &message,
            )));
        }
        let mut values = Vec::new();
        values
            .try_reserve_exact(length as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.resize(length as usize, 0i32);
        *values.get_mut(0).ok_or_else(|| {
            native_throwable_sdk::array_index_out_of_bounds_message(Some(
                &"length=0; index=0".encode_utf16().collect::<Vec<_>>(),
            ))
        })? = first_bucket_size;
        let mut last_target = f64::from(first_bucket_size);
        for index in 1..values.len() {
            let next_target = last_target * f64::from(scale);
            if next_target > f64::from(i32::MAX) {
                crate::native_log_output::warning(
                    crate::native_log_output::SYSTEM,
                    "BinderLatencyBuckets",
                    "Attempted to create a bucket larger than maxint",
                );
                values.truncate(index);
                break;
            }
            // Rust's float-to-int saturation/NaN->0 matches Java narrowing. The +1 is
            // Java wrapping arithmetic, including deliberately odd scales/initial values.
            let narrowed = next_target as i32;
            values[index] = if narrowed > values[index - 1] {
                narrowed
            } else {
                values[index - 1].wrapping_add(1)
            };
            last_target = next_target;
        }
        Ok(Self {
            buckets: Arc::new(Mutex::new(values.into_boxed_slice())),
        })
    }
    /// Original [min,max) assignment and Arrays.binarySearch's midpoint choice.
    pub fn sample_to_bucket(&self, sample: i32) -> usize {
        let buckets = self
            .buckets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Constructor's index-zero store must have succeeded; the fixed-size alias cannot resize.
        let length = buckets.len();
        if sample >= buckets[length - 1] {
            return length;
        }
        let mut low = 0i32;
        let mut high = length as i32 - 1;
        while low <= high {
            let mid = ((low as u32 + high as u32) >> 1) as usize;
            if buckets[mid] < sample {
                low = mid as i32 + 1;
            } else if buckets[mid] > sample {
                high = mid as i32 - 1;
            } else {
                return mid + 1;
            }
        }
        low as usize
    }
    /// Original VisibleForTesting return: aliases the same mutable fixed-length array.
    pub fn get_buckets(&self) -> Arc<Mutex<Box<[i32]>>> {
        Arc::clone(&self.buckets)
    }
}

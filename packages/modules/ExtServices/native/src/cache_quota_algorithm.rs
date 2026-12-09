// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ExtServices `CacheQuotaServiceImpl.onComputeCacheQuotaHints` algorithm.

use native_cache_quota_hint_client::CacheQuotaHint;

struct Extended {
    hint: CacheQuotaHint,
    foreground: i64,
}

fn fair_share(position: isize) -> f64 {
    (1.0 / ((position + 3) as f64).ln() - 0.285).max(0.01)
}

fn java_string_hash(value: Option<&str>) -> i32 {
    value.map_or(0, |value| {
        value.encode_utf16().fold(0i32, |hash, unit| {
            hash.wrapping_mul(31).wrapping_add(i32::from(unit))
        })
    })
}

fn java_hash_map_capacity(entries: usize) -> usize {
    let mut capacity = 16usize;
    while entries > capacity * 3 / 4 {
        capacity *= 2;
    }
    capacity
}

fn java_integer_bucket(uid: i32, capacity: usize) -> usize {
    let key = uid as u32;
    ((key ^ (key >> 16)) as usize) & (capacity - 1)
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

/// Processes one Binder-delivered request list. `reserve` must call the same Context-cached
/// StorageManager's `computeStorageCacheBytes`/storage-volume path at the original per-UUID
/// point; this algorithm never substitutes its own percentage or a private filesystem view.
pub fn compute(
    requests: Vec<Option<CacheQuotaHint>>,
    mut reserve: impl FnMut(Option<&str>) -> Result<i64, String>,
) -> Result<Vec<Option<CacheQuotaHint>>, String> {
    let mut by_uuid: Vec<(Option<String>, Vec<Extended>)> = Vec::new();
    for request in requests {
        let request = request.ok_or_else(|| {
            "CacheQuotaServiceImpl encountered a null CacheQuotaHint request".to_owned()
        })?;
        let uuid = request.volume_uuid();
        let foreground = request
            .usage_stats()
            .map_or(0, |usage| usage.total_time_in_foreground());
        let entry = if let Some(index) = by_uuid.iter().position(|(key, _)| *key == uuid) {
            &mut by_uuid[index].1
        } else {
            by_uuid.push((uuid, Vec::new()));
            &mut by_uuid.last_mut().expect("just inserted UUID group").1
        };
        entry.push(Extended {
            hint: request,
            foreground,
        });
    }
    // ArrayMap iterates signed String.hashCode order; equal-hash peers keep insertion order.
    by_uuid.sort_by_key(|(uuid, _)| java_string_hash(uuid.as_deref()));

    let mut processed = Vec::new();
    for (uuid, requests) in by_uuid {
        // Java Collectors.groupingBy merges all packages sharing a UID, retaining the first
        // CacheQuotaHint as the output representative and wrapping Java long addition.
        let mut by_uid: Vec<(i32, Extended)> = Vec::new();
        for request in requests {
            let uid = request.hint.uid();
            match by_uid.iter_mut().find(|(key, _)| *key == uid) {
                Some((_, first)) => {
                    first.foreground = first.foreground.wrapping_add(request.foreground);
                }
                None => {
                    by_uid.push((uid, request));
                }
            }
        }
        // `Collectors.groupingBy` uses a default HashMap: table buckets iterate in ascending
        // spread-hash order, retaining first insertion order within equal buckets.
        let capacity = java_hash_map_capacity(by_uid.len());
        by_uid.sort_by_key(|(uid, _)| java_integer_bucket(*uid, capacity));
        let (mut foreground, mut foreground_zero): (Vec<_>, Vec<_>) = by_uid
            .into_iter()
            .map(|(_, value)| value)
            .partition(|entry| entry.foreground != 0);
        foreground.sort_by(|left, right| right.foreground.cmp(&left.foreground));
        foreground_zero.sort_by(|left, right| right.foreground.cmp(&left.foreground));

        let sum = (0..foreground.len())
            .map(|position| fair_share(position as isize))
            .sum::<f64>();
        let reserved = reserve(uuid.as_deref())?;
        for (position, entry) in foreground.iter().enumerate() {
            let share = fair_share(position as isize) / sum;
            let quota = java_math_round(share * reserved as f64);
            processed.push(
                entry
                    .hint
                    .with_quota(quota)
                    .map_err(|error| format!("CacheQuotaHint.Builder foreground: {error:?}"))?,
            );
        }

        // Preserve the Java `size == 0` branch too: it evaluates fairShare(-1), fairShare(0),
        // divides by zero, then Math.round saturates or converts NaN exactly as Java does.
        let midpoint = foreground.len() / 2;
        let median = if foreground.len() % 2 == 0 {
            (fair_share(midpoint as isize - 1) + fair_share(midpoint as isize)) / 2.0
        } else {
            fair_share(midpoint as isize)
        };
        let median_quota = java_math_round((median / sum) * reserved as f64);
        for entry in foreground_zero {
            processed.push(
                entry
                    .hint
                    .with_quota(median_quota)
                    .map_err(|error| format!("CacheQuotaHint.Builder median: {error:?}"))?,
            );
        }
    }
    Ok(processed
        .into_iter()
        .filter(|hint| hint.quota() > 0)
        .map(Some)
        .collect())
}

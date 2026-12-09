// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Observable ordering primitives used by Package's AOSP `ArrayMap` and `ArraySet` state.

/// Exact signed `java.lang.String.hashCode()` over UTF-16 code units.
pub(crate) fn java_string_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

/// Inserts a unique string in the order exposed by `ArrayMap.valueAt`/`ArraySet.valueAt`.
///
/// Android's compact collections sort by signed hash and append a new collision at the end of
/// its hash chain. That order is observable in Role's persisted package-state fingerprint.
pub fn insert_array_order(values: &mut Vec<String>, value: String) -> bool {
    if values.iter().any(|existing| existing == &value) {
        return false;
    }
    let hash = java_string_hash(&value);
    let index = values.partition_point(|existing| java_string_hash(existing) <= hash);
    values.insert(index, value);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_signed_java_hash_and_keeps_collision_insertion_order() {
        assert_eq!(java_string_hash("Aa"), java_string_hash("BB"));
        let mut values = Vec::new();
        assert!(insert_array_order(&mut values, "Aa".to_owned()));
        assert!(insert_array_order(&mut values, "BB".to_owned()));
        assert!(!insert_array_order(&mut values, "Aa".to_owned()));
        assert_eq!(values, ["Aa", "BB"]);

        let mut reverse_collision = Vec::new();
        insert_array_order(&mut reverse_collision, "BB".to_owned());
        insert_array_order(&mut reverse_collision, "Aa".to_owned());
        assert_eq!(reverse_collision, ["BB", "Aa"]);
    }
}

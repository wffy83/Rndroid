// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/BundleMerger.java
//   Copyright (C) 2022 The Android Open Source Project

//! Original BundleMerger rules and the scalar operations used by DropBox.
use std::{fmt, sync::{Arc, Mutex}};

/// Preserve the first conflicting value.
pub const STRATEGY_FIRST: i32 = 1;
/// Select the greater Comparable value, retaining the first on equality.
pub const STRATEGY_COMPARABLE_MAX: i32 = 4;
/// Increment the first integer value and add the last, with original numeric overflow.
pub const STRATEGY_NUMBER_INCREMENT_FIRST_AND_ADD: i32 = 25;

/// Owned rules at the original Parcel-copy boundary, not a second mutable authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleSnapshot {
    /// Default rule, including unknown integers preserved by the original setter.
    pub default_strategy: i32,
    /// Key/rule overrides in original ArrayMap order; keys retain UTF-16 code units.
    pub overrides: Vec<(Vec<u16>, i32)>,
}
#[derive(Default)]
struct Rules {
    default: i32,
    // ArrayMap orders signed String hashes and preserves insertion order on collisions.
    entries: Vec<(i32, Vec<u16>, i32)>,
}

/// Shared reference to the original mutable rule object.
#[derive(Clone, Default)]
pub struct BundleMerger(Arc<Mutex<Rules>>);

impl fmt::Debug for BundleMerger {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("BundleMerger").field(&Arc::as_ptr(&self.0)).finish()
    }
}

impl PartialEq for BundleMerger {
    fn eq(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
}
impl Eq for BundleMerger {}

impl BundleMerger {
    /// Original empty rule object.
    pub fn new() -> Self { Self::default() }

    /// Original unchecked default rule setter.
    pub fn set_default_merge_strategy(&self, strategy: i32) {
        self.0.lock().unwrap().default = strategy;
    }

    /// Sets the exact key, preserving its position when replacing an override.
    pub fn set_merge_strategy(&self, key: &[u16], strategy: i32) {
        let mut rules = self.0.lock().unwrap();
        if let Some(entry) = rules.entries.iter_mut().find(|entry| entry.1 == key) {
            entry.2 = strategy;
        } else {
            let hash = key.iter().fold(0_i32, |hash, unit| {
                hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
            });
            let index = rules.entries.partition_point(|entry| entry.0 <= hash);
            rules.entries.insert(index, (hash, key.to_vec(), strategy));
        }
    }

    /// Original lookup and fallback to the current default.
    pub fn get_merge_strategy(&self, key: &[u16]) -> i32 {
        let rules = self.0.lock().unwrap();
        rules.entries.iter().find(|entry| entry.1 == key)
            .map_or(rules.default, |entry| entry.2)
    }

    /// Copies rules at the original Parcelable value boundary.
    pub fn snapshot(&self) -> RuleSnapshot {
        let rules = self.0.lock().unwrap();
        RuleSnapshot {
            default_strategy: rules.default,
            overrides: rules.entries.iter().map(|(_, key, strategy)| (key.clone(), *strategy)).collect(),
        }
    }

    /// Original rules copied at the Native Binder value boundary, not at toBundle construction.
    /// The narrow payload contains only this owner's default and key/rule pairs, not a Bundle.
    pub fn to_wire(&self) -> Result<Vec<u8>, &'static str> {
        let snapshot = self.snapshot();
        let mut bytes = snapshot.default_strategy.to_le_bytes().to_vec();
        let count = i32::try_from(snapshot.overrides.len()).map_err(|_| "too many merger rules")?;
        bytes.extend_from_slice(&count.to_le_bytes());
        for (key, rule) in snapshot.overrides {
            let length = i32::try_from(key.len()).map_err(|_| "merger key too long")?;
            bytes.extend_from_slice(&length.to_le_bytes());
            for unit in key {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            bytes.extend_from_slice(&rule.to_le_bytes());
        }
        Ok(bytes)
    }
    /// Reconstructs the original receiving-side rules object, preserving unchecked rule values.
    pub fn from_wire(mut bytes: &[u8]) -> Result<Self, &'static str> {
        fn integer(bytes: &mut &[u8]) -> Result<i32, &'static str> {
            if bytes.len() < 4 {
                return Err("truncated merger rules");
            }
            let value = i32::from_le_bytes(bytes[..4].try_into().unwrap());
            *bytes = &bytes[4..];
            Ok(value)
        }
        let default = integer(&mut bytes)?;
        let count =
            usize::try_from(integer(&mut bytes)?).map_err(|_| "negative merger rule count")?;
        if count > bytes.len() / 8 {
            return Err("truncated merger rules");
        }
        let merger = Self::new();
        merger.set_default_merge_strategy(default);
        for _ in 0..count {
            let length =
                usize::try_from(integer(&mut bytes)?).map_err(|_| "negative merger key length")?;
            if length > bytes.len() / 2 {
                return Err("truncated merger key");
            }
            let key = bytes[..length * 2]
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect::<Vec<_>>();
            bytes = &bytes[length * 2..];
            let strategy = integer(&mut bytes)?;
            merger.set_merge_strategy(&key, strategy);
        }
        if !bytes.is_empty() {
            return Err("trailing merger rules data");
        }
        Ok(merger)
    }
}

/// Only the scalar field types reached by DropBox's entry-added payload.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Scalar {
    /// Original nullable field value, distinct from an absent key in a payload schema.
    Null,
    /// Original Integer value.
    Int(i32),
    /// Original Long value, never coerced to Integer.
    Long(i64),
    /// Original String code units, including unpaired surrogates.
    String(Vec<u16>),
}
/// Original static merge failure, left to the original caller's exception boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MergeError {
    /// First and last have different non-null types.
    InconsistentTypes,
    /// No such merge strategy.
    UnsupportedStrategy,
    /// Known strategy cannot operate on this value type.
    InvalidType,
}
/// Original merge order and error categories for the reached scalar types.
pub fn merge(strategy: i32, first: &Scalar, last: &Scalar) -> Result<Scalar, MergeError> {
    let order = match (first, last) {
        (Scalar::Null, _) => return Ok(last.clone()),
        (_, Scalar::Null) => return Ok(first.clone()),
        (Scalar::Int(a), Scalar::Int(b)) => a.cmp(b),
        (Scalar::Long(a), Scalar::Long(b)) => a.cmp(b),
        (Scalar::String(a), Scalar::String(b)) => a.cmp(b),
        _ => return Err(MergeError::InconsistentTypes),
    };
    match strategy {
        0 => Ok(if order.is_eq() { first.clone() } else { Scalar::Null }),
        1 => Ok(first.clone()),
        2 => Ok(last.clone()),
        3 => Ok(if order.is_lt() { first } else { last }.clone()),
        4 => Ok(if order.is_ge() { first } else { last }.clone()),
        10 | 20 | 25 => {
            let combine = |a: i64, b: i64| match strategy {
                10 => a.wrapping_add(b),
                20 => a.wrapping_add(1),
                _ => a.wrapping_add(1).wrapping_add(b),
            };
            match (first, last) {
                (Scalar::Int(a), Scalar::Int(b)) => Ok(Scalar::Int(combine(i64::from(*a), i64::from(*b)) as i32)),
                (Scalar::Long(a), Scalar::Long(b)) => Ok(Scalar::Long(combine(*a, *b))),
                _ => Err(MergeError::InvalidType),
            }
        }
        30 | 40 | 50 | 60 => Err(MergeError::InvalidType),
        _ => Err(MergeError::UnsupportedStrategy),
    }
}

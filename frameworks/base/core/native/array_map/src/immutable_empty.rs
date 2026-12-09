// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Zero-state borrowed Native value adapter for the immutable empty map.
//! This immutable Native empty value does not model a Java singleton Object.

/// No mutable storage or second Android empty-map instance is allocated here.
#[derive(Clone)]
pub struct ImmutableEmptyMap;
/// Original allocArrays failure fact, not a new allocation or transport status.
pub struct ImmutableGrowth;
impl ImmutableGrowth {
    /// Original UnsupportedOperationException message at immutable allocArrays.
    pub fn message(&self) -> &'static [u16] {
        &[
            65, 114, 114, 97, 121, 77, 97, 112, 32, 105, 115, 32, 105, 109, 109, 117, 116, 97, 98,
            108, 101,
        ]
    }
}
/// Borrows the empty Native value facade; Android callers use the original owner.
pub fn immutable_empty() -> ImmutableEmptyMap {
    ImmutableEmptyMap
}
impl ImmutableEmptyMap {
    /// This immutable value facade always has zero entries.
    pub fn len(&self) -> usize {
        0
    }
    /// Original size == 0.
    pub fn is_empty(&self) -> bool {
        true
    }
    /// Original ensureCapacity skips allocArrays when no positive capacity is requested.
    pub fn ensure_capacity(&self, minimum: usize) -> Result<(), ImmutableGrowth> {
        if minimum > 0 {
            Err(ImmutableGrowth)
        } else {
            Ok(())
        }
    }
    /// Original put of any key requires allocArrays on this same zero-capacity map.
    pub fn reject_growth(&self) -> ImmutableGrowth {
        ImmutableGrowth
    }
}

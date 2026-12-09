// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/RingBufferIndices.java
//   Copyright (C) 2016 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/util/RingBufferIndices.java.
/// Original scalar fields; there are no reference fields or GC dependencies.
pub struct RingBufferIndices { capacity: i32, start: i32, size: i32 }
impl RingBufferIndices {
    /// The Java constructor does not validate capacity; preserve that fact.
    pub fn new(capacity: i32) -> Self { Self { capacity, start: 0, size: 0 } }
    /// Returns the next physical slot, evicting the oldest slot once full.
    pub fn add(&mut self) -> i32 {
        if self.size < self.capacity {
            let pos = self.size;
            self.size = self.size.wrapping_add(1);
            return pos;
        }
        let pos = self.start;
        self.start = self.start.wrapping_add(1);
        if self.start == self.capacity { self.start = 0; }
        pos
    }
    /// Forgets the logical contents without changing capacity.
    pub fn clear(&mut self) { self.start = 0; self.size = 0; }
    /// Returns the original logical occupancy.
    pub fn size(&self) -> i32 { self.size }
    /// Maps a logical position using the original one-subtraction wrap rule.
    pub fn index_of(&self, pos: i32) -> i32 {
        let index = self.start.wrapping_add(pos);
        if index >= self.capacity { index.wrapping_sub(self.capacity) } else { index }
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Insets.java
// Copyright (C) 2006 The Android Open Source Project

//! Original immutable Insets and the one shared NONE. Native signatures can
//! fold its four numeric fields, but returned object references retain identity.

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_insets;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;

use once_cell::sync::Lazy;
use std::sync::Arc;
pub mod sdk;

#[derive(Debug, PartialEq, Eq)]
/// Original immutable four-sided Insets value.
pub struct Insets {
    /// Original left inset.
    pub left: i32,
    /// Original top inset.
    pub top: i32,
    /// Original right inset.
    pub right: i32,
    /// Original bottom inset.
    pub bottom: i32,
}
static NONE: Lazy<Arc<Insets>> = Lazy::new(|| Arc::new(Insets {
    left: 0, top: 0, right: 0, bottom: 0,
}));
impl Insets {
    /// Retains the one original shared zero-valued NONE instance.
    pub fn none() -> Arc<Self> { NONE.clone() }
    /// Original factory: all-zero values return that shared NONE instance.
    pub fn of(left: i32, top: i32, right: i32, bottom: i32) -> Arc<Self> {
        if [left, top, right, bottom] == [0; 4] { return Self::none(); }
        Arc::new(Self { left, top, right, bottom })
    }
    /// The same four-value factory, with no new inset object authority.
    pub fn of_array(values: [i32; 4]) -> Arc<Self> {
        let [left, top, right, bottom] = values;
        Self::of(left, top, right, bottom)
    }
    /// Original nullable Rect factory; null returns the shared NONE.
    pub fn of_rect(rect: Option<crate::native_rect::Rect>) -> Arc<Self> {
        rect.map_or_else(Self::none, |rect| Self::of(rect.left, rect.top, rect.right, rect.bottom))
    }
    /// Creates the original independent mutable Rect containing these four values.
    pub fn to_rect(&self) -> crate::native_rect::Rect {
        crate::native_rect::Rect { left: self.left, top: self.top, right: self.right, bottom: self.bottom }
    }
    /// Returns the immutable values in left, top, right, bottom order.
    pub fn values(&self) -> [i32; 4] { [self.left, self.top, self.right, self.bottom] }
    /// Original component-wise Java int addition, including overflow.
    pub fn add(a: &Self, b: &Self) -> Arc<Self> {
        Self::of(a.left.wrapping_add(b.left), a.top.wrapping_add(b.top),
            a.right.wrapping_add(b.right), a.bottom.wrapping_add(b.bottom))
    }
    /// Original component-wise Java int subtraction, including overflow.
    pub fn subtract(a: &Self, b: &Self) -> Arc<Self> {
        Self::of(a.left.wrapping_sub(b.left), a.top.wrapping_sub(b.top),
            a.right.wrapping_sub(b.right), a.bottom.wrapping_sub(b.bottom))
    }
    /// Original component-wise maximum, through the same shared-NONE factory.
    pub fn max(a: &Self, b: &Self) -> Arc<Self> {
        Self::of(a.left.max(b.left), a.top.max(b.top), a.right.max(b.right), a.bottom.max(b.bottom))
    }
    /// Original component-wise minimum, through the same shared-NONE factory.
    pub fn min(a: &Self, b: &Self) -> Arc<Self> {
        Self::of(a.left.min(b.left), a.top.min(b.top), a.right.min(b.right), a.bottom.min(b.bottom))
    }
    /// Original ordered 31-fold Java int hash, including overflow.
    pub fn hash_code(&self) -> i32 {
        self.left.wrapping_mul(31).wrapping_add(self.top).wrapping_mul(31)
            .wrapping_add(self.right).wrapping_mul(31).wrapping_add(self.bottom)
    }
}
impl std::fmt::Display for Insets {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Insets{{left={}, top={}, right={}, bottom={}}}",
            self.left, self.top, self.right, self.bottom)
    }
}

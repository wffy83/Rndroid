// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The reached `android.graphics.Point` value used by WMS display construction.

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_point_client;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_point_sdk;

mod constructors;

/// Same canonical mutable Point object's original API loans.
pub mod object_loan;

/// A separately owned mutable integer point. This is a value projection of the
/// original two public fields, not a display size or density authority.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Point {
    /// Horizontal coordinate.
    pub x: i32,
    /// Vertical coordinate.
    pub y: i32,
}

impl Point {
    /// Matches `new Point(x, y)`; `Point::default()` matches the no-arg ctor.
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// Matches the two-field `set(x, y)` mutation without changing identity.
    pub fn set(&mut self, x: i32, y: i32) {
        self.x = x;
        self.y = y;
    }
}

// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original android.view.MagnificationSpec's mutable three-field value. The
//! WindowContainer and DisplayContent retain the same object, not scalar copies.
//! Its Parcel transport is not implemented by this window-consumer slice.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::sync::atomic::{AtomicU32, Ordering};

/// One original MagnificationSpec allocation. The fields are not Java volatile;
/// Android owner monitors still provide the original cross-owner synchronization.
pub struct MagnificationSpec {
    scale: AtomicU32,
    offset_x: AtomicU32,
    offset_y: AtomicU32,
}

impl Default for MagnificationSpec {
    fn default() -> Self {
        Self { scale: AtomicU32::new(1.0_f32.to_bits()),
            offset_x: AtomicU32::new(0.0_f32.to_bits()),
            offset_y: AtomicU32::new(0.0_f32.to_bits()) }
    }
}

impl MagnificationSpec {
    /// Reads the original scaling field at the consumer's dereference point.
    pub fn scale(&self) -> f32 { f32::from_bits(self.scale.load(Ordering::Relaxed)) }
    /// Reads the original horizontal offset field.
    pub fn offset_x(&self) -> f32 { f32::from_bits(self.offset_x.load(Ordering::Relaxed)) }
    /// Reads the original vertical offset field.
    pub fn offset_y(&self) -> f32 { f32::from_bits(self.offset_y.load(Ordering::Relaxed)) }
    /// Original public field assignment, without initialize's argument check.
    pub fn set_scale(&self, scale: f32) { self.scale.store(scale.to_bits(), Ordering::Relaxed); }
    /// Original public field assignment.
    pub fn set_offset_x(&self, offset: f32) { self.offset_x.store(offset.to_bits(), Ordering::Relaxed); }
    /// Original public field assignment.
    pub fn set_offset_y(&self, offset: f32) { self.offset_y.store(offset.to_bits(), Ordering::Relaxed); }

    /// Checks scale before committing the original fields in Java order. NaN
    /// passes the original less-than check; no additional finite-value gate exists.
    pub fn initialize(&self, scale: f32, offset_x: f32, offset_y: f32)
        -> Result<(), CallbackFailure> {
        if scale < 1.0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Scale must be greater than or equal to one!".to_utf16_vec())));
        }
        self.set_scale(scale);
        self.set_offset_x(offset_x);
        self.set_offset_y(offset_y);
        Ok(())
    }
    /// Original exact float comparisons, not tolerance-based equality.
    pub fn is_nop(&self) -> bool {
        self.scale() == 1.0 && self.offset_x() == 0.0 && self.offset_y() == 0.0
    }
    /// Resets the same three fields in the original order.
    pub fn clear(&self) {
        self.set_scale(1.0);
        self.set_offset_x(0.0);
        self.set_offset_y(0.0);
    }
    /// Copies each field from the actual other object at its original read point.
    pub fn set_to(&self, other: &Self) {
        self.set_scale(other.scale());
        self.set_offset_x(other.offset_x());
        self.set_offset_y(other.offset_y());
    }
}

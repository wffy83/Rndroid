// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/graphics/java/android/graphics/drawable/TransitionDrawable.java
//   Copyright (C) 2008 The Android Open Source Project

//! Safe SDK for the original TransitionDrawable.
use super::*;

extern "C" {
    fn native_transition_drawable_sdk_new(
        layers: *const *const Reference, length: usize, present: bool,
        output: *mut class_abi::DrawableValue,
    ) -> *mut c_void;
    fn native_transition_drawable_sdk_operation(
        source: *const Reference, operation: u32, value: i32, output: *mut bool,
    ) -> *mut c_void;
}

/// A retained Drawable of the original TransitionDrawable class.
#[derive(Clone)]
pub struct TransitionDrawable(Drawable);

impl TryFrom<Drawable> for TransitionDrawable {
    type Error = CallbackFailure;

    fn try_from(drawable: Drawable) -> Result<Self, Self::Error> {
        if unsafe { drawable.instance_of(3)? } {
            Ok(Self(drawable))
        } else {
            Err(native_throwable_sdk::class_cast_message(None))
        }
    }
}

impl TransitionDrawable {
    /// Constructs a transition using the original nullable array and child objects.
    pub fn new(layers: Option<&[Option<&Drawable>]>) -> Result<Self, CallbackFailure> {
        super::layer_constructor::new_drawable_with_layers(layers, native_transition_drawable_sdk_new)
            .map(Self)
    }

    /// The same object for inherited Drawable and LayerDrawable APIs.
    pub fn drawable(&self) -> &Drawable { &self.0 }

    /// Starts the fade on the next draw.
    pub fn start_transition(&self, duration: i32) -> Result<(), CallbackFailure> {
        self.control(0, duration)
    }

    /// Immediately restores the first layer.
    pub fn reset_transition(&self) -> Result<(), CallbackFailure> { self.control(1, 0) }

    /// Reverses the fade using the original current alpha and duration.
    pub fn reverse_transition(&self, duration: i32) -> Result<(), CallbackFailure> {
        self.control(2, duration)
    }

    /// Fades the first layer out while fading the second one in.
    pub fn set_cross_fade_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.control(3, i32::from(enabled))
    }

    /// Returns the instance's cross-fade setting.
    pub fn is_cross_fade_enabled(&self) -> Result<bool, CallbackFailure> {
        let mut output = false;
        unsafe { check(native_transition_drawable_sdk_operation(self.0.as_reference(), 4, 0, &mut output))?; }
        Ok(output)
    }

    fn control(&self, operation: u32, value: i32) -> Result<(), CallbackFailure> {
        unsafe {
            check(native_transition_drawable_sdk_operation(
                self.0.as_reference(), operation, value, std::ptr::null_mut(),
            ))
        }
    }
}

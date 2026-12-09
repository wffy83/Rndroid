// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/animation/AnimationHandler.java
// Copyright (C) 2015 The Android Open Source Project

//! AnimationHandler's original per-thread instance and Choreographer timing callbacks.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_animation_handler;
#[cfg(not(native_framework_libcore))]
extern crate native_choreographer;

use std::{cell::RefCell, sync::Arc};
mod instance;
pub use instance::{AnimationFrameCallback, AnimationHandler, AutoCancelKey, ObjectAnimatorCallback};
thread_local! {
    // One original sAnimatorHandler slot. Independent new/SF handlers are not installed here.
    static ANIMATOR_HANDLER: RefCell<Option<Arc<AnimationHandler>>> = const { RefCell::new(None) };
}

impl AnimationHandler {
    /// Original getInstance constructs once on this actual Looper thread. Construction
    /// failure leaves the TLS slot null; no borrowed TLS/field guard crosses construction.
    pub fn get_instance() -> Result<Arc<Self>, native_handler_runtime::CallbackFailure> {
        ANIMATOR_HANDLER.with(|slot| {
            if let Some(handler) = slot.borrow().as_ref().cloned() { return Ok(handler); }
            let handler = Self::new()?;
            *slot.borrow_mut() = Some(handler.clone());
            Ok(handler)
        })
    }
}

/// Original getAnimationCount: no getInstance, frame source or thread initialization.
pub(crate) fn native_animation_handler_animation_count() -> i32 {
    ANIMATOR_HANDLER.with(|slot| match slot.borrow().as_ref() {
        None => 0,
        Some(handler) => handler.animation_count(),
    })
}

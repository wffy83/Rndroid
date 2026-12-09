// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Thin view of the Framework CrossWindowBlurListeners static property.

extern "C" {
    fn native_cross_window_blur_supported() -> bool;
}

/// Reads the process-shared, lazily initialized `CROSS_WINDOW_BLUR_SUPPORTED` field.
pub fn cross_window_blur_supported() -> bool {
    unsafe { native_cross_window_blur_supported() }
}

#[path="listeners_client.rs"] mod original_listeners;
pub use original_listeners::{CrossWindowBlurListeners,Listener,ListenerIdentity};


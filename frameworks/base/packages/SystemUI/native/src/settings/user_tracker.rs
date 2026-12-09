// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original injected UserTracker interface consumed by ImageWallpaper.
//! The configured provider is UserTrackerImpl, including its original context,
//! profile, broadcast and user-switch registrations; an ID-only implementation
//! is not a substitute for that provider.
use native_handler_runtime::CallbackFailure;

/// The original current-user field getter. The implementation's initialization
/// and callback owners are not moved into its ImageWallpaper consumer.
pub trait UserTracker: Send + Sync {
    fn user_id(&self) -> Result<i32, CallbackFailure>;
}

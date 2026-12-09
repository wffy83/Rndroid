// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/infra/AndroidFuture.java
// Copyright (C) 2019 The Android Open Source Project

//! AndroidFuture's original process-shared default timeout Handler, not a new scheduling owner.

use native_handler_runtime::{Handler, Looper};
use std::sync::Mutex;

static MAIN_HANDLER: Mutex<Option<Handler>> = Mutex::new(None);

#[cfg(target_os = "android")]
mod owner;
#[cfg(target_os = "android")]
pub use owner::{AndroidFuture, exceptional, failure};
#[cfg(target_os = "android")]
pub use crate::native_completable_future::stage::{Exceptional, Outcome, Stage};

pub(crate) fn get_main_handler() -> Option<Handler> {
    let mut slot = MAIN_HANDLER.lock().unwrap_or_else(|error| error.into_inner());
    if slot.is_none() { *slot = Looper::main_handler(); }
    slot.clone()
}

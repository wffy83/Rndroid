// Copyright (C) 2010, 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original CoreLibart CloseGuard, its process-wide reporter, and its optional tracker.
#![allow(missing_docs)]

#[cfg(not(native_core_libart_image))]
extern crate self as native_close_guard;

mod guard;
pub use guard::{
    get_reporter, get_tracker, is_enabled, set_enabled, set_reporter, set_tracker,
    AllocationSite, CloseGuard, Error, ReportFailure, Reporter, Tracker,
};
pub use crate::native_close_guard_abi::{Closer, Failure};

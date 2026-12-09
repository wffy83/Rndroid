// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/logging/MetricsLogger.java
// Copyright (C) 2015 The Android Open Source Project

//! Stateless view of Framework's process-shared MetricsLogger owner.

// The original class state, constructors and operations stay in one Rust dylib. This crate
// defines no copied owner implementation, singleton, opaque handle or internal C ABI.
pub use crate::native_metrics_logger::{LogMaker, LogValue, MetricsLogError, MetricsLogger};

/// Projects the original owned Throwable leaf into the actual consumer's Thread error carrier.
/// The same owner context, release/printing operations and readout survive without recapture.
pub fn into_uncaught(error: MetricsLogError) -> native_thread_abi::UncaughtFailure {
    let original = error.into_throwable();
    native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure {
            payload: original.context,
            destroy: original.release,
            describe: original.describe,
        },
        thread_death: original.readout.operations.thread_death,
        print_stack: original.print_stack,
        readout: original.readout,
    }
}

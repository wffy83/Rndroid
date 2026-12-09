// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/animation/Animator.java
// Copyright (C) 2010 The Android Open Source Project

//! Original Animator class state and its actual pause/resume subclass calls.
//! This internal crate introduces no artifact, timer, requestor or callback state.

#[cfg(not(native_framework_libcore))]
extern crate self as native_animator;

use native_application_abi::SourceLease;
use native_handler_runtime::CallbackFailure;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};

// Animator.java72, shared by every AnimationHandler in the same Framework.
static BACKGROUND_PAUSE_DELAY: AtomicI64 = AtomicI64::new(1000);

/// Original Animator.getBackgroundPauseDelay, without a Handler-local copy.
pub fn background_pause_delay() -> i64 { BACKGROUND_PAUSE_DELAY.load(Relaxed) }

/// Original assignment accepts every long value; Choreographer owns delay handling.
pub fn set_background_pause_delay(value: i64) { BACKGROUND_PAUSE_DELAY.store(value, Relaxed); }

/// Actual Animator subclass operations reached by AnimationHandler's pauser.
/// The same enclosing callback allocation/source is retained during each call.
pub trait Animator: Send + Sync {
    /// Original virtual cancel on the SAME re-read complete Animator subclass.
    fn cancel(&self) -> Result<(), CallbackFailure>;
    /// Original getTotalDuration; -1 means DURATION_INFINITE.
    fn total_duration(&self) -> Result<i64, CallbackFailure>;
    /// Original shared mPaused field, not the Handler's requestor state.
    fn is_paused(&self) -> bool;
    /// Original virtual pause; it executes synchronously on this animation owner.
    fn pause(&self) -> Result<(), CallbackFailure>;
    /// Original virtual resume. The source is the same registered callback's
    /// complete component/image lease, retained when a timing pulse is re-added.
    fn resume(&self, source: Option<&SourceLease>) -> Result<(), CallbackFailure>;
}

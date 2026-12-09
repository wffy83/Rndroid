// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original OneHandedTransitionCallback; these are the original default bodies.
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

/// The original organizer's same mutable Rect allocation. Callback arguments
/// retain this object, not a snapshot of its four coordinates. This is a local
/// Shell field representation, never an APP-to-Frame ABI or Parcelable copy.
pub type TransitionBounds = Arc<Mutex<[i32; 4]>>;

/// Same Shell callback object, not a copied transition owner or foreign table.
pub trait OneHandedTransitionCallback: Send + Sync {
    /// Original empty onStartTransition default.
    fn on_start_transition(&self, _entering: bool) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original empty onStartFinished default.
    fn on_start_finished(&self, _bounds: TransitionBounds) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original empty onStopFinished default.
    fn on_stop_finished(&self, _bounds: TransitionBounds) -> Result<(), CallbackFailure> { Ok(()) }
}


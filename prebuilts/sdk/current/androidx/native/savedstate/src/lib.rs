// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original androidx.savedstate 1.3.0-alpha01, linked once with its APK AAR owner.
//! Selected entry is ComposeInitializer's genuine performRestore(null). No
//! reflection/class-loader reconstruction or nonnull Bundle restoration is claimed.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod controller;
mod owner;
mod recreator;
mod registry;
pub mod view_tree;

pub use controller::SavedStateRegistryController;
pub use owner::SavedStateRegistryOwner;
pub use registry::{SavedStateProvider, SavedStateRegistry};

use native_handler_runtime::CallbackFailure;
fn illegal_state(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(Some(&message.to_utf16_vec()))
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(Unpaired(message))
}
#[derive(Debug)]
struct Unpaired(&'static str);
impl std::fmt::Display for Unpaired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "NativeBoundary: {}", self.0)
    }
}
impl std::error::Error for Unpaired {}
fn lock<T>(value: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

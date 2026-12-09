// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::UncaughtFailure;

/// Original wrapper exception; preserves its owner, cause chain and captured stack.
pub struct WaitError(pub(super) Option<UncaughtFailure>);
impl WaitError {
    /// Transfers this original exception to the next error boundary.
    pub fn into_uncaught(mut self) -> UncaughtFailure { self.0.take().unwrap() }
}
impl Drop for WaitError {
    fn drop(&mut self) { if let Some(error) = self.0.take() { unsafe {
        error.error.destroy.expect("ConcurrentUtils exception release")(error.error.payload);
    } } }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original returned SafeCloseable lambda. Drop is not close.
use super::{ViewCapture, WindowListener};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Its two immutable captures, held strongly like the original lambda's. The
/// captured objects never hold this handle, so no cycle is formed.
struct CloseBody { owner: Arc<ViewCapture>, listener: Arc<WindowListener> }
/// The returned handle; its holder owns the lambda and both captures.
pub struct CaptureHandle { body: Arc<CloseBody> }
impl CaptureHandle {
    pub(crate) unsafe fn new(owner: &Arc<ViewCapture>, listener: &Arc<WindowListener>)
        -> Result<Self, CallbackFailure> {
        Ok(Self { body: Arc::new(CloseBody { owner: owner.clone(), listener: listener.clone() }) })
    }
    /// # Safety
    /// Same handle moved into its holder's field; this does not close anything.
    pub unsafe fn into_member(self) -> Self { self }
    /// # Safety
    /// Original MAIN caller and original Quickstep destroy order.
    pub unsafe fn close(&self) -> Result<(), CallbackFailure> {
        self.body.owner.close(&self.body.listener)
    }
}

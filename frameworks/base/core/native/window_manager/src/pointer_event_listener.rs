// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.view.WindowManagerPolicyConstants.PointerEventListener. The same
//! original MotionEvent is supplied on UiThread and recycled by its Receiver.
use native_handler_runtime::CallbackFailure;
use crate::native_motion_event::MotionEvent;
use std::sync::Arc;

/// Original listener identity and concrete event. As in AOSP, consumers copy
/// an event if they need its contents after InputEventReceiver's recycle.
pub trait PointerEventListener: Send + Sync + 'static {
    /// Original private listener's Object.toString diagnostic: class and stable
    /// object identity. Native identity replaces the VM identity-hash mechanism.
    fn diagnostic_string(&self) -> String;
    /// The actual receiver Arc may be kept by original queued callbacks; no
    /// borrowed native pointer or reconstructed event serves as its owner.
    fn on_pointer_event(self: Arc<Self>, event: &Arc<MotionEvent>) -> Result<(), CallbackFailure>;
}

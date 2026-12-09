// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WindowContextController status and calls over its same WindowTokenClient.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_window_token_client::WindowTokenClient;
use native_handler_runtime::CallbackFailure;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

/// Original per-window-context controller, not WindowManager authority.
pub struct WindowContextController {
    token: Arc<WindowTokenClient>,
    attached_to_display_area: AtomicI32,
}
impl WindowContextController {
    /// The constructor stores the supplied original token and INITIALIZED status.
    pub fn new(token: Arc<WindowTokenClient>) -> Self {
        Self { token, attached_to_display_area: AtomicI32::new(0) }
    }
    /// Original attach-to-display-area commits status only after its token call.
    pub fn attach_to_display_area(&self, window_type: i32, display_id: i32,
        options: Option<&crate::native_bundle_object::BundleReference>) -> Result<(), CallbackFailure> {
        if self.attached_to_display_area.load(Ordering::SeqCst) == 1 {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"A Window Context can be only attached to a DisplayArea once.".to_utf16_vec())));
        }
        let attached = self.token.attach_to_display_area(window_type, display_id, options)?;
        self.attached_to_display_area.store(if attached { 1 } else { 3 }, Ordering::SeqCst);
        if !attached {
            let _ = native_log_println::println_buffer(0, 5,
                &"WindowContextController".to_utf16_vec(),
                &format!("attachToDisplayArea fail, type:{window_type}, displayId:{display_id}")
                    .to_utf16_vec());
        }
        Ok(())
    }
    /// Migration retains the same token and original precondition/error payload.
    pub fn attach_to_window_token(&self, token: Option<&binder::SpIBinder>)
        -> Result<(), CallbackFailure> {
        let status = self.attached_to_display_area.load(Ordering::SeqCst);
        if status != 1 { return Err(native_throwable_sdk::illegal_state_message(Some(
            &format!("The Window Context should have been attached to a DisplayArea. AttachToDisplayArea:{status}")
                .to_utf16_vec()))); }
        self.token.attach_to_window_token(token)
    }
    /// Original successful detach alone commits DETACHED; failure preserves ATTACHED.
    pub fn detach_if_needed(&self) -> Result<(), CallbackFailure> {
        if self.attached_to_display_area.load(Ordering::SeqCst) == 1 {
            self.token.detach_from_window_container_if_needed()?;
            self.attached_to_display_area.store(2, Ordering::SeqCst);
        }
        Ok(())
    }
}

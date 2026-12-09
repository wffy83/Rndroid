// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Activity Window.Callback chain. Fields are selected at the original call points;
//! synchronous dispatch borrows the actual event and creates no retained event/component cycle.
use crate::native_activity::ActivityBaseReference;
use native_handler_runtime::CallbackFailure;
use crate::native_motion_event::MotionEvent;

impl ActivityBaseReference {
    /// # Safety
    /// Actual Activity/component/event on MAIN, retaining the enclosing source until RETURN.
    pub unsafe fn super_dispatch_touch_event(&self, event: &MotionEvent) -> Result<bool, CallbackFailure> {
        let callback = self.paired_callback()?;
        if event.action() == 0 { callback.on_user_interaction()?; }
        let window = callback.get_window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let phone = crate::native_phone_window::PhoneWindow::binding_from_sdk_reference(window.as_reference())?;
        let handled = phone.borrow_on_owner().super_dispatch_touch_event(event)?;
        if handled { return Ok(true); }
        callback.on_touch_event(event)
    }
    /// Original Activity.onUserInteraction has no superclass work.
    pub fn super_on_user_interaction(&self) -> Result<(), CallbackFailure> { Ok(()) }
    /// # Safety
    /// Same Activity and event on MAIN through possible virtual finish and failure RETURN.
    pub unsafe fn super_on_touch_event(&self, event: &MotionEvent) -> Result<bool, CallbackFailure> {
        let window = self.0.window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let callback = self.paired_callback()?;
        let context = self.window_context_for(&callback);
        if window.borrow_on_owner().window().should_close_on_touch(context.as_ref(), event)? {
            callback.finish()?;
            return Ok(true);
        }
        Ok(false)
    }
}

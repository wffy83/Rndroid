// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original resident mDisplayListener. Only its outward registration/queued
//! delegate owns the enclosing Root strongly; the Root's member points inward.
use super::ViewRootImpl;
use crate::native_display_manager_client::DisplayListener;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Weak, atomic::Ordering::Relaxed};

pub(super) struct DisplayListenerBinding { pub(super) root: Weak<ViewRootImpl> }
impl DisplayListenerBinding {
    pub(super) fn rooted(self: &Arc<Self>) -> Arc<dyn DisplayListener> {
        Arc::new(RootedDisplayListener { binding: self.clone(),
            root: self.root.upgrade().expect("active original Root listener registration") })
    }
}
struct RootedDisplayListener {
    binding: Arc<DisplayListenerBinding>,
    root: Arc<ViewRootImpl>,
}
impl DisplayListener for RootedDisplayListener {
    fn identity(&self) -> usize { Arc::as_ptr(&self.binding) as usize }
    fn on_display_added(&self, _: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_removed(&self, _: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_changed(&self, display_id: i32) -> Result<(), CallbackFailure> {
        // This delegate is dispatched only by the H selected in registerListeners.
        // It retains this exact Root/Context/image through every virtual callback.
        unsafe { self.root.on_display_changed(display_id) }
    }
}

impl ViewRootImpl {
    unsafe fn on_display_changed(&self, display_id: i32) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.is_none() {
            return Ok(());
        }
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if display.id() != display_id { return Ok(()); }
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        let old = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).display_state;
        let new = crate::native_display_manager_global::display_state(&display)?;
        if old == new { return Ok(()); }
        attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).display_state = new;
        self.poke_draw_lock_if_needed()?;
        if old != 0 { // Display.STATE_UNKNOWN
            let old_screen = if old == 1 { 0 } else { 1 };
            let new_screen = if new == 1 { 0 } else { 1 };
            if old_screen != new_screen {
                // Re-read mView after getState/pokeDrawLock. A reentrant detach
                // must not dispatch into the View captured by the initial guard.
                self.live_view()?.allocation()?.dispatch_screen_state_changed(new_screen)?;
            }
            if old == 1 { // Display.STATE_OFF
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .full_redraw_needed = true;
                self.schedule_traversals()?;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn poke_draw_lock_if_needed(&self) -> Result<(), CallbackFailure> {
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        let state = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).display_state;
        if !matches!(state, 3 | 4) { return Ok(()); } // Display.isDozeState
        if self.window_attributes.attributes().window_type.load(Relaxed) != 1 { return Ok(()); }
        if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added { return Ok(()); }
        if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).traversal_scheduled {
            return Ok(());
        }
        if !attach.has_window_focus.load(Relaxed) {
            return Ok(());
        }
        let session = self.window_session.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let window = self.window.get().expect("original W assigned").as_binder();
        match session.poke_draw_lock_status(Some(&window)) {
            Ok(()) => Ok(()),
            Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => Ok(()),
            Err(error) => Err(native_binder_failure_sdk::status_to_callback_failure(error)),
        }
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original H30 compute → same Session report → same VTO normal tail.
use super::ViewRootImpl;
use native_handler_runtime::CallbackFailure;
impl ViewRootImpl {
    pub(super) unsafe fn system_gesture_exclusion_changed(&self) -> Result<(), CallbackFailure> {
        if self.gesture_exclusion_tracker.compute_changes()?
            && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.is_some() {
            let rects = self.gesture_exclusion_tracker.last_computed_rects();
            let window = self.window.get().expect("original W assigned").as_binder();
            if let Err(status) = self.window_session.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .report_system_gesture_exclusion_changed_status(Some(&window), Some(rects.clone())) {
                let failure = native_binder_failure_sdk::status_to_callback_failure(status);
                return Err(if native_binder_death::is_remote_callback_failure(&failure) {
                    native_binder_death::remote_exception::rethrow_callback_failure_from_system_server(failure)
                } else { failure });
            }
            let owned = self.rooted().owned()?;
            self.with_observer_read(&owned, |observer|
                observer.dispatch_system_gesture_exclusion_changed(&rects))?;
        }
        Ok(())
    }
}

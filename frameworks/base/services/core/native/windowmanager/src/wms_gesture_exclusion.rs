// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WMS register/unregister: global lock, actual attached display
//! lookup, then DisplayContent's own listener table and initial notification.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_framework::native_system_gesture_exclusion_listener::{Listener,ListenerReference};
impl WindowManagerService{
    pub(in crate::window_manager) fn gesture_exclusion_listener(&self,display_id:i32,listener:Option<Arc<Listener>>,register:bool)
        ->Result<(),CallbackFailure>{
        self.global_lock_for_animator()?.with_lock(||{
            let root=self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
            let display=root.display_content_for_window(display_id)?
                .ok_or_else(||native_throwable_sdk::illegal_argument_message(Some(
                    &format!("Trying to register visibility event for invalid display: {display_id}").to_utf16_vec())) )?;
            display.gesture_exclusion_listener(listener,register)
        })
    }
    pub(in crate::window_manager) fn gesture_exclusion_listener_from_binder(&self,display_id:i32,listener:Option<Arc<ListenerReference>>,register:bool)
        ->Result<(),CallbackFailure>{
        self.global_lock_for_animator()?.with_lock(||{
            let root=self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
            let display=root.display_content_for_window(display_id)?
                .ok_or_else(||native_throwable_sdk::illegal_argument_message(Some(
                    &format!("Trying to register visibility event for invalid display: {display_id}").to_utf16_vec())) )?;
            display.gesture_exclusion_listener_from_binder(listener,register)
        })
    }
    pub(in crate::window_manager) fn gestures_excluded_by_pre_q_sticky_immersive(&self)->bool{
        self.constants.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("original WMS Constants initialized before windows").excluded_by_pre_q_sticky_immersive()
    }
}

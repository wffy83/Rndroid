// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WMS's original process-local WindowManagerInternal object.

use super::wms_instance::WindowManagerService;
use crate::native_phone_window_manager::PolicyAppTransitionListener;
use binder::SpIBinder;
use native_framework::native_bundle_object::BundleReference;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_graphics_region_client::Region;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_ime_tracker_token::Token;
use native_framework::native_local_services::{self, DuplicateService};
use native_framework::native_message_client::Message;
use std::sync::{Arc, Weak};

const NAME: &str = "com.android.server.wm.WindowManagerInternal";

#[allow(dead_code, reason = "WindowInfo is delivered to the original AccessibilityWindowManager callback")]
pub(crate) struct WindowInfo {
    pub(crate) display_id: i32,
    pub(crate) window_type: i32,
    pub(crate) layer: i32,
    pub(crate) token: SpIBinder,
    pub(crate) activity_token: Option<SpIBinder>,
    pub(crate) parent_token: Option<SpIBinder>,
    pub(crate) child_tokens: Option<Vec<SpIBinder>>,
    pub(crate) accessibility_id_of_anchor: i64,
    pub(crate) focused: bool,
    pub(crate) in_picture_in_picture: bool,
    pub(crate) task_id: i32,
    pub(crate) has_flag_watch_outside_touch: bool,
    pub(crate) region_in_screen: Region,
    pub(crate) transform: [f32; 9],
    pub(crate) magnification: [f32; 3],
}

pub(crate) trait WindowsForAccessibilityCallback: Send + Sync {
    fn on_windows_for_accessibility_changed(&self, force_send: bool, top_focused_display: i32,
        top_focused_window: SpIBinder, windows: Vec<WindowInfo>) -> Result<(), CallbackFailure>;
}

/// WMS invokes the listener on its existing H dispatch thread.
pub(crate) trait HardKeyboardStatusChangeListener: Send + Sync {
    fn on_hard_keyboard_status_change(&self, available: bool) -> Result<(), CallbackFailure>;
}

/// WMS posts updates to its existing H before calling this listener.
pub(crate) trait ImeTargetChangeListener: Send + Sync {
    fn on_ime_target_overlay_visibility_changed(
        &self, token: Option<&SpIBinder>, window_type: i32, visible: bool, removed: bool,
    ) -> Result<(), CallbackFailure>;

    fn on_ime_input_target_visibility_changed(
        &self, token: Option<&SpIBinder>, visible: bool, removed: bool,
    ) -> Result<(), CallbackFailure>;
}

pub(crate) struct WindowManagerInternal {
    owner: Arc<WindowManagerService>,
}

pub(crate) type WindowManagerInternalBinding = Weak<WindowManagerInternal>;

impl WindowManagerInternal {
    pub(crate) fn get() -> Option<Arc<Self>> {
        native_local_services::get_typed_service(NAME)
            .map(|owner| owner.downcast::<Self>().expect("WindowManagerInternal provider type"))
    }

    /// The IME service keeps a weak reference to avoid a cycle through the listeners owned by WMS.
    pub(crate) fn into_binding(self: Arc<Self>) -> WindowManagerInternalBinding {
        Arc::downgrade(&self)
    }

    #[allow(dead_code, reason = "Original AccessibilityWindowManager's registration consumer")]
    pub(crate) fn display_id_for_window(&self, token: &SpIBinder) -> Result<i32, CallbackFailure> {
        self.owner.display_id_for_window(token)
    }

    pub(crate) fn focused_window_token_from_window_states(&self)
        -> Result<Option<SpIBinder>, CallbackFailure> {
        self.owner.focused_window_token_from_window_states()
    }

    pub(crate) fn window_owner_user_id(&self, token: &SpIBinder) -> Result<Option<i32>, CallbackFailure> {
        self.owner.window_owner_user_id(token)
    }

    #[allow(dead_code, reason = "Original AccessibilityWindowManager's registration and teardown consumer")]
    pub(crate) fn set_accessibility_id_to_surface_metadata(&self, token: &SpIBinder, id: i32)
        -> Result<(), CallbackFailure> {
        self.owner.set_accessibility_id_to_surface_metadata(token, id)
    }

    #[allow(dead_code, reason = "Original AccessibilityWindowManager display observer consumer")]
    pub(crate) fn set_windows_for_accessibility_callback(&self, display: i32,
        callback: Option<Arc<dyn WindowsForAccessibilityCallback>>,
    ) -> Result<(), CallbackFailure> {
        self.owner.accessibility_controller_for_windows()?.set_windows_for_accessibility_callback(display, callback)
    }

    #[allow(dead_code, reason = "Original AccessibilityWindowManager forced window recompute")]
    pub(crate) fn compute_windows_for_accessibility(&self, display: i32) -> Result<(), CallbackFailure> {
        self.owner.accessibility_controller_for_windows()?.perform_compute_changed_windows(display, true)
    }

    pub(crate) fn accessibility_window_transform(&self, token: Option<&SpIBinder>)
        -> Result<([f32; 9], [f32; 3]), CallbackFailure> {
        self.owner.accessibility_window_transform(token)
    }

    pub(crate) fn request_window_focus(&self, token: &SpIBinder) -> Result<(), CallbackFailure> {
        self.owner.request_window_focus(token)
    }

    pub(crate) fn should_restore_ime_visibility(
        &self, window: Option<&SpIBinder>,
    ) -> Result<bool, CallbackFailure> {
        self.owner.should_restore_ime_visibility(window)
    }

    pub(crate) fn show_ime_post_layout(
        &self, window: Option<&SpIBinder>, stats: Option<Arc<Token>>,
    ) -> Result<(), CallbackFailure> {
        self.owner.show_ime_post_layout(window, stats)
    }

    pub(crate) fn hide_ime(
        &self, window: Option<&SpIBinder>, display: i32, stats: Option<Arc<Token>>,
    ) -> Result<(), CallbackFailure> {
        self.owner.hide_ime(window, display, stats)
    }

    pub(crate) fn wait_for_all_windows_drawn(
        &self, callback: &Message, timeout_millis: i64, display: i32,
    ) -> Result<(), CallbackFailure> {
        self.owner.wait_for_all_windows_drawn(callback, timeout_millis, display)
    }

    pub(crate) fn clear_snapshot_cache(&self) -> Result<(), CallbackFailure> {
        self.owner.clear_snapshot_cache()
    }

    pub(crate) fn request_traversal_from_display_manager(&self) -> Result<(), CallbackFailure> {
        self.owner.request_traversal_from_display_manager()
    }

    pub(crate) fn on_display_manager_received_device_state(
        &self, state: i32,
    ) -> Result<(), CallbackFailure> {
        self.owner.on_display_manager_received_device_state(state)
    }

    pub(crate) fn register_app_transition_listener(
        &self, listener: Arc<PolicyAppTransitionListener>,
    ) -> Result<(), CallbackFailure> {
        self.owner.register_policy_app_transition_listener(listener)
    }

    pub(crate) fn set_on_hard_keyboard_status_change_listener(
        &self, listener: Option<Arc<dyn HardKeyboardStatusChangeListener>>,
    ) -> Result<(), CallbackFailure> {
        self.owner.set_on_hard_keyboard_status_change_listener(listener)
    }

    pub(crate) fn set_input_method_target_change_listener(
        &self, listener: Option<Arc<dyn ImeTargetChangeListener>>,
    ) -> Result<(), CallbackFailure> {
        self.owner.set_input_method_target_change_listener(listener)
    }

    pub(crate) fn set_dismiss_ime_on_back_key_pressed(
        &self, value: bool,
    ) -> Result<(), CallbackFailure> {
        self.owner.policy_for_display_content().map_err(CallbackFailure::new)?
            .set_dismiss_ime_on_back_key_pressed(value);
        Ok(())
    }

    pub(crate) fn get_display_ime_policy(&self, display: i32) -> Result<i32, CallbackFailure> {
        self.owner.get_display_ime_policy(display)
    }

    pub(crate) fn has_input_method_client_focus(
        &self, window: Option<&SpIBinder>, uid: i32, pid: i32, display: i32,
    ) -> Result<i32, CallbackFailure> {
        self.owner.has_input_method_client_focus(window, uid, pid, display)
    }

    pub(crate) fn add_window_token(
        &self, token: &SpIBinder, window_type: i32, display: i32,
        options: Option<&BundleReference>,
    ) -> Result<(), CallbackFailure> {
        self.owner.add_window_token(token, window_type, display, options)
    }

    pub(crate) fn remove_window_token(
        &self, token: &SpIBinder, remove_windows: bool, animate_exit: bool, display: i32,
    ) -> Result<(), CallbackFailure> {
        self.owner.remove_window_token(token, remove_windows, animate_exit, display)
    }

    pub(crate) fn is_keyguard_showing_and_not_occluded(&self) -> Result<bool, CallbackFailure> {
        Ok(self.owner.policy_for_display_content().map_err(CallbackFailure::new)?
            .is_keyguard_showing_and_not_occluded())
    }

    pub(crate) fn is_keyguard_secure(&self, user: i32) -> Result<bool, CallbackFailure> {
        self.owner.policy_for_display_content().map_err(CallbackFailure::new)?.is_keyguard_secure(user)
    }

    pub(crate) fn is_hard_keyboard_available(&self) -> Result<bool, CallbackFailure> {
        self.owner.is_hard_keyboard_available()
    }

    pub(crate) fn update_input_method_target_window(
        &self, ime_token: &SpIBinder, target_window: &SpIBinder,
    ) -> Result<(), CallbackFailure> {
        self.owner.update_input_method_target_window(ime_token, target_window)
    }

    pub(crate) fn get_top_focused_display_id(&self) -> Result<i32, CallbackFailure> {
        self.owner.get_top_focused_display_id()
    }

    pub(crate) fn get_top_focused_display_ui_context(
        &self,
    ) -> Result<NativeApplicationContext, CallbackFailure> {
        self.owner.get_top_focused_display_ui_context()
    }

    pub(crate) fn should_show_system_decor_on_display(
        &self, display: i32,
    ) -> Result<bool, CallbackFailure> {
        self.owner.should_show_system_decors(display)
    }

    pub(crate) fn set_wallpaper_show_when_locked(
        &self, token: &SpIBinder, value: bool,
    ) -> Result<(), CallbackFailure> {
        self.owner.set_wallpaper_show_when_locked(token, value)
    }
}

pub(super) fn publish(owner: &Arc<WindowManagerService>) -> Result<(), DuplicateService> {
    let service = Arc::new(WindowManagerInternal { owner: owner.clone() });
    if native_local_services::add_typed_service(NAME, service) != 0 {
        return Err(DuplicateService);
    }
    Ok(())
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use std::ffi::c_void;
pub use native_context_abi::StatusRef;
pub const DESCRIPTOR: &str = "android.view.IWindowManager";
pub type ScaleResult = unsafe extern "C" fn(*mut c_void, StatusRef, f32);
pub type BlastResult = unsafe extern "C" fn(*mut c_void, StatusRef, bool);
/// Original nullable typed list, retaining each same nullable DisplayInfo object.
pub type PossibleDisplayInfos = Option<Vec<Option<std::sync::Arc<crate::native_display_info::DisplayInfo>>>>;
/// WMS's original local interface. Its provider must retain the actual WMS authority/lock.
#[repr(C)]
pub struct LocalWindowManager {
    /// Original watcher registration and its initial DisplayRotation query.
    pub watch_rotation: unsafe fn(*mut c_void, Option<binder::SpIBinder>, i32)
        -> Result<i32, native_handler_runtime::CallbackFailure>,
    /// Removes the matching Binder identity across rotation watcher lists.
    pub remove_rotation_watcher: unsafe fn(*mut c_void, Option<&binder::SpIBinder>)
        -> Result<(), native_handler_runtime::CallbackFailure>,
    /// Placements for legacy compact option panels come from the actual DisplayContent.
    pub preferred_options_panel_gravity: unsafe fn(*mut c_void, i32)
        -> Result<i32, native_handler_runtime::CallbackFailure>,
    /// Registers with the existing wallpaper callback list and returns current visibility.
    pub register_wallpaper_visibility_listener: unsafe fn(*mut c_void, Option<binder::SpIBinder>, i32)
        -> Result<bool, native_handler_runtime::CallbackFailure>,
    /// Original registration removal on the supplied display.
    pub unregister_wallpaper_visibility_listener: unsafe fn(*mut c_void, Option<&binder::SpIBinder>, i32)
        -> Result<(), native_handler_runtime::CallbackFailure>,

    /// Original same-WMS nullable typed array, retaining actual mutable Rect members.
    pub update_static_privacy_indicator_bounds: unsafe fn(*mut c_void, i32,
        crate::native_privacy_indicator_bounds::StaticBounds) -> Result<(), native_handler_runtime::CallbackFailure>,
    /// Original same-WMS touch-mode mutation, with permission/identity in WMS.
    pub set_in_touch_mode: unsafe fn(*mut c_void, bool, i32)
        -> Result<(), native_handler_runtime::CallbackFailure>,
    /// Original same-WMS Exclusion register/unregister. asBinder stays inside
    /// DisplayContent after its original display validation/global monitor.
    pub gesture_exclusion_listener: unsafe fn(*mut c_void,i32,
        Option<std::sync::Arc<crate::native_system_gesture_exclusion_listener::Listener>>,bool)
        -> Result<(),native_handler_runtime::CallbackFailure>,
    /// Original IWindowManager.isSafeModeEnabled on the same WMS allocation.
    pub is_safe_mode_enabled: unsafe fn(*mut c_void)
        -> Result<bool, native_handler_runtime::CallbackFailure>,
    /// Same-platform WMS getWindowInsets; no new C table or independent state.
    pub get_window_insets: unsafe fn(*mut c_void, i32, Option<&binder::SpIBinder>,
        &mut crate::native_insets_state::InsetsState) -> Result<bool, native_handler_runtime::CallbackFailure>,
    /// Same WMS letterbox configuration queries used for status-bar contrast.
    pub letterbox_background_color: unsafe fn(*mut c_void) -> Result<i32, native_handler_runtime::CallbackFailure>,
    pub letterbox_background_is_multi_colored: unsafe fn(*mut c_void) -> Result<bool, native_handler_runtime::CallbackFailure>,
    pub animator_scale: unsafe extern "C" fn(*mut c_void, ScaleResult, *mut c_void),
    pub use_blast: unsafe extern "C" fn(*mut c_void, BlastResult, *mut c_void),
    /// Same-platform direct call, not an APP C callback or independently stable table slot.
    pub has_navigation_bar: unsafe fn(*mut c_void, i32) -> binder::Result<bool>,
    /// Original permission-checked WMS navigation key haptic setting.
    pub set_nav_bar_virtual_key_haptic_feedback_enabled: unsafe fn(*mut c_void, bool)
        -> Result<(), native_handler_runtime::CallbackFailure>,
    /// Original same-platform receiver, preserving the owned failure without a wire conversion.
    pub refresh_screen_capture_disabled: unsafe fn(*mut c_void)
        -> Result<(), native_handler_runtime::CallbackFailure>,
    /// Original same-platform openSession; only the allocating WMS creates the Session.
    pub open_session: unsafe fn(*mut c_void,
        Option<crate::native_window_session_client::WindowSessionCallback>) -> binder::Result<binder::SpIBinder>,
    /// Same WMS getImeDisplayId receiver; no independent client display cache.
    pub get_ime_display_id: unsafe fn(*mut c_void)
        -> Result<i32, native_handler_runtime::CallbackFailure>,
    /// Original same-WMS WindowContext attach, with nullable returned Configuration.
    pub attach_window_context_to_display_area: unsafe fn(*mut c_void,
        Option<&binder::SpIBinder>, i32, i32, Option<&crate::native_bundle_object::BundleReference>)
        -> Result<Option<crate::native_configuration::ConfigurationReference>, native_handler_runtime::CallbackFailure>,
    /// Original same-WMS listener migration to the supplied WindowToken.
    pub attach_window_context_to_window_token: unsafe fn(*mut c_void,
        Option<&binder::SpIBinder>, Option<&binder::SpIBinder>)
        -> Result<(), native_handler_runtime::CallbackFailure>,
    /// Original same-WMS listener removal, retaining the supplied client identity.
    pub detach_window_context_from_window_container: unsafe fn(*mut c_void,
        Option<&binder::SpIBinder>) -> Result<(), native_handler_runtime::CallbackFailure>,
    /// Same-platform original setter, with the actual nullable IInterface object.
    pub set_display_change_window_controller: unsafe fn(*mut c_void,
        Option<std::sync::Arc<crate::native_display_change::Controller>>)
        -> Result<(), native_handler_runtime::CallbackFailure>,
    /// Original same-WMS registration; a legal nullable array is not folded to empty.
    pub register_display_window_listener: unsafe fn(*mut c_void,
        Option<std::sync::Arc<crate::native_display_window_listener::Listener>>)
        -> Result<Option<Vec<i32>>, native_handler_runtime::CallbackFailure>,
    /// Same-platform original nullable Insets IInterface before asBinder demand.
    pub set_display_window_insets_controller: unsafe fn(*mut c_void, i32,
        Option<std::sync::Arc<crate::native_display_window_insets::Controller>>)
        -> Result<(), native_handler_runtime::CallbackFailure>,
    /// Original same-WMS requested mask mutation followed by onInsetsModified.
    pub update_display_window_requested_visible_types: unsafe fn(*mut c_void, i32, i32)
        -> Result<(), native_handler_runtime::CallbackFailure>,
    /// Original same-platform nullable listener; asBinder is demanded by WMS
    /// only after the actual permission/feature/display selection.
    pub register_pinned_task_listener: unsafe fn(*mut c_void, i32,
        Option<std::sync::Arc<crate::native_pinned_task_listener::Listener>>)
        -> Result<(), native_handler_runtime::CallbackFailure>,
    /// Same WMS BlurController listener, with the original nullable Binder.
    pub register_cross_window_blur_listener: unsafe fn(*mut c_void,Option<binder::SpIBinder>)->binder::Result<bool>,
    /// Same WMS BlurController unregister; no permission/identity policy is added.
    pub unregister_cross_window_blur_listener: unsafe fn(*mut c_void,Option<&binder::SpIBinder>)->binder::Result<()>,
    /// Same WMS getPossibleDisplayInfo authority; no client-local mapper or IPC.
    pub possible_display_info: unsafe fn(*mut c_void,i32)
        -> Result<PossibleDisplayInfos,native_handler_runtime::CallbackFailure>,
}

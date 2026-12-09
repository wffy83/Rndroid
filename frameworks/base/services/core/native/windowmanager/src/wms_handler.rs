// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The reached WMS H.NEW_ANIMATOR_SCALE branch. Its Handler is the original mH on
//! DisplayThread; this typed dispatcher does not create another Handler or thread.

use crate::window_manager::wms_instance::WindowManagerService;
use native_framework::native_handler_runtime::{CallbackFailure, TypedEventDispatcher};
use std::io;
use std::sync::{Arc, Weak};

pub(super) const RESTORE_POINTER_ICON: i32 = 55;

/// The original H message posted by dispatchNewAnimatorScaleLocked(null).
pub(in crate::window_manager) enum WmsMessage {
    /// H62 retains its original nullable Binder Message.obj and enclosing service.
    PointerDownOutsideFocus{owner:Arc<WindowManagerService>,token:Option<binder::SpIBinder>},
    /// TaskPositioningController's original H.post closure and its captured DisplayContent.
    TapOutsideTask{controller:Arc<crate::window_manager::task_positioning_controller::TaskPositioningController>,
        display:Arc<crate::window_manager::display_content::DisplayContent>,x:i32,y:i32},
    /// Original H55 captures the same display and coordinates for cursor restoration.
    RestorePointerIcon { display: Arc<crate::window_manager::display_content::DisplayContent>, x: i32, y: i32 },

    /// Original H.RESET_ANR_MESSAGE (38). No generation filter is added to an
    /// already-dequeued message; it clears both current text snapshots under Global.
    ResetAnrState { owner: Arc<WindowManagerService> },
    /// Original PooledLambda Message callback, retaining both captured tokens
    /// and the SAME WMS until dispatch/exception/recycle or queue rejection.
    InputFocusChanged { old: Option<binder::SpIBinder>, new: Option<binder::SpIBinder> },
    /// H61 and its original outer WMS survive through execute/discard and recycle.
    RecomputeFocus { owner: Arc<WindowManagerService> },
    /// Original mH.post, reading live Policy and callback membership at dispatch.
    DispatchKeyguardLockedState { owner: Arc<WindowManagerService> },
    /// H24 retains the actual WindowContainer Message.obj and enclosing WMS until recycle.
    WaitingForDrawnTimeout(crate::window_manager::root_window_container::DrawnWindowContainer),
    /// Original mH.post reads the actual nullable LocalService only on execution.
    ReportImeControl { owner: Arc<WindowManagerService>, token: Option<binder::SpIBinder> },
    /// Original updateImeParent mH.post, with the same WMS retained until recycle.
    ImeParentChanged { owner: Arc<WindowManagerService> },
    /// Original H19 inner Handler keeps its enclosing WMS through the Runtime tail.
    ReportWindowsChange { owner: Arc<WindowManagerService> },
    NotifyActivityDrawn(Arc<crate::window_manager::activity_record::ActivityRecord>),
    /// H39 retains its original WallpaperController and owning display through dispatch.
    WallpaperDrawPendingTimeout {
        owner: Arc<WindowManagerService>,
        controller: Arc<crate::window_manager::wallpaper_controller::WallpaperController>,
        _display: Arc<crate::window_manager::display_content::DisplayContent>,
    },
    WindowHideTimeout(crate::window_manager::window_state::WindowStateReference),
    /// H64 Message.obj and its outer/image source retire only at recycle/discard.
    WindowBlastSyncTimeout(crate::window_manager::window_state::WindowStateReference),
    AccessibilityWindowFocusChanged {
        display: Arc<crate::window_manager::display_content::DisplayContent>,
        controller: Arc<crate::window_manager::accessibility_controller::AccessibilityController>,
    },
    /// Original H11 retains both its inner H owner and nullable Message.obj display.
    WindowFreezeTimeout { owner: Arc<WindowManagerService>,
        display: Option<Arc<crate::window_manager::display_content::DisplayContent>> },
    /// H.BOOT_TIMEOUT, 30 seconds after the first enableScreenAfterBoot transition.
    BootTimeout,
    /// H.CHECK_IF_BOOT_ANIMATION_FINISHED, reposted at the original 50-ms interval.
    CheckBootAnimationFinished,
    /// H.ENABLE_SCREEN after enableScreenIfNeededLocked's live boot flags check.
    EnableScreen,
    /// Recompute process animator scale and notify the current sessions.
    NewAnimatorScale(Option<Arc<crate::window_manager::session::Session>>),
    /// H.UPDATE_ANIMATION_SCALE with Java Message.arg1 carrying the changed scale mode.
    UpdateAnimationScale(u8),
    /// H.SET_HAS_OVERLAY_UI retains the original Handler owner through execute/discard.
    SetHasOverlayUi { owner: Arc<WindowManagerService>, pid: i32, shown: bool },
    /// Original H.INSETS_CHANGED; the same WMS owner survives execute/discard.
    InsetsChanged { owner: Arc<WindowManagerService> },
    /// Original Message.obj keeps the same DisplayContent alive through H41.
    UpdateMultiWindowStacks { owner: Arc<WindowManagerService>,
        display: Option<Arc<crate::window_manager::display_content::DisplayContent>> },
    /// H.REPORT_HARD_KEYBOARD_STATUS_CHANGE after a physical keyboard availability change.
    ReportHardKeyboardStatusChange,
    /// H.SHOW_EMULATOR_DISPLAY_OVERLAY posted by onInitReady's conditional check.
    ShowEmulatorDisplayOverlay,
    /// Original posted Runnable, retaining the same WMS and Binder until execute/discard.
    ImeTargetOverlayVisibilityChanged {
        owner: Arc<WindowManagerService>, token: Option<binder::SpIBinder>,
        window_type: i32, visible: bool, removed: bool,
    },
    /// Original IME input-target Runnable; the listener is read at H execution.
    ImeInputTargetVisibilityChanged {
        owner: Arc<WindowManagerService>, token: Option<binder::SpIBinder>,
        visible: bool, removed: bool,
    },
}

/// Dispatches on the exact WMS mH identity, retaining only a weak back-reference.
pub(in crate::window_manager) struct WmsHandlerDispatcher {
    service: Weak<WindowManagerService>,
    // Only a queued binding has this source. The resident WMS H remains inward;
    // Pending's dispatcher owns these exact enclosing objects until Runtime's
    // observer/identity/recycle tail, independently of the event's moved fields.
    source: Option<Arc<dyn Send + Sync>>,
}

impl WmsHandlerDispatcher {
    /// Binds the original H callback to its already allocated WMS instance.
    pub(in crate::window_manager) fn new(service: Weak<WindowManagerService>) -> Self {
        Self { service, source: None }
    }
    pub(in crate::window_manager) fn with_source(service: Weak<WindowManagerService>, source: Arc<dyn Send + Sync>) -> Self {
        Self { service, source: Some(source) }
    }
}

impl TypedEventDispatcher<WmsMessage> for WmsHandlerDispatcher {
    fn dispatch(&self, event: WmsMessage) {
        self.try_dispatch(event)
            .expect("WMS H dispatch failure on direct callback invocation");
    }

    fn try_dispatch(&self, event: WmsMessage) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(|| {
            CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other,
                "WMS Handler message after service release",
            ))
        })?;
        match event {
            WmsMessage::PointerDownOutsideFocus{owner,token}=>owner.handle_pointer_down_outside_focus(token.as_ref()),
            WmsMessage::TapOutsideTask{controller,display,x,y}=>controller.handle_deferred_tap(&display,x,y),
            WmsMessage::RestorePointerIcon { display, x, y } => service.handle_restore_pointer_icon(&display, x, y),

            WmsMessage::ResetAnrState { owner } => owner.handle_reset_anr_state(),
            WmsMessage::InputFocusChanged { old, new } => service.report_input_focus_changed(old, new),
            WmsMessage::RecomputeFocus { owner } => owner.handle_recompute_focus(),
            WmsMessage::DispatchKeyguardLockedState { owner } => owner.handle_dispatch_keyguard_locked_state(),
            WmsMessage::WaitingForDrawnTimeout(container) => service.handle_waiting_for_drawn_timeout(&container),
            WmsMessage::ReportImeControl { owner: _owner, token } =>
                crate::input_method::InputMethodManagerService::get_local_service()
                    .map_or(Ok(()), |ime| ime.report_ime_control(token.as_ref())),
            WmsMessage::ImeParentChanged { owner: _owner } =>
                crate::input_method::InputMethodManagerService::get_local_service()
                    .map_or(Ok(()), |ime| ime.on_ime_parent_changed()),
            WmsMessage::ReportWindowsChange { owner } => owner.handle_report_windows_change(),
            WmsMessage::NotifyActivityDrawn(activity) => service.handle_notify_activity_drawn(&activity),
            WmsMessage::WallpaperDrawPendingTimeout { owner, controller, _display } =>
                owner.handle_wallpaper_draw_pending_timeout(&controller),
            WmsMessage::WindowHideTimeout(window) => service.handle_window_hide_timeout(&window),
            WmsMessage::WindowBlastSyncTimeout(window) => service.handle_window_blast_sync_timeout(&window),
            WmsMessage::AccessibilityWindowFocusChanged { display, controller } =>
                controller.on_window_focus_changed_not(display.display_id_for_root()),
            WmsMessage::WindowFreezeTimeout { owner, display } =>
                owner.handle_window_freeze_timeout(display.as_ref()),
            WmsMessage::BootTimeout => service.perform_boot_timeout(),
            WmsMessage::CheckBootAnimationFinished => service.perform_enable_screen(),
            WmsMessage::EnableScreen => service.perform_enable_screen(),
            WmsMessage::NewAnimatorScale(session) => service.handle_new_animator_scale(session),
            WmsMessage::UpdateAnimationScale(mode) => service.handle_update_animation_scale(mode),
            WmsMessage::SetHasOverlayUi { owner, pid, shown } =>
                owner.handle_set_has_overlay_ui(pid, shown),
            WmsMessage::InsetsChanged { owner } => owner.handle_insets_changed(),
            WmsMessage::UpdateMultiWindowStacks { owner, display } =>
                owner.handle_update_multi_window_stacks(display.as_ref()),
            WmsMessage::ReportHardKeyboardStatusChange =>
                service.handle_report_hard_keyboard_status_change(),
            WmsMessage::ShowEmulatorDisplayOverlay =>
                service.handle_show_emulator_display_overlay(),
            WmsMessage::ImeTargetOverlayVisibilityChanged {
                owner, token, window_type, visible, removed,
            } => owner.handle_ime_target_overlay_visibility_changed(
                token.as_ref(), window_type, visible, removed),
            WmsMessage::ImeInputTargetVisibilityChanged { owner, token, visible, removed } =>
                owner.handle_ime_input_target_visibility_changed(token.as_ref(), visible, removed),
        }
    }
}

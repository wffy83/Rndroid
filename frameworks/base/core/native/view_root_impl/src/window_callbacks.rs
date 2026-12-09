// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original android.view.WindowCallbacks contract reached by setView's
//! drag-resize teardown. Callback producers remain their concrete View owners;
//! this interface supplies neither an empty callback nor a second callback list.
use native_handler_runtime::CallbackFailure;

/// Same original WindowCallbacks object, retained by the Root's ArrayList.
pub trait WindowCallbacks: Send + Sync {
    /// Original content-size notification; returns the actual renderer result.
    /// # Safety
    /// Same original main hierarchy and complete callback/code lease.
    unsafe fn on_content_drawn(&self, offset_x: i32, offset_y: i32, width: i32, height: i32)
        -> Result<bool, CallbackFailure>;
    /// Original draw request, reporting completion to the same Root latch.
    /// # Safety
    /// Same original main hierarchy and complete callback/code lease.
    unsafe fn on_request_draw(&self, report_next_draw: bool) -> Result<(), CallbackFailure>;
    /// Original onPostDraw, with the actual shared Root recording Canvas.
    /// # Safety
    /// Same main hierarchy/component/image and original callback source.
    unsafe fn on_post_draw(&self, canvas: &crate::native_render_node::RecordingCanvas) -> Result<(), CallbackFailure>;
    /// Original onWindowDragResizeEnd virtual call.
    /// # Safety
    /// The actual main caller retains the same View/component/APP image through
    /// callback execution, failure propagation and final callback release.
    unsafe fn on_window_drag_resize_end(&self) -> Result<(), CallbackFailure>;
}

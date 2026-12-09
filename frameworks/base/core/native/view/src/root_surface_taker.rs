// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RootViewSurfaceTaker's selected constructor/setView queries. A nullable
//! callback remains the same original callback/image reference, not a bool.
use native_application_abi::{Reference, SharedReference};
use crate::native_pending_insets_controller_reference::PendingInsetsControllerReference;

/// Original nullable SurfaceHolder.Callback2 supplied to Window.takeSurface.
#[derive(Clone)]
pub struct SurfaceTakerCallbackReference(SharedReference);
impl SurfaceTakerCallbackReference {
    /// # Safety
    /// This is the actual SurfaceHolder.Callback2 object, with its complete
    /// callback/image lifetime and permitted final release. No other object or
    /// owner-local mutable Rust layout may be projected as that callback.
    pub unsafe fn from_original_callback(callback: SharedReference) -> Self { Self(callback) }
    /// Same object/image lease, without interpreting any foreign object layout.
    pub fn original_reference(&self) -> &Reference { self.0.as_reference() }
}

/// Original InputQueue.Callback supplied to Window.takeInputQueue.
#[derive(Clone)]
pub struct InputQueueCallbackReference(SharedReference);
impl InputQueueCallbackReference {
    /// # Safety
    /// This is that actual InputQueue.Callback with its original object/image
    /// lifetime and final-release contract, not a Root-local stand-in.
    pub unsafe fn from_original_callback(callback: SharedReference) -> Self { Self(callback) }
    /// Retains the original callback identity; its positive invocation remains owner-specific.
    pub fn original_reference(&self) -> &Reference { self.0.as_reference() }
}

/// Original interface as tested by setView, implemented by the concrete DecorView.
/// No inherited View implementation pretends to be a surface taker.
pub trait RootViewSurfaceTaker: Send + Sync {
    /// Original on root view scroll y changed virtual operation on this same receiver.
    /// # Safety
    /// Use the original hierarchy/main owner and retain the whole concrete View,
    /// Root and component/code through callback and failure release, without a
    /// field guard across virtual calls. Unpaired positive branches stay explicit.
    unsafe fn on_root_view_scroll_y_changed(&self, scroll_y: i32)
        -> Result<(), native_handler_runtime::CallbackFailure>;
    /// Feature-window guard and the same live PhoneWindow callback member.
    fn will_take_surface(&self) -> Option<SurfaceTakerCallbackReference>;
    /// Feature-window guard and the same live PhoneWindow input-queue callback.
    fn will_take_input_queue(&self) -> Option<InputQueueCallbackReference>;
    /// This Decor's actual constructor-created PendingInsetsController.
    fn pending_insets_controller(&self) -> Option<PendingInsetsControllerReference>;
}

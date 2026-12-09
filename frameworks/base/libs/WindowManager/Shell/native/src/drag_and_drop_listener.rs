// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original DragAndDropController listener facet. The allocating controller
//! supplies this Rust virtual; it does not create another controller or registry.
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original DragAndDropController.DragAndDropListener callback.
pub trait DragAndDropListener: Send + Sync {
    /// Original same-list notification on the Shell owner thread.
    fn on_drag_started(&self) -> Result<(), CallbackFailure>;
}
/// Only the original add/remove listener methods consumed by BubbleController.
/// The actual Root projects the SAME controller Arc, as for the existing
/// SplitScreenController DragAndDropRegistration virtual; no default is supplied.
pub trait DragAndDropListenerRegistry: Send + Sync {
    /// Original ArrayList.add, without replay or duplicate suppression.
    fn add_listener(&self, listener: Arc<dyn DragAndDropListener>);
    /// Original first-identical listener removal, not controller teardown.
    fn remove_listener(&self, listener: &Arc<dyn DragAndDropListener>);
}

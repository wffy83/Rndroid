// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DragDropController's original constructor: empty DragState, default callback identity and
//! a distinct synchronous Handler on WMS.mH's existing DisplayThread Looper.

use crate::window_manager::wms_instance::WindowManagerService;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, TypedEventDispatcher, TypedHandler};
use std::io;
use std::sync::{Arc, Mutex, Weak};

// Original IDragDropCallback's anonymous default object exists before the constructor body.
// Its methods are not invoked by construction; DragState/WindowState consumers remain gated.
struct DefaultDragDropCallback;

#[allow(dead_code)]
enum DragMessage {
    EndTimeout,
    TearDownInput,
    AnimationEnd,
    RemoveSurfaceTimeout,
}

struct DragHandlerDispatcher {
    service: Weak<WindowManagerService>,
}

impl TypedEventDispatcher<DragMessage> for DragHandlerDispatcher {
    fn dispatch(&self, message: DragMessage) {
        self.try_dispatch(message)
            .expect("DragHandler dispatch failure on direct invocation");
    }

    fn try_dispatch(&self, _message: DragMessage) -> Result<(), CallbackFailure> {
        let _service = self.service.upgrade().ok_or_else(|| {
            CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other,
                "DragHandler callback after WMS release",
            ))
        })?;
        Err(CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other,
            "DragDropController DragState/DisplayContent consumer is unfinished",
        )))
    }
}

/// The original controller identity; no drag message is enqueued by its constructor.
#[allow(dead_code)]
pub(in crate::window_manager) struct DragDropController {
    drag_state: Mutex<Option<()>>,
    service: Weak<WindowManagerService>,
    handler: Handler,
    messages: TypedHandler<DragMessage>,
    callback: Mutex<Arc<DefaultDragDropCallback>>,
}

impl DragDropController {
    pub(in crate::window_manager) fn drag_drop_active_locked(&self) -> bool {
        self.drag_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }
    /// Creates `new DragHandler(service, mH.getLooper())`, not a fresh thread or shared mH.
    pub(in crate::window_manager) fn new(service: &Arc<WindowManagerService>, wms_handler: &Handler) -> Arc<Self> {
        // The anonymous default callback and its AtomicReference are Java field initializers,
        // before the constructor body assigns mService and creates DragHandler.
        let callback = Arc::new(DefaultDragDropCallback);
        let service = Arc::downgrade(service);
        let handler = wms_handler.create_handler(false, false);
        let messages = handler.typed(Arc::new(DragHandlerDispatcher {
            service: service.clone(),
        }));
        Arc::new(Self {
            drag_state: Mutex::new(None),
            service,
            handler,
            messages,
            callback: Mutex::new(callback),
        })
    }
}

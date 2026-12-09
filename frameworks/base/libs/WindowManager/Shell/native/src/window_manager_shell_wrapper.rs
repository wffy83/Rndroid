// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/WindowManagerShellWrapper.java
// Copyright (C) 2020 The Android Open Source Project

//! Original singleton WindowManagerShellWrapper, not a WMS authority or APP-local service.
use crate::{handler_executor::HandlerExecutor,
    pinned_stack_listener_forwarder::{PinnedStackListenerForwarder, PinnedTaskListener}};
use native_application_abi::SourceBinding;
use native_handler_runtime::CallbackFailure;
use native_window_manager_service_sdk::CallFailure;
use std::sync::Arc;

/// Same single forwarder used by actual PiP/Bubble providers in this Root component.
pub struct WindowManagerShellWrapper { forwarder: Arc<PinnedStackListenerForwarder> }
impl WindowManagerShellWrapper {
    /// Original constructor allocates its own forwarder on the same executor.
    pub fn new(executor: Arc<HandlerExecutor>, source: SourceBinding)
        -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self { forwarder: PinnedStackListenerForwarder::new(executor, source)? }))
    }
    /// Original add then register(DEFAULT_DISPLAY). Registration failure keeps
    /// the listener in the original list; it is not rolled back or fake success.
    pub fn add_pinned_stack_listener(&self, listener: Arc<dyn PinnedTaskListener>)
        -> Result<(), CallFailure> {
        self.forwarder.add_listener(listener);
        self.forwarder.register(0)
    }
    /// Original list removal only, with no invented platform unregister.
    pub fn remove_pinned_stack_listener(&self, listener: &Arc<dyn PinnedTaskListener>) {
        self.forwarder.remove_listener(listener);
    }
}

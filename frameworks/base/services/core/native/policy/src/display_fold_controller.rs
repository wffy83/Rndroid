// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/policy/DisplayFoldController.java
// Copyright (C) 2019 The Android Open Source Project

//! Policy-owned DisplayFoldController.create and its reached empty-area state callback.

use super::display_fold_duration_logger::DisplayFoldDurationLogger;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_device_state_framework::FoldStateListener;
use native_framework::native_display_info::DisplayInfo;
use crate::display_service::local_service::DisplayManagerInternal;
use crate::native_display_thread::DisplayThread;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_framework::native_rect::Rect;
use native_framework::native_remote_callback_list::RemoteCallbackList;
use crate::window_manager::window_manager_local_service::WindowManagerInternal;
use std::sync::{Arc, Mutex};

/// The same Policy instance keeps the one controller, its WindowManager/DMS LocalService
/// leases, DisplayThread Handler and DeviceStateManager callback. No service is re-published.
pub(super) struct DisplayFoldController {
    _window_manager_internal: Option<Arc<WindowManagerInternal>>,
    _display_manager_internal: Option<DisplayManagerInternal>,
    _display_id: i32,
    _handler: Handler,
    folded_area: Rect,
    override_folded_area: Mutex<Rect>,
    _non_override_display_info: Mutex<DisplayInfo>,
    listeners: Arc<RemoteCallbackList>,
    folded: Mutex<Option<bool>>,
    focused_app: Mutex<Option<Vec<u16>>>,
    duration_logger: DisplayFoldDurationLogger,
}

impl DisplayFoldController {
    /// Original finishedWakingUp reads this controller's live nullable fold state.
    pub(super) fn finished_waking_up(&self) {
        let folded = *self.folded.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.duration_logger.finished_waking_up(folded);
    }
    pub(super) fn finished_going_to_sleep(&self)
        -> Result<(), native_framework::native_metrics_logger_client::MetricsLogError> {
        self.duration_logger.finished_going_to_sleep()
    }
    pub(super) fn on_default_display_focus_changed(&self, package: Option<Vec<u16>>) {
        let previous = std::mem::replace(&mut *self.focused_app.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), package);
        drop(previous);
    }
    pub(super) fn create(context: &NativeApplicationContext, display_id: i32,
        folded_area_resource: u32, folded_states_resource: u32) -> Result<Arc<Self>, CallbackFailure> {
        // Original create evaluates both LocalServices lookups before the Context resource.
        let window_manager_internal = WindowManagerInternal::get();
        let display_manager_internal = DisplayManagerInternal::get();
        let config_folded_area = context.system_context_string(folded_area_resource).map_err(construction_boundary)?;
        let folded_area = if config_folded_area.is_empty() { Rect::default() }
            else { return Err(construction_boundary("DisplayFoldController nonempty folded-area scaling path is unfinished".into())); };
        let handler = DisplayThread::process_shared().map_err(CallbackFailure::new)?.handler();
        let controller = Arc::new(Self {
            _window_manager_internal: window_manager_internal,
            _display_manager_internal: display_manager_internal,
            _display_id: display_id,
            _handler: handler.clone(),
            folded_area,
            override_folded_area: Mutex::new(Rect::default()),
            _non_override_display_info: Mutex::new(DisplayInfo::default()),
            listeners: RemoteCallbackList::new(),
            folded: Mutex::new(None),
            focused_app: Mutex::new(None),
            duration_logger: DisplayFoldDurationLogger::new(),
        });
        let manager = context.device_state_manager()?;
        let executor = HandlerExecutor::new(&handler);
        let callback_controller = Arc::clone(&controller);
        let callback = FoldStateListener::new(
            || context.context_int_array(folded_states_resource).map_err(|error| error.to_string()),
            move |folded| callback_controller.set_device_folded(folded).map_err(|error|
                Box::new(std::io::Error::new(std::io::ErrorKind::Other, error))
                    as Box<dyn std::error::Error + Send + Sync>),
        ).map_err(construction_boundary)?;
        manager.register_callback(callback, executor).map_err(construction_boundary)?;
        Ok(controller)
    }

    fn set_device_folded(&self, folded: bool) -> Result<(), String> {
        if *self.folded.lock().unwrap_or_else(std::sync::PoisonError::into_inner) == Some(folded) {
            return Ok(());
        }
        // Java selects the override first, then the configured area. No geometric effects are
        // performed on the reference product's actually empty area; a nonempty override must
        // enter the real WMS/DMS forced-size and offset consumers before this can run.
        let override_area = *self.override_folded_area.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !override_area.is_empty() || !self.folded_area.is_empty() {
            return Err("DisplayFoldController forced-size/scaling/offset path is unfinished".into());
        }
        self.duration_logger.set_device_folded(folded).map_err(|error| error.to_string())?;
        let focused_app = self.focused_app.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        self.duration_logger.log_focused_app_with_fold_state(folded, focused_app.as_deref())
            .map_err(|error| error.to_string())?;
        *self.folded.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(folded);
        let snapshot = self.listeners.begin_broadcast_explicit()?;
        if !snapshot.callbacks().is_empty() {
            return Err("IDisplayFoldListener.onDisplayFoldChanged Binder callback is unfinished".into());
        }
        snapshot.finish()
    }
}

// These existing selected resource/callback APIs expose only Native diagnostics,
// not Throwable membership. The device-state constructor's owned CF bypasses this.
fn construction_boundary(detail: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, detail))
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/pip/phone/PhonePipMenuController.java
// Copyright (C) 2020 The Android Open Source Project

//! Original PhonePipMenuController construction. Positive PiP menu/view operations
//! are not executed by this constructor and remain in their original later path.
use crate::{handler_executor::HandlerExecutor, pip_bounds_state::PipBoundsState,
    pip_media_controller::PipMediaController, pip_ui_event_logger::PipUiEventLogger,
    system_windows::SystemWindows};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::Handler;
use native_remote_action_sdk::RemoteAction;
use native_surface_control_sdk::SurfaceControl;
use std::sync::{Arc, Mutex, Weak};

// The original factory has an empty constructor. Its actual getTransaction
// operation belongs to reached positive PiP work, not eager menu construction.
struct VsyncSurfaceControlTransactionFactory;
struct MediaActionListener<S: Send + Sync + 'static> { _enclosing: Weak<PhonePipMenuController<S>> }
struct Fields {
    _move_transform: [f32; 9],
    _source_bounds: [i32; 4],
    _source_rect: [f32; 4],
    _destination_rect: [f32; 4],
    _tmp_transform: [f32; 9],
    _listeners: Vec<Arc<dyn Send + Sync>>,
    _app_actions: Option<Vec<RemoteAction>>,
    _close_action: Option<RemoteAction>,
    _media_actions: Option<Vec<RemoteAction>>,
    menu_state: i32,
    menu_view: Option<Arc<dyn Send + Sync>>,
    _leash: Option<SurfaceControl>,
}
/// Same concrete Phone menu object. S is the actual SplitScreenController owner
/// supplied by the original optional provider, not an empty implementation type.
pub struct PhonePipMenuController<S: Send + Sync + 'static> {
    _context: InwardApplicationContext,
    _bounds: Arc<PipBoundsState>,
    _media: Arc<PipMediaController>,
    _windows: Arc<SystemWindows>,
    _executor: Arc<HandlerExecutor>,
    _handler: Handler,
    _split: Option<Arc<S>>,
    _logger: Arc<PipUiEventLogger>,
    _factory: VsyncSurfaceControlTransactionFactory,
    _media_action_listener: Arc<MediaActionListener<S>>,
    fields: Mutex<Fields>,
}
impl<S: Send + Sync + 'static> PhonePipMenuController<S> {
    /// Original eight constructor assignments and then the empty vsync factory.
    /// The MediaActionListener is an inward callback of this same menu; the
    /// constructor does not enroll it in PipMediaController's listener collection.
    #[allow(clippy::too_many_arguments)]
    pub fn new(context: InwardApplicationContext, bounds: Arc<PipBoundsState>,
        media: Arc<PipMediaController>, windows: Arc<SystemWindows>, split: Option<Arc<S>>,
        logger: Arc<PipUiEventLogger>, executor: Arc<HandlerExecutor>, handler: Handler) -> Arc<Self> {
        Arc::new_cyclic(|same| Self { _context: context, _bounds: bounds, _media: media, _windows: windows,
            _executor: executor, _handler: handler, _split: split, _logger: logger,
            _factory: VsyncSurfaceControlTransactionFactory,
            _media_action_listener: Arc::new(MediaActionListener { _enclosing: same.clone() }),
            fields: Mutex::new(Fields { _move_transform: [1., 0., 0., 0., 1., 0., 0., 0., 1.],
                _source_bounds: [0; 4], _source_rect: [0.; 4], _destination_rect: [0.; 4],
                _tmp_transform: [0.; 9], _listeners: Vec::new(), _app_actions: None,
                _close_action: None, _media_actions: None, menu_state: 0, menu_view: None, _leash: None }) })
    }
    /// Original nullable-view and MENU_STATE_NONE short-circuit, without provider evaluation.
    pub fn is_menu_visible(&self) -> bool {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.menu_view.is_some() && fields.menu_state != 0
    }
}

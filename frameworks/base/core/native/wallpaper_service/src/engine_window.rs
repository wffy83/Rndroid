// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original anonymous Engine.mWindow (BaseIWindow) class and its weak
//! native-peer cache. Only external IWindow peers hold the enclosing Service
//! root; the Engine's resident field does not point strongly back to itself.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_wallpaper_service::engine_object::Engine;
use binder::{Interface, StatusCode};
use native_application_abi::SharedReference;
use native_handler_runtime::CallbackFailure;
use crate::native_window_session_client::{IWindow, WindowClient, WindowResizeRequest, WindowSession};
use std::sync::{Arc, Mutex, Weak};

/// Original WallpaperCommand message object; local extras retain their same
/// Bundle allocation and remote extras use the shared Parcelable owner.
pub struct WallpaperCommand {
    /// Original nullable action, not an inferred command enum.
    pub action: Option<Vec<u16>>,
    /// Original command coordinate.
    pub x: i32,
    /// Original command coordinate.
    pub y: i32,
    /// Original command coordinate.
    pub z: i32,
    /// Same original nullable extras.
    pub extras: Option<native_bundle_object_client::Bundle>,
    /// Original completion request.
    pub sync: bool,
}

pub(crate) struct WallpaperWindow {
    engine: Weak<Engine>,
    session: Mutex<Option<WindowSession>>,
    peer: Mutex<Option<binder::Weak<dyn IWindow>>>,
}
impl WallpaperWindow {
    pub(crate) fn new(engine: Weak<Engine>) -> Arc<Self> {
        Arc::new(Self { engine, session: Mutex::new(None), peer: Mutex::new(None) })
    }
    pub(crate) fn set_session(&self, session: Option<WindowSession>) {
        let retired = std::mem::replace(&mut *self.session.lock().unwrap(), session);
        drop(retired);
    }
    pub(crate) fn binder(&self) -> Result<WindowClient, CallbackFailure> {
        let engine = self.engine.upgrade().ok_or_else(|| boundary("Engine Window owner was released"))?;
        let source = engine.retained_service_shared()?;
        let mut cache = self.peer.lock().unwrap();
        if let Some(peer) = cache.as_ref() {
            match peer.upgrade() {
                Ok(peer) => return Ok(WindowClient::from_interface(peer)),
                Err(StatusCode::DEAD_OBJECT) => {},
                Err(status) => return Err(native_binder_failure_sdk::status_to_callback_failure(status.into())),
            }
        }
        let peer = WindowClient::new_binder(WindowPeer { engine, _source: source });
        let retired = cache.replace(peer.downgrade());
        drop(cache);
        drop(retired);
        Ok(peer)
    }
}

struct WindowPeer {
    engine: Arc<Engine>,
    // Last: native/foreign receiver work, same Engine and callback release
    // return while the actual ServiceRecord/component/code remain retained.
    _source: SharedReference,
}
impl WindowPeer {
    fn status(&self, result: Result<(), CallbackFailure>) -> binder::Result<()> {
        result.map_err(|original| native_binder_failure_sdk::callback_failure_to_status(
            original))
    }
}
impl Interface for WindowPeer {}
impl IWindow for WindowPeer {
    fn close_system_dialogs(&self, _reason: Option<Vec<u16>>) -> binder::Result<()> {
        Ok(()) // Original BaseIWindow empty implementation.
    }
    fn binder_class_name(&self) -> &'static str { "android.service.wallpaper.WallpaperService$Engine$2" }
    fn dispatch_window_shown(&self) -> binder::Result<()> {
        // The selected wallpaper window inherits BaseIWindow's empty method.
        Ok(())
    }
    fn dispatch_wallpaper_offsets(&self, request: crate::native_window_session_client::WallpaperOffsetsRequest) -> binder::Result<()> {
        self.status(self.engine.dispatch_offsets(request.x, request.y, request.x_step, request.y_step, request.zoom, request.sync))
    }
    fn dispatch_wallpaper_command(&self, request: crate::native_window_session_client::WallpaperCommandRequest) -> binder::Result<()> {
        self.status(self.engine.dispatch_command(request.action, request.x, request.y, request.z, request.extras, request.sync))
    }
    fn resized(&self, request: WindowResizeRequest) -> binder::Result<()> {
        self.status((|| {
            self.engine.original_wrapper()?.send_window_resized(request.merged, request.report_draw)
        })())
    }
    fn moved(&self, x: i32, y: i32) -> binder::Result<()> {
        self.status((|| { self.engine.original_wrapper()?.send_window_moved(x, y) })())
    }
    fn dispatch_app_visibility(&self, visible: bool) -> binder::Result<()> {
        self.status((|| {
            let wrapper = self.engine.original_wrapper()?;
            if !wrapper.preview { wrapper.send_window_visibility(visible)?; }
            Ok(())
        })())
    }
    fn insets_control_changed(&self, _: Option<Arc<Mutex<crate::native_insets_state::InsetsState>>>,
        _: Option<Arc<crate::native_insets_source_control::ControlList>>) -> binder::Result<()> {
        // BaseIWindow.insetsControlChanged's original empty method body.
        Ok(())
    }
    fn show_insets(&self, _: i32, _: bool, _: Option<Arc<crate::native_ime_tracker_token::Token>>)
        -> binder::Result<()> { Ok(()) } // Original BaseIWindow.showInsets.
    fn hide_insets(&self, _: i32, _: bool, _: Option<Arc<crate::native_ime_tracker_token::Token>>)
        -> binder::Result<()> { Ok(()) } // Original BaseIWindow.hideInsets.
    fn dispatch_get_new_surface(&self) -> binder::Result<()> { Ok(()) }
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}

impl Engine {
    pub(crate) fn dispatch_offsets(&self, x: f32, y: f32, x_step: f32, y_step: f32,
        zoom: f32, sync: bool) -> Result<(), CallbackFailure> {
        let monitor = self.offsets.lock();
        {
            let mut fields = monitor.borrow_mut();
            fields.x = x; fields.y = y; fields.x_step = x_step; fields.y_step = y_step;
            if sync { fields.pending_sync = true; }
        }
        let enqueue = !monitor.borrow().enqueued;
        if enqueue {
            monitor.borrow_mut().enqueued = true;
            self.original_wrapper()?.send_offsets()?;
        }
        // Original zoom enqueue remains inside mLock, even if the offset
        // message was already queued. No RefCell field borrow crosses H.
        self.original_wrapper()?.send_zoom(zoom)
    }
    pub(crate) fn dispatch_wallpaper_command(&self, action: Option<Vec<u16>>, x: i32, y: i32,
        z: i32, extras: Option<native_bundle_object_client::Bundle>) -> Result<(), CallbackFailure> {
        self.dispatch_command(action, x, y, z, extras, false)
    }
    pub(crate) fn dispatch_command(&self, action: Option<Vec<u16>>, x: i32, y: i32,
        z: i32, extras: Option<native_bundle_object_client::Bundle>, sync: bool)
        -> Result<(), CallbackFailure> {
        let _monitor = self.offsets.lock();
        self.original_wrapper()?.send_command(WallpaperCommand { action, x, y, z, extras, sync })
    }
    pub(crate) fn do_command(&self, command: &WallpaperCommand) -> Result<(), CallbackFailure> {
        if !self.destroyed() && matches!(command.action.as_deref(), Some(value) if value ==
            "android.wallpaper.freeze".to_utf16_vec().as_slice()
            || value == "android.wallpaper.unfreeze".to_utf16_vec().as_slice()) {
            return Err(boundary("unselected Wallpaper freeze/unfreeze state is not paired"));
        }
        // ImageWallpaper.CanvasEngine does not override onCommand;
        // the original inherited implementation returns null.
        if command.sync {
            let result = self.session()?.wallpaper_command_complete_status(
                Some(&self.window.binder()?.as_binder()), None);
            if let Err(status) = result {
                let original = native_binder_failure_sdk::status_to_callback_failure(status);
                if !native_binder_death::is_remote_callback_failure(&original) { return Err(original); }
            }
        }
        Ok(())
    }
}

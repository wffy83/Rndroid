// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original ViewRootImpl.W and ViewRootHandler visibility message. W's
//! reverse Root edge is weak; each queued message roots the same entire Root.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_view_root_impl::{ViewRootBinding, ViewRootPin, ViewRootReference, WindowResizeReport};
use binder::Interface;
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher};
use crate::native_window_session_client::{IWindow, WindowClient};
use std::sync::{Arc, Mutex};
use crate::native_insets_source_control::ControlList;
use crate::native_insets_state::InsetsState;
use crate::native_ime_tracker_token::Token;

enum WindowMessageBody {
    Resized(WindowResizeReport), Moved(i32, i32),
    AppVisibility(bool), GetNewSurface, WindowShown,
    UpdatePointerIcon(Arc<crate::native_motion_event::MotionEvent>),
    CloseSystemDialogs(Option<Vec<u16>>),
    InsetsControlChanged(Option<Arc<Mutex<InsetsState>>>, Option<Arc<ControlList>>),
    InsetsRequest { show: bool, types: i32, from_ime: bool, token: Option<Arc<Token>> },
}
struct WindowMessage {
    root: ViewRootReference,
    body: WindowMessageBody,
}
struct ViewRootHandlerWindow;
impl TypedEventDispatcher<WindowMessage> for ViewRootHandlerWindow {
    fn dispatch(&self, message: WindowMessage) {
        self.try_dispatch(message)
            .expect("ViewRootHandler visibility failure on direct callback invocation");
    }
    fn try_dispatch(&self, message: WindowMessage) -> Result<(), CallbackFailure> {
        // The sender's same-Root lease lives until this Handler returns or discards
        // the message. Runtime dispatch retains the actual uncaught Throwable.
        let root = message.root;
        let result = unsafe { match message.body {
            WindowMessageBody::Resized(report) => root.handle_window_resized(report),
            WindowMessageBody::Moved(x, y) => root.handle_window_moved(x, y),
            WindowMessageBody::AppVisibility(visible) => root.handle_app_visibility(visible),
            WindowMessageBody::GetNewSurface => root.handle_get_new_surface(),
            WindowMessageBody::WindowShown => root.handle_window_shown(),
            WindowMessageBody::UpdatePointerIcon(event) => root.handle_update_pointer_icon(&event),
            WindowMessageBody::CloseSystemDialogs(reason) =>
                root.handle_close_system_dialogs(reason.as_deref()),
            WindowMessageBody::InsetsControlChanged(state, controls) =>
                root.handle_insets_control_changed(state, controls),
            WindowMessageBody::InsetsRequest { show, types, from_ime, token } =>
                root.handle_insets_request(show, types, from_ime, token),
        } };
        result
    }
}

/// The concrete original W receiver, not a Root factory or another window owner.
struct WindowReceiver {
    view_ancestor: ViewRootBinding,
    // Original W.mWindowSession, retained independently of mViewAncestor.
    window_session: Option<crate::native_window_session_client::WindowSession>,
    peer: Arc<Mutex<Option<binder::Weak<dyn IWindow>>>>,
}
impl WindowReceiver {
    fn own_binder(&self) -> binder::Result<binder::SpIBinder> {
        let peer = self.peer.lock().unwrap().clone().ok_or(binder::StatusCode::INVALID_OPERATION)?;
        Ok(peer.upgrade()?.as_binder())
    }
    fn completion(&self, command: bool) -> binder::Result<()> {
        let result = (|| {
            let session = self.window_session.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let window = self.own_binder().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            if command { session.wallpaper_command_complete_status(Some(&window), None) }
            else { session.wallpaper_offsets_complete_status(Some(&window)) }
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        })();
        match result {
            Err(failure) if native_binder_death::is_remote_callback_failure(&failure) => Ok(()),
            other => other.map_err(native_binder_failure_sdk::callback_failure_to_status),
        }
    }
    fn send(&self, what: i32, body: WindowMessageBody) -> binder::Result<()> {
        let Some(root) = self.view_ancestor.rooted() else { return Ok(()); };
        let root = root.into_owned().map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        self.send_root(root, what, body)
    }
    fn send_root(&self, root: ViewRootReference, what: i32, body: WindowMessageBody)
        -> binder::Result<()> {
        // Original arg1/arg2 are business data, not scheduling metadata:
        // Moved owns x/y, AppVisibility owns the boolean, and InsetsRequest owns
        // types/fromIme. The corresponding H branches above read those exact
        // typed values; no duplicate arg storage or conversion is needed here.
        // Only the active/queued invocation retains H's original enclosing Root;
        // W itself keeps the weak backedge. The same H id/queue/source survives
        // not just the typed body but Looper observers and an escaped failure.
        let handler = root.handler().map_err(native_binder_failure_sdk::callback_failure_to_status)?
            .typed(Arc::new(ViewRootHandlerWindow));
        match handler.send(WindowMessage { root, body },
            MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) =>
                Err(native_binder_failure_sdk::callback_failure_to_status(failure)),
            Err(error) => Err(native_binder_failure_sdk::callback_failure_to_status(
                CallbackFailure::new(error))),
        }
    }
    fn request_insets(&self, show: bool, types: i32, from_ime: bool,
        token: Option<Arc<Token>>) -> binder::Result<()> {
        let mut retained = None;
        let result = (|| {
            let root = self.view_ancestor.rooted();
            if from_ime {
                // getInstance is evaluated BEFORE the nullable Root receiver
                // dereference, including the expired-W original failure branch.
                let tracing = crate::native_ime_tracing::get_instance()?;
                let root = root.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let root = root.into_owned()?;
                retained = Some(root.clone());
                root.trigger_insets_client_dump(&tracing, &if show {
                    "ViewRootImpl.W#showInsets"
                } else { "ViewRootImpl.W#hideInsets" }.to_utf16_vec())?;
            }
            let logger = crate::native_ime_tracker::for_logging()?;
            let phase = if show { 28 } else { 29 };
            if let Some(root) = root {
                let root = match retained.as_ref() {
                    Some(root) => root.clone(), None => root.into_owned()?,
                };
                retained = Some(root.clone());
                logger.on_progress(token.as_deref(), phase)?;
                self.send_root(root, if show { 31 } else { 32 },
                    WindowMessageBody::InsetsRequest { show, types, from_ime, token })
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)
            } else { logger.on_failed(token.as_deref(), phase) }
        })();
        result.map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
}
impl Interface for WindowReceiver {}
impl IWindow for WindowReceiver {
    fn update_pointer_icon(&self, x: f32, y: f32) -> binder::Result<()> {
        const MSG_UPDATE_POINTER_ICON: i32 = 27;
        let Some(root) = self.view_ancestor.rooted() else { return Ok(()); };
        let root = root.into_owned().map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        root.handler().map_err(native_binder_failure_sdk::callback_failure_to_status)?
            .remove_messages(MSG_UPDATE_POINTER_ICON);
        let now = native_handler_runtime::uptime_millis() as i64;
        let event = crate::native_motion_event::MotionEvent::obtain_single(0, now, 7, x, y, 0);
        self.send_root(root, MSG_UPDATE_POINTER_ICON, WindowMessageBody::UpdatePointerIcon(event))
    }

    fn close_system_dialogs(&self, reason: Option<Vec<u16>>) -> binder::Result<()> {
        self.send(14, WindowMessageBody::CloseSystemDialogs(reason))
    }
    fn binder_class_name(&self) -> &'static str { "android.view.ViewRootImpl$W" }
    fn dispatch_window_shown(&self) -> binder::Result<()> {
        self.send(25, WindowMessageBody::WindowShown)
    }
    fn dispatch_wallpaper_offsets(&self, request: crate::native_window_session_client::WallpaperOffsetsRequest) -> binder::Result<()> {
        // Original W does not upgrade its weak ViewAncestor for this method.
        if request.sync { self.completion(false)?; }
        Ok(())
    }
    fn dispatch_wallpaper_command(&self, request: crate::native_window_session_client::WallpaperCommandRequest) -> binder::Result<()> {
        if request.sync { self.completion(true)?; }
        Ok(())
    }
    fn resized(&self, request: crate::native_window_session_client::WindowResizeRequest)
        -> binder::Result<()> {
        let crate::native_window_session_client::WindowResizeRequest { frames, report_draw, merged,
            state, force_layout, always_consume_system_bars, display_id, sync_seq_id,
            drag_resizing } = request;
        let Some(root) = self.view_ancestor.rooted() else { return Ok(()); };
        let root = root.into_owned().map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        let report = root.prepare_window_resize(WindowResizeReport { frames, report_draw,
            merged, state, force_layout, always_consume_system_bars, display_id,
            sync_seq_id, drag_resizing }).map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        self.send_root(root, if report_draw { 5 } else { 4 }, WindowMessageBody::Resized(report))
    }
    fn moved(&self, new_x: i32, new_y: i32) -> binder::Result<()> {
        let Some(root) = self.view_ancestor.rooted() else { return Ok(()); };
        let root = root.into_owned().map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        let (x, y) = root.prepare_window_move(new_x, new_y);
        self.send_root(root, 23, WindowMessageBody::Moved(x, y))
    }
    fn insets_control_changed(&self, state: Option<Arc<Mutex<InsetsState>>>,
        controls: Option<Arc<ControlList>>) -> binder::Result<()> {
        let Some(root) = self.view_ancestor.rooted() else { return Ok(()); };
        let root = root.into_owned().map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        let (state, controls) = root.prepare_insets_control_changed(state, controls)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        self.send_root(root, 29, WindowMessageBody::InsetsControlChanged(state, controls))
    }
    fn show_insets(&self, types: i32, from_ime: bool, token: Option<Arc<Token>>)
        -> binder::Result<()> { self.request_insets(true, types, from_ime, token) }
    fn hide_insets(&self, types: i32, from_ime: bool, token: Option<Arc<Token>>)
        -> binder::Result<()> { self.request_insets(false, types, from_ime, token) }
    fn dispatch_app_visibility(&self, visible: bool) -> binder::Result<()> {
        // Root.dispatchAppVisibility consists solely of obtainMessage(8), arg1
        // assignment and sendMessage. This local/Binder caller only promotes
        // the same complete Root and enqueues it; it does not read UI fields.
        self.send(8, WindowMessageBody::AppVisibility(visible))
    }
    fn dispatch_get_new_surface(&self) -> binder::Result<()> {
        // Same original W weak-root check and MSG_DISPATCH_GET_NEW_SURFACE H.
        self.send(9, WindowMessageBody::GetNewSurface)
    }
}

/// Root owns its single original W Binder. Holding W externally never roots the
/// Root through an artificial strong cycle; the queued H message does retain it.
#[derive(Clone)]
pub struct ViewRootWindow(WindowClient);
impl ViewRootWindow {
    /// Original Root construction supplies its same allocation and already-created
    /// ViewRootHandler. This method creates neither Root nor Handler nor a queue.
    /// # Safety
    /// Construct on this Root's actual published main owner and supply that same
    /// Root's original ViewRootHandler. A Handler from another queue must never
    /// dispatch a message which runs this Root's main-owner operations.
    pub unsafe fn new(root: &ViewRootPin, _handler: &Handler,
        window_session: Option<crate::native_window_session_client::WindowSession>) -> Self {
        let peer = Arc::new(Mutex::new(None));
        let window = WindowClient::new_binder(WindowReceiver {
            view_ancestor: root.inward_binding(), window_session, peer: peer.clone(),
        });
        *peer.lock().unwrap() = Some(window.downgrade());
        Self(window)
    }
    /// Same IWindow Binder used by Session.addToDisplay and subsequent remove.
    pub fn as_binder(&self) -> binder::SpIBinder { self.0.as_binder() }
    /// Original W inherits Object.toString (not a Root/title formatter). The
    /// identity is the same actual W receiver used by the local IWindow view,
    /// not its different mature native Binder handle. Preserve formatter OOM.
    pub fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.0.object_to_string_utf16()
    }
    /// Same local/remote IWindow object for Session operations. This borrows the
    /// original receiver; it creates neither another Binder nor another W weak root.
    pub fn client(&self) -> &WindowClient { &self.0 }
}
